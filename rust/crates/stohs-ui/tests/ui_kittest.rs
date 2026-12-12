#![allow(clippy::expect_used, clippy::unwrap_used)]

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, HotkeyType, HotkeysConfig, InputKey, SupportedLanguage,
    TaskSettings,
};
use stohs_core::history::HistoryItem;
use stohs_core::image_io::RgbaImage;
use stohs_editor::model::{AnnotationKind, EditorTool, Rect2f};
use stohs_ui::{
    AfterCaptureView, EditorAction, EditorView, MainWindowDialog, MainWindowView, MonitorMenuItem,
    RecentCaptureCard, UiCommand, WindowMenuItem, apply_stohs_theme,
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
fn color_picker_copies_the_screen_sample_at_compact_width() {
    let mut view = MainWindowView::new(
        ApplicationConfig::default(),
        HotkeysConfig::default(),
        false,
    );
    view.active_dialog = MainWindowDialog::ColorPicker;
    view.set_picked_color([29, 37, 51]);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(375.0, 560.0))
        .allow_missing_glyphs()
        .build_ui_state(|ui, view| view.render(ui), view);
    harness.run();
    harness.get_by_label("Copy hex").click();
    harness.run();
    assert!(
        harness
            .state()
            .commands
            .contains(&UiCommand::CopyText("#1D2533".into()))
    );
}

#[test]
fn capture_chooser_can_filter_full_window_titles_and_select_a_monitor() {
    let mut harness = build_main_harness(false);
    let title = "Image editor with a long title and a distinguishing suffix";
    harness.state_mut().windows_menu = vec![
        WindowMenuItem {
            hwnd: 101,
            title: "Notes".into(),
            process_name: "notepad".into(),
        },
        WindowMenuItem {
            hwnd: 102,
            title: title.into(),
            process_name: "editor".into(),
        },
    ];
    harness.state_mut().monitors_menu = vec![
        MonitorMenuItem {
            index: 0,
            bounds: [0, 0, 1920, 1080],
            primary: true,
        },
        MonitorMenuItem {
            index: 1,
            bounds: [-1920, 0, 1920, 1080],
            primary: false,
        },
    ];
    harness.run();

    harness.get_by_label("Window").click();
    harness.run();
    let filter = harness.get_by_label("Search windows");
    filter.focus();
    filter.type_text("suffix");
    harness.run();
    assert!(harness.query_by_label("Notes").is_none());
    harness.get_by_label(title).click();
    harness.run();
    assert!(
        harness
            .state()
            .commands
            .contains(&UiCommand::CaptureWindow { hwnd: 102 })
    );

    harness.get_by_label("Monitor").click();
    harness.run();
    harness.get_by_label("Monitor 2 · 1920 × 1080").click();
    harness.run();
    assert!(
        harness
            .state()
            .commands
            .contains(&UiCommand::CaptureMonitor {
                monitor_index: Some(1)
            })
    );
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
fn configuration_save_failure_exposes_retry_and_identifies_the_affected_settings() {
    let mut harness = build_main_harness(false);
    harness.state_mut().hotkeys_save_error = Some("Sharing violation".into());
    harness.run();
    assert!(
        harness
            .query_by_label("Settings could not be saved")
            .is_some()
    );
    harness.get_by_label("Retry save").click();
    harness.run();
    assert!(harness.state().commands.contains(&UiCommand::SaveConfigs));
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
    assert!(harness.state().hotkeys.hotkeys.iter().all(|hotkey| {
        !hotkey.task_settings.use_default_after_capture_job
            || hotkey.task_settings.after_capture_job
                == harness
                    .state()
                    .config
                    .default_task_settings
                    .after_capture_job
    }));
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
    harness
        .get_by_label("Copy image to clipboard")
        .scroll_to_me();
    harness.run();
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

    harness.get_by_label("Copy only").click();
    harness.run();
    let copied = harness.state().outcome.as_ref().expect("copy outcome");
    assert!(copied.accepted);
    assert!(copied.modified_override);
    assert_eq!(
        copied.selected_tasks,
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD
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

    harness.get_by_label("Zoom in").click();
    harness.run();
    assert!(harness.state().zoom > 1.0);
    harness.get_by_label("Zoom out").click();
    harness.run();
    assert!((harness.state().zoom - 1.0).abs() < f32::EPSILON);
    harness.get_by_label("Zoom in").click();
    harness.run();
    harness.get_by_label("115% · Reset zoom to 100%").click();
    harness.run();
    assert_eq!(harness.state().zoom, 1.0);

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
fn after_capture_photo_editor_can_use_the_original_image() {
    let image = RgbaImage::new(320, 240).expect("valid editor canvas");
    let mut editor = EditorView::new(image, true, false, true);
    editor.enable_photo_adjustments();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(375.0, 560.0))
        .build_ui_state(|ui, editor| editor.render(ui), editor);
    harness.run();
    assert!(harness.query_by_label("Continue").is_some());
    harness.get_by_label("Use original").click();
    harness.run();
    assert!(matches!(
        harness.state().pending_actions.as_slice(),
        [EditorAction::CancelTask]
    ));
}

#[test]
fn large_editor_and_after_capture_previews_keep_the_original_image() {
    fn check_texture(render: impl FnMut(&mut egui::Ui)) {
        let ctx = egui::Context::default();
        let mut output = ctx.run_ui(
            egui::RawInput {
                max_texture_side: Some(8192),
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1000.0, 620.0),
                )),
                ..Default::default()
            },
            render,
        );
        let bounded = output
            .textures_delta
            .set
            .values()
            .flatten()
            .any(|delta| delta.image.resolution() == [8192, 58]);
        output.textures_delta.clear();
        assert!(bounded);
    }

    let mut image = RgbaImage::new(9000, 64).expect("valid wide capture");
    image.pixels[0..4].copy_from_slice(&[27, 58, 190, 255]);
    let mut editor = EditorView::new(image.clone(), false, false, false);
    check_texture(|ui| editor.render(ui));
    let output = editor
        .flatten_current()
        .expect("full resolution editor output");
    assert_eq!((output.width, output.height), (9000, 64));
    assert_eq!(output.pixels, image.pixels);

    let defaults = TaskSettings::default();
    let mut prompt = AfterCaptureView::new(
        defaults.clone(),
        &defaults,
        "wide.png".into(),
        Some(image),
        true,
    );
    check_texture(|ui| prompt.render(ui));
    let source = prompt
        .preview_image()
        .expect("original after-capture image");
    assert_eq!((source.width, source.height), (9000, 64));
    assert_eq!(source.pixels, output.pixels);
}

#[test]
fn oversized_editor_can_fit_the_canvas_and_still_reset_to_actual_size() {
    let image = RgbaImage::new(256, 18000).expect("valid tall screenshot");
    let editor = EditorView::new(image, false, false, false);
    let mut harness = Harness::builder()
        .with_size(egui::vec2(375.0, 580.0))
        .build_ui_state(|ui, editor| editor.render(ui), editor);
    harness.run();

    let fit_zoom = harness.state().zoom;
    assert!(fit_zoom > 0.0 && fit_zoom * 18000.0 < 580.0);
    harness.set_size(egui::vec2(375.0, 510.0));
    harness.run();
    assert!(harness.state().zoom < fit_zoom);

    harness.get_by_label_contains("Reset zoom to 100%").click();
    harness.run();
    assert_eq!(harness.state().zoom, 1.0);

    harness.state_mut().zoom = 0.15;
    harness.run();
    harness.get_by_label("Zoom out").click();
    harness.run();
    assert!(harness.state().zoom < 0.15);
}

#[test]
fn editor_reports_when_beautify_is_too_large_to_save_and_accepts_a_retry() {
    let image = RgbaImage::new(stohs_core::image_io::MAX_IMAGE_DIM, 2).expect("valid wide image");
    let mut editor = EditorView::new(image, false, false, false);
    editor.session.enable_initial_beautify();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(375.0, 580.0))
        .build_ui_state(|ui, editor| editor.render(ui), editor);
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    assert!(
        harness
            .query_by_label_contains("Could not prepare the image")
            .is_some()
    );
    assert!(harness.state().pending_actions.is_empty());

    harness.state_mut().session.crop = Some(stohs_core::image_io::PixelRect {
        x: 0,
        y: 0,
        width: 512,
        height: 2,
    });
    harness.run();
    harness.get_by_label("Save").click();
    harness.run();
    assert!(harness.state().pending_actions.iter().any(|action| {
        matches!(action, EditorAction::Save { image } if image.width > 512 && image.width < 1024)
    }));
    assert!(
        harness
            .query_by_label_contains("Could not prepare the image")
            .is_none()
    );
}

#[test]
fn escape_closes_the_feather_dialog_without_exiting_the_editor() {
    let image = RgbaImage::new(96, 64).expect("valid editor canvas");
    let mut editor = EditorView::new(image, false, false, false);
    editor.enable_photo_adjustments();
    let mut harness = Harness::builder()
        .with_size(egui::vec2(720.0, 480.0))
        .build_ui_state(|ui, state| state.render(ui), editor);
    harness.run();

    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::SHIFT, egui::Key::F6);
    harness.run();
    assert!(harness.query_by_label("Feather selection").is_some());

    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Feather selection").is_none());
    assert!(
        !harness
            .state()
            .pending_actions
            .iter()
            .any(|action| matches!(action, EditorAction::CancelTask))
    );
}

#[test]
fn switching_photo_layers_commits_the_previous_layer_name() {
    let image = RgbaImage::new(96, 64).expect("valid editor canvas");
    let mut editor = EditorView::new(image, false, false, false);
    editor.enable_photo_adjustments();
    assert!(editor.session.new_photo_layer());
    let editing = editor.session.photo_project().unwrap().active;
    let mut harness = Harness::builder()
        .with_size(egui::vec2(900.0, 620.0))
        .build_ui_state(|ui, state| state.render(ui), editor);
    harness.run();
    harness.get_by_label("Layers").click();
    harness.run();

    let field = harness.get_by_role_and_label(egui::accesskit::Role::TextInput, "Layer name");
    field.focus();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::COMMAND, egui::Key::A);
    harness.run();
    harness
        .get_by_role_and_label(egui::accesskit::Role::TextInput, "Layer name")
        .type_text("Foreground draft");
    harness.run();
    harness.get_by_label("Background").click();
    harness.run();

    let project = harness.state().session.photo_project().unwrap();
    assert_eq!(project.layers[project.active].name, "Background");
    assert_eq!(project.layers[editing].name, "Foreground draft");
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
fn vietnamese_hotkey_options_keep_the_windows_key_and_save_overrides() {
    let mut harness = build_main_harness(false);
    let font = if cfg!(windows) {
        std::path::PathBuf::from(std::env::var_os("SystemRoot").expect("Windows directory"))
            .join("Fonts/segoeui.ttf")
    } else {
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf".into()
    };
    let mut fonts = egui::FontDefinitions::default();
    let name = "Vietnamese test fallback".to_owned();
    fonts.font_data.insert(
        name.clone(),
        egui::FontData::from_owned(std::fs::read(font).expect("installed Vietnamese font")).into(),
    );
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .push(name);
    harness.ctx.set_fonts(fonts);
    let view = harness.state_mut();
    view.config.language = SupportedLanguage::Vietnamese;
    view.active_dialog = MainWindowDialog::HotkeySettings;
    view.hotkeys.hotkeys.truncate(1);
    let shortcut = &mut view.hotkeys.hotkeys[0];
    shortcut.hotkey_info.win = true;
    shortcut.hotkey_info.hotkey = InputKey::new(u16::from(b'K'), true, false, false);
    shortcut.task_settings.use_default_after_capture_job = true;
    harness.run();

    assert!(harness.query_by_label("Thêm phím tắt").is_some());
    assert!(harness.query_by_label("Win + Ctrl + K").is_some());
    harness.get_by_label("Win + Ctrl + K").click();
    harness.run();
    assert!(harness.query_by_label("Nhấn một phím tắt").is_some());
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert!(harness.query_by_label("Win + Ctrl + K").is_some());
    assert!(harness.query_by_label("Remove").is_none());
    harness.get_by_label("Tùy chọn").click();
    harness.run();

    harness
        .get_by_label("Dùng tác vụ mặc định sau khi chụp")
        .click();
    harness.run();
    assert!(
        !harness.state().hotkeys.hotkeys[0]
            .task_settings
            .use_default_after_capture_job
    );
    assert!(
        harness
            .state()
            .commands
            .iter()
            .any(|command| matches!(command, UiCommand::SaveConfigs))
    );
    assert!(harness.query_by_label("Xóa").is_some());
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
