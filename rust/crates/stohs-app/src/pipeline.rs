//! Full Capture -> Region Overlay -> After-Capture / Editor -> Clipboard / Save / History / Toast pipeline.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::Local;
use sha2::{Digest, Sha256};
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, FileExistAction, HotkeyType, ImageEditorOptions,
    ImageFormat, TaskSettings, TaskSettingsImage,
};
use stohs_core::history::HistoryItem;
#[cfg(feature = "sqlite")]
use stohs_core::history::HistoryStore;
use stohs_core::image_io::{
    PixelRect, RgbaImage, decode_image_file, encode_png, encode_with_settings, generate_thumbnail,
    write_bytes_atomic, write_new_bytes_atomic,
};
use stohs_core::name_parser::{
    NameContext, format_file_name, format_pixel_info, resolve_output_path_for_stem,
    sanitize_file_component,
};
use stohs_core::paths::AppPaths;
use stohs_core::{CoreError, CoreResult};
use stohs_editor::photo_project::PhotoProject;
use stohs_ui::editor_window::CursorStamp;
use stohs_ui::{AfterCaptureView, EditorAction, EditorView, RecentCaptureCard, apply_stohs_theme};
use stohs_win32::capture::{capture_screen_rect, cursor_capture_composite};
use stohs_win32::clipboard::{set_clipboard_file_drop, set_clipboard_image, set_clipboard_text};
use stohs_win32::d3d11_host::{EguiAppUi, EguiD3D11Window, HostWindowOptions};
use stohs_win32::dpi::{
    active_monitor_at_cursor, enumerate_monitors, foreground_window_rect, virtual_screen_bounds,
};
use stohs_win32::overlay::{OverlayCaptureOutput, OverlayMode, RegionOverlayHost};
use stohs_win32::overlay_state::ScreenRect;
use stohs_win32::pin::{PinWindowOptions, show_pin_window};
use stohs_win32::sound::play_capture_sound;
use stohs_win32::toast::{ToastHost, ToastPayload};
use stohs_win32::uia::UiaCacheManager;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, IDC_ARROW, IDC_CROSS, IDC_HAND, IDC_HELP, IDC_IBEAM, IDC_SIZEALL, IDC_WAIT,
    MSG, PM_REMOVE, PeekMessageW, PostQuitMessage, TranslateMessage, WM_QUIT, WaitMessage,
};

#[derive(Default)]
pub struct PipelineOutcome {
    pub recording: Option<crate::recording::ActiveRecording>,
    pub card: Option<RecentCaptureCard>,
    pub saved_path: Option<PathBuf>,
    pub history_item: Option<HistoryItem>,
    pub last_region: Option<ScreenRect>,
    pub toast: Option<ToastPayload>,
    pub modified_config: bool,
    pub modified_hotkeys: bool,
}

type CapturedRegions = (Vec<(ScreenRect, RgbaImage)>, Option<ScreenRect>);

pub struct PipelineEnv<'a> {
    pub controller_hwnd: HWND,
    pub paths: &'a AppPaths,
    pub config: &'a mut ApplicationConfig,
    pub task_settings: &'a mut TaskSettings,
    pub is_default_task: bool,
    pub overlay: &'a mut RegionOverlayHost,
    pub toast: &'a mut ToastHost,
    pub uia: &'a UiaCacheManager,
    pub last_region: Option<ScreenRect>,
    pub next_card_id: &'a mut u64,
    pub logger: Option<&'a stohs_core::logging::FileLogger>,
    #[cfg(feature = "sqlite")]
    pub history_store: Option<&'a mut HistoryStore>,
}

/// Capture and process a single capture/tool job cleanly from start to finish.
pub fn execute_capture_job(
    job: HotkeyType,
    target_hwnd: Option<isize>,
    monitor_index: Option<usize>,
    env: &mut PipelineEnv<'_>,
) -> PipelineOutcome {
    let default_snapshot = env.config.default_task_settings.clone();
    let effective = env.task_settings.resolve_safe(&default_snapshot);

    match job {
        HotkeyType::ScreenColorPicker => return run_screen_color_picker(env),
        HotkeyType::ImageEditor => {
            open_standalone_editor(
                EditorSource::Empty,
                env.controller_hwnd,
                crate::app::resolved_dark_theme(&env.config.theme_options),
                env.paths,
                env.config,
                Some(&effective),
            );
            return PipelineOutcome::default();
        }
        HotkeyType::PhotoEditor => {
            match stohs_win32::file_dialog::choose_open_photo(env.controller_hwnd) {
                Ok(Some(path)) => open_standalone_editor(
                    EditorSource::PhotoFile(&path),
                    env.controller_hwnd,
                    crate::app::resolved_dark_theme(&env.config.theme_options),
                    env.paths,
                    env.config,
                    Some(&effective),
                ),
                Ok(None) => {}
                Err(error) => show_image_open_error(env.controller_hwnd, &error.to_string()),
            }
            return PipelineOutcome::default();
        }
        HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF => {
            return start_recording(job, &effective, env);
        }
        HotkeyType::PinToScreenFromClipboard => {
            if let Ok(Some(img)) = stohs_win32::clipboard::read_clipboard_image(env.controller_hwnd)
            {
                let _ = show_pin_window(img, PinWindowOptions::default());
            }
            return PipelineOutcome::default();
        }
        _ => {}
    }

    if effective.capture_settings.screenshot_delay > 0.0 {
        let ms = (effective.capture_settings.screenshot_delay * 1000.0).clamp(0.0, 30_000.0) as u64;
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }

    let captured = match acquire_image_for_job(job, target_hwnd, monitor_index, &effective, env) {
        Some(c) => c,
        None => return PipelineOutcome::default(),
    };

    let (mut regions_and_images, last_region) = captured;
    let mut final_outcome = PipelineOutcome {
        last_region,
        ..Default::default()
    };

    for (_rect, image) in regions_and_images.drain(..) {
        let one =
            process_captured_image(image, job == HotkeyType::RectangleRegion, &effective, env);
        if one.card.is_some() {
            final_outcome.card = one.card;
        }
        if one.saved_path.is_some() {
            final_outcome.saved_path = one.saved_path;
        }
        if one.history_item.is_some() {
            final_outcome.history_item = one.history_item;
        }
        if one.toast.is_some() {
            final_outcome.toast = one.toast;
        }
        final_outcome.modified_config |= one.modified_config;
        final_outcome.modified_hotkeys |= one.modified_hotkeys;
    }

    show_capture_toast(&final_outcome, env);
    final_outcome
}

pub fn process_supplied_image(image: RgbaImage, env: &mut PipelineEnv<'_>) -> PipelineOutcome {
    let effective = env
        .task_settings
        .resolve_safe(&env.config.default_task_settings);
    let result = process_captured_image(image, false, &effective, env);
    show_capture_toast(&result, env);
    result
}

fn show_capture_toast(outcome: &PipelineOutcome, env: &mut PipelineEnv<'_>) {
    if let Some(toast_payload) = &outcome.toast {
        let saved_for_click = outcome.saved_path.clone();
        let ctrl_raw = env.controller_hwnd.0 as isize;
        let _ = env.toast.show(toast_payload.clone(), move |action| {
            handle_toast_click(action, saved_for_click.as_deref(), HWND(ctrl_raw as *mut _));
        });
    }
}

fn start_recording(
    job: HotkeyType,
    effective: &TaskSettings,
    env: &mut PipelineEnv<'_>,
) -> PipelineOutcome {
    let capture = &effective.capture_settings;
    let mp4 = job == HotkeyType::ScreenRecorder;
    let extension = if mp4 { "mp4" } else { "gif" };
    let mut options = capture.region_capture_options.clone();
    options.multi_region_mode = false;
    let selection = env.overlay.run_capture(
        &options,
        OverlayMode::RegionCapture {
            multi_region: false,
            quick_capture: options.quick_capture,
        },
        env.uia,
    );
    let mut outcome = PipelineOutcome::default();
    match selection {
        Ok((OverlayCaptureOutput::RegionCaptured { image, mut bounds }, _)) => {
            if mp4 {
                bounds.width &= !1;
                bounds.height &= !1;
                if !bounds.is_valid() {
                    show_action_error(
                        env.controller_hwnd,
                        "Stohs — Could not start recording",
                        "Choose a larger region for MP4.",
                    );
                    return outcome;
                }
            }
            let started = (|| -> Result<_, Box<dyn std::error::Error>> {
                let mut ctx = make_name_ctx(&image, env.config);
                let name =
                    format_file_name(&effective.upload_settings.name_format_pattern, &mut ctx);
                let root = effective_screenshots_root(env.paths, env.config, effective);
                let target = resolve_output_path_for_stem(
                    &root,
                    &env.config.save_image_sub_folder_pattern,
                    &name,
                    extension,
                    FileExistAction::Overwrite,
                    &mut ctx,
                )?;
                crate::recording::ActiveRecording::start(
                    bounds,
                    capture.clone(),
                    target,
                    env.controller_hwnd,
                    crate::app::WM_APP_MAIN_UI_WAKE,
                    crate::app::resolved_dark_theme(&env.config.theme_options),
                    effective.image_settings.file_exist_action,
                )
            })();
            match started {
                Ok(recording) => {
                    outcome.recording = Some(recording);
                    outcome.modified_config = true;
                }
                Err(err) => show_action_error(
                    env.controller_hwnd,
                    "Stohs — Could not start recording",
                    &err.to_string(),
                ),
            }
        }
        Ok(_) => {}
        Err(err) => show_action_error(
            env.controller_hwnd,
            "Stohs — Could not select recording region",
            &err.to_string(),
        ),
    }
    outcome
}

fn run_screen_color_picker(env: &mut PipelineEnv<'_>) -> PipelineOutcome {
    let effective = env
        .task_settings
        .resolve_safe(&env.config.default_task_settings);
    let picker = effective.tools_settings.screen_color_picker_options;
    let mode = OverlayMode::ColorPicker {
        show_magnifier: picker.show_magnifier,
        info_text: picker.info_text,
    };
    let selected = env.overlay.run_capture(
        &effective.capture_settings.region_capture_options,
        mode,
        env.uia,
    );
    let (rgb, point, control_pressed) = match selected {
        Ok((
            OverlayCaptureOutput::ColorPicked {
                rgb,
                point,
                control_pressed,
            },
            _,
        )) => (rgb, point, control_pressed),
        Ok(_) => return PipelineOutcome::default(),
        Err(err) => {
            show_action_error(
                env.controller_hwnd,
                "Stohs — Screen color picker",
                &err.to_string(),
            );
            return PipelineOutcome::default();
        }
    };
    let template = if control_pressed {
        &picker.format_ctrl
    } else {
        &picker.format
    };
    if template.is_empty() {
        return PipelineOutcome::default();
    }
    let text = format_pixel_info(template, rgb, point.x, point.y);
    match set_clipboard_text(env.controller_hwnd, &text) {
        Ok(()) => {
            play_capture_sound(effective.general_settings.play_sound_after_action, None);
            if effective
                .general_settings
                .show_toast_notification_after_task_completed
            {
                let payload = ToastPayload {
                    title: "Copied color".into(),
                    subtitle: text,
                    thumbnail: None,
                    dark_theme: crate::app::resolved_dark_theme(&env.config.theme_options),
                    settings: effective.general_settings,
                };
                let _ = env.toast.show(payload, |_| {});
            }
        }
        Err(err) => show_action_error(
            env.controller_hwnd,
            "Stohs — Clipboard copy failed",
            &err.to_string(),
        ),
    }
    PipelineOutcome::default()
}

fn acquire_image_for_job(
    job: HotkeyType,
    target_hwnd: Option<isize>,
    monitor_index: Option<usize>,
    effective: &TaskSettings,
    env: &mut PipelineEnv<'_>,
) -> Option<CapturedRegions> {
    let show_cursor = effective.capture_settings.show_cursor;
    let cursor = if show_cursor {
        stohs_win32::capture::capture_cursor()
    } else {
        None
    };

    match job {
        HotkeyType::ScrollingCapture => {
            let original_focus = crate::scrolling_capture::foreground();
            let mut options = effective.capture_settings.region_capture_options.clone();
            options.multi_region_mode = false;
            let (selection, _) = env
                .overlay
                .run_capture(
                    &options,
                    OverlayMode::RegionCapture {
                        multi_region: false,
                        quick_capture: options.quick_capture,
                    },
                    env.uia,
                )
                .ok()?;
            let OverlayCaptureOutput::RegionCaptured { bounds, .. } = selection else {
                return None;
            };
            match crate::scrolling_capture::capture(
                bounds,
                original_focus,
                &effective.capture_settings.scrolling_capture_options,
            ) {
                Ok(Some(image)) => Some((vec![(bounds, image)], Some(bounds))),
                Ok(None) => None,
                Err(err) => {
                    show_action_error(
                        env.controller_hwnd,
                        "Stohs — Scrolling capture interrupted",
                        &err.to_string(),
                    );
                    None
                }
            }
        }
        HotkeyType::RectangleRegion | HotkeyType::RectangleTransparent => {
            let mut opts = effective.capture_settings.region_capture_options.clone();
            if job == HotkeyType::RectangleTransparent {
                opts.background_dim_strength = 0;
            }
            let mode = OverlayMode::RegionCapture {
                multi_region: opts.multi_region_mode,
                quick_capture: opts.quick_capture,
            };
            let (output, _metrics) = match env.overlay.run_capture(&opts, mode, env.uia) {
                Ok(res) => res,
                Err(err) => {
                    tracing::error!("Region overlay capture failed: {err}");
                    if let Some(logger) = env.logger {
                        logger
                            .write_line_immediate(&format!("Region overlay capture failed: {err}"));
                    }
                    return None;
                }
            };
            match output {
                OverlayCaptureOutput::RegionCaptured { mut image, bounds } => {
                    if let Some(ref c) = cursor {
                        cursor_capture_composite(&mut image, bounds, c);
                    }
                    Some((vec![(bounds, image)], Some(bounds)))
                }
                OverlayCaptureOutput::MultiRegionCaptured { mut images } => {
                    let last = images.last().map(|(r, _)| *r);
                    if let Some(ref c) = cursor {
                        for (r, img) in &mut images {
                            cursor_capture_composite(img, *r, c);
                        }
                    }
                    Some((images, last))
                }
                OverlayCaptureOutput::Cancelled | OverlayCaptureOutput::ColorPicked { .. } => None,
            }
        }
        HotkeyType::PrintScreen => {
            let bounds = virtual_screen_bounds();
            let mut img = capture_screen_rect(bounds).ok()?;
            if let Some(ref c) = cursor {
                cursor_capture_composite(&mut img, bounds, c);
            }
            Some((vec![(bounds, img)], env.last_region))
        }
        HotkeyType::ActiveMonitor => {
            let monitors = enumerate_monitors();
            let mon = monitor_index
                .and_then(|i| monitors.get(i).cloned())
                .unwrap_or_else(active_monitor_at_cursor);
            let mut img = capture_screen_rect(mon.bounds).ok()?;
            if let Some(ref c) = cursor {
                cursor_capture_composite(&mut img, mon.bounds, c);
            }
            Some((vec![(mon.bounds, img)], env.last_region))
        }
        HotkeyType::ActiveWindow | HotkeyType::CustomWindow => {
            let rect = if job == HotkeyType::CustomWindow {
                target_hwnd.and_then(stohs_win32::capture::window_rect_for_hwnd)?
            } else {
                foreground_window_rect()?
            };
            let mut img = capture_screen_rect(rect).ok()?;
            if let Some(ref c) = cursor {
                cursor_capture_composite(&mut img, rect, c);
            }
            Some((vec![(rect, img)], env.last_region))
        }
        HotkeyType::LastRegion => {
            let rect = env.last_region?;
            let mut img = capture_screen_rect(rect).ok()?;
            if let Some(ref c) = cursor {
                cursor_capture_composite(&mut img, rect, c);
            }
            Some((vec![(rect, img)], Some(rect)))
        }
        _ => None,
    }
}

fn process_captured_image(
    mut image: RgbaImage,
    region_capture: bool,
    effective: &TaskSettings,
    env: &mut PipelineEnv<'_>,
) -> PipelineOutcome {
    let mut outcome = PipelineOutcome::default();
    let mut jobs = effective.after_capture_job.without_upload_tasks();

    let mut name_ctx = make_name_ctx(&image, env.config);
    let mut saved_name = format_file_name(
        &effective.upload_settings.name_format_pattern,
        &mut name_ctx,
    );

    // 1. Optional AfterCaptureWindow modal prompt
    if jobs.contains(AfterCaptureTasks::SHOW_AFTER_CAPTURE_WINDOW) {
        match run_modal_after_capture(
            env.task_settings.clone(),
            &env.config.default_task_settings,
            saved_name.clone(),
            image.clone(),
            env.is_default_task,
            crate::app::resolved_dark_theme(&env.config.theme_options),
        ) {
            Some(ac_out) if ac_out.accepted => {
                jobs = ac_out.selected_tasks.without_upload_tasks();
                if ac_out.modified_override {
                    env.task_settings.use_default_after_capture_job = false;
                    outcome.modified_hotkeys = !env.is_default_task;
                }
                if !env.is_default_task && env.task_settings.use_default_after_capture_job {
                    // Updating default updates inheritance naturally
                    env.task_settings.after_capture_job = jobs;
                } else {
                    env.task_settings.after_capture_job = jobs;
                }
                if !ac_out.file_name.trim().is_empty() {
                    saved_name = ac_out.file_name.trim().to_string();
                }
                outcome.modified_config = true;
            }
            _ => return outcome,
        }
    }

    // 2. Optional Beautify image pass
    if jobs.contains(AfterCaptureTasks::BEAUTIFY_IMAGE) {
        match run_modal_editor(
            image,
            EditorMode::Task {
                auto_copy: false,
                suppress_auto_copy: true,
                workspace: EditorWorkspace::Beautify,
            },
            env.controller_hwnd,
            crate::app::resolved_dark_theme(&env.config.theme_options),
            &effective.tools_settings.image_editor_options,
        ) {
            Some(beautified) => image = beautified,
            None => return outcome,
        }
    }

    let effects = &effective.image_settings;
    if jobs.contains(AfterCaptureTasks::ADD_IMAGE_EFFECTS)
        && (region_capture || !effects.image_effect_only_region_capture)
        && let Some(index) = stohs_core::image_effects::selected_preset(effects)
        && let Err(error) = stohs_core::image_effects::apply_preset(
            &mut image,
            &effects.image_effect_presets[index],
        )
    {
        show_action_error(
            env.controller_hwnd,
            "Stohs — Could not apply image effects",
            &error.to_string(),
        );
        return outcome;
    }

    // 3. Optional Image Editor task mode (honoring `suppress_auto_copy_to_clipboard`)
    if jobs.contains(AfterCaptureTasks::ANNOTATE_IMAGE) {
        let suppress_auto_copy = !jobs.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD);
        let auto_copy = effective
            .tools_settings
            .image_editor_options
            .auto_copy_image_to_clipboard;
        match run_modal_editor(
            image,
            EditorMode::Task {
                auto_copy,
                suppress_auto_copy,
                workspace: EditorWorkspace::Annotation,
            },
            env.controller_hwnd,
            crate::app::resolved_dark_theme(&env.config.theme_options),
            &effective.tools_settings.image_editor_options,
        ) {
            Some(edited) => image = edited,
            None => return outcome,
        }
    }

    if jobs.contains(AfterCaptureTasks::OPEN_IN_PHOTO_EDITOR)
        && let Some(edited) = run_modal_editor(
            image.clone(),
            EditorMode::Task {
                auto_copy: false,
                suppress_auto_copy: true,
                workspace: EditorWorkspace::Photo,
            },
            env.controller_hwnd,
            crate::app::resolved_dark_theme(&env.config.theme_options),
            &effective.tools_settings.image_editor_options,
        )
    {
        image = edited;
    }

    let mut clipboard_result = if jobs.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD) {
        Some(
            set_clipboard_image(
                env.controller_hwnd,
                &image,
                env.config.default_clipboard_copy_image_fill_background,
                env.config.use_alternative_clipboard_copy_image,
            )
            .map(|()| "Image copied to clipboard"),
        )
    } else {
        None
    };

    name_ctx.image_width = image.width;
    name_ctx.image_height = image.height;
    let files = save_capture_files(&image, jobs, &saved_name, &mut name_ctx, effective, env);
    let saved_path = files.saved_path;
    if let Some(name) = saved_path.as_deref().and_then(Path::file_name) {
        saved_name = name.to_string_lossy().into_owned();
        outcome.modified_config = true;
    }

    // 6. Copy file / copy path / Pin to screen / Reveal in Explorer
    if let Some(ref p) = saved_path {
        if jobs.contains(AfterCaptureTasks::COPY_FILE_TO_CLIPBOARD) {
            clipboard_result = Some(
                set_clipboard_file_drop(env.controller_hwnd, p)
                    .map(|()| "File copied to clipboard"),
            );
        } else if jobs.contains(AfterCaptureTasks::COPY_FILE_PATH_TO_CLIPBOARD) {
            clipboard_result = Some(
                set_clipboard_text(env.controller_hwnd, &p.to_string_lossy())
                    .map(|()| "File path copied to clipboard"),
            );
        }
        if jobs.contains(AfterCaptureTasks::SHOW_IN_EXPLORER) {
            open_in_shell(p.parent().unwrap_or(p));
        }
    }
    if jobs.contains(AfterCaptureTasks::PIN_TO_SCREEN) {
        let _ = show_pin_window(image.clone(), PinWindowOptions::default());
    }

    // 7. History persistence + Main Window card + Sound + Toast
    let now_str = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    #[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
    let mut history_id: Option<i64> = None;
    if env.config.history_save_tasks
        && let Some(ref p) = saved_path
    {
        #[cfg_attr(not(feature = "sqlite"), allow(unused_mut))]
        let mut item = HistoryItem::new_image(&saved_name, p.to_string_lossy(), &now_str);
        #[cfg(feature = "sqlite")]
        if let Some(ref mut store) = env.history_store
            && let Ok(id) = store.insert(&mut item)
        {
            item.id = id;
            history_id = Some(id);
        }
        outcome.history_item = Some(item);
    }

    let thumb_small = generate_thumbnail(&image, 220, 140, false).ok().flatten();
    let card_id = *env.next_card_id;
    *env.next_card_id = env.next_card_id.saturating_add(1);

    outcome.card = Some(RecentCaptureCard {
        card_id,
        history_id,
        file_name: saved_name.clone(),
        file_path: saved_path.clone(),
        width: image.width,
        height: image.height,
        timestamp: now_str,
        thumbnail: thumb_small.clone(),
    });
    outcome.saved_path = saved_path.clone();

    play_capture_sound(effective.general_settings.play_sound_after_capture, None);

    let copy_failed = matches!(clipboard_result, Some(Err(_)));
    let mut notification = effective.general_settings.clone();
    if notification.show_toast_notification_after_task_completed
        || copy_failed
        || files.error.is_some()
    {
        notification.show_toast_notification_after_task_completed = true;
        let title = if files.error.is_some() {
            "Capture save failed"
        } else if copy_failed {
            "Clipboard copy failed"
        } else if files.cancelled {
            "Save cancelled"
        } else {
            "Capture completed"
        };
        let sub = if let Some(error) = files.error {
            error
        } else {
            match clipboard_result {
                Some(Err(err)) => format!("{err}. Try copying again."),
                Some(Ok(action)) => format!("{}x{} — {action}", image.width, image.height),
                None => saved_path.as_ref().map_or_else(
                    || format!("{}x{}", image.width, image.height),
                    |path| format!("{}x{} — {}", image.width, image.height, path.display()),
                ),
            }
        };
        outcome.toast = Some(ToastPayload {
            title: title.to_string(),
            subtitle: sub,
            thumbnail: thumb_small,
            dark_theme: crate::app::resolved_dark_theme(&env.config.theme_options),
            settings: notification,
        });
    }

    outcome
}

#[derive(Default)]
struct CaptureFiles {
    saved_path: Option<PathBuf>,
    error: Option<String>,
    cancelled: bool,
}

fn save_capture_files(
    image: &RgbaImage,
    jobs: AfterCaptureTasks,
    name: &str,
    ctx: &mut NameContext,
    effective: &TaskSettings,
    env: &PipelineEnv<'_>,
) -> CaptureFiles {
    use AfterCaptureTasks as Tasks;
    let mut result = CaptureFiles::default();
    if !jobs.intersects(
        Tasks::SAVE_IMAGE_TO_FILE
            | Tasks::SAVE_IMAGE_TO_FILE_DIALOG
            | Tasks::SAVE_THUMBNAIL_TO_FILE,
    ) {
        return result;
    }
    let output = (|| -> Result<(), Box<dyn std::error::Error>> {
        let encoded = encode_with_settings(image, &effective.image_settings)?;
        let extension = encoded.format.extension();
        let root = effective_screenshots_root(env.paths, env.config, effective);
        let suggested = resolve_output_path_for_stem(
            &root,
            &env.config.save_image_sub_folder_pattern,
            name,
            extension,
            FileExistAction::Overwrite,
            ctx,
        )?;
        if jobs.contains(Tasks::SAVE_IMAGE_TO_FILE) {
            match save_image_bytes(
                env.controller_hwnd,
                &suggested,
                &encoded.bytes,
                effective.image_settings.file_exist_action,
            ) {
                Ok(Some(path)) => result.saved_path = Some(path),
                Ok(None) => result.cancelled = true,
                Err(err) => result.error = Some(err.to_string()),
            }
        }
        if jobs.contains(Tasks::SAVE_IMAGE_TO_FILE_DIALOG) {
            if env.paths.sandbox {
                result.cancelled = true;
            } else if let Some(path) = stohs_win32::file_dialog::choose_save_path(
                env.controller_hwnd,
                &suggested,
                &[extension],
            )? {
                match save_image_bytes(
                    env.controller_hwnd,
                    &path,
                    &encoded.bytes,
                    FileExistAction::Ask,
                )? {
                    Some(path) => result.saved_path = Some(path),
                    None => result.cancelled = true,
                }
            } else {
                result.cancelled = true;
            }
        }

        if jobs.contains(Tasks::SAVE_THUMBNAIL_TO_FILE)
            && let Some(thumb) = generate_thumbnail(
                image,
                effective.image_settings.thumbnail_width,
                effective.image_settings.thumbnail_height,
                effective.image_settings.thumbnail_check_size,
            )?
        {
            let original = result.saved_path.as_deref().unwrap_or(&suggested);
            let stem = original
                .file_stem()
                .and_then(|name| name.to_str())
                .unwrap_or("image");
            let suffix = sanitize_file_component(&effective.image_settings.thumbnail_name);
            let thumb_path = original.with_file_name(format!("{stem}{suffix}.png"));
            let png = encode_png(&thumb, effective.image_settings.image_png_bit_depth, 1)?;
            if thumb_path == original || suffix.is_empty() {
                return Err(CoreError::UnsafePath(
                    "Thumbnail suffix must distinguish it from the original image".into(),
                )
                .into());
            }
            let _ = save_image_bytes(
                env.controller_hwnd,
                &thumb_path,
                &png,
                effective.image_settings.file_exist_action,
            )?;
        }
        Ok(())
    })();
    if let Err(err) = output {
        result.error = Some(err.to_string());
    }
    result
}

fn save_image_bytes(
    owner: HWND,
    path: &Path,
    bytes: &[u8],
    action: FileExistAction,
) -> CoreResult<Option<PathBuf>> {
    if action == FileExistAction::Overwrite {
        write_bytes_atomic(path, bytes)?;
        return Ok(Some(path.to_owned()));
    }
    match write_new_bytes_atomic(path, bytes) {
        Ok(()) => return Ok(Some(path.to_owned())),
        Err(CoreError::FileAlreadyExists(_)) if action == FileExistAction::Ask => {
            if confirm_replace(owner, path) {
                write_bytes_atomic(path, bytes)?;
                return Ok(Some(path.to_owned()));
            }
            return Ok(None);
        }
        Err(CoreError::FileAlreadyExists(_)) if action == FileExistAction::UniqueName => {}
        Err(err) => return Err(err),
    }

    let stem = path.file_stem().unwrap_or_default().to_string_lossy();
    let extension = path
        .extension()
        .map(|ext| format!(".{}", ext.to_string_lossy()))
        .unwrap_or_default();
    for index in 1..=10_000 {
        let candidate = path.with_file_name(format!("{stem} ({index}){extension}"));
        if candidate.try_exists()? {
            continue;
        }
        match write_new_bytes_atomic(&candidate, bytes) {
            Ok(()) => return Ok(Some(candidate)),
            Err(CoreError::FileAlreadyExists(_)) => continue,
            Err(err) => return Err(err),
        }
    }
    Err(CoreError::UnsafePath(
        "Could not reserve a unique filename".into(),
    ))
}

pub(crate) fn confirm_replace(owner: HWND, path: &Path) -> bool {
    use stohs_win32::single_instance::to_wide;
    use windows::Win32::UI::WindowsAndMessaging::{
        IDYES, MB_DEFBUTTON2, MB_ICONWARNING, MB_YESNO, MessageBoxW,
    };
    use windows::core::{PCWSTR, w};

    let message = to_wide(&format!("Replace the existing file?\n{}", path.display()));
    // SAFETY: The GUI-thread owner and NUL-terminated text remain valid throughout the prompt.
    let response = unsafe {
        MessageBoxW(
            Some(owner),
            PCWSTR(message.as_ptr()),
            w!("Stohs"),
            MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING,
        )
    };
    response == IDYES
}

#[derive(Clone, Copy)]
pub enum EditorSource<'a> {
    Empty,
    Clipboard,
    File(&'a Path),
    PhotoFile(&'a Path),
}

pub fn open_standalone_editor(
    source: EditorSource<'_>,
    controller_hwnd: HWND,
    dark_theme: bool,
    paths: &AppPaths,
    config: &mut ApplicationConfig,
    task_override: Option<&TaskSettings>,
) {
    use stohs_editor::photo_project::PhotoProject;
    let project = match source {
        EditorSource::PhotoFile(path) if is_photo_project(path) => match PhotoProject::open(path) {
            Ok(project) => Some(project),
            Err(error) => {
                show_image_open_error(controller_hwnd, &error.to_string());
                return;
            }
        },
        _ => None,
    };
    let selected = if let Some(project) = &project {
        RgbaImage::new(project.width, project.height).map_err(|error| error.to_string())
    } else {
        match source {
            EditorSource::File(path) | EditorSource::PhotoFile(path) => {
                decode_image_file(path).map_err(|err| err.to_string())
            }
            EditorSource::Clipboard => {
                stohs_win32::clipboard::read_clipboard_image(controller_hwnd)
                    .map_err(|err| err.to_string())
                    .and_then(|img| {
                        img.ok_or_else(|| "The clipboard does not contain an image.".to_string())
                    })
            }
            EditorSource::Empty => RgbaImage::new(800, 500).map_err(|err| err.to_string()),
        }
    };
    let base = match selected {
        Ok(img) => img,
        Err(detail) => {
            show_image_open_error(controller_hwnd, &detail);
            return;
        }
    };

    let mut ctx = make_name_ctx(&base, config);
    let task = task_override.unwrap_or(&config.default_task_settings);
    let root = effective_screenshots_root(paths, config, task);
    let name = format_file_name(&task.upload_settings.name_format_pattern, &mut ctx);
    let default_extension = match task.image_settings.image_format {
        ImageFormat::Jpeg => "jpg",
        ImageFormat::Bmp => "bmp",
        _ => "png",
    };
    let suggested = match resolve_output_path_for_stem(
        &root,
        &config.save_image_sub_folder_pattern,
        &name,
        default_extension,
        FileExistAction::Overwrite,
        &mut ctx,
    ) {
        Ok(path) => path,
        Err(err) => {
            show_action_error(
                controller_hwnd,
                "Stohs — Invalid save destination",
                &err.to_string(),
            );
            return;
        }
    };
    let initial = match source {
        EditorSource::File(path) | EditorSource::PhotoFile(path) => Some(path.to_owned()),
        _ => None,
    };
    let workspace = if matches!(source, EditorSource::PhotoFile(_)) {
        EditorWorkspace::Photo
    } else {
        EditorWorkspace::Annotation
    };
    let _ = run_modal_editor(
        base,
        EditorMode::Standalone(
            EditorFileTarget {
                current: initial,
                suggested,
                settings: &task.image_settings,
                sandbox: paths.sandbox,
                project,
            },
            workspace,
        ),
        controller_hwnd,
        dark_theme,
        &task.tools_settings.image_editor_options,
    );
}

pub fn show_image_open_error(owner: HWND, detail: &str) {
    show_action_error(owner, "Stohs — Could not open image", detail);
}

pub fn show_action_error(owner: HWND, title: &str, detail: &str) {
    use stohs_win32::single_instance::to_wide;
    use windows::Win32::UI::WindowsAndMessaging::{MB_ICONWARNING, MB_OK, MessageBoxW};
    use windows::core::PCWSTR;

    let title = to_wide(title);
    let text = to_wide(detail);
    // SAFETY: The GUI-thread owner HWND and both NUL-terminated UTF-16 buffers outlive the call.
    unsafe {
        let _ = MessageBoxW(
            Some(owner),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | MB_ICONWARNING,
        );
    }
}

pub fn effective_screenshots_root(
    paths: &AppPaths,
    config: &ApplicationConfig,
    task: &TaskSettings,
) -> PathBuf {
    if paths.sandbox {
        return paths.default_screenshots_root();
    }
    if task.override_screenshots_folder && !task.screenshots_folder.trim().is_empty() {
        return PathBuf::from(task.screenshots_folder.trim());
    }
    if config.use_custom_screenshots_path && !config.custom_screenshots_path.trim().is_empty() {
        return PathBuf::from(config.custom_screenshots_path.trim());
    }
    paths.default_screenshots_root()
}

fn make_name_ctx(img: &RgbaImage, config: &mut ApplicationConfig) -> NameContext {
    config.name_parser_auto_increment_number =
        config.name_parser_auto_increment_number.saturating_add(1);
    NameContext {
        image_width: img.width,
        image_height: img.height,
        auto_increment: config.name_parser_auto_increment_number as u64,
        max_name_length: config
            .default_task_settings
            .advanced_settings
            .name_pattern_max_length,
        max_title_length: config
            .default_task_settings
            .advanced_settings
            .name_pattern_max_title_length,
        ..NameContext::default()
    }
}

fn run_modal_after_capture(
    task_settings: TaskSettings,
    default_task: &TaskSettings,
    initial_file_name: String,
    image: RgbaImage,
    is_default_task: bool,
    dark_theme: bool,
) -> Option<stohs_ui::AfterCaptureOutcome> {
    struct SharedAc {
        view: AfterCaptureView,
        done: bool,
    }
    struct AcApp(Rc<RefCell<SharedAc>>, bool);
    impl EguiAppUi for AcApp {
        fn render(&mut self, ui: &mut egui::Ui) {
            apply_stohs_theme(ui.ctx(), self.1);
            let mut st = self.0.borrow_mut();
            st.view.render(ui);
            if st.view.outcome.is_some() {
                st.done = true;
            }
        }
        fn on_close_requested(&mut self) -> bool {
            self.0.borrow_mut().done = true;
            true
        }
    }

    let shared = Rc::new(RefCell::new(SharedAc {
        view: AfterCaptureView::new(
            task_settings,
            default_task,
            initial_file_name,
            Some(image),
            is_default_task,
        ),
        done: false,
    }));

    let win = EguiD3D11Window::create(
        HostWindowOptions {
            title: "Stohs - After capture".to_string(),
            width: 720,
            height: 480,
            dark_theme,
            hide_on_close: false,
            ..Default::default()
        },
        Box::new(AcApp(Rc::clone(&shared), dark_theme)),
        move |ctx| apply_stohs_theme(ctx, dark_theme),
    )
    .ok()?;
    win.show_and_focus();

    let mut msg = MSG::default();
    while !shared.borrow().done && win.is_alive() {
        // SAFETY: Pumps modal dialog messages until closed or confirmed.
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            } else {
                let _ = WaitMessage();
            }
        }
    }
    drop(win);
    shared.borrow().view.outcome.clone()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum EditorWorkspace {
    Annotation,
    Beautify,
    Photo,
}

enum EditorMode<'a> {
    Task {
        auto_copy: bool,
        suppress_auto_copy: bool,
        workspace: EditorWorkspace,
    },
    Standalone(EditorFileTarget<'a>, EditorWorkspace),
}

struct EditorFileTarget<'a> {
    current: Option<PathBuf>,
    suggested: PathBuf,
    settings: &'a TaskSettingsImage,
    sandbox: bool,
    project: Option<PhotoProject>,
}

struct EditorSaveCheckpoint {
    revision: u64,
    image_digest: [u8; 32],
    project: Option<PhotoProject>,
    crop: Option<PixelRect>,
}

fn run_modal_editor(
    image: RgbaImage,
    mode: EditorMode<'_>,
    controller_hwnd: HWND,
    dark_theme: bool,
    options: &ImageEditorOptions,
) -> Option<RgbaImage> {
    struct EdApp(Rc<RefCell<EditorView>>, bool);
    impl EguiAppUi for EdApp {
        fn render(&mut self, ui: &mut egui::Ui) {
            apply_stohs_theme(ui.ctx(), self.1);
            self.0.borrow_mut().render(ui);
        }
        fn on_close_requested(&mut self) -> bool {
            self.0
                .borrow_mut()
                .pending_actions
                .push(EditorAction::CancelTask);
            false
        }
    }

    let (mut file_target, is_task, auto_copy, suppress_auto_copy, workspace) = match mode {
        EditorMode::Task {
            auto_copy,
            suppress_auto_copy,
            workspace,
        } => (None, true, auto_copy, suppress_auto_copy, workspace),
        EditorMode::Standalone(target, workspace) => (Some(target), false, false, false, workspace),
    };
    let shared = Rc::new(RefCell::new(EditorView::new(
        image,
        is_task,
        auto_copy,
        suppress_auto_copy,
    )));
    match workspace {
        EditorWorkspace::Annotation => {}
        EditorWorkspace::Beautify => shared.borrow_mut().session.enable_initial_beautify(),
        EditorWorkspace::Photo => {
            let mut view = shared.borrow_mut();
            view.enable_photo_adjustments();
            if let Some(project) = file_target
                .as_mut()
                .and_then(|target| target.project.take())
            {
                view.session.open_photo_project(project);
            }
        }
    }
    let win = EguiD3D11Window::create(
        HostWindowOptions {
            title: if workspace == EditorWorkspace::Photo {
                "Stohs - Photo editor"
            } else {
                "Stohs - Image editor"
            }
            .to_owned(),
            width: 980,
            height: 660,
            dark_theme,
            hide_on_close: false,
            ..Default::default()
        },
        Box::new(EdApp(Rc::clone(&shared), dark_theme)),
        move |ctx| apply_stohs_theme(ctx, dark_theme),
    )
    .ok()?;
    win.show_and_focus();

    let mut checkpoint: Option<EditorSaveCheckpoint> = None;
    let mut msg = MSG::default();
    while win.is_alive() {
        // SAFETY: Dispatches messages on the editor's GUI thread before handling any modal actions.
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == WM_QUIT {
                    PostQuitMessage(msg.wParam.0 as i32);
                    return None;
                }
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            } else {
                let _ = WaitMessage();
            }
        }

        let actions = std::mem::take(&mut shared.borrow_mut().pending_actions);
        for action in actions {
            let (image, save_as, close_after) = match action {
                EditorAction::ContinueTask { image } => return Some(image),
                EditorAction::Save { image } => (image, false, false),
                EditorAction::SaveAs { image } => (image, true, false),
                EditorAction::ExportFlat { image } => {
                    if let Some(target) = &file_target {
                        let status = match save_editor_image(win.hwnd(), &image, target, true) {
                            Ok(Some(path)) => format!("Exported {}", path.display()),
                            Ok(None) => "Export cancelled".into(),
                            Err(error) => format!("Could not export image. {error}"),
                        };
                        shared.borrow_mut().set_status_note(status);
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::BrowsePhotoLayer | EditorAction::BrowsePhotoMask => {
                    match stohs_win32::file_dialog::choose_open_image(win.hwnd()) {
                        Ok(Some(path)) => match decode_image_file(&path) {
                            Ok(image) if matches!(action, EditorAction::BrowsePhotoMask) => {
                                shared.borrow_mut().import_photo_mask(image);
                            }
                            Ok(image) => {
                                let name = path
                                    .file_stem()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .into_owned();
                                shared.borrow_mut().import_photo_layer(image, name);
                            }
                            Err(error) => shared
                                .borrow_mut()
                                .set_status_note(format!("Could not open layer image. {error}")),
                        },
                        Ok(None) => {}
                        Err(error) => shared
                            .borrow_mut()
                            .set_status_note(format!("Could not open layer file picker. {error}")),
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::BrowseImage => {
                    let result = stohs_win32::file_dialog::choose_open_image(win.hwnd())
                        .map_err(|err| err.to_string())
                        .and_then(|path| {
                            path.as_deref()
                                .map(decode_image_file)
                                .transpose()
                                .map_err(|err| err.to_string())
                        });
                    let mut view = shared.borrow_mut();
                    match result {
                        Ok(Some(image)) => view.insert_external_image(
                            image,
                            !is_task && options.show_insert_image_dialog,
                        ),
                        Ok(None) => {}
                        Err(err) => view.set_status_note(format!("Could not open image. {err}")),
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::PasteImage => {
                    let mut view = shared.borrow_mut();
                    match stohs_win32::clipboard::read_clipboard_image(controller_hwnd) {
                        Ok(Some(image)) => view.insert_external_image(
                            image,
                            !is_task && options.show_insert_image_dialog,
                        ),
                        Ok(None) => view.set_status_note("The clipboard has no image.".into()),
                        Err(err) => view.set_status_note(format!("Could not paste image. {err}")),
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::InsertCursor { kind, rect } => {
                    let resource = match kind {
                        CursorStamp::Arrow => IDC_ARROW,
                        CursorStamp::Hand => IDC_HAND,
                        CursorStamp::Crosshair => IDC_CROSS,
                        CursorStamp::Text => IDC_IBEAM,
                        CursorStamp::Wait => IDC_WAIT,
                        CursorStamp::Help => IDC_HELP,
                        CursorStamp::Move => IDC_SIZEALL,
                    };
                    let mut view = shared.borrow_mut();
                    if let Some(image) =
                        stohs_win32::capture::load_system_cursor(resource.0 as usize as u16)
                    {
                        view.insert_overlay(image, rect);
                    } else {
                        view.set_status_note("This Windows cursor is unavailable.".into());
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::InsertSticker { label, rect } => {
                    let mut view = shared.borrow_mut();
                    if let Some(image) =
                        stohs_win32::emoji::render_sticker(&label, rect.width, rect.height)
                    {
                        view.insert_overlay(image, rect);
                    } else {
                        view.insert_sticker_outline(label, rect);
                    }
                    win.request_repaint();
                    continue;
                }
                EditorAction::CancelTask => {
                    if !options.show_exit_confirmation {
                        return None;
                    }
                    let (dirty, image) = {
                        let mut view = shared.borrow_mut();
                        match &checkpoint {
                            Some(saved) if view.revision() == saved.revision => (false, None),
                            None if !view.session.is_dirty() => (false, None),
                            Some(saved)
                                if view
                                    .session
                                    .photo_project()
                                    .zip(saved.project.as_ref())
                                    .is_some_and(|(current, saved)| {
                                        current.contents_match(saved)
                                    })
                                    && view.session.crop == saved.crop
                                    && view.session.annotations.is_empty()
                                    && !view.session.beautify.enabled =>
                            {
                                (false, None)
                            }
                            previous => {
                                let image = view.flatten_current();
                                let dirty = match (&image, previous) {
                                    (_, Some(_)) if view.session.photo_project().is_some() => true,
                                    (Some(image), Some(saved)) if saved.project.is_none() => {
                                        editor_image_digest(image) != saved.image_digest
                                    }
                                    _ => true,
                                };
                                (dirty, image)
                            }
                        }
                    };
                    if !dirty {
                        return None;
                    }
                    match editor_close_choice(win.hwnd()) {
                        EditorClose::Stay => continue,
                        EditorClose::Discard => return None,
                        EditorClose::Save if is_task => {
                            if let Some(image) = image {
                                return Some(image);
                            }
                            shared
                                .borrow_mut()
                                .set_status_note("Could not render the image for saving.".into());
                            win.request_repaint();
                            continue;
                        }
                        EditorClose::Save => {
                            let Some(image) = image else {
                                shared.borrow_mut().set_status_note(
                                    "Could not render the image for saving.".into(),
                                );
                                win.request_repaint();
                                continue;
                            };
                            (image, false, true)
                        }
                    }
                }
                EditorAction::CopyImage { image } | EditorAction::AutoCopy { image } => {
                    let status = match set_clipboard_image(controller_hwnd, &image, false, false) {
                        Ok(()) => "Copied image to clipboard".into(),
                        Err(err) => format!("Could not copy image. {err}"),
                    };
                    shared.borrow_mut().set_status_note(status);
                    win.request_repaint();
                    continue;
                }
            };

            if let Some(target) = &mut file_target {
                let revision = shared.borrow().revision();
                let project = {
                    let view = shared.borrow();
                    view.session.photo_project().map(|project| {
                        if !view.session.annotations.is_empty() || view.session.beautify.enabled {
                            Err("This version cannot preserve annotations or Beautify in SXPE. Use Export image to save a separate flat copy.".to_owned())
                        } else {
                            let mut project = project.clone();
                            if let Some(crop) = view.session.crop {
                                project.crop(crop).map_err(|error| error.to_string())?;
                            }
                            Ok(project)
                        }
                    })
                };
                let saved = match project {
                    Some(Ok(project)) => save_editor_project(win.hwnd(), &project, target, save_as),
                    Some(Err(error)) => Err(error.into()),
                    None => save_editor_image(win.hwnd(), &image, target, save_as),
                };
                let message = match saved {
                    Ok(Some(path)) => {
                        let view = shared.borrow();
                        checkpoint = Some(EditorSaveCheckpoint {
                            revision,
                            image_digest: editor_image_digest(&image),
                            project: view.session.photo_project().cloned(),
                            crop: view.session.crop,
                        });
                        let message = format!("Saved {}", path.display());
                        target.current = Some(path);
                        if close_after {
                            return None;
                        }
                        message
                    }
                    Ok(None) => "Save cancelled".into(),
                    Err(err) => format!("Could not save image. {err}"),
                };
                shared.borrow_mut().set_status_note(message);
                win.request_repaint();
            }
        }
    }
    None
}

fn editor_image_digest(image: &RgbaImage) -> [u8; 32] {
    let mut sha = Sha256::new();
    sha.update(image.width.to_le_bytes());
    sha.update(image.height.to_le_bytes());
    sha.update(&image.pixels);
    sha.finalize().into()
}

fn editor_file_format(path: &Path) -> Option<ImageFormat> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some(ImageFormat::Png),
        "jpg" | "jpeg" => Some(ImageFormat::Jpeg),
        "bmp" => Some(ImageFormat::Bmp),
        _ => None,
    }
}

fn is_photo_project(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("sxpe"))
}

fn save_editor_project(
    owner: HWND,
    project: &stohs_editor::photo_project::PhotoProject,
    target: &EditorFileTarget<'_>,
    save_as: bool,
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    if target.sandbox {
        return Err("Open the editor in a regular session to save to disk.".into());
    }
    let existing = target
        .current
        .as_deref()
        .filter(|path| is_photo_project(path));
    let (path, action) = if let Some(path) = existing.filter(|_| !save_as) {
        (path.to_owned(), FileExistAction::Overwrite)
    } else {
        let suggested = target
            .current
            .as_deref()
            .unwrap_or(&target.suggested)
            .with_extension("sxpe");
        let Some(path) = stohs_win32::file_dialog::choose_save_path(owner, &suggested, &["sxpe"])?
        else {
            return Ok(None);
        };
        (path, FileExistAction::Ask)
    };
    if !is_photo_project(&path) {
        return Err("Choose the SXPE extension to save layers.".into());
    }
    Ok(save_image_bytes(owner, &path, &project.encode()?, action)?)
}

fn save_editor_image(
    owner: HWND,
    image: &RgbaImage,
    target: &EditorFileTarget<'_>,
    save_as: bool,
) -> Result<Option<PathBuf>, Box<dyn std::error::Error>> {
    if target.sandbox {
        return Err("Open the editor in a regular session to save to disk.".into());
    }
    let existing = target
        .current
        .as_deref()
        .filter(|path| editor_file_format(path).is_some());
    let (path, action) = if let Some(path) = existing.filter(|_| !save_as) {
        (path.to_owned(), FileExistAction::Overwrite)
    } else {
        let suggested = existing.unwrap_or(&target.suggested);
        let formats = match editor_file_format(suggested) {
            Some(ImageFormat::Jpeg) => ["jpg", "png", "bmp"],
            Some(ImageFormat::Bmp) => ["bmp", "png", "jpg"],
            _ => ["png", "jpg", "bmp"],
        };
        let Some(selected) =
            stohs_win32::file_dialog::choose_save_path(owner, suggested, &formats)?
        else {
            return Ok(None);
        };
        (selected, FileExistAction::Ask)
    };
    let mut settings = target.settings.clone();
    settings.image_format = editor_file_format(&path).ok_or("Choose PNG, JPEG, or BMP.")?;
    settings.image_auto_use_jpeg = false;
    let encoded = encode_with_settings(image, &settings)?;
    Ok(save_image_bytes(owner, &path, &encoded.bytes, action)?)
}

enum EditorClose {
    Save,
    Discard,
    Stay,
}

fn editor_close_choice(owner: HWND) -> EditorClose {
    use windows::Win32::UI::WindowsAndMessaging::{
        IDNO, IDYES, MB_DEFBUTTON3, MB_ICONWARNING, MB_YESNOCANCEL, MessageBoxW,
    };
    use windows::core::w;

    // SAFETY: Called on the GUI thread outside any active editor view borrow.
    let answer = unsafe {
        MessageBoxW(
            Some(owner),
            w!(
                "Save your changes before closing?\nYes saves, No discards, and Cancel keeps the editor open."
            ),
            w!("Stohs — Unsaved changes"),
            MB_YESNOCANCEL | MB_DEFBUTTON3 | MB_ICONWARNING,
        )
    };
    match answer {
        IDYES => EditorClose::Save,
        IDNO => EditorClose::Discard,
        _ => EditorClose::Stay,
    }
}

pub fn handle_toast_click(
    action: stohs_core::config::ToastClickAction,
    saved_path: Option<&Path>,
    controller_hwnd: HWND,
) {
    use stohs_core::config::ToastClickAction;
    match action {
        ToastClickAction::OpenFile | ToastClickAction::OpenUrl => {
            if let Some(p) = saved_path {
                open_in_shell(p);
            }
        }
        ToastClickAction::OpenFolder => {
            if let Some(p) = saved_path {
                open_in_shell(p.parent().unwrap_or(p));
            }
        }
        ToastClickAction::CopyFile => {
            if let Some(p) = saved_path {
                let _ = set_clipboard_file_drop(controller_hwnd, p);
            }
        }
        ToastClickAction::CopyFilePath => {
            if let Some(p) = saved_path {
                let _ = set_clipboard_text(controller_hwnd, &p.to_string_lossy());
            }
        }
        _ => {}
    }
}

pub fn open_in_shell(path: &Path) {
    let target_w = stohs_win32::single_instance::to_wide(&path.to_string_lossy());
    let open_w = stohs_win32::single_instance::to_wide("open");
    // SAFETY: Standard Windows shell open invocation for user-triggered file/folder reveal.
    unsafe {
        let _ = windows::Win32::UI::Shell::ShellExecuteW(
            None,
            windows::core::PCWSTR(open_w.as_ptr()),
            windows::core::PCWSTR(target_w.as_ptr()),
            None,
            None,
            windows::Win32::UI::WindowsAndMessaging::SW_SHOW,
        );
    }
}
