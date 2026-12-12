//! Application Settings & Task Settings dialogs (`ApplicationConfig` / `TaskSettings`).

use egui::{ComboBox, RichText, ScrollArea, Ui};
use stohs_core::config::{
    ApplicationConfig, BmpBitDepth, ContentAlignment, FileExistAction, HotkeyType, ImageFormat,
    PngBitDepth, RegionDrawingShortcut, SupportedLanguage, TaskSettings, ToastClickAction,
};
use stohs_core::i18n::{LANGUAGES, configured_language, translate};
use stohs_core::name_parser::{NameContext, format_file_name};

use crate::actions::UiCommand;
use crate::hotkeys_window::job_label;
use crate::theme::{ThemeTokens, action_button, action_width};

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
    let combo = ComboBox::from_id_salt(label)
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
    let _ = ui.ctx().accesskit_node_builder(combo.id, |node| {
        node.add_action(egui::accesskit::Action::ScrollIntoView);
    });
}

fn display_language_name(
    ui: &Ui,
    language: SupportedLanguage,
    native_name: &'static str,
) -> &'static str {
    let fallback = match language {
        SupportedLanguage::Hindi => "Hindi",
        SupportedLanguage::Japanese => "Japanese",
        SupportedLanguage::Korean => "Korean",
        SupportedLanguage::SimplifiedChinese => "Simplified Chinese",
        SupportedLanguage::Thai => "Thai",
        SupportedLanguage::TraditionalChinese => "Traditional Chinese",
        _ => return native_name,
    };
    let font = egui::TextStyle::Button.resolve(ui.style());
    if ui.fonts_mut(|fonts| fonts.has_glyphs(&font, native_name)) {
        native_name
    } else {
        fallback
    }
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

    let page = egui::Frame::NONE.inner_margin(egui::Margin::same(14));
    page.show(ui, |ui| {
        close = settings_heading(
            ui,
            label(
                "MainMenuBuilder_ApplicationSettings",
                "Application settings",
            ),
            label("ApplicationSettingsWindow_Save", "Done"),
        );
        if close {
            commands.push(UiCommand::SaveConfigs);
        }
        settings_tabs(
            ui,
            tab,
            &[
                (
                    AppSettingsTab::General,
                    label("ApplicationSettingsWindow_General", "General"),
                ),
                (
                    AppSettingsTab::Paths,
                    label("ApplicationSettingsWindow_Paths", "Paths"),
                ),
                (
                    AppSettingsTab::Advanced,
                    label("ApplicationSettingsWindow_Advanced", "Advanced"),
                ),
            ],
        );
        ui.add_space(8.0);
        ui.separator();

        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| match tab {
                AppSettingsTab::General => {
                    ui.heading(label("StohsUi_Appearance", "Appearance"));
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
                        .map_or(
                            label("StohsUi_Automatic", "Automatic"),
                            |&(lang, _, name)| display_language_name(ui, lang, name),
                        );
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
                            label("StohsUi_Automatic", "Automatic"),
                        );
                        for &(lang, _, name) in LANGUAGES {
                            let name = display_language_name(ui, lang, name);
                            ui.selectable_value(&mut config.language, lang, name);
                        }
                    });
                    if config.language != previous {
                        commands.push(UiCommand::SaveConfigs);
                    }

                    ui.add_space(14.0);
                    ui.heading(label("StohsUi_StartupWindow", "Startup and window"));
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
                        label(
                            "StohsUi_WelcomeSetting",
                            "Show welcome card on empty session",
                        ),
                    );
                    ui.add_space(14.0);
                    ui.heading(label("StohsUi_History", "History"));
                    ui.checkbox(
                        &mut config.history_save_tasks,
                        label(
                            "ApplicationSettingsWindow_SaveTasksToHistory",
                            "Record saved captures in SQLite History",
                        ),
                    );

                    ui.add_space(6.0);
                    ui.label(
                        RichText::new(label("StohsUi_TrayClickActions", "Tray click actions"))
                            .strong(),
                    );
                    tray_action_combo(
                        ui,
                        language,
                        label("StohsUi_TrayLeftClick", "Left click"),
                        &mut config.tray_left_click_action,
                    );
                    tray_action_combo(
                        ui,
                        language,
                        label("StohsUi_TrayDoubleClick", "Double click"),
                        &mut config.tray_left_double_click_action,
                    );
                    tray_action_combo(
                        ui,
                        language,
                        label("StohsUi_TrayMiddleClick", "Middle click"),
                        &mut config.tray_middle_click_action,
                    );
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
                    let folder_lbl = ui.label(label("StohsUi_Folder", "Folder:"));
                    ui.add_enabled(
                        config.use_custom_screenshots_path,
                        egui::TextEdit::singleline(&mut config.custom_screenshots_path)
                            .desired_width((ui.available_width() - 8.0).clamp(160.0, 420.0)),
                    )
                    .labelled_by(folder_lbl.id);
                    ui.add_space(4.0);
                    let sub_lbl = ui.label(label("StohsUi_SubfolderPattern", "Subfolder pattern:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut config.save_image_sub_folder_pattern)
                            .desired_width((ui.available_width() - 8.0).clamp(160.0, 320.0)),
                    )
                    .labelled_by(sub_lbl.id);
                    ui.colored_label(
                        tokens.text_secondary,
                        label(
                            "StohsUi_SubfolderHint",
                            "Tokens like %y-%mo expand safely inside the screenshots folder.",
                        ),
                    );
                }
                AppSettingsTab::Advanced => {
                    ui.heading(label("StohsUi_Diagnostics", "Diagnostics"));
                    ui.checkbox(
                        &mut config.disable_logging,
                        label(
                            "StohsUi_DisableLogs",
                            "Disable diagnostic logging on next launch",
                        ),
                    );
                    ui.checkbox(
                        &mut config.auto_cleanup_log_files,
                        label(
                            "ApplicationSettingsWindow_AutomaticallyCleanupOldLogFiles",
                            "Automatically clean up old log files",
                        ),
                    );
                    if config.auto_cleanup_log_files {
                        let label = ui.label(label("StohsUi_LogsToKeep", "Log files to keep"));
                        ui.add(
                            egui::DragValue::new(&mut config.cleanup_keep_file_count)
                                .range(0..=10_000),
                        )
                        .labelled_by(label.id);
                    }
                    if ui
                        .checkbox(
                            &mut config.disable_hotkeys,
                            label("StohsUi_GlobalHotkeysOff", "Disable all global hotkeys"),
                        )
                        .changed()
                    {
                        commands.push(UiCommand::ToggleHotkeys);
                    }
                    ui.checkbox(
                        &mut config.disable_hotkeys_on_fullscreen,
                        label(
                            "StohsUi_FullscreenHotkeysOff",
                            "Disable hotkeys while fullscreen application is focused",
                        ),
                    );
                    ui.checkbox(
                        &mut config.default_clipboard_copy_image_fill_background,
                        label(
                            "StohsUi_WhiteFillDib",
                            "Fill transparent image background with white when copying DIB",
                        ),
                    );
                    ui.checkbox(
                        &mut config.use_alternative_clipboard_copy_image,
                        label(
                            "StohsUi_ClipboardPng",
                            "Write PNG format alongside DIB on clipboard (preserves alpha)",
                        ),
                    );
                    ui.checkbox(
                        &mut config.png_strip_color_space_information,
                        label(
                            "StohsUi_StripPngColor",
                            "Strip color space chunks when saving PNG",
                        ),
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

    let page = egui::Frame::NONE.inner_margin(egui::Margin::same(14));
    page.show(ui, |ui| {
        close = settings_heading(
            ui,
            label("MainMenuBuilder_TaskSettings", "Task settings"),
            label("ApplicationSettingsWindow_Save", "Done"),
        );
        if close {
            commands.push(UiCommand::SaveConfigs);
        }
        settings_tabs(
            ui,
            tab,
            &[
                (
                    TaskSettingsTab::General,
                    label("TaskSettingsWindow_General", "General & Notifications"),
                ),
                (
                    TaskSettingsTab::Image,
                    label("TaskSettingsWindow_Image", "Image"),
                ),
                (
                    TaskSettingsTab::ImageEffects,
                    label("TaskSettingsWindow_ImageEffects", "Image effects"),
                ),
                (
                    TaskSettingsTab::FileNaming,
                    label("TaskSettingsWindow_FileNaming", "File naming"),
                ),
                (
                    TaskSettingsTab::Capture,
                    label("TaskSettingsWindow_Capture", "Capture"),
                ),
                (
                    TaskSettingsTab::RegionCapture,
                    label("TaskSettingsWindow_RegionCapture", "Region capture"),
                ),
                (
                    TaskSettingsTab::ImageEditor,
                    label("TaskSettingsWindow_ImageEditor", "Image editor"),
                ),
                (
                    TaskSettingsTab::ScreenColorPicker,
                    label(
                        "TaskSettingsWindow_ScreenColorPicker",
                        "Screen color picker",
                    ),
                ),
            ],
        );
        ui.add_space(8.0);
        ui.separator();

        ScrollArea::vertical()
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
                            label(
                                "StohsUi_SuppressFullscreenToast",
                                "Suppress notifications on fullscreen app",
                            ),
                        );
                        setting_slider(
                            ui,
                            label("StohsUi_ToastDuration", "Toast duration (s)"),
                            egui::Slider::new(
                                &mut task.general_settings.toast_window_duration,
                                0.5..=10.0,
                            ),
                        );
                        setting_choice(
                            ui,
                            label("StohsUi_ToastPlacement", "Toast placement"),
                            &mut task.general_settings.toast_window_placement,
                            &[
                                ContentAlignment::BottomRight,
                                ContentAlignment::BottomLeft,
                                ContentAlignment::TopRight,
                                ContentAlignment::TopLeft,
                                ContentAlignment::MiddleCenter,
                            ],
                            |position| toast_position_label(language, position),
                        );
                        setting_choice(
                            ui,
                            label("StohsUi_ToastClick", "Toast left-click action"),
                            &mut task.general_settings.toast_window_left_click_action,
                            &[
                                ToastClickAction::None,
                                ToastClickAction::CloseNotification,
                                ToastClickAction::OpenFile,
                                ToastClickAction::OpenFolder,
                                ToastClickAction::CopyFile,
                                ToastClickAction::AnnotateImage,
                            ],
                            |action| toast_action_label(language, action),
                        );
                    }
                    TaskSettingsTab::Image => {
                        setting_choice(
                            ui,
                            label("TaskSettingsWindow_ImageFormat", "Format"),
                            &mut task.image_settings.image_format,
                            &[
                                ImageFormat::Png,
                                ImageFormat::Jpeg,
                                ImageFormat::Bmp,
                                ImageFormat::Webp,
                                ImageFormat::Gif,
                            ],
                            |format| match format {
                                ImageFormat::Png => "PNG",
                                ImageFormat::Jpeg => "JPEG",
                                ImageFormat::Bmp => "BMP",
                                ImageFormat::Webp => "WebP",
                                ImageFormat::Gif => "GIF",
                            },
                        );
                        setting_choice(
                            ui,
                            label("StohsUi_PngBitDepth", "PNG bit depth"),
                            &mut task.image_settings.image_png_bit_depth,
                            &[
                                PngBitDepth::Default,
                                PngBitDepth::Automatic,
                                PngBitDepth::Bit32,
                                PngBitDepth::Bit24,
                            ],
                            |depth| match depth {
                                PngBitDepth::Default => label("StohsUi_Default", "Default"),
                                PngBitDepth::Automatic => label("StohsUi_Automatic", "Automatic"),
                                PngBitDepth::Bit32 => "32 bit",
                                PngBitDepth::Bit24 => "24 bit",
                            },
                        );
                        setting_choice(
                            ui,
                            label("StohsUi_BmpBitDepth", "BMP bit depth"),
                            &mut task.image_settings.image_bmp_bit_depth,
                            &[
                                BmpBitDepth::Bit24,
                                BmpBitDepth::Bit32,
                                BmpBitDepth::Automatic,
                            ],
                            |depth| match depth {
                                BmpBitDepth::Bit24 => "24 bit",
                                BmpBitDepth::Bit32 => "32 bit",
                                BmpBitDepth::Automatic => label("StohsUi_Automatic", "Automatic"),
                            },
                        );
                        setting_slider(
                            ui,
                            label("StohsUi_JpegQuality", "JPEG quality"),
                            egui::Slider::new(
                                &mut task.image_settings.image_jpeg_quality,
                                10..=100,
                            ),
                        );
                        ui.checkbox(
                            &mut task.image_settings.image_auto_use_jpeg,
                            label("StohsUi_AutoJpeg", "Auto convert large images to JPEG"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut task.image_settings.image_auto_use_jpeg_size)
                                .range(64..=50_000)
                                .prefix(label("StohsUi_SizeThreshold", "Size threshold (KB): ")),
                        );
                        setting_choice(
                            ui,
                            label("TaskSettingsWindow_IfFileExists", "When file exists"),
                            &mut task.image_settings.file_exist_action,
                            &[
                                FileExistAction::Ask,
                                FileExistAction::Overwrite,
                                FileExistAction::UniqueName,
                                FileExistAction::Cancel,
                            ],
                            |action| match action {
                                FileExistAction::Ask => label("StohsUi_Ask", "Ask"),
                                FileExistAction::Overwrite => {
                                    label("FileExistWindow_Overwrite", "Overwrite")
                                }
                                FileExistAction::UniqueName => {
                                    label("FileExistWindow_UseUniqueName", "Use a unique name")
                                }
                                FileExistAction::Cancel => label("StohsUi_Cancel", "Cancel"),
                            },
                        );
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
                            let caption =
                                ui.label(label("StohsUi_PresetSelected", "Selected preset"));
                            ComboBox::from_id_salt("task_image_effect_preset")
                                .width(ui.available_width().min(272.0))
                                .selected_text(selection.map_or_else(
                                    || label("HotkeySettingsWindow_NoAction", "None").to_owned(),
                                    name,
                                ))
                                .show_ui(ui, |ui| {
                                    for index in 0..presets.len() {
                                        ui.selectable_value(
                                            &mut settings.selected_image_effect_preset,
                                            index as i32,
                                            name(index),
                                        );
                                    }
                                })
                                .response
                                .labelled_by(caption.id);
                        }
                    }
                    TaskSettingsTab::FileNaming => {
                        let field_w = (ui.available_width() - 8.0).clamp(160.0, 360.0);
                        let pat_lbl = ui.label(label("StohsUi_FilePattern", "Pattern:"));
                        ui.add(
                            egui::TextEdit::singleline(
                                &mut task.upload_settings.name_format_pattern,
                            )
                            .desired_width(field_w),
                        )
                        .labelled_by(pat_lbl.id);
                        ui.add_space(4.0);
                        let win_lbl = ui.label(label(
                            "StohsUi_ActiveWindowPattern",
                            "Active window pattern:",
                        ));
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
                        let caption = label("TaskSettingsWindow_Preview", "Preview:");
                        let extension = task.image_settings.image_format.extension();
                        ui.colored_label(
                            tokens.text_secondary,
                            format!("{caption} {preview}.{extension}"),
                        );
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
                        setting_slider(
                            ui,
                            label(
                                "TaskSettingsWindow_ScreenshotDelaySeconds",
                                "Screenshot delay (s)",
                            ),
                            egui::Slider::new(
                                &mut task.capture_settings.screenshot_delay,
                                0.0..=15.0,
                            ),
                        );

                        ui.separator();
                        ui.heading(label("StohsUi_ScreenRecording", "Screen recording"));
                        let capture = &mut task.capture_settings;
                        ui.checkbox(
                            &mut capture.screen_record_show_bar,
                            label("StohsUi_ShowRecordingControls", "Show recording controls"),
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
                            || ui
                                .button(label(
                                    "StohsUi_RefreshAudioDevices",
                                    "Refresh audio devices",
                                ))
                                .clicked()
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
                        setting_slider(
                            ui,
                            label("StohsUi_RecordFpsMp4", "MP4 frames per second"),
                            egui::Slider::new(&mut capture.screen_record_fps, 1..=60),
                        );
                        setting_slider(
                            ui,
                            label("StohsUi_RecordFpsGif", "GIF frames per second"),
                            egui::Slider::new(&mut capture.gif_fps, 1..=50),
                        );
                        ui.checkbox(
                            &mut capture.screen_record_start_delay_enabled,
                            label("StohsUi_RecordCountdown", "Start after a countdown"),
                        );
                        if capture.screen_record_start_delay_enabled {
                            setting_slider(
                                ui,
                                label("StohsUi_CountdownSeconds", "Countdown (seconds)"),
                                egui::Slider::new(
                                    &mut capture.screen_record_start_delay,
                                    0.0..=30.0,
                                ),
                            );
                        }
                        ui.checkbox(
                            &mut capture.screen_record_fixed_duration,
                            label("StohsUi_RecordFixedDuration", "Stop after a fixed duration"),
                        );
                        if capture.screen_record_fixed_duration {
                            setting_slider(
                                ui,
                                label("StohsUi_RecordDuration", "Duration (seconds)"),
                                egui::Slider::new(
                                    &mut capture.screen_record_duration,
                                    0.1..=3600.0,
                                ),
                            );
                        }
                        ui.checkbox(
                            &mut capture.screen_record_ask_confirmation_on_abort,
                            label(
                                "StohsUi_RecordConfirmAbort",
                                "Confirm before discarding a recording",
                            ),
                        );
                    }
                    TaskSettingsTab::ImageEditor => {
                        let editor = &mut task.tools_settings.image_editor_options;
                        ui.checkbox(
                            &mut editor.show_exit_confirmation,
                            label(
                                "StohsUi_EditorConfirmClose",
                                "Confirm closing an edited image",
                            ),
                        );
                        ui.checkbox(
                            &mut editor.show_insert_image_dialog,
                            label("StohsUi_EditorAskInsert", "Ask where to insert an image"),
                        );
                        ui.checkbox(
                            &mut editor.auto_copy_image_to_clipboard,
                            label("StohsUi_EditorAutoCopy", "Copy image after an edit"),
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
                            label(
                                "StohsUi_RegionQuickCapture",
                                "Quick capture (finish on mouse release)",
                            ),
                        );
                        ui.checkbox(
                            &mut rc.multi_region_mode,
                            label(
                                "StohsUi_RegionMultiple",
                                "Multi-region mode (Enter to finish)",
                            ),
                        );
                        let vietnamese = language == SupportedLanguage::Vietnamese;
                        let heading = if vietnamese {
                            "Phím tắt thanh vẽ"
                        } else {
                            "Drawing shortcuts"
                        };
                        ui.collapsing(heading, |ui| {
                            egui::Grid::new("region_drawing_shortcuts").show(ui, |ui| {
                                for action in RegionDrawingShortcut::ALL {
                                    let keys = rc.drawing_shortcuts.keys();
                                    let current = keys[action as usize];
                                    let caption = ui.label(action.label(vietnamese));
                                    let combo = ComboBox::from_id_salt(action as usize)
                                        .width(56.0)
                                        .selected_text(current.to_string())
                                        .show_ui(ui, |ui| {
                                            for key in 'A'..='Z' {
                                                if key == 'C'
                                                    || (key != current && keys.contains(&key))
                                                {
                                                    continue;
                                                }
                                                if ui
                                                    .selectable_label(
                                                        key == current,
                                                        key.to_string(),
                                                    )
                                                    .clicked()
                                                {
                                                    rc.drawing_shortcuts.set(action, key);
                                                }
                                            }
                                        })
                                        .response
                                        .labelled_by(caption.id);
                                    let _ = ui.ctx().accesskit_node_builder(combo.id, |node| {
                                        node.add_action(egui::accesskit::Action::ScrollIntoView);
                                    });
                                    ui.end_row();
                                }
                            });
                        });
                        ui.checkbox(
                            &mut rc.detect_windows,
                            label("StohsUi_RegionDetectWindows", "Detect window rectangles"),
                        );
                        ui.checkbox(
                            &mut rc.detect_controls,
                            label(
                                "StohsUi_RegionDetectControls",
                                "Detect UI Automation controls",
                            ),
                        );
                        ui.checkbox(
                            &mut rc.enable_animations,
                            label(
                                "StohsUi_RegionAnimateBounds",
                                "Enable marching ants & 200ms hover animation",
                            ),
                        );
                        ui.checkbox(
                            &mut rc.show_magnifier,
                            label("StohsUi_RegionMagnifyPixels", "Show pixel magnifier"),
                        );
                        ui.checkbox(
                            &mut rc.use_square_magnifier,
                            label("StohsUi_RegionSquareMagnifier", "Use square magnifier"),
                        );
                        ui.checkbox(
                            &mut rc.show_info,
                            label("StohsUi_RegionPositionColor", "Show coordinates & RGB info"),
                        );
                        ui.checkbox(
                            &mut rc.show_screen_crosshair,
                            label("StohsUi_RegionCrosshair", "Show full-screen crosshair"),
                        );
                        setting_slider(
                            ui,
                            label("StohsUi_RegionMagnifierCells", "Magnifier grid cells"),
                            egui::Slider::new(&mut rc.magnifier_pixel_count, 5..=31).step_by(2.0),
                        );
                    }
                }
            });
    });

    close
}

fn tray_action_combo(
    ui: &mut Ui,
    language: SupportedLanguage,
    label: &str,
    current: &mut HotkeyType,
) {
    ComboBox::from_label(label)
        .selected_text(job_label(language, *current))
        .show_ui(ui, |ui| {
            for &job in &HotkeyType::ALLOWED_JOBS {
                ui.selectable_value(current, job, job_label(language, job));
            }
        });
}

fn settings_heading(ui: &mut Ui, title: &str, done: &str) -> bool {
    ui.spacing_mut().interact_size.y = 44.0;
    let close = ui
        .horizontal_wrapped(|ui| {
            ui.heading(
                RichText::new(title.trim_end_matches(['.', '…']))
                    .size(24.0)
                    .strong(),
            );
            ui.add_space(5.0);
            let width = action_width(ui, 1);
            action_button(ui, done, width, true).clicked()
        })
        .inner;
    ui.add_space(8.0);
    close
}

fn settings_tabs<T: Copy + PartialEq>(ui: &mut Ui, current: &mut T, tabs: &[(T, &str)]) {
    let columns = if tabs.len() <= 3 {
        tabs.len()
    } else if ui.available_width() >= 620.0 {
        4
    } else {
        2
    };
    let width = action_width(ui, columns as u8);
    for row in tabs.chunks(columns) {
        ui.horizontal(|ui| {
            for &(tab, label) in row {
                if ui
                    .add_sized(
                        egui::vec2(width, 44.0),
                        egui::Button::selectable(tab == *current, label)
                            .corner_radius(8.0)
                            .wrap(),
                    )
                    .on_hover_text(label)
                    .clicked()
                {
                    *current = tab;
                }
            }
        });
    }
}

fn setting_choice<T: Copy + PartialEq>(
    ui: &mut Ui,
    caption: &str,
    current: &mut T,
    choices: &[T],
    label: impl Fn(T) -> &'static str,
) {
    let field = ui.label(caption);
    ComboBox::from_id_salt(caption)
        .width(ui.available_width().min(272.0))
        .selected_text(label(*current))
        .show_ui(ui, |ui| {
            for &choice in choices {
                ui.selectable_value(current, choice, label(choice));
            }
        })
        .response
        .labelled_by(field.id);
}

fn setting_slider(ui: &mut Ui, caption: &str, slider: egui::Slider<'_>) {
    let field = ui.label(caption);
    ui.add(slider).labelled_by(field.id);
}

fn toast_position_label(language: SupportedLanguage, position: ContentAlignment) -> &'static str {
    let (key, text) = match position {
        ContentAlignment::TopLeft => ("StohsUi_TopLeft", "Top left"),
        ContentAlignment::TopCenter => ("StohsUi_TopCenter", "Top center"),
        ContentAlignment::TopRight => ("StohsUi_TopRight", "Top right"),
        ContentAlignment::MiddleLeft => ("StohsUi_MiddleLeft", "Middle left"),
        ContentAlignment::MiddleCenter => ("StohsUi_Center", "Center"),
        ContentAlignment::MiddleRight => ("StohsUi_MiddleRight", "Middle right"),
        ContentAlignment::BottomLeft => ("StohsUi_BottomLeft", "Bottom left"),
        ContentAlignment::BottomCenter => ("StohsUi_BottomCenter", "Bottom center"),
        ContentAlignment::BottomRight => ("StohsUi_BottomRight", "Bottom right"),
    };
    translate(language, key, text)
}

fn toast_action_label(language: SupportedLanguage, action: ToastClickAction) -> &'static str {
    let (key, text) = match action {
        ToastClickAction::OpenUrl => ("StohsUi_LegacyOpenUrl", "Legacy URL action"),
        ToastClickAction::CloseNotification => ("StohsUi_Close", "Close"),
        ToastClickAction::AnnotateImage => ("HotkeySettingsWindow_Annotate", "Annotate image"),
        ToastClickAction::CopyImageToClipboard => ("StohsUi_CopyImage", "Copy image"),
        ToastClickAction::CopyFile => ("HotkeySettingsWindow_CopyFile", "Copy file"),
        ToastClickAction::CopyFilePath => ("HotkeySettingsWindow_CopyPath", "Copy file path"),
        ToastClickAction::OpenFolder => ("StohsUi_OpenFolder", "Open folder"),
        ToastClickAction::OpenFile => ("StohsUi_OpenFile", "Open file"),
        ToastClickAction::PinToScreen => ("StohsUi_PinToScreen", "Pin to screen"),
        ToastClickAction::None => ("HotkeySettingsWindow_NoAction", "None"),
    };
    translate(language, key, text)
}
