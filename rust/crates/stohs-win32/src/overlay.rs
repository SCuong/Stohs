//! Native Win32 + Direct2D/DirectWrite ShareX v21 Region Capture & Screen Color Picker Overlay.
//!
//! Renders the frozen virtual-desktop capture with:
//! - 20% dark dim cutout around hovered window/UIA control or active selection
//! - 1 px black base border + 1 px dashed white `[5, 5]` marching ants (`-15 px/s`)
//! - 200 ms animated hover morph (`HoverAnimation`) + background UIA prewarm
//! - 15x15 circular or square magnifier (`rgba(173,216,230,125)` crosshair + grid + RGB readout)
//! - Area coordinate badge (`X: n Y: n W: n H: n`) and keyboard nudging / Tab snap switching
//! - Optional HWND reuse (`STOHS_REGION_REUSE` != `"0"`) with immediate bitmap drop on hide and
//!   60-second idle teardown (`OverlayReuseGate`).

use std::mem::ManuallyDrop;
use std::time::Instant;

use stohs_core::config::RegionCaptureOptions;
use stohs_core::image_io::RgbaImage;
use stohs_core::name_parser::format_pixel_info;
use windows::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F, D2D1_PIXEL_FORMAT,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ANTIALIAS_MODE_PER_PRIMITIVE, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
    D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR, D2D1_BITMAP_PROPERTIES, D2D1_CAP_STYLE_FLAT,
    D2D1_DASH_STYLE_CUSTOM, D2D1_DRAW_TEXT_OPTIONS_CLIP, D2D1_ELLIPSE, D2D1_FACTORY_OPTIONS,
    D2D1_FACTORY_TYPE_SINGLE_THREADED, D2D1_FEATURE_LEVEL_DEFAULT,
    D2D1_HWND_RENDER_TARGET_PROPERTIES, D2D1_LAYER_OPTIONS_NONE, D2D1_LAYER_PARAMETERS,
    D2D1_LINE_JOIN_MITER, D2D1_PRESENT_OPTIONS_NONE, D2D1_RENDER_TARGET_PROPERTIES,
    D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1_RENDER_TARGET_TYPE_SOFTWARE,
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory,
    ID2D1HwndRenderTarget, ID2D1Layer, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, ReleaseCapture, SetCapture, VK_CONTROL, VK_DOWN, VK_ESCAPE, VK_LEFT, VK_MENU,
    VK_OEM_3, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, IDC_CROSS, IsWindow, KillTimer, LoadCursorW, MSG, PM_REMOVE, PeekMessageW,
    PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE, SWP_SHOWWINDOW,
    SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
    WM_APP, WM_KEYDOWN, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY,
    WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    WaitMessage,
};
use windows::core::PCWSTR;
use windows_numerics::{Matrix3x2, Vector2};

use crate::capture::{BgraFrame, capture_screen_bgra, enumerate_windows};
use crate::dpi::{
    active_monitor_at_cursor, cursor_position, enumerate_monitors, virtual_screen_bounds,
};
use crate::overlay_state::{
    HoverAnimation, MagnifierLayout, MonitorInfo, OverlayReuseGate, RegionInteractionState,
    RegionOutcome, ScreenPoint, ScreenRect, marching_ants_dash_offset,
};
use crate::raii::last_win32_error;
use crate::single_instance::to_wide;
use crate::uia::UiaCacheManager;
use crate::window_hit_test::{HitTestEngine, WindowRectEntry};
use crate::{Win32Error, Win32Result};

const OVERLAY_CLASS: &str = "StohsRegionCaptureOverlayWindow";
const TIMER_ANIM_ID: usize = 1;
const TIMER_IDLE_TRIM_ID: usize = 2;
const WM_APP_UIA_READY: u32 = WM_APP + 21;
const ANIM_INTERVAL_MS: u32 = 16;

static OVERLAY_CLASS_REG: std::sync::OnceLock<()> = std::sync::OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OverlayMode {
    RegionCapture {
        multi_region: bool,
        quick_capture: bool,
    },
    ColorPicker {
        show_magnifier: bool,
        info_text: String,
    },
}

#[derive(Debug, Clone)]
pub enum OverlayCaptureOutput {
    Cancelled,
    RegionCaptured {
        image: RgbaImage,
        bounds: ScreenRect,
    },
    MultiRegionCaptured {
        images: Vec<(ScreenRect, RgbaImage)>,
    },
    ColorPicked {
        rgb: [u8; 3],
        point: ScreenPoint,
        control_pressed: bool,
    },
}

/// Session statistics emitted for reuse latency & memory regression checks.
#[derive(Debug, Clone, Copy, Default)]
pub struct OverlayMetrics {
    pub reused_window: bool,
    pub capture_ms: f64,
    pub overlay_ready_ms: f64,
}

struct D2DResources {
    factory: ID2D1Factory,
    _dwrite: IDWriteFactory,
    rt: ID2D1HwndRenderTarget,
    text_format: IDWriteTextFormat,
    mono_format: IDWriteTextFormat,
    layer: ID2D1Layer,
    dim_brush: ID2D1SolidColorBrush,
    black_brush: ID2D1SolidColorBrush,
    white_brush: ID2D1SolidColorBrush,
    badge_bg_brush: ID2D1SolidColorBrush,
    crosshair_brush: ID2D1SolidColorBrush,
    mag_grid_brush: ID2D1SolidColorBrush,
    mag_cross_brush: ID2D1SolidColorBrush,
}

struct ActiveSession {
    mode: OverlayMode,
    options: RegionCaptureOptions,
    bounds: ScreenRect,
    monitors: Vec<MonitorInfo>,
    frame: BgraFrame,
    bg_bitmap: ID2D1Bitmap,
    state: RegionInteractionState,
    hit_engine: HitTestEngine,
    hover_anim: HoverAnimation,
    mag_layout: MagnifierLayout,
    cursor: ScreenPoint,
    snap_to_controls: bool,
    started_at: Instant,
    last_dash_offset: f32,
    dashed_stroke: Option<ID2D1StrokeStyle>,
    finished: bool,
    outcome: Option<RegionOutcome>,
    picked_color: Option<(ScreenPoint, [u8; 3])>,
    color_control_pressed: Option<bool>,
}

struct OverlayWindowData {
    d2d: D2DResources,
    session: Option<ActiveSession>,
    last_gate: Option<OverlayReuseGate>,
}

/// Reusable native Win32 + Direct2D ShareX v21 region capture & color picker overlay host.
pub struct RegionOverlayHost {
    hwnd: Option<HWND>,
}

impl Default for RegionOverlayHost {
    fn default() -> Self {
        Self::new()
    }
}

impl RegionOverlayHost {
    pub fn new() -> Self {
        Self { hwnd: None }
    }

    pub fn is_reuse_enabled() -> bool {
        OverlayReuseGate::is_reuse_enabled(std::env::var("STOHS_REGION_REUSE").ok().as_deref())
    }

    /// Run an interactive region capture or screen color picker overlay on the current thread.
    pub fn run_capture(
        &mut self,
        options: &RegionCaptureOptions,
        mode: OverlayMode,
        uia: &UiaCacheManager,
    ) -> Win32Result<(OverlayCaptureOutput, OverlayMetrics)> {
        let total_start = Instant::now();
        let bounds = virtual_screen_bounds();
        if !bounds.is_valid() {
            return Err(Win32Error::CaptureFailed(
                "invalid virtual screen bounds".into(),
            ));
        }

        let cap_start = Instant::now();
        let frame = capture_screen_bgra(bounds)?;
        let capture_ms = cap_start.elapsed().as_secs_f64() * 1000.0;

        let monitors = enumerate_monitors();
        let active_mon = active_monitor_at_cursor();
        let cur = cursor_position();
        let reuse_enabled = Self::is_reuse_enabled();
        let gate = OverlayReuseGate {
            screen_bounds: bounds,
            scaling: active_mon.scale_factor(),
            idle_trim_secs: OverlayReuseGate::DEFAULT_IDLE_TRIM_SECS,
        };

        // Enumerate existing desktop windows before showing overlay so our own HWND isn't tracked.
        let windows = if options.detect_windows && matches!(mode, OverlayMode::RegionCapture { .. })
        {
            enumerate_windows(&[], options.detect_controls)
        } else {
            Vec::new()
        };

        ensure_overlay_class()?;
        let (hwnd, reused_window) = self.acquire_window(bounds, gate, reuse_enabled)?;

        // Prepare Direct2D bitmap for zero-copy virtual screen backdrop inside overlay.
        // SAFETY: Reads owned `OverlayWindowData` associated with `hwnd` on the GUI thread.
        let data_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut OverlayWindowData;
        if data_ptr.is_null() {
            return Err(Win32Error::Win32 {
                op: "RegionOverlay",
                detail: "missing overlay state".into(),
            });
        }

        let bg_bitmap = {
            // SAFETY: Single GUI thread owns `hwnd` and `data_ptr`.
            let data = unsafe { &*data_ptr };
            upload_bgra_bitmap(&data.d2d.rt, &frame)?
        };

        let (multi_region, quick_capture) = match mode {
            OverlayMode::RegionCapture {
                multi_region,
                quick_capture,
            } => (multi_region, quick_capture),
            OverlayMode::ColorPicker { .. } => (false, true),
        };

        let hit_engine = HitTestEngine::new(windows.clone());

        if options.detect_controls
            && let Some((top_hwnd, win_rect)) = top_window_entry_for_prewarm(&windows)
        {
            let raw_hwnd = hwnd.0 as isize;
            uia.prewarm(top_hwnd, win_rect, move |_w, _entries| {
                // SAFETY: Notifies overlay HWND on GUI thread that background UIA cache completed.
                unsafe {
                    let _ = PostMessageW(
                        Some(HWND(raw_hwnd as *mut _)),
                        WM_APP_UIA_READY,
                        WPARAM(0),
                        LPARAM(0),
                    );
                }
            });
        }

        let state = RegionInteractionState::new(bounds, quick_capture, multi_region);
        let initial_hover = if matches!(mode, OverlayMode::RegionCapture { .. }) {
            hit_engine
                .hit_test(cur, options.detect_controls, options.detect_controls)
                .map(|e| e.rect)
                .filter(|r| r.is_valid())
        } else {
            None
        };
        let mut hover_anim = HoverAnimation::new(200.0);
        hover_anim.set_target(initial_hover, 0.0, options.enable_animations);

        let mut mag_layout = MagnifierLayout::from_options(options);
        if let OverlayMode::ColorPicker { show_magnifier, .. } = mode {
            mag_layout.visible = show_magnifier;
        }

        let session = ActiveSession {
            mode,
            options: options.clone(),
            bounds,
            monitors,
            frame,
            bg_bitmap,
            state,
            hit_engine,
            hover_anim,
            mag_layout,
            cursor: cur,
            snap_to_controls: options.detect_controls,
            started_at: Instant::now(),
            last_dash_offset: 0.0,
            dashed_stroke: None,
            finished: false,
            outcome: None,
            picked_color: None,
            color_control_pressed: None,
        };

        {
            // SAFETY: Installs active capture session on GUI thread.
            let data = unsafe { &mut *data_ptr };
            data.session = Some(session);
            data.last_gate = Some(gate);
        }

        // SAFETY: Cancels any pending idle trim, shows topmost overlay over virtual desktop, and starts 60Hz tick.
        unsafe {
            let _ = KillTimer(Some(hwnd), TIMER_IDLE_TRIM_ID);
            let _ = SetWindowPos(
                hwnd,
                Some(windows::Win32::UI::WindowsAndMessaging::HWND_TOPMOST),
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                SWP_SHOWWINDOW | SWP_NOACTIVATE,
            );
            let _ = ShowWindow(hwnd, SW_SHOW);
            let _ = SetForegroundWindow(hwnd);
            let _ = InvalidateRect(Some(hwnd), None, false);
            let _ = SetTimer(Some(hwnd), TIMER_ANIM_ID, ANIM_INTERVAL_MS, None);
        }

        let overlay_ready_ms = total_start.elapsed().as_secs_f64() * 1000.0;

        // Pump modal overlay messages on this thread until completion or external close.
        let mut msg = MSG::default();
        loop {
            // Check finish status before waiting.
            // SAFETY: Single GUI thread inspects `hwnd` validity and owned `OverlayWindowData`.
            let is_done = unsafe {
                if !IsWindow(Some(hwnd)).as_bool() {
                    true
                } else {
                    let dp = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const OverlayWindowData;
                    dp.is_null() || (*dp).session.as_ref().is_none_or(|s| s.finished)
                }
            };
            if is_done {
                break;
            }

            // SAFETY: Pumps queued Win32 messages without busy waiting (`WaitMessage` when empty).
            unsafe {
                if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    let _ = DispatchMessageW(&msg);
                } else {
                    let _ = WaitMessage();
                }
            }
        }

        // Stop animation timer & capture outcome, immediately dropping heavy screen bitmaps/buffers!
        let mut completed_output = OverlayCaptureOutput::Cancelled;
        // SAFETY: Stops timer and releases frame buffer/bitmap immediately upon hide/finish.
        unsafe {
            if IsWindow(Some(hwnd)).as_bool() {
                let _ = KillTimer(Some(hwnd), TIMER_ANIM_ID);
                let _ = ReleaseCapture();
                let dp = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut OverlayWindowData;
                if !dp.is_null()
                    && let Some(session) = (*dp).session.take()
                {
                    completed_output = finalize_session_output(session);
                }
                if reuse_enabled {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                    let _ = SetTimer(
                        Some(hwnd),
                        TIMER_IDLE_TRIM_ID,
                        (OverlayReuseGate::DEFAULT_IDLE_TRIM_SECS * 1000) as u32,
                        None,
                    );
                } else {
                    let _ = DestroyWindow(hwnd);
                    self.hwnd = None;
                }
            } else {
                self.hwnd = None;
            }
        }

        let _ = uia; // used above when detect_controls is enabled
        Ok((
            completed_output,
            OverlayMetrics {
                reused_window,
                capture_ms,
                overlay_ready_ms,
            },
        ))
    }

    fn acquire_window(
        &mut self,
        bounds: ScreenRect,
        gate: OverlayReuseGate,
        reuse_enabled: bool,
    ) -> Win32Result<(HWND, bool)> {
        if reuse_enabled
            && let Some(hwnd) = self.hwnd
            // SAFETY: Verifies pooled HWND still exists.
            && unsafe { IsWindow(Some(hwnd)) }.as_bool()
        {
            // SAFETY: Reads previous reuse gate.
            let dp = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const OverlayWindowData;
            if !dp.is_null() {
                // SAFETY: Single GUI thread owns `dp` while pooled HWND is alive.
                let prev_gate = unsafe { (*dp).last_gate };
                if let Some(prev_gate) = prev_gate
                    && prev_gate.can_reuse_for(gate.screen_bounds, gate.scaling)
                {
                    return Ok((hwnd, true));
                }
            }
            // Bounds or DPI changed — rebuild cleanly.
            // SAFETY: Destroys stale pooled window.
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            self.hwnd = None;
        }

        let class_wide = to_wide(OVERLAY_CLASS);
        let title_wide = to_wide("Region capture");
        // SAFETY: Creates borderless topmost tool window covering physical virtual desktop.
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
                PCWSTR(class_wide.as_ptr()),
                PCWSTR(title_wide.as_ptr()),
                WS_POPUP,
                bounds.x,
                bounds.y,
                bounds.width,
                bounds.height,
                None,
                None,
                None,
                None,
            )
        }
        .map_err(|_| last_win32_error("CreateWindowExW(RegionOverlay)"))?;

        let d2d = match create_d2d_resources(hwnd, bounds.width as u32, bounds.height as u32) {
            Ok(res) => res,
            Err(e) => {
                // SAFETY: Cleans up failed overlay HWND before propagating error.
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                return Err(e);
            }
        };

        let data = Box::new(OverlayWindowData {
            d2d,
            session: None,
            last_gate: Some(gate),
        });
        // SAFETY: Attaches owned `OverlayWindowData` until `WM_NCDESTROY`.
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, Box::into_raw(data) as isize);
        }
        if reuse_enabled {
            self.hwnd = Some(hwnd);
        }
        Ok((hwnd, false))
    }
}

impl Drop for RegionOverlayHost {
    fn drop(&mut self) {
        if let Some(hwnd) = self.hwnd.take() {
            // SAFETY: Destroys pooled overlay window on host shutdown.
            unsafe {
                if IsWindow(Some(hwnd)).as_bool() {
                    let _ = DestroyWindow(hwnd);
                }
            }
        }
    }
}

fn finalize_session_output(session: ActiveSession) -> OverlayCaptureOutput {
    match session.mode {
        OverlayMode::ColorPicker { .. } => {
            match session.picked_color.zip(session.color_control_pressed) {
                Some(((point, rgb), control_pressed)) => OverlayCaptureOutput::ColorPicked {
                    rgb,
                    point,
                    control_pressed,
                },
                None => OverlayCaptureOutput::Cancelled,
            }
        }
        OverlayMode::RegionCapture { multi_region, .. } => match session.outcome {
            Some(RegionOutcome::Captured { regions }) if !regions.is_empty() => {
                if multi_region || regions.len() > 1 {
                    let mut images = Vec::with_capacity(regions.len());
                    for r in regions {
                        if let Ok(img) = session.frame.crop_rgba(r) {
                            images.push((r, img));
                        }
                    }
                    if images.is_empty() {
                        OverlayCaptureOutput::Cancelled
                    } else {
                        OverlayCaptureOutput::MultiRegionCaptured { images }
                    }
                } else if let Some(&bounds) = regions.first() {
                    match session.frame.crop_rgba(bounds) {
                        Ok(image) => OverlayCaptureOutput::RegionCaptured { image, bounds },
                        Err(_) => OverlayCaptureOutput::Cancelled,
                    }
                } else {
                    OverlayCaptureOutput::Cancelled
                }
            }
            _ => OverlayCaptureOutput::Cancelled,
        },
    }
}

fn top_window_entry_for_prewarm(windows: &[WindowRectEntry]) -> Option<(isize, ScreenRect)> {
    windows
        .iter()
        .find(|w| w.hwnd != 0 && w.rect.area() > 0)
        .map(|w| (w.hwnd, w.rect))
}

fn ensure_overlay_class() -> Win32Result<()> {
    let mut err: Option<Win32Error> = None;
    OVERLAY_CLASS_REG.get_or_init(|| {
        let class_wide = to_wide(OVERLAY_CLASS);
        // SAFETY: Current process HINSTANCE.
        let hmod = unsafe { GetModuleHandleW(None) }.unwrap_or_default();
        // SAFETY: System crosshair cursor for precision selection.
        let cursor = unsafe { LoadCursorW(None, IDC_CROSS) }.unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(overlay_wnd_proc),
            hInstance: HINSTANCE(hmod.0),
            hCursor: cursor,
            lpszClassName: PCWSTR(class_wide.as_ptr()),
            ..Default::default()
        };
        // SAFETY: Static class name stays valid during `RegisterClassW`.
        if unsafe { RegisterClassW(&wc) } == 0 {
            err = Some(last_win32_error("RegisterClassW(RegionOverlay)"));
        }
    });
    match err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

fn create_d2d_resources(hwnd: HWND, width: u32, height: u32) -> Win32Result<D2DResources> {
    let opts = D2D1_FACTORY_OPTIONS::default();
    // SAFETY: Single-threaded D2D1 factory bound to GUI thread.
    let factory: ID2D1Factory =
        unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, Some(&opts)) }.map_err(
            |e| Win32Error::Win32 {
                op: "D2D1CreateFactory",
                detail: e.message(),
            },
        )?;

    // SAFETY: Shared DirectWrite factory for badge text rendering.
    let dwrite: IDWriteFactory = unsafe { DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED) }
        .map_err(|e| Win32Error::Win32 {
            op: "DWriteCreateFactory",
            detail: e.message(),
        })?;

    let rt_props_hw = D2D1_RENDER_TARGET_PROPERTIES {
        r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
        usage: D2D1_RENDER_TARGET_USAGE_NONE,
        minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
    };
    let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
        hwnd,
        pixelSize: D2D_SIZE_U {
            width: width.max(1),
            height: height.max(1),
        },
        presentOptions: D2D1_PRESENT_OPTIONS_NONE,
    };

    // Prefer GPU default, automatically fall back to Direct2D software WARP on headless VMs.
    // SAFETY: Valid HWND render target creation on GUI thread.
    let rt = unsafe { factory.CreateHwndRenderTarget(&rt_props_hw, &hwnd_props) }
        .or_else(|_| {
            let mut sw = rt_props_hw;
            sw.r#type = D2D1_RENDER_TARGET_TYPE_SOFTWARE;
            // SAFETY: Software Direct2D fallback for VMs without hardware D2D support.
            unsafe { factory.CreateHwndRenderTarget(&sw, &hwnd_props) }
        })
        .map_err(|e| Win32Error::Win32 {
            op: "CreateHwndRenderTarget",
            detail: e.message(),
        })?;

    // SAFETY: Matches physical screen pixels 1:1 regardless of host DPI quirks.
    unsafe {
        rt.SetDpi(96.0, 96.0);
        rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
    }

    let segoe = to_wide("Segoe UI");
    let consolas = to_wide("Consolas");
    let locale = to_wide("en-us");
    // SAFETY: DirectWrite text formats created once per pooled overlay window.
    let text_format = unsafe {
        dwrite.CreateTextFormat(
            PCWSTR(segoe.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_SEMI_BOLD,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            12.0,
            PCWSTR(locale.as_ptr()),
        )
    }
    .map_err(|e| Win32Error::Win32 {
        op: "CreateTextFormat",
        detail: e.message(),
    })?;
    // SAFETY: Consoles monospace font for crisp RGB/coordinate magnifier labels.
    let mono_format = unsafe {
        dwrite.CreateTextFormat(
            PCWSTR(consolas.as_ptr()),
            None,
            DWRITE_FONT_WEIGHT_REGULAR,
            DWRITE_FONT_STYLE_NORMAL,
            DWRITE_FONT_STRETCH_NORMAL,
            11.0,
            PCWSTR(locale.as_ptr()),
        )
    }
    .map_err(|e| Win32Error::Win32 {
        op: "CreateTextFormat(Consolas)",
        detail: e.message(),
    })?;

    // SAFETY: Reusable D2D layer for clipping circular magnifier cleanly.
    let layer = unsafe { rt.CreateLayer(None) }.map_err(|e| Win32Error::Win32 {
        op: "CreateLayer",
        detail: e.message(),
    })?;

    let dim_brush = make_brush(&rt, 0.0, 0.0, 0.0, 0.20)?;
    let black_brush = make_brush(&rt, 0.0, 0.0, 0.0, 1.0)?;
    let white_brush = make_brush(&rt, 1.0, 1.0, 1.0, 1.0)?;
    let badge_bg_brush = make_brush(&rt, 0.08, 0.09, 0.11, 0.88)?;
    let crosshair_brush = make_brush(&rt, 1.0, 1.0, 1.0, 0.65)?;
    let mag_grid_brush = make_brush(&rt, 0.35, 0.35, 0.35, 0.45)?;
    // Exact ShareX v21 color: rgba(173, 216, 230, 125/255)
    let mag_cross_brush = make_brush(
        &rt,
        173.0 / 255.0,
        216.0 / 255.0,
        230.0 / 255.0,
        125.0 / 255.0,
    )?;

    Ok(D2DResources {
        factory,
        _dwrite: dwrite,
        rt,
        text_format,
        mono_format,
        layer,
        dim_brush,
        black_brush,
        white_brush,
        badge_bg_brush,
        crosshair_brush,
        mag_grid_brush,
        mag_cross_brush,
    })
}

fn make_brush(
    rt: &ID2D1HwndRenderTarget,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
) -> Win32Result<ID2D1SolidColorBrush> {
    let c = D2D1_COLOR_F { r, g, b, a };
    // SAFETY: Valid D2D render target and color struct.
    unsafe { rt.CreateSolidColorBrush(&c, None) }.map_err(|e| Win32Error::Win32 {
        op: "CreateSolidColorBrush",
        detail: e.message(),
    })
}

fn upload_bgra_bitmap(rt: &ID2D1HwndRenderTarget, frame: &BgraFrame) -> Win32Result<ID2D1Bitmap> {
    let props = D2D1_BITMAP_PROPERTIES {
        pixelFormat: D2D1_PIXEL_FORMAT {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            alphaMode: D2D1_ALPHA_MODE_IGNORE,
        },
        dpiX: 96.0,
        dpiY: 96.0,
    };
    let pitch = frame.width * 4;
    // SAFETY: `frame.bgra` is valid contiguous top-down BGRA pixel data matching `pitch * height`.
    unsafe {
        rt.CreateBitmap(
            D2D_SIZE_U {
                width: frame.width,
                height: frame.height,
            },
            Some(frame.bgra.as_ptr().cast()),
            pitch,
            &props,
        )
    }
    .map_err(|e| Win32Error::Win32 {
        op: "ID2D1RenderTarget::CreateBitmap",
        detail: e.message(),
    })
}

unsafe extern "system" fn overlay_wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: Reads `OverlayWindowData` attached to `hwnd`.
    let data_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut OverlayWindowData;

    match msg {
        WM_PAINT => {
            if !data_ptr.is_null() {
                // SAFETY: Single GUI thread owns `data_ptr`.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    paint_overlay(&data.d2d, session);
                }
            }
            // SAFETY: Validates full client rect so WM_PAINT doesn't loop.
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ValidateRect(Some(hwnd), None);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if wparam.0 == TIMER_IDLE_TRIM_ID {
                // SAFETY: Idle trim after 60 seconds unused — release pooled overlay HWND.
                unsafe {
                    let _ = KillTimer(Some(hwnd), TIMER_IDLE_TRIM_ID);
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            if wparam.0 == TIMER_ANIM_ID {
                // SAFETY: Invalidates overlay at 60Hz for smooth marching ants + 200ms hover morph.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_APP_UIA_READY => {
            if !data_ptr.is_null() {
                // SAFETY: Re-evaluates hover target once background UIA tree finishes.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    refresh_hover(session);
                }
                // SAFETY: Repaints immediately with newly snappable control bounds.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            if !data_ptr.is_null() {
                // SAFETY: Handles live pointer tracking, drag updates, Ctrl move, Shift square.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    let pt = client_lparam_to_screen(session.bounds, lparam);
                    session.cursor = pt;
                    let (ctrl, shift) = modifier_keys_held();
                    session.state.on_pointer_move(pt, ctrl, shift);
                    if !session.state.is_dragging() && session.state.active_selection.is_none() {
                        refresh_hover(session);
                    }
                }
                // SAFETY: Redraws immediately on pointer motion for low-latency feedback.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONDOWN => {
            if !data_ptr.is_null() {
                // SAFETY: Captures mouse so drag outside window edges stays smooth.
                unsafe {
                    let _ = SetCapture(hwnd);
                }
                // SAFETY: Reads active session cleanly on GUI thread.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    let pt = client_lparam_to_screen(session.bounds, lparam);
                    session.cursor = pt;
                    if matches!(session.mode, OverlayMode::ColorPicker { .. }) {
                        session.picked_color = session.frame.pixel_rgb(pt).map(|rgb| (pt, rgb));
                        return LRESULT(0);
                    }
                    let hovered = session.state.hover_rect;
                    session.state.on_pointer_down(pt, hovered);
                }
                // SAFETY: Repaints immediately.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            // SAFETY: Always release mouse capture on button up.
            unsafe {
                let _ = ReleaseCapture();
            }
            if !data_ptr.is_null() {
                // SAFETY: Completes drag or click-to-capture hovered window.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    if matches!(session.mode, OverlayMode::ColorPicker { .. }) {
                        if session.picked_color.is_some() {
                            session.color_control_pressed = Some(wparam.0 & 0x0008 != 0); // MK_CONTROL
                            session.finished = true;
                        }
                        return LRESULT(0);
                    }
                    let pt = client_lparam_to_screen(session.bounds, lparam);
                    session.cursor = pt;
                    if let Some(outcome) = session.state.on_pointer_up(pt) {
                        session.outcome = Some(outcome);
                        session.finished = true;
                    }
                }
                // SAFETY: Repaints if multi-region or post-drag refinement continues.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_RBUTTONUP => {
            if !data_ptr.is_null() {
                // SAFETY: Right-click clears active selection first, then cancels overlay.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    if matches!(session.mode, OverlayMode::ColorPicker { .. }) {
                        session.finished = true;
                    } else if let Some(outcome) = session.state.on_right_click() {
                        session.outcome = Some(outcome);
                        session.finished = true;
                    }
                }
                // SAFETY: Repaints updated state.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            if !data_ptr.is_null() {
                // SAFETY: Adjusts magnifier zoom/count (`MagnifierLayout::on_mouse_wheel`).
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    let delta = ((wparam.0 >> 16) as u16) as i16;
                    session.mag_layout.on_mouse_wheel(i32::from(delta));
                }
                // SAFETY: Redraws magnifier immediately.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_KEYDOWN => {
            if !data_ptr.is_null() {
                // SAFETY: Handles Escape, Enter, Space, Tab, `~`, and arrow nudging.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    handle_keydown(session, wparam.0 as u16);
                }
                // SAFETY: Repaints keyboard nudging or visual toggles.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_NCDESTROY => {
            if !data_ptr.is_null() {
                // SAFETY: Reclaims owned `OverlayWindowData` once during final destruction.
                unsafe {
                    SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                    drop(Box::from_raw(data_ptr));
                }
            }
            // SAFETY: Default window destruction continuation.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        // SAFETY: Standard Win32 default handler.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn handle_keydown(session: &mut ActiveSession, vk: u16) {
    let (_, shift) = modifier_keys_held();
    // SAFETY: Async Alt modifier key query.
    let alt = (unsafe { GetAsyncKeyState(VK_MENU.0 as i32) } & (0x8000u16 as i16)) != 0;
    let step = if shift { 10 } else { 1 };

    if vk == VK_ESCAPE.0 {
        session.outcome = Some(session.state.on_escape());
        session.finished = true;
    } else if vk == VK_RETURN.0 {
        if let Some(outcome) = session.state.on_enter() {
            session.outcome = Some(outcome);
            session.finished = true;
        } else if let Some(h) = session.state.hover_rect
            && h.is_valid()
        {
            session.outcome = Some(RegionOutcome::Captured { regions: vec![h] });
            session.finished = true;
        }
    } else if vk == VK_SPACE.0 && matches!(session.mode, OverlayMode::RegionCapture { .. }) {
        // Space confirms full virtual desktop capture cleanly.
        session.outcome = Some(RegionOutcome::Captured {
            regions: vec![session.bounds],
        });
        session.finished = true;
    } else if vk == VK_OEM_3.0 {
        session.mag_layout.visible = !session.mag_layout.visible;
    } else if vk == VK_TAB.0 && session.options.detect_controls {
        session.snap_to_controls = !session.snap_to_controls;
        refresh_hover(session);
    } else if matches!(vk, x if x == VK_LEFT.0 || x == VK_RIGHT.0 || x == VK_UP.0 || x == VK_DOWN.0)
    {
        let (dx, dy) = match vk {
            x if x == VK_LEFT.0 => (-step, 0),
            x if x == VK_RIGHT.0 => (step, 0),
            x if x == VK_UP.0 => (0, -step),
            _ => (0, step),
        };
        if let Some(sel) = &mut session.state.active_selection {
            if alt {
                sel.width = (sel.width + dx).max(RegionInteractionState::MIN_SIZE);
                sel.height = (sel.height + dy).max(RegionInteractionState::MIN_SIZE);
            } else {
                sel.x = (sel.x + dx).clamp(session.bounds.x, session.bounds.right() - sel.width);
                sel.y = (sel.y + dy).clamp(session.bounds.y, session.bounds.bottom() - sel.height);
            }
        } else {
            // Nudge cursor for pixel-accurate placement.
            session.cursor.x =
                (session.cursor.x + dx).clamp(session.bounds.x, session.bounds.right() - 1);
            session.cursor.y =
                (session.cursor.y + dy).clamp(session.bounds.y, session.bounds.bottom() - 1);
            let mut cur = POINT {
                x: session.cursor.x,
                y: session.cursor.y,
            };
            // SAFETY: Updates physical cursor position matching keyboard nudge.
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::SetCursorPos(cur.x, cur.y);
            }
            let _ = &mut cur;
            refresh_hover(session);
        }
    }
}

fn refresh_hover(session: &mut ActiveSession) {
    if !matches!(session.mode, OverlayMode::RegionCapture { .. }) || !session.options.detect_windows
    {
        session.state.hover_rect = None;
        return;
    }
    let rect = session
        .hit_engine
        .hit_test(
            session.cursor,
            session.snap_to_controls,
            session.options.detect_controls,
        )
        .map(|e| e.rect)
        .filter(|r| r.is_valid());
    let now_ms = session.started_at.elapsed().as_secs_f64() * 1000.0;
    session.state.hover_rect = rect;
    session
        .hover_anim
        .set_target(rect, now_ms, session.options.enable_animations);
}

fn paint_overlay(d2d: &D2DResources, session: &mut ActiveSession) {
    let elapsed = session.started_at.elapsed().as_secs_f64();
    let dash_offset = marching_ants_dash_offset(elapsed, session.options.enable_animations);
    if session.dashed_stroke.is_none() || (dash_offset - session.last_dash_offset).abs() > 0.25 {
        let stroke_props = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_FLAT,
            endCap: D2D1_CAP_STYLE_FLAT,
            dashCap: D2D1_CAP_STYLE_FLAT,
            lineJoin: D2D1_LINE_JOIN_MITER,
            miterLimit: 10.0,
            dashStyle: D2D1_DASH_STYLE_CUSTOM,
            dashOffset: dash_offset,
        };
        // SAFETY: Creates custom `[5.0, 5.0]` dash stroke style matching ShareX v21.
        session.dashed_stroke = unsafe {
            d2d.factory
                .CreateStrokeStyle(&stroke_props, Some(&[5.0, 5.0]))
        }
        .ok();
        session.last_dash_offset = dash_offset;
    }

    let ox = session.bounds.x as f32;
    let oy = session.bounds.y as f32;
    let vw = session.bounds.width as f32;
    let vh = session.bounds.height as f32;

    // Determine primary cutout hole (active selection > confirmed regions > animated hover).
    let now_ms = elapsed * 1000.0;
    let animated_hover = session.hover_anim.sample(now_ms);
    let primary_hole = session
        .state
        .active_selection
        .map(|r| {
            [
                r.x as f32 - ox,
                r.y as f32 - oy,
                r.right() as f32 - ox,
                r.bottom() as f32 - oy,
            ]
        })
        .or_else(|| {
            session.state.regions.last().map(|r| {
                [
                    r.x as f32 - ox,
                    r.y as f32 - oy,
                    r.right() as f32 - ox,
                    r.bottom() as f32 - oy,
                ]
            })
        })
        .or_else(|| {
            animated_hover.map(|r| {
                [
                    r.x as f32 - ox,
                    r.y as f32 - oy,
                    r.right() as f32 - ox,
                    r.bottom() as f32 - oy,
                ]
            })
        });

    // SAFETY: Standard Direct2D BeginDraw -> render primitives -> EndDraw sequence on GUI thread.
    unsafe {
        d2d.rt.BeginDraw();

        // 1. Frozen desktop background (1:1 physical pixel blit).
        let dest_full = D2D_RECT_F {
            left: 0.0,
            top: 0.0,
            right: vw,
            bottom: vh,
        };
        d2d.rt.DrawBitmap(
            &session.bg_bitmap,
            Some(&dest_full),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            None,
        );

        // 2. 20% dim overlay around the active hole (4 zero-allocation strips).
        if !matches!(session.mode, OverlayMode::ColorPicker { .. }) {
            if let Some([hl, ht, hr, hb]) = primary_hole {
                let top_strip = D2D_RECT_F {
                    left: 0.0,
                    top: 0.0,
                    right: vw,
                    bottom: ht.max(0.0),
                };
                let bot_strip = D2D_RECT_F {
                    left: 0.0,
                    top: hb.min(vh),
                    right: vw,
                    bottom: vh,
                };
                let left_strip = D2D_RECT_F {
                    left: 0.0,
                    top: ht,
                    right: hl.max(0.0),
                    bottom: hb,
                };
                let right_strip = D2D_RECT_F {
                    left: hr.min(vw),
                    top: ht,
                    right: vw,
                    bottom: hb,
                };
                d2d.rt.FillRectangle(&top_strip, &d2d.dim_brush);
                d2d.rt.FillRectangle(&bot_strip, &d2d.dim_brush);
                d2d.rt.FillRectangle(&left_strip, &d2d.dim_brush);
                d2d.rt.FillRectangle(&right_strip, &d2d.dim_brush);
            } else {
                d2d.rt.FillRectangle(&dest_full, &d2d.dim_brush);
            }
        }

        // 3. Confirmed multi-regions + active selection/hover marching ants border.
        for r in &session.state.regions {
            draw_marching_rect(
                &d2d.rt,
                &d2d.black_brush,
                &d2d.white_brush,
                session.dashed_stroke.as_ref(),
                D2D_RECT_F {
                    left: r.x as f32 - ox + 0.5,
                    top: r.y as f32 - oy + 0.5,
                    right: r.right() as f32 - ox - 0.5,
                    bottom: r.bottom() as f32 - oy - 0.5,
                },
            );
        }
        if let Some([hl, ht, hr, hb]) = primary_hole {
            draw_marching_rect(
                &d2d.rt,
                &d2d.black_brush,
                &d2d.white_brush,
                session.dashed_stroke.as_ref(),
                D2D_RECT_F {
                    left: hl + 0.5,
                    top: ht + 0.5,
                    right: hr - 0.5,
                    bottom: hb - 0.5,
                },
            );
        }

        // 4. Optional full-screen crosshair lines intersecting cursor.
        if session.options.show_screen_crosshair {
            let cx = session.cursor.x as f32 - ox + 0.5;
            let cy = session.cursor.y as f32 - oy + 0.5;
            d2d.rt.DrawLine(
                Vector2 { X: cx, Y: 0.0 },
                Vector2 { X: cx, Y: vh },
                &d2d.crosshair_brush,
                1.0,
                None,
            );
            d2d.rt.DrawLine(
                Vector2 { X: 0.0, Y: cy },
                Vector2 { X: vw, Y: cy },
                &d2d.crosshair_brush,
                1.0,
                None,
            );
        }

        // 5. Area coordinate badge above/inside active selection.
        if session.options.show_info
            && let Some(sel) = session.state.active_selection
        {
            let label = MagnifierLayout::format_area_label(
                sel,
                ScreenPoint::new(session.bounds.x, session.bounds.y),
            );
            let label_w = (label.len() as f32 * 7.8 + 16.0).ceil() as i32;
            let label_h = 24;
            let pos = MagnifierLayout::place_area_label(sel, label_w, label_h, session.bounds);
            let badge = D2D_RECT_F {
                left: (pos.x - session.bounds.x) as f32,
                top: (pos.y - session.bounds.y) as f32,
                right: (pos.x - session.bounds.x + label_w) as f32,
                bottom: (pos.y - session.bounds.y + label_h) as f32,
            };
            d2d.rt.FillRectangle(&badge, &d2d.badge_bg_brush);
            d2d.rt.DrawRectangle(&badge, &d2d.white_brush, 1.0, None);
            let text_rc = D2D_RECT_F {
                left: badge.left + 8.0,
                top: badge.top + 3.0,
                right: badge.right - 4.0,
                bottom: badge.bottom - 2.0,
            };
            let wide: Vec<u16> = label.encode_utf16().collect();
            d2d.rt.DrawText(
                &wide,
                &d2d.text_format,
                &text_rc,
                &d2d.white_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }

        // 6. ShareX v21 Magnifier (15x15 pixels zoomed around cursor + rgba(173,216,230,125) crosshair).
        if session.mag_layout.visible || matches!(session.mode, OverlayMode::ColorPicker { .. }) {
            draw_magnifier(d2d, session);
        }

        let _ = d2d.rt.EndDraw(None, None);
    }
    let _ = (D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_LINE_JOIN_MITER);
}

fn draw_marching_rect(
    rt: &ID2D1HwndRenderTarget,
    black: &ID2D1SolidColorBrush,
    white: &ID2D1SolidColorBrush,
    dashed: Option<&ID2D1StrokeStyle>,
    rect: D2D_RECT_F,
) {
    if rect.right <= rect.left || rect.bottom <= rect.top {
        return;
    }
    // SAFETY: Caller has active `BeginDraw()` frame open.
    unsafe {
        rt.DrawRectangle(&rect, black, 1.0, None);
        if let Some(style) = dashed {
            rt.DrawRectangle(&rect, white, 1.0, style);
        }
    }
}

fn draw_magnifier(d2d: &D2DResources, session: &ActiveSession) {
    let active_mon = session
        .monitors
        .iter()
        .find(|m| m.bounds.contains_point(session.cursor))
        .map(|m| m.bounds)
        .unwrap_or(session.bounds);

    let mag_dim = session.mag_layout.box_size();
    let info_size = match &session.mode {
        OverlayMode::ColorPicker { info_text, .. } if info_text.is_empty() => None,
        OverlayMode::ColorPicker { .. } => Some((mag_dim.max(180), 42)),
        _ => session.options.show_info.then_some((mag_dim.max(180), 42)),
    };

    let (mag_rect, info_rect) = session
        .mag_layout
        .place(session.cursor, active_mon, info_size);

    if session.mag_layout.visible {
        draw_magnifier_pixels(d2d, session, mag_rect);
    }

    let ox = session.bounds.x as f32;
    let oy = session.bounds.y as f32;
    if let Some(mut irc) = info_rect {
        if !session.mag_layout.visible {
            irc.y = mag_rect.y.clamp(
                active_mon.y,
                active_mon
                    .bottom()
                    .saturating_sub(irc.height)
                    .max(active_mon.y),
            );
        }
        // SAFETY: Caller has active `BeginDraw()` frame open.
        unsafe {
            let box_rc = D2D_RECT_F {
                left: irc.x as f32 - ox,
                top: irc.y as f32 - oy,
                right: irc.right() as f32 - ox,
                bottom: irc.bottom() as f32 - oy,
            };
            d2d.rt.FillRectangle(&box_rc, &d2d.badge_bg_brush);
            d2d.rt.DrawRectangle(&box_rc, &d2d.white_brush, 1.0, None);

            let [r, g, b] = session.frame.pixel_rgb(session.cursor).unwrap_or([0, 0, 0]);
            let txt = if let OverlayMode::ColorPicker { info_text, .. } = &session.mode {
                format_pixel_info(info_text, [r, g, b], session.cursor.x, session.cursor.y)
            } else {
                format!(
                    "X: {} Y: {}\nRGB: {}, {}, {} (#{:02X}{:02X}{:02X})",
                    session.cursor.x - session.bounds.x,
                    session.cursor.y - session.bounds.y,
                    r,
                    g,
                    b,
                    r,
                    g,
                    b
                )
            };
            let wide: Vec<u16> = txt.encode_utf16().collect();
            let pad_rc = D2D_RECT_F {
                left: box_rc.left + 8.0,
                top: box_rc.top + 5.0,
                right: box_rc.right - 6.0,
                bottom: box_rc.bottom - 4.0,
            };
            d2d.rt.DrawText(
                &wide,
                &d2d.mono_format,
                &pad_rc,
                &d2d.white_brush,
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
}

fn draw_magnifier_pixels(d2d: &D2DResources, session: &ActiveSession, mag_rect: ScreenRect) {
    let cell_count = session.mag_layout.pixel_count;
    let zoom_px = session.mag_layout.pixel_size;
    let mag_dim = mag_rect.width;
    let ox = session.bounds.x as f32;
    let oy = session.bounds.y as f32;
    let ml = mag_rect.x as f32 - ox;
    let mt = mag_rect.y as f32 - oy;
    let mr = mag_rect.right() as f32 - ox;
    let mb = mag_rect.bottom() as f32 - oy;
    let d_rect = D2D_RECT_F {
        left: ml,
        top: mt,
        right: mr,
        bottom: mb,
    };

    let half = cell_count / 2;
    let src_l = (session.cursor.x - session.bounds.x - half) as f32;
    let src_t = (session.cursor.y - session.bounds.y - half) as f32;
    let src_rect = D2D_RECT_F {
        left: src_l,
        top: src_t,
        right: src_l + cell_count as f32,
        bottom: src_t + cell_count as f32,
    };

    let circular = !session.mag_layout.square;
    // SAFETY: Caller has active `BeginDraw()` frame open.
    unsafe {
        d2d.rt.FillRectangle(&d_rect, &d2d.black_brush);

        let pushed_layer = if circular {
            let cx = (ml + mr) * 0.5;
            let cy = (mt + mb) * 0.5;
            let rad = (mag_dim as f32) * 0.5;
            let ellipse = D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: rad,
                radiusY: rad,
            };
            if let Ok(geo) = d2d.factory.CreateEllipseGeometry(&ellipse) {
                let params = D2D1_LAYER_PARAMETERS {
                    contentBounds: d_rect,
                    geometricMask: ManuallyDrop::new(Some(geo.into())),
                    maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
                    maskTransform: Matrix3x2::identity(),
                    opacity: 1.0,
                    opacityBrush: ManuallyDrop::new(None),
                    layerOptions: D2D1_LAYER_OPTIONS_NONE,
                };
                d2d.rt.PushLayer(&params, &d2d.layer);
                // Drop cloned geometry cleanly by reclaiming ManuallyDrop.
                let mut g = params.geometricMask;
                ManuallyDrop::drop(&mut g);
                true
            } else {
                false
            }
        } else {
            false
        };

        d2d.rt.DrawBitmap(
            &session.bg_bitmap,
            Some(&d_rect),
            1.0,
            D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR,
            Some(&src_rect),
        );

        // Pixel grid inside magnifier.
        for i in 1..cell_count {
            let gx = ml + (i * zoom_px) as f32 + 0.5;
            let gy = mt + (i * zoom_px) as f32 + 0.5;
            d2d.rt.DrawLine(
                Vector2 { X: gx, Y: mt },
                Vector2 { X: gx, Y: mb },
                &d2d.mag_grid_brush,
                1.0,
                None,
            );
            d2d.rt.DrawLine(
                Vector2 { X: ml, Y: gy },
                Vector2 { X: mr, Y: gy },
                &d2d.mag_grid_brush,
                1.0,
                None,
            );
        }

        // Highlighted center cell + translucent light-blue crosshair (`rgba(173,216,230,125)`).
        let center_x = ml + (half * zoom_px) as f32;
        let center_y = mt + (half * zoom_px) as f32;
        let zw = zoom_px as f32;
        let h_band = D2D_RECT_F {
            left: ml,
            top: center_y,
            right: mr,
            bottom: center_y + zw,
        };
        let v_band = D2D_RECT_F {
            left: center_x,
            top: mt,
            right: center_x + zw,
            bottom: mb,
        };
        d2d.rt.FillRectangle(&h_band, &d2d.mag_cross_brush);
        d2d.rt.FillRectangle(&v_band, &d2d.mag_cross_brush);

        let center_box = D2D_RECT_F {
            left: center_x + 0.5,
            top: center_y + 0.5,
            right: center_x + zw - 0.5,
            bottom: center_y + zw - 0.5,
        };
        d2d.rt
            .DrawRectangle(&center_box, &d2d.black_brush, 1.0, None);

        if pushed_layer {
            d2d.rt.PopLayer();
            let cx = (ml + mr) * 0.5;
            let cy = (mt + mb) * 0.5;
            let rad = (mag_dim as f32) * 0.5;
            let border = D2D1_ELLIPSE {
                point: Vector2 { X: cx, Y: cy },
                radiusX: rad - 0.5,
                radiusY: rad - 0.5,
            };
            d2d.rt.DrawEllipse(&border, &d2d.white_brush, 1.5, None);
        } else {
            d2d.rt.DrawRectangle(&d_rect, &d2d.white_brush, 1.5, None);
        }
    }
}

fn client_lparam_to_screen(bounds: ScreenRect, lparam: LPARAM) -> ScreenPoint {
    let lx = ((lparam.0 & 0xFFFF) as u16) as i16 as i32;
    let ly = (((lparam.0 >> 16) & 0xFFFF) as u16) as i16 as i32;
    ScreenPoint::new(bounds.x + lx, bounds.y + ly)
}

fn modifier_keys_held() -> (bool, bool) {
    // SAFETY: Async modifier state read.
    unsafe {
        let ctrl = (GetAsyncKeyState(VK_CONTROL.0 as i32) & (0x8000u16 as i16)) != 0;
        let shift = (GetAsyncKeyState(VK_SHIFT.0 as i32) & (0x8000u16 as i16)) != 0;
        (ctrl, shift)
    }
}
