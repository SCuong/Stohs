//! After-Capture task prompt dialog matching `Stohs/Presentation/AfterCapture/AfterCaptureWindow.axaml.cs`.
//!
//! Preserves 192-case inheritance vs explicit override rules:
//! - Inherited tasks stay inherited if unchanged.
//! - Toggling any flag breaks inheritance (`use_default_after_capture_job = false`) for that hotkey task.
//! - Clicking "Copy" sets `CopyImageToClipboard` exclusively and proceeds immediately.

use egui::{Color32, RichText, ScrollArea, TextureHandle, TextureOptions, Ui};
use stohs_core::config::{AfterCaptureTasks, SupportedLanguage, TaskSettings};
use stohs_core::i18n::translate;
use stohs_core::image_io::RgbaImage;

use crate::hotkeys_window::job_label;
use crate::localized_after_capture_task_label;
use crate::theme::{ThemeTokens, action_button, action_width, rgba_preview, section_card_frame};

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
    pub language: SupportedLanguage,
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
            language: SupportedLanguage::English,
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

    pub fn render(&mut self, ui: &mut Ui) {
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        let tokens = ThemeTokens::for_ui(ui);

        egui::Panel::bottom("after_capture_footer")
            .exact_size(64.0)
            .show(ui, |ui| {
                ui.spacing_mut().interact_size.y = 44.0;
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let width = action_width(ui, 3);
                    if ui
                        .add_enabled_ui(self.preview_image.is_some(), |ui| {
                            action_button(
                                ui,
                                label("StohsUi_AfterCaptureCopyOnly", "Copy only"),
                                width,
                                false,
                            )
                        })
                        .inner
                        .on_disabled_hover_text(label(
                            "StohsUi_NoPreview",
                            "No image preview available",
                        ))
                        .clicked()
                    {
                        self.finish(true, AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if action_button(ui, label("StohsUi_Continue", "Continue"), width, true)
                            .clicked()
                        {
                            self.finish(true, self.selected_tasks);
                        }
                        if action_button(ui, label("StohsUi_Cancel", "Cancel"), width, false)
                            .clicked()
                        {
                            self.cancel();
                        }
                    });
                });
            });

        egui::CentralPanel::default().show(ui, |ui| {
            ScrollArea::vertical().show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.heading(
                        RichText::new(label("StohsUi_AfterCapture", "After capture"))
                            .size(24.0)
                            .strong(),
                    );
                    ui.colored_label(
                        tokens.text_secondary,
                        job_label(language, self.task_settings.job),
                    );
                });
                ui.add_space(12.0);

                if ui.available_width() < 620.0 {
                    self.render_preview(ui, 116.0);
                    ui.add_space(10.0);
                    self.render_tasks(ui);
                } else {
                    ui.columns(2, |cols| {
                        self.render_preview(&mut cols[0], 260.0);
                        self.render_tasks(&mut cols[1]);
                    });
                }
            });
        });

        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.cancel();
        }
    }

    fn render_preview(&mut self, ui: &mut Ui, stage_height: f32) {
        let tokens = ThemeTokens::for_ui(ui);
        section_card_frame(ui).show(ui, |ui| {
            if self.preview_tex.is_none()
                && let Some(img) = &self.preview_image
                && let Ok(texture_image) = rgba_preview(ui.ctx(), img)
            {
                self.preview_tex = Some(ui.ctx().load_texture(
                    "after_capture_preview",
                    texture_image,
                    TextureOptions::LINEAR,
                ));
            }
            let (Some(img), Some(texture)) = (&self.preview_image, &self.preview_tex) else {
                ui.colored_label(
                    tokens.text_secondary,
                    translate(
                        self.language,
                        "StohsUi_NoPreview",
                        "No image preview available",
                    ),
                );
                return;
            };
            let width = ui.available_width();
            let (stage, _) =
                ui.allocate_exact_size(egui::vec2(width, stage_height), egui::Sense::hover());
            ui.painter()
                .rect_filled(stage, egui::CornerRadius::same(5), tokens.bg_nav);
            let scale = (stage.shrink(8.0).width() / img.width.max(1) as f32)
                .min(stage.shrink(8.0).height() / img.height.max(1) as f32);
            let image_rect = egui::Rect::from_center_size(
                stage.center(),
                egui::vec2(img.width as f32, img.height as f32) * scale,
            );
            ui.painter().image(
                texture.id(),
                image_rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.colored_label(
                tokens.text_secondary,
                format!("{} × {} px", img.width, img.height),
            );
        });
    }

    fn render_tasks(&mut self, ui: &mut Ui) {
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        section_card_frame(ui).show(ui, |ui| {
            let file_label =
                ui.label(RichText::new(label("StohsUi_FileName", "File name")).strong());
            ui.add(
                egui::TextEdit::singleline(&mut self.file_name)
                    .desired_width(ui.available_width())
                    .id_salt("after_capture_file_name"),
            )
            .labelled_by(file_label.id);
            ui.add_space(12.0);
            let scope = if self.is_default_task {
                label("StohsUi_AfterCaptureDefaultScope", "Default tasks")
            } else {
                label("StohsUi_AfterCaptureHotkeyScope", "Tasks for this shortcut")
            };
            ui.heading(scope);
            ui.add_space(6.0);
            render_task_groups(ui, &mut self.selected_tasks, language, true);
        });
    }

    fn cancel(&mut self) {
        self.outcome = Some(AfterCaptureOutcome {
            accepted: false,
            file_name: self.file_name.clone(),
            selected_tasks: self.selected_tasks,
            modified_override: false,
        });
    }

    fn finish(&mut self, accepted: bool, tasks: AfterCaptureTasks) {
        let saved_tasks =
            tasks | (self.inherited_tasks & AfterCaptureTasks::SHOW_AFTER_CAPTURE_WINDOW);
        let modified_override = !self.is_default_task
            && self.task_settings.use_default_after_capture_job
            && saved_tasks != self.inherited_tasks;
        self.selected_tasks = tasks;
        self.outcome = Some(AfterCaptureOutcome {
            accepted,
            file_name: self.file_name.clone(),
            selected_tasks: tasks,
            modified_override,
        });
    }
}

pub(crate) fn render_task_groups(
    ui: &mut Ui,
    tasks: &mut AfterCaptureTasks,
    language: SupportedLanguage,
    dialog_options: bool,
) -> bool {
    let label = |key, english| translate(language, key, english);
    let flags = &AfterCaptureTasks::SCREENSHOT_UI_TASKS;
    let groups = [
        (label("StohsUi_FileTasks", "Save"), &flags[..3]),
        (label("StohsUi_ClipboardTasks", "Copy"), &flags[3..6]),
        (label("StohsUi_EditTasks", "Edit"), &flags[6..]),
    ];
    let previous = *tasks;
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = 44.0;
        if ui.available_width() >= 610.0 {
            ui.columns_const(|columns: &mut [Ui; 3]| {
                for (ui, (heading, flags)) in columns.iter_mut().zip(groups) {
                    render_task_group(ui, heading, flags, tasks, language);
                }
            });
        } else {
            for (index, (heading, flags)) in groups.into_iter().enumerate() {
                if index != 0 {
                    ui.separator();
                }
                render_task_group(ui, heading, flags, tasks, language);
            }
        }
        if dialog_options {
            ui.separator();
            render_task_group(
                ui,
                label("StohsUi_DesktopTasks", "Show"),
                &[
                    AfterCaptureTasks::PIN_TO_SCREEN,
                    AfterCaptureTasks::SHOW_IN_EXPLORER,
                ],
                tasks,
                language,
            );
        }
    });
    previous != *tasks
}

fn render_task_group(
    ui: &mut Ui,
    heading: &str,
    flags: &[AfterCaptureTasks],
    tasks: &mut AfterCaptureTasks,
    language: SupportedLanguage,
) {
    let tokens = ThemeTokens::for_ui(ui);
    ui.colored_label(tokens.text_secondary, RichText::new(heading).strong());
    for &flag in flags {
        let mut checked = tasks.contains(flag);
        if ui
            .checkbox(
                &mut checked,
                localized_after_capture_task_label(language, flag),
            )
            .changed()
        {
            tasks.set(flag, checked);
        }
    }
}
