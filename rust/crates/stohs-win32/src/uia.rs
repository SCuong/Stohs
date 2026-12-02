//! Background UI Automation (COM `IUIAutomation`) control-list cache matching
//! `Stohs.ScreenCaptureLib/Helpers/UiAutomationControlDetector.cs`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
use windows::Win32::UI::Accessibility::{
    CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationTreeWalker,
    UIA_ControlTypePropertyId, UIA_TitleBarControlTypeId,
};

use crate::overlay_state::{ScreenPoint, ScreenRect};
use crate::raii::ComStaGuard;
use crate::window_hit_test::UiaControlEntry;

const MAX_DEPTH: i32 = 64;
const MAX_ELEMENTS: usize = 4000;
const MAX_CONCURRENT_BUILDS: usize = 4;
const BUILD_WATCHDOG: Duration = Duration::from_secs(2);

/// Asynchronous per-capture UIA cache coordinator.
#[derive(Debug, Default)]
pub struct UiaCacheManager {
    inner: Arc<Mutex<UiaCacheState>>,
}

#[derive(Debug, Default)]
struct UiaCacheState {
    completed: HashMap<isize, Vec<UiaControlEntry>>,
    in_flight: HashSet<isize>,
    failed: HashSet<isize>,
    generation: u64,
}

impl UiaCacheManager {
    pub fn reset_for_new_capture(&self) {
        if let Ok(mut guard) = self.inner.lock() {
            guard.completed.clear();
            guard.in_flight.clear();
            guard.failed.clear();
            guard.generation = guard.generation.wrapping_add(1);
        }
    }

    pub fn try_get_cached(&self, hwnd: isize) -> Option<Vec<UiaControlEntry>> {
        self.inner
            .lock()
            .ok()
            .and_then(|g| g.completed.get(&hwnd).cloned())
    }

    /// Schedule background enumeration for `hwnd` (up to `MAX_CONCURRENT_BUILDS`, 2s watchdog).
    pub fn prewarm<F>(&self, hwnd: isize, client_or_win_rect: ScreenRect, on_ready: F)
    where
        F: Fn(isize, Vec<UiaControlEntry>) + Send + 'static,
    {
        let generation = {
            let Ok(mut g) = self.inner.lock() else {
                return;
            };
            if g.completed.contains_key(&hwnd)
                || g.in_flight.contains(&hwnd)
                || g.failed.contains(&hwnd)
                || g.in_flight.len() >= MAX_CONCURRENT_BUILDS
            {
                return;
            }
            g.in_flight.insert(hwnd);
            g.generation
        };

        let shared = Arc::clone(&self.inner);
        let _ = std::thread::Builder::new()
            .name(format!("stohs-uia-{hwnd}"))
            .spawn(move || {
                let _com = ComStaGuard::init();
                let started = Instant::now();
                let result =
                    build_control_list(hwnd, client_or_win_rect, started, &shared, generation);

                if let Ok(mut g) = shared.lock() {
                    g.in_flight.remove(&hwnd);
                    if g.generation != generation {
                        return;
                    }
                    match result {
                        Some(list) => {
                            g.completed.insert(hwnd, list.clone());
                            drop(g);
                            on_ready(hwnd, list);
                        }
                        None => {
                            g.failed.insert(hwnd);
                        }
                    }
                }
            });
    }

    /// Point query on fast press before background cache finished (`ElementFromPoint`).
    pub fn quick_point_query(
        hwnd: isize,
        pt: ScreenPoint,
        clip_rect: ScreenRect,
    ) -> Option<ScreenRect> {
        let _com = ComStaGuard::init();
        // SAFETY: Standard STA COM activation of `CUIAutomation`.
        let uia: IUIAutomation =
            unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
        let point = windows::Win32::Foundation::POINT { x: pt.x, y: pt.y };
        // SAFETY: `ElementFromPoint` queries the element under `point`.
        let elem = unsafe { uia.ElementFromPoint(point) }.ok()?;
        let rect = element_bounding_rect(&elem).intersect(clip_rect);
        if rect.width >= 5 && rect.height >= 5 && rect != clip_rect && !is_titlebar(&elem) {
            let _ = hwnd;
            Some(rect)
        } else {
            None
        }
    }
}

fn build_control_list(
    hwnd: isize,
    clip_rect: ScreenRect,
    started: Instant,
    shared: &Arc<Mutex<UiaCacheState>>,
    generation: u64,
) -> Option<Vec<UiaControlEntry>> {
    // SAFETY: Standard STA COM activation of `CUIAutomation`.
    let uia: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
    // SAFETY: Valid top-level HWND passed to `ElementFromHandle`.
    let root: IUIAutomationElement = unsafe { uia.ElementFromHandle(HWND(hwnd as *mut _)) }.ok()?;
    // SAFETY: Obtain ControlViewWalker.
    let walker: IUIAutomationTreeWalker = unsafe { uia.ControlViewWalker() }.ok()?;

    let mut entries = Vec::new();
    let mut stack: Vec<(IUIAutomationElement, i32)> = vec![(root, 0)];
    let mut visited = 0usize;

    while let Some((elem, depth)) = stack.pop() {
        if visited >= MAX_ELEMENTS || started.elapsed() >= BUILD_WATCHDOG {
            break;
        }
        if let Ok(g) = shared.lock()
            && g.generation != generation
        {
            return None;
        }
        visited += 1;

        if depth > 0 {
            if is_titlebar(&elem) {
                continue;
            }
            // SAFETY: Read-only COM property access.
            let offscreen = unsafe { elem.CurrentIsOffscreen() }
                .map(|b| b.as_bool())
                .unwrap_or(false);
            if !offscreen {
                let own = element_bounding_rect(&elem).intersect(clip_rect);
                if own.width >= 5 && own.height >= 5 && own != clip_rect {
                    entries.push(UiaControlEntry {
                        bounds: own,
                        target: own,
                        depth,
                    });
                }
            }
        }

        if depth >= MAX_DEPTH {
            continue;
        }

        // Collect children left-to-right, push reversed so DFS stays top-down.
        let mut children = Vec::new();
        // SAFETY: TreeWalker child traversal on valid COM element.
        if let Ok(mut child) = unsafe { walker.GetFirstChildElement(&elem) } {
            loop {
                children.push(child.clone());
                // SAFETY: `child` is a valid COM element; advances sibling walk cleanly.
                match unsafe { walker.GetNextSiblingElement(&child) } {
                    Ok(next) => child = next,
                    Err(_) => break,
                }
            }
        }
        for child in children.into_iter().rev() {
            stack.push((child, depth + 1));
        }
    }

    Some(entries)
}

fn element_bounding_rect(elem: &IUIAutomationElement) -> ScreenRect {
    // SAFETY: Read-only COM bounding rectangle query.
    let Ok(r) = (unsafe { elem.CurrentBoundingRectangle() }) else {
        return ScreenRect::EMPTY;
    };
    ScreenRect::from_ltrb(r.left, r.top, r.right, r.bottom)
}

fn is_titlebar(elem: &IUIAutomationElement) -> bool {
    // SAFETY: Read-only COM control type query.
    unsafe { elem.CurrentControlType() }
        .map(|ct| ct == UIA_TitleBarControlTypeId)
        .unwrap_or_else(|_| {
            let _ = UIA_ControlTypePropertyId;
            false
        })
}
