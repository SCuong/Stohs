//! Personal folder and configuration path resolution matching Stohs's 6-level priority.

use std::path::{Path, PathBuf};

use chrono::{DateTime, Local};

/// How the active personal directory was chosen (logged at startup for diagnostics).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DetectionMethod {
    Sandbox,
    PortableCliFlag,
    PortableMarkerFile,
    RegistryOverride,
    PersonalPathConfigFile,
    DefaultDocuments,
}

impl DetectionMethod {
    pub fn description(self) -> &'static str {
        match self {
            Self::Sandbox => "Sandbox CLI flag",
            Self::PortableCliFlag => "Portable CLI flag",
            Self::PortableMarkerFile => "Portable marker file",
            Self::RegistryOverride => "Registry",
            Self::PersonalPathConfigFile => "PersonalPath.cfg",
            Self::DefaultDocuments => "Default Documents folder",
        }
    }
}

/// Inputs required to deterministically resolve Stohs's data directories without global state.
#[derive(Debug, Clone)]
pub struct PathResolutionInput {
    pub exe_dir: PathBuf,
    pub documents_dir: PathBuf,
    pub sandbox_flag: bool,
    pub portable_flag: bool,
    pub registry_personal_path: Option<String>,
}

/// Resolved directories and files for a running Stohs instance.
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub personal_folder: PathBuf,
    pub portable: bool,
    pub sandbox: bool,
    pub detection_method: DetectionMethod,
}

impl AppPaths {
    pub const PERSONAL_PATH_CFG: &'static str = "PersonalPath.cfg";
    pub const PORTABLE_MARKER: &'static str = "Portable";

    /// Resolve the personal folder in strict Stohs priority order:
    /// 1. `-sandbox`
    /// 2. `-portable` / `-p` CLI flag
    /// 3. `<exe_dir>/Portable` marker file
    /// 4. Registry `PersonalPath` override
    /// 5. `PersonalPath.cfg` (next to exe, then in default `Documents/Stohs/PersonalPath.cfg`)
    /// 6. `<documents_dir>/Stohs`
    pub fn resolve(input: &PathResolutionInput) -> Self {
        let default_personal = input.documents_dir.join("Stohs");
        let portable_personal = input.exe_dir.join("Stohs");

        if input.sandbox_flag {
            return Self {
                personal_folder: default_personal,
                portable: false,
                sandbox: true,
                detection_method: DetectionMethod::Sandbox,
            };
        }

        if input.portable_flag {
            return Self {
                personal_folder: portable_personal,
                portable: true,
                sandbox: false,
                detection_method: DetectionMethod::PortableCliFlag,
            };
        }

        if input.exe_dir.join(Self::PORTABLE_MARKER).is_file() {
            return Self {
                personal_folder: portable_personal,
                portable: true,
                sandbox: false,
                detection_method: DetectionMethod::PortableMarkerFile,
            };
        }

        if let Some(reg_path) = input
            .registry_personal_path
            .as_deref()
            .map(|s| s.trim_start_matches('\u{feff}').trim())
            .filter(|s| !s.is_empty())
        {
            return Self {
                personal_folder: resolve_relative(&input.exe_dir, reg_path),
                portable: false,
                sandbox: false,
                detection_method: DetectionMethod::RegistryOverride,
            };
        }

        let exe_cfg = input.exe_dir.join(Self::PERSONAL_PATH_CFG);
        let default_cfg = default_personal.join(Self::PERSONAL_PATH_CFG);
        for cfg in [exe_cfg, default_cfg] {
            if let Ok(contents) = std::fs::read_to_string(&cfg) {
                let trimmed = contents.trim_start_matches('\u{feff}').trim();
                if !trimmed.is_empty() {
                    return Self {
                        personal_folder: resolve_relative(&input.exe_dir, trimmed),
                        portable: false,
                        sandbox: false,
                        detection_method: DetectionMethod::PersonalPathConfigFile,
                    };
                }
            }
        }

        Self {
            personal_folder: default_personal,
            portable: false,
            sandbox: false,
            detection_method: DetectionMethod::DefaultDocuments,
        }
    }

    pub fn application_config_path(&self) -> PathBuf {
        self.personal_folder.join("ApplicationConfig.json")
    }

    pub fn hotkeys_config_path(&self) -> PathBuf {
        self.personal_folder.join("HotkeysConfig.json")
    }

    pub fn history_db_path(&self) -> PathBuf {
        self.personal_folder.join("History.db")
    }

    pub fn backup_dir(&self) -> PathBuf {
        self.personal_folder.join("Backup")
    }

    pub fn logs_dir(&self) -> PathBuf {
        self.personal_folder.join("Logs")
    }

    pub fn log_file_path(&self, now: DateTime<Local>) -> PathBuf {
        self.logs_dir()
            .join(format!("Stohs-Log-{}.txt", now.format("%Y-%m")))
    }

    pub fn default_screenshots_root(&self) -> PathBuf {
        self.personal_folder.join("Screenshots")
    }

    /// Create standard personal subfolders when not running in sandbox mode.
    pub fn ensure_directories(&self) -> std::io::Result<()> {
        if self.sandbox {
            return Ok(());
        }
        std::fs::create_dir_all(&self.personal_folder)?;
        std::fs::create_dir_all(self.backup_dir())?;
        std::fs::create_dir_all(self.logs_dir())?;
        std::fs::create_dir_all(self.default_screenshots_root())?;
        Ok(())
    }
}

fn resolve_relative(base: &Path, raw: &str) -> PathBuf {
    let candidate = Path::new(raw);
    if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        base.join(candidate)
    }
}
