//! SQLite Capture History Browser panel (`HistoryItem` list with search, favorites, and file actions).

use egui::{RichText, ScrollArea, Ui};
use stohs_core::history::HistoryItem;

use crate::actions::{HistoryFileAction, UiCommand};
use crate::theme::{ThemeTokens, primary_button, section_card_frame};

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
    state: &mut HistoryViewState,
    commands: &mut Vec<UiCommand>,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;

    section_card_frame(ui).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading("History");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, "Close").clicked() {
                    close = true;
                }
                if ui.button("Refresh").clicked() {
                    commands.push(UiCommand::RefreshHistory);
                }
            });
        });
        ui.add_space(6.0);

        ui.horizontal_wrapped(|ui| {
            let lbl = ui.label("Search:");
            let search_w = (ui.available_width() - 140.0).clamp(140.0, 300.0);
            let search = ui
                .add(
                    egui::TextEdit::singleline(&mut state.search_query)
                        .hint_text("File name, path, or tag")
                        .desired_width(search_w),
                )
                .labelled_by(lbl.id);
            let favorites = ui.checkbox(&mut state.favorites_only, "Favorites only");
            if search.changed() || favorites.changed() {
                state.page_cursors.clear();
                state.selected_id = None;
                commands.push(UiCommand::RefreshHistory);
            }
        });
        if state.has_older || !state.page_cursors.is_empty() {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(!state.page_cursors.is_empty(), egui::Button::new("Newer"))
                    .clicked()
                {
                    state.page_cursors.pop();
                    state.selected_id = None;
                    commands.push(UiCommand::RefreshHistory);
                }
                if ui
                    .add_enabled(state.has_older, egui::Button::new("Older"))
                    .clicked()
                    && let Some(last) = items.last()
                {
                    state.page_cursors.push(last.id);
                    state.selected_id = None;
                    commands.push(UiCommand::RefreshHistory);
                }
            });
        }
        ui.separator();

        if let Some(error) = state.error {
            ui.colored_label(tokens.danger, error);
        }
        if items.is_empty() && state.error.is_none() {
            ui.add_space(24.0);
            ui.centered_and_justified(|ui| {
                ui.colored_label(tokens.text_secondary, "No matching history entries found.");
            });
        } else if !items.is_empty() {
            let avail_w = ui.available_width();
            let compact = avail_w < 620.0;
            let row_h = if compact { 60.0 } else { 36.0 };
            let footer_reserve = if state.selected_id.is_some() {
                44.0
            } else {
                8.0
            };
            ScrollArea::vertical()
                .max_height((ui.available_height() - footer_reserve).max(160.0))
                .auto_shrink([false, false])
                .show_rows(ui, row_h, items.len(), |ui, range| {
                    for row in range {
                        let it = &items[row];
                        ui.push_id(it.id, |ui| {
                            let selected = state.selected_id == Some(it.id);
                            let fav_prefix = if it.is_favorite() { "* " } else { "" };
                            let title = format!("{fav_prefix}{}", it.file_name);
                            let short_date = short_timestamp(&it.date_time);

                            let row_fill = if selected {
                                tokens.bg_card_hover
                            } else {
                                egui::Color32::TRANSPARENT
                            };
                            let row_stroke = if selected {
                                egui::Stroke::new(1.0, tokens.accent)
                            } else {
                                egui::Stroke::NONE
                            };

                            egui::Frame::NONE
                                .fill(row_fill)
                                .stroke(row_stroke)
                                .corner_radius(egui::CornerRadius::same(6))
                                .inner_margin(egui::Margin::symmetric(8, 4))
                                .show(ui, |ui| {
                                    ui.set_width((ui.available_width() - 4.0).max(120.0));
                                    if compact {
                                        // Line 1: filename (left, truncated) + short date (right)
                                        ui.horizontal(|ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.colored_label(
                                                        tokens.text_secondary,
                                                        RichText::new(short_date).small(),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            let resp = ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&title).strong(),
                                                                )
                                                                .truncate()
                                                                .sense(egui::Sense::click()),
                                                            );
                                                            if resp.clicked() {
                                                                state.selected_id = Some(it.id);
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        });
                                        // Line 2: compact action buttons — zero overlap with filename
                                        ui.horizontal(|ui| {
                                            ui.spacing_mut().item_spacing.x = 6.0;
                                            if ui.small_button("Edit").clicked() {
                                                commands.push(UiCommand::HistoryFile {
                                                    id: it.id,
                                                    action: HistoryFileAction::Edit,
                                                });
                                            }
                                            if ui.small_button("Copy image").clicked() {
                                                commands.push(UiCommand::HistoryFile {
                                                    id: it.id,
                                                    action: HistoryFileAction::CopyImage,
                                                });
                                            }
                                            if ui.small_button("Favorite").clicked() {
                                                commands.push(
                                                    UiCommand::ToggleFavoriteHistoryItem(it.id),
                                                );
                                            }
                                            if ui.small_button("Delete").clicked() {
                                                commands.push(UiCommand::DeleteHistoryItem(it.id));
                                            }
                                        });
                                    } else {
                                        // Wide single-line layout: allocate right buttons FIRST so text never collides
                                        ui.horizontal(|ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(egui::Align::Center),
                                                |ui| {
                                                    ui.spacing_mut().item_spacing.x = 6.0;
                                                    if ui.small_button("Delete").clicked() {
                                                        commands.push(
                                                            UiCommand::DeleteHistoryItem(it.id),
                                                        );
                                                    }
                                                    if ui.small_button("Favorite").clicked() {
                                                        commands.push(
                                                            UiCommand::ToggleFavoriteHistoryItem(
                                                                it.id,
                                                            ),
                                                        );
                                                    }
                                                    if ui.small_button("Copy image").clicked() {
                                                        commands.push(UiCommand::HistoryFile {
                                                            id: it.id,
                                                            action: HistoryFileAction::CopyImage,
                                                        });
                                                    }
                                                    if ui.small_button("Edit").clicked() {
                                                        commands.push(UiCommand::HistoryFile {
                                                            id: it.id,
                                                            action: HistoryFileAction::Edit,
                                                        });
                                                    }
                                                    ui.colored_label(
                                                        tokens.text_secondary,
                                                        RichText::new(short_date).small(),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            let resp = ui.add(
                                                                egui::Label::new(
                                                                    RichText::new(&title).strong(),
                                                                )
                                                                .truncate()
                                                                .sense(egui::Sense::click()),
                                                            );
                                                            if resp.clicked() {
                                                                state.selected_id = Some(it.id);
                                                            }
                                                        },
                                                    );
                                                },
                                            );
                                        });
                                    }
                                });
                        });
                    }
                });

            if let Some(sel) = state
                .selected_id
                .and_then(|id| items.iter().find(|x| x.id == id))
            {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Open folder").clicked() {
                            commands.push(UiCommand::HistoryFile {
                                id: sel.id,
                                action: HistoryFileAction::OpenFolder,
                            });
                        }
                        if ui.small_button("Open file").clicked() {
                            commands.push(UiCommand::HistoryFile {
                                id: sel.id,
                                action: HistoryFileAction::Open,
                            });
                        }
                        ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&sel.file_path)
                                        .small()
                                        .color(tokens.text_secondary),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            }
        }
    });

    close
}

fn short_timestamp(raw: &str) -> String {
    // Convert ISO-8601 `2026-12-02T22:15:06.4432943+07:00` or `2026-12-02 22:15:06` to compact `2026-12-02 22:15`.
    let cleaned = raw.replace('T', " ");
    cleaned.chars().take(16).collect()
}
