//! SQLite Capture History Browser panel (`HistoryItem` list with search, favorites, and file actions).

use std::path::PathBuf;

use egui::{RichText, ScrollArea, Ui};
use stohs_core::history::HistoryItem;

use crate::actions::UiCommand;
use crate::theme::{ThemeTokens, primary_button, section_card_frame};

#[derive(Default)]
pub struct HistoryViewState {
    pub search_query: String,
    pub favorites_only: bool,
    pub selected_id: Option<i64>,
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

        ui.horizontal(|ui| {
            let lbl = ui.label("Search:");
            ui.add(
                egui::TextEdit::singleline(&mut state.search_query)
                    .hint_text("File name, path, window...")
                    .desired_width(260.0),
            )
            .labelled_by(lbl.id);
            ui.checkbox(&mut state.favorites_only, "Favorites only");
        });
        ui.separator();

        let query = state.search_query.trim().to_ascii_lowercase();
        let filtered: Vec<&HistoryItem> = items
            .iter()
            .filter(|it| {
                if state.favorites_only && !it.is_favorite() {
                    return false;
                }
                if query.is_empty() {
                    return true;
                }
                it.file_name.to_ascii_lowercase().contains(&query)
                    || it.file_path.to_ascii_lowercase().contains(&query)
                    || it
                        .window_title()
                        .is_some_and(|w| w.to_ascii_lowercase().contains(&query))
            })
            .collect();

        if filtered.is_empty() {
            ui.add_space(24.0);
            ui.centered_and_justified(|ui| {
                ui.colored_label(tokens.text_secondary, "No matching history entries found.");
            });
        } else {
            ScrollArea::vertical().max_height(380.0).show_rows(
                ui,
                34.0,
                filtered.len(),
                |ui, range| {
                    for row in range {
                        let it = filtered[row];
                        ui.push_id(it.id, |ui| {
                            let selected = state.selected_id == Some(it.id);
                            let fav_prefix = if it.is_favorite() { "* " } else { "" };
                            let label = format!("{fav_prefix}{}  ({})", it.file_name, it.date_time);
                            ui.horizontal(|ui| {
                                if ui.selectable_label(selected, label).clicked() {
                                    state.selected_id = Some(it.id);
                                }
                                ui.with_layout(
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        if ui.button("Delete").clicked() {
                                            commands.push(UiCommand::DeleteHistoryItem(it.id));
                                        }
                                        if ui.button("Favorite").clicked() {
                                            commands
                                                .push(UiCommand::ToggleFavoriteHistoryItem(it.id));
                                        }
                                        let p = PathBuf::from(&it.file_path);
                                        if ui.button("Copy image").clicked() {
                                            commands.push(UiCommand::CopyImageFromFile(p.clone()));
                                        }
                                        if ui.button("Edit").clicked() {
                                            commands.push(UiCommand::OpenImageEditorFile(p));
                                        }
                                    },
                                );
                            });
                        });
                    }
                },
            );

            if let Some(sel) = state
                .selected_id
                .and_then(|id| items.iter().find(|x| x.id == id))
            {
                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(RichText::new(&sel.file_path).small());
                    if ui.button("Open folder").clicked() {
                        commands.push(UiCommand::OpenFolderForFile(PathBuf::from(&sel.file_path)));
                    }
                });
            }
        }
    });

    close
}
