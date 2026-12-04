//! Hotkey Settings management view (`HotkeysConfig` with strict `ALLOWED_JOBS` filtering).

use egui::{ComboBox, Key, RichText, ScrollArea, Ui};
use stohs_core::config::{
    AfterCaptureTasks, HotkeySettings, HotkeyStatus, HotkeyType, HotkeysConfig, InputKey,
};

use crate::actions::UiCommand;
use crate::theme::{ThemeTokens, primary_button, section_card_frame};
use crate::{after_capture_task_label, hotkey_type_label};

#[derive(Default)]
pub struct HotkeySettingsViewState {
    pub selected_index: Option<usize>,
    pub capturing_index: Option<usize>,
    pub binding_error: Option<&'static str>,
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

    section_card_frame(ui).show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.heading("Hotkey settings");
            ui.add_space(8.0);
            if ui.button("Add").clicked() {
                hotkeys.hotkeys.push(HotkeySettings::new(
                    HotkeyType::RectangleRegion,
                    InputKey::default(),
                ));
                state.selected_index = Some(hotkeys.hotkeys.len().saturating_sub(1));
                commands.push(UiCommand::SaveConfigs);
            }
            if ui.button("Reset hotkeys").clicked() {
                hotkeys.hotkeys = HotkeysConfig::default_hotkey_list();
                state.selected_index = (!hotkeys.hotkeys.is_empty()).then_some(0);
                state.capturing_index = None;
                commands.push(UiCommand::ResetHotkeys);
            }
            if primary_button(ui, "Done").clicked() {
                state.capturing_index = None;
                commands.push(UiCommand::ReRegisterHotkeys);
                commands.push(UiCommand::SaveConfigs);
                close = true;
            }
        });
        if let Some(message) = state.binding_error {
            ui.colored_label(tokens.danger, message);
        }
        ui.separator();

        let mut remove_idx: Option<usize> = None;

        ScrollArea::vertical()
            .max_height((ui.available_height() - 8.0).max(180.0))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                for (idx, item) in hotkeys.hotkeys.iter_mut().enumerate() {
                    ui.push_id(idx, |ui| {
                        ui.group(|ui| {
                            ui.set_width((ui.available_width() - 4.0).max(180.0));
                            ui.horizontal_wrapped(|ui| {
                                let is_capturing = state.capturing_index == Some(idx);
                                let key_text = if is_capturing {
                                    "Press shortcut... (Esc cancels)".to_string()
                                } else {
                                    item.hotkey_info.hotkey.to_string()
                                };
                                if ui.button(&key_text).clicked() {
                                    state.binding_error = None;
                                    state.capturing_index =
                                        if is_capturing { None } else { Some(idx) };
                                }

                                ComboBox::from_label(format!("#{}", idx + 1))
                                    .selected_text(hotkey_type_label(item.task_settings.job))
                                    .width(138.0)
                                    .show_ui(ui, |ui| {
                                        for &allowed in &HotkeyType::ALLOWED_JOBS {
                                            if ui
                                                .selectable_value(
                                                    &mut item.task_settings.job,
                                                    allowed,
                                                    hotkey_type_label(allowed),
                                                )
                                                .changed()
                                            {
                                                commands.push(UiCommand::ReRegisterHotkeys);
                                            }
                                        }
                                    });

                                let status_label = match item.hotkey_info.status {
                                    HotkeyStatus::Registered => "Registered",
                                    HotkeyStatus::Failed => "Conflict",
                                    HotkeyStatus::NotConfigured => "Not set",
                                };
                                let status_col = match item.hotkey_info.status {
                                    HotkeyStatus::Failed => tokens.danger,
                                    _ => tokens.text_secondary,
                                };
                                ui.colored_label(status_col, status_label);

                                let is_selected = state.selected_index == Some(idx);
                                if ui.selectable_label(is_selected, "Override").clicked() {
                                    state.selected_index =
                                        if is_selected { None } else { Some(idx) };
                                }
                                if ui.small_button("Remove").clicked() {
                                    remove_idx = Some(idx);
                                }
                            });

                            if state.selected_index == Some(idx) {
                                ui.separator();
                                ui.checkbox(
                                    &mut item.task_settings.use_default_after_capture_job,
                                    "Use default after capture tasks",
                                );
                                if !item.task_settings.use_default_after_capture_job {
                                    ui.label(RichText::new("Custom after capture tasks:").small());
                                    ui.horizontal_wrapped(|ui| {
                                        for &flag in &AfterCaptureTasks::SCREENSHOT_UI_TASKS {
                                            let mut on =
                                                item.task_settings.after_capture_job.contains(flag);
                                            if ui
                                                .checkbox(&mut on, after_capture_task_label(flag))
                                                .changed()
                                            {
                                                if on {
                                                    item.task_settings
                                                        .after_capture_job
                                                        .insert(flag);
                                                } else {
                                                    item.task_settings
                                                        .after_capture_job
                                                        .remove(flag);
                                                }
                                            }
                                        }
                                    });
                                }
                            }
                        });
                    });
                    ui.add_space(4.0);
                }
            });

        if let Some(idx) = remove_idx
            && idx < hotkeys.hotkeys.len()
        {
            hotkeys.hotkeys.remove(idx);
            state.selected_index = None;
            state.capturing_index = None;
            commands.push(UiCommand::ReRegisterHotkeys);
            commands.push(UiCommand::SaveConfigs);
        }
    });

    close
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
