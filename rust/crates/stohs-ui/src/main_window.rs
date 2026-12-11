//! Simplified Stohs Main Window (`MainMenuBuilder.cs` + `simplified-ui.md` + `removed-capture-features.md` parity).

use std::collections::{HashMap, HashSet, hash_map::Entry};

use egui::{
    Color32, CornerRadius, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, HotkeyStatus, HotkeyType, HotkeysConfig, InputKey,
    SupportedLanguage,
};
use stohs_core::history::HistoryItem;
use stohs_core::i18n::{configured_language, translate};

use crate::about::show_about_panel;
use crate::actions::{
    MainWindowDialog, MonitorMenuItem, RecentCaptureCard, UiCommand, WindowMenuItem,
    is_video_capture,
};
use crate::history_window::{HistoryViewState, show_history_panel};
use crate::hotkeys_window::{
    HotkeyBindingError, HotkeySettingsViewState, job_label, shortcut_label, show_hotkey_settings,
};
use crate::icons::{UiIcon, draw_stohs_brand_mark, icon_button};
use crate::settings::{
    AppSettingsTab, RecordingDevices, TaskSettingsTab, show_application_settings,
    show_task_settings,
};
use crate::theme::{
    ThemeTokens, action_button, action_name, action_width, rgba_preview, section_card_frame,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavFlyout {
    None,
    Capture,
    AfterCapture,
    Tools,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum CaptureTargets {
    None,
    Windows,
    Monitors,
}

/// Pure stateful view model & renderer for the Stohs Main Window.
pub struct MainWindowView {
    pub config: ApplicationConfig,
    pub system_language: SupportedLanguage,
    pub hotkeys: HotkeysConfig,
    pub global_hotkeys_available: bool,
    pub autostart_enabled: bool,
    pub autostart_conflict: bool,
    pub autostart_note: Option<String>,
    pub application_save_error: Option<String>,
    pub hotkeys_save_error: Option<String>,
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
    capture_targets: CaptureTargets,
    window_search: String,
    app_settings_tab: AppSettingsTab,
    task_settings_tab: TaskSettingsTab,
    hotkey_state: HotkeySettingsViewState,
    pub history_state: HistoryViewState,
    card_textures: HashMap<u64, TextureHandle>,
    picked_color: [u8; 3],
}

impl MainWindowView {
    pub fn new(config: ApplicationConfig, hotkeys: HotkeysConfig, autostart_enabled: bool) -> Self {
        Self {
            config,
            system_language: SupportedLanguage::English,
            hotkeys,
            global_hotkeys_available: true,
            autostart_enabled,
            autostart_conflict: false,
            autostart_note: None,
            application_save_error: None,
            hotkeys_save_error: None,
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
            capture_targets: CaptureTargets::None,
            window_search: String::new(),
            app_settings_tab: AppSettingsTab::default(),
            task_settings_tab: TaskSettingsTab::default(),
            hotkey_state: HotkeySettingsViewState::default(),
            history_state: HistoryViewState::default(),
            card_textures: HashMap::new(),
            picked_color: [0, 120, 212],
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

    pub fn set_picked_color(&mut self, rgb: [u8; 3]) {
        self.picked_color = rgb;
    }

    pub fn set_hotkey_binding_error(&mut self, message: Option<HotkeyBindingError>) {
        self.hotkey_state.binding_error = message;
    }

    pub fn render(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
        let tokens = ThemeTokens::for_ui(ui);
        let compact = ui.available_width() < 620.0;
        let previous_dialog = self.active_dialog;

        // 1. Simplified 9-item left navigation (`MainMenuBuilder.BuildNavigation`)
        egui::Panel::left("stohs_main_nav")
            .exact_size(if compact { 64.0 } else { 222.0 })
            .resizable(false)
            .frame(egui::Frame::side_top_panel(ui.style()).fill(tokens.bg_nav))
            .show(ui, |ui| {
                ui.add_space(12.0);
                let brand = |ui: &mut Ui| {
                    let (logo, _) = ui.allocate_exact_size(egui::vec2(32.0, 32.0), Sense::hover());
                    draw_stohs_brand_mark(ui.painter(), logo);
                };
                if compact {
                    ui.vertical_centered(brand);
                } else {
                    ui.horizontal(|ui| {
                        ui.add_space(6.0);
                        brand(ui);
                        ui.label(RichText::new("Stohs").size(23.0).strong());
                    });
                }
                ui.add_space(13.0);

                ScrollArea::vertical().show(ui, |ui| {
                    // 1. Capture
                    if nav_button(
                        ui,
                        UiIcon::Capture,
                        "MainMenuBuilder_Capture",
                        label("MainMenuBuilder_Capture", "Capture"),
                        self.flyout == NavFlyout::Capture
                            || (self.flyout == NavFlyout::None
                                && self.active_dialog == MainWindowDialog::None),
                    )
                    .clicked()
                    {
                        self.flyout = if self.flyout == NavFlyout::Capture {
                            NavFlyout::None
                        } else {
                            self.active_dialog = MainWindowDialog::None;
                            self.capture_targets = CaptureTargets::None;
                            self.window_search.clear();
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
                        label("StohsUi_CaptureFolder", "Screenshots folder"),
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
                    ui.add_space(8.0);
                    ui.separator();
                    let hk_label = if !self.global_hotkeys_available || self.config.disable_hotkeys
                    {
                        label("HotkeySettingsWindow_HotkeysOff", "Hotkeys off")
                    } else {
                        label("HotkeySettingsWindow_HotkeysOn", "Hotkeys on")
                    };
                    if ui
                        .add_enabled_ui(self.global_hotkeys_available, |ui| {
                            nav_button(ui, UiIcon::Hotkeys, "stohs_hotkey_toggle", hk_label, false)
                        })
                        .inner
                        .clicked()
                    {
                        self.config.disable_hotkeys = !self.config.disable_hotkeys;
                        self.commands.push(UiCommand::ToggleHotkeys);
                    }
                });
            });

        if previous_dialog == MainWindowDialog::HotkeySettings
            && self.active_dialog != MainWindowDialog::HotkeySettings
        {
            self.hotkey_state.capturing_index = None;
        }

        // 2. Central workspace area
        egui::CentralPanel::default().show(ui, |ui| {
            self.render_save_failure(ui, language);
            // Optional active flyout drawer from Capture / After capture tasks / Tools
            match self.flyout {
                NavFlyout::Capture => {
                    self.render_capture_flyout(ui);
                    if self.flyout == NavFlyout::Capture
                        && self.capture_targets != CaptureTargets::None
                    {
                        return;
                    }
                    ui.add_space(8.0);
                }
                NavFlyout::AfterCapture => {
                    self.render_after_capture_flyout(ui);
                    return;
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
                    let autostart_note = self.autostart_note.as_deref().or_else(|| {
                        self.autostart_conflict.then(|| {
                            label(
                                "StohsUi_AutostartConflict",
                                "Another Stohs executable is registered to start at sign-in.",
                            )
                        })
                    });
                    if show_application_settings(
                        ui,
                        &mut self.config,
                        self.system_language,
                        &mut self.app_settings_tab,
                        &mut self.autostart_enabled,
                        autostart_note,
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
                        language,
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
                        language,
                        &mut self.history_state,
                        &mut self.commands,
                    ) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::About => {
                    if show_about_panel(ui, language) {
                        self.active_dialog = MainWindowDialog::None;
                    }
                    return;
                }
                MainWindowDialog::ColorPicker => {
                    self.render_color_picker_dialog(ui, language);
                    return;
                }
                MainWindowDialog::None => {}
            }

            if self.config.show_start_screen && self.session_cards.is_empty() {
                section_card_frame(ui).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(
                            RichText::new(label("StohsUi_Welcome", "Welcome to Stohs")).strong(),
                        );
                        if ui.button(label("StohsUi_Dismiss", "Dismiss")).clicked() {
                            self.config.show_start_screen = false;
                            self.commands.push(UiCommand::SaveConfigs);
                        }
                    });
                });
                ui.add_space(12.0);
            }

            let region_shortcut = self.hotkeys.hotkeys.iter().find_map(|item| {
                (self.global_hotkeys_available
                    && !self.config.disable_hotkeys
                    && item.task_settings.job == HotkeyType::RectangleRegion
                    && item.hotkey_info.status == HotkeyStatus::Registered)
                    .then(|| shortcut_label(&item.hotkey_info))
                    .flatten()
            });
            if self.flyout != NavFlyout::Capture {
                section_card_frame(ui)
                    .inner_margin(egui::Margin::same(18))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    let cursor_on = &mut self
                                        .config
                                        .default_task_settings
                                        .capture_settings
                                        .show_cursor;
                                    if ui
                                        .checkbox(
                                            cursor_on,
                                            label("MainMenuBuilder_ShowCursor", "Cursor"),
                                        )
                                        .changed()
                                    {
                                        self.commands.push(UiCommand::SaveConfigs);
                                    }
                                    ui.with_layout(
                                        egui::Layout::left_to_right(egui::Align::Center),
                                        |ui| {
                                            ui.heading(
                                                RichText::new(label(
                                                    "MainMenuBuilder_Capture",
                                                    "Capture",
                                                ))
                                                .size(29.0)
                                                .strong(),
                                            );
                                        },
                                    );
                                },
                            );
                        });
                        ui.add_space(15.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
                            let available = ui.available_width();
                            let narrow = available < 760.0;
                            let capture = primary_region_button(
                                ui,
                                label("HotkeySettingsWindow_CaptureRegion", "Region"),
                                region_shortcut.as_deref(),
                                narrow,
                            );
                            if capture.clicked() {
                                self.commands.push(UiCommand::CaptureRegion);
                            }
                            if narrow {
                                ui.end_row();
                            }
                            if secondary_capture_button(
                                ui,
                                UiIcon::Window,
                                label("MainMenuBuilder_Window", "Window"),
                            )
                            .clicked()
                            {
                                self.open_capture_targets(CaptureTargets::Windows);
                            }
                            if secondary_capture_button(
                                ui,
                                UiIcon::Monitor,
                                label("MainMenuBuilder_Monitor", "Monitor"),
                            )
                            .clicked()
                            {
                                self.open_capture_targets(CaptureTargets::Monitors);
                            }
                            if available < 410.0 {
                                ui.end_row();
                            } else {
                                ui.separator();
                            }
                            let (caption, name) = if self.recording_active {
                                (
                                    label("StohsUi_StopAction", "Stop"),
                                    label("StohsUi_StopRecording", "Stop recording"),
                                )
                            } else {
                                (
                                    label("StohsUi_RecordAction", "Record"),
                                    label("MainMenuBuilder_ScreenRecording", "Screen recording"),
                                )
                            };
                            if action_name(
                                secondary_capture_button(ui, UiIcon::Record, caption),
                                name,
                            )
                            .clicked()
                            {
                                self.commands.push(UiCommand::StartScreenRecording);
                            }
                            if !self.recording_active
                                && secondary_capture_button(ui, UiIcon::Gif, "GIF").clicked()
                            {
                                self.commands.push(UiCommand::StartScreenRecordingGif);
                            }
                        });
                    });

                ui.add_space(18.0);
            }

            if self.session_cards.is_empty() {
                ui.heading(label("StohsUi_RecentCaptures", "Recent captures"));
                ui.colored_label(
                    tokens.text_secondary,
                    label("StohsUi_NoRecentCaptures", "No captures in this session"),
                );
                if self.global_hotkeys_available && !self.config.disable_hotkeys {
                    let shortcuts = self.hotkeys.hotkeys.iter().filter_map(|item| {
                        let job = item.task_settings.job;
                        if job.is_hidden() || job == HotkeyType::None {
                            return None;
                        }
                        let keys = shortcut_label(&item.hotkey_info)?;
                        if job == HotkeyType::RectangleRegion
                            && self.flyout != NavFlyout::Capture
                            && region_shortcut.as_deref() == Some(keys.as_str())
                        {
                            return None;
                        }
                        Some((job, keys))
                    });
                    let mut shortcuts = shortcuts.peekable();
                    if shortcuts.peek().is_some() {
                        ui.add_space(12.0);
                        section_card_frame(ui).show(ui, |ui| {
                            ui.label(
                                RichText::new(label("MainWindow_StohsHotkeys", "Stohs hotkeys"))
                                    .strong(),
                            );
                            ui.add_space(4.0);
                            for (job, keys) in shortcuts {
                                ui.horizontal_wrapped(|ui| {
                                    ui.label(job_label(language, job));
                                    ui.label(
                                        RichText::new(keys)
                                            .monospace()
                                            .background_color(tokens.bg_nav),
                                    );
                                });
                            }
                        });
                    }
                }
            } else {
                self.render_thumbnail_gallery(ui, language);
            }
        });
    }

    fn render_save_failure(&mut self, ui: &mut Ui, language: SupportedLanguage) {
        if self.application_save_error.is_none() && self.hotkeys_save_error.is_none() {
            return;
        }
        let label = |key, english| translate(language, key, english);
        let tokens = ThemeTokens::for_ui(ui);
        section_card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(
                    tokens.danger,
                    RichText::new(label(
                        "StohsUi_ConfigSaveFailed",
                        "Settings could not be saved",
                    ))
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_button(
                        ui,
                        label("StohsUi_RetryConfigSave", "Retry save"),
                        106.0,
                        true,
                    )
                    .clicked()
                    {
                        self.commands.push(UiCommand::SaveConfigs);
                    }
                });
            });
            ui.colored_label(
                tokens.text_secondary,
                label(
                    "StohsUi_ConfigSaveSessionOnly",
                    "Unsaved changes are active for this session.",
                ),
            );
            for (error, key, english) in [
                (
                    &self.application_save_error,
                    "MainMenuBuilder_ApplicationSettings",
                    "Application settings",
                ),
                (
                    &self.hotkeys_save_error,
                    "MainMenuBuilder_HotkeySettings",
                    "Hotkey settings",
                ),
            ] {
                if let Some(error) = error {
                    ui.label(label(key, english).trim_end_matches(['.', '…']))
                        .on_hover_text(error);
                }
            }
        });
        ui.add_space(8.0);
    }

    fn open_capture_targets(&mut self, target: CaptureTargets) {
        self.flyout = NavFlyout::Capture;
        self.capture_targets = target;
        if target == CaptureTargets::Windows {
            self.window_search.clear();
        }
        self.commands.push(UiCommand::RefreshCaptureTargets);
    }

    fn render_capture_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
        enum Action {
            Capture(UiCommand),
            Choose(CaptureTargets),
        }
        let actions = [
            (
                label("HotkeySettingsWindow_CaptureRegion", "Region capture"),
                Action::Capture(UiCommand::CaptureRegion),
            ),
            (
                label("MainMenuBuilder_Window", "Window"),
                Action::Choose(CaptureTargets::Windows),
            ),
            (
                label("MainMenuBuilder_Monitor", "Monitor"),
                Action::Choose(CaptureTargets::Monitors),
            ),
            (
                if self.recording_active {
                    label("StohsUi_StopRecording", "Stop recording")
                } else {
                    label("MainMenuBuilder_ScreenRecording", "Screen recording")
                },
                Action::Capture(UiCommand::StartScreenRecording),
            ),
            (
                label(
                    "MainMenuBuilder_ScreenRecordingGif",
                    "Screen recording (GIF)",
                ),
                Action::Capture(UiCommand::StartScreenRecordingGif),
            ),
            (
                label("MainMenuBuilder_ScrollingCapture", "Scrolling capture"),
                Action::Capture(UiCommand::ScrollingCapture),
            ),
        ];

        section_card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().interact_size.y = 44.0;
            ui.horizontal(|ui| {
                ui.heading(label("MainMenuBuilder_Capture", "Capture menu"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_button(ui, label("StohsUi_Close", "Close"), 88.0, false).clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(8.0);
            let columns = if ui.available_width() >= 570.0 { 3 } else { 2 };
            let width = (ui.available_width() - ui.spacing().item_spacing.x * (columns - 1) as f32)
                / columns as f32;
            for row in actions.chunks(columns) {
                ui.horizontal(|ui| {
                    for (caption, action) in row {
                        let tokens = ThemeTokens::for_ui(ui);
                        let button = match action {
                            Action::Choose(target) => egui::Button::new(*caption)
                                .selected(*target == self.capture_targets),
                            Action::Capture(UiCommand::CaptureRegion)
                                if self.capture_targets == CaptureTargets::None =>
                            {
                                egui::Button::new(RichText::new(*caption).color(tokens.accent_fg))
                                    .fill(tokens.accent)
                            }
                            Action::Capture(_) => egui::Button::new(*caption),
                        };
                        if ui
                            .add_sized(egui::vec2(width, 48.0), button.corner_radius(8.0).wrap())
                            .clicked()
                        {
                            match action {
                                Action::Capture(command) => {
                                    self.flyout = NavFlyout::None;
                                    self.commands.push(command.clone());
                                }
                                Action::Choose(target) if *target == self.capture_targets => {
                                    self.capture_targets = CaptureTargets::None;
                                }
                                Action::Choose(target) => self.open_capture_targets(*target),
                            }
                        }
                    }
                });
            }
            ui.add_space(6.0);
            let narrow = ui.available_width() < 350.0;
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
                if narrow {
                    ui.end_row();
                } else {
                    ui.separator();
                }
                let delay_lbl = ui.label(label("StohsUi_CaptureDelaySeconds", "Delay (s)"));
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
            if self.flyout == NavFlyout::Capture && self.capture_targets != CaptureTargets::None {
                ui.add_space(8.0);
                ui.separator();
                self.render_capture_target_list(ui, language);
            }
        });
    }

    fn render_capture_target_list(&mut self, ui: &mut Ui, language: SupportedLanguage) {
        let label = |key, english| translate(language, key, english);
        if self.capture_targets == CaptureTargets::Windows {
            let search = label("StohsUi_SearchCaptureWindows", "Search windows");
            let response = ui.add_sized(
                egui::vec2(ui.available_width(), 44.0),
                egui::TextEdit::singleline(&mut self.window_search).hint_text(search),
            );
            ui.ctx()
                .accesskit_node_builder(response.id, |node| node.set_label(search));
            ui.add_space(6.0);
        }

        let tokens = ThemeTokens::for_ui(ui);
        let max_height = ui.available_height().clamp(68.0, 270.0);
        ScrollArea::vertical()
            .max_height(max_height)
            .show(ui, |ui| {
                let row = |ui: &mut Ui, icon, title: &str| {
                    icon_button(
                        ui,
                        icon,
                        title,
                        Some(ui.available_width()),
                        44.0,
                        tokens.bg_card,
                        tokens.text_primary,
                        Stroke::new(1.0, tokens.border_hairline),
                        false,
                    )
                };
                match self.capture_targets {
                    CaptureTargets::None => {}
                    CaptureTargets::Windows => {
                        let query = self.window_search.trim().to_lowercase();
                        let mut matches = self
                            .windows_menu
                            .iter()
                            .filter(|w| {
                                query.is_empty()
                                    || w.title.to_lowercase().contains(&query)
                                    || w.process_name.to_lowercase().contains(&query)
                            })
                            .peekable();
                        if matches.peek().is_none() {
                            ui.colored_label(
                                tokens.text_secondary,
                                if self.windows_menu.is_empty() {
                                    label("StohsUi_NoWindows", "No windows available")
                                } else {
                                    label("StohsUi_NoCaptureWindowMatches", "No matching windows")
                                },
                            );
                        }
                        for window in matches {
                            let response = row(ui, UiIcon::Window, &window.title);
                            let response = if window.process_name.is_empty() {
                                response
                            } else {
                                response.on_hover_text(&window.process_name)
                            };
                            if response.clicked() {
                                self.flyout = NavFlyout::None;
                                self.commands
                                    .push(UiCommand::CaptureWindow { hwnd: window.hwnd });
                                break;
                            }
                        }
                    }
                    CaptureTargets::Monitors => {
                        let at_cursor = label("StohsUi_MonitorAtCursor", "Monitor at cursor");
                        if row(ui, UiIcon::Monitor, at_cursor).clicked() {
                            self.flyout = NavFlyout::None;
                            self.commands.push(UiCommand::CaptureMonitor {
                                monitor_index: None,
                            });
                            return;
                        }
                        for monitor in &self.monitors_menu {
                            let name = label("MainMenuBuilder_Monitor", "Monitor");
                            let [_, _, width, height] = monitor.bounds;
                            let title = if monitor.primary {
                                let primary = label("StohsUi_PrimaryMonitor", "Primary");
                                format!(
                                    "{name} {} · {primary} · {width} × {height}",
                                    monitor.index + 1
                                )
                            } else {
                                format!("{name} {} · {width} × {height}", monitor.index + 1)
                            };
                            if row(ui, UiIcon::Monitor, &title).clicked() {
                                self.flyout = NavFlyout::None;
                                self.commands.push(UiCommand::CaptureMonitor {
                                    monitor_index: Some(monitor.index),
                                });
                                break;
                            }
                        }
                    }
                }
            });
    }

    fn render_after_capture_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english);
        section_card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.heading(label("StohsUi_AfterCaptureDefaultScope", "Default tasks"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_button(ui, label("StohsUi_Close", "Close"), 72.0, false).clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(8.0);
            ScrollArea::vertical().show(ui, |ui| {
                let current = self.config.default_task_settings.after_capture_job;
                let mut next = current;
                if crate::after_capture::render_task_groups(ui, &mut next, language, false) {
                    for flag in AfterCaptureTasks::SCREENSHOT_UI_TASKS {
                        if current.contains(flag) != next.contains(flag) {
                            self.config.set_default_after_capture_task(
                                flag,
                                next.contains(flag),
                                Some(&mut self.hotkeys),
                            );
                        }
                    }
                    self.commands.push(UiCommand::SaveConfigs);
                }
            });
        });
    }

    fn render_tools_flyout(&mut self, ui: &mut Ui) {
        let language = configured_language(self.config.language, self.system_language);
        let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
        let tools = [
            (
                label("MainMenuBuilder_ImageEditor", "Image editor"),
                Some(UiCommand::OpenImageEditorEmpty),
            ),
            (
                label("MainMenuBuilder_PhotoEditor", "Photo editor"),
                Some(UiCommand::OpenPhotoEditor),
            ),
            (
                label("StohsUi_EditClipboard", "Edit image from clipboard"),
                Some(UiCommand::OpenImageEditorClipboard),
            ),
            (
                label("MainMenuBuilder_ScreenColorPicker", "Screen color picker"),
                Some(UiCommand::OpenScreenColorPicker),
            ),
            (label("MainMenuBuilder_ColorPicker", "Color picker"), None),
            (
                label("StohsUi_PinClipboard", "Pin from clipboard"),
                Some(UiCommand::PinFromClipboard),
            ),
        ];
        section_card_frame(ui).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.heading(label("MainMenuBuilder_Tools", "Tools"));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_button(ui, label("StohsUi_Close", "Close"), 88.0, false).clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(8.0);
            let columns = if ui.available_width() >= 570.0 { 3 } else { 2 };
            let width = (ui.available_width() - ui.spacing().item_spacing.x * (columns - 1) as f32)
                / columns as f32;
            for row in tools.chunks(columns) {
                ui.horizontal(|ui| {
                    for (label, command) in row {
                        if ui
                            .add_sized(
                                egui::vec2(width, 54.0),
                                egui::Button::new(*label).corner_radius(8.0).wrap(),
                            )
                            .on_hover_text(*label)
                            .clicked()
                        {
                            self.flyout = NavFlyout::None;
                            if let Some(command) = command {
                                self.commands.push(command.clone());
                            } else {
                                self.active_dialog = MainWindowDialog::ColorPicker;
                            }
                        }
                    }
                });
            }
        });
    }

    fn render_color_picker_dialog(&mut self, ui: &mut Ui, language: SupportedLanguage) {
        let label = |key, english| translate(language, key, english);
        section_card_frame(ui).show(ui, |ui| {
            let width = ui.available_width().min(590.0);
            ui.set_width(width);
            ui.horizontal(|ui| {
                ui.heading(
                    RichText::new(
                        label("MainMenuBuilder_ColorPicker", "Color picker")
                            .trim_end_matches(['.', '…']),
                    )
                    .size(24.0)
                    .strong(),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if action_button(ui, label("StohsUi_Close", "Close"), 70.0, false).clicked() {
                        self.active_dialog = MainWindowDialog::None;
                    }
                });
            });
            ui.add_space(10.0);
            if width >= 510.0 {
                ui.columns_const(|[picker, sample]: &mut [Ui; 2]| {
                    self.render_color_editor(picker, 192.0);
                    self.render_color_sample(sample, language);
                });
            } else {
                self.render_color_sample(ui, language);
                ui.add_space(12.0);
                self.render_color_editor(ui, width.min(146.0));
            }
        });
    }

    fn render_color_editor(&mut self, ui: &mut Ui, slider_width: f32) {
        let [r, g, b] = self.picked_color;
        let mut color = Color32::from_rgb(r, g, b);
        ui.scope(|ui| {
            ui.spacing_mut().slider_width = slider_width;
            if egui::color_picker::color_picker_color32(
                ui,
                &mut color,
                egui::color_picker::Alpha::Opaque,
            ) {
                self.picked_color = [color.r(), color.g(), color.b()];
            }
        });
    }

    fn render_color_sample(&mut self, ui: &mut Ui, language: SupportedLanguage) {
        let label = |key, english| translate(language, key, english);
        let [r, g, b] = self.picked_color;
        let color = Color32::from_rgb(r, g, b);
        let [linear_r, linear_g, linear_b, _] = egui::Rgba::from(color).to_array();
        let luminance = 0.2126 * linear_r + 0.7152 * linear_g + 0.0722 * linear_b;
        let foreground = if luminance > 0.179 {
            Color32::BLACK
        } else {
            Color32::WHITE
        };
        let hex = format!("#{r:02X}{g:02X}{b:02X}");
        let rgb = format!("RGB {r}, {g}, {b}");
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(ui.available_width(), 108.0), Sense::hover());
        response.widget_info(|| {
            egui::WidgetInfo::labeled(egui::Role::Image, true, format!("{hex}, {rgb}"))
        });
        let painter = ui.painter();
        painter.rect(
            rect,
            9.0,
            color,
            Stroke::new(1.0, ThemeTokens::for_ui(ui).border_hairline),
            egui::StrokeKind::Inside,
        );
        painter.text(
            rect.left_top() + egui::vec2(14.0, 23.0),
            egui::Align2::LEFT_TOP,
            &hex,
            egui::FontId::proportional(26.0),
            foreground,
        );
        painter.text(
            rect.left_bottom() + egui::vec2(14.0, -16.0),
            egui::Align2::LEFT_BOTTOM,
            rgb,
            egui::FontId::monospace(12.0),
            foreground,
        );
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            let width = action_width(ui, 2);
            let copy = label("StohsUi_CopyHex", "Copy hex");
            let caption = label("StohsUi_CopyHexShort", "Copy HEX");
            if action_name(action_button(ui, caption, width, true), copy).clicked() {
                self.commands.push(UiCommand::CopyText(hex));
            }
            let name = label("StohsUi_PickFromScreen", "Pick from screen");
            let caption = label("StohsUi_PickScreenColorShort", "From screen");
            if action_name(action_button(ui, caption, width, false), name).clicked() {
                self.commands.push(UiCommand::OpenScreenColorPicker);
            }
        });
    }

    fn render_thumbnail_gallery(&mut self, ui: &mut Ui, language: SupportedLanguage) {
        let label = |key, english| translate(language, key, english);
        let tokens = ThemeTokens::for_ui(ui);
        let mut resident_cards = HashSet::new();

        ui.horizontal(|ui| {
            ui.label(
                RichText::new(label("StohsUi_RecentCaptures", "Recent captures"))
                    .heading()
                    .strong(),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .add(
                        egui::Button::new(label("StohsUi_ClearSession", "Clear session"))
                            .min_size(egui::vec2(44.0, 44.0)),
                    )
                    .clicked()
                {
                    self.commands.push(UiCommand::ClearSessionCards);
                }
            });
        });
        ui.add_space(9.0);

        let preview_height_limit = (ui.available_height() - 116.0).max(72.0);
        ScrollArea::vertical().show(ui, |ui| {
            let gap = 10.0;
            let avail_w = (ui.available_width() - 4.0).max(200.0);
            let capacity = ((avail_w + gap) / (216.0 + gap)).floor().clamp(1.0, 4.0) as usize;
            let cols = capacity.min(self.session_cards.len()).max(1);
            let card_outer_w = ((avail_w - gap * (cols as f32 - 1.0)) / cols as f32)
                .floor()
                .min(400.0);
            let card_inner_w = (card_outer_w - 22.0).max(150.0);
            let thumb_box_h = (card_inner_w / 1.65)
                .clamp(104.0, 230.0)
                .min(preview_height_limit);

            for row in self.session_cards.chunks(cols) {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = gap;
                    for card in row {
                        let card_id = card.card_id;
                        let (w, h) = (card.width, card.height);
                        let file_path = card.file_path.as_ref();
                        let is_video = file_path.is_some_and(|path| is_video_capture(path));
                        let image_path = file_path.filter(|_| !is_video);
                        ui.push_id(card_id, |ui| {
                            let is_selected = self.selected_card_ids.contains(&card_id);
                            let frame = egui::Frame::NONE
                                .fill(tokens.bg_card)
                                .stroke(Stroke::new(
                                    1.0,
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
                                        if let Entry::Vacant(entry) =
                                            self.card_textures.entry(card_id)
                                            && let Ok(texture_image) = rgba_preview(ui.ctx(), img)
                                        {
                                            entry.insert(ui.ctx().load_texture(
                                                format!("stohs_card_{card_id}"),
                                                texture_image,
                                                TextureOptions::LINEAR,
                                            ));
                                        }
                                        let aspect = img.width as f32 / (img.height.max(1) as f32);
                                        let (dw, dh) = if card_inner_w / thumb_box_h > aspect {
                                            (thumb_box_h * aspect, thumb_box_h)
                                        } else {
                                            (card_inner_w, card_inner_w / aspect)
                                        };
                                        let img_rect = egui::Rect::from_center_size(
                                            stage_rect.center(),
                                            egui::vec2(dw, dh),
                                        );
                                        if let Some(tex) = self.card_textures.get(&card_id) {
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
                                    } else if is_video {
                                        UiIcon::Record.paint(
                                            ui.painter(),
                                            egui::Rect::from_center_size(
                                                stage_rect.center(),
                                                egui::vec2(28.0, 28.0),
                                            ),
                                            tokens.text_secondary,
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
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 4.0;
                                        let width = ((card_inner_w - 8.0) / 3.0).floor().min(112.0);
                                        if let Some(p) = file_path.filter(|_| is_video) {
                                            let open_video =
                                                label("StohsUi_OpenVideo", "Open video");
                                            for (caption, name, command) in [
                                                (
                                                    open_video,
                                                    open_video,
                                                    UiCommand::OpenFile(p.clone()),
                                                ),
                                                (
                                                    label("StohsUi_Copy", "Copy"),
                                                    label(
                                                        "HotkeySettingsWindow_CopyFile",
                                                        "Copy file",
                                                    ),
                                                    UiCommand::CopyFileToClipboard(p.clone()),
                                                ),
                                                (
                                                    label("StohsUi_Folder", "Folder"),
                                                    label("StohsUi_OpenFolder", "Open folder"),
                                                    UiCommand::OpenFolderForFile(p.clone()),
                                                ),
                                            ] {
                                                if action_name(
                                                    action_button(ui, caption, width, false),
                                                    name,
                                                )
                                                .clicked()
                                                {
                                                    self.commands.push(command);
                                                }
                                            }
                                        } else if let Some(p) = image_path {
                                            if action_button(
                                                ui,
                                                label("StohsUi_Edit", "Edit"),
                                                width,
                                                false,
                                            )
                                            .clicked()
                                            {
                                                self.commands.push(UiCommand::OpenImageEditorFile(
                                                    p.clone(),
                                                ));
                                            }
                                            if action_button(
                                                ui,
                                                label("StohsUi_Copy", "Copy"),
                                                width,
                                                false,
                                            )
                                            .clicked()
                                            {
                                                self.commands
                                                    .push(UiCommand::CopyImageFromFile(p.clone()));
                                            }
                                            if action_button(
                                                ui,
                                                label("StohsUi_Pin", "Pin"),
                                                width,
                                                false,
                                            )
                                            .clicked()
                                            {
                                                self.commands.push(UiCommand::PinFile(p.clone()));
                                            }
                                        }
                                    });
                                    stage_rect
                                })
                                .inner
                            });

                            if is_selected {
                                ui.painter().rect_stroke(
                                    thumbnail.response.rect,
                                    8.0,
                                    Stroke::new(2.0, tokens.accent),
                                    egui::StrokeKind::Inside,
                                );
                            }
                            let resp = ui.interact(
                                thumbnail.inner,
                                ui.make_persistent_id(("card_click", card_id)),
                                Sense::click_and_drag(),
                            );
                            resp.widget_info(|| {
                                egui::WidgetInfo::labeled(
                                    egui::Role::Button,
                                    true,
                                    format!(
                                        "{} {}",
                                        label("StohsUi_SelectCapture", "Select"),
                                        card.file_name
                                    ),
                                )
                            });
                            let _ = ui.ctx().accesskit_node_builder(resp.id, |node| {
                                node.set_author_id(format!("recent-capture-{card_id}"));
                                node.add_action(egui::accesskit::Action::ScrollIntoView);
                            });
                            if let Some(path) = image_path {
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
                            if let Some(p) = image_path {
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
                                    if files.len() >= 2
                                        && files.iter().all(|path| !is_video_capture(path))
                                    {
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
                                    if !is_video
                                        && ui.button(label("StohsUi_Edit", "Edit image")).clicked()
                                    {
                                        ui.close();
                                        self.commands
                                            .push(UiCommand::OpenImageEditorFile(p.clone()));
                                    }
                                    if !is_video
                                        && ui
                                            .button(label("StohsUi_CopyImage", "Copy image"))
                                            .clicked()
                                    {
                                        ui.close();
                                        self.commands.push(UiCommand::CopyImageFromFile(p.clone()));
                                    }
                                    if ui
                                        .button(label("HotkeySettingsWindow_CopyFile", "Copy file"))
                                        .clicked()
                                    {
                                        ui.close();
                                        self.commands
                                            .push(UiCommand::CopyFileToClipboard(p.clone()));
                                    }
                                    if ui
                                        .button(label("StohsUi_OpenFolder", "Open folder"))
                                        .clicked()
                                    {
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
        tokens.bg_card
    } else {
        Color32::TRANSPARENT
    };
    let text_col = if selected {
        ui.visuals().hyperlink_color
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
                44.0,
                fill,
                text_col,
                if selected {
                    Stroke::new(1.0, tokens.border_hairline)
                } else {
                    Stroke::NONE
                },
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

fn primary_region_button(
    ui: &mut Ui,
    label: &str,
    shortcut: Option<&str>,
    full_width: bool,
) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    let available = ui.available_width();
    let keys: Vec<_> = shortcut
        .into_iter()
        .flat_map(|shortcut| shortcut.split(" + "))
        .map(|key| {
            ui.painter().layout_no_wrap(
                key.to_owned(),
                egui::FontId::proportional(12.0),
                tokens.accent_fg,
            )
        })
        .collect();
    let keys_width = keys.iter().map(|key| key.size().x + 14.0).sum::<f32>()
        + 4.0 * keys.len().saturating_sub(1) as f32;
    let label_width = ui
        .painter()
        .layout_no_wrap(
            label.to_owned(),
            egui::FontId::proportional(16.0),
            tokens.accent_fg,
        )
        .size()
        .x;
    let button_width = label_width + 58.0 + keys_width + 14.0;
    let show_keys = !keys.is_empty() && button_width <= available;
    let width = if full_width {
        available
    } else if show_keys {
        button_width.max(240.0)
    } else {
        150.0
    };
    let response = icon_button(
        ui,
        UiIcon::Region,
        label,
        Some(width),
        56.0,
        tokens.accent,
        tokens.accent_fg,
        Stroke::new(1.0, tokens.accent),
        !show_keys,
    );
    if show_keys && ui.is_rect_visible(response.rect) {
        let mut x = response.rect.right() - keys_width - 12.0;
        for key in keys {
            let width = key.size().x + 14.0;
            let face = egui::Rect::from_min_size(
                egui::pos2(x, response.rect.center().y - 12.0),
                egui::vec2(width, 24.0),
            );
            let painter = ui.painter();
            painter.rect_filled(
                face.translate(egui::vec2(0.0, 2.0)),
                5.0,
                Color32::from_black_alpha(64),
            );
            painter.rect_filled(face, 5.0, Color32::from_black_alpha(40));
            painter.galley(face.center() - key.size() * 0.5, key, tokens.accent_fg);
            x += width + 4.0;
        }
    }
    if let Some(shortcut) = shortcut {
        ui.ctx()
            .accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(shortcut));
        response.on_hover_text(shortcut)
    } else {
        response
    }
}

fn secondary_capture_button(ui: &mut Ui, icon: UiIcon, label: &str) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    icon_button(
        ui,
        icon,
        label,
        Some(116.0),
        48.0,
        tokens.bg_card,
        tokens.text_primary,
        Stroke::new(1.0, tokens.border_hairline),
        true,
    )
}
