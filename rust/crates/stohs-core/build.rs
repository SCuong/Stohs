//! Build the licensed, shared Stohs translations into the Rust application.
use std::env;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let manifest = env::var("CARGO_MANIFEST_DIR")?;
    let resources = PathBuf::from(manifest).join("../../assets/localization");
    let output = PathBuf::from(env::var("OUT_DIR")?).join("stohs_translations.rs");
    println!("cargo:rerun-if-changed={}", resources.display());
    let mut paths = fs::read_dir(&resources)?.collect::<io::Result<Vec<_>>>()?;
    paths.sort_unstable_by_key(|entry| entry.file_name());

    let mut catalog = String::from("static TRANSLATIONS: &[(&str, &[(&str, &str)])] = &[\n");
    for entry in paths {
        let name = entry.file_name();
        let Some(locale) = name
            .to_str()
            .and_then(|name| name.strip_prefix("Strings."))
            .and_then(|name| name.strip_suffix(".resx"))
        else {
            continue;
        };
        let xml = fs::read_to_string(entry.path())?;
        let doc = roxmltree::Document::parse(&xml)?;
        writeln!(catalog, "    ({locale:?}, &[")?;
        let mut strings = doc
            .root_element()
            .children()
            .filter(|node| node.has_tag_name("data"))
            .filter_map(|node| {
                let name = node.attribute("name")?;
                let value = node
                    .children()
                    .find(|child| child.has_tag_name("value"))?
                    .text()?;
                (used_key(name) && !value.trim().is_empty()).then_some((name, value))
            })
            .collect::<Vec<_>>();
        strings.sort_unstable_by_key(|&(name, _)| name);
        for (name, value) in strings {
            writeln!(catalog, "        ({name:?}, {value:?}),")?;
        }
        writeln!(catalog, "    ]),")?;
    }
    catalog.push_str("];\n");
    fs::write(output, catalog)?;
    Ok(())
}

fn used_key(key: &str) -> bool {
    key.starts_with("MainMenuBuilder_")
        || key.starts_with("HotkeySettingsWindow_")
        || key.starts_with("StohsUi_")
        || matches!(
            key,
            "ApplicationSettingsForm_cbStartWithWindows_Text"
                | "ApplicationSettingsWindow_Advanced"
                | "ApplicationSettingsWindow_AutomaticallyCleanupOldLogFiles"
                | "ApplicationSettingsWindow_Dark"
                | "ApplicationSettingsWindow_FollowSystemTheme"
                | "ApplicationSettingsWindow_MinimizeToTrayOnStart"
                | "ApplicationSettingsWindow_General"
                | "ApplicationSettingsWindow_LanguageLabel"
                | "ApplicationSettingsWindow_Paths"
                | "ApplicationSettingsWindow_RememberMainWindowPosition"
                | "ApplicationSettingsWindow_RememberMainWindowSize"
                | "ApplicationSettingsWindow_Save"
                | "ApplicationSettingsWindow_SaveTasksToHistory"
                | "ApplicationSettingsWindow_ShowTrayIcon"
                | "ApplicationSettingsWindow_UseCustomScreenshotsFolder"
                | "FileExistWindow_Overwrite"
                | "FileExistWindow_UseUniqueName"
                | "MainWindow_StohsHotkeys"
                | "TaskSettingsWindow_Capture"
                | "TaskSettingsWindow_CaptureClientAreaForWindowCaptures"
                | "TaskSettingsWindow_CaptureWindowWithShadow"
                | "TaskSettingsWindow_FileNaming"
                | "TaskSettingsWindow_General"
                | "TaskSettingsWindow_IfFileExists"
                | "TaskSettingsWindow_Image"
                | "TaskSettingsWindow_ImageEditor"
                | "TaskSettingsWindow_ScreenColorPicker"
                | "TaskSettingsWindow_Format"
                | "TaskSettingsWindow_FormatCtrlPlusClick"
                | "TaskSettingsWindow_InfoText"
                | "TaskSettingsWindow_ShowMagnifier"
                | "TaskSettingsWindow_NativeRecorderSystemAudio"
                | "TaskSettingsWindow_NativeRecorderSystemAudioDevice"
                | "TaskSettingsWindow_NativeRecorderDefaultSystemAudioDevice"
                | "TaskSettingsWindow_NativeRecorderUnavailableSystemAudioDevice"
                | "TaskSettingsWindow_NativeRecorderMicrophone"
                | "TaskSettingsWindow_NativeRecorderMicrophoneDevice"
                | "TaskSettingsWindow_NativeRecorderDefaultMicrophone"
                | "TaskSettingsWindow_NativeRecorderUnavailableMicrophone"
                | "TaskSettingsWindow_ImageEffects"
                | "TaskSettingsWindow_ImageFormat"
                | "TaskSettingsWindow_OnlyApplyEffectsToRegionCapture"
                | "TaskSettingsWindow_PlaySoundAfterCaptureIsMade"
                | "TaskSettingsWindow_Preview"
                | "TaskSettingsWindow_RegionCapture"
                | "TaskSettingsWindow_ScreenshotDelaySeconds"
                | "TaskSettingsWindow_ShowCursorInRecording"
                | "TaskSettingsWindow_ShowCursorInScreenshots"
                | "TaskSettingsWindow_ShowToastNotificationAfterTaskIsCompleted"
                | "TaskSettingsWindow_UseRandomImageEffect"
        )
}
