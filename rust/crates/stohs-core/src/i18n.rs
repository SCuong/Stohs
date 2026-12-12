//! Localized UI strings for Stohs.

use crate::config::SupportedLanguage;

include!(concat!(env!("OUT_DIR"), "/stohs_translations.rs"));

use SupportedLanguage as Lang;

pub const LANGUAGES: &[(Lang, &str, &str)] = &[
    (Lang::Arabic, "ar-YE", "العربية"),
    (Lang::Czech, "cs-CZ", "Čeština"),
    (Lang::Danish, "da-DK", "Dansk"),
    (Lang::Dutch, "nl-NL", "Nederlands"),
    (Lang::English, "en-US", "English"),
    (Lang::French, "fr-FR", "Français"),
    (Lang::German, "de-DE", "Deutsch"),
    (Lang::Hebrew, "he-IL", "עברית"),
    (Lang::Hindi, "hi-IN", "हिन्दी"),
    (Lang::Hungarian, "hu-HU", "Magyar"),
    (Lang::Indonesian, "id-ID", "Bahasa Indonesia"),
    (Lang::Italian, "it-IT", "Italiano"),
    (Lang::Japanese, "ja-JP", "日本語"),
    (Lang::Korean, "ko-KR", "한국어"),
    (Lang::MexicanSpanish, "es-MX", "Español (México)"),
    (Lang::Persian, "fa-IR", "فارسی"),
    (Lang::Polish, "pl-PL", "Polski"),
    (Lang::Portuguese, "pt-PT", "Português"),
    (Lang::PortugueseBrazil, "pt-BR", "Português (Brasil)"),
    (Lang::Romanian, "ro-RO", "Română"),
    (Lang::Russian, "ru-RU", "Русский"),
    (Lang::SimplifiedChinese, "zh-CN", "简体中文"),
    (Lang::Spanish, "es-ES", "Español"),
    (Lang::Swedish, "sv-SE", "Svenska"),
    (Lang::Thai, "th-TH", "ไทย"),
    (Lang::TraditionalChinese, "zh-TW", "繁體中文"),
    (Lang::Turkish, "tr-TR", "Türkçe"),
    (Lang::Ukrainian, "uk-UA", "Українська"),
    (Lang::Vietnamese, "vi-VN", "Tiếng Việt"),
];

pub fn system_language(locale: &str) -> Lang {
    if let Some(&(language, _, _)) = LANGUAGES
        .iter()
        .find(|&(_, code, _)| code.eq_ignore_ascii_case(locale))
    {
        return language;
    }
    let neutral = locale.split('-').next().unwrap_or_default();
    match neutral {
        "es" => Lang::Spanish,
        "zh" if locale == "zh-HK" || locale.starts_with("zh-Hant") => Lang::TraditionalChinese,
        _ => LANGUAGES
            .iter()
            .find(|&(_, code, _)| code.split('-').next() == Some(neutral))
            .map_or(Lang::English, |&(language, _, _)| language),
    }
}

pub fn configured_language(setting: Lang, system: Lang) -> Lang {
    if setting == Lang::Automatic {
        system
    } else {
        setting
    }
}

pub fn translate(language: Lang, resource: &str, english: &'static str) -> &'static str {
    let Some(&(_, code, _)) = LANGUAGES.iter().find(|&&(value, _, _)| value == language) else {
        return english;
    };
    let neutral = code.split('-').next().unwrap_or(code);
    let lookup = |resource| {
        [code, neutral]
            .into_iter()
            .filter_map(|locale| TRANSLATIONS.iter().find(|&&(code, _)| code == locale))
            .find_map(|&(_, strings)| {
                strings
                    .binary_search_by_key(&resource, |&(key, _)| key)
                    .ok()
                    .map(|index| strings[index].1)
            })
    };
    if let Some(value) = lookup(resource) {
        return value;
    }
    let legacy = match resource {
        "HotkeySettingsWindow_CaptureRegion" => "MainMenuBuilder_Region",
        "StohsUi_CaptureFolder" => "MainMenuBuilder_ScreenshotsFolder",
        "StohsUi_History" => "MainMenuBuilder_History",
        "StohsUi_RecentCaptures" => "MainMenuBuilder_RecentItems",
        "StohsUi_RecordAction" | "StohsUi_ScreenRecording" => "MainMenuBuilder_ScreenRecording",
        _ => return english,
    };
    lookup(legacy).map_or(english, |value| {
        value.trim_end().trim_end_matches(['.', '…']).trim_end()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Locale {
    English,
    Vietnamese,
}

impl Locale {
    pub fn from_setting(lang: SupportedLanguage, system_is_vi: bool) -> Self {
        match lang {
            SupportedLanguage::Vietnamese => Self::Vietnamese,
            SupportedLanguage::Automatic if system_is_vi => Self::Vietnamese,
            _ => Self::English,
        }
    }

    pub fn strings(self) -> &'static UiStrings {
        match self {
            Self::English => &EN,
            Self::Vietnamese => &VI,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct UiStrings {
    pub app_name: &'static str,
    // Left Navigation (9 entries)
    pub nav_capture: &'static str,
    pub nav_after_capture: &'static str,
    pub nav_tools: &'static str,
    pub nav_history: &'static str,
    pub nav_screenshots_folder: &'static str,
    pub nav_application_settings: &'static str,
    pub nav_task_settings: &'static str,
    pub nav_hotkey_settings: &'static str,
    pub nav_about: &'static str,
    // Capture buttons & menu
    pub capture_region: &'static str,
    pub capture_window: &'static str,
    pub capture_monitor: &'static str,
    pub capture_screen_recording: &'static str,
    pub capture_screen_recording_gif: &'static str,
    pub capture_scrolling: &'static str,
    pub capture_show_cursor: &'static str,
    pub capture_delay: &'static str,
    // After capture tasks
    pub after_save_image: &'static str,
    pub after_save_image_as: &'static str,
    pub after_save_thumbnail: &'static str,
    pub after_copy_image: &'static str,
    pub after_copy_file: &'static str,
    pub after_copy_file_path: &'static str,
    pub after_annotate: &'static str,
    pub after_photo_editor: &'static str,
    pub after_image_effects: &'static str,
    pub after_beautify: &'static str,
    // Tools
    pub tool_image_editor: &'static str,
    pub tool_photo_editor: &'static str,
    pub tool_image_effects: &'static str,
    pub tool_color_picker: &'static str,
    pub tool_screen_color_picker: &'static str,
    // Tray & Hotkeys
    pub tray_show_stohs: &'static str,
    pub tray_exit: &'static str,
    pub hotkeys_title: &'static str,
    pub hotkeys_add: &'static str,
    pub hotkeys_remove: &'static str,
    pub hotkeys_reset: &'static str,
    pub hotkeys_disabled_banner: &'static str,
    // Editor
    pub editor_copy: &'static str,
    pub editor_save: &'static str,
    pub editor_save_as: &'static str,
    pub editor_pin: &'static str,
    pub editor_continue: &'static str,
    pub editor_cancel: &'static str,
    pub editor_undo: &'static str,
    pub editor_redo: &'static str,
}

pub static EN: UiStrings = UiStrings {
    app_name: "Stohs",
    nav_capture: "Capture",
    nav_after_capture: "After capture tasks",
    nav_tools: "Tools",
    nav_history: "History",
    nav_screenshots_folder: "Screenshots folder",
    nav_application_settings: "Application settings...",
    nav_task_settings: "Task settings...",
    nav_hotkey_settings: "Hotkey settings...",
    nav_about: "About...",
    capture_region: "Region",
    capture_window: "Window",
    capture_monitor: "Monitor",
    capture_screen_recording: "Screen recording",
    capture_screen_recording_gif: "Screen recording (GIF)",
    capture_scrolling: "Scrolling capture",
    capture_show_cursor: "Show cursor",
    capture_delay: "Screenshot delay",
    after_save_image: "Save image to file",
    after_save_image_as: "Save image to file as...",
    after_save_thumbnail: "Save thumbnail image to file",
    after_copy_image: "Copy image to clipboard",
    after_copy_file: "Copy file to clipboard",
    after_copy_file_path: "Copy file path to clipboard",
    after_annotate: "Annotate image",
    after_photo_editor: "Open in photo editor",
    after_image_effects: "Add image effects",
    after_beautify: "Beautify image",
    tool_image_editor: "Image editor...",
    tool_photo_editor: "Photo editor...",
    tool_image_effects: "Image effects...",
    tool_color_picker: "Color picker...",
    tool_screen_color_picker: "Screen color picker...",
    tray_show_stohs: "Show Stohs",
    tray_exit: "Exit",
    hotkeys_title: "Stohs hotkeys",
    hotkeys_add: "Add",
    hotkeys_remove: "Remove",
    hotkeys_reset: "Reset",
    hotkeys_disabled_banner: "Hotkeys are disabled",
    editor_copy: "Copy",
    editor_save: "Save",
    editor_save_as: "Save as...",
    editor_pin: "Pin to screen",
    editor_continue: "Continue",
    editor_cancel: "Cancel",
    editor_undo: "Undo",
    editor_redo: "Redo",
};

pub static VI: UiStrings = UiStrings {
    app_name: "Stohs",
    nav_capture: "Chụp ảnh",
    nav_after_capture: "Tác vụ sau khi chụp",
    nav_tools: "Công cụ",
    nav_history: "Lịch sử",
    nav_screenshots_folder: "Thư mục ảnh chụp",
    nav_application_settings: "Cài đặt ứng dụng...",
    nav_task_settings: "Cài đặt tác vụ...",
    nav_hotkey_settings: "Cài đặt phím tắt...",
    nav_about: "Giới thiệu...",
    capture_region: "Vùng chọn",
    capture_window: "Cửa sổ",
    capture_monitor: "Màn hình",
    capture_screen_recording: "Quay màn hình",
    capture_screen_recording_gif: "Quay màn hình (GIF)",
    capture_scrolling: "Chụp cuộn trang",
    capture_show_cursor: "Hiện con trỏ",
    capture_delay: "Độ trễ chụp",
    after_save_image: "Lưu ảnh thành tệp",
    after_save_image_as: "Lưu ảnh thành tệp khác...",
    after_save_thumbnail: "Lưu ảnh thu nhỏ thành tệp",
    after_copy_image: "Sao chép ảnh vào clipboard",
    after_copy_file: "Sao chép tệp vào clipboard",
    after_copy_file_path: "Sao chép đường dẫn tệp",
    after_annotate: "Chú thích ảnh",
    after_photo_editor: "Mở trong trình sửa ảnh",
    after_image_effects: "Thêm hiệu ứng ảnh",
    after_beautify: "Làm đẹp ảnh",
    tool_image_editor: "Trình chỉnh sửa ảnh...",
    tool_photo_editor: "Trình sửa ảnh...",
    tool_image_effects: "Hiệu ứng ảnh...",
    tool_color_picker: "Bảng chọn màu...",
    tool_screen_color_picker: "Lấy màu trên màn hình...",
    tray_show_stohs: "Hiện Stohs",
    tray_exit: "Thoát",
    hotkeys_title: "Phím tắt Stohs",
    hotkeys_add: "Thêm",
    hotkeys_remove: "Xóa",
    hotkeys_reset: "Đặt lại",
    hotkeys_disabled_banner: "Phím tắt đang bị tắt",
    editor_copy: "Sao chép",
    editor_save: "Lưu",
    editor_save_as: "Lưu thành...",
    editor_pin: "Ghim lên màn hình",
    editor_continue: "Tiếp tục",
    editor_cancel: "Hủy",
    editor_undo: "Hoàn tác",
    editor_redo: "Làm lại",
};
