#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use stohs_core::image_effects::{PhotoAdjustment, PhotoLevels};
use stohs_core::image_io::{PixelRect, RgbaImage};
use stohs_editor::model::{
    AnnotationKind, AnnotationStyle, ArrowStyle, BeautifyConfig, BorderStyle, ColorRgba,
    EditorTool, Point2f, Rect2f, StepType,
};
use stohs_editor::photo_filter::PhotoFilter;
use stohs_editor::photo_selection::{MarqueeShape, SelectionEdit, SelectionMode, outline};
use stohs_editor::render::{render_flattened, render_with_photo_preview};
use stohs_editor::session::{CutAxis, EditorSession, ImagePlacement, ResizeHandle};

#[test]
fn photo_group_undo_and_order_preserve_child_composite() {
    let mut session = EditorSession::new(solid_image(8, 8, 0, 255, 0));
    assert!(session.import_photo_layer(solid_image(8, 8, 255, 0, 0), "Red".into()));
    assert!(session.new_photo_group(true));
    let grouped = session.photo_project().unwrap();
    assert_eq!(grouped.panel_order(), vec![1, 2, 0]);
    assert_eq!(grouped.layers[2].depth, 1);
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[..4],
        &[255, 0, 0, 255]
    );
    assert!(session.edit_photo_layers(|project| {
        project.move_active(false);
        true
    }));
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[..4],
        &[0, 255, 0, 255]
    );
    assert!(session.undo());
    assert!(session.ungroup_photo_layer());
    assert_eq!(session.photo_project().unwrap().layers.len(), 2);
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[..4],
        &[255, 0, 0, 255]
    );
}

#[test]
fn photo_selection_limits_preview_and_apply_and_undo_preserves_unselected_pixels() {
    let base = solid_image(4, 3, 17, 31, 127);
    let mut session = EditorSession::new(base.clone());
    assert!(
        session
            .select_photo_rect(Rect2f::new(1.0, 0.0, 2.0, 3.0))
            .unwrap()
    );
    let invert = PhotoAdjustment::Invert;
    let preview = render_with_photo_preview(&session, Some(&invert.prepare())).unwrap();
    session.apply_photo_adjustment(invert);
    let edited = render_flattened(&session).unwrap();
    assert_eq!(preview, edited);
    assert_eq!(
        &edited.pixels[..16],
        &[
            17, 31, 127, 255, 238, 224, 128, 255, 238, 224, 128, 255, 17, 31, 127, 255
        ]
    );
    assert!(session.undo());
    assert_eq!(render_flattened(&session).unwrap(), base);
    assert!(session.set_photo_selection(None));
    assert!(session.reselect_photo());
    assert_eq!(
        render_with_photo_preview(&session, Some(&invert.prepare())).unwrap(),
        preview
    );
}

#[test]
fn photo_selection_modify_uses_euclidean_distance_soft_edges_and_undo() {
    let mut session = EditorSession::new(solid_image(9, 9, 24, 32, 42));
    assert!(
        session
            .select_photo_rect(Rect2f::new(4.0, 4.0, 1.0, 1.0))
            .unwrap()
    );
    assert!(
        session
            .modify_photo_selection(SelectionEdit::Expand, 2.0)
            .unwrap()
    );
    let mask = session.photo_selection.as_ref().unwrap();
    let at = |x: usize, y: usize| mask.pixels[(y * 9 + x) * 4 + 3];
    assert_eq!([at(4, 2), at(3, 3), at(2, 2), at(6, 5)], [255, 255, 0, 0]);
    assert!(outline(mask).unwrap().len() > 4);
    assert!(
        session
            .modify_photo_selection(SelectionEdit::Contract, 2.0)
            .unwrap()
    );
    let mask = session.photo_selection.as_ref().unwrap();
    assert_eq!(
        mask.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count(),
        1
    );
    assert!(
        session
            .modify_photo_selection(SelectionEdit::Inverse, 0.0)
            .unwrap()
    );
    assert_eq!(
        session.photo_selection.as_ref().unwrap().pixels[4 * 40 + 3],
        0
    );
    assert!(session.undo());
    assert!(
        session
            .modify_photo_selection(SelectionEdit::Feather, 5.0)
            .unwrap()
    );
    let soft = session.photo_selection.as_ref().unwrap().pixels[4 * 40 + 3];
    assert!((1..255).contains(&soft));
}

#[test]
fn photo_marquee_shapes_combine_without_discarding_transparency() {
    let mut session = EditorSession::new(solid_image(9, 9, 24, 32, 42));
    let point = Rect2f::new(4.0, 4.0, 0.0, 0.0);
    assert!(
        session
            .select_photo_marquee(point, MarqueeShape::Row, SelectionMode::Replace)
            .unwrap()
    );
    assert!(
        session
            .select_photo_marquee(point, MarqueeShape::Column, SelectionMode::Add)
            .unwrap()
    );
    let mask = session.photo_selection.as_ref().unwrap();
    assert_eq!(
        mask.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count(),
        17
    );
    assert!(
        session
            .select_photo_marquee(
                Rect2f::new(1.0, 1.0, 7.0, 7.0),
                MarqueeShape::Ellipse,
                SelectionMode::Intersect
            )
            .unwrap()
    );
    let mask = session.photo_selection.as_ref().unwrap();
    assert_eq!(
        mask.pixels
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[3] != 0)
            .count(),
        13
    );
    assert!(
        session
            .select_photo_marquee(point, MarqueeShape::Row, SelectionMode::Subtract)
            .unwrap()
    );
    assert_eq!(
        session.photo_selection.as_ref().unwrap().pixels[4 * 40 + 3],
        0
    );
    assert!(session.undo());
    assert_eq!(
        session.photo_selection.as_ref().unwrap().pixels[4 * 40 + 3],
        255
    );
}

#[test]
fn photo_filter_blur_uses_original_neighbors_and_respects_layer_offsets_and_undo() {
    let mut session = EditorSession::new(solid_image(5, 3, 15, 25, 35));
    let mut layer = solid_image(3, 1, 0, 0, 0);
    layer.pixels[4..7].fill(240);
    assert!(session.import_photo_layer(layer.clone(), "Detail".into()));
    assert!(
        session
            .select_photo_rect(Rect2f::new(2.0, 1.0, 1.0, 1.0))
            .unwrap()
    );
    assert!(session.apply_photo_filter(PhotoFilter::Blur));
    let image = session.photo_adjustment_image();
    assert_eq!(
        image.pixels,
        [0, 0, 0, 255, 120, 120, 120, 255, 0, 0, 0, 255]
    );
    assert!(session.undo());
    assert_eq!(session.photo_adjustment_image(), &layer);
    let sharpen = PhotoFilter::Sharpen.apply(&layer, |_, _| 255);
    assert_eq!(sharpen.pixels[4..8], [255, 255, 255, 255]);
    let emboss = PhotoFilter::Emboss {
        angle: 0.0,
        height: 1.0,
        amount: 100.0,
    }
    .apply(&layer, |_, _| 255);
    assert_eq!(
        emboss.pixels,
        [255, 255, 255, 255, 128, 128, 128, 255, 0, 0, 0, 255]
    );
}

#[test]
fn photo_layers_composite_and_adjust_only_the_active_raster() {
    let mut session = EditorSession::new(solid_image(8, 8, 0, 191, 255));
    assert!(session.import_photo_layer(solid_image(4, 4, 255, 0, 0), "Top".into()));
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[72..76],
        &[255, 0, 0, 255]
    );
    session.apply_photo_adjustment(PhotoAdjustment::Invert);
    let edited = render_flattened(&session).unwrap();
    assert_eq!(&edited.pixels[72..76], &[0, 255, 255, 255]);
    assert_eq!(&edited.pixels[..4], &[0, 191, 255, 255]);
    assert!(session.undo());
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[72..76],
        &[255, 0, 0, 255]
    );
    assert!(session.edit_photo_layers(|project| {
        project.layers[1].lock_all = true;
        project.layers[1].visible = false;
        true
    }));
    assert!(!session.can_adjust_photo_layer());
    session.apply_photo_adjustment(PhotoAdjustment::Invert);
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[72..76],
        &[0, 191, 255, 255]
    );
    assert!(session.undo());
    assert_eq!(
        &render_flattened(&session).unwrap().pixels[72..76],
        &[255, 0, 0, 255]
    );
}

#[test]
fn photo_layer_strokes_and_duplicates_keep_independent_undo() {
    let mut session = EditorSession::new(solid_image(12, 12, 255, 255, 255));
    assert!(session.new_photo_layer());
    session.default_style.stroke_color = ColorRgba::BLACK;
    session.default_style.stroke_width = 2.0;
    let stroke = [Point2f::new(2.0, 5.0), Point2f::new(9.0, 5.0)];
    assert!(session.paint_photo_layer(&stroke).unwrap());
    let at_stroke = (5 * 12 + 5) * 4;
    assert_eq!(render_flattened(&session).unwrap().pixels[at_stroke], 0);
    assert!(session.duplicate_photo_layer());
    session.apply_photo_adjustment(PhotoAdjustment::Invert);
    assert_eq!(render_flattened(&session).unwrap().pixels[at_stroke], 255);
    assert!(session.undo());
    assert!(session.undo());
    assert_eq!(session.photo_project().unwrap().layers.len(), 2);
    assert_eq!(render_flattened(&session).unwrap().pixels[at_stroke], 0);
    assert!(session.undo());
    assert_eq!(render_flattened(&session).unwrap().pixels[at_stroke], 255);
}

#[test]
fn photo_identity_crop_and_undo_preserve_straight_rgba() {
    let original = RgbaImage::from_rgba(2, 1, vec![57, 121, 203, 127, 13, 25, 37, 0]).unwrap();
    let mut session = EditorSession::new(original.clone());
    assert_eq!(render_flattened(&session).unwrap(), original);

    session.apply_photo_adjustment(PhotoAdjustment::Levels([PhotoLevels::default(); 4]));
    assert!(!session.is_dirty());
    session.apply_photo_adjustment(PhotoAdjustment::Invert);
    assert_ne!(render_flattened(&session).unwrap(), original);
    assert!(session.undo());
    assert_eq!(render_flattened(&session).unwrap(), original);

    session
        .set_crop(PixelRect {
            x: 0,
            y: 0,
            width: 1,
            height: 1,
        })
        .unwrap();
    assert_eq!(
        render_flattened(&session).unwrap().pixels,
        original.pixels[..4]
    );
}

fn solid_image(w: u32, h: u32, r: u8, g: u8, b: u8) -> RgbaImage {
    let mut img = RgbaImage::new(w, h).unwrap();
    for px in img.pixels.as_chunks_mut::<4>().0 {
        px[0] = r;
        px[1] = g;
        px[2] = b;
        px[3] = 255;
    }
    img
}

fn striped_image(w: u32, h: u32) -> RgbaImage {
    let mut img = RgbaImage::new(w, h).unwrap();
    for y in 0..h {
        for x in 0..w {
            let idx = ((y * w + x) * 4) as usize;
            img.pixels[idx] = ((x * 17) % 256) as u8;
            img.pixels[idx + 1] = ((y * 23) % 256) as u8;
            img.pixels[idx + 2] = (((x ^ y) * 31) % 256) as u8;
            img.pixels[idx + 3] = 255;
        }
    }
    img
}

#[test]
fn all_21_tools_have_distinct_shortcuts_and_step_formatting_matches_csharp() {
    assert_eq!(EditorTool::ALL.len(), 21);
    let mut keys: Vec<char> = EditorTool::ALL.iter().map(|t| t.shortcut_key()).collect();
    keys.sort_unstable();
    keys.dedup();
    assert_eq!(keys.len(), 21);

    assert_eq!(StepType::Numeric.format(3), "3");
    assert_eq!(StepType::UppercaseLetter.format(1), "A");
    assert_eq!(StepType::UppercaseLetter.format(27), "AA");
    assert_eq!(StepType::LowercaseLetter.format(2), "b");
    assert_eq!(StepType::UppercaseRoman.format(14), "XIV");
    assert_eq!(StepType::LowercaseRoman.format(9), "ix");
}

#[test]
fn red_rectangle_and_crop_300x200_to_150x100() {
    let base = solid_image(300, 200, 30, 40, 50);
    let mut session = EditorSession::new(base.clone());
    let style = AnnotationStyle {
        stroke_color: ColorRgba::new(255, 0, 0, 255),
        stroke_width: 6.0,
        corner_radius: 0.0,
        ..Default::default()
    };

    session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(20.0, 20.0, 80.0, 60.0),
        },
        Some(style),
    );

    let rendered = render_flattened(&session).unwrap();
    assert_eq!((rendered.width, rendered.height), (300, 200));

    // Count strong red pixels matching RegionCaptureReuseChecks logic
    let red_pixels = rendered
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|px| px[0] > 180 && px[1] < 60 && px[2] < 60)
        .count();
    assert!(
        red_pixels > 500,
        "expected red outline pixels, got {red_pixels}"
    );

    // Undo removes annotation completely and restores exact original bytes
    assert!(session.undo());
    let after_undo = render_flattened(&session).unwrap();
    assert_eq!(after_undo.pixels, base.pixels);

    // Redo restores annotation
    assert!(session.redo());
    let after_redo = render_flattened(&session).unwrap();
    assert_eq!(after_redo.pixels, rendered.pixels);

    // Crop 300x200 -> 150x100
    session
        .set_crop(PixelRect {
            x: 10,
            y: 10,
            width: 150,
            height: 100,
        })
        .unwrap();
    let cropped = render_flattened(&session).unwrap();
    assert_eq!((cropped.width, cropped.height), (150, 100));
}

#[test]
fn blur_and_pixelate_modify_interior_without_touching_exterior() {
    let base = striped_image(120, 120);
    let mut session = EditorSession::new(base.clone());
    session.add_annotation(
        AnnotationKind::Blur {
            rect: Rect2f::new(20.0, 20.0, 30.0, 30.0),
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Pixelate {
            rect: Rect2f::new(70.0, 70.0, 30.0, 30.0),
        },
        None,
    );

    let rendered = render_flattened(&session).unwrap();

    // Exterior corner pixel (5, 5) MUST remain untouched
    let corner_idx = ((5 * 120 + 5) * 4) as usize;
    assert_eq!(
        &rendered.pixels[corner_idx..corner_idx + 4],
        &base.pixels[corner_idx..corner_idx + 4]
    );

    // Interior of blur & pixelate regions changed
    let blur_changed = (22..48).any(|y| {
        (22..48).any(|x| {
            let idx = ((y * 120 + x) * 4) as usize;
            rendered.pixels[idx..idx + 4] != base.pixels[idx..idx + 4]
        })
    });
    assert!(blur_changed);

    let pix_changed = (72..98).any(|y| {
        (72..98).any(|x| {
            let idx = ((y * 120 + x) * 4) as usize;
            rendered.pixels[idx..idx + 4] != base.pixels[idx..idx + 4]
        })
    });
    assert!(pix_changed);
}

#[test]
fn selection_z_order_resize_duplicate_nudge_and_task_mode_auto_copy_guard() {
    let base = solid_image(200, 200, 255, 255, 255);
    let mut session = EditorSession::new(base);

    // Task mode with Copy OFF suppresses auto-copy even when auto_copy_image_to_clipboard=true
    session.is_task_mode = true;
    session.auto_copy_image_to_clipboard = true;
    session.suppress_auto_copy_to_clipboard = true;
    assert!(!session.should_auto_copy_on_change());

    // Standalone editor keeps auto-copy enabled
    session.is_task_mode = false;
    assert!(session.should_auto_copy_on_change());

    let id1 = session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(10.0, 10.0, 40.0, 40.0),
        },
        None,
    );
    let id2 = session.add_annotation(
        AnnotationKind::Ellipse {
            rect: Rect2f::new(15.0, 15.0, 40.0, 40.0),
        },
        None,
    );
    assert_eq!(session.select_at(Point2f::new(20.0, 20.0), 2.0), Some(id2));
    assert!(session.send_to_back());
    assert_eq!(session.annotations[0].id, id2);
    assert_eq!(session.annotations[1].id, id1);

    // Resize via bottom-right handle
    let handle = session.hit_test_resize_handle(Point2f::new(55.0, 55.0), 4.0);
    assert_eq!(handle, Some(ResizeHandle::BottomRight));
    session.update_selected_annotation(|ann| {
        let updated = ResizeHandle::BottomRight.apply_drag(ann.bounding_rect(), 10.0, 15.0);
        ann.set_bounding_rect(updated);
    });
    assert_eq!(
        session.annotations[0].bounding_rect(),
        Rect2f::new(15.0, 15.0, 50.0, 55.0)
    );

    // Nudge & duplicate & delete & reset
    assert!(session.nudge_selected(2.0, -3.0));
    let dup = session.duplicate_selected(10.0);
    assert!(dup.is_some());
    assert_eq!(session.annotations.len(), 3);
    assert!(session.delete_selected());
    assert_eq!(session.annotations.len(), 2);

    // Reused session reset clears all annotations and history
    session.reset_with_image(solid_image(100, 100, 0, 0, 0));
    assert!(!session.is_dirty());
    assert!(!session.can_undo());
    assert_eq!(session.allocate_step_number(), 1);
}

#[test]
fn arrows_freehand_steps_spotlight_magnify_cutout_and_beautify_render_cleanly() {
    let base = striped_image(160, 120);
    let mut session = EditorSession::new(base);
    let dashed = AnnotationStyle {
        border_style: BorderStyle::Dash,
        arrow_style: ArrowStyle::Double,
        ..Default::default()
    };

    session.add_annotation(
        AnnotationKind::Arrow {
            start: Point2f::new(10.0, 10.0),
            end: Point2f::new(90.0, 50.0),
        },
        Some(dashed),
    );
    session.add_annotation(
        AnnotationKind::Freehand {
            points: vec![
                Point2f::new(10.0, 80.0),
                Point2f::new(30.0, 95.0),
                Point2f::new(60.0, 85.0),
            ],
        },
        None,
    );
    let n = session.allocate_step_number();
    session.add_annotation(
        AnnotationKind::Step {
            center: Point2f::new(120.0, 30.0),
            radius: 14.0,
            number: n,
            tail: None,
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::SpeechBalloon {
            rect: Rect2f::new(70.0, 60.0, 70.0, 35.0),
            text: "TEST".to_string(),
            tail: Some(Point2f::new(60.0, 105.0)),
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Magnify {
            rect: Rect2f::new(20.0, 20.0, 30.0, 30.0),
            ellipse: true,
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Spotlight {
            rect: Rect2f::new(40.0, 20.0, 80.0, 80.0),
            ellipse: false,
        },
        None,
    );
    session.cut_out(CutAxis::Rows, 0, 10).unwrap();
    session.set_beautify(BeautifyConfig {
        enabled: true,
        padding: 20,
        ..Default::default()
    });

    let rendered = render_flattened(&session).unwrap();
    assert_eq!((rendered.width, rendered.height), (200, 150));
}

#[test]
fn beautify_rounds_the_foreground_even_without_a_shadow() {
    let mut session = EditorSession::new(solid_image(32, 32, 255, 0, 0));
    session.set_beautify(BeautifyConfig {
        enabled: true,
        padding: 4,
        corner_radius: 12.0,
        shadow_alpha: 0,
        bg_color_start: ColorRgba::new(0, 0, 0, 0),
        bg_color_end: ColorRgba::new(0, 0, 0, 0),
        ..Default::default()
    });
    let image = render_flattened(&session).unwrap();
    assert_eq!((image.width, image.height), (40, 40));
    let pixel = |x: usize, y: usize| &image.pixels[(y * 40 + x) * 4..(y * 40 + x) * 4 + 4];
    assert_eq!(pixel(4, 4)[3], 0);
    assert_eq!(pixel(20, 20), [255, 0, 0, 255]);
}

proptest! {
    #[test]
    fn prop_inverted_and_out_of_bounds_shapes_never_panic(
        x in -500.0f32..500.0f32,
        y in -500.0f32..500.0f32,
        w in -300.0f32..300.0f32,
        h in -300.0f32..300.0f32,
    ) {
        let base = solid_image(64, 64, 100, 150, 200);
        let mut session = EditorSession::new(base);
        let r = Rect2f::new(x, y, w, h);
        session.add_annotation(AnnotationKind::Rectangle { rect: r }, None);
        session.add_annotation(AnnotationKind::Blur { rect: r }, None);
        session.add_annotation(AnnotationKind::Pixelate { rect: r }, None);
        session.add_annotation(AnnotationKind::Highlight { rect: r }, None);
        session.add_annotation(AnnotationKind::SmartEraser { rect: r }, None);
        let out = render_flattened(&session);
        prop_assert!(out.is_ok());
        let img = out.unwrap();
        prop_assert_eq!((img.width, img.height), (64, 64));
    }
}

// ---------------------------------------------------------------------------
// Extended Phase 1 Editor Unit & Pixel Verification Tests
// ---------------------------------------------------------------------------

#[test]
fn all_8_resize_handles_adjust_expected_edges() {
    let base = Rect2f::new(100.0, 100.0, 80.0, 60.0);
    assert_eq!(
        ResizeHandle::TopLeft.apply_drag(base, -10.0, -5.0),
        Rect2f::new(90.0, 95.0, 90.0, 65.0)
    );
    assert_eq!(
        ResizeHandle::Top.apply_drag(base, 5.0, -10.0),
        Rect2f::new(100.0, 90.0, 80.0, 70.0)
    );
    assert_eq!(
        ResizeHandle::TopRight.apply_drag(base, 15.0, -10.0),
        Rect2f::new(100.0, 90.0, 95.0, 70.0)
    );
    assert_eq!(
        ResizeHandle::Right.apply_drag(base, 10.0, 99.0),
        Rect2f::new(100.0, 100.0, 90.0, 60.0)
    );
    assert_eq!(
        ResizeHandle::BottomRight.apply_drag(base, 10.0, 20.0),
        Rect2f::new(100.0, 100.0, 90.0, 80.0)
    );
    assert_eq!(
        ResizeHandle::Bottom.apply_drag(base, 99.0, 15.0),
        Rect2f::new(100.0, 100.0, 80.0, 75.0)
    );
    assert_eq!(
        ResizeHandle::BottomLeft.apply_drag(base, -10.0, 10.0),
        Rect2f::new(90.0, 100.0, 90.0, 70.0)
    );
    assert_eq!(
        ResizeHandle::Left.apply_drag(base, -20.0, 99.0),
        Rect2f::new(80.0, 100.0, 100.0, 60.0)
    );
}

#[test]
fn z_order_bring_to_front_forward_backward_and_undo_redo() {
    let mut session = EditorSession::new(solid_image(100, 100, 0, 0, 0));
    let a = session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(10.0, 10.0, 20.0, 20.0),
        },
        None,
    );
    let b = session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(15.0, 15.0, 20.0, 20.0),
        },
        None,
    );
    let c = session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(20.0, 20.0, 20.0, 20.0),
        },
        None,
    );

    session.selected_id = Some(a);
    assert!(session.bring_forward());
    assert_eq!(
        session.annotations.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![b, a, c]
    );
    assert!(session.bring_to_front());
    assert_eq!(
        session.annotations.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![b, c, a]
    );
    assert!(session.send_backward());
    assert_eq!(
        session.annotations.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![b, a, c]
    );
    assert!(session.undo());
    assert_eq!(
        session.annotations.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![b, c, a]
    );
    assert!(session.redo());
    assert_eq!(
        session.annotations.iter().map(|x| x.id).collect::<Vec<_>>(),
        vec![b, a, c]
    );
}

#[test]
fn smart_eraser_samples_neighbor_pixel_and_fills_region() {
    let base = solid_image(60, 60, 42, 180, 99);
    let mut session = EditorSession::new(base);
    // Paint a bright white stripe across y=20..40, x=20..40
    session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(20.0, 20.0, 20.0, 20.0),
        },
        Some(AnnotationStyle {
            fill_color: ColorRgba::new(255, 255, 255, 255),
            stroke_width: 0.0,
            corner_radius: 0.0,
            ..Default::default()
        }),
    );
    // Erase x=22..38, y=22..38 -> samples border pixel (which is inside white or outside)
    session.add_annotation(
        AnnotationKind::SmartEraser {
            rect: Rect2f::new(15.0, 15.0, 30.0, 30.0),
        },
        None,
    );
    let rendered = render_flattened(&session).unwrap();
    let center_idx = ((30 * 60 + 30) * 4) as usize;
    assert_eq!(
        &rendered.pixels[center_idx..center_idx + 4],
        &[42, 180, 99, 255]
    );
}

#[test]
fn clone_stamp_copies_source_patch_to_destination() {
    let mut base = solid_image(80, 80, 0, 0, 0);
    // Paint a pure green 10x10 patch at (5..15, 5..15)
    for y in 5..15 {
        for x in 5..15 {
            let idx = ((y * 80 + x) * 4) as usize;
            base.pixels[idx] = 0;
            base.pixels[idx + 1] = 240;
            base.pixels[idx + 2] = 10;
            base.pixels[idx + 3] = 255;
        }
    }
    let mut session = EditorSession::new(base);
    session.add_annotation(
        AnnotationKind::CloneStamp {
            src_origin: Point2f::new(5.0, 5.0),
            dst_rect: Rect2f::new(40.0, 40.0, 10.0, 10.0),
        },
        None,
    );
    let out = render_flattened(&session).unwrap();
    let dst_idx = ((45 * 80 + 45) * 4) as usize;
    assert_eq!(&out.pixels[dst_idx..dst_idx + 4], &[0, 240, 10, 255]);
}

#[test]
fn spotlight_dims_outside_without_dimming_inside() {
    let base = solid_image(80, 80, 200, 200, 200);
    let mut session = EditorSession::new(base);
    session.add_annotation(
        AnnotationKind::Spotlight {
            rect: Rect2f::new(20.0, 20.0, 40.0, 40.0),
            ellipse: false,
        },
        Some(AnnotationStyle {
            spotlight_dim_alpha: 200,
            ..Default::default()
        }),
    );
    let out = render_flattened(&session).unwrap();
    let inside = ((40 * 80 + 40) * 4) as usize;
    let outside = ((5 * 80 + 5) * 4) as usize;
    assert_eq!(out.pixels[inside], 200);
    assert!(out.pixels[outside] < 70);
}

#[test]
fn highlight_tints_white_canvas_yellow_and_invalid_crop_errors() {
    let base = solid_image(60, 60, 255, 255, 255);
    let mut session = EditorSession::new(base);
    session.add_annotation(
        AnnotationKind::Highlight {
            rect: Rect2f::new(10.0, 10.0, 20.0, 20.0),
        },
        None,
    );
    let out = render_flattened(&session).unwrap();
    let idx = ((20 * 60 + 20) * 4) as usize;
    assert!(out.pixels[idx] > 200 && out.pixels[idx + 1] > 200 && out.pixels[idx + 2] < 200);

    assert!(
        session
            .set_crop(PixelRect {
                x: 500,
                y: 500,
                width: 10,
                height: 10,
            })
            .is_err()
    );
}

#[test]
fn overlay_image_and_all_arrow_styles_render_without_error() {
    let base = solid_image(120, 80, 20, 20, 20);
    let mut session = EditorSession::new(base);
    for (i, arrow_style) in [
        ArrowStyle::Classic,
        ArrowStyle::Modern,
        ArrowStyle::Double,
        ArrowStyle::Basic,
        ArrowStyle::Line,
    ]
    .into_iter()
    .enumerate()
    {
        let y = 10.0 + (i as f32) * 12.0;
        session.add_annotation(
            AnnotationKind::Arrow {
                start: Point2f::new(10.0, y),
                end: Point2f::new(70.0, y + 4.0),
            },
            Some(AnnotationStyle {
                arrow_style,
                ..Default::default()
            }),
        );
    }

    let sticker = solid_image(8, 8, 10, 200, 250);
    session.add_annotation(
        AnnotationKind::OverlayImage {
            rect: Rect2f::new(85.0, 20.0, 16.0, 16.0),
            width: sticker.width,
            height: sticker.height,
            rgba: sticker.pixels.into(),
        },
        None,
    );

    let out = render_flattened(&session).unwrap();
    let sticker_center = ((28 * 120 + 93) * 4) as usize;
    assert_eq!(
        &out.pixels[sticker_center..sticker_center + 4],
        &[10, 200, 250, 255]
    );
}

#[test]
fn ellipse_line_and_text_render_non_background_pixels() {
    let base = solid_image(120, 120, 0, 0, 0);
    let mut session = EditorSession::new(base.clone());
    session.add_annotation(
        AnnotationKind::Ellipse {
            rect: Rect2f::new(10.0, 10.0, 40.0, 40.0),
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Line {
            start: Point2f::new(60.0, 10.0),
            end: Point2f::new(110.0, 50.0),
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Text {
            rect: Rect2f::new(20.0, 70.0, 80.0, 30.0),
            text: "AB12".to_string(),
        },
        None,
    );
    let out = render_flattened(&session).unwrap();
    assert_ne!(out.pixels, base.pixels);
}

proptest! {
    #[test]
    fn prop_undo_redo_identity_on_random_rectangles(
        rects in proptest::collection::vec((0.0f32..100.0, 0.0f32..100.0, 1.0f32..40.0, 1.0f32..40.0), 1..8)
    ) {
        let base = solid_image(128, 128, 15, 25, 35);
        let mut session = EditorSession::new(base.clone());
        for (x, y, w, h) in &rects {
            session.add_annotation(
                AnnotationKind::Rectangle { rect: Rect2f::new(*x, *y, *w, *h) },
                None,
            );
        }
        let full = render_flattened(&session).unwrap();
        for _ in 0..rects.len() {
            prop_assert!(session.undo());
        }
        let empty = render_flattened(&session).unwrap();
        prop_assert_eq!(empty.pixels, base.pixels);
        for _ in 0..rects.len() {
            prop_assert!(session.redo());
        }
        let restored = render_flattened(&session).unwrap();
        prop_assert_eq!(restored.pixels, full.pixels);
    }
}

#[test]
fn rect2f_normalizes_negative_dimensions_and_hit_tests() {
    let r = Rect2f::new(100.0, 80.0, -40.0, -20.0).normalized();
    assert_eq!(r, Rect2f::new(60.0, 60.0, 40.0, 20.0));
    assert!(r.contains(Point2f::new(60.0, 60.0), 0.0));
    assert!(r.contains(Point2f::new(58.0, 58.0), 2.0));
    assert!(!r.contains(Point2f::new(55.0, 60.0), 2.0));
}

#[test]
fn delete_and_duplicate_undo_redo_preserve_exact_annotations() {
    let mut session = EditorSession::new(solid_image(100, 100, 0, 0, 0));
    let id = session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(10.0, 10.0, 20.0, 20.0),
        },
        None,
    );
    let dup = session.duplicate_selected(5.0).unwrap();
    assert_ne!(dup, id);
    assert_eq!(session.annotations.len(), 2);
    assert!(session.delete_selected());
    assert_eq!(session.annotations.len(), 1);
    assert!(session.undo());
    assert_eq!(session.annotations.len(), 2);
    assert!(session.redo());
    assert_eq!(session.annotations.len(), 1);
}

#[test]
fn crop_cutout_and_beautify_undo_redo_restore_canvas() {
    let base = solid_image(60, 40, 20, 40, 60);
    let mut session = EditorSession::new(base.clone());

    session
        .set_crop(PixelRect {
            x: 5,
            y: 5,
            width: 30,
            height: 20,
        })
        .unwrap();
    assert_eq!((render_flattened(&session).unwrap().width, 30), (30, 30));

    session.cut_out(CutAxis::Rows, 0, 5).unwrap();
    session.set_beautify(BeautifyConfig {
        enabled: true,
        padding: 10,
        ..Default::default()
    });
    let beautified = render_flattened(&session).unwrap();
    assert_eq!((beautified.width, beautified.height), (50, 40));

    assert!(session.undo()); // undo beautify
    assert!(session.undo()); // undo cutout
    assert!(session.undo()); // undo crop
    let restored = render_flattened(&session).unwrap();
    assert_eq!((restored.width, restored.height), (60, 40));
    assert_eq!(restored.pixels, base.pixels);
}

#[test]
fn step_type_zero_and_large_roman_formatting() {
    assert_eq!(StepType::Numeric.format(0), "0");
    assert_eq!(StepType::UppercaseRoman.format(1999), "MCMXCIX");
    assert_eq!(StepType::LowercaseRoman.format(42), "xlii");
    assert_eq!(StepType::LowercaseLetter.format(28), "ab");
}

#[test]
fn editor_tool_all_shortcuts_match_spec() {
    assert_eq!(EditorTool::Select.shortcut_key(), 'V');
    assert_eq!(EditorTool::Rectangle.shortcut_key(), 'R');
    assert_eq!(EditorTool::Crop.shortcut_key(), 'C');
    assert_eq!(EditorTool::CutOut.shortcut_key(), 'U');
    assert_eq!(EditorTool::Blur.shortcut_key(), 'B');
    assert_eq!(EditorTool::Pixelate.shortcut_key(), 'P');
}

#[test]
fn freehand_single_point_and_empty_text_render_without_error() {
    let base = solid_image(40, 40, 10, 10, 10);
    let mut session = EditorSession::new(base.clone());
    session.add_annotation(
        AnnotationKind::Freehand {
            points: vec![Point2f::new(5.0, 5.0)],
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Text {
            rect: Rect2f::new(5.0, 5.0, 20.0, 20.0),
            text: String::new(),
        },
        None,
    );
    let out = render_flattened(&session).unwrap();
    assert_eq!((out.width, out.height), (40, 40));
}

#[test]
fn reorder_out_of_bounds_or_no_selection_returns_false() {
    let mut session = EditorSession::new(solid_image(40, 40, 0, 0, 0));
    assert!(!session.bring_to_front());
    assert!(!session.send_to_back());
    assert!(!session.bring_forward());
    assert!(!session.send_backward());
    assert!(!session.delete_selected());
    assert!(session.duplicate_selected(5.0).is_none());
    assert!(!session.nudge_selected(1.0, 1.0));
}

#[test]
fn update_selected_noop_does_not_push_history() {
    let mut session = EditorSession::new(solid_image(40, 40, 0, 0, 0));
    session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(5.0, 5.0, 10.0, 10.0),
        },
        None,
    );
    assert!(session.undo());
    assert!(!session.undo()); // clean
    session.redo();
    assert!(!session.update_selected_annotation(|_| {}));
}

#[test]
fn cut_out_joins_both_sides_and_undo_restores_canvas_and_annotations() {
    let mut base = solid_image(12, 10, 0, 0, 0);
    for (index, pixel) in base.pixels.as_chunks_mut::<4>().0.iter_mut().enumerate() {
        pixel[0] = (index % 12) as u8;
        pixel[1] = (index / 12) as u8;
    }
    let mut session = EditorSession::new(base.clone());
    session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(4.0, 1.0, 1.0, 2.0),
        },
        None,
    );
    session.add_annotation(
        AnnotationKind::Line {
            start: Point2f::new(9.0, 4.0),
            end: Point2f::new(1.0, 4.0),
        },
        None,
    );
    session.cut_out(CutAxis::Columns, 3, 7).unwrap();
    session.cut_out(CutAxis::Rows, 6, 9).unwrap();
    let image = session.base_image();
    assert_eq!((image.width, image.height), (8, 7));
    assert_eq!(&image.pixels[(6 * 8 + 3) * 4..][..4], &[7, 9, 0, 255]);
    assert!(
        matches!(&session.annotations[..], [item] if matches!(&item.kind,
        AnnotationKind::Line { start, end } if start.x == 5.0 && end.x == 1.0))
    );
    assert!(session.undo());
    assert!(session.undo());
    assert_eq!(session.base_image().pixels, base.pixels);
    assert_eq!(session.annotations.len(), 2);
    assert!(session.redo());
    assert!(session.redo());
    assert_eq!(session.base_image().height, 7);
    assert_eq!(session.annotations.len(), 1);
}

#[test]
fn text_exports_vietnamese_accents_and_line_breaks() {
    let base = solid_image(220, 100, 0, 0, 0);
    let style = AnnotationStyle {
        stroke_color: ColorRgba::TRANSPARENT,
        ..AnnotationStyle::default()
    };
    let render = |text: &str| {
        let mut session = EditorSession::new(base.clone());
        session.add_annotation(
            AnnotationKind::Text {
                rect: Rect2f::new(10.0, 5.0, 200.0, 90.0),
                text: text.to_owned(),
            },
            Some(style.clone()),
        );
        render_flattened(&session).unwrap()
    };
    let accented = render("Tiếng Việt\nDòng hai");
    let ascii = render("Tieng Viet\nDong hai");
    assert_ne!(accented.pixels, base.pixels);
    assert_ne!(accented.pixels, ascii.pixels);
    let stride = accented.width as usize * 4;
    let ink_rows: Vec<_> = accented
        .pixels
        .chunks_exact(stride)
        .enumerate()
        .filter_map(|(y, row)| {
            row.as_chunks::<4>()
                .0
                .iter()
                .any(|pixel| pixel[0] > 128)
                .then_some(y)
        })
        .collect();
    assert!(ink_rows.windows(2).any(|rows| rows[1] - rows[0] > 2));
}

#[test]
fn inserted_image_expands_in_one_undoable_step_and_preserves_alpha() {
    let base = solid_image(8, 6, 10, 20, 30);
    let pasted = RgbaImage::from_rgba(2, 1, vec![200, 30, 10, 128, 0, 0, 0, 0]).unwrap();
    let mut editor = EditorSession::new(base.clone());
    editor.insert_image(pasted, ImagePlacement::Right).unwrap();
    let expanded = render_flattened(&editor).unwrap();
    assert_eq!((expanded.width, expanded.height), (10, 6));
    assert_eq!(&expanded.pixels[0..4], &[10, 20, 30, 255]);
    assert_eq!(&expanded.pixels[35..36], &[128]);
    assert_eq!(&expanded.pixels[36..40], &[0, 0, 0, 0]);
    assert!(editor.undo());
    assert_eq!(render_flattened(&editor).unwrap(), base);
    assert!(editor.redo());
    assert_eq!(render_flattened(&editor).unwrap(), expanded);
}
