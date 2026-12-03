//! Minimal About view (`Stohs (Rust)` metadata and GPL-3.0 licensing summary).

use egui::{Ui, vec2};

use crate::icons::draw_stohs_brand_mark;
use crate::theme::{ThemeTokens, primary_button, section_card_frame};

pub fn show_about_panel(ui: &mut Ui) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;

    section_card_frame(ui).show(ui, |ui| {
        ui.set_max_width(ui.available_width().min(480.0));
        ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(52.0, 52.0), egui::Sense::hover());
            if ui.is_rect_visible(rect) {
                draw_stohs_brand_mark(ui.painter(), rect);
            }
            ui.add_space(6.0);
            ui.vertical(|ui| {
                ui.heading("About Stohs");
                ui.add_space(2.0);
                ui.colored_label(
                    tokens.text_secondary,
                    format!(
                        "Version {} — Native Rust Windows screenshot utility",
                        env!("CARGO_PKG_VERSION")
                    ),
                );
            });
        });
        ui.add_space(12.0);
        ui.label("Workflow: Region Capture -> Annotate / Edit -> Save & Clipboard.");
        ui.label("Architecture: Win32 + Direct2D/DirectWrite + Direct3D 11 + tiny-skia + SQLite.");
        ui.add_space(6.0);
        ui.label("License: GNU General Public License v3.0 or later (GPL-3.0-or-later).");
        ui.add_space(8.0);
        ui.hyperlink_to("GitHub Repository", "https://github.com/SCuong/Stohs");
        ui.add_space(12.0);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if primary_button(ui, "Close").clicked() {
                close = true;
            }
        });
    });

    close
}
