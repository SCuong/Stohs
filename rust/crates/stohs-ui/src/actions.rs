//! UI action messages, session capture card models, and active dialog routing.

use std::path::PathBuf;

use stohs_core::image_io::RgbaImage;

/// Commands emitted by `stohs-ui` views to be executed by the Windows host (`stohs-app`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    CaptureRegion,
    CaptureWindow { hwnd: Option<isize> },
    CaptureMonitor { monitor_index: Option<usize> },
    StartScreenRecording,
    StartScreenRecordingGif,
    ScrollingCapture,
    OpenImageEditorEmpty,
    OpenImageEditorFile(PathBuf),
    OpenScreenColorPicker,
    OpenColorPickerDialog,
    PinFromClipboard,
    PinFile(PathBuf),
    OpenScreenshotsFolder,
    OpenFile(PathBuf),
    OpenFolderForFile(PathBuf),
    CopyImageFromFile(PathBuf),
    CopyFileToClipboard(PathBuf),
    CopyText(String),
    HistoryFile { id: i64, action: HistoryFileAction },
    DeleteHistoryItem(i64),
    ToggleFavoriteHistoryItem(i64),
    RemoveSessionCard(u64),
    ClearSessionCards,
    SaveConfigs,
    SetAutostart(bool),
    ToggleHotkeys,
    ResetHotkeys,
    ReRegisterHotkeys,
    UpdateTheme { dark: bool },
    RefreshHistory,
    ExitApp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFileAction {
    Open,
    OpenFolder,
    Edit,
    CopyImage,
}

/// Recent capture card shown in the Main Window thumbnail grid.
#[derive(Debug, Clone)]
pub struct RecentCaptureCard {
    pub card_id: u64,
    pub history_id: Option<i64>,
    pub file_name: String,
    pub file_path: Option<PathBuf>,
    pub width: u32,
    pub height: u32,
    pub timestamp: String,
    pub thumbnail: Option<RgbaImage>,
}

/// Available native windows surfaced in the Capture -> Window flyout menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowMenuItem {
    pub hwnd: isize,
    pub title: String,
}

/// Available monitors surfaced in the Capture -> Monitor flyout menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMenuItem {
    pub index: usize,
    pub label: String,
}

/// Sub-panels / dialogs open inside the Main Window host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MainWindowDialog {
    #[default]
    None,
    History,
    ApplicationSettings,
    TaskSettings,
    HotkeySettings,
    ColorPicker,
    About,
}
