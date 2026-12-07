//! Window/Control hover hit-testing matching ShareX v21 + Stohs UIA rules:
//! 1. Native child HWNDs win immediately over UIA (`WindowsRectangleList`).
//! 2. Background UIA control rects are clipped to client area (never selecting title-bar/caption buttons).
//! 3. Client area rect is preferred over whole top-level window rect.
//! 4. Top-level window rect is the universal fallback (including title bar hover).

use std::collections::HashMap;

use crate::overlay_state::{ScreenPoint, ScreenRect};

/// Kind of native Win32 hit-test entry in z-order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRectKind {
    ChildControl,
    ClientArea,
    TopLevelWindow,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WindowRectEntry {
    pub hwnd: isize,
    pub top_level_hwnd: isize,
    pub rect: ScreenRect,
    pub kind: NativeRectKind,
    pub title: String,
    pub process_name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiaControlEntry {
    pub bounds: ScreenRect,
    pub target: ScreenRect,
    pub depth: i32,
}

/// Combined native + cached-UIA hit-tester for one region capture session.
#[derive(Debug, Default)]
pub struct HitTestEngine {
    /// Ordered front-to-back in z-order (child/client entries immediately precede their top-level).
    pub native_entries: Vec<WindowRectEntry>,
    /// Cached per-top-level-HWND UIA control lists.
    pub uia_caches: HashMap<isize, Vec<UiaControlEntry>>,
}

impl HitTestEngine {
    pub fn new(native_entries: Vec<WindowRectEntry>) -> Self {
        Self {
            native_entries,
            uia_caches: HashMap::new(),
        }
    }

    /// Insert a completed UIA control list for `top_level_hwnd`, pre-filtering unusable or
    /// non-client items.
    pub fn insert_uia_cache(
        &mut self,
        top_level_hwnd: isize,
        client_rect: Option<ScreenRect>,
        top_level_rect: ScreenRect,
        entries: Vec<UiaControlEntry>,
    ) {
        let clip_bounds = client_rect.unwrap_or(top_level_rect);
        let filtered = entries
            .into_iter()
            .filter_map(|e| {
                let bounds = e.bounds.intersect(clip_bounds);
                let target = e.target.intersect(clip_bounds);
                if bounds.is_valid()
                    && target.width >= 5
                    && target.height >= 5
                    && target != top_level_rect
                {
                    Some(UiaControlEntry {
                        bounds,
                        target,
                        depth: e.depth,
                    })
                } else {
                    None
                }
            })
            .collect();
        self.uia_caches.insert(top_level_hwnd, filtered);
    }

    /// Hit-test `pt` honoring `detect_windows` and `detect_controls`.
    pub fn hit_test(
        &self,
        pt: ScreenPoint,
        detect_windows: bool,
        detect_controls: bool,
    ) -> Option<WindowRectEntry> {
        if !detect_windows {
            return None;
        }

        // First find the front-most matching native entry at `pt`.
        let first_native = self.native_entries.iter().find(|entry| {
            if !detect_controls && entry.kind == NativeRectKind::ChildControl {
                return false;
            }
            entry.rect.contains_point(pt)
        })?;

        // Rule 1: Native child HWND wins immediately over UIA (matches ShareX v21).
        if first_native.kind == NativeRectKind::ChildControl {
            return Some(first_native.clone());
        }

        // Rule 2: If cursor is inside the client area (or we matched ClientArea) and UIA is enabled,
        // pick the smallest-target / deepest UIA control at `pt`.
        // Rule 4: If cursor is on the non-client title bar (`first_native.kind == TopLevelWindow`
        // while a `ClientArea` exists for this HWND that does NOT contain `pt`), NEVER refine via UIA
        // so caption buttons cannot be selected.
        if detect_controls
            && self.is_in_client_or_window_without_separate_client(first_native, pt)
            && let Some(uia_list) = self.uia_caches.get(&first_native.top_level_hwnd)
            && let Some(best) = best_uia_hit(uia_list, pt)
        {
            return Some(WindowRectEntry {
                hwnd: first_native.top_level_hwnd,
                top_level_hwnd: first_native.top_level_hwnd,
                rect: best.target,
                kind: NativeRectKind::ChildControl,
                title: first_native.title.clone(),
                process_name: first_native.process_name.clone(),
            });
        }

        Some(first_native.clone())
    }

    fn is_in_client_or_window_without_separate_client(
        &self,
        matched: &WindowRectEntry,
        pt: ScreenPoint,
    ) -> bool {
        if matched.kind == NativeRectKind::ClientArea {
            return true;
        }
        // Matched TopLevelWindow: only allow UIA if no separate ClientArea exists for this HWND;
        // if a ClientArea DOES exist and `pt` missed it, the cursor is in the title bar/border.
        let has_separate_client = self.native_entries.iter().any(|e| {
            e.top_level_hwnd == matched.top_level_hwnd && e.kind == NativeRectKind::ClientArea
        });
        if !has_separate_client {
            return true;
        }
        self.native_entries.iter().any(|e| {
            e.top_level_hwnd == matched.top_level_hwnd
                && e.kind == NativeRectKind::ClientArea
                && e.rect.contains_point(pt)
        })
    }
}

fn best_uia_hit(entries: &[UiaControlEntry], pt: ScreenPoint) -> Option<&UiaControlEntry> {
    entries
        .iter()
        .filter(|e| e.bounds.contains_point(pt))
        .min_by(|a, b| {
            a.target
                .area()
                .cmp(&b.target.area())
                .then_with(|| b.depth.cmp(&a.depth))
        })
}
