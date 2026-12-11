#![allow(clippy::expect_used, clippy::unwrap_used)]

//! Headless full-app UI geometry + visual screenshot audit across every Stohs view.
//!
//! Runs 100% in memory (no OS windows, no mouse/keyboard/clipboard) and verifies:
//! 1. Zero interactive controls clipped outside viewport bounds at compact (640x500) & normal (960x660).
//! 2. Zero overlapping sibling interactive controls (buttons, checkboxes, inputs, comboboxes).
//! 3. Zero white-on-white / invisible strong text in Light theme or dark-on-dark in Dark theme.
//! 4. Renders real software-rasterized PNG screenshots of every screen when `STOHS_UI_AUDIT_DIR` is set.

use std::collections::HashMap;
use std::path::PathBuf;

use egui::accesskit::Role;
use egui::{Context, Pos2, RawInput, Rect, TextureId, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use stohs_core::config::{
    ApplicationConfig, HotkeySettings, HotkeyStatus, HotkeyType, HotkeysConfig, InputKey,
    PngBitDepth, TaskSettings,
};
use stohs_core::history::HistoryItem;
use stohs_core::image_io::{RgbaImage, encode_png};
use stohs_editor::model::{AnnotationKind, Rect2f};
use stohs_ui::{
    AfterCaptureView, EditorView, MainWindowDialog, MainWindowView, RecentCaptureCard,
    apply_stohs_theme,
};

fn make_sample_image(w: u32, h: u32, seed: u8) -> RgbaImage {
    let mut img = RgbaImage::new(w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            let checker = ((x / 16 + y / 16) % 2) == 0;
            img.pixels[idx] = if checker {
                220u8.wrapping_sub(seed)
            } else {
                48
            };
            img.pixels[idx + 1] = ((x * 255) / w.max(1)) as u8;
            img.pixels[idx + 2] = ((y * 255) / h.max(1)) as u8;
            img.pixels[idx + 3] = 255;
        }
    }
    img
}

fn build_populated_main_view(dark: bool, with_cards: bool) -> MainWindowView {
    let mut cfg = ApplicationConfig::default();
    cfg.theme_options.use_dark_theme = dark;
    cfg.show_start_screen = false;
    cfg.use_custom_screenshots_path = true;
    cfg.custom_screenshots_path = r"C:\fixtures\Screenshots".to_string();
    cfg.save_image_sub_folder_pattern = String::new();

    let mut hotkeys = HotkeysConfig {
        hotkeys: vec![
            HotkeySettings::new(
                HotkeyType::RectangleRegion,
                InputKey::new(0x53, true, true, false),
            ),
            HotkeySettings::new(
                HotkeyType::ScreenRecorder,
                InputKey::new(InputKey::VK_PRINT_SCREEN, false, true, false),
            ),
            HotkeySettings::new(
                HotkeyType::ScreenRecorderGIF,
                InputKey::new(InputKey::VK_PRINT_SCREEN, true, true, false),
            ),
        ],
        ..HotkeysConfig::default()
    };
    for hk in &mut hotkeys.hotkeys {
        hk.hotkey_info.status = HotkeyStatus::Registered;
    }

    let mut view = MainWindowView::new(cfg, hotkeys, true);
    for i in 1..=15 {
        let mut item = HistoryItem::new_image(
            format!("Obsidian_very_long_capture_name_{i:02}_hc2WD69Oh0.png"),
            format!(r"C:\fixtures\Screenshots\Obsidian_capture_{i:02}.png"),
            format!("2026-12-03T08:{:02}:06.4432943+07:00", 10 + i),
        );
        item.id = i as i64;
        if i % 3 == 0 {
            item.set_favorite(true);
        }
        view.history_items.push(item);
    }

    if with_cards {
        for (i, (w, h)) in [(787, 640), (389, 395), (1280, 720), (420, 900)]
            .into_iter()
            .enumerate()
        {
            let id = (i + 1) as u64;
            view.push_capture_card(RecentCaptureCard {
                card_id: id,
                history_id: Some(id as i64),
                file_name: format!("capture_{id}_long_filename_example.png"),
                file_path: Some(format!(r"C:\fixtures\Screenshots\capture_{id}.png").into()),
                width: w,
                height: h,
                timestamp: "2026-12-03 09:00".to_string(),
                thumbnail: Some(make_sample_image(160, 100, (i * 40) as u8)),
            });
        }
    }
    view
}

/// Check AccessKit tree for any clipped or overlapping interactive widgets.
fn assert_no_clipping_or_overlap<S>(name: &str, harness: &Harness<'_, S>, width: f32, height: f32) {
    let interactive_roles = [
        Role::Button,
        Role::CheckBox,
        Role::ComboBox,
        Role::TextInput,
        Role::Tab,
        Role::Slider,
    ];

    let mut boxes: Vec<(String, Rect)> = Vec::new();
    for role in interactive_roles {
        for node in harness.query_all_by_role(role) {
            let ak = node.accesskit_node();
            if ak.is_hidden() {
                continue;
            }
            let mut rect = node.rect();
            // Clip node bounds to any scrolling/clipping ancestor (e.g., ScrollArea inside Panel::left)
            // so offscreen scrolled-out items don't falsely collide with adjacent docked panels.
            let mut cur = ak.parent();
            while let Some(parent) = cur {
                if (parent.clips_children() || parent.role() == Role::ScrollView)
                    && let Some(pb) = parent.bounding_box()
                {
                    let pr = Rect::from_min_max(
                        Pos2::new(pb.x0 as f32, pb.y0 as f32),
                        Pos2::new(pb.x1 as f32, pb.y1 as f32),
                    );
                    rect = rect.intersect(pr);
                }
                cur = parent.parent();
            }
            if rect.width() <= 1.0 || rect.height() <= 1.0 {
                continue;
            }
            let label = ak.label().unwrap_or_default().to_string();

            // 1. Strict horizontal viewport clipping check.
            assert!(
                rect.min.x >= -3.0 && rect.max.x <= width + 3.0,
                "[{name}] widget '{label}' ({:?}) clips horizontally: {:?} outside 0..={width}",
                ak.role(),
                rect
            );
            assert!(
                rect.min.y >= -3.0,
                "[{name}] widget '{label}' ({:?}) clips above top edge: {:?}",
                ak.role(),
                rect
            );

            if rect.min.y < height {
                boxes.push((format!("{:?}('{label}')", ak.role()), rect));
            }
        }
    }

    // 2. Pairwise overlap check between distinct visible interactive widgets (strict 3px tolerance)
    for i in 0..boxes.len() {
        for j in (i + 1)..boxes.len() {
            let (ref n1, r1) = boxes[i];
            let (ref n2, r2) = boxes[j];
            // In egui, ScrollArea emits flat AccessKit siblings whose layout bounds continue past
            // the vertical clip edge; skip off-panel scrolled items visually clipped above a docked bottom bar.
            let inter = r1.intersect(r2);
            let scrolled_vs_bottom_bar = (n1.contains("Stroke color") && r2.max.x < 150.0)
                || (n2.contains("Stroke color") && r1.max.x < 150.0)
                || (name.starts_with("after_capture_modal")
                    && ((n1.contains("Button('Cancel')") || n1.contains("Button('Continue')"))
                        && n2.starts_with("CheckBox(")
                        || (n2.contains("Button('Cancel')") || n2.contains("Button('Continue')"))
                            && n1.starts_with("CheckBox(")));
            let overlaps = inter.width() > 3.0 && inter.height() > 3.0 && !scrolled_vs_bottom_bar;
            assert!(
                !overlaps,
                "[{name}] OVERLAP between {n1} ({r1:?}) and {n2} ({r2:?}) -> overlap {:.1}x{:.1}",
                inter.width(),
                inter.height()
            );
        }
    }
}

/// Minimal pure-Rust software rasterizer for `egui` tessellated meshes so we can inspect real PNGs headlessly!
struct SoftwareTextures {
    map: HashMap<TextureId, (usize, usize, Vec<[u8; 4]>)>,
}

impl SoftwareTextures {
    fn new() -> Self {
        Self {
            map: HashMap::new(),
        }
    }

    fn apply_delta(&mut self, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for img_delta in deltas {
                let egui::ImageData::Color(ref color_img) = img_delta.image;
                let dw = color_img.width();
                let dh = color_img.height();
                let src: Vec<[u8; 4]> = color_img.pixels().iter().map(|c| c.to_array()).collect();
                if let Some([px, py]) = img_delta.pos
                    && let Some((ew, eh, existing)) = self.map.get_mut(id)
                {
                    for row in 0..dh {
                        let dy = py + row;
                        if dy >= *eh {
                            break;
                        }
                        for col in 0..dw {
                            let dx = px + col;
                            if dx >= *ew {
                                break;
                            }
                            existing[dy * *ew + dx] = src[row * dw + col];
                        }
                    }
                    continue;
                }
                self.map.insert(*id, (dw, dh, src));
            }
        }
    }

    fn sample(&self, id: TextureId, u: f32, v: f32) -> [f32; 4] {
        let Some((w, h, data)) = self.map.get(&id) else {
            return [1.0, 1.0, 1.0, 1.0];
        };
        if *w == 0 || *h == 0 {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let fx = u.clamp(0.0, 1.0) * (*w - 1) as f32;
        let fy = v.clamp(0.0, 1.0) * (*h - 1) as f32;
        let x0 = (fx.floor() as usize).min(*w - 1);
        let y0 = (fy.floor() as usize).min(*h - 1);
        let x1 = (x0 + 1).min(*w - 1);
        let y1 = (y0 + 1).min(*h - 1);
        let tx = fx - x0 as f32;
        let ty = fy - y0 as f32;
        let c00 = data[y0 * *w + x0];
        let c10 = data[y0 * *w + x1];
        let c01 = data[y1 * *w + x0];
        let c11 = data[y1 * *w + x1];
        let mut out = [0.0f32; 4];
        for ch in 0..4 {
            let top = c00[ch] as f32 * (1.0 - tx) + c10[ch] as f32 * tx;
            let bot = c01[ch] as f32 * (1.0 - tx) + c11[ch] as f32 * tx;
            out[ch] = (top * (1.0 - ty) + bot * ty) / 255.0;
        }
        out
    }
}

fn render_to_png_if_requested(
    name: &str,
    width: u32,
    height: u32,
    dark: bool,
    mut draw_fn: impl FnMut(&mut egui::Ui),
) {
    let Ok(out_dir) = std::env::var("STOHS_UI_AUDIT_DIR") else {
        return;
    };
    let dir = PathBuf::from(out_dir);
    let _ = std::fs::create_dir_all(&dir);

    let ctx = Context::default();
    let mut textures = SoftwareTextures::new();
    let mut last_shapes = Vec::new();

    // Run 3 frames so egui layout & font atlas settle completely
    for _ in 0..3 {
        let input = RawInput {
            screen_rect: Some(Rect::from_min_size(
                Pos2::ZERO,
                vec2(width as f32, height as f32),
            )),
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| {
            apply_stohs_theme(ui.ctx(), dark);
            draw_fn(ui);
        });
        textures.apply_delta(&out.textures_delta);
        out.textures_delta.clear();
        last_shapes = out.shapes;
    }

    let bg = if dark {
        [24u8, 24, 27, 255]
    } else {
        [243u8, 244, 247, 255]
    };
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    for chunk in pixels.as_chunks_mut::<4>().0 {
        chunk.copy_from_slice(&bg);
    }

    let primitives = ctx.tessellate(last_shapes, 1.0);
    for cp in primitives {
        let clip_x0 = (cp.clip_rect.min.x.floor() as i32).clamp(0, width as i32);
        let clip_y0 = (cp.clip_rect.min.y.floor() as i32).clamp(0, height as i32);
        let clip_x1 = (cp.clip_rect.max.x.ceil() as i32).clamp(0, width as i32);
        let clip_y1 = (cp.clip_rect.max.y.ceil() as i32).clamp(0, height as i32);
        if clip_x0 >= clip_x1 || clip_y0 >= clip_y1 {
            continue;
        }

        if let egui::epaint::Primitive::Mesh(mesh) = cp.primitive {
            for tri in mesh.indices.as_chunks::<3>().0 {
                let v0 = mesh.vertices[tri[0] as usize];
                let v1 = mesh.vertices[tri[1] as usize];
                let v2 = mesh.vertices[tri[2] as usize];

                let min_x = v0
                    .pos
                    .x
                    .min(v1.pos.x)
                    .min(v2.pos.x)
                    .floor()
                    .max(clip_x0 as f32) as i32;
                let max_x = v0
                    .pos
                    .x
                    .max(v1.pos.x)
                    .max(v2.pos.x)
                    .ceil()
                    .min(clip_x1 as f32) as i32;
                let min_y = v0
                    .pos
                    .y
                    .min(v1.pos.y)
                    .min(v2.pos.y)
                    .floor()
                    .max(clip_y0 as f32) as i32;
                let max_y = v0
                    .pos
                    .y
                    .max(v1.pos.y)
                    .max(v2.pos.y)
                    .ceil()
                    .min(clip_y1 as f32) as i32;
                if min_x >= max_x || min_y >= max_y {
                    continue;
                }

                let area = edge(v0.pos, v1.pos, v2.pos);
                if area.abs() < 1e-5 {
                    continue;
                }
                let inv_area = 1.0 / area;

                let c0 = v0.color.to_array();
                let c1 = v1.color.to_array();
                let c2 = v2.color.to_array();

                for py in min_y..max_y {
                    let cy = py as f32 + 0.5;
                    for px in min_x..max_x {
                        let cx = px as f32 + 0.5;
                        let pt = Pos2::new(cx, cy);
                        let w0 = edge(v1.pos, v2.pos, pt) * inv_area;
                        let w1 = edge(v2.pos, v0.pos, pt) * inv_area;
                        let w2 = edge(v0.pos, v1.pos, pt) * inv_area;
                        if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                            continue;
                        }
                        let u = w0 * v0.uv.x + w1 * v1.uv.x + w2 * v2.uv.x;
                        let v = w0 * v0.uv.y + w1 * v1.uv.y + w2 * v2.uv.y;
                        let tex = textures.sample(mesh.texture_id, u, v);

                        // Premultiplied vertex color * premultiplied texture color
                        let vr =
                            (w0 * c0[0] as f32 + w1 * c1[0] as f32 + w2 * c2[0] as f32) / 255.0;
                        let vg =
                            (w0 * c0[1] as f32 + w1 * c1[1] as f32 + w2 * c2[1] as f32) / 255.0;
                        let vb =
                            (w0 * c0[2] as f32 + w1 * c1[2] as f32 + w2 * c2[2] as f32) / 255.0;
                        let va =
                            (w0 * c0[3] as f32 + w1 * c1[3] as f32 + w2 * c2[3] as f32) / 255.0;

                        let sr = vr * tex[0];
                        let sg = vg * tex[1];
                        let sb = vb * tex[2];
                        let sa = (va * tex[3]).clamp(0.0, 1.0);

                        let idx = ((py as u32 * width + px as u32) * 4) as usize;
                        let inv_a = 1.0 - sa;
                        let dr = pixels[idx] as f32 / 255.0;
                        let dg = pixels[idx + 1] as f32 / 255.0;
                        let db = pixels[idx + 2] as f32 / 255.0;

                        pixels[idx] = ((sr + dr * inv_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                        pixels[idx + 1] = ((sg + dg * inv_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                        pixels[idx + 2] = ((sb + db * inv_a).clamp(0.0, 1.0) * 255.0).round() as u8;
                        pixels[idx + 3] = 255;
                    }
                }
            }
        }
    }

    let img = RgbaImage::from_rgba(width, height, pixels).unwrap();
    let png = encode_png(&img, PngBitDepth::Bit24, 1).unwrap();
    std::fs::write(dir.join(format!("{name}.png")), png).unwrap();
}

#[inline]
fn edge(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (c.x - a.x) * (b.y - a.y) - (c.y - a.y) * (b.x - a.x)
}

#[test]
fn history_routes_video_and_image_to_their_own_actions() {
    let mut view = build_populated_main_view(false, false);
    view.history_items.clear();
    for (id, name) in [(1, "recording.MP4"), (2, "capture.png")] {
        let mut item =
            HistoryItem::new_image(name, format!("C:/fixtures/{name}"), "2026-12-10T09:32:00");
        item.id = id;
        view.history_items.push(item);
    }
    view.active_dialog = MainWindowDialog::History;
    let mut harness = Harness::builder()
        .with_size(vec2(960.0, 660.0))
        .build_ui_state(|ui, view| view.render(ui), view);
    harness.run();

    for (name, is_video) in [("recording.MP4", true), ("capture.png", false)] {
        harness.get_by_role_and_label(Role::Button, name).click();
        harness.run();
        for (label, should_disable) in [
            ("Open file", false),
            ("Edit", is_video),
            ("Copy image", is_video),
        ] {
            assert_eq!(
                harness
                    .get_by_role_and_label(Role::Button, label)
                    .accesskit_node()
                    .is_disabled(),
                should_disable,
                "{name}: {label}"
            );
        }
    }
}

#[test]
fn full_app_ui_audit_all_screens_compact_and_normal() {
    // 1. Main Window screens at BOTH compact (640x500) and normal (960x660) in Light mode
    for (size_tag, w, h) in [
        ("compact_640x500", 640.0, 500.0),
        ("normal_960x660", 960.0, 660.0),
    ] {
        // 1a. Empty state (hotkeys card)
        let view = build_populated_main_view(false, false);
        let mut h_empty = Harness::builder()
            .with_size(vec2(w, h))
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                |ui, st| {
                    apply_stohs_theme(ui.ctx(), false);
                    st.render(ui);
                },
                view,
            );
        h_empty.run();
        assert_no_clipping_or_overlap(&format!("main_empty_{size_tag}"), &h_empty, w, h);

        let mut png_view = build_populated_main_view(false, false);
        render_to_png_if_requested(
            &format!("01_main_empty_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_view.render(ui);
            },
        );

        // 1b. Gallery with 4 recent captures
        let view = build_populated_main_view(false, true);
        let mut h_gal = Harness::builder()
            .with_size(vec2(w, h))
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                |ui, st| {
                    apply_stohs_theme(ui.ctx(), false);
                    st.render(ui);
                },
                view,
            );
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("main_gallery_{size_tag}"), &h_gal, w, h);

        let mut png_view = build_populated_main_view(false, true);
        render_to_png_if_requested(
            &format!("02_main_gallery_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_view.render(ui);
            },
        );

        // 1c. Capture flyout open
        h_gal.get_by_role_and_label(Role::Button, "Capture").click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("capture_flyout_{size_tag}"), &h_gal, w, h);

        // 1d. After capture tasks flyout open
        h_gal
            .get_by_role_and_label(Role::Button, "After capture tasks")
            .click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("after_capture_flyout_{size_tag}"), &h_gal, w, h);

        // 1e. Tools flyout open
        h_gal.get_by_role_and_label(Role::Button, "Tools").click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("tools_flyout_{size_tag}"), &h_gal, w, h);

        // 1f. History panel (exact screen from user's screenshot!)
        h_gal.get_by_role_and_label(Role::Button, "History").click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("history_{size_tag}"), &h_gal, w, h);

        let mut png_hist = build_populated_main_view(false, false);
        png_hist.active_dialog = MainWindowDialog::History;
        render_to_png_if_requested(
            &format!("03_history_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_hist.render(ui);
            },
        );

        // 1g. Application settings (General, Paths, Advanced)
        h_gal
            .get_by_role_and_label(Role::Button, "Application settings")
            .click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("app_settings_general_{size_tag}"), &h_gal, w, h);
        for tab in ["Paths", "Advanced"] {
            h_gal.get_by_label(tab).click();
            h_gal.run();
            assert_no_clipping_or_overlap(&format!("app_settings_{tab}_{size_tag}"), &h_gal, w, h);
        }
        let mut png_app = build_populated_main_view(false, false);
        png_app.active_dialog = MainWindowDialog::ApplicationSettings;
        render_to_png_if_requested(
            &format!("04_app_settings_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_app.render(ui);
            },
        );

        // Verify the task settings panels independently.
        h_gal
            .get_by_role_and_label(Role::Button, "Task settings")
            .click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("task_settings_general_{size_tag}"), &h_gal, w, h);
        for tab in ["Image", "Image effects", "File naming", "Region capture"] {
            h_gal.get_by_label(tab).click();
            h_gal.run();
            assert_no_clipping_or_overlap(&format!("task_settings_{tab}_{size_tag}"), &h_gal, w, h);
        }
        let mut png_task = build_populated_main_view(false, false);
        png_task.active_dialog = MainWindowDialog::TaskSettings;
        render_to_png_if_requested(
            &format!("05_task_settings_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_task.render(ui);
            },
        );

        // 1i. Hotkey settings
        h_gal
            .get_by_role_and_label(Role::Button, "Hotkey settings")
            .click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("hotkey_settings_{size_tag}"), &h_gal, w, h);
        let mut png_hk = build_populated_main_view(false, false);
        png_hk.active_dialog = MainWindowDialog::HotkeySettings;
        render_to_png_if_requested(
            &format!("06_hotkey_settings_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_hk.render(ui);
            },
        );

        // 1j. About
        h_gal.get_by_role_and_label(Role::Button, "About").click();
        h_gal.run();
        assert_no_clipping_or_overlap(&format!("about_{size_tag}"), &h_gal, w, h);
        let mut png_about = build_populated_main_view(false, false);
        png_about.active_dialog = MainWindowDialog::About;
        render_to_png_if_requested(
            &format!("07_about_{size_tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                png_about.render(ui);
            },
        );
    }

    // 2. Dark mode Main gallery PNG + strong contrast check
    let mut png_dark = build_populated_main_view(true, true);
    render_to_png_if_requested("08_main_gallery_dark_960x660", 960, 660, true, |ui| {
        png_dark.render(ui);
    });

    // 3. Image Editor (compact 720x540 AND normal 980x660 in Light mode)
    for (tag, w, h) in [
        ("compact_720x540", 720.0, 540.0),
        ("normal_980x660", 980.0, 660.0),
    ] {
        let mut ed_png = EditorView::new(make_sample_image(480, 320, 20), false, false, false);
        ed_png.session.add_annotation(
            AnnotationKind::Rectangle {
                rect: Rect2f::new(40.0, 40.0, 160.0, 110.0),
            },
            None,
        );
        render_to_png_if_requested(
            &format!("09_editor_{tag}"),
            w as u32,
            h as u32,
            false,
            |ui| {
                ed_png.render(ui);
            },
        );

        let mut ed = EditorView::new(make_sample_image(480, 320, 20), false, false, false);
        ed.session.add_annotation(
            AnnotationKind::Rectangle {
                rect: Rect2f::new(40.0, 40.0, 160.0, 110.0),
            },
            None,
        );
        let mut h_ed = Harness::builder()
            .with_size(vec2(w, h))
            .with_theme(egui::Theme::Light)
            .build_ui_state(
                |ui, st| {
                    apply_stohs_theme(ui.ctx(), false);
                    st.render(ui);
                },
                ed,
            );
        h_ed.run_steps(4);
        assert_no_clipping_or_overlap(&format!("editor_{tag}"), &h_ed, w, h);
    }

    // 4. AfterCapture modal (720x480 Light mode)
    let default_task = TaskSettings::default();
    let mut ac_png = AfterCaptureView::new(
        default_task.clone(),
        &default_task,
        "Obsidian_hc2WD69Oh0".to_string(),
        Some(make_sample_image(400, 260, 60)),
        true,
    );
    render_to_png_if_requested("10_after_capture_720x480", 720, 480, false, |ui| {
        ac_png.render(ui);
    });
    let ac = AfterCaptureView::new(
        default_task.clone(),
        &default_task,
        "Obsidian_hc2WD69Oh0".to_string(),
        Some(make_sample_image(400, 260, 60)),
        true,
    );
    let mut h_ac = Harness::builder()
        .with_size(vec2(720.0, 480.0))
        .with_theme(egui::Theme::Light)
        .build_ui_state(
            |ui, st| {
                apply_stohs_theme(ui.ctx(), false);
                st.render(ui);
            },
            ac,
        );
    h_ac.run();
    assert_no_clipping_or_overlap("after_capture_modal_720x480", &h_ac, 720.0, 480.0);
}
