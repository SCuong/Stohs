//! Stohs version, source and license.

use egui::{RichText, Ui, vec2};
use stohs_core::config::SupportedLanguage;
use stohs_core::i18n::translate;

use crate::icons::draw_stohs_brand_mark;
use crate::theme::{ThemeTokens, section_card_frame};

pub fn show_about_panel(ui: &mut Ui, language: SupportedLanguage) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let label = |key, english| translate(language, key, english);
    let mut close = false;

    egui::Frame::NONE
        .inner_margin(egui::Margin::same(14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width().min(520.0));
            ui.spacing_mut().interact_size.y = 44.0;
            ui.horizontal_wrapped(|ui| {
                ui.heading(
                    RichText::new(label("StohsUi_About", "About Stohs"))
                        .size(24.0)
                        .strong(),
                );
                ui.add_space(5.0);
                close = ui.button(label("StohsUi_Close", "Close")).clicked();
            });
            ui.add_space(12.0);

            section_card_frame(ui).show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(56.0, 56.0), egui::Sense::hover());
                    draw_stohs_brand_mark(ui.painter(), rect);
                    ui.vertical(|ui| {
                        ui.label(RichText::new("Stohs").size(20.0).strong());
                        ui.colored_label(tokens.text_secondary, env!("CARGO_PKG_VERSION"));
                    });
                });
                ui.add_space(12.0);
                ui.label(label(
                    "StohsUi_AboutSummary",
                    "Capture, annotate, and record the screen on Windows.",
                ));
                ui.add_space(8.0);
                ui.label(label(
                    "StohsUi_AboutCopyright",
                    "Copyright © 2007–2026 ShareX Team and © 2026 Stohs contributors.",
                ));
                ui.label(label(
                    "StohsUi_AboutWarranty",
                    "You may redistribute Stohs under the GPL. It comes without warranty.",
                ));
                ui.add_space(12.0);
                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    ui.hyperlink_to(
                        label("StohsUi_SourceCode", "Source code"),
                        "https://github.com/SCuong/Stohs",
                    );
                    ui.hyperlink_to(
                        "GPL-3.0-or-later",
                        "https://github.com/SCuong/Stohs/blob/main/LICENSE.txt",
                    );
                });
            });
        });

    close
}
