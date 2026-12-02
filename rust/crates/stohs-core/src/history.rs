//! SQLite capture history store compatible with Stohs's `History.db` schema.

use std::collections::BTreeMap;
#[cfg(feature = "sqlite")]
use std::path::Path;

use serde::{Deserialize, Serialize};

#[cfg(feature = "sqlite")]
use rusqlite::{Connection, params};

use crate::CoreResult;

/// A single capture history entry (`Stohs.HistoryLib.HistoryItem`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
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

    pub fn insert(&mut self, item: &mut HistoryItem) -> CoreResult<i64> {
        let tags_json = if item.tags.is_empty() {
            None
        } else {
            Some(serde_json::to_string(&item.tags)?)
        };
        self.conn.execute(
            "INSERT INTO History (FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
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
            ],
        )?;
        let id = self.conn.last_insert_rowid();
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

    pub fn search(
        &self,
        query: &str,
        favorites_only: bool,
        limit: usize,
    ) -> CoreResult<Vec<HistoryItem>> {
        let pattern = format!("%{query}%");
        let sql = if favorites_only {
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags
             FROM History
             WHERE (FileName LIKE ?1 OR FilePath LIKE ?1 OR IFNULL(Tags, '') LIKE ?1)
               AND IFNULL(Tags, '') LIKE '%\"Favorite\"%'
             ORDER BY Id DESC LIMIT ?2"
        } else {
            "SELECT Id, FileName, FilePath, DateTime, Type, Host, URL, ThumbnailURL, DeletionURL, ShortenedURL, Tags
             FROM History
             WHERE (FileName LIKE ?1 OR FilePath LIKE ?1 OR IFNULL(Tags, '') LIKE ?1)
             ORDER BY Id DESC LIMIT ?2"
        };
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params![pattern, limit as i64], map_row)?;
        let mut items = Vec::new();
        for row in rows {
            items.push(row?);
        }
        Ok(items)
    }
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
