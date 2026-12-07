//! After-Capture task prompt dialog matching `Stohs/Presentation/AfterCapture/AfterCaptureWindow.axaml.cs`.
//!
//! Preserves 192-case inheritance vs explicit override rules:
//! - Inherited tasks stay inherited if unchanged.
//! - Toggling any flag breaks inheritance (`use_default_after_capture_job = false`) for that hotkey task.
//! - Clicking "Copy" sets `CopyImageToClipboard` exclusively and proceeds immediately.

use std::sync::Arc;

use egui::{Color32, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};
use stohs_core::config::{AfterCaptureTasks, TaskSettings};
use stohs_core::image_io::RgbaImage;

use crate::theme::{ThemeTokens, primary_button, rgba_to_color_image, section_card_frame};
use crate::{after_capture_task_label, hotkey_type_label};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AfterCaptureOutcome {
    pub accepted: bool,
    pub file_name: String,
    pub selected_tasks: AfterCaptureTasks,
    pub modified_override: bool,
}

/// Interactive After-Capture modal/window state.
pub struct AfterCaptureView {
    pub task_settings: TaskSettings,
    pub file_name: String,
    pub selected_tasks: AfterCaptureTasks,
    inherited_tasks: AfterCaptureTasks,
    is_default_task: bool,
    preview_image: Option<RgbaImage>,
    preview_tex: Option<TextureHandle>,
    pub outcome: Option<AfterCaptureOutcome>,
}

impl AfterCaptureView {
    pub fn new(
        task_settings: TaskSettings,
        default_task: &TaskSettings,
        initial_file_name: String,
        preview_image: Option<RgbaImage>,
        is_default_task: bool,
    ) -> Self {
        let inherited_tasks = if !is_default_task && task_settings.use_default_after_capture_job {
            default_task.after_capture_job
        } else {
            task_settings.after_capture_job
        }
        .without_upload_tasks();

        Self {
            task_settings,
            file_name: initial_file_name,
            selected_tasks: inherited_tasks,
            inherited_tasks,
            is_default_task,
            preview_image,
            preview_tex: None,
            outcome: None,
        }
    }

    pub fn preview_image(&self) -> Option<&RgbaImage> {
        self.preview_image.as_ref()
    }

    /// Selectable after-capture tasks shown in `AfterCaptureWindow` (excludes quick-menu, after-capture-window, uploads).
    pub fn selectable_tasks() -> &'static [AfterCaptureTasks] {
        &[
            AfterCaptureTasks::BEAUTIFY_IMAGE,
            AfterCaptureTasks::ADD_IMAGE_EFFECTS,
            AfterCaptureTasks::ANNOTATE_IMAGE,
            AfterCaptureTasks::OPEN_IN_PHOTO_EDITOR,
            AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
            AfterCaptureTasks::PIN_TO_SCREEN,
            AfterCaptureTasks::SAVE_IMAGE_TO_FILE,
            AfterCaptureTasks::SAVE_IMAGE_TO_FILE_DIALOG,
            AfterCaptureTasks::SAVE_THUMBNAIL_TO_FILE,
            AfterCaptureTasks::PERFORM_ACTIONS,
            AfterCaptureTasks::COPY_FILE_TO_CLIPBOARD,
            AfterCaptureTasks::COPY_FILE_PATH_TO_CLIPBOARD,
            AfterCaptureTasks::SHOW_IN_EXPLORER,
        ]
    }

    pub fn render(&mut self, ui: &mut Ui) {
        let tokens = ThemeTokens::for_ui(ui);

        egui::Panel::bottom("after_capture_footer")
            .exact_size(48.0)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let has_img = self.preview_image.is_some();
                    if ui
                        .add_enabled(has_img, egui::Button::new("Copy"))
                        .on_disabled_hover_text("No image preview available")
                        .clicked()
                    {
                        self.finish(true, AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD);
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("Cancel").clicked() {
                            self.outcome = Some(AfterCaptureOutcome {
                                accepted: false,
                                file_name: self.file_name.clone(),
                                selected_tasks: self.selected_tasks,
                                modified_override: false,
                            });
                        }
                        if primary_button(ui, "Continue").clicked() {
                            self.finish(true, self.selected_tasks);
                        }
                    });
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("After capture");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.colored_label(
                        tokens.text_secondary,
                        hotkey_type_label(self.task_settings.job),
                    );
                });
            });
            ui.add_space(6.0);

            ui.columns(2, |cols| {
                // Left column: crisp preview card + dimensions badge
                section_card_frame(&cols[0]).show(&mut cols[0], |ui| {
                    if let Some(ref img) = self.preview_image {
                        let tex = self.preview_tex.get_or_insert_with(|| {
                            ui.ctx().load_texture(
                                "after_capture_preview",
                                Arc::new(rgba_to_color_image(img)),
                                TextureOptions::LINEAR,
                            )
                        });
                        let avail = ui.available_width().max(120.0);
                        let stage_h = (ui.available_height() - 32.0).clamp(140.0, 260.0);
                        let (stage_rect, _) = ui
                            .allocate_exact_size(egui::vec2(avail, stage_h), egui::Sense::hover());
                        ui.painter().rect(
                            stage_rect,
                            egui::CornerRadius::same(6),
                            tokens.bg_nav,
                            egui::Stroke::new(1.0, tokens.border_hairline),
                            egui::StrokeKind::Inside,
                        );
                        let aspect = img.width as f32 / (img.height.max(1) as f32);
                        let max_w = (avail - 8.0).max(16.0);
                        let max_h = (stage_h - 8.0).max(16.0);
                        let (dw, dh) = if max_w / max_h > aspect {
                            (max_h * aspect, max_h)
                        } else {
                            (max_w, max_w / aspect.max(0.01))
                        };
                        let img_rect =
                            egui::Rect::from_center_size(stage_rect.center(), egui::vec2(dw, dh));
                        ui.painter().image(
                            tex.id(),
                            img_rect,
                            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                            Color32::WHITE,
                        );
                        ui.add_space(6.0);
                        ui.colored_label(
                            tokens.text_secondary,
                            format!("{} × {} px", img.width, img.height),
                        );
                    } else {
                        ui.colored_label(tokens.text_secondary, "No image preview available");
                    }
                });

                // Right column: file name + task checkboxes
                section_card_frame(&cols[1]).show(&mut cols[1], |ui| {
                    let lbl = ui.label(RichText::new("File name").strong());
                    ui.add(
                        egui::TextEdit::singleline(&mut self.file_name)
                            .desired_width(f32::INFINITY)
                            .id_salt("after_capture_file_name"),
                    )
                    .labelled_by(lbl.id);
                    ui.add_space(8.0);
                    ui.label(RichText::new("After capture tasks").strong());
                    ui.add_space(4.0);
                    ScrollArea::vertical()
                        .max_height((ui.available_height() - 8.0).max(160.0))
                        .show(ui, |ui| {
                            for &flag in Self::selectable_tasks() {
                                let mut checked = self.selected_tasks.contains(flag);
                                if ui
                                    .checkbox(&mut checked, after_capture_task_label(flag))
                                    .changed()
                                {
                                    if checked {
                                        self.selected_tasks.insert(flag);
                                    } else {
                                        self.selected_tasks.remove(flag);
                                    }
                                }
                            }
                        });
                });
            });
        });

        // Keyboard Esc / Enter support
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.outcome = Some(AfterCaptureOutcome {
                accepted: false,
                file_name: self.file_name.clone(),
                selected_tasks: self.selected_tasks,
                modified_override: false,
            });
        }
    }

    fn finish(&mut self, accepted: bool, tasks: AfterCaptureTasks) {
        let modified_override = !self.is_default_task
            && self.task_settings.use_default_after_capture_job
            && tasks != self.inherited_tasks;
        self.selected_tasks = tasks;
        self.outcome = Some(AfterCaptureOutcome {
            accepted,
            file_name: self.file_name.clone(),
            selected_tasks: tasks,
            modified_override,
        });
    }
}
