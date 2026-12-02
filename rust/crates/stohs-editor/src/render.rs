//! Deterministic CPU rasterizer (`tiny-skia`) for flattening annotations, effects, crop, and beautify.

use stohs_core::image_io::{PixelRect, RgbaImage};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap,
    Point, SpreadMode, Stroke, StrokeDash, Transform,
};

use crate::EditorResult;
use crate::model::{
    Annotation, AnnotationKind, ArrowStyle, BeautifyConfig, BorderStyle, ColorRgba, Point2f, Rect2f,
};
use crate::session::EditorSession;

/// Render the entire `EditorSession` (annotations -> cutouts -> crop -> optional beautify)
/// into a deterministic RGBA8888 `RgbaImage`.
pub fn render_flattened(session: &EditorSession) -> EditorResult<RgbaImage> {
    let base = session.base_image();
    let mut pixmap = rgba_to_pixmap(base)?;

    // 1. Render annotations in z-order.
    for ann in &session.annotations {
        render_annotation(&mut pixmap, ann);
    }

    // 2. Apply cutouts (strip horizontal or vertical slices, or clear cutout blocks).
    let mut current = pixmap_to_rgba(&pixmap)?;
    for cut in &session.cutouts {
        current = apply_cutout(&current, *cut)?;
    }

    // 3. Apply crop if active.
    if let Some(crop_rect) = session.crop {
        current = current.crop(crop_rect)?;
    }

    // 4. Apply Beautify padding + rounded corners + drop shadow + gradient background.
    if session.beautify.enabled {
        current = apply_beautify(&current, &session.beautify)?;
    }

    Ok(current)
}

fn rgba_to_pixmap(img: &RgbaImage) -> EditorResult<Pixmap> {
    let mut pixmap =
        Pixmap::new(img.width, img.height).ok_or_else(|| stohs_core::CoreError::InvalidImage {
            width: img.width,
            height: img.height,
            reason: "failed to allocate tiny-skia pixmap",
        })?;
    // Convert straight RGBA -> premultiplied RGBA required by tiny-skia.
    let dst = pixmap.data_mut();
    for (src, d) in img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = u16::from(src[3]);
        if a == 255 {
            d.copy_from_slice(src);
        } else if a == 0 {
            *d = [0, 0, 0, 0];
        } else {
            d[0] = ((u16::from(src[0]) * a + 127) / 255) as u8;
            d[1] = ((u16::from(src[1]) * a + 127) / 255) as u8;
            d[2] = ((u16::from(src[2]) * a + 127) / 255) as u8;
            d[3] = src[3];
        }
    }
    Ok(pixmap)
}

fn pixmap_to_rgba(pixmap: &Pixmap) -> EditorResult<RgbaImage> {
    let w = pixmap.width();
    let h = pixmap.height();
    let src = pixmap.data();
    let mut rgba = vec![0u8; src.len()];
    for (s, d) in src
        .as_chunks::<4>()
        .0
        .iter()
        .zip(rgba.as_chunks_mut::<4>().0.iter_mut())
    {
        let a = u16::from(s[3]);
        if a == 255 || a == 0 {
            d.copy_from_slice(s);
        } else {
            d[0] = ((u16::from(s[0]) * 255 + a / 2) / a).min(255) as u8;
            d[1] = ((u16::from(s[1]) * 255 + a / 2) / a).min(255) as u8;
            d[2] = ((u16::from(s[2]) * 255 + a / 2) / a).min(255) as u8;
            d[3] = s[3];
        }
    }
    Ok(RgbaImage::from_rgba(w, h, rgba)?)
}

fn skia_color(c: ColorRgba) -> Color {
    Color::from_rgba8(c.r, c.g, c.b, c.a)
}

fn make_stroke(ann: &Annotation) -> Stroke {
    let w = ann.style.stroke_width.clamp(0.5, 200.0);
    let dash = match ann.style.border_style {
        BorderStyle::Solid => None,
        BorderStyle::Dash => StrokeDash::new(vec![w * 3.0, w * 2.0], 0.0),
        BorderStyle::Dot => StrokeDash::new(vec![w, w * 1.5], 0.0),
        BorderStyle::DashDot => StrokeDash::new(vec![w * 3.0, w * 1.5, w, w * 1.5], 0.0),
        BorderStyle::DashDotDot => {
            StrokeDash::new(vec![w * 3.0, w * 1.5, w, w * 1.5, w, w * 1.5], 0.0)
        }
    };
    Stroke {
        width: w,
        dash,
        ..Stroke::default()
    }
}

fn render_annotation(pixmap: &mut Pixmap, ann: &Annotation) {
    match &ann.kind {
        AnnotationKind::Rectangle { rect } => draw_rect(pixmap, ann, *rect),
        AnnotationKind::Ellipse { rect } => draw_ellipse(pixmap, ann, *rect),
        AnnotationKind::Line { start, end } => draw_line(pixmap, ann, *start, *end),
        AnnotationKind::Arrow { start, end } => draw_arrow(pixmap, ann, *start, *end),
        AnnotationKind::Freehand { points } => draw_freehand(pixmap, ann, points),
        AnnotationKind::Highlight { rect } => draw_highlight(pixmap, ann, *rect),
        AnnotationKind::SmartEraser { rect } => draw_smart_eraser(pixmap, *rect),
        AnnotationKind::Blur { rect } => {
            apply_box_blur_region(pixmap, *rect, ann.style.blur_radius)
        }
        AnnotationKind::Pixelate { rect } => {
            apply_pixelate_region(pixmap, *rect, ann.style.pixel_size)
        }
        AnnotationKind::Magnify { rect, ellipse } => {
            apply_magnify_region(pixmap, ann, *rect, *ellipse)
        }
        AnnotationKind::Spotlight { rect, ellipse } => {
            apply_spotlight(pixmap, *rect, *ellipse, ann.style.spotlight_dim_alpha)
        }
        AnnotationKind::Step {
            center,
            radius,
            number,
            tail: _,
        } => draw_step(pixmap, ann, *center, *radius, *number),
        AnnotationKind::Text { rect, text } => draw_text_box(pixmap, ann, *rect, text, false),
        AnnotationKind::SpeechBalloon { rect, text, tail } => {
            if let Some(t) = tail {
                draw_speech_tail(pixmap, ann, *rect, *t);
            }
            draw_text_box(pixmap, ann, *rect, text, true);
        }
        AnnotationKind::CloneStamp {
            src_origin,
            dst_rect,
        } => apply_clone_stamp(pixmap, *src_origin, *dst_rect),
        AnnotationKind::StickerEmoji { rect, label } => {
            draw_text_box(pixmap, ann, *rect, label, false);
        }
        AnnotationKind::OverlayImage {
            rect,
            width,
            height,
            rgba,
        } => draw_overlay_image(pixmap, *rect, *width, *height, rgba),
    }
}

fn rounded_rect_path(r: Rect2f, radius: f32) -> Option<Path> {
    let r = r.normalized();
    if r.width < 0.5 || r.height < 0.5 {
        return None;
    }
    let rad = radius.clamp(0.0, (r.width.min(r.height)) * 0.5);
    if rad <= 0.1 {
        let sk_rect = tiny_skia::Rect::from_xywh(r.x, r.y, r.width, r.height)?;
        return Some(PathBuilder::from_rect(sk_rect));
    }
    let x0 = r.x;
    let y0 = r.y;
    let x1 = r.x + r.width;
    let y1 = r.y + r.height;
    let k = rad * 0.552_284_8;
    let mut pb = PathBuilder::new();
    pb.move_to(x0 + rad, y0);
    pb.line_to(x1 - rad, y0);
    pb.cubic_to(x1 - rad + k, y0, x1, y0 + rad - k, x1, y0 + rad);
    pb.line_to(x1, y1 - rad);
    pb.cubic_to(x1, y1 - rad + k, x1 - rad + k, y1, x1 - rad, y1);
    pb.line_to(x0 + rad, y1);
    pb.cubic_to(x0 + rad - k, y1, x0, y1 - rad + k, x0, y1 - rad);
    pb.line_to(x0, y0 + rad);
    pb.cubic_to(x0, y0 + rad - k, x0 + rad - k, y0, x0 + rad, y0);
    pb.close();
    pb.finish()
}

fn ellipse_path(r: Rect2f) -> Option<Path> {
    let r = r.normalized();
    if r.width < 0.5 || r.height < 0.5 {
        return None;
    }
    let sk_rect = tiny_skia::Rect::from_xywh(r.x, r.y, r.width, r.height)?;
    PathBuilder::from_oval(sk_rect)
}

fn draw_rect(pixmap: &mut Pixmap, ann: &Annotation, rect: Rect2f) {
    let Some(path) = rounded_rect_path(rect, ann.style.corner_radius) else {
        return;
    };
    if ann.style.fill_color.a > 0 {
        let mut paint = Paint::default();
        paint.set_color(skia_color(ann.style.fill_color));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if ann.style.stroke_color.a > 0 && ann.style.stroke_width > 0.0 {
        let mut paint = Paint::default();
        paint.set_color(skia_color(ann.style.stroke_color));
        paint.anti_alias = true;
        let stroke = make_stroke(ann);
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_ellipse(pixmap: &mut Pixmap, ann: &Annotation, rect: Rect2f) {
    let Some(path) = ellipse_path(rect) else {
        return;
    };
    if ann.style.fill_color.a > 0 {
        let mut paint = Paint::default();
        paint.set_color(skia_color(ann.style.fill_color));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if ann.style.stroke_color.a > 0 && ann.style.stroke_width > 0.0 {
        let mut paint = Paint::default();
        paint.set_color(skia_color(ann.style.stroke_color));
        paint.anti_alias = true;
        let stroke = make_stroke(ann);
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}

fn draw_line(pixmap: &mut Pixmap, ann: &Annotation, start: Point2f, end: Point2f) {
    let mut pb = PathBuilder::new();
    pb.move_to(start.x, start.y);
    pb.line_to(end.x, end.y);
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(skia_color(ann.style.stroke_color));
    paint.anti_alias = true;
    let stroke = make_stroke(ann);
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_arrow(pixmap: &mut Pixmap, ann: &Annotation, start: Point2f, end: Point2f) {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let len = (dx * dx + dy * dy).sqrt();
    if len < 0.5 {
        return;
    }
    let ux = dx / len;
    let uy = dy / len;
    let head_len = (ann.style.stroke_width * 4.0).clamp(10.0, len * 0.6);
    let shaft_end = if ann.style.arrow_style == ArrowStyle::Line {
        end
    } else {
        Point2f::new(
            end.x - ux * (head_len * 0.65),
            end.y - uy * (head_len * 0.65),
        )
    };

    draw_line(pixmap, ann, start, shaft_end);
    draw_arrow_head(pixmap, ann, end, ux, uy, head_len);
    if ann.style.arrow_style == ArrowStyle::Double {
        draw_arrow_head(pixmap, ann, start, -ux, -uy, head_len);
    }
}

fn draw_arrow_head(
    pixmap: &mut Pixmap,
    ann: &Annotation,
    tip: Point2f,
    ux: f32,
    uy: f32,
    head_len: f32,
) {
    let px = -uy;
    let py = ux;
    let half_w = head_len * 0.48;
    let base_x = tip.x - ux * head_len;
    let base_y = tip.y - uy * head_len;

    let mut pb = PathBuilder::new();
    pb.move_to(tip.x, tip.y);
    pb.line_to(base_x + px * half_w, base_y + py * half_w);
    if ann.style.arrow_style == ArrowStyle::Modern {
        pb.line_to(
            tip.x - ux * (head_len * 0.72),
            tip.y - uy * (head_len * 0.72),
        );
    }
    pb.line_to(base_x - px * half_w, base_y - py * half_w);
    if ann.style.arrow_style != ArrowStyle::Line {
        pb.close();
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(skia_color(ann.style.stroke_color));
    paint.anti_alias = true;
    if ann.style.arrow_style == ArrowStyle::Line {
        let stroke = make_stroke(ann);
        pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    } else {
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_freehand(pixmap: &mut Pixmap, ann: &Annotation, points: &[Point2f]) {
    if points.len() < 2 {
        return;
    }
    let mut pb = PathBuilder::new();
    pb.move_to(points[0].x, points[0].y);
    for pt in &points[1..] {
        pb.line_to(pt.x, pt.y);
    }
    let Some(path) = pb.finish() else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(skia_color(ann.style.stroke_color));
    paint.anti_alias = true;
    let mut stroke = make_stroke(ann);
    stroke.line_cap = tiny_skia::LineCap::Round;
    stroke.line_join = tiny_skia::LineJoin::Round;
    pixmap.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

fn draw_highlight(pixmap: &mut Pixmap, ann: &Annotation, rect: Rect2f) {
    let r = rect.normalized();
    let Some(sk_rect) = tiny_skia::Rect::from_xywh(r.x, r.y, r.width, r.height) else {
        return;
    };
    let fill = if ann.style.fill_color.a > 0 {
        ann.style.fill_color
    } else {
        ColorRgba::YELLOW_HIGHLIGHT
    };
    let mut paint = Paint::default();
    paint.set_color(skia_color(fill));
    paint.blend_mode = BlendMode::Multiply;
    pixmap.fill_rect(sk_rect, &paint, Transform::identity(), None);
}

fn clamp_pixel_bounds(rect: Rect2f, img_w: u32, img_h: u32) -> Option<(u32, u32, u32, u32)> {
    let r = rect.normalized();
    if r.width < 1.0 || r.height < 1.0 {
        return None;
    }
    let x0 = (r.x.floor().max(0.0) as u32).min(img_w);
    let y0 = (r.y.floor().max(0.0) as u32).min(img_h);
    let x1 = (r.x + r.width).ceil().clamp(0.0, img_w as f32) as u32;
    let y1 = (r.y + r.height).ceil().clamp(0.0, img_h as f32) as u32;
    if x1 <= x0 || y1 <= y0 {
        None
    } else {
        Some((x0, y0, x1, y1))
    }
}

fn draw_smart_eraser(pixmap: &mut Pixmap, rect: Rect2f) {
    let Some((x0, y0, x1, y1)) = clamp_pixel_bounds(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    // Sample top-left border pixel as background fill color (matches ShareX SmartEraser).
    let sample_x = x0.saturating_sub(1);
    let sample_y = y0.saturating_sub(1);
    let idx = ((sample_y * pixmap.width() + sample_x) as usize) * 4;
    let sample = [
        pixmap.data()[idx],
        pixmap.data()[idx + 1],
        pixmap.data()[idx + 2],
        pixmap.data()[idx + 3],
    ];
    let w = pixmap.width() as usize;
    let data = pixmap.data_mut();
    for y in y0 as usize..y1 as usize {
        for x in x0 as usize..x1 as usize {
            let p = (y * w + x) * 4;
            data[p..p + 4].copy_from_slice(&sample);
        }
    }
}

/// Fast separable 2-pass box blur applied strictly inside `rect`.
fn apply_box_blur_region(pixmap: &mut Pixmap, rect: Rect2f, radius: f32) {
    let Some((x0, y0, x1, y1)) = clamp_pixel_bounds(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    let r = (radius.round() as i32).clamp(1, 40);
    let pw = pixmap.width() as usize;
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let mut temp = vec![[0u8; 4]; rw * rh];
    let data = pixmap.data_mut();

    // Horizontal pass inside [x0..x1, y0..y1]
    for ly in 0..rh {
        let gy = y0 as usize + ly;
        for lx in 0..rw {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            let start = (lx as i32 - r).max(0) as usize;
            let end = (lx as i32 + r).min(rw as i32 - 1) as usize;
            for kx in start..=end {
                let p = (gy * pw + (x0 as usize + kx)) * 4;
                for c in 0..4 {
                    sum[c] += u32::from(data[p + c]);
                }
                count += 1;
            }
            for c in 0..4 {
                temp[ly * rw + lx][c] = (sum[c] / count) as u8;
            }
        }
    }

    // Vertical pass
    for ly in 0..rh {
        let gy = y0 as usize + ly;
        let start = (ly as i32 - r).max(0) as usize;
        let end = (ly as i32 + r).min(rh as i32 - 1) as usize;
        for lx in 0..rw {
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for ky in start..=end {
                let px = temp[ky * rw + lx];
                for c in 0..4 {
                    sum[c] += u32::from(px[c]);
                }
                count += 1;
            }
            let p = (gy * pw + (x0 as usize + lx)) * 4;
            for c in 0..4 {
                data[p + c] = (sum[c] / count) as u8;
            }
        }
    }
}

fn apply_pixelate_region(pixmap: &mut Pixmap, rect: Rect2f, block_size: f32) {
    let Some((x0, y0, x1, y1)) = clamp_pixel_bounds(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    let step = (block_size.round() as u32).clamp(2, 128) as usize;
    let pw = pixmap.width() as usize;
    let data = pixmap.data_mut();

    let mut by = y0 as usize;
    while by < y1 as usize {
        let by_end = (by + step).min(y1 as usize);
        let mut bx = x0 as usize;
        while bx < x1 as usize {
            let bx_end = (bx + step).min(x1 as usize);
            let mut sum = [0u32; 4];
            let mut count = 0u32;
            for y in by..by_end {
                for x in bx..bx_end {
                    let p = (y * pw + x) * 4;
                    for c in 0..4 {
                        sum[c] += u32::from(data[p + c]);
                    }
                    count += 1;
                }
            }
            let avg = [
                (sum[0] / count) as u8,
                (sum[1] / count) as u8,
                (sum[2] / count) as u8,
                (sum[3] / count) as u8,
            ];
            for y in by..by_end {
                for x in bx..bx_end {
                    let p = (y * pw + x) * 4;
                    data[p..p + 4].copy_from_slice(&avg);
                }
            }
            bx = bx_end;
        }
        by = by_end;
    }
}

fn apply_magnify_region(pixmap: &mut Pixmap, ann: &Annotation, rect: Rect2f, ellipse: bool) {
    let Some((x0, y0, x1, y1)) = clamp_pixel_bounds(rect, pixmap.width(), pixmap.height()) else {
        return;
    };
    let factor = ann.style.magnify_factor.clamp(1.2, 8.0);
    let pw = pixmap.width() as usize;
    let rw = (x1 - x0) as usize;
    let rh = (y1 - y0) as usize;
    let snapshot = pixmap.data().to_vec();
    let cx = x0 as f32 + (rw as f32) * 0.5;
    let cy = y0 as f32 + (rh as f32) * 0.5;
    let max_sx = (pixmap.width() - 1) as f32;
    let max_sy = (pixmap.height() - 1) as f32;
    let data = pixmap.data_mut();

    for ly in 0..rh {
        let gy = y0 as usize + ly;
        for lx in 0..rw {
            let gx = x0 as usize + lx;
            if ellipse {
                let nx = (gx as f32 + 0.5 - cx) / ((rw as f32) * 0.5);
                let ny = (gy as f32 + 0.5 - cy) / ((rh as f32) * 0.5);
                if nx * nx + ny * ny > 1.0 {
                    continue;
                }
            }
            let sx = (cx + ((gx as f32 + 0.5 - cx) / factor))
                .floor()
                .clamp(0.0, max_sx) as usize;
            let sy = (cy + ((gy as f32 + 0.5 - cy) / factor))
                .floor()
                .clamp(0.0, max_sy) as usize;
            let sp = (sy * pw + sx) * 4;
            let dp = (gy * pw + gx) * 4;
            data[dp..dp + 4].copy_from_slice(&snapshot[sp..sp + 4]);
        }
    }

    if ellipse {
        draw_ellipse(pixmap, ann, rect);
    } else {
        draw_rect(pixmap, ann, rect);
    }
}

fn apply_spotlight(pixmap: &mut Pixmap, rect: Rect2f, ellipse: bool, dim_alpha: u8) {
    let r = rect.normalized();
    let pw = pixmap.width() as usize;
    let ph = pixmap.height() as usize;
    let keep = 1.0 - (f32::from(dim_alpha) / 255.0);
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let rx = (r.width * 0.5).max(0.5);
    let ry = (r.height * 0.5).max(0.5);
    let data = pixmap.data_mut();

    for y in 0..ph {
        for x in 0..pw {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let inside = if ellipse {
                let nx = (fx - cx) / rx;
                let ny = (fy - cy) / ry;
                nx * nx + ny * ny <= 1.0
            } else {
                fx >= r.x && fx <= r.x + r.width && fy >= r.y && fy <= r.y + r.height
            };
            if !inside {
                let p = (y * pw + x) * 4;
                data[p] = ((f32::from(data[p])) * keep) as u8;
                data[p + 1] = ((f32::from(data[p + 1])) * keep) as u8;
                data[p + 2] = ((f32::from(data[p + 2])) * keep) as u8;
            }
        }
    }
}

fn apply_clone_stamp(pixmap: &mut Pixmap, src_origin: Point2f, dst_rect: Rect2f) {
    let Some((x0, y0, x1, y1)) = clamp_pixel_bounds(dst_rect, pixmap.width(), pixmap.height())
    else {
        return;
    };
    let pw = pixmap.width();
    let ph = pixmap.height();
    let snapshot = pixmap.data().to_vec();
    let data = pixmap.data_mut();

    for dy in y0..y1 {
        let sy = (src_origin.y + (dy - y0) as f32).round();
        if sy < 0.0 || sy >= ph as f32 {
            continue;
        }
        let sy = sy as u32;
        for dx in x0..x1 {
            let sx = (src_origin.x + (dx - x0) as f32).round();
            if sx < 0.0 || sx >= pw as f32 {
                continue;
            }
            let sx = sx as u32;
            let sp = ((sy * pw + sx) as usize) * 4;
            let dp = ((dy * pw + dx) as usize) * 4;
            data[dp..dp + 4].copy_from_slice(&snapshot[sp..sp + 4]);
        }
    }
}

fn draw_step(pixmap: &mut Pixmap, ann: &Annotation, center: Point2f, radius: f32, number: u32) {
    let r = Rect2f::new(
        center.x - radius,
        center.y - radius,
        radius * 2.0,
        radius * 2.0,
    );
    let fill = if ann.style.fill_color.a > 0 {
        ann.style.fill_color
    } else {
        ann.style.stroke_color
    };
    if let Some(path) = ellipse_path(r) {
        let mut paint = Paint::default();
        paint.set_color(skia_color(fill));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    let label = ann.style.step_type.format(number);
    draw_bitmap_text_centered(
        pixmap,
        &label,
        center,
        ann.style.text_color,
        (radius * 0.14).max(1.0),
    );
}

fn draw_speech_tail(pixmap: &mut Pixmap, ann: &Annotation, rect: Rect2f, tail: Point2f) {
    let r = rect.normalized();
    let cx = r.x + r.width * 0.5;
    let cy = r.y + r.height * 0.5;
    let dx = tail.x - cx;
    let dy = tail.y - cy;
    let len = (dx * dx + dy * dy).sqrt().max(1.0);
    let px = (-dy / len) * 10.0;
    let py = (dx / len) * 10.0;

    let mut pb = PathBuilder::new();
    pb.move_to(cx + px, cy + py);
    pb.line_to(tail.x, tail.y);
    pb.line_to(cx - px, cy - py);
    pb.close();
    if let Some(path) = pb.finish() {
        let fill = if ann.style.fill_color.a > 0 {
            ann.style.fill_color
        } else {
            ann.style.stroke_color
        };
        let mut paint = Paint::default();
        paint.set_color(skia_color(fill));
        paint.anti_alias = true;
        pixmap.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

fn draw_text_box(
    pixmap: &mut Pixmap,
    ann: &Annotation,
    rect: Rect2f,
    text: &str,
    draw_balloon_fill: bool,
) {
    let r = rect.normalized();
    if draw_balloon_fill || ann.style.fill_color.a > 0 || ann.style.stroke_color.a > 0 {
        let mut style = ann.clone();
        if draw_balloon_fill && style.style.fill_color.a == 0 {
            style.style.fill_color = style.style.stroke_color;
        }
        draw_rect(pixmap, &style, r);
    }
    let center = Point2f::new(r.x + r.width * 0.5, r.y + r.height * 0.5);
    let scale = (ann.style.font_size / 12.0).clamp(1.0, 6.0);
    draw_bitmap_text_centered(pixmap, text, center, ann.style.text_color, scale);
}

fn draw_overlay_image(pixmap: &mut Pixmap, rect: Rect2f, width: u32, height: u32, rgba: &[u8]) {
    if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
        return;
    }
    let Ok(src_img) = RgbaImage::from_rgba(width, height, rgba.to_vec()) else {
        return;
    };
    let Ok(src_pm) = rgba_to_pixmap(&src_img) else {
        return;
    };
    let r = rect.normalized();
    if r.width < 1.0 || r.height < 1.0 {
        return;
    }
    let sx = r.width / (width as f32);
    let sy = r.height / (height as f32);
    let transform = Transform::from_row(sx, 0.0, 0.0, sy, r.x, r.y);
    pixmap.draw_pixmap(
        0,
        0,
        src_pm.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        transform,
        None,
    );
}

fn apply_cutout(img: &RgbaImage, cut: PixelRect) -> EditorResult<RgbaImage> {
    if cut.width == 0 || cut.height == 0 {
        return Ok(img.clone());
    }
    let mut out = img.clone();
    let x0 = cut.x.min(out.width);
    let y0 = cut.y.min(out.height);
    let x1 = cut.x.saturating_add(cut.width).min(out.width);
    let y1 = cut.y.saturating_add(cut.height).min(out.height);
    let w = out.width as usize;
    for y in y0 as usize..y1 as usize {
        for x in x0 as usize..x1 as usize {
            let p = (y * w + x) * 4;
            out.pixels[p..p + 4].copy_from_slice(&[0, 0, 0, 0]);
        }
    }
    Ok(out)
}

fn apply_beautify(img: &RgbaImage, cfg: &BeautifyConfig) -> EditorResult<RgbaImage> {
    let pad = cfg.padding.min(512);
    let out_w = img.width.saturating_add(pad * 2);
    let out_h = img.height.saturating_add(pad * 2);
    let mut canvas =
        Pixmap::new(out_w, out_h).ok_or_else(|| stohs_core::CoreError::InvalidImage {
            width: out_w,
            height: out_h,
            reason: "failed to allocate beautify canvas",
        })?;

    if let Some(bg_rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, out_w as f32, out_h as f32)
        && let Some(shader) = LinearGradient::new(
            Point::from_xy(0.0, 0.0),
            Point::from_xy(out_w as f32, out_h as f32),
            vec![
                GradientStop::new(0.0, skia_color(cfg.bg_color_start)),
                GradientStop::new(1.0, skia_color(cfg.bg_color_end)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        )
    {
        let paint = Paint {
            shader,
            ..Paint::default()
        };
        canvas.fill_rect(bg_rect, &paint, Transform::identity(), None);
    }

    // Soft drop shadow
    if cfg.shadow_alpha > 0
        && let Some(shadow_path) = rounded_rect_path(
            Rect2f::new(
                pad as f32,
                (pad as i32 + cfg.shadow_offset_y) as f32,
                img.width as f32,
                img.height as f32,
            ),
            cfg.corner_radius,
        )
    {
        let mut paint = Paint::default();
        paint.set_color(Color::from_rgba8(0, 0, 0, cfg.shadow_alpha));
        paint.anti_alias = true;
        canvas.fill_path(
            &shadow_path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }

    let fg = rgba_to_pixmap(img)?;
    canvas.draw_pixmap(
        pad as i32,
        pad as i32,
        fg.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        None,
    );
    pixmap_to_rgba(&canvas)
}

// Built-in minimal 5x7 ASCII bitmap glyphs so step numbers & basic labels always render
// deterministically even in headless environments without external system fonts.
fn draw_bitmap_text_centered(
    pixmap: &mut Pixmap,
    text: &str,
    center: Point2f,
    color: ColorRgba,
    scale: f32,
) {
    if text.is_empty() || color.a == 0 {
        return;
    }
    let s = scale.round().clamp(1.0, 8.0) as i32;
    let char_w = 6 * s;
    let total_w = (text.chars().count() as i32) * char_w;
    let start_x = center.x.round() as i32 - total_w / 2;
    let start_y = center.y.round() as i32 - (7 * s) / 2;

    let mut paint = Paint::default();
    paint.set_color(skia_color(color));
    for (ci, ch) in text.chars().enumerate() {
        let rows = glyph_5x7(ch);
        let gx = start_x + (ci as i32) * char_w;
        for (ry, bits) in rows.iter().enumerate() {
            for rx in 0..5 {
                if (bits >> (4 - rx)) & 1 == 1 {
                    let px = (gx + rx * s) as f32;
                    let py = (start_y + (ry as i32) * s) as f32;
                    if let Some(rect) = tiny_skia::Rect::from_xywh(px, py, s as f32, s as f32) {
                        pixmap.fill_rect(rect, &paint, Transform::identity(), None);
                    }
                }
            }
        }
    }
}

fn glyph_5x7(ch: char) -> [u8; 7] {
    match ch.to_ascii_uppercase() {
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x06, 0x08, 0x10, 0x1F],
        '3' => [0x1F, 0x02, 0x04, 0x06, 0x01, 0x11, 0x0E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        ' ' => [0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
        _ => [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F],
    }
}
