//! Cross-platform `egui 0.38.0` UI library for Stohs.
//!
//! Keeps all UI state and presentation pure and Win32-free so every screen and workflow
//! is verified deterministically via `egui_kittest` on Linux and rendered natively via D3D11 on Windows.

pub mod about;
pub mod actions;
pub mod after_capture;
pub mod editor_window;
pub mod history_window;
pub mod hotkeys_window;
pub mod icons;
pub mod main_window;
pub mod settings;
pub mod theme;

use stohs_core::config::{AfterCaptureTasks, HotkeyType, SupportedLanguage};
use stohs_core::i18n::translate;

pub use actions::{
    MainWindowDialog, MonitorMenuItem, RecentCaptureCard, UiCommand, WindowMenuItem,
};
pub use after_capture::{AfterCaptureOutcome, AfterCaptureView};
pub use editor_window::{EditorAction, EditorView, editor_tool_label};
pub use main_window::MainWindowView;
pub use theme::{
    ThemeTokens, apply_stohs_theme, primary_button, rgba_to_color_image, section_card_frame,
};

/// Human-readable label matching C# `AfterCaptureTasks` localization strings.
pub fn after_capture_task_label(task: AfterCaptureTasks) -> &'static str {
    if task == AfterCaptureTasks::BEAUTIFY_IMAGE {
        "Beautify image"
    } else if task == AfterCaptureTasks::ADD_IMAGE_EFFECTS {
        "Add image effects"
    } else if task == AfterCaptureTasks::ANNOTATE_IMAGE {
        "Annotate image"
    } else if task == AfterCaptureTasks::OPEN_IN_PHOTO_EDITOR {
        "Open in photo editor"
    } else if task == AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD {
        "Copy image to clipboard"
    } else if task == AfterCaptureTasks::PIN_TO_SCREEN {
        "Pin to screen"
    } else if task == AfterCaptureTasks::SEND_IMAGE_TO_PRINTER {
        "Print image"
    } else if task == AfterCaptureTasks::SAVE_IMAGE_TO_FILE {
        "Save image to file"
    } else if task == AfterCaptureTasks::SAVE_IMAGE_TO_FILE_DIALOG {
        "Save image to file as..."
    } else if task == AfterCaptureTasks::SAVE_THUMBNAIL_TO_FILE {
        "Save thumbnail image to file"
    } else if task == AfterCaptureTasks::PERFORM_ACTIONS {
        "Perform actions"
    } else if task == AfterCaptureTasks::COPY_FILE_TO_CLIPBOARD {
        "Copy file to clipboard"
    } else if task == AfterCaptureTasks::COPY_FILE_PATH_TO_CLIPBOARD {
        "Copy file path to clipboard"
    } else if task == AfterCaptureTasks::SHOW_IN_EXPLORER {
        "Show file in explorer"
    } else if task == AfterCaptureTasks::SHOW_AFTER_CAPTURE_WINDOW {
        "Show after capture window"
    } else {
        "Task"
    }
}

pub fn localized_after_capture_task_label(
    language: SupportedLanguage,
    task: AfterCaptureTasks,
) -> &'static str {
    let resource = match task {
        AfterCaptureTasks::SAVE_IMAGE_TO_FILE => "HotkeySettingsWindow_SaveImage",
        AfterCaptureTasks::SAVE_IMAGE_TO_FILE_DIALOG => "HotkeySettingsWindow_SaveImageAs",
        AfterCaptureTasks::SAVE_THUMBNAIL_TO_FILE => "HotkeySettingsWindow_SaveThumbnail",
        AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD => "HotkeySettingsWindow_CopyImage",
        AfterCaptureTasks::COPY_FILE_TO_CLIPBOARD => "HotkeySettingsWindow_CopyFile",
        AfterCaptureTasks::COPY_FILE_PATH_TO_CLIPBOARD => "HotkeySettingsWindow_CopyPath",
        AfterCaptureTasks::ANNOTATE_IMAGE => "HotkeySettingsWindow_Annotate",
        AfterCaptureTasks::OPEN_IN_PHOTO_EDITOR => "HotkeySettingsWindow_OpenPhotoEditor",
        AfterCaptureTasks::ADD_IMAGE_EFFECTS => "MainMenuBuilder_ImageEffects",
        AfterCaptureTasks::BEAUTIFY_IMAGE => "HotkeySettingsWindow_Beautify",
        AfterCaptureTasks::PIN_TO_SCREEN => "StohsUi_PinToScreen",
        AfterCaptureTasks::PERFORM_ACTIONS => "StohsUi_PerformActions",
        AfterCaptureTasks::SHOW_IN_EXPLORER => "StohsUi_ShowInExplorer",
        _ => return after_capture_task_label(task),
    };
    translate(language, resource, after_capture_task_label(task))
}

/// Human-readable label matching C# `HotkeyTypeHelper.AllowedHotkeyTypes` strings.
pub fn hotkey_type_label(job: HotkeyType) -> &'static str {
    match job {
        HotkeyType::None => "None",
        HotkeyType::RectangleRegion => "Capture region",
        HotkeyType::ScrollingCapture => "Scrolling capture",
        HotkeyType::ScreenRecorder => "Screen recording",
        HotkeyType::ScreenRecorderGIF => "Screen recording (GIF)",
        HotkeyType::ImageEditor => "Image editor",
        HotkeyType::PhotoEditor => "Photo editor",
        HotkeyType::OpenMainWindow => "Open main window",
        HotkeyType::DisableHotkeys => "Disable hotkeys",
        HotkeyType::PrintScreen => "Fullscreen",
        HotkeyType::ActiveWindow => "Active window",
        HotkeyType::ActiveMonitor => "Active monitor",
        HotkeyType::ScreenColorPicker => "Screen color picker",
        HotkeyType::OpenScreenshotsFolder => "Open screenshots folder",
        _ => "Action",
    }
}
