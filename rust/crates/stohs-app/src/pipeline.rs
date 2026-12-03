//! Full Capture -> Region Overlay -> After-Capture / Editor -> Clipboard / Save / History / Toast pipeline.

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use chrono::Local;
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, FileExistAction, HotkeyType, TaskSettings,
};
use stohs_core::history::HistoryItem;
#[cfg(feature = "sqlite")]
use stohs_core::history::HistoryStore;
use stohs_core::image_io::{
    RgbaImage, decode_image_file, encode_png, encode_with_settings, generate_thumbnail,
    write_bytes_atomic, write_new_bytes_atomic,
};
use stohs_core::name_parser::{
    NameContext, format_file_name, resolve_output_path_for_stem, resolve_safe_output_path,
    sanitize_file_component,
};
use stohs_core::paths::AppPaths;
use stohs_core::{CoreError, CoreResult};
use stohs_editor::model::BeautifyConfig;
use stohs_editor::render::apply_beautify;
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
    DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage, WaitMessage,
};

#[derive(Debug, Clone, Default)]
pub struct PipelineOutcome {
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
        HotkeyType::ScreenRecorder
        | HotkeyType::ScreenRecorderGIF
        | HotkeyType::ScrollingCapture => {
            let title = stohs_ui::hotkey_type_label(job).to_string();
            if let Some(logger) = env.logger {
                logger.write_line_immediate(&format!("{title}: backend unavailable"));
            }
            let mut settings = effective.general_settings.clone();
            settings.show_toast_notification_after_task_completed = true;
            let _ = env.toast.show(
                ToastPayload {
                    title,
                    subtitle: "This feature is unavailable in this build.".to_string(),
                    thumbnail: None,
                    dark_theme: env.config.theme_options.use_dark_theme,
                    settings,
                },
                |_| {},
            );
            return PipelineOutcome::default();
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
        let one = process_captured_image(image, &effective, env);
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

    if let Some(ref toast_payload) = final_outcome.toast {
        let saved_for_click = final_outcome.saved_path.clone();
        let ctrl_raw = env.controller_hwnd.0 as isize;
        let _ = env.toast.show(toast_payload.clone(), move |action| {
            handle_toast_click(action, saved_for_click.as_deref(), HWND(ctrl_raw as *mut _));
        });
    }

    final_outcome
}

fn run_screen_color_picker(env: &mut PipelineEnv<'_>) -> PipelineOutcome {
    let opts = env
        .task_settings
        .resolve_safe(&env.config.default_task_settings)
        .capture_settings
        .region_capture_options;
    if let Ok((OverlayCaptureOutput::ColorPicked { rgb, point }, _)) =
        env.overlay
            .run_capture(&opts, OverlayMode::ColorPicker, env.uia)
    {
        let hex = format!("#{:02X}{:02X}{:02X}", rgb[0], rgb[1], rgb[2]);
        let _ = set_clipboard_text(env.controller_hwnd, &hex);
        let payload = ToastPayload {
            title: format!("Copied color {hex}"),
            subtitle: format!(
                "RGB: {}, {}, {} at ({}, {})",
                rgb[0], rgb[1], rgb[2], point.x, point.y
            ),
            thumbnail: None,
            dark_theme: env.config.theme_options.use_dark_theme,
            settings: env.config.default_task_settings.general_settings.clone(),
        };
        let _ = env.toast.show(payload, |_| {});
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
            env.config.theme_options.use_dark_theme,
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
        let cfg = BeautifyConfig {
            enabled: true,
            ..Default::default()
        };
        if let Ok(beautified) = apply_beautify(&image, &cfg) {
            image = beautified;
        }
    }

    // 3. Optional Image Editor task mode (honoring `suppress_auto_copy_to_clipboard`)
    if jobs.contains(AfterCaptureTasks::ANNOTATE_IMAGE)
        || jobs.contains(AfterCaptureTasks::OPEN_IN_PHOTO_EDITOR)
    {
        let suppress_auto_copy = !jobs.contains(AfterCaptureTasks::COPY_IMAGE_TO_CLIPBOARD);
        let auto_copy = effective
            .tools_settings
            .image_editor_options
            .auto_copy_image_to_clipboard;
        match run_modal_editor(
            image,
            true,
            auto_copy,
            suppress_auto_copy,
            env.controller_hwnd,
            env.config.theme_options.use_dark_theme,
        ) {
            Some(edited) => image = edited,
            None => return outcome,
        }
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
            dark_theme: env.config.theme_options.use_dark_theme,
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

fn confirm_replace(owner: HWND, path: &Path) -> bool {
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

pub enum EditorSource<'a> {
    Empty,
    Clipboard,
    File(&'a Path),
}

pub fn open_standalone_editor(
    source: EditorSource<'_>,
    controller_hwnd: HWND,
    dark_theme: bool,
    paths: &AppPaths,
    config: &mut ApplicationConfig,
) {
    let selected = match source {
        EditorSource::File(path) => decode_image_file(path).map_err(|err| err.to_string()),
        EditorSource::Clipboard => stohs_win32::clipboard::read_clipboard_image(controller_hwnd)
            .map_err(|err| err.to_string())
            .and_then(|img| {
                img.ok_or_else(|| "The clipboard does not contain an image.".to_string())
            }),
        EditorSource::Empty => RgbaImage::new(800, 500).map_err(|err| err.to_string()),
    };
    let base = match selected {
        Ok(img) => img,
        Err(detail) => {
            show_image_open_error(controller_hwnd, &detail);
            return;
        }
    };

    if let Some(edited) = run_modal_editor(base, false, false, false, controller_hwnd, dark_theme)
        && let Ok(encoded) =
            encode_with_settings(&edited, &config.default_task_settings.image_settings)
    {
        let default_task_snapshot = config.default_task_settings.clone();
        let root = effective_screenshots_root(paths, config, &default_task_snapshot);
        let mut ctx = make_name_ctx(&edited, config);
        let pat = build_default_file_name(&edited, &default_task_snapshot, config);
        if let Ok(out) = resolve_safe_output_path(
            &root,
            &config.save_image_sub_folder_pattern,
            &pat,
            encoded.format.extension(),
            default_task_snapshot.image_settings.file_exist_action,
            &mut ctx,
        ) {
            let _ = write_bytes_atomic(&out, &encoded.bytes);
        }
    }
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

fn build_default_file_name(
    img: &RgbaImage,
    effective: &TaskSettings,
    config: &mut ApplicationConfig,
) -> String {
    let mut ctx = make_name_ctx(img, config);
    stohs_core::name_parser::format_file_name(
        &effective.upload_settings.name_format_pattern,
        &mut ctx,
    )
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

fn run_modal_editor(
    image: RgbaImage,
    is_task_mode: bool,
    auto_copy: bool,
    suppress_auto_copy: bool,
    controller_hwnd: HWND,
    dark_theme: bool,
) -> Option<RgbaImage> {
    struct SharedEd {
        view: EditorView,
        done: bool,
        result: Option<RgbaImage>,
    }
    struct EdApp {
        shared: Rc<RefCell<SharedEd>>,
        dark: bool,
        ctrl_hwnd: HWND,
    }
    impl EguiAppUi for EdApp {
        fn render(&mut self, ui: &mut egui::Ui) {
            apply_stohs_theme(ui.ctx(), self.dark);
            let actions = {
                let mut st = self.shared.borrow_mut();
                st.view.render(ui);
                std::mem::take(&mut st.view.pending_actions)
            };
            for act in actions {
                match act {
                    EditorAction::ContinueTask { image }
                    | EditorAction::Save { image }
                    | EditorAction::SaveAs { image } => {
                        let mut st = self.shared.borrow_mut();
                        st.result = Some(image);
                        st.done = true;
                    }
                    EditorAction::CancelTask => {
                        let mut st = self.shared.borrow_mut();
                        st.result = None;
                        st.done = true;
                    }
                    EditorAction::CopyImage { image } | EditorAction::AutoCopy { image } => {
                        let status = match set_clipboard_image(self.ctrl_hwnd, &image, false, false)
                        {
                            Ok(()) => "Copied image to clipboard".to_string(),
                            Err(err) => format!("Could not copy image. {err}"),
                        };
                        self.shared.borrow_mut().view.set_status_note(status);
                        ui.ctx().request_repaint();
                    }
                }
            }
        }
        fn on_close_requested(&mut self) -> bool {
            self.shared.borrow_mut().done = true;
            true
        }
    }

    let shared = Rc::new(RefCell::new(SharedEd {
        view: EditorView::new(image, is_task_mode, auto_copy, suppress_auto_copy),
        done: false,
        result: None,
    }));

    let win = EguiD3D11Window::create(
        HostWindowOptions {
            title: "Stohs - Image editor".to_string(),
            width: 980,
            height: 660,
            dark_theme,
            hide_on_close: false,
        },
        Box::new(EdApp {
            shared: Rc::clone(&shared),
            dark: dark_theme,
            ctrl_hwnd: controller_hwnd,
        }),
        move |ctx| apply_stohs_theme(ctx, dark_theme),
    )
    .ok()?;
    win.show_and_focus();

    let mut msg = MSG::default();
    while !shared.borrow().done && win.is_alive() {
        // SAFETY: Pumps modal editor messages until Continue/Cancel/Close.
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
    shared.borrow().result.clone()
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
