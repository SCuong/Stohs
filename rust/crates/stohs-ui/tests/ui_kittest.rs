#![allow(clippy::expect_used, clippy::unwrap_used)]

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, HotkeyType, HotkeysConfig, TaskSettings,
};
use stohs_core::history::HistoryItem;
use stohs_core::image_io::RgbaImage;
use stohs_editor::model::{AnnotationKind, EditorTool, Rect2f};
use stohs_ui::{
    AfterCaptureView, EditorAction, EditorView, MainWindowDialog, MainWindowView,
    RecentCaptureCard, UiCommand, apply_stohs_theme,
};

fn build_main_harness(dark: bool) -> Harness<'static, MainWindowView> {
    let mut cfg = ApplicationConfig::default();
    cfg.theme_options.use_dark_theme = dark;
    let hotkeys = HotkeysConfig::default();
    let view = MainWindowView::new(cfg, hotkeys, false);
    Harness::builder()
        .with_size(egui::vec2(900.0, 640.0))
        .with_theme(if dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        })
        .build_ui_state(
            |ui, state| {
                apply_stohs_theme(ui.ctx(), state.config.theme_options.use_dark_theme);
                state.render(ui);
            },
            view,
        )
}

#[test]
fn main_window_exposes_exact_9_nav_items_and_excludes_removed_features() {
    let mut harness = build_main_harness(true);
    harness.run();

    for expected in [
        "Capture",
        "After capture tasks",
        "Tools",
        "History",
        "Screenshots folder",
        "Application settings",
        "Task settings",
        "Hotkey settings",
        "About",
    ] {
        assert!(
            harness.query_all_by_label(expected).next().is_some(),
            "missing simplified nav item: {expected}"
        );
    }

    for removed in [
        "Upload",
        "Workflows",
        "Destinations",
        "Stats",
        "Donate",
        "Fullscreen",
        "Active window",
        "Last region",
        "Region (Transparent)",
    ] {
        assert!(
            harness.query_by_label(removed).is_none(),
            "removed legacy UI item leaked into nav/header: {removed}"
        );
    }
}

#[test]
fn capture_region_button_and_after_capture_toggles_emit_expected_state() {
    let mut harness = build_main_harness(false);
    harness.run();

    harness.get_by_label("Region").click();
    harness.run();
    assert!(
        harness.state().commands.contains(&UiCommand::CaptureRegion),
        "clicking Region must emit UiCommand::CaptureRegion"
    );
    harness.state_mut().commands.clear();

    // Expand After capture tasks flyout and toggle Save image to file
    harness.get_by_label("After capture tasks").click();
    harness.run();
    let save_before = harness
        .state()
        .config
        .default_task_settings
        .after_capture_job
        .contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE);
    harness.get_by_label("Save image to file").click();
    harness.run();
    let save_after = harness
        .state()
        .config
        .default_task_settings
        .after_capture_job
        .contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE);
    assert_ne!(save_before, save_after);
}

#[test]
fn after_capture_view_preserves_inheritance_override_and_copy_button() {
    let default_task = TaskSettings::default();
    let hotkey_task = TaskSettings {
        job: HotkeyType::RectangleRegion,
        use_default_after_capture_job: true,
        ..TaskSettings::default()
    };

    let img = RgbaImage::new(64, 48).expect("valid test image");
    let view = AfterCaptureView::new(
        hotkey_task,
        &default_task,
        "test_capture".to_string(),
        Some(img),
        false,
    );

    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 480.0))
        .build_ui_state(
            |ui, state| {
                apply_stohs_theme(ui.ctx(), true);
                state.render(ui);
            },
            view,
        );
    harness.run();

    // Unchecking Copy image to clipboard marks an explicit override
    harness.get_by_label("Copy image to clipboard").click();
    harness.run();
    harness.get_by_label("Continue").click();
    harness.run();

    let out = harness.state().outcome.clone().expect("outcome emitted");
    assert!(out.accepted);
    assert!(out.modified_override);
    assert!(
        !out.selected_tasks
            .contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD)
    );
}

#[test]
fn editor_view_tool_switching_undo_redo_and_task_mode_buttons() {
    let img = RgbaImage::new(320, 240).expect("valid editor canvas");
    let mut editor = EditorView::new(img, true, true, false);
    editor.session.add_annotation(
        AnnotationKind::Rectangle {
            rect: Rect2f::new(20.0, 20.0, 80.0, 60.0),
        },
        None,
    );

    let mut harness = Harness::builder()
        .with_size(egui::vec2(960.0, 640.0))
        .build_ui_state(
            |ui, state| {
                apply_stohs_theme(ui.ctx(), true);
                state.render(ui);
            },
            editor,
        );
    harness.run();

    assert!(harness.query_by_label("Continue").is_some());
    assert!(harness.query_by_label("Cancel").is_some());
    assert!(harness.query_by_label("Arrow (A)").is_some());

    harness.get_by_label("Arrow (A)").click();
    harness.run();
    assert_eq!(harness.state().session.active_tool, EditorTool::Arrow);

    harness.get_by_label("Undo").click();
    harness.run();
    assert!(harness.state().session.annotations.is_empty());

    harness.get_by_label("Redo").click();
    harness.run();
    assert_eq!(harness.state().session.annotations.len(), 1);

    harness.get_by_label("Continue").click();
    harness.run();
    assert!(
        harness
            .state()
            .pending_actions
            .iter()
            .any(|a| matches!(a, EditorAction::ContinueTask { .. }))
    );
}

#[test]
fn settings_hotkeys_history_and_about_render_at_compact_size() {
    let mut harness = build_main_harness(true);
    {
        let st = harness.state_mut();
        st.history_items.push(HistoryItem::new_image(
            "shot.png",
            "C:\\Screenshots\\shot.png",
            "2026-12-02 10:00:00",
        ));
        st.push_capture_card(RecentCaptureCard {
            card_id: 1,
            history_id: Some(1),
            file_name: "shot.png".to_string(),
            file_path: Some("shot.png".into()),
            width: 320,
            height: 200,
            timestamp: "10:00".to_string(),
            thumbnail: RgbaImage::new(64, 40).ok(),
        });
    }
    harness.run();

    for (nav_label, expected_dialog, check_text) in [
        ("History", MainWindowDialog::History, "Favorites only"),
        (
            "Application settings",
            MainWindowDialog::ApplicationSettings,
            "Use dark theme",
        ),
        (
            "Task settings",
            MainWindowDialog::TaskSettings,
            "Play sound after capture",
        ),
        (
            "Hotkey settings",
            MainWindowDialog::HotkeySettings,
            "Reset hotkeys",
        ),
        ("About", MainWindowDialog::About, "About Stohs"),
    ] {
        harness.get_by_label(nav_label).click();
        harness.run();
        assert_eq!(harness.state().active_dialog, expected_dialog);
        assert!(
            harness.query_by_label(check_text).is_some(),
            "missing expected control {check_text} in {nav_label}"
        );
    }
}

#[test]
fn light_theme_strong_text_is_dark_and_capture_flyout_does_not_duplicate_header() {
    let mut harness = build_main_harness(false);
    {
        let st = harness.state_mut();
        for i in 1..=4 {
            st.push_capture_card(RecentCaptureCard {
                card_id: i,
                history_id: Some(i as i64),
                file_name: format!("capture_sample_{i}.png"),
                file_path: Some(format!("capture_sample_{i}.png").into()),
                width: 787,
                height: 640,
                timestamp: "09:00".to_string(),
                thumbnail: RgbaImage::new(120, 80).ok(),
            });
        }
    }
    harness.run();

    // Strong text in Light theme MUST be dark high-contrast, never white-on-white.
    let strong_col = harness
        .ctx
        .style_of(egui::Theme::Light)
        .visuals
        .strong_text_color();
    assert!(
        strong_col.r() < 80 && strong_col.g() < 80 && strong_col.b() < 80,
        "Light theme strong_text_color must be dark, got {strong_col:?}"
    );

    // Expanding the Capture nav flyout must hide the duplicate compact Capture header card.
    harness
        .get_by_role_and_label(egui::accesskit::Role::Button, "Capture")
        .click();
    harness.run();
    assert!(harness.query_by_label("Region capture").is_some());
    assert!(
        harness.query_by_label("Region").is_none(),
        "compact Region button must not duplicate the open Capture menu flyout"
    );
    assert!(harness.query_by_label("capture_sample_1.png").is_some());
    assert!(harness.query_by_label("capture_sample_4.png").is_some());
}

#[test]
fn retained_capture_controls_route_to_qualified_jobs() {
    use stohs_core::config::HotkeyType;
    use stohs_ui::UiCommand;

    for (command, expected) in [
        (
            UiCommand::StartScreenRecording,
            (HotkeyType::ScreenRecorder, None, None),
        ),
        (
            UiCommand::StartScreenRecordingGif,
            (HotkeyType::ScreenRecorderGIF, None, None),
        ),
        (
            UiCommand::ScrollingCapture,
            (HotkeyType::ScrollingCapture, None, None),
        ),
        (
            UiCommand::CaptureWindow { hwnd: 14 },
            (HotkeyType::CustomWindow, Some(14), None),
        ),
        (
            UiCommand::CaptureMonitor {
                monitor_index: Some(2),
            },
            (HotkeyType::ActiveMonitor, None, Some(2)),
        ),
    ] {
        assert_eq!(command.capture_job(), Some(expected));
    }
}

#[test]
fn gallery_keeps_offscreen_cards_without_allocating_their_textures() {
    let mut harness = build_main_harness(false);
    for card_id in 1..=200 {
        harness.state_mut().push_capture_card(RecentCaptureCard {
            card_id,
            history_id: Some(card_id as i64),
            file_name: format!("capture_{card_id}.png"),
            file_path: None,
            width: 64,
            height: 40,
            timestamp: String::new(),
            thumbnail: RgbaImage::new(64, 40).ok(),
        });
    }

    harness.run();
    let textures = harness.ctx.tex_manager();
    let visible_textures = textures
        .read()
        .allocated()
        .filter(|(_, meta)| meta.name.starts_with("stohs_card_"))
        .count();
    assert!(visible_textures > 0 && visible_textures < 40);
    assert_eq!(harness.state().session_cards.len(), 200);
    harness.state_mut().clear_cards();
    harness.run();
    let textures = harness.ctx.tex_manager();
    assert!(
        textures
            .read()
            .allocated()
            .all(|(_, meta)| !meta.name.starts_with("stohs_card_"))
    );
}
