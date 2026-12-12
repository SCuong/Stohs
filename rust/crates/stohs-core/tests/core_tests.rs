#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::PathBuf;

use chrono::{Local, TimeZone};
use proptest::prelude::*;
use tempfile::TempDir;

use stohs_core::cli::{CliCommand, CliOptions};
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, BmpBitDepth, FileExistAction, HotkeySettings, HotkeyType,
    HotkeysConfig, ImageFormat, InputKey, PngBitDepth, Point2i, Size2i, SupportedLanguage,
    TaskSettings, TaskSettingsImage,
};
use stohs_core::history::{HistoryItem, HistoryStore};
use stohs_core::i18n::Locale;
use stohs_core::i18n::{configured_language, system_language, translate};
use stohs_core::image_io::{
    MAX_IMAGE_DIM, PixelRect, RgbaImage, decode_png, encode_bmp, encode_jpeg, encode_png,
    encode_with_settings, generate_thumbnail,
};
use stohs_core::logging::FileLogger;
use stohs_core::name_parser::{
    NameContext, format_file_name, format_subfolder_components, resolve_safe_output_path,
};
use stohs_core::paths::{AppPaths, DetectionMethod, PathResolutionInput};

// ---------------------------------------------------------------------------
// 1. CLI Parsing
// ---------------------------------------------------------------------------

#[test]
fn cli_parses_startup_flags_and_commands() {
    let opts = CliOptions::parse([
        "-portable",
        "-silent",
        "-NoHotkeys",
        "-RectangleRegion",
        "-ImageEditor",
        "C:\\shots\\test.png",
        "-ExitStohs",
    ]);
    assert!(opts.portable);
    assert!(opts.silent);
    assert!(opts.no_hotkeys);
    assert!(!opts.sandbox);
    assert!(!opts.multi_instance);
    assert_eq!(
        opts.commands,
        vec![
            CliCommand::TriggerJob {
                job: HotkeyType::RectangleRegion,
                file_path: None
            },
            CliCommand::OpenImageEditor {
                file_path: Some("C:\\shots\\test.png".to_string())
            },
            CliCommand::ExitStohs,
        ]
    );
}

#[test]
fn cli_handles_bare_file_argument_and_case_insensitivity() {
    let opts = CliOptions::parse(["-P", "/M", "/s", "shot.png"]);
    assert!(opts.portable);
    assert!(opts.multi_instance);
    assert!(opts.silent);
    assert_eq!(
        opts.commands,
        vec![CliCommand::OpenImageEditor {
            file_path: Some("shot.png".to_string())
        }]
    );
}

// ---------------------------------------------------------------------------
// 2. PersonalPath 6-level priority
// ---------------------------------------------------------------------------

#[test]
fn personal_path_priority_order() {
    let tmp = TempDir::new().unwrap();
    let exe_dir = tmp.path().join("bin");
    let docs_dir = tmp.path().join("docs");
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(docs_dir.join("Stohs")).unwrap();

    // 6. Default Documents
    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir: exe_dir.clone(),
        documents_dir: docs_dir.clone(),
        portable_flag: false,
        registry_personal_path: None,
    });
    assert_eq!(resolved.detection_method, DetectionMethod::DefaultDocuments);
    assert_eq!(resolved.personal_folder, docs_dir.join("Stohs"));

    // 5. PersonalPath.cfg
    let custom_cfg_dir = tmp.path().join("custom_cfg");
    std::fs::write(
        exe_dir.join(AppPaths::PERSONAL_PATH_CFG),
        custom_cfg_dir.display().to_string(),
    )
    .unwrap();
    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir: exe_dir.clone(),
        documents_dir: docs_dir.clone(),
        portable_flag: false,
        registry_personal_path: None,
    });
    assert_eq!(
        resolved.detection_method,
        DetectionMethod::PersonalPathConfigFile
    );
    assert_eq!(resolved.personal_folder, custom_cfg_dir);

    // 4. Registry overrides PersonalPath.cfg
    let reg_dir = tmp.path().join("reg_dir");
    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir: exe_dir.clone(),
        documents_dir: docs_dir.clone(),
        portable_flag: false,
        registry_personal_path: Some(reg_dir.display().to_string()),
    });
    assert_eq!(resolved.detection_method, DetectionMethod::RegistryOverride);
    assert_eq!(resolved.personal_folder, reg_dir);

    // 3. Portable marker overrides Registry
    std::fs::write(exe_dir.join(AppPaths::PORTABLE_MARKER), b"").unwrap();
    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir: exe_dir.clone(),
        documents_dir: docs_dir.clone(),
        portable_flag: false,
        registry_personal_path: Some(reg_dir.display().to_string()),
    });
    assert_eq!(
        resolved.detection_method,
        DetectionMethod::PortableMarkerFile
    );
    assert!(resolved.portable);
    assert_eq!(resolved.personal_folder, exe_dir.join("Stohs"));

    // 2. -portable flag overrides marker
    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir: exe_dir.clone(),
        documents_dir: docs_dir.clone(),
        portable_flag: true,
        registry_personal_path: Some(reg_dir.display().to_string()),
    });
    assert_eq!(resolved.detection_method, DetectionMethod::PortableCliFlag);

    let rust_paths = resolved.for_rust();
    assert_eq!(rust_paths.personal_folder, exe_dir.join("Stohs-Rust"));
    assert_eq!(
        rust_paths.legacy_personal_folder,
        Some(exe_dir.join("Stohs"))
    );

    let sandbox = AppPaths::sandbox_at(tmp.path().join("sandbox"));
    assert_eq!(sandbox.detection_method, DetectionMethod::Sandbox);
    assert!(sandbox.sandbox);
    assert_eq!(sandbox.legacy_personal_folder, None);
    assert!(
        sandbox
            .application_config_path()
            .starts_with(tmp.path().join("sandbox"))
    );
    sandbox.ensure_directories().unwrap();
    assert!(!sandbox.personal_folder.exists());
}

// ---------------------------------------------------------------------------
// 3. After-Capture Copy/Save/Annotate Matrix + Removed Capture Sanitization
// ---------------------------------------------------------------------------

#[test]
fn after_capture_copy_regression_matrix() {
    let mut app = ApplicationConfig::default();
    let mut hotkeys = HotkeysConfig::default();

    // Default starts with Copy + Save
    assert!(
        app.default_task_settings
            .after_capture_job
            .contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD)
    );
    assert!(
        app.default_task_settings
            .after_capture_job
            .contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE)
    );

    // Case 1: Uncheck Copy, keep Save -> inheriting hotkey immediately resolves Copy OFF
    let changed = app.set_default_after_capture_task(
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
        false,
        Some(&mut hotkeys),
    );
    assert!(changed);
    let region_hk = &hotkeys.hotkeys[0].task_settings;
    let effective = region_hk.effective_after_capture_job(&app.default_task_settings);
    assert!(!effective.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(effective.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));

    // Case 8: Stale persisted Copy|Save on an inheriting hotkey MUST be ignored when default has Copy OFF
    let mut stale_hk = TaskSettings {
        use_default_after_capture_job: true,
        after_capture_job: AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD
            | AfterCaptureTasks::SAVE_IMAGE_TO_FILE,
        ..Default::default()
    };
    let effective_stale = stale_hk.effective_after_capture_job(&app.default_task_settings);
    assert!(!effective_stale.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));

    // Case 6a: Task-mode editor suppresses auto-copy when Copy is OFF, even if AutoCopyImageToClipboard = true
    stale_hk.after_capture_job = AfterCaptureTasks::ANNOTATE_IMAGE;
    assert!(stale_hk.suppress_editor_auto_copy(&app.default_task_settings, true));
    // Standalone editor NEVER suppresses user's auto-copy option
    assert!(!stale_hk.suppress_editor_auto_copy(&app.default_task_settings, false));

    // Case 9 & 10: Explicit AfterCaptureWindow override sets UseDefaultAfterCaptureJob = false
    // without mutating default_task_settings
    let mut override_task = TaskSettings {
        use_default_after_capture_job: true,
        ..Default::default()
    };
    override_task.apply_after_capture_window_override(
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
        &app.default_task_settings,
    );
    assert!(!override_task.use_default_after_capture_job);
    assert_eq!(
        override_task.effective_after_capture_job(&app.default_task_settings),
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD
    );
    assert!(
        !app.default_task_settings
            .after_capture_job
            .contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD)
    );
}

#[test]
fn drawing_shortcuts_preserve_legacy_profiles_and_round_trip_a_rebinding() {
    use stohs_core::config::{RegionCaptureOptions, RegionDrawingShortcut as Shortcut};

    let mut legacy: RegionCaptureOptions =
        serde_json::from_str(r#"{"QuickCapture":false}"#).unwrap();
    assert!(!legacy.quick_capture);
    assert_eq!(legacy.drawing_shortcuts.keys(), Shortcut::DEFAULT_KEYS);
    legacy.drawing_shortcuts.set(Shortcut::Fill, 'B');
    assert_eq!(legacy.drawing_shortcuts.keys(), Shortcut::DEFAULT_KEYS);
    legacy.drawing_shortcuts.set(Shortcut::Fill, 'd');
    let json = serde_json::to_value(&legacy).unwrap();
    assert_eq!(json["DrawingShortcuts"]["Fill"], "D");
    let reopened: RegionCaptureOptions = serde_json::from_value(json).unwrap();
    assert_eq!(
        reopened.drawing_shortcuts.keys()[Shortcut::Fill as usize],
        'D'
    );
    assert!(!reopened.quick_capture);

    let malformed: RegionCaptureOptions =
        serde_json::from_str(r#"{"DrawingShortcuts":{"Fill":"B"}}"#).unwrap();
    assert_eq!(malformed.drawing_shortcuts.keys(), Shortcut::DEFAULT_KEYS);
}

#[test]
fn config_sanitizes_removed_capture_and_upload_jobs() {
    let json = r#"{
        "DefaultTaskSettings": {
            "Job": "PrintScreen",
            "UseDefaultAfterCaptureJob": false,
            "AfterCaptureJob": "CopyImageToClipboard, UploadImageToHost, ShowBeforeUploadWindow"
        },
        "TrayLeftClickAction": "ActiveWindow",
        "TrayLeftDoubleClickAction": "OpenMainWindow",
        "TrayMiddleClickAction": "ClipboardUpload",
        "HotkeyRepeatLimit": 50,
        "ActionsToolbarList": ["RectangleRegion", "PrintScreen", "FileUpload", "ScreenRecorder"]
    }"#;

    let mut cfg: ApplicationConfig = serde_json::from_str(json).unwrap();
    assert!(cfg.sanitize());
    assert_eq!(cfg.default_task_settings.job, HotkeyType::None);
    assert!(cfg.default_task_settings.use_default_after_capture_job);
    assert_eq!(
        cfg.default_task_settings.after_capture_job,
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD
    );
    assert_eq!(cfg.tray_left_click_action, HotkeyType::None);
    assert_eq!(
        cfg.tray_left_double_click_action,
        HotkeyType::OpenMainWindow
    );
    assert_eq!(cfg.tray_middle_click_action, HotkeyType::None);
    assert_eq!(cfg.hotkey_repeat_limit, 200);
    assert_eq!(
        cfg.actions_toolbar_list,
        vec![HotkeyType::RectangleRegion, HotkeyType::ScreenRecorder]
    );

    let mut hk = HotkeysConfig {
        application_version: "22.2.0".to_string(),
        hotkeys: vec![
            HotkeySettings::new(
                HotkeyType::PrintScreen,
                InputKey::new(InputKey::VK_PRINT_SCREEN, false, false, false),
            ),
            HotkeySettings::new(
                HotkeyType::ActiveWindow,
                InputKey::new(InputKey::VK_PRINT_SCREEN, false, false, true),
            ),
            HotkeySettings::new(
                HotkeyType::RectangleTransparent,
                InputKey::new(0x41, true, false, false),
            ),
            HotkeySettings::new(
                HotkeyType::LastRegion,
                InputKey::new(0x42, true, false, false),
            ),
            HotkeySettings::new(
                HotkeyType::RectangleRegion,
                InputKey::new(InputKey::VK_PRINT_SCREEN, true, false, false),
            ),
        ],
    };
    assert!(hk.sanitize(&cfg.default_task_settings));
    assert_eq!(hk.hotkeys.len(), 1);
    assert_eq!(hk.hotkeys[0].task_settings.job, HotkeyType::RectangleRegion);
}

#[test]
fn csharp_json_interop_deserializes_strings_and_bitmasks() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("ApplicationConfig.json");
    let raw = r#"{
        "Language": "Vietnamese",
        "MainFormPosition": "388, 165",
        "ThumbnailSize": "200, 150",
        "DefaultTaskSettings": {
            "AfterCaptureJob": "SaveImageToFile, CopyImageToClipboard"
        }
    }"#;
    std::fs::write(&cfg_path, raw).unwrap();
    let (cfg, _) = ApplicationConfig::load_or_default(&cfg_path);
    assert_eq!(cfg.language, SupportedLanguage::Vietnamese);
    assert_eq!(cfg.main_form_position, Point2i { x: 388, y: 165 });
    assert_eq!(
        cfg.thumbnail_size,
        Size2i {
            width: 200,
            height: 150
        }
    );
    assert_eq!(
        cfg.default_task_settings.after_capture_job,
        AfterCaptureTasks::SAVE_IMAGE_TO_FILE | AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD
    );

    // Save atomically and re-load roundtrip
    cfg.save_atomic(&cfg_path).unwrap();
    let (reloaded, changed) = ApplicationConfig::load_or_default(&cfg_path);
    assert!(!changed);
    assert_eq!(reloaded.main_form_position, cfg.main_form_position);
    assert_eq!(
        reloaded.default_task_settings.after_capture_job,
        cfg.default_task_settings.after_capture_job
    );

    // InputKey deserializes both C# flag strings and WinForms bitmasks
    let k1: InputKey = serde_json::from_str("\"PrintScreen, Control\"").unwrap();
    assert_eq!(
        k1,
        InputKey::new(InputKey::VK_PRINT_SCREEN, true, false, false)
    );
    let k2: InputKey = serde_json::from_str(&k1.to_winforms_bits().to_string()).unwrap();
    assert_eq!(k2, k1);
}

#[test]
fn config_save_only_updates_changed_fields_in_csharp_json() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("ApplicationConfig.json");
    let input = br#"{
        "Language": "FutureLanguage",
        "AutoCheckUpdate": false,
        "DefaultTaskSettings": {"TaskbarProgressEnabled": false, "AfterCaptureJob": "CopyImageToClipboard"}
    }"#;
    let mut with_bom = vec![0xef, 0xbb, 0xbf];
    with_bom.extend_from_slice(input);
    std::fs::write(&path, &with_bom).unwrap();
    let (mut config, _) = ApplicationConfig::load_or_default(&path);
    config.save_atomic(&path).unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), with_bom);
    config.default_task_settings.after_capture_job = AfterCaptureTasks::SAVE_IMAGE_TO_FILE;
    config.save_atomic(&path).unwrap();

    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["Language"], "FutureLanguage");
    assert_eq!(saved["AutoCheckUpdate"], false);
    assert_eq!(
        saved["DefaultTaskSettings"]["TaskbarProgressEnabled"],
        false
    );
    assert_eq!(
        saved["DefaultTaskSettings"]["AfterCaptureJob"],
        "SaveImageToFile"
    );
}

#[test]
fn hotkey_records_keep_unknown_data_through_reorder_and_rebind() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("HotkeysConfig.json");
    std::fs::write(&path, br#"{"Hotkeys":[
        {"HotkeyInfo":{"Hotkey":"PrintScreen","Extra":"first"},"TaskSettings":{"Job":"RectangleRegion"}},
        {"TaskSettings":{"Job":"FutureCapture","FutureToggle":true}},
        {"HotkeyInfo":{"Hotkey":"PrintScreen","Extra":"last"},"TaskSettings":{"Job":"RectangleRegion"}}
    ]}"#).unwrap();

    let task = ApplicationConfig::default().default_task_settings;
    let (mut config, _) = HotkeysConfig::load_or_default(&path, &task);
    assert_eq!(config.hotkeys.len(), 2);
    config.hotkeys.swap(0, 1);
    config.hotkeys[0].hotkey_info.hotkey.ctrl = true;
    config.save_atomic(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["Hotkeys"][0]["HotkeyInfo"]["Extra"], "last");
    assert_eq!(
        saved["Hotkeys"][0]["HotkeyInfo"]["Hotkey"],
        "PrintScreen, Control"
    );
    assert_eq!(saved["Hotkeys"][1]["TaskSettings"]["Job"], "FutureCapture");
    assert_eq!(saved["Hotkeys"][2]["HotkeyInfo"]["Extra"], "first");

    config.hotkeys[0].hotkey_info.hotkey.ctrl = false;
    config.save_atomic(&path).unwrap();
    let saved: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(saved["Hotkeys"][0]["HotkeyInfo"]["Hotkey"], "PrintScreen");
    assert_eq!(saved["Hotkeys"][0]["HotkeyInfo"]["Extra"], "last");
}

#[cfg(feature = "sqlite")]
#[test]
fn explicit_profile_import_preserves_original_history_and_custom_paths() {
    use stohs_core::history::{HistoryItem, HistoryStore};
    use stohs_core::profile_import::{export_closed_profile, import_backup, import_closed_profile};

    let tmp = TempDir::new().unwrap();
    let legacy = tmp.path().join("C# Ảnh");
    let target = tmp.path().join("Rust Ảnh");
    std::fs::create_dir(&legacy).unwrap();
    let config_bytes = br#"{"AutoCheckUpdate":false,"UseCustomScreenshotsPath":true,"CustomScreenshotsPath":"Original"}"#;
    std::fs::write(legacy.join("ApplicationConfig.json"), config_bytes).unwrap();

    let mut history = HistoryStore::open(&legacy.join("History.db")).unwrap();
    let mut item = HistoryItem::new_image("Ảnh.png", r"C:\original\Ảnh.png", "2026-12-03T12:00:00");
    item.set_favorite(true);
    let id = history.insert(&mut item).unwrap();
    drop(history);
    let raw_db = std::fs::read(legacy.join("History.db")).unwrap();

    import_closed_profile(&legacy, &target).unwrap();
    let (config, _) = ApplicationConfig::load_or_default(&target.join("ApplicationConfig.json"));
    assert!(!config.use_custom_screenshots_path);
    assert_eq!(config.custom_screenshots_path, "Original");
    assert_eq!(
        std::fs::read(target.join("Backup/Legacy/ApplicationConfig.json")).unwrap(),
        config_bytes
    );
    assert_eq!(std::fs::read(legacy.join("History.db")).unwrap(), raw_db);

    let imported = HistoryStore::open(&target.join("History.db")).unwrap();
    assert_eq!(imported.list_recent(20).unwrap(), vec![item]);
    assert_eq!(imported.list_recent(20).unwrap()[0].id, id);
    assert!(import_closed_profile(&legacy, &target).is_err());
    drop(imported);

    let archive = tmp.path().join("Stohs backup.sxb");
    let restored = tmp.path().join("Rust restore");
    export_closed_profile(&target, &archive).unwrap();
    let archive_bytes = std::fs::read(&archive).unwrap();
    assert!(export_closed_profile(&target, &archive).is_err());
    assert_eq!(std::fs::read(&archive).unwrap(), archive_bytes);
    import_backup(&archive, &restored).unwrap();
    let restored = HistoryStore::open(&restored.join("History.db")).unwrap();
    assert_eq!(restored.list_recent(20).unwrap()[0].id, id);
}

#[cfg(feature = "sqlite")]
#[test]
fn malformed_legacy_json_leaves_the_destination_absent() {
    let tmp = TempDir::new().unwrap();
    let legacy = tmp.path().join("CSharp");
    let target = tmp.path().join("Rust");
    std::fs::create_dir(&legacy).unwrap();
    let records = br#"{"Id":7,"FileName":"test.png","Host":null}, invalid"#;
    std::fs::write(legacy.join("History.json"), records).unwrap();
    assert!(stohs_core::profile_import::import_closed_profile(&legacy, &target).is_err());
    assert!(!target.exists());
    assert_eq!(std::fs::read(legacy.join("History.json")).unwrap(), records);
}

#[test]
fn config_save_refuses_to_replace_a_corrupt_primary() {
    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("ApplicationConfig.json");
    let fallback = path.with_extension("json.temp");
    std::fs::write(&path, b"{damaged").unwrap();
    std::fs::write(&fallback, br#"{"Language":"Vietnamese"}"#).unwrap();
    let (config, _) = ApplicationConfig::load_or_default(&path);
    assert_eq!(config.language, SupportedLanguage::Vietnamese);
    assert!(config.save_atomic(&path).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), b"{damaged");
    assert_eq!(
        std::fs::read(&fallback).unwrap(),
        br#"{"Language":"Vietnamese"}"#
    );
}

// ---------------------------------------------------------------------------
// 4. NameParser & Path Traversal / Windows Reserved Name Security
// ---------------------------------------------------------------------------

#[test]
fn name_parser_expands_tokens_and_neutralizes_reserved_names() {
    let dt = Local.with_ymd_and_hms(2026, 12, 2, 14, 5, 9).unwrap();
    let mut ctx = NameContext {
        now: dt,
        window_title: Some("CON: ../secret\\file?*".to_string()),
        process_name: Some("notepad.exe".to_string()),
        image_width: 301,
        image_height: 201,
        auto_increment: 41,
        ..Default::default()
    };

    let name = format_file_name("%y-%mo-%d_%pn_%widthx%height_%i{4}", &mut ctx);
    assert_eq!(name, "2026-12-02_notepad.exe_301x201_0042");

    let reserved = format_file_name("CON", &mut ctx);
    assert_eq!(reserved, "_CON");

    let reserved_ext = format_file_name("nul.txt", &mut ctx);
    assert_eq!(reserved_ext, "_nul.txt");

    let subs = format_subfolder_components("../../%y-%mo/CON/..", &mut ctx);
    assert_eq!(subs, vec!["2026-12", "_CON"]);
}

proptest! {
    #[test]
    fn prop_resolved_output_path_never_escapes_root(
        sub in "(\\.\\./|/|\\\\|[A-Za-z]:|CON|NUL|%t|%y|%ra\\{4\\}|[a-z0-9._-]{0,12}){0,6}",
        name in "(\\.\\./|/|\\\\|<|>|:|\"|\\||\\?|\\*|CON|PRN|LPT1|%pn|%ra\\{6\\}|[a-z0-9._ -]{0,12}){1,5}",
    ) {
        let root = PathBuf::from("/tmp/stohs-prop-root");
        let mut ctx = NameContext {
            window_title: Some("../../etc/passwd".to_string()),
            process_name: Some("C:\\evil\\app".to_string()),
            ..Default::default()
        };
        let resolved = resolve_safe_output_path(
            &root,
            &sub,
            &name,
            "png",
            FileExistAction::UniqueName,
            &mut ctx,
        );
        prop_assert!(resolved.is_ok(), "unexpected error: {:?}", resolved.err());
        let p = resolved.unwrap();
        prop_assert!(p.starts_with(&root), "path {:?} escaped root {:?}", p, root);
        let rel = p.strip_prefix(&root).unwrap();
        for c in rel.components() {
            prop_assert!(matches!(c, std::path::Component::Normal(_)));
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Image I/O, DIB, Auto-JPEG, Thumbnail, Limits
// ---------------------------------------------------------------------------

#[test]
fn atomic_output_distinguishes_concurrent_creation_from_authorized_overwrite() {
    use stohs_core::image_io::{write_bytes_atomic, write_new_bytes_atomic};

    let tmp = TempDir::new().unwrap();
    let path = tmp.path().join("Ảnh đã lưu.png");
    let (first, second) = std::thread::scope(|scope| {
        let first = scope.spawn(|| write_new_bytes_atomic(&path, b"first"));
        let second = scope.spawn(|| write_new_bytes_atomic(&path, b"second"));
        (first.join().unwrap(), second.join().unwrap())
    });
    let winner = if first.is_ok() {
        assert!(matches!(
            second,
            Err(stohs_core::CoreError::FileAlreadyExists(_))
        ));
        b"first".as_slice()
    } else {
        assert!(matches!(
            first,
            Err(stohs_core::CoreError::FileAlreadyExists(_))
        ));
        assert!(second.is_ok());
        b"second".as_slice()
    };
    assert_eq!(std::fs::read(&path).unwrap(), winner);
    write_bytes_atomic(&path, b"replacement").unwrap();
    assert_eq!(std::fs::read(&path).unwrap(), b"replacement");
    assert_eq!(std::fs::read_dir(tmp.path()).unwrap().count(), 1);
}

#[test]
fn dibv5_preserves_masked_alpha_and_legacy_dib_remains_opaque() {
    use stohs_core::image_io::decode_dib;

    let image = RgbaImage::from_rgba(1, 1, vec![11, 45, 79, 117]).unwrap();
    let legacy = image.to_bottom_up_bgra_dib(false).unwrap();
    assert_eq!(decode_dib(&legacy).unwrap().pixels, [11, 45, 79, 255]);

    let mut v5 = vec![0; 124];
    v5[0..4].copy_from_slice(&124_u32.to_le_bytes());
    v5[4..8].copy_from_slice(&1_i32.to_le_bytes());
    v5[8..12].copy_from_slice(&(-1_i32).to_le_bytes());
    v5[12..14].copy_from_slice(&1_u16.to_le_bytes());
    v5[14..16].copy_from_slice(&32_u16.to_le_bytes());
    v5[16..20].copy_from_slice(&3_u32.to_le_bytes());
    for (index, mask) in [0x00ff0000_u32, 0x0000ff00, 0x000000ff, 0xff000000]
        .into_iter()
        .enumerate()
    {
        let offset = 40 + index * 4;
        v5[offset..offset + 4].copy_from_slice(&mask.to_le_bytes());
    }
    v5.extend_from_slice(&[79, 45, 11, 117]);
    assert_eq!(decode_dib(&v5).unwrap(), image);
}

#[test]
fn image_by_signature_preserves_png_alpha_and_jpeg_orientation() {
    use stohs_core::image_io::{decode_image, decode_image_file};

    let dir = TempDir::new().unwrap();
    let fixture = RgbaImage::from_rgba(64, 48, [20_u8, 75, 160, 111].repeat(64 * 48)).unwrap();
    let png = encode_png(&fixture, PngBitDepth::Bit32, 3).unwrap();
    assert_eq!(decode_image(&png).unwrap(), fixture);

    let jpeg = encode_jpeg(&fixture, 90).unwrap();
    let path = dir.path().join("photo bytes.png");
    std::fs::write(&path, &jpeg).unwrap();
    let decoded = decode_image_file(&path).unwrap();
    assert_eq!((decoded.width, decoded.height), (64, 48));
    assert_eq!(decoded.pixels[3], 255);

    let app1 = b"\xff\xe1\x00\x22Exif\0\0II\x2a\0\x08\0\0\0\x01\0\x12\x01\x03\0\x01\0\0\0\x06\0\0\0\0\0\0\0";
    let mut rotated = jpeg[..2].to_vec();
    rotated.extend_from_slice(app1);
    rotated.extend_from_slice(&jpeg[2..]);
    let decoded = decode_image(&rotated).unwrap();
    assert_eq!((decoded.width, decoded.height), (48, 64));

    assert!(decode_image(&jpeg[..10]).is_err());
    assert!(decode_image_file(&dir.path().join("missing.jpg")).is_err());
}

#[test]
fn image_io_png_jpeg_bmp_dib_and_auto_jpeg() {
    let mut img = RgbaImage::new(64, 48).unwrap();
    for y in 0..48 {
        for x in 0..64 {
            let idx = ((y * 64 + x) * 4) as usize;
            img.pixels[idx] = (x * 4) as u8;
            img.pixels[idx + 1] = (y * 5) as u8;
            img.pixels[idx + 2] = 120;
            img.pixels[idx + 3] = 255;
        }
    }

    // PNG roundtrip
    let png_bytes = encode_png(&img, PngBitDepth::Bit24, 1).unwrap();
    let decoded = decode_png(&png_bytes).unwrap();
    assert_eq!(decoded.width, 64);
    assert_eq!(decoded.height, 48);
    assert_eq!(decoded.pixels, img.pixels);

    // Bottom-up DIB header check (40 bytes + 64*48*4)
    let dib = img.to_bottom_up_bgra_dib(true).unwrap();
    assert_eq!(dib.len(), 40 + 64 * 48 * 4);
    // Row 0 of bottom-up DIB corresponds to image row y = 47, x = 0 => B,G,R,A
    let bottom_left = &dib[40..44];
    assert_eq!(bottom_left, &[120, (47 * 5) as u8, 0, 255]);

    // JPEG + BMP headers
    let jpg = encode_jpeg(&img, 90).unwrap();
    assert_eq!(&jpg[0..2], &[0xFF, 0xD8]);
    let bmp = encode_bmp(&img, BmpBitDepth::Bit24).unwrap();
    assert_eq!(&bmp[0..2], b"BM");

    // Crop & thumbnail
    let cropped = img
        .crop(PixelRect {
            x: 10,
            y: 10,
            width: 30,
            height: 20,
        })
        .unwrap();
    assert_eq!((cropped.width, cropped.height), (30, 20));
    let thumb = generate_thumbnail(&img, 32, 0, false).unwrap().unwrap();
    assert_eq!((thumb.width, thumb.height), (32, 24));

    // Auto-JPEG threshold fallback (force 1 KB threshold on noisy image)
    let mut noisy = RgbaImage::new(256, 256).unwrap();
    for (i, b) in noisy.pixels.iter_mut().enumerate() {
        *b = if i % 4 == 3 {
            255
        } else {
            ((i * 73) ^ (i >> 3)) as u8
        };
    }
    let settings = TaskSettingsImage {
        image_format: ImageFormat::Png,
        image_auto_use_jpeg: true,
        image_auto_use_jpeg_size: 1, // 1 KB -> PNG will exceed
        ..Default::default()
    };
    let encoded = encode_with_settings(&noisy, &settings).unwrap();
    assert_eq!(encoded.format, ImageFormat::Jpeg);
}

#[test]
fn image_io_rejects_oversized_or_zero_dimensions() {
    assert!(RgbaImage::new(0, 100).is_err());
    assert!(RgbaImage::new(MAX_IMAGE_DIM + 1, 10).is_err());
    // 10000 x 10000 x 4 = 400 MB > 256 MB cap
    assert!(RgbaImage::new(10_000, 10_000).is_err());
}

// ---------------------------------------------------------------------------
// 6. SQLite HistoryStore, Logger, i18n
// ---------------------------------------------------------------------------

#[test]
fn history_store_crud_search_and_favorites() {
    let mut store = HistoryStore::open_in_memory().unwrap();
    let mut item1 =
        HistoryItem::new_image("shot1.png", "C:\\Shots\\shot1.png", "2026-12-02T12:00:00Z");
    item1
        .tags
        .insert("WindowTitle".to_string(), Some("Notepad".to_string()));
    let id1 = store.insert(&mut item1).unwrap();
    assert_eq!(id1, 1);

    let mut item2 =
        HistoryItem::new_image("shot2.png", "C:\\Shots\\shot2.png", "2026-12-02T12:01:00Z");
    item2.set_favorite(true);
    let id2 = store.insert(&mut item2).unwrap();
    assert_eq!(id2, 2);

    let recent = store.list_recent(10).unwrap();
    assert_eq!(recent.len(), 2);
    assert_eq!(recent[0].file_name, "shot2.png");

    let favs = store.search("shot", true, 10).unwrap();
    assert_eq!(favs.len(), 1);
    assert_eq!(favs[0].id, id2);

    let by_tag = store.search("Notepad", false, 10).unwrap();
    assert_eq!(by_tag.len(), 1);
    assert_eq!(by_tag[0].id, id1);

    store.delete(id1).unwrap();
    assert_eq!(store.list_recent(10).unwrap().len(), 1);
}

#[test]
fn logger_and_i18n_basics() {
    let tmp = TempDir::new().unwrap();
    let log_path = tmp.path().join("Logs/Stohs-Log-2026-12.txt");
    {
        let logger = FileLogger::open(&log_path).unwrap();
        logger.log_hotkey_registered("Ctrl + Print Screen", "Region", "RectangleRegion");
        logger.log_region_reuse(true);
        logger.log_region_idle_trim();
    }
    let contents = std::fs::read_to_string(&log_path).unwrap();
    assert!(contents.contains("Hotkey registered:"));
    assert!(contents.contains("RegionCaptureWindow reused"));
    assert!(contents.contains("RegionCaptureWindow idle trim"));

    assert_eq!(Locale::English.strings().capture_region, "Region");
    assert_eq!(Locale::Vietnamese.strings().capture_region, "Vùng chọn");
}

// ---------------------------------------------------------------------------
// 7. Extended Phase 1 Unit & Regression Coverage
// ---------------------------------------------------------------------------

#[test]
fn after_capture_case2_copy_on_save_off() {
    let mut app = ApplicationConfig::default();
    let mut hk = HotkeysConfig::default();
    app.set_default_after_capture_task(AfterCaptureTasks::SAVE_IMAGE_TO_FILE, false, Some(&mut hk));
    app.set_default_after_capture_task(
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
        true,
        Some(&mut hk),
    );
    let eff = hk.hotkeys[0]
        .task_settings
        .effective_after_capture_job(&app.default_task_settings);
    assert!(eff.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(!eff.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));
}

#[test]
fn after_capture_case3_copy_off_save_off() {
    let mut app = ApplicationConfig::default();
    let mut hk = HotkeysConfig::default();
    app.set_default_after_capture_task(AfterCaptureTasks::SAVE_IMAGE_TO_FILE, false, Some(&mut hk));
    app.set_default_after_capture_task(
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
        false,
        Some(&mut hk),
    );
    let eff = hk.hotkeys[0]
        .task_settings
        .effective_after_capture_job(&app.default_task_settings);
    assert!(!eff.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(!eff.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));
}

#[test]
fn after_capture_case4_copy_on_save_on() {
    let app = ApplicationConfig::default();
    let hk = HotkeysConfig::default();
    let eff = hk.hotkeys[0]
        .task_settings
        .effective_after_capture_job(&app.default_task_settings);
    assert!(eff.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(eff.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));
}

#[test]
fn after_capture_case5_annotate_on_copy_off_suppresses_auto_copy() {
    let mut app = ApplicationConfig::default();
    app.set_default_after_capture_task(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD, false, None);
    app.set_default_after_capture_task(AfterCaptureTasks::ANNOTATE_IMAGE, true, None);
    let task = TaskSettings {
        use_default_after_capture_job: true,
        ..Default::default()
    };
    assert!(task.suppress_editor_auto_copy(&app.default_task_settings, true));
}

#[test]
fn after_capture_case6b_annotate_on_copy_on_allows_auto_copy() {
    let mut app = ApplicationConfig::default();
    app.set_default_after_capture_task(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD, true, None);
    app.set_default_after_capture_task(AfterCaptureTasks::ANNOTATE_IMAGE, true, None);
    let task = TaskSettings::default();
    assert!(!task.suppress_editor_auto_copy(&app.default_task_settings, true));
}

#[test]
fn after_capture_case7b_persisted_unchecked_copy_survives_restart() {
    let tmp = TempDir::new().unwrap();
    let app_path = tmp.path().join("ApplicationConfig.json");
    let hk_path = tmp.path().join("HotkeysConfig.json");

    let mut app = ApplicationConfig::default();
    let mut hk = HotkeysConfig::default();
    app.set_default_after_capture_task(
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD,
        false,
        Some(&mut hk),
    );
    app.save_atomic(&app_path).unwrap();
    hk.save_atomic(&hk_path).unwrap();

    let (reloaded_app, _) = ApplicationConfig::load_or_default(&app_path);
    let (reloaded_hk, _) =
        HotkeysConfig::load_or_default(&hk_path, &reloaded_app.default_task_settings);
    let eff = reloaded_hk.hotkeys[0]
        .task_settings
        .effective_after_capture_job(&reloaded_app.default_task_settings);
    assert!(!eff.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(eff.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));
}

#[test]
fn after_capture_case9_hotkey_override_honored() {
    let mut app = ApplicationConfig::default();
    app.set_default_after_capture_task(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD, true, None);
    let custom_hk = TaskSettings {
        use_default_after_capture_job: false,
        after_capture_job: AfterCaptureTasks::SAVE_IMAGE_TO_FILE,
        ..Default::default()
    };
    let eff = custom_hk.effective_after_capture_job(&app.default_task_settings);
    assert!(!eff.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD));
    assert!(eff.contains(AfterCaptureTasks::SAVE_IMAGE_TO_FILE));
}

#[test]
fn after_capture_ui_and_tray_task_lists_exclude_uploads() {
    assert_eq!(AfterCaptureTasks::SCREENSHOT_UI_TASKS.len(), 10);
    assert_eq!(AfterCaptureTasks::TRAY_SAVE_COPY_TASKS.len(), 6);
    for task in AfterCaptureTasks::SCREENSHOT_UI_TASKS {
        assert!(!task.contains(AfterCaptureTasks::UPLOAD_IMAGE_TO_HOST));
        assert!(!task.contains(AfterCaptureTasks::SHOW_BEFORE_UPLOAD_WINDOW));
    }
}

#[test]
fn config_fallback_recovers_from_temp_file_when_main_corrupt() {
    let tmp = TempDir::new().unwrap();
    let cfg_path = tmp.path().join("ApplicationConfig.json");
    let temp_path = tmp.path().join("ApplicationConfig.json.temp");
    std::fs::write(&cfg_path, "{corrupt json").unwrap();
    let valid = ApplicationConfig {
        hotkey_repeat_limit: 350,
        ..Default::default()
    };
    std::fs::write(&temp_path, serde_json::to_vec(&valid).unwrap()).unwrap();

    let (loaded, _) = ApplicationConfig::load_or_default(&cfg_path);
    assert_eq!(loaded.hotkey_repeat_limit, 350);
}

#[test]
fn hotkey_type_allowed_and_removed_predicates_match_spec() {
    assert_eq!(HotkeyType::ALLOWED_JOBS.len(), 9);
    for removed in [
        HotkeyType::PrintScreen,
        HotkeyType::ActiveWindow,
        HotkeyType::RectangleTransparent,
        HotkeyType::LastRegion,
    ] {
        assert!(removed.is_removed());
        assert!(removed.is_hidden());
        assert!(!removed.is_allowed());
    }
    assert!(HotkeyType::FileUpload.is_upload_job());
    assert!(HotkeyType::FileUpload.is_hidden());
    assert!(HotkeyType::RectangleRegion.is_allowed());
}

#[test]
fn name_parser_supports_all_date_random_and_increment_tokens() {
    let dt = Local.with_ymd_and_hms(2026, 7, 15, 16, 8, 5).unwrap();
    let mut ctx = NameContext {
        now: dt,
        auto_increment: 254,
        user_name: "alice".to_string(),
        machine_name: "WIN11".to_string(),
        ..Default::default()
    };

    let s = format_file_name("%yy-%mon-%h%pm-%mi-%s-%w-%wy-%un-%cn", &mut ctx);
    assert!(s.starts_with("26-July-04PM-08-05-"));
    assert!(s.ends_with("-alice-WIN11"));

    let inc = format_file_name("%i_%ix_%iX_%ia_%iA", &mut ctx);
    assert_eq!(inc, "255_ff_FF_73_73");

    let rands = format_file_name("%ra{8}_%rn{6}_%rna{5}_%rx{4}_%rX{4}", &mut ctx);
    let parts: Vec<&str> = rands.split('_').collect();
    assert_eq!(parts.len(), 5);
    assert_eq!(parts[0].len(), 8);
    assert_eq!(parts[1].len(), 6);
    assert!(parts[1].chars().all(|c| c.is_ascii_digit()));
    assert_eq!(parts[2].len(), 5);
    assert_eq!(parts[3].len(), 4);
    assert!(
        parts[3]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
    assert_eq!(parts[4].len(), 4);
    assert!(
        parts[4]
            .chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase())
    );

    let guid = format_file_name("%guid", &mut ctx);
    assert_eq!(guid.len(), 36);
}

#[test]
fn resolve_output_path_handles_overwrite_cancel_and_unique_name() {
    let tmp = TempDir::new().unwrap();
    let root = tmp.path();
    let mut ctx = NameContext::default();

    let first = resolve_safe_output_path(
        root,
        "",
        "fixed",
        "png",
        FileExistAction::UniqueName,
        &mut ctx,
    )
    .unwrap();
    std::fs::write(&first, b"1").unwrap();

    let unique = resolve_safe_output_path(
        root,
        "",
        "fixed",
        "png",
        FileExistAction::UniqueName,
        &mut ctx,
    )
    .unwrap();
    assert_ne!(unique, first);
    assert!(
        unique
            .file_name()
            .unwrap()
            .to_str()
            .unwrap()
            .contains("(1)")
    );

    let overwrite = resolve_safe_output_path(
        root,
        "",
        "fixed",
        "png",
        FileExistAction::Overwrite,
        &mut ctx,
    )
    .unwrap();
    assert_eq!(overwrite, first);

    let cancel =
        resolve_safe_output_path(root, "", "fixed", "png", FileExistAction::Cancel, &mut ctx);
    assert!(cancel.is_err());
}

#[test]
fn image_io_bgra_conversions_alpha_png_32bit_bmp_and_thumbnail_check_size() {
    // Translucent 2x2 BGRA -> RGBA -> 32-bit PNG + 32-bit BMP + DIB
    let bgra = vec![
        10, 20, 30, 128, // B,G,R,A
        40, 50, 60, 255, 70, 80, 90, 0, 100, 110, 120, 200,
    ];
    let img_alpha = RgbaImage::from_bgra_alpha(2, 2, &bgra).unwrap();
    assert!(img_alpha.has_transparency());
    let png32 = encode_png(&img_alpha, PngBitDepth::Bit32, 6).unwrap();
    let decoded = decode_png(&png32).unwrap();
    assert_eq!(decoded.pixels, img_alpha.pixels);

    let bmp32 = encode_bmp(&img_alpha, BmpBitDepth::Bit32).unwrap();
    assert_eq!(&bmp32[0..2], b"BM");
    assert_eq!(bmp32.len(), 54 + 16);

    let dib_alpha = img_alpha.to_bottom_up_bgra_dib(false).unwrap();
    assert_eq!(&dib_alpha[40..44], &[70, 80, 90, 0]);

    let img_opaque = RgbaImage::from_bgra_opaque(2, 2, &bgra).unwrap();
    assert!(!img_opaque.has_transparency());

    // Thumbnail check_size skips upscaling smaller images
    assert!(
        generate_thumbnail(&img_opaque, 200, 0, true)
            .unwrap()
            .is_none()
    );
    // Invalid PNG rejected cleanly
    assert!(decode_png(b"not a png").is_err());
}

#[test]
fn cli_parses_task_workflow_and_uninstall_flags() {
    let opts = CliOptions::parse([
        "-sandbox",
        "-AutoClose",
        "-uninstall",
        "-task",
        "QuickRegion",
        "-workflow",
        "SaveOnly",
        "-ScreenRecorderGIF",
    ]);
    assert!(opts.sandbox);
    assert!(opts.auto_close);
    assert!(opts.uninstall);
    assert_eq!(
        opts.commands,
        vec![
            CliCommand::RunTask {
                name: "QuickRegion".to_string()
            },
            CliCommand::RunWorkflow {
                name: "SaveOnly".to_string()
            },
            CliCommand::TriggerJob {
                job: HotkeyType::ScreenRecorderGIF,
                file_path: None
            },
        ]
    );
}

#[test]
fn history_search_and_page_cursors_cover_the_full_store() {
    let mut store = HistoryStore::open_in_memory().unwrap();
    let mut old = HistoryItem::new_image("100% saved.png", r"C:\fixtures\old.png", "2026-12-03");
    old.tags
        .insert("WindowTitle".into(), Some("Old window".into()));
    store.insert(&mut old).unwrap();
    assert_eq!(store.search("100%", false, 100).unwrap(), vec![old.clone()]);
    for n in 0..999 {
        store
            .insert(&mut HistoryItem::new_image(
                format!("{n}.png"),
                "new.png",
                "2026-12-03",
            ))
            .unwrap();
    }
    assert_eq!(store.search("100%", false, 100).unwrap(), vec![old.clone()]);
    assert!(store.search("Old window", true, 100).unwrap().is_empty());
    store.toggle_favorite(old.id).unwrap();
    assert_eq!(store.search("Old window", true, 100).unwrap()[0].id, old.id);
    assert!(store.get(old.id).unwrap().unwrap().is_favorite());

    let first_page = store.search_before("", false, None, 100).unwrap();
    let cursor = first_page.last().unwrap().id;
    store
        .insert(&mut HistoryItem::new_image(
            "newest.png",
            "newest.png",
            "2026-12-03",
        ))
        .unwrap();
    let next_page = store.search_before("", false, Some(cursor), 100).unwrap();
    assert_eq!(next_page.len(), 100);
    assert_eq!(next_page[0].id, cursor - 1);
    assert!(next_page.iter().all(|row| row.id < cursor));
    store.toggle_favorite(old.id).unwrap();
    assert!(!store.get(old.id).unwrap().unwrap().is_favorite());
}

#[test]
fn history_store_updates_and_persists_to_disk() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("History.db");
    {
        let mut store = HistoryStore::open(&db_path).unwrap();
        let mut item = HistoryItem::new_image("a.png", "C:\\a.png", "2026-12-02T00:00:00Z");
        store.insert(&mut item).unwrap();
        item.set_favorite(true);
        item.tags
            .insert("ProcessName".to_string(), Some("stohs".to_string()));
        store.update(&item).unwrap();
    }
    let store2 = HistoryStore::open(&db_path).unwrap();
    let rows = store2.list_recent(5).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].is_favorite());
    assert_eq!(rows[0].process_name(), Some("stohs"));
}

#[test]
fn point2i_and_size2i_accept_both_string_and_object_json() {
    let p_str: Point2i = serde_json::from_str("\"12, -34\"").unwrap();
    let p_obj: Point2i = serde_json::from_str("{\"X\": 12, \"Y\": -34}").unwrap();
    assert_eq!(p_str, p_obj);
    assert!(!p_str.is_empty());

    let s_str: Size2i = serde_json::from_str("\"400, 300\"").unwrap();
    let s_obj: Size2i = serde_json::from_str("{\"Width\": 400, \"Height\": 300}").unwrap();
    assert_eq!(s_str, s_obj);
    assert!(!s_str.is_empty());
    assert!(
        Size2i {
            width: 0,
            height: 10
        }
        .is_empty()
    );
}

#[test]
fn input_key_parses_function_keys_digits_and_display_strings() {
    let k: InputKey = serde_json::from_str("\"F12, Control, Alt\"").unwrap();
    assert!(k.ctrl && k.alt && !k.shift);
    assert_eq!(k.vk, 0x70 + 11);
    assert_eq!(k.to_string(), "Ctrl + Alt + F12");

    let mod_only = InputKey::new(17, true, false, false);
    assert!(!mod_only.is_valid_hotkey());
}

#[test]
fn task_settings_resolve_safe_inherits_and_overrides_subsettings() {
    let mut def = TaskSettings::default();
    def.image_settings.image_jpeg_quality = 77;
    def.capture_settings.show_cursor = false;
    def.screenshots_folder = "C:\\DefaultShots".to_string();

    let mut hk = TaskSettings {
        use_default_image_settings: true,
        use_default_capture_settings: false,
        override_screenshots_folder: true,
        screenshots_folder: "C:\\CustomShots".to_string(),
        ..Default::default()
    };
    hk.capture_settings.show_cursor = true;

    let safe = hk.resolve_safe(&def);
    assert_eq!(safe.image_settings.image_jpeg_quality, 77);
    assert!(safe.capture_settings.show_cursor);
    assert_eq!(safe.screenshots_folder, "C:\\CustomShots");
}

#[test]
fn after_capture_window_override_keeps_inherit_when_equal_to_default() {
    let def = TaskSettings::default();
    let mut hk = TaskSettings {
        use_default_after_capture_job: true,
        ..Default::default()
    };
    hk.apply_after_capture_window_override(def.after_capture_job, &def);
    assert!(hk.use_default_after_capture_job);
}

#[test]
fn after_capture_window_persists_changes_to_an_existing_override_and_keeps_prompt() {
    let prompt = AfterCaptureTasks::SHOW_AFTER_CAPTURE_WINDOW;
    let copy = AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD;
    let defaults = TaskSettings {
        after_capture_job: prompt | copy,
        ..TaskSettings::default()
    };
    let mut hotkey = TaskSettings {
        use_default_after_capture_job: false,
        after_capture_job: prompt | AfterCaptureTasks::SAVE_IMAGE_TO_FILE,
        ..TaskSettings::default()
    };

    assert!(hotkey.apply_after_capture_window_override(copy, &defaults));
    assert!(!hotkey.use_default_after_capture_job);
    assert_eq!(hotkey.after_capture_job, prompt | copy);
    assert!(!hotkey.apply_after_capture_window_override(copy, &defaults));
}

#[test]
fn name_parser_truncates_title_and_omits_zero_dimensions() {
    let mut ctx = NameContext {
        window_title: Some("A very long window title that exceeds twenty characters".to_string()),
        max_title_length: 12,
        image_width: 0,
        image_height: 0,
        ..Default::default()
    };
    let name = format_file_name("%t_%width_%height", &mut ctx);
    assert_eq!(name, "A_very_long___");
}

#[test]
fn image_io_from_rgba_validates_len_and_crop_clamps_bounds() {
    assert!(RgbaImage::from_rgba(2, 2, vec![0; 12]).is_err());
    let img = RgbaImage::from_rgba(4, 4, vec![255; 64]).unwrap();
    let cropped = img
        .crop(PixelRect {
            x: 2,
            y: 2,
            width: 50,
            height: 50,
        })
        .unwrap();
    assert_eq!((cropped.width, cropped.height), (2, 2));
}

#[test]
fn image_io_auto_jpeg_binary_search_respects_size_limit() {
    let mut noisy = RgbaImage::new(200, 200).unwrap();
    for (i, b) in noisy.pixels.iter_mut().enumerate() {
        *b = if i % 4 == 3 {
            255
        } else {
            ((i * 97) ^ (i >> 2)) as u8
        };
    }
    let q95 = encode_jpeg(&noisy, 95).unwrap();
    let q70 = encode_jpeg(&noisy, 70).unwrap();
    let limit_kb = ((q70.len() + q95.len()) / 2).div_ceil(1024).max(1) as i32;
    let settings = TaskSettingsImage {
        image_format: ImageFormat::Png,
        image_auto_use_jpeg: true,
        image_auto_use_jpeg_size: limit_kb,
        image_auto_jpeg_quality: true,
        image_jpeg_quality: 95,
        ..Default::default()
    };
    let encoded = encode_with_settings(&noisy, &settings).unwrap();
    assert_eq!(encoded.format, ImageFormat::Jpeg);
    assert!(encoded.bytes.len() <= (limit_kb as usize) * 1024);
    assert!(encoded.bytes.len() < q95.len());
}

#[test]
fn app_paths_log_file_uses_year_month_format() {
    let tmp = TempDir::new().unwrap();
    let paths = AppPaths::resolve(&PathResolutionInput {
        exe_dir: tmp.path().to_path_buf(),
        documents_dir: tmp.path().to_path_buf(),
        portable_flag: true,
        registry_personal_path: None,
    });
    paths.ensure_directories().unwrap();
    assert!(paths.backup_dir().is_dir());
    assert!(!paths.logs_dir().exists());
    assert!(paths.default_screenshots_root().is_dir());
    let dt = Local.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap();
    let logger = FileLogger::open(paths.log_file_path(dt)).unwrap();
    assert!(logger.path().is_file());
    assert!(paths.log_file_path(dt).ends_with("Stohs-Log-2026-12.txt"));
}

#[test]
fn log_retention_keeps_active_and_unrelated_files() {
    let folder = TempDir::new().unwrap();
    let old = folder.path().join("Stohs-Log-2025-01.txt");
    let unrelated = folder.path().join("Stohs-Log-notes.txt");
    std::fs::write(&old, "old diagnostic log").unwrap();
    std::fs::write(&unrelated, "user notes").unwrap();
    let active = FileLogger::open(folder.path().join("Stohs-Log-2026-12.txt")).unwrap();
    active.prune_old_logs(1).unwrap();
    assert!(active.path().exists());
    assert!(!old.exists());
    assert_eq!(std::fs::read_to_string(unrelated).unwrap(), "user notes");
}

#[test]
fn cli_handles_open_main_window_and_empty_args() {
    let empty = CliOptions::parse(std::iter::empty::<&str>());
    assert!(empty.commands.is_empty());
    assert!(!empty.portable);

    let open = CliOptions::parse(["--OpenMainWindow", "--multi"]);
    assert!(open.multi_instance);
    assert_eq!(
        open.commands,
        vec![CliCommand::TriggerJob {
            job: HotkeyType::OpenMainWindow,
            file_path: None
        }]
    );
}

#[test]
fn history_item_helpers_expose_favorite_and_tags() {
    let mut item = HistoryItem::new_image("x.png", "C:\\x.png", "2026-12-02");
    assert!(!item.is_favorite());
    item.set_favorite(true);
    assert!(item.is_favorite());
    item.set_favorite(false);
    assert!(!item.is_favorite());
    item.tags
        .insert("WindowTitle".to_string(), Some("Editor".to_string()));
    assert_eq!(item.window_title(), Some("Editor"));
}

#[test]
fn config_load_supports_utf8_bom() {
    let tmp = TempDir::new().unwrap();
    let app_path = tmp.path().join("ApplicationConfig.json");
    let json = r#"{"DefaultTaskSettings":{"AfterCaptureJob":"SaveImageToFile"}}"#;
    let mut payload = vec![0xEF, 0xBB, 0xBF];
    payload.extend_from_slice(json.as_bytes());
    std::fs::write(&app_path, payload).unwrap();

    let (cfg, _) = ApplicationConfig::load_or_default(&app_path);
    assert_eq!(
        cfg.default_task_settings.after_capture_job,
        AfterCaptureTasks::SAVE_IMAGE_TO_FILE
    );
}

#[test]
fn personal_path_cfg_with_utf8_bom_resolves_absolute_path() {
    let tmp = TempDir::new().unwrap();
    let exe_dir = tmp.path().join("bin");
    let docs_dir = tmp.path().join("docs");
    let target_dir = tmp.path().join("custom_screenshots");
    std::fs::create_dir_all(&exe_dir).unwrap();
    std::fs::create_dir_all(docs_dir.join("Stohs")).unwrap();

    let mut payload = vec![0xEF, 0xBB, 0xBF];
    payload.extend_from_slice(target_dir.to_string_lossy().as_bytes());
    std::fs::write(
        docs_dir.join("Stohs").join(AppPaths::PERSONAL_PATH_CFG),
        payload,
    )
    .unwrap();

    let resolved = AppPaths::resolve(&PathResolutionInput {
        exe_dir,
        documents_dir: docs_dir,
        portable_flag: false,
        registry_personal_path: None,
    });
    assert_eq!(
        resolved.detection_method,
        DetectionMethod::PersonalPathConfigFile
    );
    assert_eq!(resolved.personal_folder, target_dir);
}

#[test]
fn csharp_config_and_hotkeys_with_explicit_nulls_preserve_user_settings() {
    let tmp = TempDir::new().unwrap();
    let app_path = tmp.path().join("ApplicationConfig.json");
    let hk_path = tmp.path().join("HotkeysConfig.json");

    let app_json = r#"{
        "Language": "Vietnamese",
        "UseCustomScreenshotsPath": true,
        "CustomScreenshotsPath": "A:\\scuong\\Pictures\\Screenshots",
        "CustomScreenshotsPath2": null,
        "SaveImageSubFolderPattern": "",
        "DefaultTaskSettings": {
            "AfterCaptureJob": "CopyImageToClipboard, SaveImageToFile",
            "ScreenshotsFolder": null
        }
    }"#;
    std::fs::write(&app_path, app_json).unwrap();

    let hk_json = r#"{
        "Hotkeys": [
            {
                "HotkeyInfo": {
                    "Hotkey": "S, Shift, Control",
                    "Win": false
                },
                "TaskSettings": {
                    "Description": "",
                    "Job": "RectangleRegion",
                    "UseDefaultAfterCaptureJob": true,
                    "AfterCaptureJob": "CopyImageToClipboard, SaveImageToFile",
                    "UseDefaultGeneralSettings": true,
                    "GeneralSettings": null,
                    "UseDefaultImageSettings": true,
                    "ImageSettings": null,
                    "UseDefaultCaptureSettings": true,
                    "CaptureSettings": null,
                    "UseDefaultUploadSettings": true,
                    "UploadSettings": null,
                    "UseDefaultToolsSettings": true,
                    "ToolsSettings": null,
                    "UseDefaultAdvancedSettings": true,
                    "AdvancedSettings": null
                }
            }
        ],
        "ApplicationVersion": "22.2.0"
    }"#;
    std::fs::write(&hk_path, hk_json).unwrap();

    let (app, _) = ApplicationConfig::load_or_default(&app_path);
    assert_eq!(app.language, SupportedLanguage::Vietnamese);
    assert!(app.use_custom_screenshots_path);
    assert_eq!(
        app.custom_screenshots_path,
        r"A:\scuong\Pictures\Screenshots"
    );
    assert_eq!(app.custom_screenshots_path2, "");
    assert_eq!(app.save_image_sub_folder_pattern, "");

    let (hk, _) = HotkeysConfig::load_or_default(&hk_path, &app.default_task_settings);
    assert_eq!(hk.hotkeys.len(), 1);
    assert_eq!(hk.hotkeys[0].task_settings.job, HotkeyType::RectangleRegion);
    assert_eq!(
        hk.hotkeys[0].hotkey_info.hotkey,
        InputKey::new(0x53, true, true, false)
    );
}

#[test]
fn scrolling_stitch_preserves_one_header_and_footer_with_verified_overlap() {
    use stohs_core::scrolling::ScrollStitch;

    fn frame(from: u8) -> RgbaImage {
        let rows = (230..236_u8).chain(from..from + 52).chain(240..246_u8);
        let pixels = rows
            .flat_map(|row| [row, 80, 140, 255].repeat(12))
            .collect();
        RgbaImage::from_rgba(12, 64, pixels).unwrap()
    }

    let mut stitch = ScrollStitch::new(frame(10)).unwrap();
    assert!(stitch.append(&frame(26), true).unwrap());
    assert!(!stitch.append(&frame(26), true).unwrap());
    let image = stitch.finish().unwrap();
    let observed: Vec<_> = image
        .pixels
        .as_chunks::<48>()
        .0
        .iter()
        .map(|row| row[0])
        .collect();
    let expected: Vec<_> = (230..236).chain(10..78).chain(240..246).collect();
    assert_eq!(observed, expected);

    let blank = RgbaImage::new(12, 64).unwrap();
    assert!(
        ScrollStitch::new(frame(10))
            .unwrap()
            .append(&blank, true)
            .is_err()
    );
    assert!(ScrollStitch::new(blank).unwrap().finish().is_err());
}

#[test]
fn combines_captures_in_both_directions_without_modifying_sources() {
    let first = RgbaImage::from_rgba(2, 1, vec![255, 0, 0, 255, 255, 0, 0, 255]).unwrap();
    let second = RgbaImage::from_rgba(1, 2, vec![0, 255, 0, 128, 0, 0, 255, 255]).unwrap();
    let horizontal = first.combine_with(&second, true).unwrap();
    assert_eq!((horizontal.width, horizontal.height), (3, 2));
    assert_eq!(&horizontal.pixels[8..12], &[127, 128, 0, 255]);
    assert_eq!(&horizontal.pixels[20..24], &[0, 0, 255, 255]);
    let vertical = first.combine_with(&second, false).unwrap();
    assert_eq!((vertical.width, vertical.height), (2, 3));
    assert_eq!(&vertical.pixels[8..12], &[127, 128, 0, 255]);
    assert_eq!(&vertical.pixels[20..24], &[255, 0, 0, 255]);
    assert_eq!(&first.pixels[..4], &[255, 0, 0, 255]);
    assert_eq!(&second.pixels[..4], &[0, 255, 0, 128]);
}

#[test]
fn legacy_combiner_options_apply_spacing_alignment_and_wrapping() {
    use stohs_core::config::ImageCombinerOptions;

    let options: ImageCombinerOptions = serde_json::from_str(
        r#"{"Alignment":1,"Space":2,"WrapAfter":2,"AutoFillBackground":false}"#,
    )
    .unwrap();
    let first = RgbaImage::from_rgba(2, 1, [255, 0, 0, 255].repeat(2)).unwrap();
    let second = RgbaImage::from_rgba(1, 3, [0, 255, 0, 128].repeat(3)).unwrap();
    let third = RgbaImage::from_rgba(1, 1, vec![0, 0, 255, 255]).unwrap();
    let combined = RgbaImage::combine_images(&[&first, &second, &third], true, &options).unwrap();
    assert_eq!((combined.width, combined.height), (5, 6));
    let pixel = |x: usize, y: usize| &combined.pixels[(y * 5 + x) * 4..(y * 5 + x) * 4 + 4];
    assert_eq!(pixel(0, 0), [0, 0, 0, 0]);
    assert_eq!(pixel(0, 1), [255, 0, 0, 255]);
    assert_eq!(pixel(3, 1), [0, 0, 0, 0]);
    assert_eq!(pixel(4, 0), [0, 255, 0, 128]);
    assert_eq!(pixel(0, 5), [0, 0, 255, 255]);
}

#[test]
fn retained_languages_roundtrip_and_use_the_original_catalog() {
    assert_eq!(
        serde_json::from_str::<SupportedLanguage>(r#""German""#).unwrap(),
        SupportedLanguage::German
    );
    assert_eq!(system_language("es-MX"), SupportedLanguage::MexicanSpanish);
    assert_eq!(system_language("de-AT"), SupportedLanguage::German);
    assert_eq!(
        system_language("zh-HK"),
        SupportedLanguage::TraditionalChinese
    );
    let language = configured_language(SupportedLanguage::Automatic, system_language("vi-VN"));
    assert_eq!(
        translate(language, "MainMenuBuilder_Capture", "Capture"),
        "Chụp"
    );
    assert_eq!(
        translate(
            SupportedLanguage::German,
            "MainMenuBuilder_Capture",
            "Capture"
        ),
        "Aufnahme"
    );
    assert_eq!(
        translate(SupportedLanguage::French, "Missing label", "Capture"),
        "Capture"
    );
}

#[test]
fn capture_labels_prefer_current_translations_then_reuse_localized_legacy_labels() {
    for (language, region, recent_empty) in [
        (
            SupportedLanguage::Japanese,
            "領域",
            "このセッションにキャプチャはありません",
        ),
        (SupportedLanguage::Thai, "พื้นที่", "ยังไม่มีภาพจับหน้าจอในเซสชันนี้"),
    ] {
        assert_eq!(
            translate(language, "HotkeySettingsWindow_CaptureRegion", "Region"),
            region
        );
        assert_eq!(
            translate(
                language,
                "StohsUi_NoRecentCaptures",
                "No captures in this session"
            ),
            recent_empty
        );
    }
    assert_eq!(
        translate(
            SupportedLanguage::Vietnamese,
            "HotkeySettingsWindow_CaptureRegion",
            "Region"
        ),
        "Chụp vùng"
    );
}

#[test]
fn legacy_theme_and_system_choice_resolve_without_overwriting_the_explicit_theme() {
    use stohs_core::config::ApplicationThemeOptions;
    let legacy_rust: ApplicationThemeOptions =
        serde_json::from_str(r#"{"UseDarkTheme":false}"#).unwrap();
    assert!(!legacy_rust.resolve_dark(None));
    let mut legacy_csharp: ApplicationThemeOptions =
        serde_json::from_str(r#"{"Theme":"StohsLight","UseSystemTheme":true}"#).unwrap();
    assert!(legacy_csharp.resolve_dark(Some(true)));
    assert!(!legacy_csharp.resolve_dark(Some(false)));
    assert!(!legacy_csharp.resolve_dark(None));
    assert_eq!(legacy_csharp.theme.as_deref(), Some("StohsLight"));
    legacy_csharp.set_dark(true);
    assert_eq!(legacy_csharp.theme.as_deref(), Some("Dark"));
}
#[test]
fn screen_color_picker_formats_legacy_numeric_tokens() {
    use stohs_core::config::ScreenColorPickerOptions;
    use stohs_core::name_parser::format_pixel_info;
    let defaults = ScreenColorPickerOptions::default();
    let rgb = [29, 37, 51];
    assert_eq!(format_pixel_info(&defaults.format, rgb, -12, 0), "1D2533");
    assert_eq!(
        format_pixel_info(&defaults.format_ctrl, rgb, -12, 0),
        "29, 37, 51"
    );
    assert_eq!(
        format_pixel_info(
            "màu #$hex / $rHEX $ghex $b1{2} $X:$y$n$c100/$m100/$y100/$k100",
            rgb,
            -12,
            0
        ),
        "màu #1d2533 / 1D 25 0.2 -12:0\r\n43.14/27.45/0/80"
    );
    assert_eq!(
        format_pixel_info("$c100 $k100 $name $☀", [0; 3], 0, 0),
        "0 100 Black $☀"
    );
    assert_eq!(format_pixel_info("$name", rgb, -12, 0), "Midnight blue");
    assert_eq!(format_pixel_info("$name", [0, 255, 255], 0, 0), "Aqua");
}
