//! UI action messages, session capture card models, and active dialog routing.

use std::path::{Path, PathBuf};

use stohs_core::{
    config::{HotkeyType, InputKey},
    image_io::RgbaImage,
};

/// Commands emitted by `stohs-ui` views to be executed by the Windows host (`stohs-app`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UiCommand {
    CaptureRegion,
    CaptureWindow {
        hwnd: isize,
    },
    RefreshCaptureTargets,
    RefreshRecordingDevices,
    CaptureMonitor {
        monitor_index: Option<usize>,
    },
    StartScreenRecording,
    StartScreenRecordingGif,
    ScrollingCapture,
    OpenImageEditorEmpty,
    OpenImageEditorClipboard,
    OpenImageEditorFile(PathBuf),
    OpenPhotoEditor,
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
    HistoryFile {
        id: i64,
        action: HistoryFileAction,
    },
    DeleteHistoryItem(i64),
    ToggleFavoriteHistoryItem(i64),
    CombineCaptures {
        files: Vec<PathBuf>,
        horizontal: bool,
    },
    RemoveSessionCard(u64),
    ClearSessionCards,
    SaveConfigs,
    SetAutostart(bool),
    SetTrayVisible(bool),
    ToggleHotkeys,
    ResetHotkeys,
    ReRegisterHotkeys,
    BindHotkey {
        index: usize,
        key: InputKey,
        win: bool,
    },
    UpdateTheme,
    RefreshHistory,
    ExitApp,
}

impl UiCommand {
    pub fn capture_job(&self) -> Option<(HotkeyType, Option<isize>, Option<usize>)> {
        match *self {
            Self::CaptureRegion => Some((HotkeyType::RectangleRegion, None, None)),
            Self::CaptureWindow { hwnd } => Some((HotkeyType::CustomWindow, Some(hwnd), None)),
            Self::CaptureMonitor { monitor_index } => {
                Some((HotkeyType::ActiveMonitor, None, monitor_index))
            }
            Self::StartScreenRecording => Some((HotkeyType::ScreenRecorder, None, None)),
            Self::StartScreenRecordingGif => Some((HotkeyType::ScreenRecorderGIF, None, None)),
            Self::ScrollingCapture => Some((HotkeyType::ScrollingCapture, None, None)),
            Self::OpenScreenColorPicker => Some((HotkeyType::ScreenColorPicker, None, None)),
            Self::OpenPhotoEditor => Some((HotkeyType::PhotoEditor, None, None)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryFileAction {
    Open,
    OpenFolder,
    Edit,
    CopyImage,
}

pub(crate) fn is_video_capture(path: &Path) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("mp4"))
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
    pub process_name: String,
}

/// Available monitors surfaced in the Capture -> Monitor flyout menu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorMenuItem {
    pub index: usize,
    pub bounds: [i32; 4],
    pub primary: bool,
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
