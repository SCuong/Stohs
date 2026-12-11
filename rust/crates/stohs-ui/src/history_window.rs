//! SQLite Capture History Browser panel (`HistoryItem` list with search, favorites, and file actions).

use std::path::Path;

use egui::{
    Align, Button, Frame, Label, Layout, RichText, Role, ScrollArea, Sense, Stroke, Ui, WidgetInfo,
};
use stohs_core::config::SupportedLanguage;
use stohs_core::history::HistoryItem;
use stohs_core::i18n::translate;

use crate::actions::{HistoryFileAction, UiCommand, is_video_capture};
use crate::theme::{ThemeTokens, action_button, action_width, section_card_frame};

#[derive(Default)]
pub struct HistoryViewState {
    pub search_query: String,
    pub favorites_only: bool,
    pub selected_id: Option<i64>,
    pub page_cursors: Vec<i64>,
    pub has_older: bool,
    pub error: Option<&'static str>,
}

pub fn show_history_panel(
    ui: &mut Ui,
    items: &[HistoryItem],
    language: SupportedLanguage,
    state: &mut HistoryViewState,
    commands: &mut Vec<UiCommand>,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
    let mut close = false;

    Frame::NONE
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.spacing_mut().interact_size.y = 44.0;
            let title = RichText::new(label("MainMenuBuilder_History", "History"))
                .size(24.0)
                .strong();
            let header_button_width = 76.0;
            let inline_header = ui.available_width() >= 246.0;
            if !inline_header {
                ui.heading(title.clone());
            }
            ui.horizontal(|ui| {
                if inline_header {
                    let title_width = ui.available_width()
                        - 2.0 * (header_button_width + ui.spacing().item_spacing.x);
                    ui.allocate_ui_with_layout(
                        egui::vec2(title_width, 44.0),
                        Layout::left_to_right(Align::Center),
                        |ui| {
                            ui.set_min_width(title_width);
                            ui.add(Label::new(title).truncate());
                        },
                    );
                }
                if action_button(
                    ui,
                    label("StohsUi_Refresh", "Refresh"),
                    header_button_width,
                    false,
                )
                .clicked()
                {
                    commands.push(UiCommand::RefreshHistory);
                }
                if action_button(
                    ui,
                    label("StohsUi_Close", "Close"),
                    header_button_width,
                    false,
                )
                .clicked()
                {
                    close = true;
                }
            });
            ui.add_space(8.0);

            ui.horizontal_wrapped(|ui| {
                let search = ui
                    .horizontal(|ui| {
                        let search_label = ui.label(label("StohsUi_Search", "Search"));
                        ui.add(
                            egui::TextEdit::singleline(&mut state.search_query)
                                .hint_text(label(
                                    "StohsUi_SearchHistoryHint",
                                    "File name, path, or tag",
                                ))
                                .desired_width(ui.available_width().min(280.0)),
                        )
                        .labelled_by(search_label.id)
                    })
                    .inner;
                if ui
                    .checkbox(
                        &mut state.favorites_only,
                        label("StohsUi_FavoritesOnly", "Favorites only"),
                    )
                    .changed()
                    || search.changed()
                {
                    state.page_cursors.clear();
                    state.selected_id = None;
                    commands.push(UiCommand::RefreshHistory);
                }
            });

            if state.has_older || !state.page_cursors.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .add_enabled(
                            !state.page_cursors.is_empty(),
                            Button::new(label("StohsUi_Newer", "Newer")),
                        )
                        .clicked()
                    {
                        state.page_cursors.pop();
                        state.selected_id = None;
                        commands.push(UiCommand::RefreshHistory);
                    }
                    if ui
                        .add_enabled(
                            state.has_older,
                            Button::new(label("StohsUi_Older", "Older")),
                        )
                        .clicked()
                        && let Some(last) = items.last()
                    {
                        state.page_cursors.push(last.id);
                        state.selected_id = None;
                        commands.push(UiCommand::RefreshHistory);
                    }
                });
            }
            if let Some(error) = state.error {
                ui.colored_label(tokens.danger, error);
            }
            ui.add_space(8.0);

            let compact = ui.available_width() < 420.0;
            if !items.is_empty() {
                let selected = state
                    .selected_id
                    .and_then(|id| items.iter().find(|item| item.id == id));
                let selected_video =
                    selected.is_some_and(|item| is_video_capture(Path::new(&item.file_path)));
                let columns = if compact { 2 } else { 4 };
                let width = if compact {
                    ((ui.available_width() - ui.spacing().item_spacing.x) / 2.0).clamp(44.0, 156.0)
                } else {
                    action_width(ui, columns)
                };
                ui.add_enabled_ui(selected.is_some(), |ui| {
                    egui::Grid::new("history-file-actions")
                        .num_columns(usize::from(columns))
                        .spacing(ui.spacing().item_spacing)
                        .show(ui, |ui| {
                            for (index, (resource, english, action)) in [
                                ("StohsUi_OpenFile", "Open file", HistoryFileAction::Open),
                                ("StohsUi_Edit", "Edit", HistoryFileAction::Edit),
                                (
                                    "StohsUi_CopyImage",
                                    "Copy image",
                                    HistoryFileAction::CopyImage,
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            {
                                if ui
                                    .add_enabled_ui(
                                        !selected_video || action == HistoryFileAction::Open,
                                        |ui| {
                                            action_button(
                                                ui,
                                                label(resource, english),
                                                width,
                                                index == 0 && selected.is_some(),
                                            )
                                        },
                                    )
                                    .inner
                                    .clicked()
                                    && let Some(item) = selected
                                {
                                    commands.push(UiCommand::HistoryFile {
                                        id: item.id,
                                        action,
                                    });
                                }
                                if index + 1 == usize::from(columns) {
                                    ui.end_row();
                                }
                            }
                            let other = label("StohsUi_MoreActions", "More actions");
                            let more = egui::containers::menu::MenuButton::from_button(
                                Button::new(other)
                                    .corner_radius(8.0)
                                    .min_size(egui::vec2(width, 44.0))
                                    .truncate(),
                            );
                            more.ui(ui, |ui| {
                                let Some(item) = selected else { return };
                                if ui
                                    .button(label("StohsUi_OpenFolder", "Open folder"))
                                    .clicked()
                                {
                                    commands.push(UiCommand::HistoryFile {
                                        id: item.id,
                                        action: HistoryFileAction::OpenFolder,
                                    });
                                    ui.close();
                                }
                                let favorite = if item.is_favorite() {
                                    label("StohsUi_Unfavorite", "Remove from favorites")
                                } else {
                                    label("StohsUi_Favorite", "Favorite")
                                };
                                if ui.button(favorite).clicked() {
                                    commands.push(UiCommand::ToggleFavoriteHistoryItem(item.id));
                                    ui.close();
                                }
                                if ui
                                    .button(label("StohsUi_DeleteHistory", "Delete from history"))
                                    .clicked()
                                {
                                    commands.push(UiCommand::DeleteHistoryItem(item.id));
                                    ui.close();
                                }
                            });
                        });
                });
                let path_height = ui.text_style_height(&egui::TextStyle::Small);
                ui.allocate_ui_with_layout(
                    egui::vec2(ui.available_width(), path_height),
                    Layout::left_to_right(Align::Center),
                    |ui| {
                        ui.set_min_height(path_height);
                        if let Some(item) = selected {
                            ui.add(
                                Label::new(
                                    RichText::new(&item.file_path)
                                        .small()
                                        .color(tokens.text_secondary),
                                )
                                .truncate(),
                            )
                            .on_hover_text(&item.file_path);
                        }
                    },
                );
                ui.add_space(8.0);
            }

            if items.is_empty() {
                if state.error.is_none() {
                    section_card_frame(ui).show(ui, |ui| {
                        let message = if state.search_query.is_empty() && !state.favorites_only {
                            label("StohsUi_HistoryEmpty", "No capture history yet")
                        } else {
                            label(
                                "StohsUi_HistoryNoMatches",
                                "No matching history entries found.",
                            )
                        };
                        ui.colored_label(tokens.text_secondary, message);
                    });
                }
                return;
            }

            section_card_frame(ui)
                .inner_margin(egui::Margin::same(6))
                .show(ui, |ui| {
                    ScrollArea::vertical().auto_shrink([false, true]).show_rows(
                        ui,
                        48.0,
                        items.len(),
                        |ui, range| {
                            for row in range {
                                let item = &items[row];
                                ui.push_id(item.id, |ui| {
                                    let selected = state.selected_id == Some(item.id);
                                    let title = if item.is_favorite() {
                                        format!("* {}", item.file_name)
                                    } else {
                                        item.file_name.clone()
                                    };
                                    let frame = Frame::NONE
                                        .inner_margin(egui::Margin::symmetric(8, 4))
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .fill(if selected {
                                            tokens.bg_card_hover
                                        } else {
                                            egui::Color32::TRANSPARENT
                                        })
                                        .show(ui, |ui| {
                                            ui.set_min_height(40.0);
                                            let filename =
                                                Label::new(RichText::new(&title).strong())
                                                    .truncate();
                                            let time =
                                                RichText::new(short_timestamp(&item.date_time))
                                                    .small()
                                                    .color(tokens.text_secondary);
                                            if compact {
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 2.0;
                                                    ui.add(filename);
                                                    ui.label(time);
                                                });
                                            } else {
                                                ui.horizontal(|ui| {
                                                    ui.with_layout(
                                                        Layout::right_to_left(Align::Center),
                                                        |ui| {
                                                            ui.label(time);
                                                            ui.with_layout(
                                                                Layout::left_to_right(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.add(filename);
                                                                },
                                                            );
                                                        },
                                                    );
                                                });
                                            }
                                        });
                                    let response = ui.interact(
                                        frame.response.rect,
                                        ui.scope_id().with("select"),
                                        Sense::click(),
                                    );
                                    response.widget_info(|| {
                                        WidgetInfo::selected(
                                            Role::Button,
                                            ui.is_enabled(),
                                            selected,
                                            &title,
                                        )
                                    });
                                    if selected || response.has_focus() {
                                        ui.painter().rect_stroke(
                                            response.rect,
                                            egui::CornerRadius::same(6),
                                            Stroke::new(
                                                if response.has_focus() { 2.0 } else { 1.0 },
                                                tokens.accent,
                                            ),
                                            egui::StrokeKind::Inside,
                                        );
                                    }
                                    if response.clicked() {
                                        state.selected_id = Some(item.id);
                                    }
                                    response.on_hover_text(&item.file_name);
                                });
                            }
                        },
                    );
                });
        });

    close
}

fn short_timestamp(raw: &str) -> String {
    // Convert ISO-8601 `2026-12-02T22:15:06.4432943+07:00` or `2026-12-02 22:15:06` to compact `2026-12-02 22:15`.
    let cleaned = raw.replace('T', " ");
    cleaned.chars().take(16).collect()
}
