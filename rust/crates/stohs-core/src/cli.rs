//! Command-line argument parsing matching Stohs's Windows CLI contract.

use crate::config::HotkeyType;

/// Parsed startup options and dispatch commands from argv.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CliOptions {
    pub portable: bool,
    pub sandbox: bool,
    pub silent: bool,
    pub multi_instance: bool,
    pub no_hotkeys: bool,
    pub auto_close: bool,
    pub uninstall: bool,
    pub profile_commands: Vec<ProfileCommand>,
    pub commands: Vec<CliCommand>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProfileCommand {
    ImportLegacy,
    ImportBackup(Option<String>),
    ExportBackup(Option<String>),
}

/// Actionable commands routed either at startup or over the single-instance pipe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliCommand {
    ActivateMainWindow,
    ExitStohs,
    TriggerJob {
        job: HotkeyType,
        file_path: Option<String>,
    },
    OpenImageEditor {
        file_path: Option<String>,
    },
    RunTask {
        name: String,
    },
    RunWorkflow {
        name: String,
    },
}

impl CliOptions {
    /// Parse raw command-line arguments (excluding `argv[0]`).
    ///
    /// Supports `-flag`, `--flag`, and `/flag` case-insensitively to stay compatible
    /// with existing Stohs PowerShell automation harnesses and shortcuts.
    pub fn parse<I, S>(args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
        let mut opts = Self::default();
        let mut i = 0usize;

        while i < items.len() {
            let raw = items[i].trim();
            if raw.is_empty() {
                i += 1;
                continue;
            }

            let Some(flag) = strip_flag_prefix(raw) else {
                // Bare file path passed to Stohs (e.g. "Open with Stohs" / drag-on-exe)
                opts.commands.push(CliCommand::OpenImageEditor {
                    file_path: Some(raw.to_string()),
                });
                i += 1;
                continue;
            };

            let lower = flag.to_ascii_lowercase();
            match lower.as_str() {
                "portable" | "p" => opts.portable = true,
                "sandbox" => opts.sandbox = true,
                "silent" | "s" => opts.silent = true,
                "multi" | "m" => opts.multi_instance = true,
                "nohotkeys" => opts.no_hotkeys = true,
                "autoclose" => opts.auto_close = true,
                "uninstall" => opts.uninstall = true,
                "importlegacyprofile" => opts.profile_commands.push(ProfileCommand::ImportLegacy),
                "importbackup" => opts
                    .profile_commands
                    .push(ProfileCommand::ImportBackup(take_value(&items, &mut i))),
                "exportbackup" => opts
                    .profile_commands
                    .push(ProfileCommand::ExportBackup(take_value(&items, &mut i))),
                "exitstohs" => opts.commands.push(CliCommand::ExitStohs),
                "task" | "workflow" => {
                    let next = take_value(&items, &mut i);
                    if let Some(name) = next {
                        if lower == "task" {
                            opts.commands.push(CliCommand::RunTask { name });
                        } else {
                            opts.commands.push(CliCommand::RunWorkflow { name });
                        }
                    }
                }
                "imageeditor" => {
                    let file_path = take_optional_path(&items, &mut i);
                    opts.commands
                        .push(CliCommand::OpenImageEditor { file_path });
                }
                _ => {
                    if let Some(job) = HotkeyType::from_cli_flag(flag) {
                        let file_path = take_optional_path(&items, &mut i);
                        opts.commands
                            .push(CliCommand::TriggerJob { job, file_path });
                    }
                }
            }

            i += 1;
        }

        opts
    }
}

fn strip_flag_prefix(arg: &str) -> Option<&str> {
    if let Some(rest) = arg.strip_prefix("--") {
        Some(rest)
    } else if let Some(rest) = arg.strip_prefix('-') {
        Some(rest)
    } else if let Some(rest) = arg.strip_prefix('/') {
        Some(rest)
    } else {
        None
    }
}

fn take_value(items: &[String], idx: &mut usize) -> Option<String> {
    let next_idx = *idx + 1;
    if next_idx < items.len() {
        let candidate = items[next_idx].trim();
        if !candidate.is_empty() && strip_flag_prefix(candidate).is_none() {
            *idx = next_idx;
            return Some(candidate.to_string());
        }
    }
    None
}

fn take_optional_path(items: &[String], idx: &mut usize) -> Option<String> {
    take_value(items, idx)
}
