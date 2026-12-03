//! Simplified Stohs Main Window (`MainMenuBuilder.cs` + `simplified-ui.md` + `removed-capture-features.md` parity).

use std::collections::HashMap;
use std::sync::Arc;

use egui::{
    Color32, CornerRadius, RichText, ScrollArea, Sense, Stroke, TextureHandle, TextureOptions, Ui,
};
use stohs_core::config::{AfterCaptureTasks, ApplicationConfig, HotkeyType, HotkeysConfig};
use stohs_core::history::HistoryItem;

use crate::about::show_about_panel;
use crate::actions::{
    MainWindowDialog, MonitorMenuItem, RecentCaptureCard, UiCommand, WindowMenuItem,
};
use crate::history_window::{HistoryViewState, show_history_panel};
use crate::hotkeys_window::{HotkeySettingsViewState, show_hotkey_settings};
use crate::icons::{UiIcon, draw_stohs_brand_mark, icon_button};
use crate::settings::{
    AppSettingsTab, TaskSettingsTab, show_application_settings, show_task_settings,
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
    pub hotkeys: HotkeysConfig,
    pub autostart_enabled: bool,
    pub session_cards: Vec<RecentCaptureCard>,
    pub history_items: Vec<HistoryItem>,
    pub windows_menu: Vec<WindowMenuItem>,
    pub monitors_menu: Vec<MonitorMenuItem>,
    pub active_dialog: MainWindowDialog,
    pub selected_card_id: Option<u64>,
    pub commands: Vec<UiCommand>,
    flyout: NavFlyout,
    app_settings_tab: AppSettingsTab,
    task_settings_tab: TaskSettingsTab,
    hotkey_state: HotkeySettingsViewState,
    history_state: HistoryViewState,
    card_textures: HashMap<u64, TextureHandle>,
    picked_color_preview: [u8; 3],
}

impl MainWindowView {
    pub fn new(config: ApplicationConfig, hotkeys: HotkeysConfig, autostart_enabled: bool) -> Self {
        Self {
            config,
            hotkeys,
            autostart_enabled,
            session_cards: Vec::new(),
            history_items: Vec::new(),
            windows_menu: Vec::new(),
            monitors_menu: Vec::new(),
            active_dialog: MainWindowDialog::None,
            selected_card_id: None,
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
        self.selected_card_id = Some(card.card_id);
        if self.config.show_most_recent_task_first {
            self.session_cards.insert(0, card);
        } else {
            self.session_cards.push(card);
        }
    }

    pub fn remove_capture_card(&mut self, card_id: u64) {
        self.session_cards.retain(|c| c.card_id != card_id);
        self.card_textures.remove(&card_id);
        if self.selected_card_id == Some(card_id) {
            self.selected_card_id = self.session_cards.first().map(|c| c.card_id);
        }
    }

    pub fn clear_cards(&mut self) {
        self.session_cards.clear();
        self.card_textures.clear();
        self.selected_card_id = None;
    }

    pub fn render(&mut self, ui: &mut Ui) {
        let tokens = ThemeTokens::for_ui(ui);

        // 1. Simplified 9-item left navigation (`MainMenuBuilder.BuildNavigation`)
        egui::Panel::left("stohs_main_nav")
            .default_size(214.0)
            .resizable(false)
            .show(ui, |ui| {
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    let (logo_rect, _) =
                        ui.allocate_exact_size(egui::vec2(22.0, 22.0), Sense::hover());
                    if ui.is_rect_visible(logo_rect) {
                        draw_stohs_brand_mark(ui.painter(), logo_rect);
                    }
                    ui.heading("Stohs");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let hk_label = if self.config.disable_hotkeys {
                            "Hotkeys off"
                        } else {
                            "Hotkeys on"
                        };
                        if ui.small_button(hk_label).clicked() {
                            self.config.disable_hotkeys = !self.config.disable_hotkeys;
                            self.commands.push(UiCommand::ToggleHotkeys);
                        }
                    });
                });
                ui.separator();

                ScrollArea::vertical().show(ui, |ui| {
                    // 1. Capture
                    if nav_button(
                        ui,
                        UiIcon::Capture,
                        "Capture",
                        self.flyout == NavFlyout::Capture,
                    )
                    .clicked()
                    {
                        self.flyout = if self.flyout == NavFlyout::Capture {
                            NavFlyout::None
                        } else {
                            self.active_dialog = MainWindowDialog::None;
                            NavFlyout::Capture
                        };
                    }
                    // 2. After capture tasks
                    if nav_button(
                        ui,
                        UiIcon::AfterCapture,
                        "After capture tasks",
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
                    if nav_button(ui, UiIcon::Tools, "Tools", self.flyout == NavFlyout::Tools)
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
                        "History",
                        self.active_dialog == MainWindowDialog::History,
                    )
                    .clicked()
                    {
                        self.flyout = NavFlyout::None;
                        self.active_dialog = MainWindowDialog::History;
                        self.commands.push(UiCommand::RefreshHistory);
                    }
                    // 5. Screenshots folder
                    if nav_button(ui, UiIcon::Folder, "Screenshots folder", false).clicked() {
                        self.flyout = NavFlyout::None;
                        self.commands.push(UiCommand::OpenScreenshotsFolder);
                    }

                    ui.separator();

                    // 6. Application settings
                    if nav_button(
                        ui,
                        UiIcon::AppSettings,
                        "Application settings",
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
                        "Task settings",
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
                        "Hotkey settings",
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
                        "About",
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
                        &mut self.app_settings_tab,
                        &mut self.autostart_enabled,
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
                        &mut self.task_settings_tab,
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

            // Capture header card (Region primary + Window / Monitor / Screen recording / GIF)
            section_card_frame(ui).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Capture").strong());
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let cursor_on =
                            &mut self.config.default_task_settings.capture_settings.show_cursor;
                        if ui.checkbox(cursor_on, "Cursor").changed() {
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
                        "Region",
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
                    if secondary_capture_button(ui, UiIcon::Window, "Window").clicked() {
                        self.commands.push(UiCommand::CaptureWindow { hwnd: None });
                    }
                    if secondary_capture_button(ui, UiIcon::Monitor, "Monitor").clicked() {
                        self.commands.push(UiCommand::CaptureMonitor { monitor_index: None });
                    }
                    if secondary_capture_button(ui, UiIcon::Record, "Screen recording").clicked() {
                        self.commands.push(UiCommand::StartScreenRecording);
                    }
                    if secondary_capture_button(ui, UiIcon::Gif, "GIF").clicked() {
                        self.commands.push(UiCommand::StartScreenRecordingGif);
                    }
                });
            });

            ui.add_space(10.0);

            if self.session_cards.is_empty() {
                // Empty state: Stohs hotkeys panel listing only allowed active shortcuts
                section_card_frame(ui).show(ui, |ui| {
                    ui.heading("Stohs hotkeys");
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
                            ui.horizontal(|ui| {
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
        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Capture menu").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if primary_button(ui, "Region capture").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::CaptureRegion);
                }
                ui.menu_button("Window list", |ui| {
                    if ui.button("Active window").clicked() {
                        ui.close();
                        self.flyout = NavFlyout::None;
                        self.commands.push(UiCommand::CaptureWindow { hwnd: None });
                    }
                    if !self.windows_menu.is_empty() {
                        ui.separator();
                        for w in &self.windows_menu {
                            if ui.button(&w.title).clicked() {
                                ui.close();
                                self.flyout = NavFlyout::None;
                                self.commands
                                    .push(UiCommand::CaptureWindow { hwnd: Some(w.hwnd) });
                            }
                        }
                    }
                });
                ui.menu_button("Monitor list", |ui| {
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
                });
                if ui.button("Screen recording...").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::StartScreenRecording);
                }
                if ui.button("Screen recording (GIF)...").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::StartScreenRecordingGif);
                }
                if ui.button("Scrolling capture").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::ScrollingCapture);
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .checkbox(
                        &mut self
                            .config
                            .default_task_settings
                            .capture_settings
                            .show_cursor,
                        "Show cursor",
                    )
                    .changed()
                {
                    self.commands.push(UiCommand::SaveConfigs);
                }
                ui.separator();
                ui.label("Screenshot delay (s):");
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
                    .changed()
                {
                    self.commands.push(UiCommand::SaveConfigs);
                }
            });
        });
    }

    fn render_after_capture_flyout(&mut self, ui: &mut Ui) {
        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("After capture tasks").strong());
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
        section_card_frame(ui).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("Tools").strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("Close").clicked() {
                        self.flyout = NavFlyout::None;
                    }
                });
            });
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                if ui.button("Image editor").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenImageEditorEmpty);
                }
                if ui.button("Screen color picker").clicked() {
                    self.flyout = NavFlyout::None;
                    self.commands.push(UiCommand::OpenScreenColorPicker);
                }
                if ui.button("Color picker").clicked() {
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
            ui.horizontal(|ui| {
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
        let cards_meta: Vec<_> = self
            .session_cards
            .iter()
            .map(|c| {
                (
                    c.card_id,
                    c.file_name.clone(),
                    c.file_path.clone(),
                    c.width,
                    c.height,
                    c.timestamp.clone(),
                    c.thumbnail.clone(),
                )
            })
            .collect();

        ui.horizontal(|ui| {
            ui.label(RichText::new(format!("Recent captures ({})", cards_meta.len())).strong());
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.small_button("Clear session").clicked() {
                    self.commands.push(UiCommand::ClearSessionCards);
                }
            });
        });
        ui.add_space(4.0);

        ScrollArea::vertical().show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for (card_id, file_name, file_path, w, h, _ts, thumb) in cards_meta {
                    ui.push_id(card_id, |ui| {
                        let is_selected = self.selected_card_id == Some(card_id);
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
                            .inner_margin(egui::Margin::same(8));

                        let inner = frame.show(ui, |ui| {
                            ui.set_width(190.0);
                            if let Some(ref img) = thumb {
                                let tex = self.card_textures.entry(card_id).or_insert_with(|| {
                                    ui.ctx().load_texture(
                                        format!("stohs_card_{card_id}"),
                                        Arc::new(rgba_to_color_image(img)),
                                        TextureOptions::LINEAR,
                                    )
                                });
                                let aspect = img.width as f32 / (img.height.max(1) as f32);
                                let dw = 186.0f32.min(115.0 * aspect);
                                let dh = dw / aspect.max(0.01);
                                ui.image(egui::load::SizedTexture::new(
                                    tex.id(),
                                    egui::vec2(dw, dh),
                                ));
                            } else {
                                let (rect, _) =
                                    ui.allocate_exact_size(egui::vec2(186.0, 96.0), Sense::hover());
                                ui.painter().rect_filled(
                                    rect,
                                    CornerRadius::same(4),
                                    tokens.bg_nav,
                                );
                            }
                            ui.add_space(4.0);
                            ui.label(RichText::new(&file_name).strong());
                            ui.colored_label(tokens.text_secondary, format!("{w} x {h}"));
                            ui.horizontal(|ui| {
                                if let Some(ref p) = file_path {
                                    if ui.small_button("Edit").clicked() {
                                        self.commands
                                            .push(UiCommand::OpenImageEditorFile(p.clone()));
                                    }
                                    if ui.small_button("Copy").clicked() {
                                        self.commands.push(UiCommand::CopyImageFromFile(p.clone()));
                                    }
                                    if ui.small_button("Pin").clicked() {
                                        self.commands.push(UiCommand::PinFile(p.clone()));
                                    }
                                }
                            });
                        });

                        let resp = ui.interact(
                            inner.response.rect,
                            ui.make_persistent_id(("card_click", card_id)),
                            Sense::click(),
                        );
                        if resp.clicked() {
                            self.selected_card_id = Some(card_id);
                        }
                        if resp.double_clicked()
                            && let Some(ref p) = file_path
                        {
                            self.commands.push(UiCommand::OpenFile(p.clone()));
                        }
                        resp.context_menu(|ui| {
                            if let Some(ref p) = file_path {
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
        });
    }
}

fn nav_button(ui: &mut Ui, icon: UiIcon, label: &str, selected: bool) -> egui::Response {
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
    icon_button(
        ui,
        icon,
        label,
        Some(ui.available_width()),
        32.0,
        fill,
        text_col,
        Stroke::NONE,
        false,
    )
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
