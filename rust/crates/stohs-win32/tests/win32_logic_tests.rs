#![allow(clippy::unwrap_used, clippy::expect_used)]

use proptest::prelude::*;
use stohs_core::config::RegionCaptureOptions;
use stohs_win32::overlay_state::{
    HoverAnimation, MagnifierLayout, OverlayReuseGate, RegionInteractionState, RegionOutcome,
    ScreenPoint, ScreenRect, marching_ants_dash_offset,
};
use stohs_win32::window_hit_test::{
    HitTestEngine, NativeRectKind, UiaControlEntry, WindowRectEntry,
};

#[test]
fn marching_ants_matches_v21_15px_per_sec_clockwise_spec() {
    assert_eq!(marching_ants_dash_offset(0.5, false), 0.0);
    let o0 = marching_ants_dash_offset(0.0, true);
    let o1 = marching_ants_dash_offset(0.18, true);
    assert!((o0 - o1).abs() > 0.1, "ants phase must advance over 180ms");
    // Period 10px at -15px/s => 2/3 s repeats
    let o_period = marching_ants_dash_offset(2.0 / 3.0, true);
    assert!((o0 - o_period).abs() < 1e-4);
}

#[test]
fn hover_animation_first_hover_is_instant_then_200ms_linear_and_instant_clear() {
    let mut anim = HoverAnimation::default();
    let r1 = ScreenRect::new(100, 100, 200, 100);
    let r2 = ScreenRect::new(300, 200, 400, 300);
    let r3 = ScreenRect::new(500, 400, 100, 100);

    // First hover -> instant, no animation
    anim.set_target(Some(r1), 0.0, true);
    assert!(!anim.is_active());
    assert_eq!(anim.sample(0.0), Some(r1));

    // Second hover -> 200ms linear interpolation
    anim.set_target(Some(r2), 100.0, true);
    assert!(anim.is_active());
    let mid = anim.sample(200.0).unwrap();
    assert_eq!(mid, ScreenRect::new(200, 150, 300, 200));

    // Interrupt mid-flight at 50% -> starts smoothly from `mid`
    anim.set_target(Some(r3), 200.0, true);
    let quarter = anim.sample(300.0).unwrap();
    assert_eq!(quarter, ScreenRect::new(350, 275, 200, 150));

    // Complete
    assert_eq!(anim.sample(400.0), Some(r3));
    assert!(!anim.is_active());

    // Leave window -> clears instantly
    anim.set_target(None, 410.0, true);
    assert_eq!(anim.sample(410.0), None);
    assert!(!anim.is_active());
}

#[test]
fn magnifier_wheel_steps_and_edge_flip_behave_like_v21() {
    let mut mag = MagnifierLayout::from_options(&RegionCaptureOptions::default());
    assert_eq!(mag.pixel_count, 15);
    assert_eq!(mag.box_size(), 150);

    mag.on_mouse_wheel(120);
    assert_eq!(mag.pixel_count, 17);
    for _ in 0..20 {
        mag.on_mouse_wheel(120);
    }
    assert_eq!(mag.pixel_count, MagnifierLayout::MAX_PIXEL_COUNT);

    // Step down to minimum and then hide
    mag.pixel_count = 5;
    mag.on_mouse_wheel(-120);
    assert_eq!(mag.pixel_count, 3);
    assert!(mag.visible);
    mag.on_mouse_wheel(-120);
    assert!(!mag.visible);

    // Wheel up revives at minimum
    mag.on_mouse_wheel(120);
    assert!(mag.visible);
    assert_eq!(mag.pixel_count, 3);

    // Placement near bottom-right flips onto opposite side of cursor inside monitor
    let monitor = ScreenRect::new(0, 0, 1920, 1200);
    let mag_full = MagnifierLayout::from_options(&RegionCaptureOptions::default());
    let (m_rect, info_rect) =
        mag_full.place(ScreenPoint::new(1900, 1180), monitor, Some((120, 24)));
    assert!(m_rect.right() <= monitor.right());
    assert!(info_rect.unwrap().bottom() <= monitor.bottom());
    assert!(m_rect.x < 1900);
    assert!(m_rect.y < 1180);
}

#[test]
fn magnifier_stays_clear_of_the_toolbar_and_selected_region() {
    let monitor = ScreenRect::new(-375, -120, 375, 540);
    let toolbar = ScreenRect::new(-360, -108, 340, 70);
    let selection = ScreenRect::new(-345, 52, 243, 120);
    let mag = MagnifierLayout::from_options(&RegionCaptureOptions::default());
    for cursor in [ScreenPoint::new(-275, -117), ScreenPoint::new(-235, 106)] {
        let (lens, info) = mag
            .place_clear(cursor, monitor, Some((195, 40)), &[toolbar, selection])
            .expect("room for the magnifier");
        for part in [lens, info.unwrap()] {
            assert!(monitor.contains_rect(part));
            assert!(!part.contains_point(cursor));
            assert!(!part.intersect(toolbar).is_valid());
            assert!(!part.intersect(selection).is_valid());
        }
    }
    assert!(
        mag.place_clear(ScreenPoint::new(-200, 100), monitor, None, &[monitor])
            .is_none()
    );
}

#[test]
fn area_label_places_above_or_inside_top_edge() {
    let bounds = ScreenRect::new(0, 0, 1920, 1200);
    let p1 =
        MagnifierLayout::place_area_label(ScreenRect::new(100, 100, 300, 200), 120, 22, bounds);
    assert_eq!(p1, ScreenPoint::new(100, 72));

    let p2 = MagnifierLayout::place_area_label(ScreenRect::new(100, 2, 300, 200), 120, 22, bounds);
    assert_eq!(p2, ScreenPoint::new(100, 8));

    assert_eq!(
        MagnifierLayout::format_area_label(
            ScreenRect::new(110, 220, 301, 201),
            ScreenPoint::new(10, 20)
        ),
        "301 × 201 px  ·  X 100  Y 200"
    );
}

#[test]
fn overlay_reuse_gate_checks_bounds_scaling_and_env() {
    assert!(OverlayReuseGate::is_reuse_enabled(None));
    assert!(OverlayReuseGate::is_reuse_enabled(Some("1")));
    assert!(!OverlayReuseGate::is_reuse_enabled(Some("0")));

    let gate = OverlayReuseGate {
        screen_bounds: ScreenRect::new(0, 0, 1920, 1200),
        scaling: 1.25,
        idle_trim_secs: 60,
    };
    assert!(gate.can_reuse_for(ScreenRect::new(0, 0, 1920, 1200), 1.25));
    assert!(!gate.can_reuse_for(ScreenRect::new(0, 0, 2560, 1440), 1.25));
    assert!(!gate.can_reuse_for(ScreenRect::new(0, 0, 1920, 1200), 1.50));
}

#[test]
fn region_interaction_click_drag_escape_and_modifiers() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let hovered = ScreenRect::new(10, 80, 272, 39);

    // Click without drag (< 4px) selects hovered control
    let mut state = RegionInteractionState::new(vscreen, true, false);
    state.on_pointer_down(ScreenPoint::new(50, 95), Some(hovered));
    state.on_pointer_move(ScreenPoint::new(52, 96), false, false);
    assert_eq!(
        state.on_pointer_up(ScreenPoint::new(52, 96)),
        Some(RegionOutcome::Captured {
            regions: vec![hovered]
        })
    );

    // Drag 300x200 => 301x201 capture
    let mut drag = RegionInteractionState::new(vscreen, true, false);
    drag.on_pointer_down(ScreenPoint::new(100, 100), Some(hovered));
    drag.on_pointer_move(ScreenPoint::new(400, 300), false, false);
    assert_eq!(
        drag.on_pointer_up(ScreenPoint::new(400, 300)),
        Some(RegionOutcome::Captured {
            regions: vec![ScreenRect::new(100, 100, 301, 201)]
        })
    );

    // Escape cancels cleanly
    let mut esc = RegionInteractionState::new(vscreen, true, false);
    esc.on_pointer_down(ScreenPoint::new(100, 100), None);
    esc.on_pointer_move(ScreenPoint::new(250, 250), false, false);
    assert_eq!(esc.on_escape(), RegionOutcome::Cancelled);
    assert!(esc.active_selection.is_none());

    // Shift locks 1:1 square
    let mut sq = RegionInteractionState::new(vscreen, false, false);
    sq.on_pointer_down(ScreenPoint::new(100, 100), None);
    let r = sq
        .on_pointer_move(ScreenPoint::new(180, 130), false, true)
        .unwrap();
    assert_eq!(r.width, r.height);
    assert_eq!(r.width, 81);

    // Multi-region accumulates then commits on Enter, or pops on RightClick
    let mut multi = RegionInteractionState::new(vscreen, false, true);
    multi.on_pointer_down(ScreenPoint::new(10, 10), None);
    multi.on_pointer_move(ScreenPoint::new(50, 50), false, false);
    assert!(multi.on_pointer_up(ScreenPoint::new(50, 50)).is_none());
    multi.on_pointer_down(ScreenPoint::new(100, 100), None);
    multi.on_pointer_move(ScreenPoint::new(150, 150), false, false);
    assert!(multi.on_pointer_up(ScreenPoint::new(150, 150)).is_none());
    assert_eq!(multi.regions.len(), 2);
    assert!(multi.on_right_click().is_none()); // pops 2nd region
    assert_eq!(
        multi.on_enter(),
        Some(RegionOutcome::Captured {
            regions: vec![ScreenRect::new(10, 10, 41, 41)]
        })
    );
}

#[test]
fn region_capture_ends_at_release_when_the_last_move_is_coalesced() {
    let desktop = ScreenRect::new(-2560, -129, 5120, 1569);
    let mut state = RegionInteractionState::new(desktop, true, false);
    state.on_pointer_down(ScreenPoint::new(-100, 413), None);
    state.on_pointer_move(ScreenPoint::new(69, 516), false, false);

    assert_eq!(
        state.on_pointer_up(ScreenPoint::new(99, 534)),
        Some(RegionOutcome::Captured {
            regions: vec![ScreenRect::new(-100, 413, 200, 122)]
        })
    );
}

#[test]
fn hit_test_enforces_child_hwnd_priority_and_titlebar_uia_guard() {
    let hwnd: isize = 0x1001;
    let top_rect = ScreenRect::new(100, 100, 1125, 878);
    let client_rect = ScreenRect::new(100, 138, 1125, 840);
    let native_child = ScreenRect::new(600, 300, 200, 120);

    let mut engine = HitTestEngine::new(vec![
        WindowRectEntry {
            hwnd: 0x2002,
            top_level_hwnd: hwnd,
            rect: native_child,
            kind: NativeRectKind::ChildControl,
            title: "Child".into(),
            process_name: "app".into(),
        },
        WindowRectEntry {
            hwnd,
            top_level_hwnd: hwnd,
            rect: client_rect,
            kind: NativeRectKind::ClientArea,
            title: "Stohs".into(),
            process_name: "Stohs".into(),
        },
        WindowRectEntry {
            hwnd,
            top_level_hwnd: hwnd,
            rect: top_rect,
            kind: NativeRectKind::TopLevelWindow,
            title: "Stohs".into(),
            process_name: "Stohs".into(),
        },
    ]);

    let nav_btn = ScreenRect::new(108, 150, 272, 39);
    let close_caption_btn = ScreenRect::new(1179, 100, 46, 38); // inside title bar (y=100..138)
    engine.insert_uia_cache(
        hwnd,
        Some(client_rect),
        top_rect,
        vec![
            UiaControlEntry {
                bounds: nav_btn,
                target: nav_btn,
                depth: 4,
            },
            UiaControlEntry {
                bounds: close_caption_btn,
                target: close_caption_btn,
                depth: 3,
            },
            // Overlapping UIA entry inside native child -> native child must win
            UiaControlEntry {
                bounds: ScreenRect::new(610, 310, 50, 50),
                target: ScreenRect::new(610, 310, 50, 50),
                depth: 5,
            },
        ],
    );

    // 1. Hovering nav button inside client area -> UIA control wins (272x39)
    let hit_nav = engine
        .hit_test(ScreenPoint::new(150, 165), true, true)
        .unwrap();
    assert_eq!(hit_nav.rect, nav_btn);

    // 2. Hovering title-bar caption button -> whole window (1125x878), NEVER caption button!
    let hit_title = engine
        .hit_test(ScreenPoint::new(1200, 115), true, true)
        .unwrap();
    assert_eq!(hit_title.rect, top_rect);
    assert_eq!(hit_title.kind, NativeRectKind::TopLevelWindow);

    // 3. Hovering inside native child HWND -> native child wins over smaller UIA inside it
    let hit_child = engine
        .hit_test(ScreenPoint::new(620, 320), true, true)
        .unwrap();
    assert_eq!(hit_child.rect, native_child);

    // 4. DetectControls = false -> whole client/window only
    let hit_no_ctrl = engine
        .hit_test(ScreenPoint::new(620, 320), true, false)
        .unwrap();
    assert_eq!(hit_no_ctrl.rect, client_rect);

    // 5. DetectWindows = false -> None
    assert!(
        engine
            .hit_test(ScreenPoint::new(150, 165), false, true)
            .is_none()
    );
}

proptest! {
    #[test]
    fn prop_magnifier_always_stays_within_monitor_bounds(
        cx in 0i32..3840,
        cy in 0i32..2160,
    ) {
        let monitor = ScreenRect::new(0, 0, 3840, 2160);
        let mag = MagnifierLayout::from_options(&RegionCaptureOptions::default());
        let (mr, ir) = mag.place(ScreenPoint::new(cx, cy), monitor, Some((140, 30)));
        prop_assert!(monitor.contains_rect(mr));
        prop_assert!(monitor.contains_rect(ir.unwrap()));
    }
}

#[test]
fn screen_rect_from_ltrb_and_intersect_handle_negative_multimonitor_coords() {
    let left_mon = ScreenRect::from_ltrb(-1920, 0, 0, 1080);
    assert_eq!(left_mon, ScreenRect::new(-1920, 0, 1920, 1080));
    assert!(left_mon.contains_point(ScreenPoint::new(-500, 500)));
    assert!(!left_mon.contains_point(ScreenPoint::new(0, 500)));

    let local = ScreenRect::new(-1820, 100, 200, 150)
        .to_local_pixel_rect(ScreenPoint::new(-1920, 0))
        .unwrap();
    assert_eq!(local.x, 100);
    assert_eq!(local.y, 100);
    assert_eq!((local.width, local.height), (200, 150));
}

#[test]
fn screen_rect_empty_and_disjoint_intersection_return_zero_area() {
    assert!(!ScreenRect::EMPTY.is_valid());
    assert_eq!(ScreenRect::EMPTY.area(), 0);
    let a = ScreenRect::new(0, 0, 100, 100);
    let b = ScreenRect::new(200, 200, 50, 50);
    assert_eq!(a.intersect(b), ScreenRect::EMPTY);
}

#[test]
fn monitor_info_scale_factor_handles_fractional_and_low_dpi() {
    let m100 = stohs_win32::overlay_state::MonitorInfo {
        bounds: ScreenRect::new(0, 0, 1920, 1080),
        work_area: ScreenRect::new(0, 0, 1920, 1040),
        dpi_x: 96,
        primary: true,
    };
    assert!((m100.scale_factor() - 1.0).abs() < 0.001);

    let m125 = stohs_win32::overlay_state::MonitorInfo { dpi_x: 120, ..m100 };
    assert!((m125.scale_factor() - 1.25).abs() < 0.001);

    let m_zero = stohs_win32::overlay_state::MonitorInfo { dpi_x: 0, ..m100 };
    assert!((m_zero.scale_factor() - 1.0).abs() < 0.001);
}

#[test]
fn hover_animation_disabled_snaps_immediately_without_interpolating() {
    let mut anim = HoverAnimation::default();
    let r1 = ScreenRect::new(0, 0, 100, 100);
    let r2 = ScreenRect::new(500, 500, 200, 200);
    anim.set_target(Some(r1), 0.0, false);
    anim.set_target(Some(r2), 10.0, false);
    assert!(!anim.is_active());
    assert_eq!(anim.sample(50.0), Some(r2));
}

#[test]
fn hover_animation_same_target_is_noop() {
    let mut anim = HoverAnimation::default();
    let r1 = ScreenRect::new(10, 10, 100, 100);
    anim.set_target(Some(r1), 0.0, true);
    anim.set_target(Some(r1), 50.0, true);
    assert!(!anim.is_active());
}

#[test]
fn region_interaction_ctrl_translates_origin_during_drag() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let mut state = RegionInteractionState::new(vscreen, true, false);
    state.on_pointer_down(ScreenPoint::new(100, 100), None);
    state.on_pointer_move(ScreenPoint::new(150, 150), false, false);
    let sel = state
        .on_pointer_move(ScreenPoint::new(170, 160), true, false)
        .unwrap();
    assert_eq!(sel, ScreenRect::new(120, 110, 51, 51));
}

#[test]
fn region_interaction_tiny_drag_without_hover_clears_selection() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let mut state = RegionInteractionState::new(vscreen, true, false);
    state.on_pointer_down(ScreenPoint::new(100, 100), None);
    state.on_pointer_move(ScreenPoint::new(102, 102), false, false);
    assert!(state.on_pointer_up(ScreenPoint::new(102, 102)).is_none());
    assert!(state.active_selection.is_none());
}

#[test]
fn region_interaction_below_minimum_5x5_drag_is_rejected() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let mut state = RegionInteractionState::new(vscreen, true, false);
    state.on_pointer_down(ScreenPoint::new(100, 100), None);
    state.on_pointer_move(ScreenPoint::new(104, 101), false, false); // 5x2 -> height < 5
    assert!(state.on_pointer_up(ScreenPoint::new(104, 101)).is_none());
}

#[test]
fn region_interaction_right_click_cancels_when_empty_or_clears_active_first() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let mut state = RegionInteractionState::new(vscreen, false, false);
    state.on_pointer_down(ScreenPoint::new(100, 100), None);
    state.on_pointer_move(ScreenPoint::new(200, 200), false, false);
    state.on_pointer_up(ScreenPoint::new(200, 200));
    assert!(state.active_selection.is_some());
    assert!(state.on_right_click().is_none()); // clears selection first
    assert!(state.active_selection.is_none());
    assert_eq!(state.on_right_click(), Some(RegionOutcome::Cancelled));
}

#[test]
fn region_interaction_enter_commits_single_non_quick_selection() {
    let vscreen = ScreenRect::new(0, 0, 1920, 1200);
    let mut state = RegionInteractionState::new(vscreen, false, false);
    state.on_pointer_down(ScreenPoint::new(50, 60), None);
    state.on_pointer_move(ScreenPoint::new(150, 160), false, false);
    assert!(state.on_pointer_up(ScreenPoint::new(150, 160)).is_none());
    assert_eq!(
        state.on_enter(),
        Some(RegionOutcome::Captured {
            regions: vec![ScreenRect::new(50, 60, 101, 101)]
        })
    );
}

#[test]
fn region_keyboard_resize_stays_inside_the_virtual_desktop() {
    let bounds = ScreenRect::new(-200, -100, 300, 220);
    let mut state = RegionInteractionState::new(bounds, false, false);
    state.on_pointer_down(ScreenPoint::new(80, 90), None);
    state.on_pointer_move(ScreenPoint::new(90, 100), false, false);
    state.on_pointer_up(ScreenPoint::new(90, 100));

    state.nudge_selection(500, 500, true);
    assert_eq!(
        state.active_selection,
        Some(ScreenRect::new(80, 90, 20, 30))
    );
    state.nudge_selection(-1, -1, false);
    assert_eq!(
        state.on_enter(),
        Some(RegionOutcome::Captured {
            regions: vec![ScreenRect::new(79, 89, 20, 30)]
        })
    );

    state.active_selection = Some(ScreenRect::new(99, 119, 1, 1));
    state.nudge_selection(1, 1, true);
    assert_eq!(state.active_selection, Some(ScreenRect::new(99, 119, 1, 1)));
}

#[test]
fn region_interaction_enter_on_empty_returns_none() {
    let state = RegionInteractionState::new(ScreenRect::new(0, 0, 800, 600), true, false);
    assert!(state.on_enter().is_none());
}

#[test]
fn magnifier_odd_pixel_count_enforced_from_even_option() {
    let opts = RegionCaptureOptions {
        magnifier_pixel_count: 14,
        ..Default::default()
    };
    let mag = MagnifierLayout::from_options(&opts);
    assert_eq!(mag.pixel_count, 15);
}

#[test]
fn magnifier_place_without_info_panel() {
    let monitor = ScreenRect::new(0, 0, 1920, 1200);
    let mag = MagnifierLayout::from_options(&RegionCaptureOptions::default());
    let (mr, ir) = mag.place(ScreenPoint::new(100, 100), monitor, None);
    assert!(ir.is_none());
    assert_eq!(mr, ScreenRect::new(110, 110, 150, 150));
}

#[test]
fn hit_test_respects_z_order_front_window_occluding_back_window() {
    let front = WindowRectEntry {
        hwnd: 1,
        top_level_hwnd: 1,
        rect: ScreenRect::new(100, 100, 300, 300),
        kind: NativeRectKind::TopLevelWindow,
        title: "Front".into(),
        process_name: "front".into(),
    };
    let back = WindowRectEntry {
        hwnd: 2,
        top_level_hwnd: 2,
        rect: ScreenRect::new(50, 50, 500, 500),
        kind: NativeRectKind::TopLevelWindow,
        title: "Back".into(),
        process_name: "back".into(),
    };
    let engine = HitTestEngine::new(vec![front.clone(), back.clone()]);
    assert_eq!(
        engine
            .hit_test(ScreenPoint::new(200, 200), true, true)
            .unwrap()
            .hwnd,
        1
    );
    assert_eq!(
        engine
            .hit_test(ScreenPoint::new(60, 60), true, true)
            .unwrap()
            .hwnd,
        2
    );
}

#[test]
fn hit_test_picks_smallest_overlapping_uia_control() {
    let hwnd = 42;
    let win_rect = ScreenRect::new(0, 0, 800, 600);
    let mut engine = HitTestEngine::new(vec![WindowRectEntry {
        hwnd,
        top_level_hwnd: hwnd,
        rect: win_rect,
        kind: NativeRectKind::TopLevelWindow,
        title: "App".into(),
        process_name: "app".into(),
    }]);
    let outer_panel = ScreenRect::new(10, 10, 400, 400);
    let inner_button = ScreenRect::new(20, 20, 100, 32);
    engine.insert_uia_cache(
        hwnd,
        None,
        win_rect,
        vec![
            UiaControlEntry {
                bounds: outer_panel,
                target: outer_panel,
                depth: 2,
            },
            UiaControlEntry {
                bounds: inner_button,
                target: inner_button,
                depth: 3,
            },
        ],
    );
    let hit = engine
        .hit_test(ScreenPoint::new(40, 30), true, true)
        .unwrap();
    assert_eq!(hit.rect, inner_button);
}

#[test]
fn hit_test_uia_cache_filters_sub_5px_controls_and_clips_to_client() {
    let hwnd = 99;
    let top = ScreenRect::new(0, 0, 800, 600);
    let client = ScreenRect::new(0, 40, 800, 560);
    let mut engine = HitTestEngine::new(vec![
        WindowRectEntry {
            hwnd,
            top_level_hwnd: hwnd,
            rect: client,
            kind: NativeRectKind::ClientArea,
            title: "App".into(),
            process_name: "app".into(),
        },
        WindowRectEntry {
            hwnd,
            top_level_hwnd: hwnd,
            rect: top,
            kind: NativeRectKind::TopLevelWindow,
            title: "App".into(),
            process_name: "app".into(),
        },
    ]);
    engine.insert_uia_cache(
        hwnd,
        Some(client),
        top,
        vec![UiaControlEntry {
            bounds: ScreenRect::new(50, 50, 3, 3), // too small (<5)
            target: ScreenRect::new(50, 50, 3, 3),
            depth: 4,
        }],
    );
    let hit = engine
        .hit_test(ScreenPoint::new(51, 51), true, true)
        .unwrap();
    assert_eq!(hit.rect, client);
}

proptest! {
    #[test]
    fn prop_screen_rect_from_points_always_contains_both_endpoints(
        x1 in -4000i32..4000,
        y1 in -4000i32..4000,
        x2 in -4000i32..4000,
        y2 in -4000i32..4000,
    ) {
        let a = ScreenPoint::new(x1, y1);
        let b = ScreenPoint::new(x2, y2);
        let r = ScreenRect::from_points(a, b);
        prop_assert!(r.is_valid());
        prop_assert!(r.contains_point(a));
        prop_assert!(r.contains_point(b));
    }
}

#[test]
fn embedded_brand_icons_have_all_multi_resolution_png_entries() {
    use stohs_win32::icons::{
        STOHS_COLOR_ICO, STOHS_WHITE_ICO, parse_ico_widths, select_ico_entry,
    };

    let expected_widths = [16, 20, 24, 32, 48, 64, 128, 256];
    for ico in [STOHS_COLOR_ICO, STOHS_WHITE_ICO] {
        let entries = parse_ico_widths(ico).expect("valid ICO directory");
        let widths: Vec<u32> = entries.iter().map(|(w, _)| *w).collect();
        assert_eq!(widths, expected_widths);
        for w in expected_widths {
            let slice = select_ico_entry(ico, w as i32).expect("matching ICO entry");
            assert!(
                slice.starts_with(b"\x89PNG\r\n\x1a\n"),
                "expected PNG payload at {w}px"
            );
        }
        // Fallback above 256 or non-exact size picks nearest valid entry
        assert!(select_ico_entry(ico, 22).is_some());
        assert!(select_ico_entry(ico, 512).is_some());
    }
    assert!(select_ico_entry(&[0, 1, 2], 16).is_none());
}

#[test]
fn contact_icons_keep_the_same_transparent_silhouette_on_both_themes() {
    use stohs_core::image_io::decode_png;
    use stohs_win32::icons::{STOHS_COLOR_ICO, STOHS_WHITE_ICO, select_ico_entry};

    for size in [16, 20, 24, 32, 48, 64, 128, 256] {
        let decode = |bytes: &[u8]| {
            let png = select_ico_entry(bytes, size).expect("missing Contact size");
            let image = decode_png(png).expect("invalid Contact PNG");
            assert_eq!((image.width, image.height), (size as u32, size as u32));
            image.pixels
        };
        let black = decode(STOHS_COLOR_ICO);
        let white = decode(STOHS_WHITE_ICO);
        assert!(
            black
                .iter()
                .skip(3)
                .step_by(4)
                .eq(white.iter().skip(3).step_by(4))
        );
        let side = size as usize;
        let alpha = |x: usize, y: usize| black[4 * ((y * side / 100) * side + x * side / 100) + 3];
        assert!(alpha(85, 20) < 10, "unexpected background at {size}px");
        assert!(alpha(85, 85) > 200, "missing copy at {size}px");
        assert!(alpha(45, 45) > 200, "missing original at {size}px");
    }
}
