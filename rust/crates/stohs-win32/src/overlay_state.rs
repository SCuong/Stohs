//! ShareX v21 region capture overlay state machine, hover morph, marching ants,
//! magnifier geometry, window reuse gate, and keyboard/mouse interactions.

use stohs_core::config::RegionCaptureOptions;
use stohs_core::image_io::PixelRect;

/// Physical screen-space integer point.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenPoint {
    pub x: i32,
    pub y: i32,
}

impl ScreenPoint {
    pub const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub fn distance_chebyshev(self, other: Self) -> i32 {
        (self.x - other.x).abs().max((self.y - other.y).abs())
    }
}

/// Physical screen-space integer rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ScreenRect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl ScreenRect {
    pub const EMPTY: Self = Self {
        x: 0,
        y: 0,
        width: 0,
        height: 0,
    };

    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    pub fn from_ltrb(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            x: left,
            y: top,
            width: right.saturating_sub(left),
            height: bottom.saturating_sub(top),
        }
    }

    pub fn from_points(a: ScreenPoint, b: ScreenPoint) -> Self {
        let min_x = a.x.min(b.x);
        let min_y = a.y.min(b.y);
        let max_x = a.x.max(b.x);
        let max_y = a.y.max(b.y);
        // ShareX / Win32 drag produces inclusive-pixel extent (+1) when dragging > 0,
        // matching `tests/region-capture-smoke.ps1` where 300x200 drag produces 301x201.
        Self {
            x: min_x,
            y: min_y,
            width: max_x - min_x + 1,
            height: max_y - min_y + 1,
        }
    }

    pub fn right(self) -> i32 {
        self.x.saturating_add(self.width)
    }

    pub fn bottom(self) -> i32 {
        self.y.saturating_add(self.height)
    }

    pub fn is_valid(self) -> bool {
        self.width > 0 && self.height > 0
    }

    pub fn area(self) -> i64 {
        if self.is_valid() {
            i64::from(self.width) * i64::from(self.height)
        } else {
            0
        }
    }

    pub fn contains_point(self, pt: ScreenPoint) -> bool {
        self.is_valid()
            && pt.x >= self.x
            && pt.x < self.right()
            && pt.y >= self.y
            && pt.y < self.bottom()
    }

    pub fn contains_rect(self, inner: Self) -> bool {
        self.is_valid()
            && inner.is_valid()
            && inner.x >= self.x
            && inner.y >= self.y
            && inner.right() <= self.right()
            && inner.bottom() <= self.bottom()
    }

    pub fn intersect(self, other: Self) -> Self {
        let left = self.x.max(other.x);
        let top = self.y.max(other.y);
        let right = self.right().min(other.right());
        let bottom = self.bottom().min(other.bottom());
        if right <= left || bottom <= top {
            Self::EMPTY
        } else {
            Self::from_ltrb(left, top, right, bottom)
        }
    }

    /// Translate into overlay-local pixel coordinates given `virtual_origin`.
    pub fn to_local_pixel_rect(self, virtual_origin: ScreenPoint) -> Option<PixelRect> {
        if !self.is_valid() {
            return None;
        }
        let lx = self.x - virtual_origin.x;
        let ly = self.y - virtual_origin.y;
        if lx < 0 || ly < 0 {
            return None;
        }
        Some(PixelRect {
            x: lx as u32,
            y: ly as u32,
            width: self.width as u32,
            height: self.height as u32,
        })
    }
}

/// Monitor descriptor (physical bounds, work area, DPI scale).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MonitorInfo {
    pub bounds: ScreenRect,
    pub work_area: ScreenRect,
    pub dpi_x: u32,
    pub primary: bool,
}

impl MonitorInfo {
    pub fn scale_factor(self) -> f32 {
        (self.dpi_x as f32 / 96.0).max(1.0)
    }
}

/// ShareX v21 marching-ants specification:
/// - Pattern `[5.0, 5.0]` (10 px period)
/// - Scroll speed `-15.0 px/s` (clockwise along rectangle)
pub fn marching_ants_dash_offset(elapsed_secs: f64, animations_enabled: bool) -> f32 {
    if !animations_enabled {
        return 0.0;
    }
    let raw = (elapsed_secs * -15.0).rem_euclid(10.0);
    // Keep negative progression in [-10, 0] for Direct2D stroke style offset
    (raw - 10.0) as f32
}

/// ShareX v21 200 ms linear hover-frame morph state machine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HoverAnimation {
    pub duration_ms: f64,
    from: Option<ScreenRect>,
    to: Option<ScreenRect>,
    current: Option<ScreenRect>,
    started_at_ms: f64,
    active: bool,
}

impl Default for HoverAnimation {
    fn default() -> Self {
        Self::new(200.0)
    }
}

impl HoverAnimation {
    pub fn new(duration_ms: f64) -> Self {
        Self {
            duration_ms: duration_ms.max(1.0),
            from: None,
            to: None,
            current: None,
            started_at_ms: 0.0,
            active: false,
        }
    }

    pub fn current(&self) -> Option<ScreenRect> {
        self.current
    }

    pub fn is_active(&self) -> bool {
        self.active
    }

    /// Update the hovered target rectangle (`None` clears hover immediately without fade-out).
    pub fn set_target(
        &mut self,
        target: Option<ScreenRect>,
        now_ms: f64,
        animations_enabled: bool,
    ) {
        let target = target.filter(|r| r.is_valid());
        if target == self.to {
            return;
        }

        let Some(next_rect) = target else {
            // Rule 4: leaving hovered area clears frame immediately.
            self.from = None;
            self.to = None;
            self.current = None;
            self.active = false;
            return;
        };

        if !animations_enabled {
            self.from = Some(next_rect);
            self.to = Some(next_rect);
            self.current = Some(next_rect);
            self.active = false;
            return;
        }

        // Rule 1: first hover after empty -> instant frame, no animation.
        let Some(prev_display) = self.current.filter(|r| r.width > 2 && r.height > 2) else {
            self.from = Some(next_rect);
            self.to = Some(next_rect);
            self.current = Some(next_rect);
            self.active = false;
            return;
        };

        // Rule 2 & 3: 200ms linear interpolation from current displayed frame to new target.
        self.from = Some(prev_display);
        self.to = Some(next_rect);
        self.started_at_ms = now_ms;
        self.active = true;
    }

    /// Advance animation clock and return interpolated rectangle for rendering.
    pub fn sample(&mut self, now_ms: f64) -> Option<ScreenRect> {
        if !self.active {
            return self.current;
        }
        let (Some(from), Some(to)) = (self.from, self.to) else {
            self.active = false;
            return self.current;
        };
        let elapsed = (now_ms - self.started_at_ms).max(0.0);
        let t = (elapsed / self.duration_ms).min(1.0);
        let lerp = |a: i32, b: i32| -> i32 {
            (f64::from(a) + (f64::from(b) - f64::from(a)) * t).round() as i32
        };
        let rect = ScreenRect::new(
            lerp(from.x, to.x),
            lerp(from.y, to.y),
            lerp(from.width, to.width),
            lerp(from.height, to.height),
        );
        self.current = Some(rect);
        if t >= 1.0 {
            self.active = false;
        }
        self.current
    }
}

/// Magnifier and pointer-info HUD layout (ShareX v21 §3.6).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MagnifierLayout {
    pub pixel_count: i32,
    pub pixel_size: i32,
    pub visible: bool,
    pub square: bool,
}

impl MagnifierLayout {
    pub const MIN_PIXEL_COUNT: i32 = 3;
    pub const MAX_PIXEL_COUNT: i32 = 35;
    pub const CURSOR_OFFSET: i32 = 10;
    pub const INFO_GAP: i32 = 10;

    pub fn from_options(opts: &RegionCaptureOptions) -> Self {
        let count =
            (opts.magnifier_pixel_count | 1).clamp(Self::MIN_PIXEL_COUNT, Self::MAX_PIXEL_COUNT);
        Self {
            pixel_count: count,
            pixel_size: opts.magnifier_pixel_size.clamp(3, 30),
            visible: opts.show_magnifier,
            square: opts.use_square_magnifier,
        }
    }

    pub fn box_size(&self) -> i32 {
        self.pixel_count * self.pixel_size
    }

    /// Wheel up (> 0) zooms out to show more source pixels (+2); wheel down (< 0) shows fewer (-2)
    /// and hides the magnifier when stepping below minimum (`3`).
    pub fn on_mouse_wheel(&mut self, delta: i32) {
        if delta > 0 {
            if !self.visible {
                self.visible = true;
                self.pixel_count = Self::MIN_PIXEL_COUNT;
            } else {
                self.pixel_count = (self.pixel_count + 2).min(Self::MAX_PIXEL_COUNT);
            }
        } else if delta < 0 && self.visible {
            if self.pixel_count <= Self::MIN_PIXEL_COUNT {
                self.visible = false;
            } else {
                self.pixel_count = (self.pixel_count - 2).max(Self::MIN_PIXEL_COUNT);
            }
        }
    }

    /// Compute top-left position of the magnifier + optional info panel, flipping per-axis
    /// inside `active_monitor` bounds when nearing the right or bottom edge.
    pub fn place(
        &self,
        cursor: ScreenPoint,
        active_monitor: ScreenRect,
        info_size: Option<(i32, i32)>,
    ) -> (ScreenRect, Option<ScreenRect>) {
        let mag_dim = if self.visible { self.box_size() } else { 0 };
        let (info_w, info_h) = info_size.unwrap_or((0, 0));
        let total_w = mag_dim.max(info_w);
        let gap = if self.visible && info_size.is_some() {
            Self::INFO_GAP
        } else {
            0
        };
        let total_h = mag_dim + gap + info_h;

        let mut x = cursor.x + Self::CURSOR_OFFSET;
        if x + total_w > active_monitor.right() {
            x = cursor.x - Self::CURSOR_OFFSET - total_w;
        }
        x = x.clamp(
            active_monitor.x,
            (active_monitor.right() - total_w).max(active_monitor.x),
        );

        let mut y = cursor.y + Self::CURSOR_OFFSET;
        if y + total_h > active_monitor.bottom() {
            y = cursor.y - Self::CURSOR_OFFSET - total_h;
        }
        y = y.clamp(
            active_monitor.y,
            (active_monitor.bottom() - total_h).max(active_monitor.y),
        );

        let mag_rect = ScreenRect::new(x, y, mag_dim, mag_dim);
        let info_rect = info_size.map(|(w, h)| ScreenRect::new(x, y + mag_dim + gap, w, h));
        (mag_rect, info_rect)
    }

    pub fn place_clear(
        &self,
        cursor: ScreenPoint,
        monitor: ScreenRect,
        info_size: Option<(i32, i32)>,
        obstacles: &[ScreenRect],
    ) -> Option<(ScreenRect, Option<ScreenRect>)> {
        let (mut lens, mut info) = self.place(cursor, monitor, info_size);
        let width = lens.width.max(info.map_or(0, |rect| rect.width));
        let height = info.map_or(lens.bottom(), ScreenRect::bottom) - lens.y;
        if width == 0 || height == 0 || width > monitor.width || height > monitor.height {
            return None;
        }
        let origin = ScreenPoint::new(lens.x, lens.y);
        let min_x = monitor.x;
        let min_y = monitor.y;
        let max_x = monitor.right() - width;
        let max_y = monitor.bottom() - height;
        let fits = |point: ScreenPoint| {
            let hud = ScreenRect::new(point.x, point.y, width, height);
            !hud.contains_point(cursor) && obstacles.iter().all(|r| !hud.intersect(*r).is_valid())
        };
        if fits(origin) {
            return Some((lens, info));
        }
        let gap = Self::CURSOR_OFFSET;
        let xs = [
            origin.x,
            cursor.x - width - gap,
            cursor.x + gap,
            min_x,
            max_x,
        ]
        .into_iter()
        .chain(
            obstacles
                .iter()
                .flat_map(|rect| [rect.x - width - gap, rect.right() + gap]),
        );
        let ys = [
            origin.y,
            cursor.y - height - gap,
            cursor.y + gap,
            min_y,
            max_y,
        ]
        .into_iter()
        .chain(
            obstacles
                .iter()
                .flat_map(|rect| [rect.y - height - gap, rect.bottom() + gap]),
        );
        let position = xs
            .flat_map(|x| {
                ys.clone()
                    .map(move |y| ScreenPoint::new(x.clamp(min_x, max_x), y.clamp(min_y, max_y)))
            })
            .filter(|&point| fits(point))
            .min_by_key(|point| point.distance_chebyshev(origin))?;
        lens.x = position.x;
        lens.y = position.y;
        if let Some(rect) = &mut info {
            rect.x = position.x;
            rect.y += position.y - origin.y;
        }
        Some((lens, info))
    }

    /// Show the selection size first and the offset within the virtual desktop second.
    pub fn format_area_label(rect: ScreenRect, origin: ScreenPoint) -> String {
        format!(
            "{} × {} px  ·  X {}  Y {}",
            rect.width,
            rect.height,
            rect.x - origin.x,
            rect.y - origin.y
        )
    }

    /// Place the area label 6 px above `rect`, or inside top-left if there is no room above.
    pub fn place_area_label(
        rect: ScreenRect,
        label_w: i32,
        label_h: i32,
        bounds: ScreenRect,
    ) -> ScreenPoint {
        let margin = 6;
        let x = rect
            .x
            .clamp(bounds.x, (bounds.right() - label_w).max(bounds.x));
        let above_y = rect.y - label_h - margin;
        let y = if above_y >= bounds.y {
            above_y
        } else {
            (rect.y + margin).clamp(bounds.y, (bounds.bottom() - label_h).max(bounds.y))
        };
        ScreenPoint::new(x, y)
    }
}

/// Pooled overlay reuse & 60-second idle trim gate (`RegionCaptureWindow.CanReuseFor`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayReuseGate {
    pub screen_bounds: ScreenRect,
    pub scaling: f32,
    pub idle_trim_secs: u64,
}

impl OverlayReuseGate {
    pub const DEFAULT_IDLE_TRIM_SECS: u64 = 60;

    pub fn is_reuse_enabled(env_override: Option<&str>) -> bool {
        !matches!(env_override, Some("0"))
    }

    pub fn can_reuse_for(self, target_bounds: ScreenRect, target_scaling: f32) -> bool {
        self.screen_bounds == target_bounds && (self.scaling - target_scaling).abs() < 0.001
    }
}

/// Result produced when region capture finishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RegionOutcome {
    Cancelled,
    Captured { regions: Vec<ScreenRect> },
}

/// Interactive drag/click/multi-region state machine (`RegionCaptureOptions.MinimumSize = 5`,
/// 4 px drag-vs-click threshold).
#[derive(Debug)]
pub struct RegionInteractionState {
    pub virtual_bounds: ScreenRect,
    pub quick_capture: bool,
    pub multi_region: bool,
    pub regions: Vec<ScreenRect>,
    pub active_selection: Option<ScreenRect>,
    pub hover_rect: Option<ScreenRect>,
    dragging: bool,
    press_origin: ScreenPoint,
    press_hover: Option<ScreenRect>,
    selection_before_drag: Option<ScreenRect>,
    drag_current: ScreenPoint,
    ctrl_held: bool,
    shift_held: bool,
}

impl RegionInteractionState {
    pub const MIN_SIZE: i32 = 5;
    pub const DRAG_THRESHOLD_PX: i32 = 4;

    pub fn new(virtual_bounds: ScreenRect, quick_capture: bool, multi_region: bool) -> Self {
        Self {
            virtual_bounds,
            quick_capture,
            multi_region,
            regions: Vec::new(),
            active_selection: None,
            hover_rect: None,
            dragging: false,
            press_origin: ScreenPoint::default(),
            press_hover: None,
            selection_before_drag: None,
            drag_current: ScreenPoint::default(),
            ctrl_held: false,
            shift_held: false,
        }
    }

    pub fn is_dragging(&self) -> bool {
        self.dragging
    }

    pub fn on_pointer_down(&mut self, pt: ScreenPoint, hovered: Option<ScreenRect>) {
        self.dragging = true;
        self.press_origin = pt;
        self.drag_current = pt;
        self.press_hover = hovered.map(|rect| rect.intersect(self.virtual_bounds));
        self.selection_before_drag = self.active_selection;
    }

    pub fn cancel_pointer_drag(&mut self) {
        if self.dragging {
            self.dragging = false;
            self.active_selection = self.selection_before_drag.take();
        }
    }

    pub fn on_pointer_move(
        &mut self,
        pt: ScreenPoint,
        ctrl_held: bool,
        shift_held: bool,
    ) -> Option<ScreenRect> {
        self.ctrl_held = ctrl_held;
        self.shift_held = shift_held;
        if !self.dragging {
            return self.active_selection;
        }
        if ctrl_held {
            // Holding Ctrl translates origin by pointer delta instead of resizing.
            let dx = pt.x - self.drag_current.x;
            let dy = pt.y - self.drag_current.y;
            self.press_origin.x += dx;
            self.press_origin.y += dy;
        }
        self.drag_current = pt;

        let travel = self.press_origin.distance_chebyshev(pt);
        if travel >= Self::DRAG_THRESHOLD_PX {
            let mut end = pt;
            if shift_held {
                let dx = end.x - self.press_origin.x;
                let dy = end.y - self.press_origin.y;
                let side = dx.abs().max(dy.abs());
                end.x = self.press_origin.x + if dx >= 0 { side } else { -side };
                end.y = self.press_origin.y + if dy >= 0 { side } else { -side };
            }
            let r = ScreenRect::from_points(self.press_origin, end).intersect(self.virtual_bounds);
            self.active_selection = if r.is_valid() { Some(r) } else { None };
        }
        self.active_selection
    }

    /// Finish pointer release. Returns `Some(RegionOutcome)` if capture immediately completes.
    pub fn on_pointer_up(&mut self, pt: ScreenPoint) -> Option<RegionOutcome> {
        if !self.dragging {
            return None;
        }
        // Win32 can deliver button-up before the final mouse-move update.
        self.on_pointer_move(pt, self.ctrl_held, self.shift_held);
        self.dragging = false;
        self.selection_before_drag = None;
        let travel = self.press_origin.distance_chebyshev(pt);

        let chosen = if travel >= Self::DRAG_THRESHOLD_PX {
            self.active_selection
                .filter(|r| r.width >= Self::MIN_SIZE && r.height >= Self::MIN_SIZE)
        } else {
            // Click without drag selects the hovered window/control.
            self.press_hover.filter(|r| r.is_valid())
        };

        let Some(rect) = chosen else {
            self.active_selection = None;
            return None;
        };

        if self.quick_capture && !self.multi_region {
            self.active_selection = Some(rect);
            return Some(RegionOutcome::Captured {
                regions: vec![rect],
            });
        }

        if self.multi_region {
            self.regions.push(rect);
            self.active_selection = None;
        } else {
            self.active_selection = Some(rect);
        }
        None
    }

    /// Right-click: clears active selection/last region first, or cancels capture when empty.
    pub fn on_right_click(&mut self) -> Option<RegionOutcome> {
        if self.active_selection.take().is_some() {
            self.dragging = false;
            self.selection_before_drag = None;
            return None;
        }
        if self.regions.pop().is_some() {
            return None;
        }
        Some(RegionOutcome::Cancelled)
    }

    pub fn nudge_selection(&mut self, dx: i32, dy: i32, resize: bool) {
        let Some(selection) = &mut self.active_selection else {
            return;
        };
        let bounds = self.virtual_bounds;
        if resize {
            let max_width = (bounds.right() - selection.x).max(1);
            let max_height = (bounds.bottom() - selection.y).max(1);
            selection.width = selection
                .width
                .saturating_add(dx)
                .clamp(Self::MIN_SIZE.min(max_width), max_width);
            selection.height = selection
                .height
                .saturating_add(dy)
                .clamp(Self::MIN_SIZE.min(max_height), max_height);
        } else {
            selection.x = selection
                .x
                .saturating_add(dx)
                .clamp(bounds.x, bounds.right() - selection.width);
            selection.y = selection
                .y
                .saturating_add(dy)
                .clamp(bounds.y, bounds.bottom() - selection.height);
        }
    }

    /// Enter commits current selection(s); Space captures fullscreen; Esc cancels.
    pub fn on_enter(&self) -> Option<RegionOutcome> {
        let mut all = self.regions.clone();
        if let Some(sel) = self.active_selection
            && sel.is_valid()
        {
            all.push(sel);
        }
        if all.is_empty() {
            None
        } else {
            Some(RegionOutcome::Captured { regions: all })
        }
    }

    pub fn on_escape(&mut self) -> RegionOutcome {
        self.dragging = false;
        self.active_selection = None;
        self.regions.clear();
        RegionOutcome::Cancelled
    }
}
