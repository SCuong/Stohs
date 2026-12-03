//! Explicit first-launch import. The selected legacy profile is only opened for reading.

use std::fs::File;
use std::io::{Read, copy};
use std::path::Path;

use sha2::{Digest, Sha256};
use zip::{CompressionMethod, ZipArchive, ZipWriter, write::SimpleFileOptions};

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
    let mut hashes = std::collections::BTreeMap::new();
    for name in [
        "ApplicationConfig.json",
        "HotkeysConfig.json",
        "History.json",
    ] {
        let path = backup.join(name);
        if path.try_exists()? {
            hashes.insert(format!("Backup/Legacy/{name}"), hash_file(&path)?);
        }
    }
    if db_destination.try_exists()? {
        hashes.insert("History.db".into(), hash_file(&db_destination)?);
    }
    let manifest = File::create(backup.join("manifest.json"))?;
    serde_json::to_writer_pretty(&manifest, &hashes)?;
    manifest.sync_all()?;
    drop(manifest);
    std::fs::rename(stage.path(), destination)?;
    Ok(())
}

const BACKUP_MAX_BYTES: u64 = 1_000_000_000;
const CONFIG_MAX_BYTES: u64 = 64 * 1024 * 1024;
const BACKUP_ENTRIES: [&str; 5] = [
    "ApplicationConfig.json",
    "HotkeysConfig.json",
    "History.db",
    "History.json",
    "UploadersConfig.json",
];

pub fn import_backup(source: &Path, destination: &Path) -> CoreResult<()> {
    let file = File::open(source)?;
    if file.metadata()?.len() > BACKUP_MAX_BYTES {
        return Err(CoreError::InvalidConfig(
            "Stohs backup exceeds the supported size".into(),
        ));
    }
    let mut archive = ZipArchive::new(file).map_err(backup_error)?;
    if archive.len() > BACKUP_ENTRIES.len()
        || archive.has_duplicate_names()
        || archive.has_overlapping_files().map_err(backup_error)?
    {
        return Err(CoreError::InvalidConfig(
            "Invalid Stohs backup entries".into(),
        ));
    }

    let scratch = tempfile::tempdir()?;
    let mut total = 0_u64;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(backup_error)?;
        let name = entry.name().map_err(backup_error)?.into_owned();
        if !BACKUP_ENTRIES.contains(&name.as_str()) || !entry.is_file() || entry.encrypted() {
            return Err(CoreError::InvalidConfig(
                "Unexpected Stohs backup entry".into(),
            ));
        }
        let max = if name == "History.db" {
            BACKUP_MAX_BYTES
        } else {
            CONFIG_MAX_BYTES
        };
        let size = entry.size();
        total = total.saturating_add(size);
        if size > max || total > BACKUP_MAX_BYTES {
            return Err(CoreError::InvalidConfig(
                "Stohs backup exceeds the supported size".into(),
            ));
        }
        // A legacy backup can include cached upload credentials, which this edition never needs.
        if name == "UploadersConfig.json" {
            continue;
        }
        let mut output = File::create_new(scratch.path().join(name))?;
        if copy(&mut (&mut entry).take(size + 1), &mut output)? != size {
            return Err(CoreError::InvalidConfig(
                "Invalid Stohs backup entry size".into(),
            ));
        }
        output.sync_all()?;
    }
    import_closed_profile(scratch.path(), destination)
}

pub fn export_closed_profile(source: &Path, destination: &Path) -> CoreResult<()> {
    let parent = destination
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let scratch = tempfile::tempdir_in(parent)?;
    let db = source.join("History.db");
    if db.try_exists()? {
        HistoryStore::copy_legacy_db(&db, &scratch.path().join("History.db"))?;
    }
    for name in [
        "ApplicationConfig.json",
        "HotkeysConfig.json",
        "History.json",
    ] {
        copy_closed_legacy_file(&source.join(name), &scratch.path().join(name), false)?;
    }
    let mut archive = tempfile::NamedTempFile::new_in(parent)?;
    let mut zip = ZipWriter::new(archive.as_file_mut());
    let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
    let mut files = 0;
    for name in &BACKUP_ENTRIES[..4] {
        let path = scratch.path().join(name);
        if path.try_exists()? {
            zip.start_file(*name, options).map_err(backup_error)?;
            copy(&mut File::open(path)?, &mut zip)?;
            files += 1;
        }
    }
    if files == 0 {
        return Err(CoreError::InvalidConfig(
            "The Rust profile contains no files to export".into(),
        ));
    }
    zip.finish().map_err(backup_error)?.sync_all()?;
    archive
        .persist_noclobber(destination)
        .map_err(|err| err.error)?;
    Ok(())
}

fn backup_error(error: zip::result::ZipError) -> CoreError {
    CoreError::InvalidConfig(format!("Stohs backup: {error}"))
}

fn hash_file(path: &Path) -> CoreResult<String> {
    let mut file = File::open(path)?;
    let mut digest = Sha256::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let count = file.read(&mut buffer)?;
        if count == 0 {
            break;
        }
        digest.update(&buffer[..count]);
    }
    Ok(digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect())
}
