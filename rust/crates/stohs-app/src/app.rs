//! Main Stohs Windows orchestrator: controller HWND, IPC pipe queue, tray, hotkeys, and Main Window.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex};
use std::time::Instant;

fn record_retention_heap(phase: &str) {
    use std::io::Write;
    use windows::Win32::Foundation::ERROR_NO_MORE_ITEMS;
    use windows::Win32::System::Memory::{
        GetProcessHeap, HeapLock, HeapUnlock, HeapWalk, PROCESS_HEAP_ENTRY,
    };

    let Some(path) = std::env::var_os("STOHS_RETENTION_HEAP_LOG") else {
        return;
    };
    // SAFETY: The process heap remains valid for the lifetime of the application.
    let Ok(heap) = (unsafe { GetProcessHeap() }) else {
        return;
    };
    let mut entry = PROCESS_HEAP_ENTRY::default();
    let (mut busy, mut committed, mut entries) = (0_u64, 0_u64, 0_u64);
    // SAFETY: Serialize enumeration, then unlock before doing file I/O or formatting.
    let Ok(()) = (unsafe { HeapLock(heap) }) else {
        return;
    };
    const REGION: u16 = 1;
    const BUSY: u16 = 4;
    let complete = loop {
        // SAFETY: Passes the same locked heap and entry supplied by the previous step.
        match unsafe { HeapWalk(heap, &mut entry) } {
            Ok(()) => {
                entries += 1;
                if entry.wFlags & BUSY != 0 {
                    busy += u64::from(entry.cbData);
                } else if entry.wFlags & REGION != 0 {
                    // SAFETY: The region flag identifies the active union field.
                    committed += u64::from(unsafe { entry.Anonymous.Region.dwCommittedSize });
                }
            }
            Err(error) => break error.code() == ERROR_NO_MORE_ITEMS.into(),
        }
    };
    // SAFETY: Balances the successful HeapLock on this thread.
    let _ = unsafe { HeapUnlock(heap) };
    let rust_bytes = crate::LIVE_RUST_BYTES.load(std::sync::atomic::Ordering::Relaxed);
    if let Ok(mut file) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        let _ = writeln!(file, "{phase},{busy},{committed},{entries},{complete},{rust_bytes}");
    }
}

use chrono::Local;
use stohs_core::cli::{CliCommand, CliOptions};
use stohs_core::config::Size2i;
use stohs_core::config::{
    AfterCaptureTasks, ApplicationConfig, ApplicationThemeOptions, HotkeyStatus, HotkeyType,
    HotkeysConfig, InputKey, SupportedLanguage,
};
#[cfg(feature = "sqlite")]
use stohs_core::history::HistoryStore;
use stohs_core::i18n::{configured_language, translate};
use stohs_core::image_io::{MAX_IMAGE_BYTES, RgbaImage, decode_image_file};
use stohs_core::logging;
use stohs_core::paths::{AppPaths, PathResolutionInput};
use stohs_ui::hotkeys_window::HotkeyBindingError;
use stohs_ui::{
    MainWindowDialog, MainWindowView, MonitorMenuItem, UiCommand, WindowMenuItem,
    apply_stohs_theme, localized_after_capture_task_label,
};
use stohs_win32::autostart::{AutostartState, autostart_state, set_autostart};
use stohs_win32::capture::enumerate_windows;
use stohs_win32::clipboard::{set_clipboard_file_drop, set_clipboard_image, set_clipboard_text};
use stohs_win32::d3d11_host::{EguiAppUi, EguiD3D11Window, HostWindowOptions};
use stohs_win32::dpi::{enumerate_monitors, init_per_monitor_v2_dpi};
use stohs_win32::error::show_action_error;
use stohs_win32::hotkeys::HotkeyHost;
use stohs_win32::overlay::RegionOverlayHost;
use stohs_win32::overlay_state::ScreenRect;
use stohs_win32::single_instance::{SingleInstanceOutcome, acquire_or_forward, to_wide};
use stohs_win32::toast::ToastHost;
use stohs_win32::tray::{NativeMenuItem, TRAY_CALLBACK_MSG, TrayClick, TrayIcon};
use stohs_win32::uia::UiaCacheManager;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, RRF_RT_REG_DWORD, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegGetValueW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, IsWindow, MSG, PM_REMOVE, PeekMessageW, PostMessageW, PostQuitMessage,
    RegisterClassW, SetWindowLongPtrW, TranslateMessage, WM_APP, WM_CLOSE, WM_EXITSIZEMOVE,
    WM_HOTKEY, WM_SETTINGCHANGE, WM_THEMECHANGED, WNDCLASSW, WaitMessage,
};
use windows::core::PCWSTR;

use crate::pipeline::{
    EditorSource, PipelineEnv, effective_screenshots_root, execute_capture_job, open_in_shell,
    open_standalone_editor, pin_from_clipboard, pin_image, process_supplied_image,
    show_image_open_error,
};

const CTRL_CLASS: &str = "StohsHiddenControllerWindow";
const WM_APP_IPC_ARGS: u32 = WM_APP + 201;
pub(crate) const WM_APP_MAIN_UI_WAKE: u32 = WM_APP + 202;

const TRAY_CMD_SHOW: u32 = 100;
const TRAY_CMD_CAPTURE_REGION: u32 = 101;
const TRAY_CMD_RECORD_MP4: u32 = 110;
const TRAY_CMD_RECORD_GIF: u32 = 111;
const TRAY_CMD_SCROLLING: u32 = 112;
const TRAY_CMD_CAPTURE_MONITOR: u32 = 103;
const TRAY_CMD_TOGGLE_HOTKEYS: u32 = 104;
const TRAY_CMD_HISTORY: u32 = 105;
const TRAY_CMD_FOLDER: u32 = 106;
const TRAY_CMD_APP_SETTINGS: u32 = 107;
const TRAY_CMD_TASK_SETTINGS: u32 = 108;
const TRAY_CMD_HOTKEY_SETTINGS: u32 = 109;
const TRAY_CMD_EXIT: u32 = 199;
const TRAY_CMD_AFTER_CAPTURE_BASE: u32 = 300;
const TRAY_CMD_WINDOW_BASE: u32 = 500;
const TRAY_CMD_WINDOW_LAST: u32 = TRAY_CMD_WINDOW_BASE + 24;

struct ControllerState {
    taskbar_created_msg: u32,
    pending_hotkeys: VecDeque<usize>,
    pending_tray: VecDeque<TrayClick>,
    pending_taskbar_recreate: bool,
    pending_theme_change: bool,
}

struct SharedUiBridge {
    view: MainWindowView,
    dark_theme: bool,
    allow_global_hotkeys: bool,
    pending_ui_cmds: Vec<UiCommand>,
    recording: Option<crate::recording::ActiveRecording>,
    exit_requested: bool,
}

struct MainEguiHost {
    bridge: Rc<RefCell<SharedUiBridge>>,
    ctrl_hwnd: HWND,
    last_dark: bool,
}

impl EguiAppUi for MainEguiHost {
    fn on_native_key(&mut self, key: u16, modifiers: egui::Modifiers, win: bool) -> bool {
        if (0x5b..=0x5d).contains(&key) {
            return false;
        }
        let key = InputKey::new(key, modifiers.ctrl, modifiers.shift, modifiers.alt);
        let mut state = self.bridge.borrow_mut();
        if let Some(command) = state.view.finish_hotkey_capture(key, win) {
            state.pending_ui_cmds.push(command);
            true
        } else {
            false
        }
    }

    fn render(&mut self, ui: &mut egui::Ui) {
        let dark = self.bridge.borrow().dark_theme;
        if dark != self.last_dark {
            apply_stohs_theme(ui.ctx(), dark);
            self.last_dark = dark;
        }
        let mut st = self.bridge.borrow_mut();
        st.view.render(ui);
        if !st.view.commands.is_empty() {
            let drained = std::mem::take(&mut st.view.commands);
            st.pending_ui_cmds.extend(drained);
            // SAFETY: Wakes main Win32 message loop immediately to execute UI command.
            unsafe {
                let _ = PostMessageW(
                    Some(self.ctrl_hwnd),
                    WM_APP_MAIN_UI_WAKE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    }

    fn on_close_requested(&mut self) -> bool {
        self.bridge.borrow_mut().exit_requested = true;
        true
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let startup_t0 = Instant::now();
    let _com = stohs_win32::raii::ComGuard::sta();
    init_per_monitor_v2_dpi();

    let raw_args: Vec<String> = std::env::args().skip(1).collect();
    let cli = CliOptions::parse(raw_args.clone());

    let profile_command = cli.profile_commands.first();
    if profile_command.is_some()
        && (cli.profile_commands.len() != 1
            || cli.sandbox
            || cli.multi_instance
            || !cli.commands.is_empty())
    {
        return Err("A profile operation must run separately from sandbox, other profile operations, and capture commands".into());
    }
    let exe_path = std::env::current_exe()?;
    let exe_dir = exe_path.parent().unwrap_or_else(|| Path::new("."));
    if cli.sandbox
        && cli
            .commands
            .iter()
            .any(|c| matches!(c, CliCommand::ExitStohs))
    {
        return Ok(());
    }
    let sandbox_dir = cli
        .sandbox
        .then(|| tempfile::Builder::new().prefix("stohs-sandbox-").tempdir())
        .transpose()?;
    let paths = match &sandbox_dir {
        Some(dir) => AppPaths::sandbox_at(dir.path().to_owned()),
        None => AppPaths::resolve(&PathResolutionInput {
            exe_dir: exe_dir.to_owned(),
            documents_dir: windows_documents_dir(exe_dir),
            portable_flag: cli.portable,
            registry_personal_path: registry_personal_path(),
        })
        .for_rust(),
    };

    // Resolve the profile before forwarding so commands cannot cross profile boundaries.
    let ipc_queue: Arc<Mutex<VecDeque<Vec<String>>>> = Arc::new(Mutex::new(VecDeque::new()));
    let ipc_queue_cb = Arc::clone(&ipc_queue);

    // Create hidden controller window so pipe callback can wake the GUI thread cleanly.
    let ctrl_hwnd = create_controller_window()?;

    let raw_ctrl = ctrl_hwnd.0 as isize;
    let _instance_guard = match acquire_or_forward(
        &paths.personal_folder,
        cli.multi_instance || paths.sandbox,
        &raw_args,
        move |args| {
            if let Ok(mut q) = ipc_queue_cb.lock() {
                q.push_back(args);
            }
            // SAFETY: Signals controller HWND on GUI thread to drain `ipc_queue`.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(raw_ctrl as *mut _)),
                    WM_APP_IPC_ARGS,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        },
    )? {
        SingleInstanceOutcome::ForwardedToExisting => {
            // SAFETY: Destroy temporary controller HWND cleanly before exiting.
            unsafe {
                let _ = DestroyWindow(ctrl_hwnd);
            }
            if profile_command.is_some() {
                return Err("Exit the Rust profile before running a backup or import".into());
            }
            return Ok(());
        }
        SingleInstanceOutcome::Primary(guard) => guard,
    };

    // If launched solely with `-ExitStohs` as primary, exit cleanly.
    if cli
        .commands
        .iter()
        .any(|c| matches!(c, CliCommand::ExitStohs))
    {
        // SAFETY: Clean exit requested via CLI.
        unsafe {
            let _ = DestroyWindow(ctrl_hwnd);
        }
        return Ok(());
    }

    if let Some(operation) = profile_command {
        #[cfg(feature = "sqlite")]
        {
            use stohs_core::{cli::ProfileCommand, profile_import};

            match operation {
                ProfileCommand::ImportLegacy => {
                    let source = paths
                        .legacy_personal_folder
                        .as_deref()
                        .ok_or("Could not locate the legacy profile")?;
                    profile_import::import_closed_profile(source, &paths.personal_folder)?;
                }
                ProfileCommand::ImportBackup(file) => {
                    let file = file.as_deref().ok_or("Provide a .sxb file to import")?;
                    profile_import::import_backup(Path::new(file), &paths.personal_folder)?;
                }
                ProfileCommand::ExportBackup(file) => {
                    let file = file.as_deref().ok_or("Provide a .sxb file to export")?;
                    profile_import::export_closed_profile(&paths.personal_folder, Path::new(file))?;
                }
            }
            return Ok(());
        }
        #[cfg(not(feature = "sqlite"))]
        return Err("This build does not support profile backup and import".into());
    }

    paths.ensure_directories()?;

    use stohs_core::config::ConfigOrigin;

    let (mut app_cfg, app_origin, _) =
        ApplicationConfig::load_profile(&paths.application_config_path());
    let application_save_error = if app_origin == ConfigOrigin::Absent {
        write_application_config(&paths, &app_cfg)
    } else {
        None
    };

    let file_logger = if paths.sandbox || app_cfg.disable_logging || registry_logging_disabled() {
        None
    } else {
        logging::FileLogger::open(paths.log_file_path(Local::now())).ok()
    };
    if let Some(ref logger) = file_logger {
        if app_cfg.auto_cleanup_log_files
            && logger
                .prune_old_logs(app_cfg.cleanup_keep_file_count.max(0) as u32)
                .is_err()
        {
            logger.write_line_immediate("Could not complete diagnostic log retention.");
        }
        logger.write_line_immediate(&format!(
            "Starting Stohs (Rust) v{} ({}) [ipc +{}ms]",
            env!("CARGO_PKG_VERSION"),
            paths.detection_method.description(),
            startup_t0.elapsed().as_millis(),
        ));
    }

    let (mut hk_cfg, hotkeys_origin, _) =
        HotkeysConfig::load_profile(&paths.hotkeys_config_path(), &app_cfg.default_task_settings);
    let hotkeys_save_error = if hotkeys_origin == ConfigOrigin::Absent {
        write_hotkeys_config(&paths, &hk_cfg)
    } else {
        None
    };
    if let Some(ref logger) = file_logger {
        for (name, origin) in [
            ("ApplicationConfig.json", app_origin),
            ("HotkeysConfig.json", hotkeys_origin),
        ] {
            if matches!(origin, ConfigOrigin::Fallback | ConfigOrigin::Unreadable) {
                logger.write_line_immediate(&format!("Settings recovery: {name} {origin:?}"));
            }
        }
    }

    #[cfg(feature = "sqlite")]
    let mut history_store = if paths.sandbox {
        HistoryStore::open_in_memory()
    } else {
        HistoryStore::open(&paths.history_db_path())
    }
    .ok();

    if paths.sandbox {
        app_cfg.show_tray = false;
        app_cfg.disable_hotkeys = true;
    }

    // Initialize tray + global hotkeys + controller state
    let mut tray = TrayIcon::new(ctrl_hwnd, "Stohs");
    tray.set_white_icon(app_cfg.use_white_stohs_icon);
    tray.set_visible(app_cfg.show_tray);

    let ctrl_state = Box::new(ControllerState {
        taskbar_created_msg: tray.taskbar_created_msg(),
        pending_hotkeys: VecDeque::new(),
        pending_tray: VecDeque::new(),
        pending_taskbar_recreate: false,
        pending_theme_change: false,
    });
    // SAFETY: Attaches `ControllerState` exclusively to `ctrl_hwnd` on GUI thread.
    unsafe {
        SetWindowLongPtrW(ctrl_hwnd, GWLP_USERDATA, Box::into_raw(ctrl_state) as isize);
    }

    let t_cfg_ms = startup_t0.elapsed().as_millis();

    let allow_global_hotkeys = !cli.no_hotkeys && !paths.sandbox;
    let mut hotkey_host = HotkeyHost::new(ctrl_hwnd);
    if allow_global_hotkeys {
        let hk_results = hotkey_host.register_all(&mut hk_cfg.hotkeys, app_cfg.disable_hotkeys);
        if let Some(ref logger) = file_logger {
            for (idx, ok) in hk_results {
                if let Some(hk) = hk_cfg.hotkeys.get(idx) {
                    let action = if ok {
                        "Registered hotkey"
                    } else {
                        "Failed to register hotkey"
                    };
                    logger.write_line_immediate(&format!(
                        "{action}: {} (Job: {:?})",
                        hk.hotkey_info.hotkey, hk.task_settings.job
                    ));
                }
            }
        }
    }

    let initial_dark = resolved_dark_theme(&app_cfg.theme_options);
    let initial_hide_to_tray = app_cfg.show_tray;
    let mut initial_view = MainWindowView::new(app_cfg.clone(), hk_cfg.clone(), false);
    initial_view.system_language = windows_ui_language();
    let initial_language = configured_language(app_cfg.language, initial_view.system_language);
    initial_view.global_hotkeys_available = allow_global_hotkeys;
    initial_view.application_save_error = application_save_error;
    initial_view.hotkeys_save_error = hotkeys_save_error;
    if !paths.sandbox {
        update_autostart_view(&mut initial_view, &exe_path, None);
    }

    let bridge = Rc::new(RefCell::new(SharedUiBridge {
        view: initial_view,
        dark_theme: initial_dark,
        allow_global_hotkeys,
        pending_ui_cmds: Vec::new(),
        recording: None,
        exit_requested: false,
    }));

    let main_win = EguiD3D11Window::create(
        HostWindowOptions {
            title: concat!("Stohs ", env!("CARGO_PKG_VERSION")).to_string(),
            language: initial_language,
            width: 900,
            height: 640,
            dark_theme: initial_dark,
            hide_on_close: initial_hide_to_tray,
            min_client_size: Some(Size2i {
                width: 480,
                height: 400,
            }),
        },
        Box::new(MainEguiHost {
            bridge: Rc::clone(&bridge),
            ctrl_hwnd,
            last_dark: initial_dark,
        }),
        move |ctx| apply_stohs_theme(ctx, initial_dark),
    )?;
    main_win.restore_normal_bounds(
        (app_cfg.remember_main_form_position && !app_cfg.main_form_position.is_empty())
            .then_some(app_cfg.main_form_position),
        (app_cfg.remember_main_form_size && !app_cfg.main_form_size.is_empty())
            .then_some(app_cfg.main_form_size),
    );
    let t_win_ms = startup_t0.elapsed().as_millis();

    if !cli.silent && !app_cfg.silent_run {
        main_win.show_and_focus();
        refresh_desktop_menus(&bridge, ctrl_hwnd, main_win.hwnd());
    }
    if let Some(ref logger) = file_logger {
        logger.write_line_immediate(&format!(
            "Startup timing: config+sqlite={t_cfg_ms}ms, window_create={t_win_ms}ms, shown={}ms",
            startup_t0.elapsed().as_millis(),
        ));
    }

    let mut overlay = RegionOverlayHost::new();
    let mut toast = ToastHost::new();
    let uia = UiaCacheManager::default();
    let mut last_region: Option<ScreenRect> = None;
    let mut next_card_id: u64 = 1;

    // Handle initial startup CLI commands
    for cmd in cli.commands {
        handle_cli_command(
            cmd,
            ctrl_hwnd,
            &paths,
            &exe_path,
            &bridge,
            &main_win,
            &mut overlay,
            &mut toast,
            &uia,
            &mut hotkey_host,
            &mut tray,
            &mut last_region,
            &mut next_card_id,
            file_logger.as_ref(),
            #[cfg(feature = "sqlite")]
            history_store.as_mut(),
        );
    }

    let mut msg = MSG::default();
    loop {
        let completed = bridge
            .borrow()
            .recording
            .as_ref()
            .and_then(|session| session.poll());
        if let Some(result) = completed {
            let session = bridge.borrow_mut().recording.take();
            drop(session);
            bridge.borrow_mut().view.recording_active = false;
            let language = {
                let state = bridge.borrow();
                configured_language(state.view.config.language, state.view.system_language)
            };
            match result {
                Ok(Some(prepared)) => {
                    let dimensions = (prepared.width, prepared.height, prepared.frames);
                    match prepared.commit(ctrl_hwnd, language) {
                        Ok(Some(path)) => {
                            if let Some(ref logger) = file_logger {
                                logger.write_line_immediate(&format!(
                                    "Recording saved: {}x{}, {} frames",
                                    dimensions.0, dimensions.1, dimensions.2
                                ));
                            }
                            let file_name = path
                                .file_name()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned();
                            let now = Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
                            #[allow(unused_mut)]
                            let mut history_id = None;
                            let mut st = bridge.borrow_mut();
                            #[cfg(feature = "sqlite")]
                            if st.view.config.history_save_tasks
                                && let Some(store) = history_store.as_mut()
                            {
                                let mut item = stohs_core::history::HistoryItem::new_image(
                                    &file_name,
                                    path.to_string_lossy(),
                                    &now,
                                );
                                item.item_type = "File".into();
                                history_id = store.insert(&mut item).ok();
                                if st.view.active_dialog == MainWindowDialog::History {
                                    refresh_history(&mut st.view, Some(store));
                                }
                            }
                            st.view.push_capture_card(stohs_ui::RecentCaptureCard {
                                card_id: next_card_id,
                                history_id,
                                file_name,
                                file_path: Some(path),
                                width: dimensions.0,
                                height: dimensions.1,
                                timestamp: now,
                                thumbnail: None,
                            });
                            next_card_id = next_card_id.saturating_add(1);
                        }
                        Ok(None) => {}
                        Err(err) => show_action_error(
                            ctrl_hwnd,
                            translate(
                                language,
                                "StohsUi_RecordingSaveFailed",
                                "Could not save recording",
                            ),
                            &err.to_string(),
                        ),
                    }
                }
                Ok(None) => {}
                Err(err) => show_action_error(
                    ctrl_hwnd,
                    translate(
                        language,
                        "StohsUi_RecordingInterrupted",
                        "Recording interrupted",
                    ),
                    &err,
                ),
            }
            main_win.request_repaint();
        }

        if bridge.borrow().exit_requested {
            break;
        }

        // Drain pending IPC CLI commands forwarded by secondary instances
        let forwarded_batches: Vec<Vec<String>> = ipc_queue
            .lock()
            .map(|mut q| q.drain(..).collect())
            .unwrap_or_default();
        for batch in forwarded_batches {
            if let Some(ref logger) = file_logger {
                logger.write_line_immediate("IPC command received");
            }
            let parsed = CliOptions::parse(batch);
            let commands = if parsed.commands.is_empty() && !parsed.silent {
                vec![CliCommand::ActivateMainWindow]
            } else {
                parsed.commands
            };
            for cmd in commands {
                handle_cli_command(
                    cmd,
                    ctrl_hwnd,
                    &paths,
                    &exe_path,
                    &bridge,
                    &main_win,
                    &mut overlay,
                    &mut toast,
                    &uia,
                    &mut hotkey_host,
                    &mut tray,
                    &mut last_region,
                    &mut next_card_id,
                    file_logger.as_ref(),
                    #[cfg(feature = "sqlite")]
                    history_store.as_mut(),
                );
            }
        }

        // Drain controller events (`WM_HOTKEY`, tray clicks, TaskbarCreated)
        let (hk_wparams, tray_events, taskbar_recreated, theme_changed) =
            drain_controller_events(ctrl_hwnd);
        if theme_changed {
            refresh_theme(bridge.as_ref(), &main_win);
        }
        if taskbar_recreated {
            let restored = tray.on_taskbar_created();
            if let Some(ref logger) = file_logger {
                logger.write_line_immediate(&format!(
                    "Taskbar recreated: tray registered={restored}"
                ));
            }
        }
        for raw_wparam in hk_wparams {
            // SAFETY: Queries which window owns the current keyboard focus.
            if unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }
                == main_win.hwnd()
                && let Some(index) = hotkey_host.registered_index(raw_wparam)
            {
                let mut state = bridge.borrow_mut();
                if let Some(entry) = state.view.hotkeys.hotkeys.get(index) {
                    let (key, win) = (entry.hotkey_info.hotkey, entry.hotkey_info.win);
                    if let Some(command) = state.view.finish_hotkey_capture(key, win) {
                        state.pending_ui_cmds.push(command);
                        main_win.request_repaint();
                        continue;
                    }
                }
            }
            let (repeat_limit, disable_fullscreen) = {
                let st = bridge.borrow();
                (
                    st.view.config.hotkey_repeat_limit,
                    st.view.config.disable_hotkeys_on_fullscreen,
                )
            };
            if let Some(hk_idx) =
                hotkey_host.on_wm_hotkey(raw_wparam, repeat_limit, disable_fullscreen)
            {
                run_hotkey_index(
                    hk_idx,
                    ctrl_hwnd,
                    &paths,
                    &bridge,
                    &main_win,
                    &mut overlay,
                    &mut toast,
                    &uia,
                    &mut last_region,
                    &mut next_card_id,
                    file_logger.as_ref(),
                    #[cfg(feature = "sqlite")]
                    history_store.as_mut(),
                );
            }
        }
        for click in tray_events {
            if let Some(ref logger) = file_logger {
                logger.write_line_immediate(&format!("Tray click: {click:?}"));
            }
            handle_tray_click(
                click,
                ctrl_hwnd,
                &paths,
                &bridge,
                &main_win,
                &mut overlay,
                &mut toast,
                &uia,
                &mut hotkey_host,
                &mut tray,
                &mut last_region,
                &mut next_card_id,
                file_logger.as_ref(),
                #[cfg(feature = "sqlite")]
                history_store.as_mut(),
            );
        }

        // Drain UI commands emitted by `MainWindowView`
        let ui_cmds = std::mem::take(&mut bridge.borrow_mut().pending_ui_cmds);
        for cmd in ui_cmds {
            handle_ui_command(
                cmd,
                ctrl_hwnd,
                &paths,
                &exe_path,
                &bridge,
                &main_win,
                &mut overlay,
                &mut toast,
                &uia,
                &mut hotkey_host,
                &mut tray,
                &mut last_region,
                &mut next_card_id,
                file_logger.as_ref(),
                #[cfg(feature = "sqlite")]
                history_store.as_mut(),
            );
        }

        if bridge.borrow().exit_requested {
            break;
        }

        // Pump queued Win32 messages; sleep cleanly at 0% CPU when idle
        // SAFETY: Standard Win32 non-busy GUI event loop (`WaitMessage` when queue empty).
        unsafe {
            if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                if msg.message == windows::Win32::UI::WindowsAndMessaging::WM_QUIT {
                    break;
                }
                if msg.hwnd == main_win.hwnd() && matches!(msg.message, WM_CLOSE | WM_EXITSIZEMOVE)
                {
                    persist_main_window_bounds(&paths, bridge.as_ref(), &main_win);
                }
                let _ = TranslateMessage(&msg);
                let _ = DispatchMessageW(&msg);
            } else {
                let _ = WaitMessage();
            }
        }
    }

    persist_main_window_bounds(&paths, bridge.as_ref(), &main_win);
    let recording = bridge.borrow_mut().recording.take();
    drop(recording);
    hotkey_host.unregister_all();
    tray.set_visible(false);
    drop(main_win);
    // SAFETY: Destroys hidden controller window; `WM_NCDESTROY` frees `ControllerState`.
    unsafe {
        if IsWindow(Some(ctrl_hwnd)).as_bool() {
            let _ = DestroyWindow(ctrl_hwnd);
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_cli_command(
    cmd: CliCommand,
    ctrl_hwnd: HWND,
    paths: &AppPaths,
    _exe_path: &Path,
    bridge: &Rc<RefCell<SharedUiBridge>>,
    main_win: &EguiD3D11Window,
    overlay: &mut RegionOverlayHost,
    toast: &mut ToastHost,
    uia: &UiaCacheManager,
    _hotkey_host: &mut HotkeyHost,
    _tray: &mut TrayIcon,
    last_region: &mut Option<ScreenRect>,
    next_card_id: &mut u64,
    logger: Option<&logging::FileLogger>,
    #[cfg(feature = "sqlite")] history_store: Option<&mut HistoryStore>,
) {
    match cmd {
        CliCommand::ExitStohs => {
            bridge.borrow_mut().exit_requested = true;
            // SAFETY: Ends message loop wait cleanly.
            unsafe { PostQuitMessage(0) };
        }
        CliCommand::ActivateMainWindow
        | CliCommand::TriggerJob {
            job: HotkeyType::OpenMainWindow,
            ..
        } => {
            refresh_desktop_menus(bridge, ctrl_hwnd, main_win.hwnd());
            main_win.show_and_focus();
            record_retention_heap("activate");
        }
        CliCommand::TriggerJob {
            job: HotkeyType::PhotoEditor,
            file_path: Some(path),
        } => {
            let (dark, mut cfg) = {
                let st = bridge.borrow();
                (st.dark_theme, st.view.config.clone())
            };
            open_standalone_editor(
                EditorSource::PhotoFile(Path::new(&path)),
                ctrl_hwnd,
                dark,
                paths,
                &mut cfg,
                None,
            );
            bridge.borrow_mut().view.config = cfg;
        }
        CliCommand::TriggerJob { job, .. } => {
            run_default_job(
                DefaultJob::Capture(job, None, None),
                ctrl_hwnd,
                paths,
                bridge,
                main_win,
                overlay,
                toast,
                uia,
                last_region,
                next_card_id,
                logger,
                #[cfg(feature = "sqlite")]
                history_store,
            );
        }
        CliCommand::OpenImageEditor { file_path } => {
            let (dark, mut cfg) = {
                let st = bridge.borrow();
                (st.dark_theme, st.view.config.clone())
            };
            open_standalone_editor(
                file_path.as_deref().map_or(EditorSource::Empty, |path| {
                    EditorSource::File(Path::new(path))
                }),
                ctrl_hwnd,
                dark,
                paths,
                &mut cfg,
                None,
            );
            bridge.borrow_mut().view.config = cfg;
        }
        CliCommand::RunTask { .. } | CliCommand::RunWorkflow { .. } => {
            // Workflows & legacy custom task uploaders are deprecated in simplified Stohs.
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn run_hotkey_index(
    hk_idx: usize,
    ctrl_hwnd: HWND,
    paths: &AppPaths,
    bridge: &Rc<RefCell<SharedUiBridge>>,
    main_win: &EguiD3D11Window,
    overlay: &mut RegionOverlayHost,
    toast: &mut ToastHost,
    uia: &UiaCacheManager,
    last_region: &mut Option<ScreenRect>,
    next_card_id: &mut u64,
    logger: Option<&logging::FileLogger>,
    #[cfg(feature = "sqlite")] mut history_store: Option<&mut HistoryStore>,
) {
    let job_opt = bridge
        .borrow()
        .view
        .hotkeys
        .hotkeys
        .get(hk_idx)
        .map(|h| h.task_settings.job);
    let Some(job) = job_opt else {
        return;
    };
    if job.is_hidden() || job == HotkeyType::None {
        return;
    }
    if job == HotkeyType::OpenMainWindow {
        main_win.show_and_focus();
        return;
    }
    if job == HotkeyType::DisableHotkeys {
        let mut st = bridge.borrow_mut();
        st.view.config.disable_hotkeys = !st.view.config.disable_hotkeys;
        st.view.commands.push(UiCommand::ToggleHotkeys);
        return;
    }

    if control_recording(job, bridge) {
        return;
    }

    let (mut cfg, mut hk_task) = {
        let st = bridge.borrow();
        (
            st.view.config.clone(),
            st.view.hotkeys.hotkeys[hk_idx].task_settings.clone(),
        )
    };
    let res = {
        let mut env = PipelineEnv {
            controller_hwnd: ctrl_hwnd,
            paths,
            config: &mut cfg,
            task_settings: &mut hk_task,
            is_default_task: false,
            overlay,
            toast,
            uia,
            last_region: *last_region,
            next_card_id,
            logger,
            #[cfg(feature = "sqlite")]
            history_store: history_store.as_deref_mut(),
        };
        execute_capture_job(job, None, None, &mut env)
    };
    if res.last_region.is_some() {
        *last_region = res.last_region;
    }
    {
        let mut st = bridge.borrow_mut();
        st.view.config = cfg;
        if let Some(recording) = res.recording {
            st.recording = Some(recording);
            st.view.recording_active = true;
        }
        if let Some(slot) = st.view.hotkeys.hotkeys.get_mut(hk_idx) {
            slot.task_settings = hk_task;
        }
        if let Some(card) = res.card {
            st.view.push_capture_card(card);
        }
        if let Some(rgb) = res.picked_color {
            st.view.set_picked_color(rgb);
        }
        #[cfg(feature = "sqlite")]
        if res.history_item.is_some()
            && st.view.active_dialog == MainWindowDialog::History
            && st.view.history_state.page_cursors.is_empty()
        {
            refresh_history(&mut st.view, history_store.as_deref());
        }
        if res.modified_config {
            save_application_config(paths, &mut st.view);
        }
        if res.modified_hotkeys {
            save_hotkeys_config(paths, &mut st.view);
        }
    }
    main_win.request_repaint();
}

enum DefaultJob {
    Capture(HotkeyType, Option<isize>, Option<ScreenRect>),
    Image(RgbaImage),
}

#[allow(clippy::too_many_arguments)]
fn run_default_job(
    job: DefaultJob,
    ctrl_hwnd: HWND,
    paths: &AppPaths,
    bridge: &Rc<RefCell<SharedUiBridge>>,
    main_win: &EguiD3D11Window,
    overlay: &mut RegionOverlayHost,
    toast: &mut ToastHost,
    uia: &UiaCacheManager,
    last_region: &mut Option<ScreenRect>,
    next_card_id: &mut u64,
    logger: Option<&logging::FileLogger>,
    #[cfg(feature = "sqlite")] mut history_store: Option<&mut HistoryStore>,
) {
    if let DefaultJob::Capture(job, _, _) = job
        && control_recording(job, bridge)
    {
        return;
    }
    let mut cfg = bridge.borrow().view.config.clone();
    let mut default_task = cfg.default_task_settings.clone();
    let res = {
        let mut env = PipelineEnv {
            controller_hwnd: ctrl_hwnd,
            paths,
            config: &mut cfg,
            task_settings: &mut default_task,
            is_default_task: true,
            overlay,
            toast,
            uia,
            last_region: *last_region,
            next_card_id,
            logger,
            #[cfg(feature = "sqlite")]
            history_store: history_store.as_deref_mut(),
        };
        match job {
            DefaultJob::Capture(job, window, monitor) => {
                execute_capture_job(job, window, monitor, &mut env)
            }
            DefaultJob::Image(image) => process_supplied_image(image, &mut env),
        }
    };
    cfg.default_task_settings = default_task;
    if res.last_region.is_some() {
        *last_region = res.last_region;
    }
    {
        let mut st = bridge.borrow_mut();
        st.view.config = cfg;
        if let Some(recording) = res.recording {
            st.recording = Some(recording);
            st.view.recording_active = true;
        }
        if let Some(card) = res.card {
            st.view.push_capture_card(card);
        }
        if let Some(rgb) = res.picked_color {
            st.view.set_picked_color(rgb);
        }
        #[cfg(feature = "sqlite")]
        if res.history_item.is_some()
            && st.view.active_dialog == MainWindowDialog::History
            && st.view.history_state.page_cursors.is_empty()
        {
            refresh_history(&mut st.view, history_store.as_deref());
        }
        if res.modified_config {
            save_application_config(paths, &mut st.view);
        }
    }
    main_win.request_repaint();
}

fn control_recording(job: HotkeyType, bridge: &RefCell<SharedUiBridge>) -> bool {
    let is_control = matches!(
        job,
        HotkeyType::StopScreenRecording
            | HotkeyType::AbortScreenRecording
            | HotkeyType::PauseScreenRecording
    );
    if (is_control
        || matches!(
            job,
            HotkeyType::ScreenRecorder | HotkeyType::ScreenRecorderGIF
        ))
        && let Some(session) = &bridge.borrow().recording
    {
        session.command(job);
        return true;
    }
    is_control
}

fn bind_hotkey(
    state: &mut SharedUiBridge,
    host: &mut HotkeyHost,
    index: usize,
    key: InputKey,
    win: bool,
) -> Result<(), HotkeyBindingError> {
    let current = &mut state.view.hotkeys.hotkeys;
    let mut staged = current.clone();
    let entry = staged
        .get_mut(index)
        .ok_or(HotkeyBindingError::MissingShortcut)?;
    entry.hotkey_info.hotkey = key;
    entry.hotkey_info.win = win;
    if !entry.hotkey_info.is_valid_hotkey() {
        return Err(HotkeyBindingError::ModifierOnly);
    }
    if staged.iter().enumerate().any(|(other, entry)| {
        other != index && entry.hotkey_info.hotkey == key && entry.hotkey_info.win == win
    }) {
        return Err(HotkeyBindingError::AlreadyAssigned);
    }
    if state.allow_global_hotkeys {
        let disabled = state.view.config.disable_hotkeys;
        host.register_all(&mut staged, false);
        if staged[index].hotkey_info.status != HotkeyStatus::Registered {
            host.register_all(current, disabled);
            return Err(HotkeyBindingError::WindowsRegistrationFailed);
        }
        if disabled {
            host.register_all(&mut staged, true);
        }
    }
    *current = staged;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn handle_ui_command(
    cmd: UiCommand,
    ctrl_hwnd: HWND,
    paths: &AppPaths,
    exe_path: &Path,
    bridge: &Rc<RefCell<SharedUiBridge>>,
    main_win: &EguiD3D11Window,
    overlay: &mut RegionOverlayHost,
    toast: &mut ToastHost,
    uia: &UiaCacheManager,
    hotkey_host: &mut HotkeyHost,
    tray: &mut TrayIcon,
    last_region: &mut Option<ScreenRect>,
    next_card_id: &mut u64,
    logger: Option<&logging::FileLogger>,
    #[cfg(feature = "sqlite")] history_store: Option<&mut HistoryStore>,
) {
    #[cfg(feature = "sqlite")]
    let cmd = match cmd {
        UiCommand::HistoryFile { id, action } => {
            use stohs_ui::actions::HistoryFileAction;

            let path = history_store
                .as_deref()
                .and_then(|store| store.get(id).ok().flatten())
                .map(|item| PathBuf::from(item.file_path));
            let usable = path.filter(|path| match action {
                HistoryFileAction::OpenFolder => path.parent().is_some_and(Path::is_dir),
                _ => path.is_file(),
            });
            let Some(path) = usable else {
                bridge.borrow_mut().view.history_state.error =
                    Some("The capture file is unavailable. Its history entry was kept.");
                main_win.request_repaint();
                return;
            };
            bridge.borrow_mut().view.history_state.error = None;
            match action {
                HistoryFileAction::Open => UiCommand::OpenFile(path),
                HistoryFileAction::OpenFolder => UiCommand::OpenFolderForFile(path),
                HistoryFileAction::Edit => UiCommand::OpenImageEditorFile(path),
                HistoryFileAction::CopyImage => UiCommand::CopyImageFromFile(path),
            }
        }
        other => other,
    };
    let language = {
        let state = bridge.borrow();
        configured_language(state.view.config.language, state.view.system_language)
    };
    let job = match &cmd {
        UiCommand::CombineCaptures { files, horizontal } => {
            let combined = (|| {
                let mut images = Vec::with_capacity(files.len());
                let mut total_bytes = 0_usize;
                for path in files {
                    let image = decode_image_file(path)?;
                    total_bytes = total_bytes.saturating_add(image.pixels.len());
                    if total_bytes > MAX_IMAGE_BYTES {
                        return Err(stohs_core::CoreError::InvalidConfig(
                            "The combined images exceed the image size limit".into(),
                        ));
                    }
                    images.push(image);
                }
                let images = images.iter().collect::<Vec<_>>();
                let state = bridge.borrow();
                let options = &state
                    .view
                    .config
                    .default_task_settings
                    .tools_settings
                    .image_combiner_options;
                RgbaImage::combine_images(&images, *horizontal, options)
            })();
            match combined {
                Ok(image) => Some(DefaultJob::Image(image)),
                Err(err) => {
                    show_action_error(
                        main_win.hwnd(),
                        translate(
                            language,
                            "StohsUi_ImageCombineFailed",
                            "Could not combine images",
                        ),
                        &err.to_string(),
                    );
                    return;
                }
            }
        }
        UiCommand::CaptureMonitor {
            monitor_index: Some(index),
        } => {
            let bounds = bridge
                .borrow()
                .view
                .monitors_menu
                .iter()
                .find(|monitor| monitor.index == *index)
                .map(|monitor| monitor.bounds);
            let Some([x, y, width, height]) = bounds else {
                crate::pipeline::show_monitor_unavailable(ctrl_hwnd, language);
                return;
            };
            Some(DefaultJob::Capture(
                HotkeyType::ActiveMonitor,
                None,
                Some(ScreenRect::new(x, y, width, height)),
            ))
        }
        _ => cmd
            .capture_job()
            .map(|(job, window, _)| DefaultJob::Capture(job, window, None)),
    };
    if let Some(job) = job {
        run_default_job(
            job,
            ctrl_hwnd,
            paths,
            bridge,
            main_win,
            overlay,
            toast,
            uia,
            last_region,
            next_card_id,
            logger,
            #[cfg(feature = "sqlite")]
            history_store,
        );
        return;
    }
    match cmd {
        UiCommand::RefreshCaptureTargets => {
            refresh_desktop_menus(bridge, ctrl_hwnd, main_win.hwnd());
            main_win.request_repaint();
        }
        UiCommand::RefreshRecordingDevices => {
            let playback =
                stohs_win32::audio_capture::available_endpoints(true).unwrap_or_default();
            let microphones =
                stohs_win32::audio_capture::available_endpoints(false).unwrap_or_default();
            bridge.borrow_mut().view.recording_devices =
                Some(stohs_ui::settings::RecordingDevices {
                    playback,
                    microphones,
                });
            main_win.request_repaint();
        }
        UiCommand::OpenImageEditorEmpty
        | UiCommand::OpenImageEditorClipboard
        | UiCommand::OpenImageEditorFile(_) => {
            let source = match &cmd {
                UiCommand::OpenImageEditorFile(p) => EditorSource::File(p),
                UiCommand::OpenImageEditorClipboard => EditorSource::Clipboard,
                _ => EditorSource::Empty,
            };
            let (dark, mut cfg) = {
                let st = bridge.borrow();
                (st.dark_theme, st.view.config.clone())
            };
            open_standalone_editor(source, main_win.hwnd(), dark, paths, &mut cfg, None);
            bridge.borrow_mut().view.config = cfg;
        }
        UiCommand::PinFromClipboard => pin_from_clipboard(ctrl_hwnd, language),
        UiCommand::PinFile(p) => match decode_image_file(&p) {
            Ok(image) => pin_image(ctrl_hwnd, image, language),
            Err(err) => show_image_open_error(ctrl_hwnd, language, &err.to_string()),
        },
        UiCommand::OpenScreenshotsFolder => {
            let root = {
                let st = bridge.borrow();
                effective_screenshots_root(
                    paths,
                    &st.view.config,
                    &st.view.config.default_task_settings,
                )
            };
            let _ = std::fs::create_dir_all(&root);
            open_in_shell(&root);
        }
        UiCommand::OpenFile(p) => open_in_shell(&p),
        UiCommand::OpenFolderForFile(p) => open_in_shell(p.parent().unwrap_or(&p)),
        UiCommand::CopyImageFromFile(p) => match decode_image_file(&p) {
            Ok(img) => {
                let (fill_background, png) = {
                    let st = bridge.borrow();
                    (
                        st.view.config.default_clipboard_copy_image_fill_background,
                        st.view.config.use_alternative_clipboard_copy_image,
                    )
                };
                if let Err(err) = set_clipboard_image(ctrl_hwnd, &img, fill_background, png) {
                    show_action_error(
                        ctrl_hwnd,
                        translate(
                            language,
                            "StohsUi_ToastClipboardCopyFailed",
                            "Clipboard copy failed",
                        ),
                        &err.to_string(),
                    );
                }
            }
            Err(err) => show_image_open_error(ctrl_hwnd, language, &err.to_string()),
        },
        UiCommand::CopyFileToClipboard(p) => {
            if let Err(err) = set_clipboard_file_drop(ctrl_hwnd, &p) {
                show_action_error(
                    ctrl_hwnd,
                    translate(
                        language,
                        "StohsUi_ToastClipboardCopyFailed",
                        "Clipboard copy failed",
                    ),
                    &err.to_string(),
                );
            }
        }
        UiCommand::CopyText(txt) => {
            if let Err(err) = set_clipboard_text(ctrl_hwnd, &txt) {
                show_action_error(
                    ctrl_hwnd,
                    translate(
                        language,
                        "StohsUi_ToastClipboardCopyFailed",
                        "Clipboard copy failed",
                    ),
                    &err.to_string(),
                );
            }
        }
        UiCommand::RemoveSessionCard(id) => {
            bridge.borrow_mut().view.remove_capture_card(id);
            main_win.request_repaint();
        }
        UiCommand::ClearSessionCards => {
            record_retention_heap("before-clear");
            bridge.borrow_mut().view.clear_cards();
            main_win.request_repaint();
            record_retention_heap("after-clear");
            if std::env::var_os("STOHS_RETENTION_HEAP_TRIM").is_some() {
                use windows::Win32::System::Memory::{HeapOptimizeResources, HeapSetInformation};
                let settings = [1_u32, 0];
                // SAFETY: Two DWORDs contain the current version and zero flags for synchronous heap optimization.
                let trimmed = unsafe {
                    HeapSetInformation(
                        None,
                        HeapOptimizeResources,
                        Some(settings.as_ptr().cast()),
                        std::mem::size_of_val(&settings),
                    )
                };
                record_retention_heap(if trimmed.is_ok() {
                    "trimmed"
                } else {
                    "trim-failed"
                });
            }
        }
        UiCommand::SaveConfigs => {
            let mut st = bridge.borrow_mut();
            save_application_config(paths, &mut st.view);
            save_hotkeys_config(paths, &mut st.view);
            main_win.set_font_language(configured_language(
                st.view.config.language,
                st.view.system_language,
            ));
            main_win.request_repaint();
        }
        UiCommand::SetAutostart(enabled) if !paths.sandbox => {
            let error = set_autostart(enabled, exe_path)
                .err()
                .map(|err| err.to_string());
            update_autostart_view(&mut bridge.borrow_mut().view, exe_path, error);
            main_win.request_repaint();
        }
        UiCommand::SetTrayVisible(visible) => {
            if !paths.sandbox {
                tray.set_visible(visible);
                main_win.set_hide_on_close(visible);
                save_application_config(paths, &mut bridge.borrow_mut().view);
                main_win.request_repaint();
            }
        }
        UiCommand::UpdateTheme => refresh_theme(bridge.as_ref(), main_win),
        UiCommand::BindHotkey { index, key, win } => {
            let mut st = bridge.borrow_mut();
            let error = bind_hotkey(&mut st, hotkey_host, index, key, win).err();
            st.view.set_hotkey_binding_error(error);
            if error.is_none() {
                save_hotkeys_config(paths, &mut st.view);
            }
            main_win.request_repaint();
        }
        UiCommand::ToggleHotkeys | UiCommand::ReRegisterHotkeys | UiCommand::ResetHotkeys => {
            let mut st = bridge.borrow_mut();
            if st.allow_global_hotkeys {
                let disabled = st.view.config.disable_hotkeys;
                hotkey_host.register_all(&mut st.view.hotkeys.hotkeys, disabled);
            }
            save_application_config(paths, &mut st.view);
            save_hotkeys_config(paths, &mut st.view);
            main_win.request_repaint();
        }
        #[cfg(feature = "sqlite")]
        UiCommand::RefreshHistory => {
            refresh_history(&mut bridge.borrow_mut().view, history_store.as_deref());
            main_win.request_repaint();
        }
        #[cfg(feature = "sqlite")]
        UiCommand::DeleteHistoryItem(id) | UiCommand::ToggleFavoriteHistoryItem(id) => {
            let store = history_store.as_deref();
            let result = store.map(|store| {
                if matches!(cmd, UiCommand::DeleteHistoryItem(_)) {
                    store.delete(id)
                } else {
                    store.toggle_favorite(id)
                }
            });
            let mut st = bridge.borrow_mut();
            if matches!(result, Some(Ok(()))) {
                refresh_history(&mut st.view, store);
            } else {
                st.view.history_state.error =
                    Some("Could not update History. The existing entry was kept.");
            }
            main_win.request_repaint();
        }
        UiCommand::ExitApp => {
            bridge.borrow_mut().exit_requested = true;
            // SAFETY: Requests message loop termination.
            unsafe { PostQuitMessage(0) };
        }
        _ => {}
    }
}

#[cfg(feature = "sqlite")]
fn refresh_history(view: &mut MainWindowView, store: Option<&HistoryStore>) {
    const PAGE_SIZE: usize = 100;
    let state = &mut view.history_state;
    if let Some(Ok(mut rows)) = store.map(|store| {
        store.search_before(
            &state.search_query,
            state.favorites_only,
            state.page_cursors.last().copied(),
            PAGE_SIZE + 1,
        )
    }) {
        state.has_older = rows.len() > PAGE_SIZE;
        state.error = None;
        rows.truncate(PAGE_SIZE);
        if state
            .selected_id
            .is_some_and(|id| !rows.iter().any(|row| row.id == id))
        {
            state.selected_id = None;
        }
        view.history_items = rows;
    } else {
        state.error = Some("Could not load History. Try Refresh.");
        state.has_older = false;
        state.selected_id = None;
        view.history_items.clear();
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_tray_click(
    click: TrayClick,
    ctrl_hwnd: HWND,
    paths: &AppPaths,
    bridge: &Rc<RefCell<SharedUiBridge>>,
    main_win: &EguiD3D11Window,
    overlay: &mut RegionOverlayHost,
    toast: &mut ToastHost,
    uia: &UiaCacheManager,
    hotkey_host: &mut HotkeyHost,
    tray: &mut TrayIcon,
    last_region: &mut Option<ScreenRect>,
    next_card_id: &mut u64,
    logger: Option<&logging::FileLogger>,
    #[cfg(feature = "sqlite")] history_store: Option<&mut HistoryStore>,
) {
    match click {
        TrayClick::LeftSingle | TrayClick::LeftDouble | TrayClick::Middle => {
            let job = {
                let st = bridge.borrow();
                match click {
                    TrayClick::LeftSingle => st.view.config.tray_left_click_action,
                    TrayClick::LeftDouble => st.view.config.tray_left_double_click_action,
                    TrayClick::Middle => st.view.config.tray_middle_click_action,
                    TrayClick::Right => HotkeyType::None,
                }
            };
            if job == HotkeyType::OpenMainWindow {
                refresh_desktop_menus(bridge, ctrl_hwnd, main_win.hwnd());
                main_win.show_and_focus();
            } else if job != HotkeyType::None && job.is_allowed() {
                run_default_job(
                    DefaultJob::Capture(job, None, None),
                    ctrl_hwnd,
                    paths,
                    bridge,
                    main_win,
                    overlay,
                    toast,
                    uia,
                    last_region,
                    next_card_id,
                    logger,
                    #[cfg(feature = "sqlite")]
                    history_store,
                );
            }
        }
        TrayClick::Right => {
            refresh_desktop_menus(bridge, ctrl_hwnd, main_win.hwnd());
            let (after_flags, hotkeys_disabled, windows, language) = {
                let st = bridge.borrow();
                (
                    st.view.config.default_task_settings.after_capture_job,
                    st.view.config.disable_hotkeys,
                    st.view.windows_menu.clone(),
                    configured_language(st.view.config.language, st.view.system_language),
                )
            };
            let label = |key, english| {
                translate(language, key, english)
                    .trim_end_matches(['.', '…'])
                    .to_owned()
            };
            let window_children = windows
                .iter()
                .enumerate()
                .map(|(i, window)| NativeMenuItem::Command {
                    id: TRAY_CMD_WINDOW_BASE + i as u32,
                    label: window.title.clone(),
                    checked: false,
                })
                .collect();
            let after_children: Vec<NativeMenuItem> = AfterCaptureTasks::TRAY_SAVE_COPY_TASKS
                .iter()
                .enumerate()
                .map(|(i, &flag)| NativeMenuItem::Command {
                    id: TRAY_CMD_AFTER_CAPTURE_BASE + i as u32,
                    label: localized_after_capture_task_label(language, flag).to_owned(),
                    checked: after_flags.contains(flag),
                })
                .collect();

            let menu = vec![
                NativeMenuItem::Submenu {
                    label: label("MainMenuBuilder_Capture", "Capture"),
                    children: vec![
                        NativeMenuItem::Command {
                            id: TRAY_CMD_CAPTURE_REGION,
                            label: label("HotkeySettingsWindow_CaptureRegion", "Region"),
                            checked: false,
                        },
                        NativeMenuItem::Submenu {
                            label: label("MainMenuBuilder_Window", "Window"),
                            children: window_children,
                        },
                        NativeMenuItem::Command {
                            id: TRAY_CMD_CAPTURE_MONITOR,
                            label: label("StohsUi_MonitorAtCursor", "Monitor at cursor"),
                            checked: false,
                        },
                        NativeMenuItem::Command {
                            id: TRAY_CMD_RECORD_MP4,
                            label: label("MainMenuBuilder_ScreenRecording", "Screen recording"),
                            checked: false,
                        },
                        NativeMenuItem::Command {
                            id: TRAY_CMD_RECORD_GIF,
                            label: label(
                                "MainMenuBuilder_ScreenRecordingGif",
                                "Screen recording (GIF)",
                            ),
                            checked: false,
                        },
                        NativeMenuItem::Command {
                            id: TRAY_CMD_SCROLLING,
                            label: label("MainMenuBuilder_ScrollingCapture", "Scrolling capture"),
                            checked: false,
                        },
                    ],
                },
                NativeMenuItem::Submenu {
                    label: label("MainMenuBuilder_AfterCaptureTasks", "After capture tasks"),
                    children: after_children,
                },
                NativeMenuItem::Separator,
                NativeMenuItem::Command {
                    id: TRAY_CMD_HISTORY,
                    label: label("MainMenuBuilder_History", "History"),
                    checked: false,
                },
                NativeMenuItem::Command {
                    id: TRAY_CMD_FOLDER,
                    label: label("StohsUi_CaptureFolder", "Screenshots folder"),
                    checked: false,
                },
                NativeMenuItem::Separator,
                NativeMenuItem::Command {
                    id: TRAY_CMD_APP_SETTINGS,
                    label: label(
                        "MainMenuBuilder_ApplicationSettings",
                        "Application settings",
                    ),
                    checked: false,
                },
                NativeMenuItem::Command {
                    id: TRAY_CMD_TASK_SETTINGS,
                    label: label("MainMenuBuilder_TaskSettings", "Task settings"),
                    checked: false,
                },
                NativeMenuItem::Command {
                    id: TRAY_CMD_HOTKEY_SETTINGS,
                    label: label("MainMenuBuilder_HotkeySettings", "Hotkey settings"),
                    checked: false,
                },
                NativeMenuItem::Command {
                    id: TRAY_CMD_TOGGLE_HOTKEYS,
                    label: if hotkeys_disabled {
                        label("MainMenuBuilder_EnableHotkeys", "Enable hotkeys")
                    } else {
                        label("MainMenuBuilder_DisableHotkeys", "Disable hotkeys")
                    },
                    checked: false,
                },
                NativeMenuItem::Separator,
                NativeMenuItem::Command {
                    id: TRAY_CMD_SHOW,
                    label: label("MainMenuBuilder_ShowStohs", "Show Stohs"),
                    checked: false,
                },
                NativeMenuItem::Command {
                    id: TRAY_CMD_EXIT,
                    label: label("MainMenuBuilder_Exit", "Exit"),
                    checked: false,
                },
            ];

            if let Some(cmd) = tray.show_popup_menu(&menu) {
                match cmd {
                    TRAY_CMD_SHOW => {
                        refresh_desktop_menus(bridge, ctrl_hwnd, main_win.hwnd());
                        main_win.show_and_focus();
                    }
                    TRAY_CMD_CAPTURE_REGION
                    | TRAY_CMD_CAPTURE_MONITOR
                    | TRAY_CMD_RECORD_MP4
                    | TRAY_CMD_RECORD_GIF
                    | TRAY_CMD_SCROLLING
                    | TRAY_CMD_WINDOW_BASE..=TRAY_CMD_WINDOW_LAST => {
                        let (job, target) = match cmd {
                            TRAY_CMD_CAPTURE_REGION => (HotkeyType::RectangleRegion, None),
                            TRAY_CMD_CAPTURE_MONITOR => (HotkeyType::ActiveMonitor, None),
                            TRAY_CMD_RECORD_MP4 => (HotkeyType::ScreenRecorder, None),
                            TRAY_CMD_RECORD_GIF => (HotkeyType::ScreenRecorderGIF, None),
                            TRAY_CMD_SCROLLING => (HotkeyType::ScrollingCapture, None),
                            window => (
                                HotkeyType::CustomWindow,
                                windows
                                    .get((window - TRAY_CMD_WINDOW_BASE) as usize)
                                    .map(|item| item.hwnd),
                            ),
                        };
                        run_default_job(
                            DefaultJob::Capture(job, target, None),
                            ctrl_hwnd,
                            paths,
                            bridge,
                            main_win,
                            overlay,
                            toast,
                            uia,
                            last_region,
                            next_card_id,
                            logger,
                            #[cfg(feature = "sqlite")]
                            history_store,
                        );
                    }
                    TRAY_CMD_TOGGLE_HOTKEYS => {
                        let mut st = bridge.borrow_mut();
                        st.view.config.disable_hotkeys = !st.view.config.disable_hotkeys;
                        if st.allow_global_hotkeys {
                            let disabled = st.view.config.disable_hotkeys;
                            hotkey_host.register_all(&mut st.view.hotkeys.hotkeys, disabled);
                        }
                        save_application_config(paths, &mut st.view);
                        main_win.request_repaint();
                    }
                    TRAY_CMD_HISTORY => {
                        let mut st = bridge.borrow_mut();
                        st.view.active_dialog = MainWindowDialog::History;
                        #[cfg(feature = "sqlite")]
                        refresh_history(&mut st.view, history_store.as_deref());
                        drop(st);
                        main_win.show_and_focus();
                    }
                    TRAY_CMD_FOLDER => {
                        let root = {
                            let st = bridge.borrow();
                            effective_screenshots_root(
                                paths,
                                &st.view.config,
                                &st.view.config.default_task_settings,
                            )
                        };
                        open_in_shell(&root);
                    }
                    TRAY_CMD_APP_SETTINGS => {
                        bridge.borrow_mut().view.active_dialog =
                            MainWindowDialog::ApplicationSettings;
                        main_win.show_and_focus();
                    }
                    TRAY_CMD_TASK_SETTINGS => {
                        bridge.borrow_mut().view.active_dialog = MainWindowDialog::TaskSettings;
                        main_win.show_and_focus();
                    }
                    TRAY_CMD_HOTKEY_SETTINGS => {
                        bridge.borrow_mut().view.active_dialog = MainWindowDialog::HotkeySettings;
                        main_win.show_and_focus();
                    }
                    TRAY_CMD_EXIT => {
                        bridge.borrow_mut().exit_requested = true;
                        // SAFETY: Requests message loop shutdown.
                        unsafe { PostQuitMessage(0) };
                    }
                    x if x >= TRAY_CMD_AFTER_CAPTURE_BASE => {
                        let idx = (x - TRAY_CMD_AFTER_CAPTURE_BASE) as usize;
                        if let Some(&flag) = AfterCaptureTasks::TRAY_SAVE_COPY_TASKS.get(idx) {
                            let mut st = bridge.borrow_mut();
                            let enabled = !st
                                .view
                                .config
                                .default_task_settings
                                .after_capture_job
                                .contains(flag);
                            let view = &mut st.view;
                            view.config.set_default_after_capture_task(
                                flag,
                                enabled,
                                Some(&mut view.hotkeys),
                            );
                            save_application_config(paths, view);
                            save_hotkeys_config(paths, view);
                            main_win.request_repaint();
                        }
                    }
                    _ => {}
                }
            }
        }
    }
}

fn refresh_desktop_menus(bridge: &Rc<RefCell<SharedUiBridge>>, ctrl_hwnd: HWND, main_hwnd: HWND) {
    let ignore = [ctrl_hwnd.0 as isize, main_hwnd.0 as isize];
    let wins = enumerate_windows(&ignore, false)
        .into_iter()
        .filter(|w| w.hwnd != 0 && !w.title.is_empty())
        .map(|w| WindowMenuItem {
            hwnd: w.hwnd,
            title: w.title,
            process_name: w.process_name,
        })
        .collect();
    let mons = enumerate_monitors()
        .into_iter()
        .enumerate()
        .map(|(i, m)| MonitorMenuItem {
            index: i,
            bounds: [m.bounds.x, m.bounds.y, m.bounds.width, m.bounds.height],
            primary: m.primary,
        })
        .collect();

    let mut st = bridge.borrow_mut();
    st.view.windows_menu = wins;
    st.view.monitors_menu = mons;
}

fn update_autostart_view(view: &mut MainWindowView, exe: &Path, action_error: Option<String>) {
    let state = autostart_state(exe);
    view.autostart_enabled = matches!(&state, Ok(AutostartState::ThisExecutable));
    view.autostart_conflict = matches!(&state, Ok(AutostartState::OtherExecutable));
    view.autostart_note = action_error.or_else(|| state.err().map(|err| err.to_string()));
}

fn persist_main_window_bounds(
    paths: &AppPaths,
    bridge: &RefCell<SharedUiBridge>,
    window: &EguiD3D11Window,
) {
    if paths.sandbox {
        return;
    }
    let mut shared = bridge.borrow_mut();
    let config = &mut shared.view.config;
    if !config.remember_main_form_position && !config.remember_main_form_size {
        return;
    }
    let Some((position, size)) = window.normal_bounds() else {
        return;
    };
    let moved = config.remember_main_form_position && config.main_form_position != position;
    let resized = config.remember_main_form_size && config.main_form_size != size;
    if moved {
        config.main_form_position = position;
    }
    if resized {
        config.main_form_size = size;
    }
    if moved || resized {
        save_application_config(paths, &mut shared.view);
        window.request_repaint();
    }
}

fn refresh_theme(bridge: &RefCell<SharedUiBridge>, main_window: &EguiD3D11Window) {
    let dark = {
        let mut shared = bridge.borrow_mut();
        let dark = resolved_dark_theme(&shared.view.config.theme_options);
        if dark == shared.dark_theme {
            return;
        }
        shared.dark_theme = dark;
        dark
    };
    main_window.set_dark_theme(dark);
    main_window.request_repaint();
}

pub(crate) fn resolved_dark_theme(options: &ApplicationThemeOptions) -> bool {
    use windows::core::w;

    if !options.use_system_theme {
        return options.resolve_dark(None);
    }
    let mut light = 1_u32;
    let mut size = std::mem::size_of::<u32>() as u32;
    // SAFETY: Query the user's OS color preference into a writable DWORD.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&mut light as *mut u32).cast()),
            Some(&mut size),
        )
    };
    options.resolve_dark(status.is_ok().then_some(light == 0))
}

pub(crate) fn windows_ui_language() -> SupportedLanguage {
    use windows::Win32::Globalization::{GetUserDefaultUILanguage, LCIDToLocaleName};

    let mut name = [0_u16; 85];
    // SAFETY: Reads the user's Windows UI language into a writable UTF-16 buffer.
    let count =
        unsafe { LCIDToLocaleName(u32::from(GetUserDefaultUILanguage()), Some(&mut name), 0) };
    let length = count.saturating_sub(1).max(0) as usize;
    stohs_core::i18n::system_language(&String::from_utf16_lossy(&name[..length]))
}

fn create_controller_window() -> Result<HWND, Box<dyn std::error::Error>> {
    let class_wide = to_wide(CTRL_CLASS);
    // SAFETY: Current process HINSTANCE.
    let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
    let wc = WNDCLASSW {
        lpfnWndProc: Some(ctrl_wnd_proc),
        hInstance: HINSTANCE(hmod.0),
        lpszClassName: PCWSTR(class_wide.as_ptr()),
        ..Default::default()
    };
    // SAFETY: Registers hidden controller window class cleanly once.
    unsafe {
        let _ = RegisterClassW(&wc);
    }
    let title_w = to_wide("StohsController");
    // SAFETY: Top-level hidden window receiving `WM_HOTKEY`, tray callbacks, and IPC messages.
    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            PCWSTR(class_wide.as_ptr()),
            PCWSTR(title_w.as_ptr()),
            Default::default(),
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }?;
    Ok(hwnd)
}

fn drain_controller_events(hwnd: HWND) -> (Vec<usize>, Vec<TrayClick>, bool, bool) {
    // SAFETY: Single GUI thread owns `ControllerState` inside `GWLP_USERDATA`.
    let sp = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ControllerState;
    if sp.is_null() {
        return (Vec::new(), Vec::new(), false, false);
    }
    // SAFETY: Exclusive GUI-thread access to controller queues.
    let st = unsafe { &mut *sp };
    let hk = st.pending_hotkeys.drain(..).collect();
    let tr = st.pending_tray.drain(..).collect();
    let tb = std::mem::take(&mut st.pending_taskbar_recreate);
    let theme = std::mem::take(&mut st.pending_theme_change);
    (hk, tr, tb, theme)
}

unsafe extern "system" fn ctrl_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Reads `ControllerState` pointer attached to `hwnd`.
    let sp = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut ControllerState;
    if !sp.is_null() {
        if msg == windows::Win32::UI::WindowsAndMessaging::WM_NCDESTROY {
            // SAFETY: Reclaims owned `ControllerState` once on teardown with no live `&mut` alias.
            unsafe {
                SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                drop(Box::from_raw(sp));
            }
            // SAFETY: Standard Win32 fallback.
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        // SAFETY: Single GUI thread owns `sp`.
        let st = unsafe { &mut *sp };
        let theme_changed = matches!(msg, WM_SETTINGCHANGE | WM_THEMECHANGED);
        let taskbar_recreated = st.taskbar_created_msg != 0 && msg == st.taskbar_created_msg;
        if theme_changed || taskbar_recreated {
            st.pending_theme_change |= theme_changed;
            st.pending_taskbar_recreate |= taskbar_recreated;
            // SAFETY: Wake the main loop if PeekMessage dispatched a nonqueued broadcast.
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_APP_MAIN_UI_WAKE, WPARAM(0), LPARAM(0));
            }
            if taskbar_recreated {
                return LRESULT(0);
            }
        }
        if msg == WM_HOTKEY {
            st.pending_hotkeys.push_back(wparam.0);
            return LRESULT(0);
        }
        if msg == TRAY_CALLBACK_MSG {
            let click = match lparam.0 as u32 {
                windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP => {
                    Some(TrayClick::LeftSingle)
                }
                windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONDBLCLK => {
                    Some(TrayClick::LeftDouble)
                }
                windows::Win32::UI::WindowsAndMessaging::WM_RBUTTONUP => Some(TrayClick::Right),
                windows::Win32::UI::WindowsAndMessaging::WM_MBUTTONUP => Some(TrayClick::Middle),
                _ => None,
            };
            if let Some(c) = click {
                st.pending_tray.push_back(c);
                // SAFETY: Wake the controller when Explorer delivers the click as a sent message.
                unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_APP_MAIN_UI_WAKE, WPARAM(0), LPARAM(0));
                }
            }
            return LRESULT(0);
        }
    }
    // SAFETY: Standard Win32 fallback.
    unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
}

fn save_application_config(paths: &AppPaths, view: &mut MainWindowView) {
    view.application_save_error = write_application_config(paths, &view.config);
}

fn save_hotkeys_config(paths: &AppPaths, view: &mut MainWindowView) {
    view.hotkeys_save_error = write_hotkeys_config(paths, &view.hotkeys);
}

fn write_application_config(paths: &AppPaths, config: &ApplicationConfig) -> Option<String> {
    if !paths.sandbox
        && let Err(err) = config.save_atomic(&paths.application_config_path())
    {
        tracing::warn!(%err, "Could not write application settings");
        return Some(err.to_string());
    }
    None
}

fn write_hotkeys_config(paths: &AppPaths, config: &HotkeysConfig) -> Option<String> {
    if !paths.sandbox
        && let Err(err) = config.save_atomic(&paths.hotkeys_config_path())
    {
        tracing::warn!(%err, "Could not write hotkey settings");
        return Some(err.to_string());
    }
    None
}

fn registry_personal_path() -> Option<String> {
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .find_map(|hive| registry_system_option_string(hive, windows::core::w!("PersonalPath")))
}

fn registry_logging_disabled() -> bool {
    use windows::core::w;
    [HKEY_LOCAL_MACHINE, HKEY_CURRENT_USER]
        .into_iter()
        .find_map(|hive| {
            let mut value = 0_u32;
            let mut bytes = std::mem::size_of_val(&value) as u32;
            // SAFETY: Reads a DWORD of the current policy into a writable buffer.
            let status = unsafe {
                RegGetValueW(
                    hive,
                    w!(r"SOFTWARE\Stohs"),
                    w!("DisableLogging"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some((&mut value as *mut u32).cast()),
                    Some(&mut bytes),
                )
            };
            if status.is_ok() {
                return Some(value != 0);
            }
            registry_system_option_string(hive, w!("DisableLogging"))
                .and_then(|text| text.trim().to_ascii_lowercase().parse::<bool>().ok())
        })
        .unwrap_or(false)
}

fn registry_system_option_string(
    hive: windows::Win32::System::Registry::HKEY,
    name: PCWSTR,
) -> Option<String> {
    let mut buffer = [0u16; 32768];
    let mut size = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: The key and value names are NUL-terminated and size describes the writable buffer.
    let status = unsafe {
        RegGetValueW(
            hive,
            windows::core::w!(r"SOFTWARE\Stohs"),
            name,
            RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        let n = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..n])
    })
}

fn windows_documents_dir(fallback: &Path) -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_Documents, KF_FLAG_DONT_VERIFY, SHGetKnownFolderPath,
    };

    // SAFETY: Uses a constant known-folder ID and the current user's token.
    let known_folder =
        unsafe { SHGetKnownFolderPath(&FOLDERID_Documents, KF_FLAG_DONT_VERIFY, None) };
    if let Ok(path) = known_folder {
        // SAFETY: Shell returns an owned, NUL-terminated UTF-16 path allocated by COM.
        return unsafe {
            let result = PathBuf::from(std::ffi::OsString::from_wide(path.as_wide()));
            CoTaskMemFree(Some(path.0.cast()));
            result
        };
    }
    std::env::var_os("USERPROFILE").map_or_else(
        || fallback.to_owned(),
        |profile| PathBuf::from(profile).join("Documents"),
    )
}
