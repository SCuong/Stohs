//! Hotkey Settings management view (`HotkeysConfig` with strict `ALLOWED_JOBS` filtering).

use egui::{Align, Button, ComboBox, Frame, Key, Margin, RichText, ScrollArea, Ui, vec2};
use stohs_core::config::{
    HotkeyInfo, HotkeySettings, HotkeyStatus, HotkeyType, HotkeysConfig, InputKey,
    SupportedLanguage,
};

use stohs_core::i18n::translate;

use crate::actions::UiCommand;
use crate::hotkey_type_label;
use crate::icons::UiIcon;
use crate::theme::{ThemeTokens, action_button, action_name, action_width, section_card_frame};

#[derive(Clone, Copy)]
pub enum HotkeyBindingError {
    MissingShortcut,
    ModifierOnly,
    AlreadyAssigned,
    WindowsRegistrationFailed,
}

impl HotkeyBindingError {
    fn label(self, language: SupportedLanguage) -> &'static str {
        let (key, english) = match self {
            Self::MissingShortcut => (
                "HotkeySettingsWindow_MissingShortcut",
                "This shortcut no longer exists.",
            ),
            Self::ModifierOnly => (
                "HotkeySettingsWindow_ModifierOnly",
                "Choose a key other than a modifier.",
            ),
            Self::AlreadyAssigned => (
                "HotkeySettingsWindow_AlreadyAssigned",
                "This shortcut belongs to another Stohs action. The previous binding was kept.",
            ),
            Self::WindowsRegistrationFailed => (
                "HotkeySettingsWindow_WindowsRegistrationFailed",
                "Windows could not register this shortcut. The previous binding was kept.",
            ),
        };
        translate(language, key, english)
    }
}

#[derive(Default)]
pub struct HotkeySettingsViewState {
    pub selected_index: Option<usize>,
    pub capturing_index: Option<usize>,
    pub binding_error: Option<HotkeyBindingError>,
}

impl HotkeySettingsViewState {
    pub fn finish_binding(&mut self, key: InputKey, win: bool) -> Option<UiCommand> {
        let index = self.capturing_index.take()?;
        self.binding_error = None;
        Some(UiCommand::BindHotkey { index, key, win })
    }
}

pub fn show_hotkey_settings(
    ui: &mut Ui,
    hotkeys: &mut HotkeysConfig,
    language: SupportedLanguage,
    state: &mut HotkeySettingsViewState,
    commands: &mut Vec<UiCommand>,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;

    // Handle active key capture if the user clicked the key-bind button.
    if let Some(idx) = state.capturing_index
        && hotkeys.hotkeys.get(idx).is_some()
    {
        let mut captured: Option<InputKey> = None;
        let mut cancelled = false;
        ui.input(|i| {
            if i.key_pressed(Key::Escape) {
                cancelled = true;
                return;
            }
            for ev in &i.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = ev
                    && let Some(vk) = egui_key_to_vk(*key)
                {
                    captured = Some(InputKey::new(
                        vk,
                        modifiers.ctrl,
                        modifiers.shift,
                        modifiers.alt,
                    ));
                }
            }
        });
        if cancelled {
            state.capturing_index = None;
        } else if let Some(new_key) = captured
            && let Some(command) = state.finish_binding(new_key, false)
        {
            commands.push(command);
        }
    }

    let label = |key, english| translate(language, key, english).trim_end_matches(['.', '…']);
    Frame::NONE.inner_margin(Margin::same(14)).show(ui, |ui| {
        ui.set_width(ui.available_width().min(780.0));
        ui.spacing_mut().interact_size.y = 44.0;
        let title = RichText::new(label("MainMenuBuilder_HotkeySettings", "Hotkey settings"))
            .size(29.0)
            .strong();
        let mut added = false;
        let mut toolbar = |ui: &mut Ui| {
            let width = action_width(ui, 3);
            let add_shortcut = label("HotkeySettingsWindow_AddShortcut", "Add shortcut");
            let add_caption = if width < 104.0 {
                label("StohsUi_AddAction", "Add")
            } else {
                add_shortcut
            };
            if action_name(action_button(ui, add_caption, width, true), add_shortcut).clicked() {
                hotkeys.hotkeys.push(HotkeySettings::new(
                    HotkeyType::RectangleRegion,
                    InputKey::default(),
                ));
                state.selected_index = Some(hotkeys.hotkeys.len() - 1);
                state.capturing_index = None;
                state.binding_error = None;
                commands.push(UiCommand::SaveConfigs);
                added = true;
            }
            if action_button(
                ui,
                label("HotkeySettingsWindow_Reset", "Reset hotkeys"),
                width,
                false,
            )
            .clicked()
            {
                hotkeys.hotkeys = HotkeysConfig::default_hotkey_list();
                *state = HotkeySettingsViewState::default();
                commands.push(UiCommand::ResetHotkeys);
            }
            if action_button(ui, label("HotkeySettingsWindow_Done", "Done"), width, false).clicked()
            {
                state.capturing_index = None;
                commands.push(UiCommand::ReRegisterHotkeys);
                commands.push(UiCommand::SaveConfigs);
                close = true;
            }
        };
        if ui.available_width() >= 642.0 {
            ui.horizontal(|ui| {
                ui.heading(title);
                ui.with_layout(egui::Layout::right_to_left(Align::Center), &mut toolbar);
            });
        } else {
            ui.heading(title);
            ui.horizontal_wrapped(&mut toolbar);
        }
        if let Some(error) = state.binding_error {
            ui.colored_label(tokens.danger, error.label(language));
        }
        ui.add_space(20.0);

        let mut remove_idx = None;
        let last = hotkeys.hotkeys.len().saturating_sub(1);
        ScrollArea::vertical()
            .auto_shrink([false, false])
            .show(ui, |ui| {
                section_card_frame(ui)
                    .inner_margin(Margin::same(16))
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        if hotkeys.hotkeys.is_empty() {
                            ui.label(label(
                                "HotkeySettingsWindow_Empty",
                                "No shortcuts configured",
                            ));
                        }

                        for (idx, item) in hotkeys.hotkeys.iter_mut().enumerate() {
                            ui.push_id(idx, |ui| {
                                let width = ui.available_width();
                                let job = item.task_settings.job;
                                let capturing = state.capturing_index == Some(idx);
                                let expanded = state.selected_index == Some(idx);
                                let info = &item.hotkey_info;
                                let shortcut = if capturing {
                                    label("HotkeySettingsWindow_PressAHotkey", "Press shortcut")
                                        .into()
                                } else {
                                    shortcut_label(info).unwrap_or_else(|| {
                                        label("HotkeySettingsWindow_SetShortcut", "Set shortcut")
                                            .into()
                                    })
                                };

                                let compact = width < 600.0;
                                let job_title = |ui: &mut Ui| {
                                    let (rect, _) = ui.allocate_exact_size(
                                        vec2(40.0, 40.0),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(rect, 10.0, tokens.bg_nav);
                                    let icon = match job {
                                        HotkeyType::RectangleRegion
                                        | HotkeyType::ScrollingCapture => UiIcon::Region,
                                        HotkeyType::ScreenRecorder => UiIcon::Record,
                                        HotkeyType::ScreenRecorderGIF => UiIcon::Gif,
                                        HotkeyType::OpenMainWindow => UiIcon::Window,
                                        _ => UiIcon::Hotkeys,
                                    };
                                    icon.paint(
                                        ui.painter(),
                                        rect.shrink(8.0),
                                        ui.visuals().hyperlink_color,
                                    );
                                    let job = job_label(language, job);
                                    let title =
                                        egui::Label::new(RichText::new(job).strong().size(15.0));
                                    ui.add(if compact {
                                        title.wrap()
                                    } else {
                                        title.truncate()
                                    })
                                    .on_hover_text(job);
                                };
                                let options = |ui: &mut Ui| {
                                    ui.add(
                                        Button::new(label(
                                            "HotkeySettingsWindow_Details",
                                            "Options",
                                        ))
                                        .selected(expanded)
                                        .frame_when_inactive(false),
                                    )
                                    .clicked()
                                };
                                let binding = |ui: &mut Ui| {
                                    if !capturing && info.is_valid_hotkey() {
                                        keycap_binding(ui, &shortcut).on_hover_text(label(
                                            "StohsUi_RebindShortcut",
                                            "Change shortcut",
                                        ))
                                    } else {
                                        ui.add(Button::new(shortcut).selected(capturing))
                                    }
                                    .clicked()
                                };
                                let (change_binding, toggle_options) = if compact {
                                    let show_options = ui
                                        .horizontal(|ui| {
                                            ui.with_layout(
                                                egui::Layout::right_to_left(Align::Center),
                                                |ui| {
                                                    let show_options = options(ui);
                                                    ui.with_layout(
                                                        egui::Layout::left_to_right(Align::Center),
                                                        job_title,
                                                    );
                                                    show_options
                                                },
                                            )
                                            .inner
                                        })
                                        .inner;
                                    (binding(ui), show_options)
                                } else {
                                    ui.horizontal(|ui| {
                                        ui.with_layout(
                                            egui::Layout::right_to_left(Align::Center),
                                            |ui| {
                                                let show_options = options(ui);
                                                let change_binding = ui
                                                    .with_layout(
                                                        egui::Layout::left_to_right(Align::Center),
                                                        |ui| {
                                                            let title_width =
                                                                (width * 0.43).min(292.0);
                                                            ui.allocate_ui_with_layout(
                                                                vec2(title_width, 44.0),
                                                                egui::Layout::left_to_right(
                                                                    Align::Center,
                                                                ),
                                                                |ui| {
                                                                    ui.set_width(title_width);
                                                                    job_title(ui);
                                                                },
                                                            );
                                                            binding(ui)
                                                        },
                                                    )
                                                    .inner;
                                                (change_binding, show_options)
                                            },
                                        )
                                        .inner
                                    })
                                    .inner
                                };
                                if change_binding {
                                    state.binding_error = None;
                                    state.capturing_index = (!capturing).then_some(idx);
                                }
                                if toggle_options {
                                    state.selected_index = (!expanded).then_some(idx);
                                }

                                if capturing {
                                    ui.label(
                                        RichText::new(label(
                                            "HotkeySettingsWindow_EscapeToCancel",
                                            "Esc to cancel",
                                        ))
                                        .color(tokens.text_secondary),
                                    );
                                } else if info.status == HotkeyStatus::Failed {
                                    ui.colored_label(
                                        tokens.danger,
                                        label(
                                            "HotkeySettingsWindow_RegistrationFailed",
                                            "Shortcut unavailable",
                                        ),
                                    );
                                }

                                if state.selected_index == Some(idx) {
                                    ui.add_space(5.0);
                                    Frame::NONE
                                        .fill(tokens.bg_canvas)
                                        .corner_radius(egui::CornerRadius::same(6))
                                        .inner_margin(Margin::same(12))
                                        .show(ui, |ui| {
                                            ui.set_min_width(ui.available_width());
                                            let task = ui.label(
                                                RichText::new(label(
                                                    "HotkeySettingsWindow_Action",
                                                    "Action",
                                                ))
                                                .strong(),
                                            );
                                            ComboBox::from_id_salt("action")
                                                .width(ui.available_width().min(285.0))
                                                .selected_text(job_label(language, job))
                                                .show_ui(ui, |ui| {
                                                    for &job in &HotkeyType::ALLOWED_JOBS {
                                                        if ui
                                                            .selectable_value(
                                                                &mut item.task_settings.job,
                                                                job,
                                                                job_label(language, job),
                                                            )
                                                            .changed()
                                                        {
                                                            commands
                                                                .push(UiCommand::ReRegisterHotkeys);
                                                        }
                                                    }
                                                })
                                                .response
                                                .labelled_by(task.id);
                                            ui.add_space(6.0);
                                            if edit_after_capture_tasks(ui, item, language) {
                                                commands.push(UiCommand::SaveConfigs);
                                            }
                                            if ui
                                                .button(label(
                                                    "HotkeySettingsWindow_Remove",
                                                    "Remove",
                                                ))
                                                .clicked()
                                            {
                                                remove_idx = Some(idx);
                                            }
                                        });
                                }
                            });
                            if idx != last {
                                ui.add_space(5.0);
                                ui.separator();
                                ui.add_space(5.0);
                            }
                        }
                        if added {
                            ui.scroll_to_cursor(Some(Align::BOTTOM));
                        }
                    });
            });

        if let Some(idx) = remove_idx {
            hotkeys.hotkeys.remove(idx);
            *state = HotkeySettingsViewState::default();
            commands.push(UiCommand::ReRegisterHotkeys);
            commands.push(UiCommand::SaveConfigs);
        }
    });

    close
}

pub(crate) fn job_label(language: SupportedLanguage, job: HotkeyType) -> &'static str {
    let resource = match job {
        HotkeyType::None => "HotkeySettingsWindow_NoAction",
        HotkeyType::RectangleRegion => "HotkeySettingsWindow_CaptureRegion",
        HotkeyType::ScrollingCapture => "MainMenuBuilder_ScrollingCapture",
        HotkeyType::ScreenRecorder => "MainMenuBuilder_ScreenRecording",
        HotkeyType::ScreenRecorderGIF => "MainMenuBuilder_ScreenRecordingGif",
        HotkeyType::ImageEditor => "MainMenuBuilder_ImageEditor",
        HotkeyType::PhotoEditor => "MainMenuBuilder_PhotoEditor",
        HotkeyType::OpenMainWindow => "HotkeySettingsWindow_OpenMainWindow",
        HotkeyType::DisableHotkeys => "MainMenuBuilder_DisableHotkeys",
        _ => return hotkey_type_label(job),
    };
    translate(language, resource, hotkey_type_label(job)).trim_end_matches(['.', '…'])
}

pub(crate) fn shortcut_label(info: &HotkeyInfo) -> Option<String> {
    info.is_valid_hotkey().then(|| {
        let prefix = if info.win { "Win + " } else { "" };
        format!("{prefix}{}", info.hotkey)
    })
}

fn edit_after_capture_tasks(
    ui: &mut Ui,
    item: &mut HotkeySettings,
    language: SupportedLanguage,
) -> bool {
    let task = &mut item.task_settings;
    let mut changed = ui
        .checkbox(
            &mut task.use_default_after_capture_job,
            translate(
                language,
                "HotkeySettingsWindow_UseDefaultTasks",
                "Use default after capture tasks",
            ),
        )
        .changed();
    if !task.use_default_after_capture_job {
        changed |= crate::after_capture::render_task_groups(
            ui,
            &mut task.after_capture_job,
            language,
            false,
        );
    }
    changed
}

fn keycap_binding(ui: &mut Ui, shortcut: &str) -> egui::Response {
    let tokens = ThemeTokens::for_ui(ui);
    let keys: Vec<_> = shortcut
        .split(" + ")
        .map(|key| {
            ui.painter().layout_no_wrap(
                key.to_owned(),
                egui::FontId::proportional(13.5),
                tokens.text_primary,
            )
        })
        .collect();
    let gap = 5.0;
    let pad = 8.0;
    let keys_width = keys.iter().map(|key| key.size().x + 2.0 * pad).sum::<f32>()
        + gap * keys.len().saturating_sub(1) as f32;
    let width = keys_width + 12.0;
    if width > ui.available_width() && width > 252.0 {
        return ui.add(Button::new(RichText::new(shortcut).monospace()).wrap());
    }

    let (rect, response) = ui.allocate_exact_size(vec2(width, 44.0), egui::Sense::click());
    response
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), shortcut));
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        let pressed = response.is_pointer_button_down_on();
        let active = response.hovered() || response.has_focus();
        let mut x = rect.left() + 6.0;
        let rim = if active {
            ui.visuals().hyperlink_color
        } else {
            tokens.border_hairline
        };
        for key in keys {
            let key_width = key.size().x + 2.0 * pad;
            let face = egui::Rect::from_min_size(
                egui::pos2(x, rect.center().y - if pressed { 12.0 } else { 14.0 }),
                vec2(key_width, 28.0),
            );
            if !pressed {
                painter.rect_filled(face.translate(vec2(0.0, 2.0)), 6.0, tokens.border_hairline);
            }
            painter.rect(
                face,
                6.0,
                tokens.bg_input,
                egui::Stroke::new(1.0, rim),
                egui::StrokeKind::Inside,
            );
            painter.galley(face.center() - key.size() * 0.5, key, tokens.text_primary);
            x += key_width + gap;
        }
        if response.has_focus() {
            painter.rect_stroke(
                rect.shrink(1.0),
                8.0,
                egui::Stroke::new(1.0, rim),
                egui::StrokeKind::Inside,
            );
        }
    }
    response
}

fn egui_key_to_vk(key: Key) -> Option<u16> {
    Some(match key {
        Key::A => 0x41,
        Key::B => 0x42,
        Key::C => 0x43,
        Key::D => 0x44,
        Key::E => 0x45,
        Key::F => 0x46,
        Key::G => 0x47,
        Key::H => 0x48,
        Key::I => 0x49,
        Key::J => 0x4A,
        Key::K => 0x4B,
        Key::L => 0x4C,
        Key::M => 0x4D,
        Key::N => 0x4E,
        Key::O => 0x4F,
        Key::P => 0x50,
        Key::Q => 0x51,
        Key::R => 0x52,
        Key::S => 0x53,
        Key::T => 0x54,
        Key::U => 0x55,
        Key::V => 0x56,
        Key::W => 0x57,
        Key::X => 0x58,
        Key::Y => 0x59,
        Key::Z => 0x5A,
        Key::Num0 => 0x30,
        Key::Num1 => 0x31,
        Key::Num2 => 0x32,
        Key::Num3 => 0x33,
        Key::Num4 => 0x34,
        Key::Num5 => 0x35,
        Key::Num6 => 0x36,
        Key::Num7 => 0x37,
        Key::Num8 => 0x38,
        Key::Num9 => 0x39,
        Key::F1 => 0x70,
        Key::F2 => 0x71,
        Key::F3 => 0x72,
        Key::F4 => 0x73,
        Key::F5 => 0x74,
        Key::F6 => 0x75,
        Key::F7 => 0x76,
        Key::F8 => 0x77,
        Key::F9 => 0x78,
        Key::F10 => 0x79,
        Key::F11 => 0x7A,
        Key::F12 => 0x7B,
        Key::Space => 0x20,
        Key::Insert => 0x2D,
        Key::Delete => 0x2E,
        Key::Home => 0x24,
        Key::End => 0x23,
        Key::PageUp => 0x21,
        Key::PageDown => 0x22,
        Key::ArrowLeft => 0x25,
        Key::ArrowUp => 0x26,
        Key::ArrowRight => 0x27,
        Key::ArrowDown => 0x28,
        _ => return None,
    })
}
