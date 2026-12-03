//! SQLite capture history store compatible with Stohs's `History.db` schema.

use std::collections::BTreeMap;
#[cfg(feature = "sqlite")]
use std::path::Path;

use serde::{Deserialize, Serialize};

#[cfg(feature = "sqlite")]
use rusqlite::{
    Connection, OpenFlags, OptionalExtension,
    backup::{Backup, StepResult},
    params,
};

use crate::CoreResult;

/// A single capture history entry (`Stohs.HistoryLib.HistoryItem`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
pub struct HistoryItem {
    #[serde(skip)]
    pub id: i64,
    pub file_name: String,
    pub file_path: String,
    pub date_time: String,
    #[serde(rename = "Type")]
    pub item_type: String,
    pub host: String,
    #[serde(rename = "URL")]
    pub url: String,
    #[serde(rename = "ThumbnailURL")]
    pub thumbnail_url: String,
    #[serde(rename = "DeletionURL")]
    pub deletion_url: String,
    #[serde(rename = "ShortenedURL")]
    pub shortened_url: String,
    pub tags: BTreeMap<String, Option<String>>,
}

impl HistoryItem {
    pub fn new_image(
        file_name: impl Into<String>,
        file_path: impl Into<String>,
        date_time: impl Into<String>,
    ) -> Self {
        Self {
            id: 0,
            file_name: file_name.into(),
            file_path: file_path.into(),
            date_time: date_time.into(),
            item_type: "Image".to_string(),
            host: String::new(),
            url: String::new(),
            thumbnail_url: String::new(),
            deletion_url: String::new(),
            shortened_url: String::new(),
            tags: BTreeMap::new(),
        }
    }

    pub fn is_favorite(&self) -> bool {
        self.tags.contains_key("Favorite")
    }

    pub fn set_favorite(&mut self, fav: bool) {
        if fav {
            self.tags.insert("Favorite".to_string(), None);
        } else {
            self.tags.remove("Favorite");
        }
    }

    pub fn window_title(&self) -> Option<&str> {
        self.tags.get("WindowTitle").and_then(|v| v.as_deref())
    }

    pub fn process_name(&self) -> Option<&str> {
        self.tags.get("ProcessName").and_then(|v| v.as_deref())
    }
}

#[cfg(feature = "sqlite")]
pub struct HistoryStore {
    conn: Connection,
}

#[cfg(feature = "sqlite")]
impl HistoryStore {
    pub fn open(path: &Path) -> CoreResult<Self> {
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "busy_timeout", 5000)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS History (
                Id INTEGER PRIMARY KEY AUTOINCREMENT,
                FileName TEXT,
                FilePath TEXT,
                DateTime TEXT,
                Type TEXT,
                Host TEXT,
                URL TEXT,
                ThumbnailURL TEXT,
                DeletionURL TEXT,
                ShortenedURL TEXT,
                Tags TEXT
            );",
        )?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> CoreResult<Self> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS History (
                Id INTEGER PRIMARY KEY AUTOINCREMENT,
                FileName TEXT,
                FilePath TEXT,
                DateTime TEXT,
                Type TEXT,
                Host TEXT,
                URL TEXT,
                ThumbnailURL TEXT,
                DeletionURL TEXT,
                ShortenedURL TEXT,
                Tags TEXT
            );",
        )?;
        Ok(Self { conn })
    }

    pub fn snapshot_to(&self, destination: &Path) -> CoreResult<()> {
        snapshot_connection(&self.conn, destination)
    }

    /// Read a staged legacy database and keep its complete schema, IDs and SQLite sequence.
    pub fn copy_legacy_db(source: &Path, destination: &Path) -> CoreResult<()> {
        let scratch = tempfile::tempdir_in(destination.parent().unwrap_or(Path::new(".")))?;
        let copy_path = scratch.path().join("History.db");
        let _database = copy_closed_legacy_file(source, &copy_path, true)?;
        for suffix in ["-wal", "-journal"] {
            let mut sidecar = source.as_os_str().to_os_string();
            sidecar.push(suffix);
            let source_file = std::path::PathBuf::from(sidecar);
            let target = scratch.path().join(format!("History.db{suffix}"));
            copy_closed_legacy_file(&source_file, &target, false)?;
        }
        let conn = Connection::open_with_flags(&copy_path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        validate_legacy_schema(&conn)?;
        snapshot_connection(&conn, destination)
    }

    /// Read the comma-delimited C# History.json, with or without surrounding array brackets.
    pub fn import_legacy_json(&mut self, bytes: &[u8]) -> CoreResult<usize> {
        let text = std::str::from_utf8(bytes)
            .map_err(|err| crate::CoreError::InvalidConfig(err.to_string()))?;
        let text = text.trim_start_matches('﻿').trim();
        let records: Vec<serde_json::Map<String, serde_json::Value>> = if text.starts_with('[') {
            serde_json::from_str(text)?
        } else {
            serde_json::from_str(&format!("[{text}]"))?
        };

        let tx = self.conn.transaction()?;
        let count = records.len();
        for mut value in records {
            let source_id = value
                .remove("Id")
                .and_then(|id| id.as_i64())
                .filter(|&id| id > 0);
            value.retain(|_, value| !value.is_null());
            let item = serde_json::from_value(serde_json::Value::Object(value))?;
            insert_into(&tx, &item, source_id)?;
        }
        tx.commit()?;
        Ok(count)
    }

    pub fn insert(&mut self, item: &mut HistoryItem) -> CoreResult<i64> {
        let id = insert_into(&self.conn, item, None)?;
        item.id = id;
        Ok(id)
    }

    pub fn update(&mut self, item: &HistoryItem) -> CoreResult<()> {
        let tags_json = if item.tags.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&item.tags)?)
        };
        self.conn.execute(
            "UPDATE History SET FileName=?1, FilePath=?2, DateTime=?3, Type=?4, Host=?5, URL=?6, ThumbnailURL=?7, DeletionURL=?8, ShortenedURL=?9, Tags=?10 WHERE Id=?11",
            params![
                item.file_name,
                item.file_path,
                item.date_time,
                item.item_type,
                item.host,
                item.url,
                item.thumbnail_url,
                item.deletion_url,
                item.shortened_url,
                tags_json,
                item.id,
            ],
        )?;
        Ok(())
    }

    pub fn delete(&mut self, id: i64) -> CoreResult<()> {
        self.conn
            .execute("DELETE FROM History WHERE Id = ?1", params![id])?;
        Ok(())
    }

    pub fn list_recent(&self, limit: usize) -> CoreResult<Vec<HistoryItem>> {
        let mut stmt = self.conn.prepare(
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags
             FROM History ORDER BY Id DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], map_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }

    pub fn get(&self, id: i64) -> CoreResult<Option<HistoryItem>> {
        Ok(self.conn.query_row(
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags
             FROM History WHERE Id = ?1", [id], map_row,
        ).optional()?)
    }

    pub fn toggle_favorite(&self, id: i64) -> CoreResult<()> {
        self.conn.execute(
            "UPDATE History
             SET Tags = CASE WHEN json_type(Tags, '$.Favorite') IS NULL
                        THEN json_set(COALESCE(Tags, '{}'), '$.Favorite', NULL)
                        ELSE json_remove(Tags, '$.Favorite') END
             WHERE Id = ?1",
            [id],
        )?;
        Ok(())
    }

    pub fn search(
        &self,
        query: &str,
        favorites_only: bool,
        limit: usize,
    ) -> CoreResult<Vec<HistoryItem>> {
        self.search_before(query, favorites_only, None, limit)
    }

    pub fn search_before(
        &self,
        query: &str,
        favorites_only: bool,
        before_id: Option<i64>,
        limit: usize,
    ) -> CoreResult<Vec<HistoryItem>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags
             FROM History
             WHERE Id < ?1
               AND (?2 = '' OR instr(lower(FileName), lower(?2)) > 0 OR instr(lower(FilePath), lower(?2)) > 0
                            OR instr(lower(Tags), lower(?2)) > 0)
               AND (NOT ?3 OR
                    json_type(CASE WHEN json_valid(Tags) THEN Tags END, '$.Favorite') IS NOT NULL)
             ORDER BY Id DESC LIMIT ?4"
        )?;
        let rows = stmt.query_map(
            params![
                before_id.unwrap_or(i64::MAX),
                query.trim(),
                favorites_only,
                limit as i64
            ],
            map_row,
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

#[cfg(feature = "sqlite")]
pub(crate) fn copy_closed_legacy_file(
    source: &Path,
    destination: &Path,
    required: bool,
) -> CoreResult<Option<std::fs::File>> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Deny concurrent write/delete handles while reading the base and any sidecars.
        options.share_mode(1);
    }
    let mut input = match options.open(source) {
        Ok(file) => file,
        Err(err) if !required && err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let mut output = std::fs::File::create(destination)?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(Some(input))
}

#[cfg(feature = "sqlite")]
fn validate_legacy_schema(conn: &Connection) -> CoreResult<()> {
    let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    let integrity: String = conn.query_row("PRAGMA integrity_check", [], |row| row.get(0))?;
    if version != 0 || integrity != "ok" {
        return Err(crate::CoreError::InvalidConfig(format!(
            "Unsupported or damaged History.db ({version}, {integrity})"
        )));
    }
    conn.prepare(
        "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags FROM History LIMIT 0",
    )?;
    Ok(())
}

#[cfg(feature = "sqlite")]
fn snapshot_connection(source: &Connection, destination: &Path) -> CoreResult<()> {
    let parent = destination.parent().unwrap_or(Path::new("."));
    let temp_path = tempfile::NamedTempFile::new_in(parent)?.into_temp_path();
    let mut target = Connection::open(&temp_path)?;
    {
        let backup = Backup::new(source, &mut target)?;
        if !matches!(backup.step(-1)?, StepResult::Done) {
            return Err(crate::CoreError::InvalidConfig(
                "History changed during snapshot. Retry after closing the other writer.".into(),
            ));
        }
    }
    validate_legacy_schema(&target)?;
    target.pragma_update(None, "journal_mode", "DELETE")?;
    drop(target);
    temp_path
        .persist_noclobber(destination)
        .map_err(|err| err.error)?;
    Ok(())
}

#[cfg(feature = "sqlite")]
fn insert_into(conn: &Connection, item: &HistoryItem, id: Option<i64>) -> CoreResult<i64> {
    let tags_json = if item.tags.is_empty() {
        None
    } else {
        Some(serde_json::to_string(&item.tags)?)
    };
    conn.execute(
        "INSERT INTO History (Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
        params![id, item.file_name, item.file_path, item.date_time, item.item_type, item.host,
            item.url, item.thumbnail_url, item.deletion_url, item.shortened_url, tags_json],
    )?;
    Ok(conn.last_insert_rowid())
}

#[cfg(feature = "sqlite")]
fn map_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<HistoryItem> {
    let tags_raw: Option<String> = row.get(10)?;
    let tags = tags_raw
        .and_then(|s| serde_json::from_str::<BTreeMap<String, Option<String>>>(&s).ok())
        .unwrap_or_default();

    Ok(HistoryItem {
        id: row.get(0)?,
        file_name: row.get::<_, Option<String>>(1)?.unwrap_or_default(),
        file_path: row.get::<_, Option<String>>(2)?.unwrap_or_default(),
        date_time: row.get::<_, Option<String>>(3)?.unwrap_or_default(),
        item_type: row.get::<_, Option<String>>(4)?.unwrap_or_default(),
        host: row.get::<_, Option<String>>(5)?.unwrap_or_default(),
        url: row.get::<_, Option<String>>(6)?.unwrap_or_default(),
        thumbnail_url: row.get::<_, Option<String>>(7)?.unwrap_or_default(),
        deletion_url: row.get::<_, Option<String>>(8)?.unwrap_or_default(),
        shortened_url: row.get::<_, Option<String>>(9)?.unwrap_or_default(),
        tags,
    })
}

#[cfg(not(feature = "sqlite"))]
pub struct HistoryStore;

#[cfg(not(feature = "sqlite"))]
impl HistoryStore {
    pub fn open(_path: &std::path::Path) -> CoreResult<Self> {
        Ok(Self)
    }
}
