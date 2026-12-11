//! C#-compatible configuration models, sanitization, inheritance rules, and atomic persistence.

use std::collections::BTreeMap;
use std::fmt;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::Path;

use bitflags::bitflags;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::Value;

use crate::{CoreError, CoreResult};

/// Deserialize an explicit JSON `null` as `T::default()`, matching C# Newtonsoft.Json behavior
/// where nullable reference fields (`string`, nested settings objects, lists) serialize as `null`.
fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Supported UI languages (matches `SupportedLanguage` in `Stohs/Enums.cs`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum SupportedLanguage {
    #[default]
    Automatic,
    Arabic,
    Czech,
    Danish,
    Dutch,
    English,
    French,
    German,
    Hebrew,
    Hindi,
    Hungarian,
    Indonesian,
    Italian,
    Japanese,
    Korean,
    MexicanSpanish,
    Persian,
    Polish,
    Portuguese,
    PortugueseBrazil,
    Romanian,
    Russian,
    SimplifiedChinese,
    Spanish,
    Swedish,
    Thai,
    TraditionalChinese,
    Turkish,
    Ukrainian,
    Vietnamese,
    #[serde(other)]
    Other,
}

/// Thumbnail title placement on main window cards.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThumbnailTitleLocation {
    #[default]
    Top,
    Bottom,
}

/// Action on thumbnail card click.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ThumbnailViewClickAction {
    #[default]
    Default,
    Select,
    OpenImageViewer,
    OpenFile,
    OpenFolder,
    OpenURL,
    EditImage,
}

/// Hotkey registration state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum HotkeyStatus {
    #[default]
    NotConfigured,
    Registered,
    Failed,
}

/// Output image format (`EImageFormat`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ImageFormat {
    #[default]
    #[serde(rename = "PNG")]
    Png,
    #[serde(rename = "JPEG")]
    Jpeg,
    #[serde(rename = "WEBP")]
    Webp,
    #[serde(rename = "GIF")]
    Gif,
    #[serde(rename = "BMP")]
    Bmp,
}

impl ImageFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
            Self::Gif => "gif",
            Self::Bmp => "bmp",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum PngBitDepth {
    #[default]
    Default,
    Automatic,
    Bit32,
    Bit24,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum BmpBitDepth {
    Automatic,
    Bit32,
    #[default]
    Bit24,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum FileExistAction {
    #[default]
    Ask,
    Overwrite,
    UniqueName,
    Cancel,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ContentAlignment {
    TopLeft,
    TopCenter,
    TopRight,
    MiddleLeft,
    MiddleCenter,
    MiddleRight,
    BottomLeft,
    BottomCenter,
    #[default]
    BottomRight,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ToastClickAction {
    #[default]
    OpenUrl,
    CloseNotification,
    AnnotateImage,
    CopyImageToClipboard,
    CopyFile,
    CopyFilePath,
    OpenFolder,
    OpenFile,
    PinToScreen,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RegionCaptureAction {
    #[default]
    RemoveShapeCancelCapture,
    RemoveShape,
    CancelCapture,
    SwapToolType,
    CaptureFullscreen,
    CaptureActiveMonitor,
    None,
}

/// 2D integer point accepting both C# `"X, Y"` strings and JSON objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Point2i {
    pub x: i32,
    pub y: i32,
}

impl Point2i {
    pub const ZERO: Self = Self { x: 0, y: 0 };

    pub fn is_empty(self) -> bool {
        self.x == 0 && self.y == 0
    }
}

impl Serialize for Point2i {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("{}, {}", self.x, self.y))
    }
}

impl<'de> Deserialize<'de> for Point2i {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Obj {
                #[serde(rename = "X", alias = "x", default)]
                x: i32,
                #[serde(rename = "Y", alias = "y", default)]
                y: i32,
            },
        }
        match Repr::deserialize(deserializer)? {
            Repr::Str(s) => parse_pair_i32(&s)
                .map(|(x, y)| Self { x, y })
                .ok_or_else(|| serde::de::Error::custom("invalid Point2i string")),
            Repr::Obj { x, y } => Ok(Self { x, y }),
        }
    }
}

/// 2D integer size accepting both C# `"W, H"` strings and JSON objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Size2i {
    pub width: i32,
    pub height: i32,
}

impl Size2i {
    pub fn is_empty(self) -> bool {
        self.width <= 0 || self.height <= 0
    }
}

impl Serialize for Size2i {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&format!("{}, {}", self.width, self.height))
    }
}

impl<'de> Deserialize<'de> for Size2i {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Str(String),
            Obj {
                #[serde(rename = "Width", alias = "width", default)]
                width: i32,
                #[serde(rename = "Height", alias = "height", default)]
                height: i32,
            },
        }
        match Repr::deserialize(deserializer)? {
            Repr::Str(s) => parse_pair_i32(&s)
                .map(|(width, height)| Self { width, height })
                .ok_or_else(|| serde::de::Error::custom("invalid Size2i string")),
            Repr::Obj { width, height } => Ok(Self { width, height }),
        }
    }
}

fn parse_pair_i32(raw: &str) -> Option<(i32, i32)> {
    let mut parts = raw.split(',').map(str::trim);
    let a = parts.next()?.parse::<i32>().ok()?;
    let b = parts.next()?.parse::<i32>().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((a, b))
}

/// All `HotkeyType` enum variants from `Stohs/Enums.cs`, preserving legacy names for config loading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum HotkeyType {
    #[default]
    None,
    // Upload (legacy, hidden/removed)
    FileUpload,
    FolderUpload,
    ClipboardUpload,
    ClipboardUploadWithContentViewer,
    UploadText,
    UploadURL,
    DragDropUpload,
    ShortenURL,
    StopUploads,
    // Screen capture
    PrintScreen,
    ActiveWindow,
    CustomWindow,
    ActiveMonitor,
    RectangleRegion,
    RectangleTransparent,
    CustomRegion,
    LastRegion,
    ScrollingCapture,
    AutoCapture,
    StartAutoCapture,
    StopAutoCapture,
    // Screen record
    ScreenRecorder,
    ScreenRecorderActiveWindow,
    ScreenRecorderCustomRegion,
    StartScreenRecorder,
    ScreenRecorderGIF,
    ScreenRecorderGIFActiveWindow,
    ScreenRecorderGIFCustomRegion,
    StartScreenRecorderGIF,
    StopScreenRecording,
    PauseScreenRecording,
    AbortScreenRecording,
    // Tools
    ColorPicker,
    ScreenColorPicker,
    Ruler,
    MouseHighlighter,
    PinToScreen,
    PinToScreenFromScreen,
    PinToScreenFromClipboard,
    PinToScreenFromFile,
    PinToScreenCloseAll,
    ImageEditor,
    PhotoEditor,
    ImageBeautifier,
    ImageEffects,
    ImageViewer,
    BackgroundRemover,
    ImageComparer,
    IconConverter,
    ImageCombiner,
    ImageSplitter,
    ImageResizer,
    ImageConverter,
    ImageWatermark,
    ImageThumbnailer,
    VideoConverter,
    VideoTrimmer,
    // Other
    OpenMainWindow,
    OpenScreenshotsFolder,
    DisableHotkeys,
    #[serde(other)]
    Unknown,
}

impl HotkeyType {
    /// Jobs explicitly removed in `removed-capture-features.md` (`Stohs/HotkeyTypeHelper.cs`).
    pub fn is_removed(self) -> bool {
        matches!(
            self,
            Self::PrintScreen | Self::ActiveWindow | Self::RectangleTransparent | Self::LastRegion
        )
    }

    /// Legacy upload jobs stripped from the simplified screenshot app.
    pub fn is_upload_job(self) -> bool {
        matches!(
            self,
            Self::FileUpload
                | Self::FolderUpload
                | Self::ClipboardUpload
                | Self::ClipboardUploadWithContentViewer
                | Self::UploadText
                | Self::UploadURL
                | Self::DragDropUpload
                | Self::ShortenURL
                | Self::StopUploads
        )
    }

    /// Exact 9 selectable jobs matching `HotkeyTypeHelper.AllowedHotkeyTypes`.
    pub const ALLOWED_JOBS: [Self; 9] = [
        Self::None,
        Self::RectangleRegion,
        Self::ScrollingCapture,
        Self::ScreenRecorder,
        Self::ScreenRecorderGIF,
        Self::ImageEditor,
        Self::PhotoEditor,
        Self::OpenMainWindow,
        Self::DisableHotkeys,
    ];

    pub fn is_hidden(self) -> bool {
        !Self::ALLOWED_JOBS.contains(&self)
    }

    pub fn is_allowed(self) -> bool {
        !self.is_hidden()
    }

    pub fn from_cli_flag(flag: &str) -> Option<Self> {
        let f = flag.trim().to_ascii_lowercase();
        match f.as_str() {
            "rectangleregion" => Some(Self::RectangleRegion),
            "printscreen" => Some(Self::PrintScreen),
            "activewindow" => Some(Self::ActiveWindow),
            "rectangletransparent" => Some(Self::RectangleTransparent),
            "lastregion" => Some(Self::LastRegion),
            "activemonitor" => Some(Self::ActiveMonitor),
            "scrollingcapture" => Some(Self::ScrollingCapture),
            "screenrecorder" => Some(Self::ScreenRecorder),
            "screenrecordergif" => Some(Self::ScreenRecorderGIF),
            "stopscreenrecording" => Some(Self::StopScreenRecording),
            "pausescreenrecording" => Some(Self::PauseScreenRecording),
            "abortscreenrecording" => Some(Self::AbortScreenRecording),
            "imageeditor" => Some(Self::ImageEditor),
            "photoeditor" => Some(Self::PhotoEditor),
            "colorpicker" => Some(Self::ColorPicker),
            "screencolorpicker" => Some(Self::ScreenColorPicker),
            "openmainwindow" => Some(Self::OpenMainWindow),
            "openscreenshotsfolder" => Some(Self::OpenScreenshotsFolder),
            "disablehotkeys" => Some(Self::DisableHotkeys),
            _ => None,
        }
    }
}

bitflags! {
    /// After-capture task flags matching `AfterCaptureTasks` in `Stohs/Enums.cs`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct AfterCaptureTasks: u32 {
        const SHOW_QUICK_TASK_MENU         = 1 << 0;
        const SHOW_AFTER_CAPTURE_WINDOW    = 1 << 1;
        const BEAUTIFY_IMAGE               = 1 << 2;
        const ADD_IMAGE_EFFECTS            = 1 << 3;
        const ANNOTATE_IMAGE               = 1 << 4;
        const OPEN_IN_PHOTO_EDITOR         = 1 << 5;
        const COPY_IMAGE_TO_CLIPBOARD      = 1 << 6;
        const PIN_TO_SCREEN                = 1 << 7;
        const SEND_IMAGE_TO_PRINTER        = 1 << 8;
        const SAVE_IMAGE_TO_FILE           = 1 << 9;
        const SAVE_IMAGE_TO_FILE_DIALOG    = 1 << 10;
        const SAVE_THUMBNAIL_TO_FILE       = 1 << 11;
        const PERFORM_ACTIONS              = 1 << 12;
        const COPY_FILE_TO_CLIPBOARD       = 1 << 13;
        const COPY_FILE_PATH_TO_CLIPBOARD  = 1 << 14;
        const COPY_FOLDER_PATH_TO_CLIPBOARD= 1 << 15;
        const SHOW_IN_EXPLORER             = 1 << 16;
        const ANALYZE_IMAGE                = 1 << 17;
        const SCAN_QR_CODE                 = 1 << 18;
        const DO_OCR                       = 1 << 19;
        const SHOW_BEFORE_UPLOAD_WINDOW    = 1 << 20;
        const UPLOAD_IMAGE_TO_HOST         = 1 << 21;
        const DELETE_FILE                  = 1 << 22;
    }
}

impl Default for AfterCaptureTasks {
    fn default() -> Self {
        Self::COPY_IMAGE_TO_CLIPBOARD | Self::SAVE_IMAGE_TO_FILE
    }
}

impl AfterCaptureTasks {
    const NAMED_FLAGS: &'static [(Self, &'static str)] = &[
        (Self::SHOW_QUICK_TASK_MENU, "ShowQuickTaskMenu"),
        (Self::SHOW_AFTER_CAPTURE_WINDOW, "ShowAfterCaptureWindow"),
        (Self::BEAUTIFY_IMAGE, "BeautifyImage"),
        (Self::ADD_IMAGE_EFFECTS, "AddImageEffects"),
        (Self::ANNOTATE_IMAGE, "AnnotateImage"),
        (Self::OPEN_IN_PHOTO_EDITOR, "OpenInPhotoEditor"),
        (Self::COPY_IMAGE_TO_CLIPBOARD, "CopyImageToClipboard"),
        (Self::PIN_TO_SCREEN, "PinToScreen"),
        (Self::SEND_IMAGE_TO_PRINTER, "SendImageToPrinter"),
        (Self::SAVE_IMAGE_TO_FILE, "SaveImageToFile"),
        (Self::SAVE_IMAGE_TO_FILE_DIALOG, "SaveImageToFileWithDialog"),
        (Self::SAVE_THUMBNAIL_TO_FILE, "SaveThumbnailImageToFile"),
        (Self::PERFORM_ACTIONS, "PerformActions"),
        (Self::COPY_FILE_TO_CLIPBOARD, "CopyFileToClipboard"),
        (Self::COPY_FILE_PATH_TO_CLIPBOARD, "CopyFilePathToClipboard"),
        (
            Self::COPY_FOLDER_PATH_TO_CLIPBOARD,
            "CopyFolderPathToClipboard",
        ),
        (Self::SHOW_IN_EXPLORER, "ShowInExplorer"),
        (Self::ANALYZE_IMAGE, "AnalyzeImage"),
        (Self::SCAN_QR_CODE, "ScanQRCode"),
        (Self::DO_OCR, "DoOCR"),
        (Self::SHOW_BEFORE_UPLOAD_WINDOW, "ShowBeforeUploadWindow"),
        (Self::UPLOAD_IMAGE_TO_HOST, "UploadImageToHost"),
        (Self::DELETE_FILE, "DeleteFile"),
    ];

    /// The 10 screenshot-focused tasks exposed in the main window After Capture menu.
    pub const SCREENSHOT_UI_TASKS: [Self; 10] = [
        Self::SAVE_IMAGE_TO_FILE,
        Self::SAVE_IMAGE_TO_FILE_DIALOG,
        Self::SAVE_THUMBNAIL_TO_FILE,
        Self::COPY_IMAGE_TO_CLIPBOARD,
        Self::COPY_FILE_TO_CLIPBOARD,
        Self::COPY_FILE_PATH_TO_CLIPBOARD,
        Self::ANNOTATE_IMAGE,
        Self::OPEN_IN_PHOTO_EDITOR,
        Self::ADD_IMAGE_EFFECTS,
        Self::BEAUTIFY_IMAGE,
    ];

    /// The 6 save/copy tasks exposed in the tray After Capture menu.
    pub const TRAY_SAVE_COPY_TASKS: [Self; 6] = [
        Self::SAVE_IMAGE_TO_FILE,
        Self::SAVE_IMAGE_TO_FILE_DIALOG,
        Self::SAVE_THUMBNAIL_TO_FILE,
        Self::COPY_IMAGE_TO_CLIPBOARD,
        Self::COPY_FILE_TO_CLIPBOARD,
        Self::COPY_FILE_PATH_TO_CLIPBOARD,
    ];

    /// Strip upload-related flags (`AfterCaptureTaskHelper.RemoveUploadTasks`).
    pub fn without_upload_tasks(self) -> Self {
        self & !(Self::UPLOAD_IMAGE_TO_HOST | Self::SHOW_BEFORE_UPLOAD_WINDOW)
    }

    pub fn from_pascal_name(name: &str) -> Option<Self> {
        let trimmed = name.trim();
        if trimmed.eq_ignore_ascii_case("None") || trimmed.is_empty() {
            return Some(Self::empty());
        }
        Self::NAMED_FLAGS
            .iter()
            .find(|(_, n)| n.eq_ignore_ascii_case(trimmed))
            .map(|(f, _)| *f)
    }
}

impl Serialize for AfterCaptureTasks {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut names = Vec::new();
        for (flag, name) in Self::NAMED_FLAGS {
            if self.contains(*flag) {
                names.push(*name);
            }
        }
        if names.is_empty() {
            serializer.serialize_str("None")
        } else {
            serializer.serialize_str(&names.join(", "))
        }
    }
}

impl<'de> Deserialize<'de> for AfterCaptureTasks {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Bits(u32),
            Text(String),
        }
        match Repr::deserialize(deserializer)? {
            Repr::Bits(bits) => Ok(Self::from_bits_truncate(bits)),
            Repr::Text(s) => {
                let mut out = Self::empty();
                for part in s.split(',') {
                    if let Some(flag) = Self::from_pascal_name(part) {
                        out |= flag;
                    }
                }
                Ok(out)
            }
        }
    }
}

/// Win32-compatible key + modifier representation matching `Stohs.HelpersLib.InputKey`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct InputKey {
    /// Virtual-key code (`0x0000..=0xFFFF`). `0` = None.
    pub vk: u16,
    pub ctrl: bool,
    pub shift: bool,
    pub alt: bool,
}

impl InputKey {
    pub const VK_PRINT_SCREEN: u16 = 0x2C;

    pub const fn new(vk: u16, ctrl: bool, shift: bool, alt: bool) -> Self {
        Self {
            vk,
            ctrl,
            shift,
            alt,
        }
    }

    pub const fn is_valid_hotkey(self) -> bool {
        self.vk != 0 && self.vk != 16 && self.vk != 17 && self.vk != 18
    }

    pub fn to_winforms_bits(self) -> u32 {
        let mut bits = u32::from(self.vk);
        if self.shift {
            bits |= 0x10000;
        }
        if self.ctrl {
            bits |= 0x20000;
        }
        if self.alt {
            bits |= 0x40000;
        }
        bits
    }

    pub fn from_winforms_bits(bits: u32) -> Self {
        Self {
            vk: (bits & 0xFFFF) as u16,
            shift: (bits & 0x10000) != 0,
            ctrl: (bits & 0x20000) != 0,
            alt: (bits & 0x40000) != 0,
        }
    }

    pub fn key_name(vk: u16) -> String {
        match vk {
            0 => "None".to_string(),
            0x08 => "Back".to_string(),
            0x09 => "Tab".to_string(),
            0x0D => "Return".to_string(),
            0x1B => "Escape".to_string(),
            0x20 => "Space".to_string(),
            0x21 => "PageUp".to_string(),
            0x22 => "PageDown".to_string(),
            0x23 => "End".to_string(),
            0x24 => "Home".to_string(),
            0x25 => "Left".to_string(),
            0x26 => "Up".to_string(),
            0x27 => "Right".to_string(),
            0x28 => "Down".to_string(),
            0x2C => "PrintScreen".to_string(),
            0x2D => "Insert".to_string(),
            0x2E => "Delete".to_string(),
            0x30..=0x39 => format!("D{}", (vk - 0x30)),
            0x41..=0x5A => ((vk as u8) as char).to_string(),
            0x70..=0x87 => format!("F{}", vk - 0x70 + 1),
            _ => format!("Key{vk}"),
        }
    }

    fn parse_key_name(token: &str) -> Option<u16> {
        let t = token.trim();
        let lower = t.to_ascii_lowercase();
        match lower.as_str() {
            "none" | "" => Some(0),
            "back" | "backspace" => Some(0x08),
            "tab" => Some(0x09),
            "return" | "enter" => Some(0x0D),
            "escape" | "esc" => Some(0x1B),
            "space" => Some(0x20),
            "pageup" | "prior" => Some(0x21),
            "pagedown" | "next" => Some(0x22),
            "end" => Some(0x23),
            "home" => Some(0x24),
            "left" => Some(0x25),
            "up" => Some(0x26),
            "right" => Some(0x27),
            "down" => Some(0x28),
            "printscreen" | "snapshot" => Some(0x2C),
            "insert" => Some(0x2D),
            "delete" => Some(0x2E),
            _ => {
                if lower.len() == 1 {
                    let b = lower.as_bytes()[0];
                    if b.is_ascii_lowercase() {
                        return Some(u16::from(b.to_ascii_uppercase()));
                    }
                    if b.is_ascii_digit() {
                        return Some(u16::from(b));
                    }
                }
                if let Some(d) = lower.strip_prefix('d')
                    && d.len() == 1
                    && let Ok(n) = d.parse::<u16>()
                    && n <= 9
                {
                    return Some(0x30 + n);
                }
                if let Some(f) = lower.strip_prefix('f')
                    && let Ok(n) = f.parse::<u16>()
                    && (1..=24).contains(&n)
                {
                    return Some(0x70 + n - 1);
                }
                if let Some(k) = lower.strip_prefix("key")
                    && let Ok(n) = k.parse::<u16>()
                {
                    return Some(n);
                }
                None
            }
        }
    }
}

impl fmt::Display for InputKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = Vec::new();
        if self.ctrl {
            parts.push("Ctrl".to_string());
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if self.vk != 0 {
            let label = if self.vk == Self::VK_PRINT_SCREEN {
                "Print Screen".to_string()
            } else {
                Self::key_name(self.vk)
            };
            parts.push(label);
        }
        if parts.is_empty() {
            f.write_str("None")
        } else {
            f.write_str(&parts.join(" + "))
        }
    }
}

impl Serialize for InputKey {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut parts = Vec::new();
        if self.vk != 0 {
            parts.push(Self::key_name(self.vk));
        }
        if self.shift {
            parts.push("Shift".to_string());
        }
        if self.ctrl {
            parts.push("Control".to_string());
        }
        if self.alt {
            parts.push("Alt".to_string());
        }
        if parts.is_empty() {
            serializer.serialize_str("None")
        } else {
            serializer.serialize_str(&parts.join(", "))
        }
    }
}

impl<'de> Deserialize<'de> for InputKey {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Bits(u32),
            Text(String),
        }
        match Repr::deserialize(deserializer)? {
            Repr::Bits(bits) => Ok(Self::from_winforms_bits(bits)),
            Repr::Text(s) => {
                let mut key = Self::default();
                for part in s.split(',') {
                    let p = part.trim().to_ascii_lowercase();
                    match p.as_str() {
                        "control" | "ctrl" => key.ctrl = true,
                        "shift" => key.shift = true,
                        "alt" => key.alt = true,
                        _ => {
                            if let Some(vk) = Self::parse_key_name(&p)
                                && vk != 0
                            {
                                key.vk = vk;
                            }
                        }
                    }
                }
                Ok(key)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HotkeyInfo {
    pub hotkey: InputKey,
    pub win: bool,
    #[serde(skip)]
    pub status: HotkeyStatus,
}

impl HotkeyInfo {
    pub fn is_valid_hotkey(&self) -> bool {
        self.hotkey.is_valid_hotkey()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum RegionDrawingShortcut {
    Region,
    Hold,
    Pen,
    Rectangle,
    Ellipse,
    Arrow,
    Fill,
    Number,
}

impl RegionDrawingShortcut {
    pub const ALL: [Self; 8] = [
        Self::Region,
        Self::Hold,
        Self::Pen,
        Self::Rectangle,
        Self::Ellipse,
        Self::Arrow,
        Self::Fill,
        Self::Number,
    ];

    pub const DEFAULT_KEYS: [char; 8] = ['R', 'E', 'P', 'B', 'O', 'A', 'F', 'N'];

    pub fn label(self, vietnamese: bool) -> &'static str {
        let (en, vi) = match self {
            Self::Region => ("Region", "Chọn vùng"),
            Self::Hold => ("Annotate", "Giữ vùng"),
            Self::Pen => ("Pen", "Bút"),
            Self::Rectangle => ("Box", "Khung"),
            Self::Ellipse => ("Oval", "Elip"),
            Self::Arrow => ("Arrow", "Mũi tên"),
            Self::Fill => ("Fill", "Tô màu"),
            Self::Number => ("Number", "Đánh số"),
        };
        if vietnamese { vi } else { en }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct RegionDrawingShortcuts(BTreeMap<RegionDrawingShortcut, char>);

impl RegionDrawingShortcuts {
    pub fn keys(&self) -> [char; 8] {
        let keys = RegionDrawingShortcut::ALL.map(|action| {
            self.0
                .get(&action)
                .copied()
                .unwrap_or(RegionDrawingShortcut::DEFAULT_KEYS[action as usize])
                .to_ascii_uppercase()
        });
        if keys
            .iter()
            .enumerate()
            .any(|(i, key)| !key.is_ascii_uppercase() || *key == 'C' || keys[..i].contains(key))
        {
            return RegionDrawingShortcut::DEFAULT_KEYS;
        }
        keys
    }

    pub fn set(&mut self, action: RegionDrawingShortcut, key: char) {
        let mut keys = self.keys();
        let key = key.to_ascii_uppercase();
        if !key.is_ascii_uppercase() || key == 'C' || keys.contains(&key) {
            return;
        }
        keys[action as usize] = key;
        self.0 = RegionDrawingShortcut::ALL
            .into_iter()
            .zip(keys)
            .filter(|(action, key)| *key != RegionDrawingShortcut::DEFAULT_KEYS[*action as usize])
            .collect();
    }

    pub fn is_default(&self) -> bool {
        self.0.is_empty()
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct RegionCaptureOptions {
    pub quick_capture: bool,
    pub multi_region_mode: bool,
    pub detect_windows: bool,
    pub detect_controls: bool,
    pub active_monitor_mode: bool,
    pub background_dim_strength: u8,
    pub dim_all_except_selection: bool,
    pub compact_toolbar: bool,
    pub enable_animations: bool,
    pub region_capture_action_right_click: RegionCaptureAction,
    pub region_capture_action_middle_click: RegionCaptureAction,
    pub region_capture_action_x1_click: RegionCaptureAction,
    pub region_capture_action_x2_click: RegionCaptureAction,
    pub show_info: bool,
    pub use_custom_info_text: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub custom_info_text: String,
    pub show_magnifier: bool,
    pub use_square_magnifier: bool,
    pub magnifier_size: i32,
    pub magnifier_pixel_count: i32,
    pub magnifier_pixel_size: i32,
    pub show_center_crosshair: bool,
    pub show_screen_crosshair: bool,
    pub toolbar_position: Point2i,
    #[serde(
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "RegionDrawingShortcuts::is_default"
    )]
    pub drawing_shortcuts: RegionDrawingShortcuts,
}

impl Default for RegionCaptureOptions {
    fn default() -> Self {
        Self {
            quick_capture: true,
            multi_region_mode: false,
            detect_windows: true,
            detect_controls: true,
            active_monitor_mode: false,
            background_dim_strength: 20,
            dim_all_except_selection: false,
            compact_toolbar: false,
            enable_animations: true,
            region_capture_action_right_click: RegionCaptureAction::RemoveShapeCancelCapture,
            region_capture_action_middle_click: RegionCaptureAction::SwapToolType,
            region_capture_action_x1_click: RegionCaptureAction::CaptureFullscreen,
            region_capture_action_x2_click: RegionCaptureAction::CaptureActiveMonitor,
            show_info: true,
            use_custom_info_text: false,
            custom_info_text: "X: $x, Y: $y$nR: $r, G: $g, B: $b$nHex: $hex".to_string(),
            show_magnifier: true,
            use_square_magnifier: false,
            magnifier_size: 150,
            magnifier_pixel_count: 15,
            magnifier_pixel_size: 10,
            show_center_crosshair: true,
            show_screen_crosshair: false,
            toolbar_position: Point2i::ZERO,
            drawing_shortcuts: RegionDrawingShortcuts::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ImageEditorOptions {
    pub remember_window_state: bool,
    pub is_window_maximized: bool,
    pub window_width: f64,
    pub window_height: f64,
    pub show_exit_confirmation: bool,
    pub show_insert_image_dialog: bool,
    pub zoom_to_fit_on_open: bool,
    pub quick_crop: bool,
    pub auto_close_editor_on_task: bool,
    pub auto_copy_image_to_clipboard: bool,
    pub border_color_hex: String,
    pub fill_color_hex: String,
    pub thickness: i32,
    pub corner_radius: i32,
    pub shadow: bool,
    pub blur_strength: f32,
    pub pixelate_strength: f32,
    pub magnifier_strength: f32,
    pub spotlight_strength: f32,
}

impl Default for ImageEditorOptions {
    fn default() -> Self {
        Self {
            remember_window_state: true,
            is_window_maximized: true,
            window_width: 1280.0,
            window_height: 720.0,
            show_exit_confirmation: true,
            show_insert_image_dialog: true,
            zoom_to_fit_on_open: false,
            quick_crop: true,
            auto_close_editor_on_task: false,
            auto_copy_image_to_clipboard: false,
            border_color_hex: "#FFF23C3C".to_string(),
            fill_color_hex: "#00000000".to_string(),
            thickness: 4,
            corner_radius: 4,
            shadow: false,
            blur_strength: 30.0,
            pixelate_strength: 20.0,
            magnifier_strength: 2.0,
            spotlight_strength: 30.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsGeneral {
    pub play_sound_after_capture: bool,
    pub play_sound_after_upload: bool,
    pub play_sound_after_action: bool,
    pub show_toast_notification_after_task_completed: bool,
    pub toast_window_duration: f32,
    pub toast_window_fade_duration: f32,
    pub toast_window_placement: ContentAlignment,
    pub toast_window_size: Size2i,
    pub toast_window_left_click_action: ToastClickAction,
    pub toast_window_right_click_action: ToastClickAction,
    pub toast_window_middle_click_action: ToastClickAction,
    pub toast_window_auto_hide: bool,
    pub disable_notifications_on_fullscreen: bool,
}

impl Default for TaskSettingsGeneral {
    fn default() -> Self {
        Self {
            play_sound_after_capture: true,
            play_sound_after_upload: true,
            play_sound_after_action: true,
            show_toast_notification_after_task_completed: true,
            toast_window_duration: 3.0,
            toast_window_fade_duration: 1.0,
            toast_window_placement: ContentAlignment::BottomRight,
            toast_window_size: Size2i {
                width: 400,
                height: 300,
            },
            toast_window_left_click_action: ToastClickAction::OpenUrl,
            toast_window_right_click_action: ToastClickAction::CloseNotification,
            toast_window_middle_click_action: ToastClickAction::AnnotateImage,
            toast_window_auto_hide: true,
            disable_notifications_on_fullscreen: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsImage {
    pub image_format: ImageFormat,
    #[serde(rename = "ImagePNGBitDepth")]
    pub image_png_bit_depth: PngBitDepth,
    #[serde(rename = "ImageBMPBitDepth")]
    pub image_bmp_bit_depth: BmpBitDepth,
    #[serde(rename = "ImagePNGCompressionLevel")]
    pub image_png_compression_level: i32,
    #[serde(rename = "ImageJPEGQuality")]
    pub image_jpeg_quality: i32,
    #[serde(rename = "ImageWebPQuality")]
    pub image_webp_quality: i32,
    #[serde(rename = "ImageWebPLossless")]
    pub image_webp_lossless: bool,
    #[serde(rename = "ImageAutoUseJPEG")]
    pub image_auto_use_jpeg: bool,
    #[serde(rename = "ImageAutoUseJPEGSize")]
    pub image_auto_use_jpeg_size: i32,
    #[serde(rename = "ImageAutoJPEGQuality")]
    pub image_auto_jpeg_quality: bool,
    pub file_exist_action: FileExistAction,
    pub thumbnail_width: i32,
    pub thumbnail_height: i32,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub thumbnail_name: String,
    pub thumbnail_check_size: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub image_effect_presets: Vec<serde_json::Value>,
    pub selected_image_effect_preset: i32,
    pub use_random_image_effect: bool,
    pub image_effect_only_region_capture: bool,
}

impl Default for TaskSettingsImage {
    fn default() -> Self {
        Self {
            image_format: ImageFormat::Png,
            image_png_bit_depth: PngBitDepth::Default,
            image_bmp_bit_depth: BmpBitDepth::Bit24,
            image_png_compression_level: 1,
            image_jpeg_quality: 90,
            image_webp_quality: 90,
            image_webp_lossless: true,
            image_auto_use_jpeg: true,
            image_auto_use_jpeg_size: 2048,
            image_auto_jpeg_quality: false,
            file_exist_action: FileExistAction::Ask,
            thumbnail_width: 200,
            thumbnail_height: 0,
            thumbnail_name: "-thumbnail".to_string(),
            thumbnail_check_size: false,
            image_effect_presets: Vec::new(),
            selected_image_effect_preset: 0,
            use_random_image_effect: false,
            image_effect_only_region_capture: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ScrollMethod {
    #[default]
    MouseWheel,
    DownArrow,
    PageDown,
    ScrollMessage,
    #[serde(other)]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ScrollingCaptureOptions {
    pub start_delay: u64,
    pub scroll_delay: u64,
    pub auto_scroll_top: bool,
    pub scroll_method: ScrollMethod,
    pub scroll_amount: i32,
    pub auto_ignore_bottom_edge: bool,
}

impl Default for ScrollingCaptureOptions {
    fn default() -> Self {
        Self {
            start_delay: 300,
            scroll_delay: 300,
            auto_scroll_top: false,
            scroll_method: ScrollMethod::MouseWheel,
            scroll_amount: 2,
            auto_ignore_bottom_edge: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsCapture {
    pub show_cursor: bool,
    pub screenshot_delay: f64,
    pub capture_transparent: bool,
    pub capture_shadow: bool,
    pub capture_client_area: bool,
    pub capture_auto_hide_taskbar: bool,
    pub capture_auto_hide_desktop_icons: bool,
    #[serde(rename = "HDRScreenshotColorCorrection")]
    pub hdr_screenshot_color_correction: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub region_capture_options: RegionCaptureOptions,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub scrolling_capture_options: ScrollingCaptureOptions,
    pub screen_record_use_native: bool,
    pub screen_record_show_bar: bool,
    pub screen_record_system_audio: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub screen_record_system_audio_device_id: String,
    pub screen_record_system_audio_gain: f32,
    pub screen_record_microphone: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub screen_record_microphone_device_id: String,
    pub screen_record_microphone_gain: f32,
    pub screen_record_video_bitrate: u32,
    pub screen_record_show_cursor: bool,
    pub screen_record_start_delay_enabled: bool,
    pub screen_record_start_delay: f32,
    pub screen_record_fixed_duration: bool,
    pub screen_record_duration: f32,
    pub screen_record_ask_confirmation_on_abort: bool,
    #[serde(rename = "ScreenRecordFPS")]
    pub screen_record_fps: i32,
    #[serde(rename = "GIFFPS")]
    pub gif_fps: i32,
}

impl Default for TaskSettingsCapture {
    fn default() -> Self {
        Self {
            show_cursor: true,
            screenshot_delay: 0.0,
            capture_transparent: false,
            capture_shadow: true,
            capture_client_area: false,
            capture_auto_hide_taskbar: false,
            capture_auto_hide_desktop_icons: false,
            hdr_screenshot_color_correction: false,
            region_capture_options: RegionCaptureOptions::default(),
            scrolling_capture_options: ScrollingCaptureOptions::default(),
            screen_record_use_native: true,
            screen_record_show_bar: true,
            screen_record_system_audio: true,
            screen_record_system_audio_device_id: String::new(),
            screen_record_system_audio_gain: 1.0,
            screen_record_microphone: false,
            screen_record_microphone_device_id: String::new(),
            screen_record_microphone_gain: 1.0,
            screen_record_video_bitrate: 10_000,
            screen_record_show_cursor: true,
            screen_record_start_delay_enabled: false,
            screen_record_start_delay: 3.0,
            screen_record_fixed_duration: false,
            screen_record_duration: 3.0,
            screen_record_ask_confirmation_on_abort: false,
            screen_record_fps: 30,
            gif_fps: 15,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsUpload {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub name_format_pattern: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub name_format_pattern_active_window: String,
}

impl Default for TaskSettingsUpload {
    fn default() -> Self {
        Self {
            name_format_pattern: "%ra{10}".to_string(),
            name_format_pattern_active_window: "%pn_%ra{10}".to_string(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsTools {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub image_editor_options: ImageEditorOptions,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub screen_color_picker_options: ScreenColorPickerOptions,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub image_combiner_options: ImageCombinerOptions,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize)]
pub enum ImageCombinerAlignment {
    #[default]
    LeftOrTop,
    Center,
    RightOrBottom,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ImageCombinerOptions {
    #[serde(deserialize_with = "deserialize_combiner_alignment")]
    pub alignment: ImageCombinerAlignment,
    pub space: i32,
    pub wrap_after: i32,
    pub auto_fill_background: bool,
}

fn deserialize_combiner_alignment<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<ImageCombinerAlignment, D::Error> {
    let value = serde_json::Value::deserialize(deserializer)?;
    Ok(match (value.as_str(), value.as_i64()) {
        (Some("Center"), _) | (_, Some(1)) => ImageCombinerAlignment::Center,
        (Some("RightOrBottom"), _) | (_, Some(2)) => ImageCombinerAlignment::RightOrBottom,
        _ => ImageCombinerAlignment::LeftOrTop,
    })
}

impl Default for ImageCombinerOptions {
    fn default() -> Self {
        Self {
            alignment: ImageCombinerAlignment::LeftOrTop,
            space: 0,
            wrap_after: 0,
            auto_fill_background: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ScreenColorPickerOptions {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub format: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub format_ctrl: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub info_text: String,
    pub show_magnifier: bool,
}

impl Default for ScreenColorPickerOptions {
    fn default() -> Self {
        Self {
            format: "$HEX".into(),
            format_ctrl: "$r255, $g255, $b255".into(),
            info_text: "#$HEX".into(),
            show_magnifier: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettingsAdvanced {
    pub region_capture_disable_annotation: bool,
    pub name_pattern_max_length: usize,
    pub name_pattern_max_title_length: usize,
}

impl Default for TaskSettingsAdvanced {
    fn default() -> Self {
        Self {
            region_capture_disable_annotation: false,
            name_pattern_max_length: 100,
            name_pattern_max_title_length: 50,
        }
    }
}

/// Per-task or default task configuration (`Stohs/TaskSettings.cs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct TaskSettings {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub description: String,
    pub job: HotkeyType,
    pub use_default_after_capture_job: bool,
    pub after_capture_job: AfterCaptureTasks,
    pub override_screenshots_folder: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub screenshots_folder: String,
    pub use_default_general_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub general_settings: TaskSettingsGeneral,
    pub use_default_image_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub image_settings: TaskSettingsImage,
    pub use_default_capture_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub capture_settings: TaskSettingsCapture,
    pub use_default_upload_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub upload_settings: TaskSettingsUpload,
    pub use_default_tools_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub tools_settings: TaskSettingsTools,
    pub use_default_advanced_settings: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub advanced_settings: TaskSettingsAdvanced,
}

impl Default for TaskSettings {
    fn default() -> Self {
        Self {
            description: String::new(),
            job: HotkeyType::None,
            use_default_after_capture_job: true,
            after_capture_job: AfterCaptureTasks::default(),
            override_screenshots_folder: false,
            screenshots_folder: String::new(),
            use_default_general_settings: true,
            general_settings: TaskSettingsGeneral::default(),
            use_default_image_settings: true,
            image_settings: TaskSettingsImage::default(),
            use_default_capture_settings: true,
            capture_settings: TaskSettingsCapture::default(),
            use_default_upload_settings: true,
            upload_settings: TaskSettingsUpload::default(),
            use_default_tools_settings: true,
            tools_settings: TaskSettingsTools::default(),
            use_default_advanced_settings: true,
            advanced_settings: TaskSettingsAdvanced::default(),
        }
    }
}

impl TaskSettings {
    /// Returns the after-capture flags that must actually run (`TaskSettings.GetEffectiveAfterCaptureJob`).
    ///
    /// When `use_default_after_capture_job` is true, always resolves against `default_task`
    /// rather than any stale persisted `after_capture_job` stored on this task.
    pub fn effective_after_capture_job(&self, default_task: &Self) -> AfterCaptureTasks {
        let raw = if self.use_default_after_capture_job {
            default_task.after_capture_job
        } else {
            self.after_capture_job
        };
        raw.without_upload_tasks()
    }

    /// Resolve a full safe execution copy against `default_task` (`TaskSettings.GetSafeTaskSettings`).
    pub fn resolve_safe(&self, default_task: &Self) -> Self {
        let mut resolved = self.clone();
        resolved.after_capture_job = self.effective_after_capture_job(default_task);
        if resolved.use_default_general_settings {
            resolved.general_settings = default_task.general_settings.clone();
        }
        if resolved.use_default_image_settings {
            resolved.image_settings = default_task.image_settings.clone();
        }
        if resolved.use_default_capture_settings {
            resolved.capture_settings = default_task.capture_settings.clone();
        }
        if resolved.use_default_upload_settings {
            resolved.upload_settings = default_task.upload_settings.clone();
        }
        if resolved.use_default_tools_settings {
            resolved.tools_settings = default_task.tools_settings.clone();
        }
        if resolved.use_default_advanced_settings {
            resolved.advanced_settings = default_task.advanced_settings.clone();
        }
        if !resolved.override_screenshots_folder {
            resolved.screenshots_folder = default_task.screenshots_folder.clone();
        }
        resolved
    }

    /// Apply an explicit override from `AfterCaptureWindow` without mutating `default_task`.
    /// Breaks inheritance when the selection differs from default and reports changes to persist.
    pub fn apply_after_capture_window_override(
        &mut self,
        new_flags: AfterCaptureTasks,
        default_task: &Self,
    ) -> bool {
        let previous = (self.use_default_after_capture_job, self.after_capture_job);
        let prompt = self.effective_after_capture_job(default_task)
            & AfterCaptureTasks::SHOW_AFTER_CAPTURE_WINDOW;
        let cleaned = new_flags.without_upload_tasks() | prompt;
        if self.use_default_after_capture_job
            && cleaned != default_task.after_capture_job.without_upload_tasks()
        {
            self.use_default_after_capture_job = false;
        }
        self.after_capture_job = cleaned;
        previous != (self.use_default_after_capture_job, self.after_capture_job)
    }

    /// Determine whether task-mode Image Editor should suppress `AutoCopyImageToClipboard`.
    ///
    /// Matches `after-capture-copy-regression.md`:
    /// - Standalone editor keeps `auto_copy_image_to_clipboard`.
    /// - Task-mode editor suppresses auto-copy whenever `COPY_IMAGE_TO_CLIPBOARD` is off.
    pub fn suppress_editor_auto_copy(&self, default_task: &Self, is_task_mode: bool) -> bool {
        if !is_task_mode {
            return false;
        }
        !self
            .effective_after_capture_job(default_task)
            .contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD)
    }

    /// Clean stale inherited flags, upload tasks, and removed jobs.
    pub fn sanitize_against_default(&mut self, default_task: &Self) -> bool {
        let mut changed = false;
        if self.job.is_hidden() && self.job != HotkeyType::None {
            self.job = HotkeyType::None;
            changed = true;
        }
        let cleaned_flags = if self.use_default_after_capture_job {
            default_task.after_capture_job.without_upload_tasks()
        } else {
            self.after_capture_job.without_upload_tasks()
        };
        if self.after_capture_job != cleaned_flags {
            self.after_capture_job = cleaned_flags;
            changed = true;
        }
        changed
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HotkeySettings {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub hotkey_info: HotkeyInfo,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub task_settings: TaskSettings,
    #[serde(skip)]
    source: Option<HotkeySource>,
}

#[derive(Debug, Clone, PartialEq)]
struct HotkeySource {
    raw: Value,
    normalized: Value,
}

impl HotkeySettings {
    pub fn new(job: HotkeyType, hotkey: InputKey) -> Self {
        let task_settings = TaskSettings {
            job,
            ..TaskSettings::default()
        };
        Self {
            hotkey_info: HotkeyInfo {
                hotkey,
                win: false,
                status: HotkeyStatus::NotConfigured,
            },
            task_settings,
            source: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct HotkeysConfig {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub application_version: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub hotkeys: Vec<HotkeySettings>,
}

impl Default for HotkeysConfig {
    fn default() -> Self {
        Self {
            application_version: env!("CARGO_PKG_VERSION").to_string(),
            hotkeys: Self::default_hotkey_list(),
        }
    }
}

impl HotkeysConfig {
    /// Exact 3 default hotkeys from `HotkeyManager.GetDefaultHotkeyList`.
    pub fn default_hotkey_list() -> Vec<HotkeySettings> {
        vec![
            HotkeySettings::new(
                HotkeyType::RectangleRegion,
                InputKey::new(InputKey::VK_PRINT_SCREEN, true, false, false),
            ),
            HotkeySettings::new(
                HotkeyType::ScreenRecorder,
                InputKey::new(InputKey::VK_PRINT_SCREEN, false, true, false),
            ),
            HotkeySettings::new(
                HotkeyType::ScreenRecorderGIF,
                InputKey::new(InputKey::VK_PRINT_SCREEN, true, true, false),
            ),
        ]
    }

    /// Remove unsupported/hidden jobs and sync inheriting hotkeys against `default_task`.
    /// Returns `true` if any entries were modified or removed.
    pub fn sanitize(&mut self, default_task: &TaskSettings) -> bool {
        let orig_len = self.hotkeys.len();
        self.hotkeys.retain(|hk| {
            !hk.task_settings.job.is_hidden() || hk.task_settings.job == HotkeyType::None
        });
        let mut changed = self.hotkeys.len() != orig_len;

        for hk in &mut self.hotkeys {
            if hk.task_settings.sanitize_against_default(default_task) {
                changed = true;
            }
        }
        changed
    }

    pub fn load_or_default(path: &Path, default_task: &TaskSettings) -> (Self, bool) {
        let (cfg, _, changed) = Self::load_profile(path, default_task);
        (cfg, changed)
    }

    pub fn load_profile(path: &Path, default_task: &TaskSettings) -> (Self, ConfigOrigin, bool) {
        let (loaded, origin) = load_profile::<Self>(path);
        let (mut cfg, raw) = loaded.unwrap_or_default();
        let sources = raw["Hotkeys"]
            .as_array()
            .into_iter()
            .flatten()
            .zip(cfg.hotkeys.iter())
            .filter(|(_, entry)| entry.task_settings.job.is_allowed())
            .map(|(raw, _)| raw);
        let sources: Vec<_> = sources.collect();
        let changed = cfg.sanitize(default_task);
        for (entry, raw) in cfg.hotkeys.iter_mut().zip(sources) {
            if let Ok(normalized) = serde_json::to_value(&*entry) {
                entry.source = Some(HotkeySource {
                    raw: raw.clone(),
                    normalized,
                });
            }
        }
        (cfg, origin, changed)
    }

    pub fn save_atomic(&self, path: &Path) -> CoreResult<()> {
        save_config(path, self, |raw, mut old| {
            let old_hotkeys = std::mem::take(&mut old.hotkeys);
            let projected = Self {
                hotkeys: Vec::new(),
                application_version: self.application_version.clone(),
            };
            merge_changed(
                raw,
                &serde_json::to_value(old)?,
                &serde_json::to_value(&projected)?,
            );

            let raw_entries = raw["Hotkeys"].as_array();
            if raw_entries.is_none()
                && serde_json::to_value(&old_hotkeys)? == serde_json::to_value(&self.hotkeys)?
            {
                return Ok(());
            }
            let old_raw = raw_entries.into_iter().flatten();
            let mut visible = self.hotkeys.iter();
            let mut merged = Vec::new();
            for (known, old_entry) in old_hotkeys.iter().zip(old_raw) {
                if known.task_settings.job.is_allowed() {
                    if let Some(next) = visible.next() {
                        merged.push(hotkey_json(next)?);
                    }
                } else {
                    merged.push(old_entry.clone());
                }
            }
            for next in visible {
                merged.push(hotkey_json(next)?);
            }
            if !merged.is_empty() || !old_hotkeys.is_empty() {
                raw["Hotkeys"] = Value::Array(merged);
            }
            Ok(())
        })
    }
}

fn hotkey_json(entry: &HotkeySettings) -> CoreResult<Value> {
    let after = serde_json::to_value(entry)?;
    match &entry.source {
        Some(source) => {
            let mut raw = source.raw.clone();
            merge_changed(&mut raw, &source.normalized, &after);
            Ok(raw)
        }
        None => Ok(after),
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ApplicationThemeOptions {
    pub use_dark_theme: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<String>,
    pub use_system_theme: bool,
}

impl Default for ApplicationThemeOptions {
    fn default() -> Self {
        Self {
            use_dark_theme: true,
            theme: None,
            use_system_theme: false,
        }
    }
}

impl ApplicationThemeOptions {
    pub fn resolve_dark(&self, system_dark: Option<bool>) -> bool {
        if self.use_system_theme
            && let Some(dark) = system_dark
        {
            return dark;
        }
        self.theme
            .as_deref()
            .filter(|theme| !theme.trim().is_empty())
            .map_or(self.use_dark_theme, |theme| {
                !theme.to_ascii_lowercase().contains("light")
            })
    }

    pub fn set_dark(&mut self, dark: bool) {
        self.use_dark_theme = dark;
        self.theme = Some(if dark { "Dark" } else { "Light" }.into());
    }
}

/// Main application configuration (`Stohs/ApplicationConfig.cs`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct ApplicationConfig {
    #[serde(deserialize_with = "deserialize_null_default")]
    pub application_version: String,
    pub disable_logging: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub default_task_settings: TaskSettings,
    pub show_start_screen: bool,
    pub name_parser_auto_increment_number: i32,
    pub first_time_minimize_to_tray: bool,
    pub language: SupportedLanguage,
    pub show_tray: bool,
    pub silent_run: bool,
    pub use_white_stohs_icon: bool,
    pub remember_main_form_position: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub main_form_position: Point2i,
    pub remember_main_form_size: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub main_form_size: Size2i,
    pub tray_left_click_action: HotkeyType,
    pub tray_left_double_click_action: HotkeyType,
    pub tray_middle_click_action: HotkeyType,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub theme_options: ApplicationThemeOptions,
    pub use_custom_screenshots_path: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub custom_screenshots_path: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub custom_screenshots_path2: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub save_image_sub_folder_pattern: String,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub save_image_sub_folder_pattern_window: String,
    pub auto_cleanup_backup_files: bool,
    pub auto_cleanup_log_files: bool,
    pub cleanup_keep_file_count: i32,
    pub show_thumbnail_title: bool,
    pub thumbnail_title_location: ThumbnailTitleLocation,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub thumbnail_size: Size2i,
    pub thumbnail_click_action: ThumbnailViewClickAction,
    pub history_save_tasks: bool,
    pub binary_units: bool,
    pub show_most_recent_task_first: bool,
    pub disable_hotkeys: bool,
    pub disable_hotkeys_on_fullscreen: bool,
    pub hotkey_repeat_limit: u32,
    pub default_clipboard_copy_image_fill_background: bool,
    pub use_alternative_clipboard_copy_image: bool,
    pub use_alternative_clipboard_get_image: bool,
    #[serde(rename = "PNGStripColorSpaceInformation")]
    pub png_strip_color_space_information: bool,
    #[serde(deserialize_with = "deserialize_null_default")]
    pub actions_toolbar_list: Vec<HotkeyType>,
}

impl Default for ApplicationConfig {
    fn default() -> Self {
        Self {
            application_version: env!("CARGO_PKG_VERSION").to_string(),
            disable_logging: false,
            default_task_settings: TaskSettings::default(),
            show_start_screen: true,
            name_parser_auto_increment_number: 0,
            first_time_minimize_to_tray: true,
            language: SupportedLanguage::Automatic,
            show_tray: true,
            silent_run: false,
            use_white_stohs_icon: false,
            remember_main_form_position: false,
            main_form_position: Point2i::ZERO,
            remember_main_form_size: false,
            main_form_size: Size2i::default(),
            tray_left_click_action: HotkeyType::RectangleRegion,
            tray_left_double_click_action: HotkeyType::OpenMainWindow,
            tray_middle_click_action: HotkeyType::None,
            theme_options: ApplicationThemeOptions::default(),
            use_custom_screenshots_path: false,
            custom_screenshots_path: String::new(),
            custom_screenshots_path2: String::new(),
            save_image_sub_folder_pattern: "%y-%mo".to_string(),
            save_image_sub_folder_pattern_window: String::new(),
            auto_cleanup_backup_files: false,
            auto_cleanup_log_files: false,
            cleanup_keep_file_count: 10,
            show_thumbnail_title: true,
            thumbnail_title_location: ThumbnailTitleLocation::Top,
            thumbnail_size: Size2i {
                width: 200,
                height: 150,
            },
            thumbnail_click_action: ThumbnailViewClickAction::Default,
            history_save_tasks: true,
            binary_units: false,
            show_most_recent_task_first: false,
            disable_hotkeys: false,
            disable_hotkeys_on_fullscreen: false,
            hotkey_repeat_limit: 500,
            default_clipboard_copy_image_fill_background: true,
            use_alternative_clipboard_copy_image: false,
            use_alternative_clipboard_get_image: false,
            png_strip_color_space_information: false,
            actions_toolbar_list: vec![
                HotkeyType::RectangleRegion,
                HotkeyType::ScreenRecorder,
                HotkeyType::None,
            ],
        }
    }
}

impl ApplicationConfig {
    /// Sanitize unsupported/removed jobs and enforce `HotkeyRepeatLimit >= 200` and default-task invariants.
    pub fn sanitize(&mut self) -> bool {
        let mut changed = false;

        // Default task always owns its after-capture flags (never inherits from itself).
        if !self.default_task_settings.use_default_after_capture_job {
            self.default_task_settings.use_default_after_capture_job = true;
            changed = true;
        }
        let cleaned_after = self
            .default_task_settings
            .after_capture_job
            .without_upload_tasks();
        if self.default_task_settings.after_capture_job != cleaned_after {
            self.default_task_settings.after_capture_job = cleaned_after;
            changed = true;
        }

        if self.default_task_settings.job.is_hidden()
            && self.default_task_settings.job != HotkeyType::None
        {
            self.default_task_settings.job = HotkeyType::None;
            changed = true;
        }

        for action in [
            &mut self.tray_left_click_action,
            &mut self.tray_left_double_click_action,
            &mut self.tray_middle_click_action,
        ] {
            if action.is_hidden() {
                *action = HotkeyType::None;
                changed = true;
            }
        }

        let orig_toolbar_len = self.actions_toolbar_list.len();
        self.actions_toolbar_list.retain(|t| t.is_allowed());
        if self.actions_toolbar_list.len() != orig_toolbar_len {
            changed = true;
        }

        if self.hotkey_repeat_limit < 200 {
            self.hotkey_repeat_limit = 200;
            changed = true;
        }

        changed
    }

    /// Toggle/set a default after-capture task flag and immediately sync all inheriting hotkeys
    /// (`MainMenuBuilder.SetDefaultAfterCaptureTask` in `Stohs`).
    pub fn set_default_after_capture_task(
        &mut self,
        task: AfterCaptureTasks,
        enabled: bool,
        hotkeys_config: Option<&mut HotkeysConfig>,
    ) -> bool {
        let task = task.without_upload_tasks();
        if task.is_empty() {
            return false;
        }
        let was_using_default = self.default_task_settings.use_default_after_capture_job;
        self.default_task_settings.use_default_after_capture_job = true;

        let currently_enabled = self.default_task_settings.after_capture_job.contains(task);
        let mut changed = !was_using_default || currently_enabled != enabled;

        if enabled {
            self.default_task_settings.after_capture_job.insert(task);
        } else {
            self.default_task_settings.after_capture_job.remove(task);
        }

        if let Some(hk_cfg) = hotkeys_config {
            for hk in &mut hk_cfg.hotkeys {
                if hk.task_settings.use_default_after_capture_job
                    && hk.task_settings.after_capture_job
                        != self.default_task_settings.after_capture_job
                {
                    hk.task_settings.after_capture_job =
                        self.default_task_settings.after_capture_job;
                    changed = true;
                }
            }
        }

        changed
    }

    pub fn load_or_default(path: &Path) -> (Self, bool) {
        let (cfg, _, changed) = Self::load_profile(path);
        (cfg, changed)
    }

    pub fn load_profile(path: &Path) -> (Self, ConfigOrigin, bool) {
        let (loaded, origin) = load_profile::<Self>(path);
        let mut cfg = loaded.map_or_else(Self::default, |(cfg, _)| cfg);
        let changed = cfg.sanitize();
        (cfg, origin, changed)
    }

    pub fn save_atomic(&self, path: &Path) -> CoreResult<()> {
        save_config(path, self, |raw, mut old| {
            old.sanitize();
            merge_changed(
                raw,
                &serde_json::to_value(old)?,
                &serde_json::to_value(self)?,
            );
            Ok(())
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConfigOrigin {
    Absent,
    Primary,
    Fallback,
    Unreadable,
}

fn load_profile<T: DeserializeOwned>(path: &Path) -> (Option<(T, Value)>, ConfigOrigin) {
    let primary = read_config(path);
    if let Ok(Some(found)) = primary {
        return (Some(found), ConfigOrigin::Primary);
    }
    let fallback = read_config(&path.with_extension("json.temp"));
    if let Ok(Some(found)) = fallback {
        return (Some(found), ConfigOrigin::Fallback);
    }
    let origin = if primary.is_err() || fallback.is_err() {
        ConfigOrigin::Unreadable
    } else {
        ConfigOrigin::Absent
    };
    (None, origin)
}

fn read_config<T: DeserializeOwned>(path: &Path) -> CoreResult<Option<(T, Value)>> {
    let bytes = match std::fs::read(path) {
        Ok(bytes) => bytes,
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(err) => return Err(err.into()),
    };
    let raw: Value =
        serde_json::from_slice(bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes))?;
    if !raw.is_object() {
        return Err(CoreError::InvalidConfig(
            "Expected a JSON object".to_string(),
        ));
    }
    let typed = serde_json::from_value(raw.clone())?;
    Ok(Some((typed, raw)))
}

fn merge_changed(raw: &mut Value, before: &Value, after: &Value) {
    if before == after {
        return;
    }
    if let (Some(old), Some(new)) = (before.as_object(), after.as_object()) {
        if !raw.is_object() {
            *raw = Value::Object(serde_json::Map::new());
        }
        for (key, value) in new {
            match old.get(key) {
                Some(previous) if previous != value => {
                    merge_changed(&mut raw[key], previous, value)
                }
                None => raw[key] = value.clone(),
                _ => {}
            }
        }
    } else {
        *raw = after.clone();
    }
}

fn save_config<T: Serialize + DeserializeOwned>(
    path: &Path,
    value: &T,
    update: impl FnOnce(&mut Value, T) -> CoreResult<()>,
) -> CoreResult<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    std::fs::create_dir_all(dir)?;
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join(".config.lock"))?;
    lock.lock()?;

    let existing = read_config(path)?;
    let existing = match existing {
        Some(profile) => Some(profile),
        None => read_config(&path.with_extension("json.temp"))?,
    };
    let payload = if let Some((old, mut raw)) = existing {
        let previous = raw.clone();
        update(&mut raw, old)?;
        if raw == previous {
            return Ok(());
        }
        raw
    } else {
        serde_json::to_value(value)?
    };

    let mut temp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut temp, &payload)?;
    temp.flush()?;
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|err| err.error)?;
    Ok(())
}
