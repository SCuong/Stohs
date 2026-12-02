//! Minimal About view (`Stohs (Rust)` metadata and GPL-3.0 licensing summary).

use egui::Ui;

use crate::theme::{ThemeTokens, primary_button, section_card_frame};

pub fn show_about_panel(ui: &mut Ui) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let mut close = false;

    section_card_frame(ui).show(ui, |ui| {
        ui.set_max_width(480.0);
        ui.heading("About Stohs");
        ui.add_space(4.0);
        ui.colored_label(
            tokens.text_secondary,
            format!(
                "Version {} — Native Rust Windows screenshot utility",
                env!("CARGO_PKG_VERSION")
            ),
        );
        ui.add_space(10.0);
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
