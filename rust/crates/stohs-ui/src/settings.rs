//! Application Settings & Task Settings dialogs (`ApplicationConfig` / `TaskSettings`).

use egui::{ComboBox, RichText, ScrollArea, Ui};
use stohs_core::config::{
    ApplicationConfig, BmpBitDepth, ContentAlignment, FileExistAction, HotkeyType, ImageFormat,
    PngBitDepth, SupportedLanguage, TaskSettings, ToastClickAction,
};
use stohs_core::i18n::{LANGUAGES, configured_language, translate};
use stohs_core::name_parser::{NameContext, format_file_name};

use crate::actions::UiCommand;
use crate::hotkey_type_label;
use crate::theme::{ThemeTokens, primary_button, section_card_frame};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AppSettingsTab {
    #[default]
    General,
    Paths,
    Advanced,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TaskSettingsTab {
    #[default]
    General,
    Image,
    ImageEffects,
    FileNaming,
    Capture,
    RegionCapture,
    ImageEditor,
    ScreenColorPicker,
}

#[derive(Default)]
pub struct RecordingDevices {
    pub playback: Vec<(String, String)>,
    pub microphones: Vec<(String, String)>,
}

fn recording_device_combo(
    ui: &mut Ui,
    label: &str,
    default_label: &str,
    unavailable_label: &str,
    devices: &[(String, String)],
    selection: &mut String,
) {
    let caption = ui.label(label);
    let selected = if selection.is_empty() {
        default_label
    } else {
        devices
            .iter()
            .find(|(id, _)| id == selection)
            .map_or(unavailable_label, |(_, name)| name)
    };
    ComboBox::from_id_salt(label)
        .selected_text(selected)
        .show_ui(ui, |ui| {
            if ui
                .selectable_label(selection.is_empty(), default_label)
                .clicked()
            {
                selection.clear();
            }
            for (id, name) in devices {
                if ui.selectable_label(id == selection, name).clicked() {
                    selection.clone_from(id);
                }
            }
        })
        .response
        .labelled_by(caption.id);
}

/// Render Application Settings panel (`ApplicationConfig`).
pub fn show_application_settings(
    ui: &mut Ui,
    config: &mut ApplicationConfig,
    system_language: SupportedLanguage,
    tab: &mut AppSettingsTab,
    autostart_enabled: &mut bool,
    autostart_note: Option<&str>,
    commands: &mut Vec<UiCommand>,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;
    let language = configured_language(config.language, system_language);
    let label = |key, english| translate(language, key, english);

    section_card_frame(ui).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading(
                translate(
                    language,
                    "MainMenuBuilder_ApplicationSettings",
                    "Application settings",
                )
                .trim_end_matches(['.', '…']),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, label("ApplicationSettingsWindow_Save", "Done")).clicked() {
                    commands.push(UiCommand::SaveConfigs);
                    close = true;
                }
            });
        });
        ui.separator();

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                tab,
                AppSettingsTab::General,
                label("ApplicationSettingsWindow_General", "General"),
            );
            ui.selectable_value(
                tab,
                AppSettingsTab::Paths,
                label("ApplicationSettingsWindow_Paths", "Paths"),
            );
            ui.selectable_value(
                tab,
                AppSettingsTab::Advanced,
                label("ApplicationSettingsWindow_Advanced", "Advanced"),
            );
        });
        ui.separator();

        ScrollArea::vertical()
            .max_height((ui.available_height() - 8.0).max(160.0))
            .auto_shrink([false, false])
            .show(ui, |ui| match tab {
                AppSettingsTab::General => {
                    if ui
                        .checkbox(
                            &mut config.theme_options.use_system_theme,
                            label(
                                "ApplicationSettingsWindow_FollowSystemTheme",
                                "Use system theme",
                            ),
                        )
                        .changed()
                    {
                        commands.push(UiCommand::UpdateTheme);
                        commands.push(UiCommand::SaveConfigs);
                    }
                    let mut dark = config.theme_options.resolve_dark(None);
                    if ui
                        .add_enabled(
                            !config.theme_options.use_system_theme,
                            egui::Checkbox::new(
                                &mut dark,
                                label("ApplicationSettingsWindow_Dark", "Use dark theme"),
                            ),
                        )
                        .changed()
                    {
                        config.theme_options.set_dark(dark);
                        commands.push(UiCommand::UpdateTheme);
                        commands.push(UiCommand::SaveConfigs);
                    }

                    let previous = config.language;
                    let display = LANGUAGES
                        .iter()
                        .find(|(language, _, _)| *language == previous)
                        .map_or("Automatic", |(_, _, name)| *name);
                    ComboBox::new(
                        "stohs_display_language",
                        translate(
                            language,
                            "ApplicationSettingsWindow_LanguageLabel",
                            "Language",
                        ),
                    )
                    .selected_text(display)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut config.language,
                            SupportedLanguage::Automatic,
                            "Automatic",
                        );
                        for &(language, _, name) in LANGUAGES {
                            ui.selectable_value(&mut config.language, language, name);
                        }
                    });
                    if config.language != previous {
                        commands.push(UiCommand::SaveConfigs);
                    }

                    if ui
                        .checkbox(
                            autostart_enabled,
                            label(
                                "ApplicationSettingsForm_cbStartWithWindows_Text",
                                "Run Stohs when Windows starts",
                            ),
                        )
                        .changed()
                    {
                        commands.push(UiCommand::SetAutostart(*autostart_enabled));
                    }
                    if let Some(note) = autostart_note {
                        ui.colored_label(tokens.text_secondary, note);
                    }
                    if ui
                        .checkbox(
                            &mut config.show_tray,
                            label("ApplicationSettingsWindow_ShowTrayIcon", "Show tray icon"),
                        )
                        .changed()
                    {
                        commands.push(UiCommand::SetTrayVisible(config.show_tray));
                    }
                    ui.checkbox(
                        &mut config.remember_main_form_position,
                        label(
                            "ApplicationSettingsWindow_RememberMainWindowPosition",
                            "Remember window position",
                        ),
                    );
                    ui.checkbox(
                        &mut config.remember_main_form_size,
                        label(
                            "ApplicationSettingsWindow_RememberMainWindowSize",
                            "Remember window size",
                        ),
                    );
                    ui.checkbox(
                        &mut config.silent_run,
                        label(
                            "ApplicationSettingsWindow_MinimizeToTrayOnStart",
                            "Start minimized in background (-silent)",
                        ),
                    );
                    ui.checkbox(
                        &mut config.show_start_screen,
                        "Show welcome card on empty session",
                    );
                    ui.checkbox(
                        &mut config.history_save_tasks,
                        label(
                            "ApplicationSettingsWindow_SaveTasksToHistory",
                            "Record saved captures in SQLite History",
                        ),
                    );

                    ui.add_space(6.0);
                    ui.label(RichText::new("Tray click actions").strong());
                    tray_action_combo(ui, "Left click", &mut config.tray_left_click_action);
                    tray_action_combo(
                        ui,
                        "Double click",
                        &mut config.tray_left_double_click_action,
                    );
                    tray_action_combo(ui, "Middle click", &mut config.tray_middle_click_action);
                }
                AppSettingsTab::Paths => {
                    ui.checkbox(
                        &mut config.use_custom_screenshots_path,
                        label(
                            "ApplicationSettingsWindow_UseCustomScreenshotsFolder",
                            "Use custom screenshots folder",
                        ),
                    );
                    ui.add_space(4.0);
                    let folder_lbl = ui.label("Folder:");
                    ui.add_enabled(
                        config.use_custom_screenshots_path,
                        egui::TextEdit::singleline(&mut config.custom_screenshots_path)
                            .desired_width((ui.available_width() - 8.0).clamp(160.0, 420.0)),
                    )
                    .labelled_by(folder_lbl.id);
                    ui.add_space(4.0);
                    let sub_lbl = ui.label("Subfolder pattern:");
                    ui.add(
                        egui::TextEdit::singleline(&mut config.save_image_sub_folder_pattern)
                            .desired_width((ui.available_width() - 8.0).clamp(160.0, 320.0)),
                    )
                    .labelled_by(sub_lbl.id);
                    ui.colored_label(
                        tokens.text_secondary,
                        "Tokens like %y-%mo expand safely inside the screenshots folder.",
                    );
                }
                AppSettingsTab::Advanced => {
                    ui.checkbox(
                        &mut config.disable_logging,
                        "Disable diagnostic logging on next launch",
                    );
                    ui.checkbox(
                        &mut config.auto_cleanup_log_files,
                        label(
                            "ApplicationSettingsWindow_AutomaticallyCleanupOldLogFiles",
                            "Automatically clean up old log files",
                        ),
                    );
                    if config.auto_cleanup_log_files {
                        let label = ui.label("Log files to keep");
                        ui.add(
                            egui::DragValue::new(&mut config.cleanup_keep_file_count)
                                .range(0..=10_000),
                        )
                        .labelled_by(label.id);
                    }
                    if ui
                        .checkbox(&mut config.disable_hotkeys, "Disable all global hotkeys")
                        .changed()
                    {
                        commands.push(UiCommand::ToggleHotkeys);
                    }
                    ui.checkbox(
                        &mut config.disable_hotkeys_on_fullscreen,
                        "Disable hotkeys while fullscreen application is focused",
                    );
                    ui.checkbox(
                        &mut config.default_clipboard_copy_image_fill_background,
                        "Fill transparent image background with white when copying DIB",
                    );
                    ui.checkbox(
                        &mut config.use_alternative_clipboard_copy_image,
                        "Write PNG format alongside DIB on clipboard (preserves alpha)",
                    );
                    ui.checkbox(
                        &mut config.png_strip_color_space_information,
                        "Strip color space chunks when saving PNG",
                    );
                }
            });
    });

    close
}

/// Render Task Settings panel (`TaskSettings`, e.g., `config.default_task_settings`).
pub fn show_task_settings(
    ui: &mut Ui,
    task: &mut TaskSettings,
    language: SupportedLanguage,
    tab: &mut TaskSettingsTab,
    recording_devices: Option<&RecordingDevices>,
    commands: &mut Vec<UiCommand>,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;
    let label = |key, english| translate(language, key, english);

    section_card_frame(ui).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.heading(
                label("MainMenuBuilder_TaskSettings", "Task settings").trim_end_matches(['.', '…']),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if primary_button(ui, label("ApplicationSettingsWindow_Save", "Done")).clicked() {
                    commands.push(UiCommand::SaveConfigs);
                    close = true;
                }
            });
        });
        ui.separator();

        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                tab,
                TaskSettingsTab::General,
                label("TaskSettingsWindow_General", "General & Notifications"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::Image,
                label("TaskSettingsWindow_Image", "Image"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::ImageEffects,
                label("TaskSettingsWindow_ImageEffects", "Image effects"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::FileNaming,
                label("TaskSettingsWindow_FileNaming", "File naming"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::Capture,
                label("TaskSettingsWindow_Capture", "Capture"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::RegionCapture,
                label("TaskSettingsWindow_RegionCapture", "Region capture"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::ImageEditor,
                label("TaskSettingsWindow_ImageEditor", "Image editor"),
            );
            ui.selectable_value(
                tab,
                TaskSettingsTab::ScreenColorPicker,
                label(
                    "TaskSettingsWindow_ScreenColorPicker",
                    "Screen color picker",
                ),
            );
        });
        ui.separator();

        ScrollArea::vertical()
            .max_height((ui.available_height() - 8.0).max(160.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().slider_width = (ui.available_width() * 0.42).clamp(110.0, 220.0);
                match tab {
                    TaskSettingsTab::General => {
                        ui.checkbox(
                            &mut task.general_settings.play_sound_after_capture,
                            label(
                                "TaskSettingsWindow_PlaySoundAfterCaptureIsMade",
                                "Play sound after capture",
                            ),
                        );
                        ui.checkbox(
                            &mut task
                                .general_settings
                                .show_toast_notification_after_task_completed,
                            label(
                                "TaskSettingsWindow_ShowToastNotificationAfterTaskIsCompleted",
                                "Show toast notification after task completes",
                            ),
                        );
                        ui.checkbox(
                            &mut task.general_settings.disable_notifications_on_fullscreen,
                            "Suppress notifications on fullscreen app",
                        );
                        ui.add(
                            egui::Slider::new(
                                &mut task.general_settings.toast_window_duration,
                                0.5..=10.0,
                            )
                            .text("Toast duration (s)"),
                        );
                        ComboBox::from_label("Toast placement")
                            .selected_text(format!(
                                "{:?}",
                                task.general_settings.toast_window_placement
                            ))
                            .show_ui(ui, |ui| {
                                for align in [
                                    ContentAlignment::BottomRight,
                                    ContentAlignment::BottomLeft,
                                    ContentAlignment::TopRight,
                                    ContentAlignment::TopLeft,
                                    ContentAlignment::MiddleCenter,
                                ] {
                                    ui.selectable_value(
                                        &mut task.general_settings.toast_window_placement,
                                        align,
                                        format!("{align:?}"),
                                    );
                                }
                            });
                        ComboBox::from_label("Toast left-click action")
                            .selected_text(format!(
                                "{:?}",
                                task.general_settings.toast_window_left_click_action
                            ))
                            .show_ui(ui, |ui| {
                                for act in [
                                    ToastClickAction::None,
                                    ToastClickAction::CloseNotification,
                                    ToastClickAction::OpenFile,
                                    ToastClickAction::OpenFolder,
                                    ToastClickAction::CopyFile,
                                    ToastClickAction::AnnotateImage,
                                ] {
                                    ui.selectable_value(
                                        &mut task.general_settings.toast_window_left_click_action,
                                        act,
                                        format!("{act:?}"),
                                    );
                                }
                            });
                    }
                    TaskSettingsTab::Image => {
                        ComboBox::from_label(label("TaskSettingsWindow_ImageFormat", "Format"))
                            .selected_text(format!("{:?}", task.image_settings.image_format))
                            .show_ui(ui, |ui| {
                                for fmt in [
                                    ImageFormat::Png,
                                    ImageFormat::Jpeg,
                                    ImageFormat::Bmp,
                                    ImageFormat::Webp,
                                    ImageFormat::Gif,
                                ] {
                                    ui.selectable_value(
                                        &mut task.image_settings.image_format,
                                        fmt,
                                        format!("{fmt:?}"),
                                    );
                                }
                            });
                        ComboBox::from_label("PNG bit depth")
                            .selected_text(format!("{:?}", task.image_settings.image_png_bit_depth))
                            .show_ui(ui, |ui| {
                                for d in [
                                    PngBitDepth::Default,
                                    PngBitDepth::Automatic,
                                    PngBitDepth::Bit32,
                                    PngBitDepth::Bit24,
                                ] {
                                    ui.selectable_value(
                                        &mut task.image_settings.image_png_bit_depth,
                                        d,
                                        format!("{d:?}"),
                                    );
                                }
                            });
                        ComboBox::from_label("BMP bit depth")
                            .selected_text(format!("{:?}", task.image_settings.image_bmp_bit_depth))
                            .show_ui(ui, |ui| {
                                for d in [
                                    BmpBitDepth::Bit24,
                                    BmpBitDepth::Bit32,
                                    BmpBitDepth::Automatic,
                                ] {
                                    ui.selectable_value(
                                        &mut task.image_settings.image_bmp_bit_depth,
                                        d,
                                        format!("{d:?}"),
                                    );
                                }
                            });
                        ui.add(
                            egui::Slider::new(
                                &mut task.image_settings.image_jpeg_quality,
                                10..=100,
                            )
                            .text("JPEG quality"),
                        );
                        ui.checkbox(
                            &mut task.image_settings.image_auto_use_jpeg,
                            "Auto convert large images to JPEG",
                        );
                        ui.add(
                            egui::DragValue::new(&mut task.image_settings.image_auto_use_jpeg_size)
                                .range(64..=50_000)
                                .prefix("Size threshold (KB): "),
                        );
                        ComboBox::from_label(label(
                            "TaskSettingsWindow_IfFileExists",
                            "When file exists",
                        ))
                        .selected_text(format!("{:?}", task.image_settings.file_exist_action))
                        .show_ui(ui, |ui| {
                            for act in [
                                FileExistAction::Ask,
                                FileExistAction::Overwrite,
                                FileExistAction::UniqueName,
                                FileExistAction::Cancel,
                            ] {
                                ui.selectable_value(
                                    &mut task.image_settings.file_exist_action,
                                    act,
                                    format!("{act:?}"),
                                );
                            }
                        });
                    }
                    TaskSettingsTab::ImageEffects => {
                        let settings = &mut task.image_settings;
                        ui.checkbox(
                            &mut settings.image_effect_only_region_capture,
                            label(
                                "TaskSettingsWindow_OnlyApplyEffectsToRegionCapture",
                                "Only apply effects to region capture",
                            ),
                        );
                        ui.checkbox(
                            &mut settings.use_random_image_effect,
                            label(
                                "TaskSettingsWindow_UseRandomImageEffect",
                                "Use a random image effect preset",
                            ),
                        );
                        let presets = &settings.image_effect_presets;
                        let name = |index: usize| {
                            presets[index]["Name"]
                                .as_str()
                                .filter(|text| !text.trim().is_empty())
                                .map_or_else(|| format!("Preset {}", index + 1), str::to_owned)
                        };
                        let selection = usize::try_from(settings.selected_image_effect_preset)
                            .ok()
                            .filter(|&index| index < presets.len());
                        if presets.is_empty() {
                            ui.label(label(
                                "MainMenuBuilder_NoImageEffectPresets",
                                "No image effect presets",
                            ));
                        } else {
                            ComboBox::new("task_image_effect_preset", "Selected preset")
                                .selected_text(selection.map_or_else(|| "None".to_owned(), name))
                                .show_ui(ui, |ui| {
                                    for index in 0..presets.len() {
                                        ui.selectable_value(
                                            &mut settings.selected_image_effect_preset,
                                            index as i32,
                                            name(index),
                                        );
                                    }
                                });
                        }
                    }
                    TaskSettingsTab::FileNaming => {
                        let field_w = (ui.available_width() - 8.0).clamp(160.0, 360.0);
                        let pat_lbl = ui.label("Pattern:");
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut task.upload_settings.name_format_pattern,
                            )
                            .desired_width(field_w),
                        )
                        .labelled_by(pat_lbl.id);
                        ui.add_space(4.0);
                        let win_lbl = ui.label("Active window pattern:");
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut task.upload_settings.name_format_pattern_active_window,
                            )
                            .desired_width(field_w),
                        )
                        .labelled_by(win_lbl.id);
                        let mut preview_ctx = NameContext {
                            window_title: Some("Notepad".to_string()),
                            process_name: Some("notepad".to_string()),
                            image_width: 1920,
                            image_height: 1080,
                            auto_increment: 1,
                            ..NameContext::default()
                        };
                        let preview = format_file_name(
                            &task.upload_settings.name_format_pattern,
                            &mut preview_ctx,
                        );
                        ui.add_space(6.0);
                        ui.colored_label(tokens.text_secondary, format!("Preview: {preview}.png"));
                    }
                    TaskSettingsTab::Capture => {
                        ui.checkbox(
                            &mut task.capture_settings.show_cursor,
                            label(
                                "TaskSettingsWindow_ShowCursorInScreenshots",
                                "Show mouse cursor in screenshots",
                            ),
                        );
                        ui.checkbox(
                            &mut task.capture_settings.capture_shadow,
                            label(
                                "TaskSettingsWindow_CaptureWindowWithShadow",
                                "Include window shadow",
                            ),
                        );
                        ui.checkbox(
                            &mut task.capture_settings.capture_client_area,
                            label(
                                "TaskSettingsWindow_CaptureClientAreaForWindowCaptures",
                                "Capture client area only",
                            ),
                        );
                        ui.add(
                            egui::Slider::new(
                                &mut task.capture_settings.screenshot_delay,
                                0.0..=15.0,
                            )
                            .text(label(
                                "TaskSettingsWindow_ScreenshotDelaySeconds",
                                "Screenshot delay (s)",
                            )),
                        );

                        ui.separator();
                        ui.heading("Screen recording");
                        let capture = &mut task.capture_settings;
                        ui.checkbox(
                            &mut capture.screen_record_show_bar,
                            "Show recording controls",
                        );
                        ui.checkbox(
                            &mut capture.screen_record_show_cursor,
                            label(
                                "TaskSettingsWindow_ShowCursorInRecording",
                                "Include the cursor",
                            ),
                        );
                        ui.checkbox(
                            &mut capture.screen_record_system_audio,
                            label(
                                "TaskSettingsWindow_NativeRecorderSystemAudio",
                                "System audio",
                            ),
                        );
                        if recording_devices.is_none()
                            || ui.button("Refresh audio devices").clicked()
                        {
                            commands.push(UiCommand::RefreshRecordingDevices);
                        }
                        ui.add_enabled_ui(capture.screen_record_system_audio, |ui| {
                            recording_device_combo(
                                ui,
                                label(
                                    "TaskSettingsWindow_NativeRecorderSystemAudioDevice",
                                    "System audio device",
                                ),
                                label(
                                    "TaskSettingsWindow_NativeRecorderDefaultSystemAudioDevice",
                                    "Default output device",
                                ),
                                label(
                                    "TaskSettingsWindow_NativeRecorderUnavailableSystemAudioDevice",
                                    "Unavailable output device",
                                ),
                                recording_devices
                                    .map_or(&[][..], |endpoints| endpoints.playback.as_slice()),
                                &mut capture.screen_record_system_audio_device_id,
                            );
                        });
                        ui.checkbox(
                            &mut capture.screen_record_microphone,
                            label("TaskSettingsWindow_NativeRecorderMicrophone", "Microphone"),
                        );
                        ui.add_enabled_ui(capture.screen_record_microphone, |ui| {
                            recording_device_combo(
                                ui,
                                label(
                                    "TaskSettingsWindow_NativeRecorderMicrophoneDevice",
                                    "Microphone device",
                                ),
                                label(
                                    "TaskSettingsWindow_NativeRecorderDefaultMicrophone",
                                    "Default microphone",
                                ),
                                label(
                                    "TaskSettingsWindow_NativeRecorderUnavailableMicrophone",
                                    "Unavailable microphone",
                                ),
                                recording_devices
                                    .map_or(&[][..], |endpoints| endpoints.microphones.as_slice()),
                                &mut capture.screen_record_microphone_device_id,
                            );
                        });
                        ui.add(
                            egui::Slider::new(&mut capture.screen_record_fps, 1..=60)
                                .text("MP4 frames per second"),
                        );
                        ui.add(
                            egui::Slider::new(&mut capture.gif_fps, 1..=50)
                                .text("GIF frames per second"),
                        );
                        ui.checkbox(
                            &mut capture.screen_record_start_delay_enabled,
                            "Start after a countdown",
                        );
                        if capture.screen_record_start_delay_enabled {
                            ui.add(
                                egui::Slider::new(
                                    &mut capture.screen_record_start_delay,
                                    0.0..=30.0,
                                )
                                .text("Countdown (seconds)"),
                            );
                        }
                        ui.checkbox(
                            &mut capture.screen_record_fixed_duration,
                            "Stop after a fixed duration",
                        );
                        if capture.screen_record_fixed_duration {
                            ui.add(
                                egui::Slider::new(
                                    &mut capture.screen_record_duration,
                                    0.1..=3600.0,
                                )
                                .text("Duration (seconds)"),
                            );
                        }
                        ui.checkbox(
                            &mut capture.screen_record_ask_confirmation_on_abort,
                            "Confirm before discarding a recording",
                        );
                    }
                    TaskSettingsTab::ImageEditor => {
                        let editor = &mut task.tools_settings.image_editor_options;
                        ui.checkbox(
                            &mut editor.show_exit_confirmation,
                            "Confirm closing an edited image",
                        );
                        ui.checkbox(
                            &mut editor.show_insert_image_dialog,
                            "Ask where to insert an image",
                        );
                        ui.checkbox(
                            &mut editor.auto_copy_image_to_clipboard,
                            "Copy image after an edit",
                        );
                    }
                    TaskSettingsTab::ScreenColorPicker => {
                        let picker = &mut task.tools_settings.screen_color_picker_options;
                        for (caption, format) in [
                            (
                                label("TaskSettingsWindow_Format", "Format"),
                                &mut picker.format,
                            ),
                            (
                                label(
                                    "TaskSettingsWindow_FormatCtrlPlusClick",
                                    "Format (Ctrl + click)",
                                ),
                                &mut picker.format_ctrl,
                            ),
                            (
                                label("TaskSettingsWindow_InfoText", "Info text"),
                                &mut picker.info_text,
                            ),
                        ] {
                            let heading = ui.label(caption);
                            ui.text_edit_singleline(format).labelled_by(heading.id);
                        }
                        ui.checkbox(
                            &mut picker.show_magnifier,
                            label("TaskSettingsWindow_ShowMagnifier", "Show magnifier"),
                        );
                    }
                    TaskSettingsTab::RegionCapture => {
                        let rc = &mut task.capture_settings.region_capture_options;
                        ui.checkbox(
                            &mut rc.quick_capture,
                            "Quick capture (finish on mouse release)",
                        );
                        ui.checkbox(
                            &mut rc.multi_region_mode,
                            "Multi-region mode (Enter to finish)",
                        );
                        ui.checkbox(&mut rc.detect_windows, "Detect window rectangles");
                        ui.checkbox(&mut rc.detect_controls, "Detect UI Automation controls");
                        ui.checkbox(
                            &mut rc.enable_animations,
                            "Enable marching ants & 200ms hover animation",
                        );
                        ui.checkbox(&mut rc.show_magnifier, "Show pixel magnifier");
                        ui.checkbox(&mut rc.use_square_magnifier, "Use square magnifier");
                        ui.checkbox(&mut rc.show_info, "Show coordinates & RGB info");
                        ui.checkbox(&mut rc.show_screen_crosshair, "Show full-screen crosshair");
                        ui.add(
                            egui::Slider::new(&mut rc.magnifier_pixel_count, 5..=31)
                                .step_by(2.0)
                                .text("Magnifier grid cells"),
                        );
                    }
                }
            });
    });

    close
}

fn tray_action_combo(ui: &mut Ui, label: &str, current: &mut HotkeyType) {
    ComboBox::from_label(label)
        .selected_text(hotkey_type_label(*current))
        .show_ui(ui, |ui| {
            for &job in &HotkeyType::ALLOWED_JOBS {
                ui.selectable_value(current, job, hotkey_type_label(job));
            }
        });
}
