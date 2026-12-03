//! Explicit first-launch import. The selected legacy profile is only opened for reading.

use std::path::Path;

use crate::config::{ApplicationConfig, ConfigOrigin, HotkeysConfig};
use crate::history::{HistoryStore, copy_closed_legacy_file};
use crate::{CoreError, CoreResult};

pub fn import_closed_profile(source: &Path, destination: &Path) -> CoreResult<()> {
    if destination.try_exists()? {
        return Err(CoreError::InvalidConfig(
            "A Rust profile already exists. Its files were left intact.".to_string(),
        ));
    }
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(parent)?;
    let stage = tempfile::tempdir_in(parent)?;
    let backup = stage.path().join("Backup").join("Legacy");
    std::fs::create_dir_all(&backup)?;
    let app_path = stage.path().join("ApplicationConfig.json");
    let hotkeys_path = stage.path().join("HotkeysConfig.json");
    let mut imported_any = false;

    for name in ["ApplicationConfig.json", "HotkeysConfig.json"] {
        let original = backup.join(name);
        if copy_closed_legacy_file(&source.join(name), &original, false)?.is_some() {
            std::fs::copy(original, stage.path().join(name))?;
            imported_any = true;
        }
    }

    let (mut app, app_origin, _) = ApplicationConfig::load_profile(&app_path);
    if app_origin == ConfigOrigin::Unreadable {
        return Err(CoreError::InvalidConfig(
            "Unreadable legacy application configuration".into(),
        ));
    }
    let (mut hotkeys, hotkeys_origin, _) =
        HotkeysConfig::load_profile(&hotkeys_path, &app.default_task_settings);
    if hotkeys_origin == ConfigOrigin::Unreadable {
        return Err(CoreError::InvalidConfig(
            "Unreadable legacy hotkey configuration".into(),
        ));
    }
    // Keep inherited destinations in Backup. New captures use the isolated Rust profile.
    app.use_custom_screenshots_path = false;
    app.default_task_settings.override_screenshots_folder = false;
    for hotkey in &mut hotkeys.hotkeys {
        hotkey.task_settings.override_screenshots_folder = false;
    }
    app.save_atomic(&app_path)?;
    hotkeys.save_atomic(&hotkeys_path)?;

    let db_source = source.join("History.db");
    let json_source = source.join("History.json");
    let db_destination = stage.path().join("History.db");
    if db_source.try_exists()? {
        HistoryStore::copy_legacy_db(&db_source, &db_destination)?;
        imported_any = true;
    } else if copy_closed_legacy_file(&json_source, &backup.join("History.json"), false)?.is_some()
    {
        let bytes = std::fs::read(backup.join("History.json"))?;
        let mut history = HistoryStore::open(&db_destination)?;
        history.import_legacy_json(&bytes)?;
        imported_any = true;
    }

    if !imported_any {
        return Err(CoreError::InvalidConfig(
            "The selected profile contained no supported legacy files".into(),
        ));
    }
    std::fs::rename(stage.path(), destination)?;
    Ok(())
}
