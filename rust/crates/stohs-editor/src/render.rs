//! Deterministic CPU rasterizer (`tiny-skia`) for flattening annotations, effects, crop, and beautify.

use std::cell::RefCell;

use parley::{
    Alignment, AlignmentOptions, FontContext, GenericFamily, LayoutContext, PositionedLayoutItem,
    StyleProperty,
};
use skrifa::{
    FontRef, GlyphId, MetadataProvider,
    instance::Size,
    outline::{DrawSettings, OutlinePen},
};
use stohs_core::image_effects::PreparedPhotoAdjustment;
use stohs_core::image_io::{MAX_IMAGE_BYTES, MAX_IMAGE_DIM, RgbaImage};
use tiny_skia::{
    BlendMode, Color, FillRule, GradientStop, LinearGradient, Mask, Paint, Path, PathBuilder,
    Pixmap, Point, SpreadMode, Stroke, StrokeDash, Transform,
};

use crate::EditorResult;
use crate::model::{
    Annotation, AnnotationKind, AnnotationStyle, ArrowStyle, BeautifyConfig, BorderStyle,
    ColorRgba, Point2f, Rect2f,
};
use crate::photo_project::{PhotoBlendMode, mask_pixel_coverage, selection_coverage};
use crate::session::EditorSession;

/// Render the entire `EditorSession` (annotations -> crop -> optional beautify)
/// into a deterministic RGBA8888 `RgbaImage`.
pub fn render_flattened(session: &EditorSession) -> EditorResult<RgbaImage> {
    render_with_photo_preview(session, None)
}

/// Render an optional base-layer adjustment preview without changing the document.
pub fn render_with_photo_preview(
    session: &EditorSession,
    preview: Option<&PreparedPhotoAdjustment>,
) -> EditorResult<RgbaImage> {
    let base = session.base_image();
    let photo = session.photo_project();
    if preview.is_none()
        && photo.is_none()
        && session.annotations.is_empty()
        && !session.beautify.enabled
    {
        return match session.crop {
            Some(rect) => Ok(base.crop(rect)?),
            None => Ok(base.clone()),
        };
    }
    let mut pixmap = if let Some(project) = photo {
        let mut canvas = Pixmap::new(project.width, project.height).ok_or(
            stohs_core::CoreError::InvalidImage {
                width: project.width,
                height: project.height,
                reason: "failed to allocate photo project canvas",
            },
        )?;
        draw_photo_layers(
            &mut canvas,
            project,
            0..project.layers.len(),
            preview,
            MAX_IMAGE_BYTES,
        )?;
        canvas
    } else {
        rgba_to_pixmap(
            base,
            preview.map(|preview| (preview, session.photo_selection.as_deref(), [0, 0])),
        )?
    };

    // 1. Render annotations in z-order.
    for ann in &session.annotations {
        render_annotation(&mut pixmap, ann);
    }

    let mut current = pixmap_to_rgba(&pixmap)?;
    if let Some(crop_rect) = session.crop {
        current = current.crop(crop_rect)?;
    }

    // Apply Beautify padding + rounded corners + drop shadow + gradient background.
    if session.beautify.enabled {
        current = apply_beautify(&current, &session.beautify)?;
    }

    Ok(current)
}

fn draw_photo_layers(
    canvas: &mut Pixmap,
    project: &crate::photo_project::PhotoProject,
    range: std::ops::Range<usize>,
    preview: Option<&PreparedPhotoAdjustment>,
    buffer_budget: usize,
) -> EditorResult<()> {
    let mut index = range.start;
    while index < range.end {
        let layer = &project.layers[index];
        let end = if layer.is_group() {
            project.subtree_end(index)
        } else {
            index + 1
        };
        if layer.visible && layer.opacity > 0.0 {
            let paint = tiny_skia::PixmapPaint {
                opacity: layer.opacity,
                blend_mode: layer_blend_mode(layer.blend_mode),
                ..Default::default()
            };
            let mask = layer.mask.as_deref().filter(|_| layer.mask_enabled);
            if let Some(image) = layer.image.as_deref() {
                let adjustment = preview
                    .filter(|_| index == project.active)
                    .map(|preview| (preview, project.selection.as_deref(), [layer.x, layer.y]));
                if i64::from(layer.x) + i64::from(image.width) > 0
                    && i64::from(layer.y) + i64::from(image.height) > 0
                    && i64::from(layer.x) < i64::from(project.width)
                    && i64::from(layer.y) < i64::from(project.height)
                {
                    let mut source = rgba_to_pixmap(image, adjustment)?;
                    if let Some(mask) = mask {
                        apply_layer_mask(&mut source, layer.x, layer.y, mask);
                    }
                    canvas.draw_pixmap(
                        layer.x,
                        layer.y,
                        source.as_ref(),
                        &paint,
                        Transform::identity(),
                        None,
                    );
                }
            } else if index + 1 < end {
                let pass_through = layer.blend_mode == PhotoBlendMode::PassThrough;
                if pass_through && mask.is_none() && layer.opacity == 1.0 {
                    draw_photo_layers(canvas, project, index + 1..end, preview, buffer_budget)?;
                } else {
                    let cost = canvas.data().len();
                    let error = || stohs_core::CoreError::InvalidImage {
                        width: project.width,
                        height: project.height,
                        reason: "nested layer compositing exceeds the image memory limit",
                    };
                    let left = buffer_budget.checked_sub(cost).ok_or_else(error)?;
                    let mut content = if pass_through {
                        canvas.clone()
                    } else {
                        Pixmap::new(project.width, project.height).ok_or_else(error)?
                    };
                    draw_photo_layers(&mut content, project, index + 1..end, preview, left)?;
                    if pass_through {
                        for (index, (dst, src)) in canvas
                            .data_mut()
                            .as_chunks_mut::<4>()
                            .0
                            .iter_mut()
                            .zip(content.data().as_chunks::<4>().0)
                            .enumerate()
                        {
                            let weight = layer.opacity
                                * mask.map_or(1.0, |mask| {
                                    f32::from(mask_pixel_coverage(
                                        mask.pixels.as_chunks::<4>().0[index],
                                    )) / 255.0
                                });
                            for (dst, src) in dst.iter_mut().zip(src) {
                                *dst = (f32::from(*dst) * (1.0 - weight) + f32::from(*src) * weight)
                                    .round() as u8;
                            }
                        }
                    } else {
                        if let Some(mask) = mask {
                            apply_layer_mask(&mut content, 0, 0, mask);
                        }
                        canvas.draw_pixmap(
                            0,
                            0,
                            content.as_ref(),
                            &paint,
                            Transform::identity(),
                            None,
                        );
                    }
                }
            }
        }
        index = end;
    }
    Ok(())
}
fn layer_blend_mode(blend: PhotoBlendMode) -> BlendMode {
    match blend {
        PhotoBlendMode::Normal | PhotoBlendMode::PassThrough => BlendMode::SourceOver,
        PhotoBlendMode::Darken => BlendMode::Darken,
        PhotoBlendMode::Multiply => BlendMode::Multiply,
        PhotoBlendMode::ColorBurn => BlendMode::ColorBurn,
        PhotoBlendMode::Lighten => BlendMode::Lighten,
        PhotoBlendMode::Screen => BlendMode::Screen,
        PhotoBlendMode::ColorDodge => BlendMode::ColorDodge,
        PhotoBlendMode::Overlay => BlendMode::Overlay,
        PhotoBlendMode::SoftLight => BlendMode::SoftLight,
        PhotoBlendMode::HardLight => BlendMode::HardLight,
        PhotoBlendMode::Difference => BlendMode::Difference,
        PhotoBlendMode::Exclusion => BlendMode::Exclusion,
        PhotoBlendMode::Hue => BlendMode::Hue,
        PhotoBlendMode::Saturation => BlendMode::Saturation,
        PhotoBlendMode::Color => BlendMode::Color,
        PhotoBlendMode::Luminosity => BlendMode::Luminosity,
        PhotoBlendMode::Behind => BlendMode::DestinationOver,
        PhotoBlendMode::Clear => BlendMode::DestinationOut,
    }
}

fn apply_layer_mask(source: &mut Pixmap, offset_x: i32, offset_y: i32, mask: &RgbaImage) {
    let stride = source.width() as usize * 4;
    let mask_width = mask.width as usize;
    for (y, row) in source.data_mut().chunks_exact_mut(stride).enumerate() {
        let mask_y = i64::from(offset_y) + y as i64;
        if !(0..i64::from(mask.height)).contains(&mask_y) {
            row.fill(0);
            continue;
        }
        let mask_row =
            &mask.pixels.as_chunks::<4>().0[mask_y as usize * mask_width..][..mask_width];
        for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let mask_x = i64::from(offset_x) + x as i64;
            let coverage = u16::from(
                mask_row
                    .get(mask_x as usize)
                    .copied()
                    .map_or(0, mask_pixel_coverage),
            );
            for value in pixel {
                *value = ((u16::from(*value) * coverage + 127) / 255) as u8;
            }
        }
    }
}

fn rgba_to_pixmap(
    img: &RgbaImage,
    preview: Option<(&PreparedPhotoAdjustment, Option<&RgbaImage>, [i32; 2])>,
) -> EditorResult<Pixmap> {
    let mut pixmap =
        Pixmap::new(img.width, img.height).ok_or(stohs_core::CoreError::InvalidImage {
            width: img.width,
            height: img.height,
            reason: "failed to allocate tiny-skia pixmap",
        })?;
    // Convert straight RGBA -> premultiplied RGBA required by tiny-skia.
    let dst = pixmap.data_mut();
    for (index, (src, d)) in img
        .pixels
        .as_chunks::<4>()
        .0
        .iter()
        .zip(dst.as_chunks_mut::<4>().0.iter_mut())
        .enumerate()
    {
        if src[3] == 0 {
            *d = [0, 0, 0, 0];
            continue;
        }
        *d = *src;
        let a = u16::from(d[3]);
        if a != 255 {
            for color in &mut d[..3] {
                *color = ((u16::from(*color) * a + 127) / 255) as u8;
            }
        }
        if let Some((preview, selection, [x, y])) = preview {
            let coverage = selection.map_or(255, |selection| {
                let width = img.width as usize;
                selection_coverage(
                    selection,
                    i64::from(x) + (index % width) as i64,
                    i64::from(y) + (index / width) as i64,
                )
            });
            preview.apply_masked_premultiplied(d, coverage);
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
    stroke_freehand(
        pixmap,
        points,
        &ann.style,
        make_stroke(ann),
        BlendMode::SourceOver,
        Transform::identity(),
    );
}

pub(crate) fn paint_photo_stroke(
    layer: &crate::photo_project::PhotoLayer,
    points: &[Point2f],
    style: &AnnotationStyle,
    selection: Option<&RgbaImage>,
) -> EditorResult<RgbaImage> {
    let image = layer
        .image
        .as_deref()
        .ok_or(crate::EditorError::LayeredCanvasOperation)?;
    let mut pixmap = rgba_to_pixmap(image, None)?;
    let blend = if layer.lock_transparency {
        BlendMode::SourceAtop
    } else {
        BlendMode::SourceOver
    };
    let stroke = Stroke {
        width: style.stroke_width.clamp(0.5, 200.0),
        ..Default::default()
    };
    let offset = Transform::from_translate(-(layer.x as f32), -(layer.y as f32));
    stroke_freehand(&mut pixmap, points, style, stroke, blend, offset);
    if let Some(selection) = selection {
        let width = image.width as usize;
        for (index, (new, old)) in pixmap
            .data_mut()
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(image.pixels.as_chunks::<4>().0)
            .enumerate()
        {
            let x = i64::from(layer.x) + (index % width) as i64;
            let y = i64::from(layer.y) + (index / width) as i64;
            let weight = u16::from(selection_coverage(selection, x, y));
            if weight != 255 {
                let alpha = u16::from(old[3]);
                for (channel, new) in new.iter_mut().enumerate() {
                    let before = if channel == 3 {
                        alpha
                    } else {
                        (u16::from(old[channel]) * alpha + 127) / 255
                    };
                    *new = ((before * (255 - weight) + u16::from(*new) * weight + 127) / 255) as u8;
                }
            }
        }
    }
    let mut painted = pixmap_to_rgba(&pixmap)?;
    for ((output, old), new) in painted
        .pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(image.pixels.as_chunks::<4>().0)
        .zip(pixmap.data().as_chunks::<4>().0)
    {
        if new[3] == old[3]
            && old[..3]
                .iter()
                .zip(&new[..3])
                .all(|(&straight, &premultiplied)| {
                    (u16::from(straight) * u16::from(old[3]) + 127) / 255
                        == u16::from(premultiplied)
                })
        {
            *output = *old;
        }
    }
    Ok(painted)
}

fn stroke_freehand(
    pixmap: &mut Pixmap,
    points: &[Point2f],
    style: &AnnotationStyle,
    mut stroke: Stroke,
    blend: BlendMode,
    transform: Transform,
) {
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
    paint.set_color(skia_color(style.stroke_color));
    paint.anti_alias = true;
    paint.blend_mode = blend;
    stroke.line_cap = tiny_skia::LineCap::Round;
    stroke.line_join = tiny_skia::LineJoin::Round;
    pixmap.stroke_path(&path, &paint, &stroke, transform, None);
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
    draw_text(pixmap, &label, r, ann.style.text_color, radius * 1.2);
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
    draw_text(pixmap, text, r, ann.style.text_color, ann.style.font_size);
}

fn draw_overlay_image(pixmap: &mut Pixmap, rect: Rect2f, width: u32, height: u32, rgba: &[u8]) {
    if width == 0 || height == 0 || rgba.len() != (width as usize) * (height as usize) * 4 {
        return;
    }
    let Ok(src_img) = RgbaImage::from_rgba(width, height, rgba.to_vec()) else {
        return;
    };
    let Ok(src_pm) = rgba_to_pixmap(&src_img, None) else {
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

pub fn apply_beautify(img: &RgbaImage, cfg: &BeautifyConfig) -> EditorResult<RgbaImage> {
    let pad = cfg.padding.min(512);
    let out_w = img.width.saturating_add(pad * 2);
    let out_h = img.height.saturating_add(pad * 2);
    if out_w > MAX_IMAGE_DIM
        || out_h > MAX_IMAGE_DIM
        || u64::from(out_w) * u64::from(out_h) * 4 > MAX_IMAGE_BYTES as u64
    {
        return Err(stohs_core::CoreError::InvalidImage {
            width: out_w,
            height: out_h,
            reason: "beautified image exceeds the supported size",
        }
        .into());
    }
    let mut canvas = Pixmap::new(out_w, out_h).ok_or(stohs_core::CoreError::InvalidImage {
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

    let mut mask = None;
    if cfg.corner_radius > 0.0
        && let Some(clip) = rounded_rect_path(
            Rect2f::new(pad as f32, pad as f32, img.width as f32, img.height as f32),
            cfg.corner_radius,
        )
    {
        let mut rounded = Mask::new(out_w, out_h).ok_or(stohs_core::CoreError::InvalidImage {
            width: out_w,
            height: out_h,
            reason: "failed to allocate the rounded corner mask",
        })?;
        rounded.fill_path(&clip, FillRule::Winding, true, Transform::identity());
        mask = Some(rounded);
    }
    let fg = rgba_to_pixmap(img, None)?;
    canvas.draw_pixmap(
        pad as i32,
        pad as i32,
        fg.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        mask.as_ref(),
    );
    pixmap_to_rgba(&canvas)
}

thread_local! {
    static TEXT_CONTEXT: RefCell<(FontContext, LayoutContext<()>)> = RefCell::new(Default::default());
}

fn draw_text(pixmap: &mut Pixmap, text: &str, rect: Rect2f, color: ColorRgba, size: f32) {
    if text.is_empty() || color.a == 0 || rect.width < 1.0 || rect.height < 1.0 {
        return;
    }
    let left = rect.x.floor().max(0.0) as u32;
    let top = rect.y.floor().max(0.0) as u32;
    let right = ((rect.x + rect.width).ceil() as u32).min(pixmap.width());
    let bottom = ((rect.y + rect.height).ceil() as u32).min(pixmap.height());
    let Some(mut clip) = Pixmap::new(right.saturating_sub(left), bottom.saturating_sub(top)) else {
        return;
    };

    let layout = TEXT_CONTEXT.with_borrow_mut(|(fonts, context)| {
        let mut builder = context.ranged_builder(fonts, text, 1.0, false);
        builder.push_default(GenericFamily::SystemUi);
        builder.push_default(StyleProperty::FontSize(size.clamp(6.0, 256.0)));
        let mut layout = builder.build(text);
        layout.set_alignment(Alignment::Center, AlignmentOptions::default());
        layout.break_all_lines(Some(rect.width));
        layout
    });
    let origin_x = rect.x - left as f32;
    let origin_y = rect.y - top as f32 + ((rect.height - layout.height()) * 0.5).max(0.0);
    let mut paint = Paint::default();
    paint.set_color(skia_color(color));
    paint.anti_alias = true;

    for line in layout.lines() {
        for item in line.items() {
            let PositionedLayoutItem::GlyphRun(glyphs) = item else {
                continue;
            };
            let run = glyphs.run();
            let font = run.font();
            let Ok(face) = FontRef::from_index(font.data.as_ref(), font.index) else {
                continue;
            };
            let outlines = face.outline_glyphs();
            let coords: Vec<_> = run
                .normalized_coords()
                .iter()
                .map(|coord| skrifa::instance::NormalizedCoord::from_bits(coord.to_bits()))
                .collect();
            for glyph in glyphs.positioned_glyphs() {
                let Some(outline) = outlines.get(GlyphId::new(glyph.id)) else {
                    continue;
                };
                let mut pen = GlyphPath(PathBuilder::new());
                let settings =
                    DrawSettings::unhinted(Size::new(run.font_size()), coords.as_slice());
                if outline.draw(settings, &mut pen).is_ok()
                    && let Some(path) = pen.0.finish()
                {
                    clip.fill_path(
                        &path,
                        &paint,
                        FillRule::Winding,
                        Transform::from_translate(origin_x + glyph.x, origin_y + glyph.y),
                        None,
                    );
                }
            }
        }
    }
    pixmap.draw_pixmap(
        left as i32,
        top as i32,
        clip.as_ref(),
        &tiny_skia::PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

struct GlyphPath(PathBuilder);

impl OutlinePen for GlyphPath {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, -y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, -y);
    }
    fn quad_to(&mut self, cx: f32, cy: f32, x: f32, y: f32) {
        self.0.quad_to(cx, -cy, x, -y);
    }
    fn curve_to(&mut self, c1x: f32, c1y: f32, c2x: f32, c2y: f32, x: f32, y: f32) {
        self.0.cubic_to(c1x, -c1y, c2x, -c2y, x, -y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}
