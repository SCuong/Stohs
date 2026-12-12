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

use stohs_core::config::{RegionCaptureOptions, SupportedLanguage};
use stohs_core::image_io::RgbaImage;
use stohs_core::name_parser::format_pixel_info;
use stohs_editor::model::{AnnotationKind, ColorRgba, Point2f, Rect2f};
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
    D2D1_RENDER_TARGET_USAGE_NONE, D2D1_ROUNDED_RECT, D2D1_STROKE_STYLE_PROPERTIES,
    D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE, D2D1CreateFactory, ID2D1Bitmap, ID2D1Factory,
    ID2D1Geometry, ID2D1HwndRenderTarget, ID2D1Layer, ID2D1SolidColorBrush, ID2D1StrokeStyle,
};
use windows::Win32::Graphics::DirectWrite::{
    DWRITE_FACTORY_TYPE_SHARED, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL,
    DWRITE_FONT_WEIGHT_REGULAR, DWRITE_FONT_WEIGHT_SEMI_BOLD, DWRITE_MEASURING_MODE_NATURAL,
    DWRITE_PARAGRAPH_ALIGNMENT_CENTER, DWRITE_TEXT_ALIGNMENT_CENTER, DWRITE_WORD_WRAPPING_NO_WRAP,
    DWriteCreateFactory, IDWriteFactory, IDWriteTextFormat,
};
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::InvalidateRect;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, GetCapture, ReleaseCapture, SetCapture, VK_CONTROL, VK_DOWN, VK_ESCAPE,
    VK_LEFT, VK_OEM_3, VK_RETURN, VK_RIGHT, VK_SHIFT, VK_SPACE, VK_TAB, VK_UP,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA,
    GetWindowLongPtrW, IDC_ARROW, IDC_CROSS, IsWindow, KF_ALTDOWN, KillTimer, LoadCursorW, MSG,
    PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW, SW_HIDE, SW_SHOW, SWP_NOACTIVATE,
    SWP_SHOWWINDOW, SetCursor, SetForegroundWindow, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, TranslateMessage, WM_APP, WM_CAPTURECHANGED, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCDESTROY, WM_PAINT, WM_RBUTTONUP, WM_SETCURSOR,
    WM_SYSKEYDOWN, WM_TIMER, WNDCLASSW, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, WaitMessage,
};
use windows::core::PCWSTR;
use windows_numerics::{Matrix3x2, Vector2};

use crate::capture::{BgraFrame, capture_screen_bgra, enumerate_windows};
use crate::dpi::{
    active_monitor_at_cursor, cursor_position, enumerate_monitors, virtual_screen_bounds,
};
use crate::overlay_markup::{
    Action as MarkupAction, COLORS as MARKUP_COLORS, Markup, Tool as MarkupTool,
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
        annotation_language: Option<SupportedLanguage>,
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
    crosshair_brush: ID2D1SolidColorBrush,
    mag_grid_brush: ID2D1SolidColorBrush,
    mag_cross_brush: ID2D1SolidColorBrush,
    color_sample_brush: ID2D1SolidColorBrush,
    markup_palette: [ID2D1SolidColorBrush; MARKUP_COLORS.len()],
    toolbar_label: IDWriteTextFormat,
    toolbar_icon: IDWriteTextFormat,
    toolbar_key: IDWriteTextFormat,
    toolbar_bg: ID2D1SolidColorBrush,
    toolbar_hover: ID2D1SolidColorBrush,
    toolbar_border: ID2D1SolidColorBrush,
    toolbar_accent: ID2D1SolidColorBrush,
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
    markup: Option<Markup>,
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
                ..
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

        let markup = if let OverlayMode::RegionCapture {
            annotation_language: Some(language),
            ..
        } = mode
        {
            monitors
                .iter()
                .copied()
                .find(|monitor| monitor.bounds.contains_point(cur))
                .or_else(|| monitors.first().copied())
                .map(|monitor| {
                    Markup::new(
                        ScreenPoint::new(bounds.x, bounds.y),
                        monitor,
                        quick_capture,
                        language,
                        &options.drawing_shortcuts,
                    )
                })
        } else {
            None
        };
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
            markup,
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
                    // The capture stays modal if another Stohs window regains keyboard focus.
                    if msg.hwnd != hwnd
                        && (msg.message == WM_KEYDOWN
                            || (msg.message == WM_SYSKEYDOWN
                                && arrow_offset(msg.wParam.0 as u16).is_some()))
                    {
                        msg.hwnd = hwnd;
                    }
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
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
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
    let capture = |bounds| {
        let image = session.frame.crop_rgba(bounds).ok()?;
        if let Some(markup) = &session.markup {
            match markup.flatten(image, bounds) {
                Ok(image) => Some(image),
                Err(error) => {
                    tracing::warn!(%error, "Could not render region annotations");
                    None
                }
            }
        } else {
            Some(image)
        }
    };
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
                        if let Some(img) = capture(r) {
                            images.push((r, img));
                        }
                    }
                    if images.is_empty() {
                        OverlayCaptureOutput::Cancelled
                    } else {
                        OverlayCaptureOutput::MultiRegionCaptured { images }
                    }
                } else if let Some(&bounds) = regions.first() {
                    match capture(bounds) {
                        Some(image) => OverlayCaptureOutput::RegionCaptured { image, bounds },
                        None => OverlayCaptureOutput::Cancelled,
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

    let toolbar_format = |family: &str, size: f32| {
        let family = to_wide(family);
        // SAFETY: DirectWrite copies the null-terminated family and locale names.
        unsafe {
            let format = dwrite.CreateTextFormat(
                PCWSTR(family.as_ptr()),
                None,
                DWRITE_FONT_WEIGHT_REGULAR,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                size,
                PCWSTR(locale.as_ptr()),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            Ok::<_, windows::core::Error>(format)
        }
    };
    let toolbar_format_error = |err: windows::core::Error| Win32Error::Win32 {
        op: "CreateTextFormat (region toolbar)",
        detail: err.message(),
    };
    let toolbar_label = toolbar_format("Segoe UI", 14.0).map_err(toolbar_format_error)?;
    let toolbar_icon = toolbar_format("Segoe MDL2 Assets", 17.0).map_err(toolbar_format_error)?;
    let toolbar_key = toolbar_format("Segoe UI", 11.0).map_err(toolbar_format_error)?;

    // SAFETY: Reusable D2D layer for clipping circular magnifier cleanly.
    let layer = unsafe { rt.CreateLayer(None) }.map_err(|e| Win32Error::Win32 {
        op: "CreateLayer",
        detail: e.message(),
    })?;

    let dim_brush = make_brush(&rt, 0.0, 0.0, 0.0, 0.20)?;
    let black_brush = make_brush(&rt, 0.0, 0.0, 0.0, 1.0)?;
    let white_brush = make_brush(&rt, 1.0, 1.0, 1.0, 1.0)?;
    let [red, yellow, blue, white, black] = MARKUP_COLORS.map(|(_, c)| {
        make_brush(
            &rt,
            f32::from(c.r) / 255.0,
            f32::from(c.g) / 255.0,
            f32::from(c.b) / 255.0,
            1.0,
        )
    });
    let markup_palette = [red?, yellow?, blue?, white?, black?];
    // Use Stohs's existing dark card, hover, border and high-contrast button colours.
    let toolbar_bg = make_brush(&rt, 37.0 / 255.0, 37.0 / 255.0, 42.0 / 255.0, 1.0)?;
    let toolbar_hover = make_brush(&rt, 47.0 / 255.0, 47.0 / 255.0, 54.0 / 255.0, 1.0)?;
    let toolbar_border = make_brush(&rt, 56.0 / 255.0, 56.0 / 255.0, 64.0 / 255.0, 1.0)?;
    let toolbar_accent = make_brush(&rt, 0.0, 103.0 / 255.0, 192.0 / 255.0, 1.0)?;
    let crosshair_brush = make_brush(&rt, 1.0, 1.0, 1.0, 0.65)?;
    let mag_grid_brush = make_brush(&rt, 0.35, 0.35, 0.35, 0.45)?;
    let color_sample_brush = make_brush(&rt, 0.0, 0.0, 0.0, 1.0)?;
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
        markup_palette,
        toolbar_label,
        toolbar_icon,
        toolbar_key,
        toolbar_bg,
        toolbar_hover,
        toolbar_border,
        toolbar_accent,
        crosshair_brush,
        mag_grid_brush,
        mag_cross_brush,
        color_sample_brush,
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
        WM_SETCURSOR if !data_ptr.is_null() => {
            // SAFETY: The active session belongs to this window's UI thread.
            let session = unsafe { &*data_ptr }.session.as_ref();
            if session
                .and_then(|s| s.markup.as_ref())
                .is_some_and(|markup| markup.covers(cursor_position()))
            {
                // SAFETY: This is the shared system arrow cursor.
                unsafe {
                    if let Ok(cursor) = LoadCursorW(None, IDC_ARROW) {
                        SetCursor(Some(cursor));
                        return LRESULT(1);
                    }
                }
            }
            // SAFETY: Win32 applies the overlay's class cursor outside the toolbar.
            unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
        }
        WM_MOUSEMOVE => {
            if !data_ptr.is_null() {
                // SAFETY: Handles live pointer tracking, drag updates, Ctrl move, Shift square.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    let pt = client_lparam_to_screen(session.bounds, lparam);
                    session.cursor = pt;
                    if let Some(markup) = &mut session.markup
                        && markup.tool != MarkupTool::Region
                    {
                        markup.move_to(pt);
                    } else {
                        let (ctrl, shift) = modifier_keys_held();
                        session.state.on_pointer_move(pt, ctrl, shift);
                        if !session.state.is_dragging() && session.state.active_selection.is_none()
                        {
                            refresh_hover(session);
                        }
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
                    let handled = session.markup.as_mut().is_some_and(|markup| {
                        markup.pressed = markup.hit(pt);
                        let over_toolbar = markup.covers(pt);
                        if !over_toolbar && markup.tool != MarkupTool::Region {
                            markup.begin(pt);
                        }
                        over_toolbar || markup.tool != MarkupTool::Region
                    });
                    if !handled {
                        session.state.on_pointer_down(pt, session.state.hover_rect);
                    }
                }
                // SAFETY: Repaints immediately.
                unsafe {
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            if !data_ptr.is_null() {
                // SAFETY: Completes the click or drag on this window's GUI thread.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    if matches!(session.mode, OverlayMode::ColorPicker { .. }) {
                        if session.picked_color.is_some() {
                            session.color_control_pressed = Some(wparam.0 & 0x0008 != 0); // MK_CONTROL
                            session.finished = true;
                        }
                    } else {
                        let pt = client_lparam_to_screen(session.bounds, lparam);
                        session.cursor = pt;
                        let mut action = None;
                        let handled = session.markup.as_mut().is_some_and(|markup| {
                            if let Some(button) = markup.pressed.take() {
                                action = (markup.hit(pt) == Some(button)).then_some(button);
                                true
                            } else if markup.tool != MarkupTool::Region {
                                markup.finish(pt);
                                true
                            } else {
                                false
                            }
                        });
                        if let Some(action) = action {
                            apply_markup_action(session, action);
                        } else if !handled && let Some(outcome) = session.state.on_pointer_up(pt) {
                            session.outcome = Some(outcome);
                            session.finished = true;
                        }
                    }
                }
            }
            // SAFETY: ReleaseCapture sends WM_CAPTURECHANGED synchronously. The gesture is
            // complete and the mutable session borrow has ended before that message arrives.
            unsafe {
                if GetCapture() == hwnd {
                    let _ = ReleaseCapture();
                }
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
            LRESULT(0)
        }
        WM_CAPTURECHANGED if !data_ptr.is_null() => {
            // SAFETY: The active session belongs to this window's GUI thread.
            let data = unsafe { &mut *data_ptr };
            if let Some(session) = data.session.as_mut()
                && !session.finished
            {
                if session.state.is_dragging() {
                    session.state.cancel_pointer_drag();
                    refresh_hover(session);
                }
                if let Some(markup) = &mut session.markup {
                    markup.pressed = None;
                    markup.draft = None;
                }
                session.picked_color = None;
                // SAFETY: Redraws the restored selection or clears the unfinished gesture.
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
        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let vk = wparam.0 as u16;
            let alt = (lparam.0 >> 16) & KF_ALTDOWN as isize != 0;
            if msg == WM_SYSKEYDOWN && (!alt || arrow_offset(vk).is_none()) {
                // SAFETY: Leave other system shortcuts with Windows.
                return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
            }
            if !data_ptr.is_null() {
                // SAFETY: Handles Escape, Enter, Space, Tab, `~`, and arrow nudging.
                let data = unsafe { &mut *data_ptr };
                if let Some(session) = data.session.as_mut() {
                    handle_keydown(session, vk, alt);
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

fn arrow_offset(vk: u16) -> Option<(i32, i32)> {
    match vk {
        x if x == VK_LEFT.0 => Some((-1, 0)),
        x if x == VK_RIGHT.0 => Some((1, 0)),
        x if x == VK_UP.0 => Some((0, -1)),
        x if x == VK_DOWN.0 => Some((0, 1)),
        _ => None,
    }
}

fn handle_keydown(session: &mut ActiveSession, vk: u16, alt: bool) {
    let (ctrl, shift) = modifier_keys_held();
    if let Some(markup) = &mut session.markup {
        if ctrl && vk == u16::from(b'H') {
            markup.visible = !markup.visible;
            return;
        }
        let action = match (ctrl, vk as u8) {
            (true, b'Z') if shift => Some(MarkupAction::Redo),
            (true, b'Z') => Some(MarkupAction::Undo),
            (true, b'Y') => Some(MarkupAction::Redo),
            (false, b'C') => Some(MarkupAction::Color(
                (markup.color + 1) % MARKUP_COLORS.len(),
            )),
            (false, _) => markup.action_for_key(vk),
            _ => None,
        };
        if let Some(action) = action {
            apply_markup_action(session, action);
            return;
        }
    }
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
    } else if let Some((x, y)) = arrow_offset(vk) {
        let step = if shift { 10 } else { 1 };
        let (dx, dy) = (x * step, y * step);
        if session.state.active_selection.is_some() {
            session.state.nudge_selection(dx, dy, alt);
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

fn apply_markup_action(session: &mut ActiveSession, action: MarkupAction) {
    if session.state.is_dragging() {
        return;
    }
    if let Some(markup) = &mut session.markup
        && markup.draft.is_none()
        && markup.enabled(action)
    {
        if action == MarkupAction::Tool(MarkupTool::Region)
            && let Some(selection) = session.state.on_enter()
        {
            session.outcome = Some(selection);
            session.finished = true;
        } else {
            markup.apply(action);
            session.state.quick_capture = !markup.holds_selection();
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

        if let Some(markup) = &session.markup {
            draw_markup(d2d, markup);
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

        let mut badge_rect = ScreenRect::EMPTY;
        // 5. Area coordinate badge above/inside active selection.
        if session.options.show_info
            && let Some(sel) = session.state.active_selection
        {
            let label = MagnifierLayout::format_area_label(
                sel,
                ScreenPoint::new(session.bounds.x, session.bounds.y),
            );
            let label_w = (label.chars().count() as f32 * 7.2).ceil() as i32 + 20;
            let label_h = 28;
            let pos = MagnifierLayout::place_area_label(sel, label_w, label_h, session.bounds);
            badge_rect = ScreenRect::new(pos.x, pos.y, label_w, label_h);
            let badge = D2D_RECT_F {
                left: (pos.x - session.bounds.x) as f32,
                top: (pos.y - session.bounds.y) as f32,
                right: (pos.x - session.bounds.x + label_w) as f32,
                bottom: (pos.y - session.bounds.y + label_h) as f32,
            };
            let chip = D2D1_ROUNDED_RECT {
                rect: badge,
                radiusX: 8.0,
                radiusY: 8.0,
            };
            d2d.rt.FillRoundedRectangle(&chip, &d2d.toolbar_bg);
            d2d.rt
                .DrawRoundedRectangle(&chip, &d2d.toolbar_border, 1.0, None);
            let wide: Vec<u16> = label.encode_utf16().collect();
            draw_toolbar_text(d2d, &wide, &d2d.toolbar_label, &badge);
        }

        // 6. ShareX v21 Magnifier (15x15 pixels zoomed around cursor + rgba(173,216,230,125) crosshair).
        let over_toolbar = session
            .markup
            .as_ref()
            .is_some_and(|markup| markup.covers(session.cursor));
        if (session.mag_layout.visible && !over_toolbar)
            || matches!(session.mode, OverlayMode::ColorPicker { .. })
        {
            let toolbar = session
                .markup
                .as_ref()
                .filter(|markup| markup.visible)
                .map_or(ScreenRect::EMPTY, Markup::panel);
            draw_magnifier(
                d2d,
                session,
                &[
                    toolbar,
                    badge_rect,
                    session.state.active_selection.unwrap_or(ScreenRect::EMPTY),
                ],
            );
        }
        if let Some(markup) = &session.markup
            && markup.visible
        {
            let can_capture =
                session.state.active_selection.is_some() || !session.state.regions.is_empty();
            draw_markup_toolbar(d2d, markup, session.bounds, session.cursor, can_capture);
        }

        let _ = d2d.rt.EndDraw(None, None);
    }
    let _ = (D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, D2D1_LINE_JOIN_MITER);
}

fn draw_markup(d2d: &D2DResources, markup: &Markup) {
    let vector = |point: Point2f| Vector2 {
        X: point.x,
        Y: point.y,
    };
    let rect = |rect: Rect2f| D2D_RECT_F {
        left: rect.x,
        top: rect.y,
        right: rect.x + rect.width,
        bottom: rect.y + rect.height,
    };
    let ellipse = |center: Point2f, radius_x: f32, radius_y: f32| D2D1_ELLIPSE {
        point: vector(center),
        radiusX: radius_x,
        radiusY: radius_y,
    };
    for mark in markup.marks.iter().chain(markup.draft.iter()) {
        let stroke = mark.style.stroke_color;
        let color_index = MARKUP_COLORS
            .iter()
            .position(|&(_, color)| color == (ColorRgba { a: 255, ..stroke }))
            .unwrap_or(0);
        let brush = &d2d.markup_palette[color_index];
        let width = mark.style.stroke_width;
        // SAFETY: The overlay owns these brushes and is in the current render target's draw pass.
        unsafe {
            match &mark.kind {
                AnnotationKind::Rectangle { rect: bounds } if stroke.a == 0 => {
                    brush.SetOpacity(f32::from(mark.style.fill_color.a) / 255.0);
                    d2d.rt.FillRectangle(&rect(*bounds), brush);
                    brush.SetOpacity(1.0);
                }
                AnnotationKind::Rectangle { rect: bounds } => {
                    d2d.rt.DrawRectangle(&rect(*bounds), brush, width, None)
                }
                AnnotationKind::Ellipse { rect: r } => {
                    let center = Point2f::new(r.x + r.width / 2.0, r.y + r.height / 2.0);
                    d2d.rt.DrawEllipse(
                        &ellipse(center, r.width / 2.0, r.height / 2.0),
                        brush,
                        width,
                        None,
                    );
                }
                AnnotationKind::Freehand { points } => {
                    for segment in points.windows(2) {
                        d2d.rt
                            .DrawLine(vector(segment[0]), vector(segment[1]), brush, width, None);
                        let cap = ellipse(segment[1], width / 2.0, width / 2.0);
                        d2d.rt.FillEllipse(&cap, brush);
                    }
                }
                AnnotationKind::Arrow { start, end } => {
                    let dx = end.x - start.x;
                    let dy = end.y - start.y;
                    let len = dx.hypot(dy);
                    if len > 0.0 {
                        let size = (width * 4.0).min(len * 0.75);
                        let base = Point2f::new(end.x - dx / len * size, end.y - dy / len * size);
                        d2d.rt
                            .DrawLine(vector(*start), vector(*end), brush, width, None);
                        for side in [-0.5, 0.5] {
                            let tip = Point2f::new(
                                base.x - dy / len * size * side,
                                base.y + dx / len * size * side,
                            );
                            d2d.rt
                                .DrawLine(vector(*end), vector(tip), brush, width, None);
                        }
                    }
                }
                AnnotationKind::Step {
                    center,
                    radius,
                    number,
                    ..
                } => {
                    d2d.rt
                        .FillEllipse(&ellipse(*center, *radius, *radius), brush);
                    let text = number.to_string();
                    let x = center.x - text.len() as f32 * 4.0;
                    let text_brush = if mark.style.text_color == ColorRgba::WHITE {
                        &d2d.white_brush
                    } else {
                        &d2d.black_brush
                    };
                    d2d.rt.DrawText(
                        &to_wide(&text)[..text.len()],
                        &d2d.text_format,
                        &rect(Rect2f::new(x, center.y - 9.0, *radius * 2.0, 20.0)),
                        text_brush,
                        D2D1_DRAW_TEXT_OPTIONS_CLIP,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                _ => {}
            }
        }
    }
}

fn draw_markup_toolbar(
    d2d: &D2DResources,
    markup: &Markup,
    desktop: ScreenRect,
    cursor: ScreenPoint,
    can_capture: bool,
) {
    let scale = markup.scale();
    let bounds_for = |rect: ScreenRect| D2D_RECT_F {
        left: (rect.x - desktop.x) as f32,
        top: (rect.y - desktop.y) as f32,
        right: (rect.right() - desktop.x) as f32,
        bottom: (rect.bottom() - desktop.y) as f32,
    };
    let rounded = |rect: D2D_RECT_F, radius: f32| D2D1_ROUNDED_RECT {
        rect,
        radiusX: radius * scale,
        radiusY: radius * scale,
    };
    let panel = bounds_for(markup.panel());
    // SAFETY: The toolbar uses the current Direct2D draw pass and window-owned resources.
    unsafe {
        let shell = rounded(panel, 12.0);
        d2d.rt.FillRoundedRectangle(&shell, &d2d.toolbar_bg);
        d2d.rt
            .DrawRoundedRectangle(&shell, &d2d.toolbar_border, 1.0, None);
    }
    let mut hovered = None;
    for (button, action, label) in markup.buttons() {
        let bounds = bounds_for(button);
        let (left, top, right, bottom) = (bounds.left, bounds.top, bounds.right, bounds.bottom);
        let shortcut = markup.shortcut_for(action);
        let hint_width = 18.0 * scale;
        let content = D2D_RECT_F {
            right: if shortcut.is_some() {
                right - hint_width
            } else {
                right
            },
            ..bounds
        };
        let center = Vector2 {
            X: (left + content.right) / 2.0,
            Y: (top + bottom) / 2.0,
        };
        let inset = 3.0 * scale;
        let face = rounded(
            D2D_RECT_F {
                left: left + inset,
                top: top + inset,
                right: right - inset,
                bottom: bottom - inset,
            },
            6.0,
        );
        let shape = D2D_RECT_F {
            left: center.X - 8.0 * scale,
            top: center.Y - 6.0 * scale,
            right: center.X + 8.0 * scale,
            bottom: center.Y + 6.0 * scale,
        };
        let enabled = markup.enabled(action);
        let inside = button.contains_point(cursor);
        let active = markup.active(action);
        let finish_region = can_capture && action == MarkupAction::Tool(MarkupTool::Region);
        if inside && action != MarkupAction::Hold {
            let tooltip = if finish_region {
                markup.finish_region_label()
            } else {
                label
            };
            hovered = Some((tooltip, center.X));
        }
        // SAFETY: Toolbar drawing uses the same render target, fonts, and brushes as the overlay.
        unsafe {
            if matches!(
                action,
                MarkupAction::Tool(MarkupTool::Pen) | MarkupAction::Color(0) | MarkupAction::Undo
            ) && left > panel.left + 8.0 * scale
            {
                d2d.rt.DrawLine(
                    Vector2 {
                        X: left,
                        Y: top + 11.0 * scale,
                    },
                    Vector2 {
                        X: left,
                        Y: bottom - 11.0 * scale,
                    },
                    &d2d.toolbar_border,
                    1.0,
                    None,
                );
            }
            if finish_region {
                d2d.rt.FillRoundedRectangle(&face, &d2d.toolbar_accent);
                if inside {
                    d2d.rt
                        .DrawRoundedRectangle(&face, &d2d.white_brush, 1.0, None);
                }
            } else if active || (enabled && inside) {
                d2d.rt.FillRoundedRectangle(&face, &d2d.toolbar_hover);
                if active && !matches!(action, MarkupAction::Color(_)) {
                    d2d.rt
                        .DrawRoundedRectangle(&face, &d2d.markup_palette[2], 1.0, None);
                }
            }
            if !enabled {
                d2d.white_brush.SetOpacity(0.40);
            }
            match action {
                MarkupAction::Color(index) => {
                    let radius = 7.0 * scale;
                    let swatch = D2D1_ELLIPSE {
                        point: center,
                        radiusX: radius,
                        radiusY: radius,
                    };
                    d2d.rt.FillEllipse(&swatch, &d2d.markup_palette[index]);
                    if active || index == 4 {
                        let radius = if active { 11.0 * scale } else { radius };
                        let ring = D2D1_ELLIPSE {
                            radiusX: radius,
                            radiusY: radius,
                            ..swatch
                        };
                        d2d.rt.DrawEllipse(&ring, &d2d.white_brush, 1.0, None);
                    }
                }
                MarkupAction::Tool(MarkupTool::Rectangle) => {
                    d2d.rt
                        .DrawRectangle(&shape, &d2d.white_brush, 1.5 * scale, None);
                }
                MarkupAction::Tool(MarkupTool::Ellipse | MarkupTool::Number) => {
                    let numbered = action == MarkupAction::Tool(MarkupTool::Number);
                    let outline = D2D1_ELLIPSE {
                        point: center,
                        radiusX: 8.0 * scale,
                        radiusY: if numbered { 8.0 * scale } else { 6.0 * scale },
                    };
                    d2d.rt
                        .DrawEllipse(&outline, &d2d.white_brush, 1.5 * scale, None);
                    if numbered {
                        draw_toolbar_text(d2d, &[u16::from(b'1')], &d2d.toolbar_label, &content);
                    }
                }
                MarkupAction::Tool(MarkupTool::Arrow) => {
                    let end = Vector2 {
                        X: shape.right,
                        Y: shape.top,
                    };
                    for start in [
                        Vector2 {
                            X: shape.left,
                            Y: shape.bottom,
                        },
                        Vector2 {
                            X: shape.right - 6.0 * scale,
                            Y: shape.top,
                        },
                        Vector2 {
                            X: shape.right,
                            Y: shape.top + 6.0 * scale,
                        },
                    ] {
                        d2d.rt
                            .DrawLine(start, end, &d2d.white_brush, 1.5 * scale, None);
                    }
                }
                MarkupAction::Hold => {
                    let wide = to_wide(label);
                    draw_toolbar_text(d2d, &wide[..wide.len() - 1], &d2d.toolbar_label, &content);
                }
                _ => {
                    let glyph = match action {
                        MarkupAction::Tool(MarkupTool::Region) => 0xe7a8,
                        MarkupAction::Tool(MarkupTool::Pen) => 0xe76d,
                        MarkupAction::Tool(MarkupTool::Highlight) => 0xe7e6,
                        MarkupAction::Undo => 0xe7a7,
                        MarkupAction::Redo => 0xe7a6,
                        _ => unreachable!(),
                    };
                    draw_toolbar_text(d2d, &[glyph], &d2d.toolbar_icon, &content);
                }
            }
            if !enabled {
                d2d.white_brush.SetOpacity(1.0);
            }
            if let Some(key) = shortcut {
                let hint = rounded(
                    D2D_RECT_F {
                        left: right - hint_width - 1.0 * scale,
                        top: center.Y - 8.0 * scale,
                        right: right - 3.0 * scale,
                        bottom: center.Y + 8.0 * scale,
                    },
                    3.0,
                );
                d2d.rt.FillRoundedRectangle(&hint, &d2d.toolbar_border);
                draw_toolbar_text(d2d, &[key as u16], &d2d.toolbar_key, &hint.rect);
            }
        }
    }
    if let Some((label, center)) = hovered {
        let width = (label.chars().count() as f32 * 8.0 + 16.0) * scale;
        let left = (center - width * 0.5).clamp(panel.left, (panel.right - width).max(panel.left));
        let top = panel.bottom + 4.0 * scale;
        let tip = rounded(
            D2D_RECT_F {
                left,
                top,
                right: left + width,
                bottom: top + 28.0 * scale,
            },
            6.0,
        );
        let wide = to_wide(label);
        // SAFETY: The tooltip uses the same draw pass as the toolbar.
        unsafe {
            d2d.rt.FillRoundedRectangle(&tip, &d2d.toolbar_bg);
            d2d.rt
                .DrawRoundedRectangle(&tip, &d2d.toolbar_border, 1.0, None);
        }
        draw_toolbar_text(d2d, &wide[..wide.len() - 1], &d2d.toolbar_label, &tip.rect);
    }
}

fn draw_toolbar_text(
    d2d: &D2DResources,
    text: &[u16],
    format: &IDWriteTextFormat,
    bounds: &D2D_RECT_F,
) {
    // SAFETY: The format closely shares the render target lifetime.
    unsafe {
        d2d.rt.DrawText(
            text,
            format,
            bounds,
            &d2d.white_brush,
            D2D1_DRAW_TEXT_OPTIONS_CLIP,
            DWRITE_MEASURING_MODE_NATURAL,
        );
    }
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

fn draw_magnifier(d2d: &D2DResources, session: &ActiveSession, obstacles: &[ScreenRect]) {
    let active_mon = session
        .monitors
        .iter()
        .find(|m| m.bounds.contains_point(session.cursor))
        .map(|m| m.bounds)
        .unwrap_or(session.bounds);

    let [r, g, b] = session.frame.pixel_rgb(session.cursor).unwrap_or([0, 0, 0]);
    let info = match &session.mode {
        OverlayMode::ColorPicker { info_text, .. } => (!info_text.is_empty())
            .then(|| format_pixel_info(info_text, [r, g, b], session.cursor.x, session.cursor.y)),
        _ => session.options.show_info.then(|| {
            format!(
                "#{r:02X}{g:02X}{b:02X}   {r}, {g}, {b}\nX {}  Y {}",
                session.cursor.x - session.bounds.x,
                session.cursor.y - session.bounds.y,
            )
        }),
    };
    let info_size = info.as_ref().map(|text| {
        let chars = text
            .lines()
            .map(|line| line.chars().count())
            .max()
            .unwrap_or(0);
        let width = (chars.saturating_mul(7).saturating_add(48)).clamp(144, 360);
        let height = (text.lines().count().saturating_mul(14).saturating_add(12)).clamp(36, 84);
        ((width as i32).min(active_mon.width), height as i32)
    });
    let place = |layout: &MagnifierLayout| {
        layout.place_clear(session.cursor, active_mon, info_size, obstacles)
    };
    let Some((mut mag_rect, mut info_rect)) = place(&session.mag_layout).or_else(|| {
        place(&MagnifierLayout {
            visible: false,
            ..session.mag_layout.clone()
        })
    }) else {
        return;
    };
    if let Some(rect) = &mut info_rect {
        mag_rect.x += ((rect.width - mag_rect.width) / 2).max(0);
        rect.x += ((mag_rect.width - rect.width) / 2).max(0);
    }
    if mag_rect.is_valid() {
        draw_magnifier_pixels(d2d, session, mag_rect);
    }

    let ox = session.bounds.x as f32;
    let oy = session.bounds.y as f32;
    if let (Some(irc), Some(text)) = (info_rect, info) {
        // SAFETY: Caller has active `BeginDraw()` frame open.
        unsafe {
            let box_rc = D2D_RECT_F {
                left: irc.x as f32 - ox,
                top: irc.y as f32 - oy,
                right: irc.right() as f32 - ox,
                bottom: irc.bottom() as f32 - oy,
            };
            let shell = D2D1_ROUNDED_RECT {
                rect: box_rc,
                radiusX: 8.0,
                radiusY: 8.0,
            };
            d2d.rt.FillRoundedRectangle(&shell, &d2d.toolbar_bg);
            d2d.rt
                .DrawRoundedRectangle(&shell, &d2d.toolbar_border, 1.0, None);
            let center_y = (box_rc.top + box_rc.bottom) * 0.5;
            let swatch = D2D1_ROUNDED_RECT {
                rect: D2D_RECT_F {
                    left: box_rc.left + 9.0,
                    top: center_y - 10.0,
                    right: box_rc.left + 29.0,
                    bottom: center_y + 10.0,
                },
                radiusX: 4.0,
                radiusY: 4.0,
            };
            d2d.color_sample_brush.SetColor(&D2D1_COLOR_F {
                r: f32::from(r) / 255.0,
                g: f32::from(g) / 255.0,
                b: f32::from(b) / 255.0,
                a: 1.0,
            });
            d2d.rt
                .FillRoundedRectangle(&swatch, &d2d.color_sample_brush);
            d2d.rt
                .DrawRoundedRectangle(&swatch, &d2d.toolbar_border, 1.0, None);
            let wide: Vec<u16> = text.encode_utf16().collect();
            let pad_rc = D2D_RECT_F {
                left: box_rc.left + 39.0,
                top: box_rc.top + 6.0,
                right: box_rc.right - 7.0,
                bottom: box_rc.bottom - 5.0,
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
    let center = Vector2 {
        X: (ml + mr) * 0.5,
        Y: (mt + mb) * 0.5,
    };
    let radius = mag_dim as f32 * 0.5;
    let ellipse = D2D1_ELLIPSE {
        point: center,
        radiusX: radius,
        radiusY: radius,
    };
    let rounded = D2D1_ROUNDED_RECT {
        rect: d_rect,
        radiusX: radius.min(8.0),
        radiusY: radius.min(8.0),
    };
    // SAFETY: Caller has active `BeginDraw()` frame open.
    unsafe {
        let mask = if circular {
            d2d.factory
                .CreateEllipseGeometry(&ellipse)
                .map(ID2D1Geometry::from)
        } else {
            d2d.factory
                .CreateRoundedRectangleGeometry(&rounded)
                .map(ID2D1Geometry::from)
        };
        let Ok(geometry) = mask else { return };
        let params = D2D1_LAYER_PARAMETERS {
            contentBounds: d_rect,
            geometricMask: ManuallyDrop::new(Some(geometry)),
            maskAntialiasMode: D2D1_ANTIALIAS_MODE_PER_PRIMITIVE,
            maskTransform: Matrix3x2::identity(),
            opacity: 1.0,
            opacityBrush: ManuallyDrop::new(None),
            layerOptions: D2D1_LAYER_OPTIONS_NONE,
        };
        d2d.rt.PushLayer(&params, &d2d.layer);
        let mut geometry = params.geometricMask;
        ManuallyDrop::drop(&mut geometry);

        // Fill inside the mask so the lens never paints onto the desktop corners.
        d2d.rt.FillRectangle(&d_rect, &d2d.black_brush);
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

        d2d.rt.PopLayer();
        if circular {
            d2d.rt.DrawEllipse(&ellipse, &d2d.white_brush, 1.0, None);
        } else {
            d2d.rt
                .DrawRoundedRectangle(&rounded, &d2d.white_brush, 1.0, None);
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
