//! Buffered file logger writing `Stohs-Log-YYYY-MM.txt` with explicit lifecycle helpers.

use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::Local;

use crate::CoreResult;

/// Thread-safe buffered diagnostic logger compatible with Stohs regression log checks.
pub struct FileLogger {
    path: PathBuf,
    writer: Mutex<BufWriter<File>>,
}

impl FileLogger {
    pub fn open(path: impl AsRef<Path>) -> CoreResult<Self> {
        let path = path.as_ref().to_path_buf();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)?;
        }
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        Ok(Self {
            path,
            writer: Mutex::new(BufWriter::with_capacity(8192, file)),
        })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn write_line(&self, message: &str) {
        let ts = Local::now().format("%Y-%m-%d %H:%M:%S%.3f");
        if let Ok(mut guard) = self.writer.lock() {
            let _ = writeln!(guard, "{ts} - {message}");
        }
    }

    pub fn write_line_immediate(&self, message: &str) {
        self.write_line(message);
        self.flush();
    }

    pub fn log_hotkey_registered(&self, hotkey: &str, description: &str, job: &str) {
        self.write_line(&format!(
            "Hotkey registered: Hotkey: {hotkey}, Description: {description}, Job: {job}"
        ));
    }

    pub fn log_hotkey_failed(&self, hotkey: &str, description: &str, job: &str) {
        self.write_line_immediate(&format!(
            "Hotkey register failed: Hotkey: {hotkey}, Description: {description}, Job: {job}"
        ));
    }

    pub fn log_region_reuse(&self, reused: bool) {
        if reused {
            self.write_line("RegionCaptureWindow reused");
        } else {
            self.write_line("RegionCaptureWindow created");
        }
    }

    pub fn log_region_idle_trim(&self) {
        self.write_line_immediate("RegionCaptureWindow idle trim");
    }

    pub fn flush(&self) {
        if let Ok(mut guard) = self.writer.lock() {
            let _ = guard.flush();
        }
    }

    pub fn prune_old_logs(&self, keep_count: u32) -> std::io::Result<()> {
        let Some(directory) = self.path.parent() else {
            return Ok(());
        };
        let metadata = std::fs::symlink_metadata(directory)?;
        if metadata.file_type().is_symlink() {
            return Ok(());
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt;
            const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
            if metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Ok(());
            }
        }
        let mut old = Vec::new();
        for entry in std::fs::read_dir(directory)? {
            let entry = entry?;
            let name = entry.file_name();
            if entry.path() != self.path && entry.file_type()?.is_file() && is_monthly_log(&name) {
                old.push((entry.metadata()?.modified().ok(), entry.path()));
            }
        }
        old.sort_unstable_by(|a, b| b.cmp(a));
        for (_, path) in old.into_iter().skip(keep_count.saturating_sub(1) as usize) {
            std::fs::remove_file(path)?;
        }
        Ok(())
    }
}

fn is_monthly_log(file_name: &std::ffi::OsStr) -> bool {
    file_name
        .to_str()
        .and_then(|name| name.strip_prefix("Stohs-Log-"))
        .and_then(|name| name.strip_suffix(".txt"))
        .is_some_and(|month| {
            month.len() == 7
                && chrono::NaiveDate::parse_from_str(&format!("{month}-01"), "%Y-%m-%d").is_ok()
        })
}

impl Drop for FileLogger {
    fn drop(&mut self) {
        self.flush();
    }
}
