//! Simplified Stohs Main Window (`MainMenuBuilder.cs` + `simplified-ui.md` + `removed-capture-features.md` parity).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, HotkeyType, HotkeysConfig, InputKey, SupportedLanguage,
};
use stohs_core::history::HistoryItem;
use stohs_core::i18n::{configured_language, translate};

use crate::about::show_about_panel;
use crate::actions::{
    MainWindowDialog, MonitorMenuItem, RecentCaptureCard, UiCommand, WindowMenuItem,
};
use crate::history_window::{HistoryViewState, show_history_panel};
use crate::hotkeys_window::{HotkeySettingsViewState, show_hotkey_settings};
use crate::icons::{UiIcon, draw_stohs_brand_mark, icon_button};
use crate::settings::{
    AppSettingsTab, RecordingDevices, TaskSettingsTab, show_application_settings,
    show_task_settings,
};
use crate::theme::{ThemeTokens, primary_button, rgba_to_color_image, section_card_frame};
use crate::{after_capture_task_label, hotkey_type_label};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavFlyout {
    None,
    Capture,
    AfterCapture,
    Tools,
}

/// Pure stateful view model & renderer for the Stohs Main Window.
pub struct MainWindowView {
    pub config: ApplicationConfig,
    pub system_language: SupportedLanguage,
    pub hotkeys: HotkeysConfig,
    pub autostart_enabled: bool,
    pub autostart_note: Option<String>,
    pub recording_active: bool,
    pub session_cards: Vec<RecentCaptureCard>,
    pub history_items: Vec<HistoryItem>,
    pub windows_menu: Vec<WindowMenuItem>,
    pub monitors_menu: Vec<MonitorMenuItem>,
    pub recording_devices: Option<RecordingDevices>,
    pub active_dialog: MainWindowDialog,
    selected_card_ids: Vec<u64>,
    pub commands: Vec<UiCommand>,
    flyout: NavFlyout,
    app_settings_tab: AppSettingsTab,
    task_settings_tab: TaskSettingsTab,
    hotkey_state: HotkeySettingsViewState,
    pub history_state: HistoryViewState,
    card_textures: HashMap<u64, TextureHandle>,
    picked_color_preview: [u8; 3],
}

impl MainWindowView {
    pub fn new(config: ApplicationConfig, hotkeys: HotkeysConfig, autostart_enabled: bool) -> Self {
        Self {
            config,
            system_language: SupportedLanguage::English,
            hotkeys,
            autostart_enabled,
            autostart_note: None,
            recording_active: false,
            session_cards: Vec::new(),
            history_items: Vec::new(),
            windows_menu: Vec::new(),
            monitors_menu: Vec::new(),
            recording_devices: None,
            active_dialog: MainWindowDialog::None,
            selected_card_ids: Vec::new(),
            commands: Vec::new(),
            flyout: NavFlyout::None,
            app_settings_tab: AppSettingsTab::default(),
            task_settings_tab: TaskSettingsTab::default(),
            hotkey_state: HotkeySettingsViewState::default(),
            history_state: HistoryViewState::default(),
            card_textures: HashMap::new(),
            picked_color_preview: [0, 120, 212],
        }
    }

    pub fn push_capture_card(&mut self, card: RecentCaptureCard) {
        self.selected_card_ids.clear();
        self.selected_card_ids.push(card.card_id);
        if self.config.show_most_recent_task_first {
            self.session_cards.insert(0, card);
        } else {
            self.session_cards.push(card);
        }
    }

    pub fn remove_capture_card(&mut self, card_id: u64) {
        self.session_cards.retain(|c| c.card_id != card_id);
        self.card_textures.remove(&card_id);
        let removed_selection = self.selected_card_ids.contains(&card_id);
        self.selected_card_ids.retain(|id| *id != card_id);
        if removed_selection
            && self.selected_card_ids.is_empty()
            && let Some(first) = self.session_cards.first()
        {
            self.selected_card_ids.push(first.card_id);
        }
    }

    pub fn clear_cards(&mut self) {
        self.session_cards.clear();
        self.card_textures.clear();
        self.selected_card_ids.clear();
    }

    pub fn finish_hotkey_capture(&mut self, key: InputKey, win: bool) -> Option<UiCommand> {
        if self.active_dialog == MainWindowDialog::HotkeySettings {
            self.hotkey_state.finish_binding(key, win)
        } else {
            None
        }
    }

    pub fn set_hotkey_binding_error(&mut self, message: Option<&'static str>) {
        self.hotkey_state.binding_error = message;
    }

    pub fn render(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
        let tokens = ThemeTokens::for_ui(ui);
        let compact = ui.available_width() < 620.0;

        // 1. Simplified 9-item left navigation (`MainMenuBuilder.BuildNavigation`)
        egui::Panel::left("stohs_main_nav")
            .exact_size(if compact { 60.0 } else { 214.0 })
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                let hk_label = if self.config.disable_hotkeys {
                    "Hotkeys off"
                } else {
                    "Hotkeys on"
                };
                let toggle_hotkeys = if compact {
                    nav_button(ui, UiIcon::Hotkeys, "stohs_hotkey_toggle", hk_label, false)
                        .clicked()
                } else {
                    ui.horizontal(|ui| {
                        let (logo_rect, _) =
                            ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
                        if ui.is_rect_visible(logo_rect) {
                            draw_stohs_brand_mark(ui.painter(), logo_rect);
                        }
                        ui.heading("Stohs");
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.small_button(hk_label).clicked()
                        })
                        .inner
                    })
                    .inner
                };
                if toggle_hotkeys {
                    self.config.disable_hotkeys = !self.config.disable_hotkeys;
                    self.commands.push(UiCommand::ToggleHotkeys);
                }
                ui.separator();

                ScrollArea::vertical().show(ui, |ui| {
                    // 1. Capture
                    if nav_button(
                        ui,
                        UiIcon::Capture,
                        "MainMenuBuilder_Capture",
                        label("MainMenuBuilder_Capture", "Capture"),
                        self.flyout == NavFlyout::Capture,
                    )
                    .clicked()
                    {
                        self.flyout = if self.flyout == NavFlyout::Capture {
                            NavFlyout::None
                        } else {
                            self.active_dialog = MainWindowDialog::None;
                            self.commands.push(UiCommand::RefreshCaptureTargets);
                            NavFlyout::Capture
                        };
                    }
                    // 2. After capture tasks
                    if nav_button(
                        ui,
                        UiIcon::AfterCapture,
                        "MainMenuBuilder_AfterCaptureTasks",
                        label("MainMenuBuilder_AfterCaptureTasks", "After capture tasks"),
                        self.flyout == NavFlyout::AfterCapture,
                    )
                    .clicked()
                    {
                        self.flyout = if self.flyout == NavFlyout::AfterCapture {
                            NavFlyout::None
                        } else {
                            self.active_dialog = MainWindowDialog::None;
                            NavFlyout::AfterCapture
                        };
                    }
                    // 3. Tools
                    if nav_button(
                        ui,
                        UiIcon::Tools,
                        "MainMenuBuilder_Tools",
                        label("MainMenuBuilder_Tools", "Tools"),
                        self.flyout == NavFlyout::Tools,
                    )
                    .clicked()
                    {
                        self.flyout = if self.flyout == NavFlyout::Tools {
                            NavFlyout::None
                        } else {
                            self.active_dialog = MainWindowDialog::None;
                            NavFlyout::Tools
                        };
                    }
                    // 4. History
                    if nav_button(
                        ui,
                        UiIcon::History,
                        "MainMenuBuilder_History",
                        label("MainMenuBuilder_History", "History"),
                        self.active_dialog == MainWindowDialog::History,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::History;
                        self.commands.push(UiCommand::RefreshHistory);
                    }
                    // 5. Screenshots folder
                    if nav_button(
                        ui,
                        UiIcon::Folder,
                        "MainMenuBuilder_ScreenshotsFolder",
                        label("MainMenuBuilder_ScreenshotsFolder", "Screenshots folder"),
                        false,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.commands.push(UiCommand::OpenScreenshotsFolder);
                    }

                    ui.separator();

                    // 6. Application settings
                    if nav_button(
                        ui,
                        UiIcon::AppSettings,
                        "MainMenuBuilder_ApplicationSettings",
                        label(
                            "MainMenuBuilder_ApplicationSettings",
                            "Application settings",
                        ),
                        self.active_dialog == MainWindowDialog::ApplicationSettings,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::ApplicationSettings;
                    }
                    // 7. Task settings
                    if nav_button(
                        ui,
                        UiIcon::TaskSettings,
                        "MainMenuBuilder_TaskSettings",
                        label("MainMenuBuilder_TaskSettings", "Task settings"),
                        self.active_dialog == MainWindowDialog::TaskSettings,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::TaskSettings;
                    }
                    // 8. Hotkey settings
                    if nav_button(
                        ui,
                        UiIcon::Hotkeys,
                        "MainMenuBuilder_HotkeySettings",
                        label("MainMenuBuilder_HotkeySettings", "Hotkey settings"),
                        self.active_dialog == MainWindowDialog::HotkeySettings,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::HotkeySettings;
                    }

                    ui.separator();

                    // 9. About
                    if nav_button(
                        ui,
                        UiIcon::About,
                        "MainMenuBuilder_About",
                        label("MainMenuBuilder_About", "About"),
                        self.active_dialog == MainWindowDialog::About,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::About;
                    }
                });
            });

        // 2. Central workspace area
        egui::CentralPanel::default().show(ui, |ui| {
            // Optional active flyout drawer from Capture / After capture tasks / Tools
            match self.flyout {
                NavFlyout::Capture => {
                    self.render_capture_flyout(ui);
                    ui.add_space(8.0);
                }
                NavFlyout::AfterCapture => {
                    self.render_after_capture_flyout(ui);
                    ui.add_space(8.0);
                }
                NavFlyout::Tools => {
                    self.render_tools_flyout(ui);
                    ui.add_space(8.0);
                }
                NavFlyout::None => {}
            }

            // Route modal/inline sub-views cleanly inside CentralPanel
            match self.active_dialog {
                MainWindowDialog::ApplicationSettings => {
                    if show_application_settings(
                        ui,
                        &mut self.config,
                        self.system_language,
                        &mut self.app_settings_tab,
                        &mut self.autostart_enabled,
                        self.autostart_note.as_deref(),
                        &mut self.commands,
                    ) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::TaskSettings => {
                    if show_task_settings(
                        ui,
                        &mut self.config.default_task_settings,
                        language,
                        &mut self.task_settings_tab,
                        self.recording_devices.as_ref(),
                        &mut self.commands,
                    ) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::HotkeySettings => {
                    if show_hotkey_settings(
                        ui,
                        &mut self.hotkeys,
                        &mut self.hotkey_state,
                        &mut self.commands,
                    ) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::History => {
                    if show_history_panel(
                        ui,
                        &self.history_items,
                        &mut self.history_state,
                        &mut self.commands,
                    ) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::About => {
                    if show_about_panel(ui) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::ColorPicker => {
                    self.render_color_picker_dialog(ui);
                    return;
                }
                MainWindowDialog::None => {}
            }

            // Optional Start screen welcome banner (only shown when enabled and before dismissal)
            if self.config.show_start_screen {
                section_card_frame(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(RichText::new("Welcome to Stohs").strong());
                            ui.colored_label(
                                tokens.text_secondary,
                                "Press Ctrl+Print Screen or click Region to capture, annotate, copy, or save.",
                            );
                        });
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui.button("Dismiss").clicked() {
                                self.config.show_start_screen = false;
                                self.commands.push(UiCommand::SaveConfigs);
                            }
                        });
                    });
                });
                ui.add_space(8.0);
            }

            // Capture header card (hidden when Capture flyout drawer is expanded so Capture isn't duplicated)
            if self.flyout != NavFlyout::Capture {
                section_card_frame(ui).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(label("MainMenuBuilder_Capture", "Capture")).strong());
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let cursor_on =
                                &mut self.config.default_task_settings.capture_settings.show_cursor;
                            if ui.checkbox(cursor_on, label("MainMenuBuilder_ShowCursor", "Cursor")).changed() {
                                self.commands.push(UiCommand::SaveConfigs);
                            }
                        });
                    });
                    ui.add_space(6.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                        if icon_button(
                            ui,
                            UiIcon::Region,
                            label("MainMenuBuilder_Region", "Region"),
                            None,
                            30.0,
                            tokens.accent,
                            tokens.accent_fg,
                            Stroke::new(1.0, tokens.accent),
                            true,
                        )
                        .clicked()
                        {
                            self.commands.push(UiCommand::CaptureRegion);
                        }
                        if secondary_capture_button(ui, UiIcon::Window, label("MainMenuBuilder_Window", "Window")).clicked() {
                            self.flyout = NavFlyout::Capture;
                            self.commands.push(UiCommand::RefreshCaptureTargets);
                        }
                        if secondary_capture_button(ui, UiIcon::Monitor, label("MainMenuBuilder_Monitor", "Monitor")).clicked() {
                            self.commands.push(UiCommand::CaptureMonitor {
                                monitor_index: None,
                            });
                        }
                        if secondary_capture_button(ui, UiIcon::Record, label("MainMenuBuilder_ScreenRecording", "Screen recording"))
                            .clicked()
                        {
                            self.commands.push(UiCommand::StartScreenRecording);
                        }
                        let gif_label = if self.recording_active { "Stop recording" } else { "GIF" };
                        if secondary_capture_button(ui, UiIcon::Gif, gif_label).clicked() {
                            self.commands.push(UiCommand::StartScreenRecordingGif);
                        }
                    });
                });

                ui.add_space(10.0);
            }

            if self.session_cards.is_empty() {
                // Empty state: Stohs hotkeys panel listing only allowed active shortcuts
                section_card_frame(ui).show(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.heading(label("MainWindow_StohsHotkeys", "Stohs hotkeys"));
                    ui.add_space(4.0);
                    ui.colored_label(
                        tokens.text_secondary,
                        "No captures in this session yet. Use a shortcut below or click Region above.",
                    );
                    ui.add_space(10.0);

                    let visible: Vec<_> = self
                        .hotkeys
                        .hotkeys
                        .iter()
                        .filter(|hk| !hk.task_settings.job.is_hidden() && hk.task_settings.job != HotkeyType::None)
                        .collect();

                    if visible.is_empty() {
                        ui.label("No active capture hotkeys configured.");
                    } else {
                        for hk in visible {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(
                                    RichText::new(hk.hotkey_info.hotkey.to_string())
                                        .monospace()
                                        .strong(),
                                );
                                ui.colored_label(
                                    tokens.text_secondary,
                                    format!("— {}", hotkey_type_label(hk.task_settings.job)),
                                );
                            });
                        }
                    }
                });
            } else {
                self.render_thumbnail_gallery(ui);
            }
        });
    }

    fn render_capture_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english);

        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(
                        label("MainMenuBuilder_Capture", "Capture menu")
                            .trim_end_matches(['.', '…']),
                    )
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(
                    ui,
                    label("MainMenuBuilder_Region", "Region capture").trim_end_matches(['.', '…']),
                )
                .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::CaptureRegion);
                }
                ui.menu_button(
                    label("MainMenuBuilder_Window", "Window list").trim_end_matches(['.', '…']),
                    |ui| {
                        if self.windows_menu.is_empty() {
                            ui.label("No windows available");
                        }
                        for w in &self.windows_menu {
                            if ui.button(&w.title).clicked() {
                                ui.close();
                                self.flyout = NavFlyout::None;
                                self.commands
                                    .push(UiCommand::CaptureWindow { hwnd: w.hwnd });
                            }
                        }
                    },
                );
                ui.menu_button(
                    label("MainMenuBuilder_Monitor", "Monitor list").trim_end_matches(['.', '…']),
                    |ui| {
                        if ui.button("Monitor at cursor").clicked() {
                            ui.close();
                            self.flyout = NavFlyout::None;
                            self.commands.push(UiCommand::CaptureMonitor {
                                monitor_index: None,
                            });
                        }
                        for m in &self.monitors_menu {
                            if ui.button(&m.label).clicked() {
                                ui.close();
                                self.flyout = NavFlyout::None;
                                self.commands.push(UiCommand::CaptureMonitor {
                                    monitor_index: Some(m.index),
                                });
                            }
                        }
                    },
                );
                if ui
                    .button(
                        label("MainMenuBuilder_ScreenRecording", "Screen recording...")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::StartScreenRecording);
                }
                if ui
                    .button(
                        label(
                            "MainMenuBuilder_ScreenRecordingGif",
                            "Screen recording (GIF)...",
                        )
                        .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::StartScreenRecordingGif);
                }
                if ui
                    .button(
                        label("MainMenuBuilder_ScrollingCapture", "Scrolling capture")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::ScrollingCapture);
                }
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .checkbox(
                        &mut self
                            .config
                            .default_task_settings
                            .capture_settings
                            .show_cursor,
                        label("MainMenuBuilder_ShowCursor", "Show cursor"),
                    )
                    .changed()
                {
                    self.commands.push(UiCommand::SaveConfigs);
                }
                ui.separator();
                let delay_lbl = ui.label(label(
                    "TaskSettingsWindow_ScreenshotDelaySeconds",
                    "Screenshot delay (s):",
                ));
                if ui
                    .add(
                        egui::DragValue::new(
                            &mut self
                                .config
                                .default_task_settings
                                .capture_settings
                                .screenshot_delay,
                        )
                        .range(0.0..=15.0)
                        .speed(0.5),
                    )
                    .labelled_by(delay_lbl.id)
                    .changed()
                {
                    self.commands.push(UiCommand::SaveConfigs);
                }
            });
        });
    }

    fn render_after_capture_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english);

        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(
                        label("MainMenuBuilder_AfterCaptureTasks", "After capture tasks")
                            .trim_end_matches(['.', '…']),
                    )
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                let job = &mut self.config.default_task_settings.after_capture_job;
                for &flag in &AfterCaptureTasks::SCREENSHOT_UI_TASKS {
                    let mut checked = job.contains(flag);
                    if ui
                        .checkbox(&mut checked, after_capture_task_label(flag))
                        .changed()
                    {
                        if checked {
                            job.insert(flag);
                        } else {
                            job.remove(flag);
                        }
                        self.commands.push(UiCommand::SaveConfigs);
                    }
                }
            });
        });
    }

    fn render_tools_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english);

        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(
                        label("MainMenuBuilder_Tools", "Tools").trim_end_matches(['.', '…']),
                    )
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui
                    .button(
                        label("MainMenuBuilder_ImageEditor", "Image editor")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenImageEditorEmpty);
                }
                if ui
                    .button(
                        label("MainMenuBuilder_PhotoEditor", "Photo editor")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenPhotoEditor);
                }
                if ui.button("Edit image from clipboard").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenImageEditorClipboard);
                }
                if ui
                    .button(
                        label("MainMenuBuilder_ScreenColorPicker", "Screen color picker")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenScreenColorPicker);
                }
                if ui
                    .button(
                        label("MainMenuBuilder_ColorPicker", "Color picker")
                            .trim_end_matches(['.', '…']),
                    )
                    .clicked()
                {
                    self.flyout = NavFlyout::None;
                    self.active_dialog = MainWindowDialog::ColorPicker;
                }
                if ui.button("Pin from clipboard").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::PinFromClipboard);
                }
            });
        });
    }

    fn render_color_picker_dialog(&mut self, ui: &mut Ui) {
        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.heading("Color picker");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if primary_button(ui, "Close").clicked() {
                        self.active_dialog = MainWindowDialog::None;
                    }
                });
            });
            ui.separator();
            let mut c32 = Color32::from_rgb(
                self.picked_color_preview[0],
                self.picked_color_preview[1],
                self.picked_color_preview[2],
            );
            egui::color_picker::color_picker_color32(
                ui,
                &mut c32,
                egui::color_picker::Alpha::Opaque,
            );
            let srgba = [c32.r(), c32.g(), c32.b()];
            self.picked_color_preview = srgba;
            let hex = format!("#{:02X}{:02X}{:02X}", srgba[0], srgba[1], srgba[2]);
            ui.horizontal_wrapped(|ui| {
                ui.label(format!(
                    "RGB: {}, {}, {}   Hex: {hex}",
                    srgba[0], srgba[1], srgba[2]
                ));
                if ui.button("Copy hex").clicked() {
                    self.commands.push(UiCommand::CopyText(hex));
                }
                if ui.button("Pick from screen").clicked() {
                    self.commands.push(UiCommand::OpenScreenColorPicker);
                }
            });
        });
    }

    fn render_thumbnail_gallery(&mut self, ui: &mut Ui) {
        let tokens = ThemeTokens::for_ui(ui);
        let mut resident_cards = HashSet::new();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(format!("Recent captures ({})", self.session_cards.len())).strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Clear session").clicked() {
                    self.commands.push(UiCommand::ClearSessionCards);
                }
            });
        });
        ui.add_space(4.0);

        ScrollArea::vertical().show(ui, |ui| {
            let gap = 10.0;
            let avail_w = (ui.available_width() - 4.0).max(200.0);
            let cols = ((avail_w + gap) / (216.0 + gap)).floor().clamp(1.0, 4.0) as usize;
            let card_outer_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32).floor();
            let card_inner_w = (card_outer_w - 20.0).max(150.0);
            let thumb_box_h = 122.0;

            for row in self.session_cards.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for card in row {
                        let card_id = card.card_id;
                        let (w, h) = (card.width, card.height);
                        let file_path = card.file_path.as_ref();
                        ui.push_id(card_id, |ui| {
                            let is_selected = self.selected_card_ids.contains(&card_id);
                            let frame = egui::Frame::NONE
                                .fill(tokens.bg_card)
                                .stroke(Stroke::new(
                                    if is_selected { 2.0 } else { 1.0 },
                                    if is_selected {
                                        tokens.accent
                                    } else {
                                        tokens.border_hairline
                                    },
                                ))
                                .corner_radius(CornerRadius::same(8))
                                .inner_margin(egui::Margin::same(10));

                            let thumbnail = frame.show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(card_inner_w);
                                    let (stage_rect, _) = ui.allocate_exact_size(
                                        egui::vec2(card_inner_w, thumb_box_h),
                                        Sense::hover(),
                                    );
                                    ui.painter().rect(
                                        stage_rect,
                                        CornerRadius::same(5),
                                        tokens.bg_nav,
                                        Stroke::new(1.0, tokens.border_hairline),
                                        egui::StrokeKind::Inside,
                                    );
                                    if let Some(img) = &card.thumbnail
                                        && ui.clip_rect().expand(thumb_box_h).intersects(stage_rect)
                                    {
                                        resident_cards.insert(card_id);
                                        let tex = self.card_textures.entry(card_id).or_insert_with(
                                            || {
                                                ui.ctx().load_texture(
                                                    format!("stohs_card_{card_id}"),
                                                    Arc::new(rgba_to_color_image(img)),
                                                    TextureOptions::LINEAR,
                                                )
                                            },
                                        );
                                        let aspect = img.width as f32 / (img.height.max(1) as f32);
                                        let pad = 4.0;
                                        let max_w = (card_inner_w - pad * 2.0).max(16.0);
                                        let max_h = (thumb_box_h - pad * 2.0).max(16.0);
                                        let (dw, dh) = if max_w / max_h > aspect {
                                            (max_h * aspect, max_h)
                                        } else {
                                            (max_w, max_w / aspect.max(0.01))
                                        };
                                        let img_rect = egui::Rect::from_center_size(
                                            stage_rect.center(),
                                            egui::vec2(dw, dh),
                                        );
                                        ui.painter().image(
                                            tex.id(),
                                            img_rect,
                                            egui::Rect::from_min_max(
                                                egui::pos2(0.0, 0.0),
                                                egui::pos2(1.0, 1.0),
                                            ),
                                            Color32::WHITE,
                                        );
                                    }
                                    ui.add_space(6.0);
                                    ui.add(
                                        egui::Label::new(RichText::new(&card.file_name).strong())
                                            .truncate(),
                                    );
                                    ui.colored_label(
                                        tokens.text_secondary,
                                        RichText::new(format!("{w} × {h}")).small(),
                                    );
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        if let Some(p) = file_path {
                                            if ui.small_button("Edit").clicked() {
                                                self.commands.push(UiCommand::OpenImageEditorFile(
                                                    p.clone(),
                                                ));
                                            }
                                            if ui.small_button("Copy").clicked() {
                                                self.commands
                                                    .push(UiCommand::CopyImageFromFile(p.clone()));
                                            }
                                            if ui.small_button("Pin").clicked() {
                                                self.commands.push(UiCommand::PinFile(p.clone()));
                                            }
                                        }
                                    });
                                    stage_rect
                                })
                                .inner
                            });

                            let resp = ui.interact(
                                thumbnail.inner,
                                ui.make_persistent_id(("card_click", card_id)),
                                Sense::click_and_drag(),
                            );
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    format!("Select {}", card.file_name),
                                )
                            });
                            let _ = ui.ctx().accesskit_node_builder(resp.id, |node| {
                                node.set_author_id(format!("recent-capture-{card_id}"));
                            });
                            if let Some(path) = file_path {
                                resp.dnd_set_drag_payload(path.clone());
                            }
                            if resp.clicked() {
                                let additive = ui.input(|input| {
                                    input
                                        .events
                                        .iter()
                                        .rev()
                                        .find_map(|event| match event {
                                            egui::Event::PointerButton {
                                                pos,
                                                button: egui::PointerButton::Primary,
                                                pressed: false,
                                                modifiers,
                                            } if resp.rect.contains(*pos) => {
                                                Some(modifiers.command)
                                            }
                                            _ => None,
                                        })
                                        .unwrap_or(input.modifiers.command)
                                });
                                if additive {
                                    if is_selected {
                                        self.selected_card_ids.retain(|id| *id != card_id);
                                    } else {
                                        self.selected_card_ids.push(card_id);
                                    }
                                } else {
                                    self.selected_card_ids.clear();
                                    self.selected_card_ids.push(card_id);
                                }
                            }
                            if resp.double_clicked()
                                && let Some(p) = file_path
                            {
                                self.commands.push(UiCommand::OpenFile(p.clone()));
                            }
                            if let Some(p) = file_path {
                                if let Some(source) = resp.dnd_hover_payload::<std::path::PathBuf>()
                                    && source.as_path() != p.as_path()
                                {
                                    let horizontal = ui
                                        .input(|i| i.pointer.hover_pos())
                                        .is_some_and(|pos| pos.x >= resp.rect.center().x);
                                    let text = if horizontal {
                                        "Combine horizontally"
                                    } else {
                                        "Combine vertically"
                                    };
                                    let target = egui::Rect::from_center_size(
                                        resp.rect.center(),
                                        egui::vec2(resp.rect.width() - 12.0, 28.0),
                                    );
                                    ui.painter().rect_filled(
                                        target,
                                        CornerRadius::same(5),
                                        tokens.accent,
                                    );
                                    ui.painter().text(
                                        target.center(),
                                        egui::Align2::CENTER_CENTER,
                                        text,
                                        egui::TextStyle::Body.resolve(ui.style()),
                                        tokens.accent_fg,
                                    );
                                }
                                if let Some(source) =
                                    resp.dnd_release_payload::<std::path::PathBuf>()
                                    && source.as_path() != p.as_path()
                                {
                                    let horizontal = ui
                                        .input(|i| i.pointer.interact_pos())
                                        .is_some_and(|pos| pos.x >= resp.rect.center().x);
                                    self.commands.push(UiCommand::CombineCaptures {
                                        files: vec![source.as_ref().clone(), p.clone()],
                                        horizontal,
                                    });
                                }
                            }
                            resp.context_menu(|ui| {
                                if let Some(p) = file_path {
                                    let mut files = self
                                        .selected_card_ids
                                        .iter()
                                        .filter_map(|id| {
                                            self.session_cards
                                                .iter()
                                                .find(|card| card.card_id == *id)
                                        })
                                        .filter_map(|card| card.file_path.as_ref())
                                        .cloned()
                                        .collect::<Vec<_>>();
                                    let selected = files.contains(p);
                                    if !selected {
                                        files.push(p.clone());
                                    }
                                    if files.len() >= 2 {
                                        let label = if selected {
                                            "Combine selected captures"
                                        } else if files.len() == 2 {
                                            "Combine with selected capture"
                                        } else {
                                            "Combine with selected captures"
                                        };
                                        ui.menu_button(label, |ui| {
                                            for (label, horizontal) in
                                                [("Horizontally", true), ("Vertically", false)]
                                            {
                                                if ui.button(label).clicked() {
                                                    ui.close();
                                                    self.commands.push(
                                                        UiCommand::CombineCaptures {
                                                            files: files.clone(),
                                                            horizontal,
                                                        },
                                                    );
                                                }
                                            }
                                        });
                                    }
                                    if ui.button("Edit image").clicked() {
                                        ui.close();
                                        self.commands
                                            .push(UiCommand::OpenImageEditorFile(p.clone()));
                                    }
                                    if ui.button("Copy image").clicked() {
                                        ui.close();
                                        self.commands.push(UiCommand::CopyImageFromFile(p.clone()));
                                    }
                                    if ui.button("Copy file").clicked() {
                                        ui.close();
                                        self.commands
                                            .push(UiCommand::CopyFileToClipboard(p.clone()));
                                    }
                                    if ui.button("Open folder").clicked() {
                                        ui.close();
                                        self.commands.push(UiCommand::OpenFolderForFile(p.clone()));
                                    }
                                }
                                if ui.button("Remove from list").clicked() {
                                    ui.close();
                                    self.commands.push(UiCommand::RemoveSessionCard(card_id));
                                }
                            });
                        });
                    }
                });
                ui.add_space(gap);
            }
        });
        self.card_textures
            .retain(|id, _| resident_cards.contains(id));
    }
}

fn nav_button(ui: &mut Ui, icon: UiIcon, id: &str, label: &str, selected: bool) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    let fill = if selected {
        tokens.accent
    } else {
        Color32::TRANSPARENT
    };
    let text_col = if selected {
        tokens.accent_fg
    } else {
        tokens.text_primary
    };
    let compact = ui.available_width() < 70.0;
    let mut response = ui
        .push_id(id, |ui| {
            icon_button(
                ui,
                icon,
                if compact { "" } else { label },
                Some(ui.available_width()),
                if compact { 44.0 } else { 32.0 },
                fill,
                text_col,
                Stroke::NONE,
                compact,
            )
        })
        .inner;
    if compact {
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
        response = response.on_hover_text(label);
    }
    let _ = ui
        .ctx()
        .accesskit_node_builder(response.id, |node| node.set_author_id(id));
    response
}

fn secondary_capture_button(ui: &mut Ui, icon: UiIcon, label: &str) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    icon_button(
        ui,
        icon,
        label,
        None,
        30.0,
        tokens.bg_nav,
        tokens.text_primary,
        Stroke::new(1.0, tokens.border_hairline),
        true,
    )
}
