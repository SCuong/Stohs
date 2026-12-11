//! Interactive Image Editor UI (`stohs-editor::EditorSession` + 21 tools + undo/redo + zoom/pan).

use std::sync::Arc;

use egui::{
    Color32, ComboBox, CornerRadius, Key, Modifiers, Pos2, Rect, RichText, ScrollArea, Sense,
    Stroke, TextureHandle, TextureOptions, Ui, Vec2,
};
use stohs_core::config::SupportedLanguage;
use stohs_core::i18n::translate;
use stohs_core::image_effects::{
    PhotoAdjustment, PhotoBrightnessContrast, PhotoHistogram, PhotoLevels, photo_histogram,
};
use stohs_core::image_io::{PixelRect, RgbaImage};
use stohs_editor::model::{
    AnnotationKind, ArrowStyle, BorderStyle, ColorRgba, EditorTool, Point2f, Rect2f, StepType,
};
use stohs_editor::photo_filter::PhotoFilter;
use stohs_editor::photo_project::PhotoBlendMode;
use stohs_editor::photo_selection::{MarqueeShape, SelectionEdge, SelectionEdit, SelectionMode};
use stohs_editor::render::{render_flattened, render_with_photo_preview};
use stohs_editor::session::{CutAxis, EditorSession, ImagePlacement, ResizeHandle};

use crate::theme::{ThemeTokens, action_button, action_width, rgba_preview, section_card_frame};

#[derive(Debug, Clone)]
pub enum EditorAction {
    ContinueTask { image: RgbaImage },
    CancelTask,
    Save { image: RgbaImage },
    SaveAs { image: RgbaImage },
    CopyImage { image: RgbaImage },
    AutoCopy { image: RgbaImage },
    BrowseImage,
    PasteImage,
    BrowsePhotoLayer,
    BrowsePhotoMask,
    ExportFlat { image: RgbaImage },
    InsertCursor { kind: CursorStamp, rect: Rect2f },
    InsertSticker { label: String, rect: Rect2f },
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum CursorStamp {
    #[default]
    Arrow,
    Hand,
    Crosshair,
    Text,
    Wait,
    Help,
    Move,
}

pub fn editor_tool_label(tool: EditorTool) -> &'static str {
    match tool {
        EditorTool::Select => "Select",
        EditorTool::Rectangle => "Rectangle",
        EditorTool::Ellipse => "Ellipse",
        EditorTool::Line => "Line",
        EditorTool::Arrow => "Arrow",
        EditorTool::Freehand => "Freehand",
        EditorTool::Text => "Text",
        EditorTool::SpeechBalloon => "Callout",
        EditorTool::Step => "Step",
        EditorTool::Image => "Image",
        EditorTool::Clone => "Clone",
        EditorTool::Emoji => "Sticker",
        EditorTool::Cursor => "Cursor",
        EditorTool::Highlight => "Highlight",
        EditorTool::SmartEraser => "Smart Eraser",
        EditorTool::Blur => "Blur",
        EditorTool::Pixelate => "Pixelate",
        EditorTool::Magnify => "Magnify",
        EditorTool::Spotlight => "Spotlight",
        EditorTool::Crop => "Crop",
        EditorTool::CutOut => "Cut Out",
    }
}

fn border_style_label(language: SupportedLanguage, style: BorderStyle) -> &'static str {
    let (key, text) = match style {
        BorderStyle::Solid => ("StohsUi_BorderSolid", "Solid"),
        BorderStyle::Dash => ("StohsUi_BorderDash", "Dash"),
        BorderStyle::Dot => ("StohsUi_BorderDot", "Dot"),
        BorderStyle::DashDot => ("StohsUi_BorderDashDot", "Dash and dot"),
        BorderStyle::DashDotDot => ("StohsUi_BorderDashDotDot", "Dash and double dot"),
    };
    translate(language, key, text)
}

fn localized_editor_tool_label(tool: EditorTool, language: SupportedLanguage) -> &'static str {
    let key = match tool {
        EditorTool::Select => "StohsUi_ToolSelect",
        EditorTool::Rectangle => "StohsUi_ToolRectangle",
        EditorTool::Ellipse => "StohsUi_ToolEllipse",
        EditorTool::Line => "StohsUi_ToolLine",
        EditorTool::Arrow => "StohsUi_ToolArrow",
        EditorTool::Freehand => "StohsUi_ToolFreehand",
        EditorTool::Text => "StohsUi_ToolText",
        EditorTool::SpeechBalloon => "StohsUi_ToolCallout",
        EditorTool::Step => "StohsUi_ToolStep",
        EditorTool::Image => "StohsUi_ToolImage",
        EditorTool::Clone => "StohsUi_ToolClone",
        EditorTool::Emoji => "StohsUi_ToolSticker",
        EditorTool::Cursor => "StohsUi_ToolCursor",
        EditorTool::Highlight => "StohsUi_ToolHighlight",
        EditorTool::SmartEraser => "StohsUi_ToolSmartEraser",
        EditorTool::Blur => "StohsUi_ToolBlur",
        EditorTool::Pixelate => "StohsUi_ToolPixelate",
        EditorTool::Magnify => "StohsUi_ToolMagnify",
        EditorTool::Spotlight => "StohsUi_ToolSpotlight",
        EditorTool::Crop => "StohsUi_ToolCrop",
        EditorTool::CutOut => "StohsUi_ToolCutOut",
    };
    translate(language, key, editor_tool_label(tool))
}

const MIN_ZOOM: f32 = 0.15;
const MAX_ZOOM: f32 = 8.0;

enum EditorStatus {
    Note(String),
    Error(String),
    RenderError(String),
}

/// Interactive annotation & image editing view built cleanly over `stohs-editor`.
pub struct EditorView {
    pub session: EditorSession,
    pub language: SupportedLanguage,
    pub zoom: f32,
    pub pan: Vec2,
    zoom_floor: f32,
    fit_view: bool,
    pub text_draft: String,
    pub sticker_draft: String,
    cursor_stamp: CursorStamp,
    photo_tools: bool,
    photo_layers_open: bool,
    photo_marquee: Option<MarqueeShape>,
    marquee_mode: SelectionMode,
    selection_outline_source: Option<Arc<RgbaImage>>,
    selection_outline: Option<Rect2f>,
    selection_edges: Vec<SelectionEdge>,
    selection_edit: Option<(SelectionEdit, f32)>,
    last_photo_filter: Option<PhotoFilter>,
    emboss_settings: Option<[f32; 3]>,
    layer_name_edit: Option<String>,
    photo_adjustment: Option<PhotoAdjustment>,
    photo_preview_enabled: bool,
    photo_adjustment_channel: usize,
    photo_histogram: Option<Box<PhotoHistogram>>,
    pending_insert: Option<RgbaImage>,
    revision: u64,
    rendered_revision: u64,
    rendered_adjustment: Option<PhotoAdjustment>,
    rendered_size: [u32; 2],
    texture: Option<TextureHandle>,
    drag_start_canvas: Option<Point2f>,
    drag_current_canvas: Option<Point2f>,
    freehand_pts: Vec<Point2f>,
    active_resize: Option<ResizeHandle>,
    moving_selected: bool,
    last_pan_screen: Option<Pos2>,
    status: Option<EditorStatus>,
    pub pending_actions: Vec<EditorAction>,
}

impl EditorView {
    pub fn new(
        base_image: RgbaImage,
        is_task_mode: bool,
        auto_copy: bool,
        suppress_auto_copy: bool,
    ) -> Self {
        let mut session = EditorSession::new(base_image);
        session.is_task_mode = is_task_mode;
        session.auto_copy_image_to_clipboard = auto_copy;
        session.suppress_auto_copy_to_clipboard = suppress_auto_copy;
        Self {
            session,
            language: SupportedLanguage::English,
            zoom: 1.0,
            pan: Vec2::ZERO,
            zoom_floor: MIN_ZOOM,
            fit_view: false,
            text_draft: "Note".to_string(),
            sticker_draft: "🙂".to_string(),
            cursor_stamp: CursorStamp::default(),
            photo_tools: false,
            photo_layers_open: false,
            photo_marquee: None,
            marquee_mode: SelectionMode::Replace,
            selection_outline_source: None,
            selection_outline: None,
            selection_edges: Vec::new(),
            selection_edit: None,
            last_photo_filter: None,
            emboss_settings: None,
            layer_name_edit: None,
            photo_adjustment: None,
            photo_preview_enabled: true,
            photo_adjustment_channel: 0,
            photo_histogram: None,
            pending_insert: None,
            revision: 1,
            rendered_revision: 0,
            rendered_adjustment: None,
            rendered_size: [1, 1],
            texture: None,
            drag_start_canvas: None,
            drag_current_canvas: None,
            freehand_pts: Vec::new(),
            active_resize: None,
            moving_selected: false,
            last_pan_screen: None,
            status: None,
            pending_actions: Vec::new(),
        }
    }

    pub fn set_status_note(&mut self, message: String) {
        self.status = Some(EditorStatus::Note(message));
    }

    pub fn set_status_error(&mut self, message: String) {
        self.status = Some(EditorStatus::Error(message));
    }

    pub fn enable_photo_adjustments(&mut self) {
        self.photo_tools = true;
    }

    fn open_photo_adjustment(&mut self, adjustment: PhotoAdjustment) {
        if !self.session.can_adjust_photo_layer() {
            self.set_status_note(
                "Show and unlock this layer before applying an adjustment.".into(),
            );
            return;
        }
        self.photo_adjustment_channel =
            usize::from(matches!(adjustment, PhotoAdjustment::ColorBalance { .. }));
        self.photo_histogram = matches!(
            adjustment,
            PhotoAdjustment::Levels(_) | PhotoAdjustment::Threshold(_)
        )
        .then(|| Box::new(photo_histogram(self.session.photo_adjustment_image())));
        self.photo_adjustment = Some(adjustment);
        self.photo_preview_enabled = true;
    }

    pub fn set_tool(&mut self, tool: EditorTool) {
        self.photo_marquee = None;
        self.session.active_tool = tool;
        if tool == EditorTool::Image {
            self.pending_actions.push(EditorAction::BrowseImage);
        }
    }

    pub fn insert_external_image(&mut self, image: RgbaImage, ask_placement: bool) {
        if ask_placement {
            self.pending_insert = Some(image);
        } else {
            self.place_external_image(image, ImagePlacement::Center);
        }
    }

    fn place_external_image(&mut self, image: RgbaImage, placement: ImagePlacement) {
        match self.session.insert_image(image, placement) {
            Ok(()) => {
                self.session.active_tool = EditorTool::Select;
                self.status = None;
                self.mark_dirty();
            }
            Err(err) => self.set_status_note(format!("Could not insert image. {err}")),
        }
    }

    pub fn insert_overlay(&mut self, image: RgbaImage, rect: Rect2f) {
        self.session.add_image_annotation(image, rect);
        self.mark_dirty();
    }

    pub fn import_photo_layer(&mut self, image: RgbaImage, name: String) {
        if self.session.import_photo_layer(image, name) {
            self.layer_name_edit = None;
            self.mark_dirty();
        } else {
            self.set_status_note(
                "The combined layer pixel data exceeds the supported limit.".into(),
            );
        }
    }

    pub fn import_photo_mask(&mut self, image: RgbaImage) {
        if self.session.replace_photo_mask(image) {
            self.mark_dirty();
        } else {
            self.set_status_note(
                "The mask must match the document size and fit the layer memory limit.".into(),
            );
        }
    }

    pub fn insert_sticker_outline(&mut self, label: String, rect: Rect2f) {
        self.session
            .add_annotation(AnnotationKind::StickerEmoji { rect, label }, None);
        self.mark_dirty();
    }

    pub fn undo(&mut self) -> bool {
        if self.session.undo() {
            self.layer_name_edit = None;
            self.mark_dirty();
            true
        } else {
            false
        }
    }

    pub fn redo(&mut self) -> bool {
        if self.session.redo() {
            self.layer_name_edit = None;
            self.mark_dirty();
            true
        } else {
            false
        }
    }

    pub fn flatten_current(&mut self) -> Option<RgbaImage> {
        match render_flattened(&self.session) {
            Ok(img) => {
                if matches!(self.status, Some(EditorStatus::RenderError(_))) {
                    self.status = None;
                }
                Some(img)
            }
            Err(error) => {
                let failure = translate(
                    self.language,
                    "StohsUi_EditorPrepareImageFailed",
                    "Could not prepare the image",
                );
                let message = match error {
                    stohs_editor::EditorError::Core(stohs_core::CoreError::InvalidImage {
                        width,
                        height,
                        ..
                    }) if self.session.beautify.enabled => format!(
                        "{failure} ({width} × {height}). {}",
                        translate(
                            self.language,
                            "StohsUi_EditorBeautifyRetry",
                            "Reduce padding or turn off Beautify, then try again."
                        )
                    ),
                    _ => format!("{failure}. {error}"),
                };
                self.status = Some(EditorStatus::RenderError(message));
                None
            }
        }
    }

    pub fn revision(&self) -> u64 {
        self.revision
    }

    fn mark_dirty(&mut self) {
        self.revision = self.revision.saturating_add(1);
        if self.session.should_auto_copy_on_change()
            && let Some(img) = self.flatten_current()
        {
            self.pending_actions
                .push(EditorAction::AutoCopy { image: img });
        }
    }

    pub fn render(&mut self, ui: &mut Ui) {
        if self.pending_insert.is_none()
            && self.photo_adjustment.is_none()
            && self.selection_edit.is_none()
            && self.emboss_settings.is_none()
        {
            self.handle_shortcuts(ui);
        }
        let tokens = ThemeTokens::for_ui(ui);

        let language = self.language;
        let label = |key, english| translate(language, key, english);
        let compact_tools = ui.available_width() < 560.0;

        let stack_commands = ui.available_width() < 720.0;
        let stack_edit_tools = ui.available_width() < 900.0;
        // 1. Command strip and document tools.
        egui::Panel::top("editor_top_bar").show(ui, |ui| {
            let command_bar_width = ui.available_width();
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().interact_size.y = 44.0;
                ui.horizontal(|ui| {
                    let command_width = action_width(ui, 3).min(104.0);
                    if self.session.is_task_mode {
                        if action_button(
                            ui,
                            label("StohsUi_Continue", "Continue"),
                            command_width,
                            true,
                        )
                        .clicked()
                            && let Some(img) = self.flatten_current()
                        {
                            self.pending_actions
                                .push(EditorAction::ContinueTask { image: img });
                        }
                        let dismiss = if self.photo_tools {
                            label("StohsUi_EditorUseOriginal", "Use original")
                        } else {
                            label("StohsUi_Cancel", "Cancel")
                        };
                        if action_button(ui, dismiss, command_width, false).clicked() {
                            self.pending_actions.push(EditorAction::CancelTask);
                        }
                    } else {
                        if file_command(
                            ui,
                            label("StohsUi_EditSave", "Save"),
                            label("StohsUi_EditSave", "Save"),
                            "Ctrl + S",
                            command_width,
                            true,
                        ) && let Some(img) = self.flatten_current()
                        {
                            self.pending_actions.push(EditorAction::Save { image: img });
                        }
                        if file_command(
                            ui,
                            label("StohsUi_EditorSaveCopy", "Save as"),
                            label("StohsUi_EditSaveAs", "Save as..."),
                            "Ctrl + Shift + S",
                            command_width,
                            false,
                        ) && let Some(img) = self.flatten_current()
                        {
                            self.pending_actions
                                .push(EditorAction::SaveAs { image: img });
                        }
                        if file_command(
                            ui,
                            label("StohsUi_Copy", "Copy"),
                            label("StohsUi_CopyImage", "Copy image"),
                            "Ctrl + C",
                            command_width,
                            false,
                        ) && let Some(img) = self.flatten_current()
                        {
                            self.pending_actions
                                .push(EditorAction::CopyImage { image: img });
                        }
                    }
                });
                if stack_commands {
                    ui.end_row();
                } else {
                    ui.separator();
                }
                ui.horizontal(|ui| {
                    let zoom_width = 44.0;
                    let percent_width = 54.0;
                    let history_width = if stack_commands {
                        ((command_bar_width
                            - 2.0 * zoom_width
                            - percent_width
                            - 4.0 * ui.spacing().item_spacing.x)
                            / 2.0)
                            .floor()
                            .clamp(44.0, 80.0)
                    } else {
                        80.0
                    };
                    for (caption, shortcut, enabled, action) in [
                        (
                            label("StohsUi_EditUndo", "Undo"),
                            "Ctrl+Z",
                            self.session.can_undo(),
                            Self::undo as fn(&mut Self) -> bool,
                        ),
                        (
                            label("StohsUi_EditRedo", "Redo"),
                            "Ctrl+Y",
                            self.session.can_redo(),
                            Self::redo,
                        ),
                    ] {
                        if ui
                            .add_enabled_ui(enabled, |ui| {
                                ui.add_sized(
                                    egui::vec2(history_width, 44.0),
                                    egui::Button::new(caption).corner_radius(8.0).truncate(),
                                )
                            })
                            .inner
                            .on_hover_text(format!("{caption} · {shortcut}"))
                            .clicked()
                        {
                            action(self);
                        }
                    }
                    if !stack_commands {
                        ui.separator();
                    }
                    const ZOOM_STEP: f32 = 1.15;
                    if zoom_button(
                        ui,
                        "−",
                        label("StohsUi_EditorZoomOut", "Zoom out"),
                        zoom_width,
                    ) {
                        self.zoom_by(1.0 / ZOOM_STEP, Vec2::ZERO);
                    }
                    let zoom_reset = label("StohsUi_EditorResetZoom", "Reset zoom to 100%");
                    let current_zoom = if self.zoom < 0.001 {
                        "<0.1%".to_owned()
                    } else if self.zoom < 0.1 {
                        format!("{:.1}%", self.zoom * 100.0)
                    } else {
                        format!("{:.0}%", self.zoom * 100.0)
                    };
                    if zoom_button(
                        ui,
                        &current_zoom,
                        &format!("{current_zoom} · {zoom_reset}"),
                        percent_width,
                    ) {
                        self.zoom = 1.0;
                        self.pan = Vec2::ZERO;
                        self.fit_view = false;
                    }
                    if zoom_button(
                        ui,
                        "+",
                        label("StohsUi_EditorZoomIn", "Zoom in"),
                        zoom_width,
                    ) {
                        self.zoom_by(ZOOM_STEP, Vec2::ZERO);
                    }
                });
                if !self.photo_tools {
                    if stack_edit_tools {
                        ui.end_row();
                    } else {
                        ui.separator();
                    }
                    let width = 92.0;
                    if compact_tools {
                        editor_toolbar_menu(
                            ui,
                            label("StohsUi_EditorTools", "Tools"),
                            width,
                            |ui| self.render_tools(ui, true),
                        );
                    }
                    self.render_annotation_actions(ui, width);
                    self.render_beautify_toggle(ui, width);
                }
            });
            if self.session.beautify.enabled {
                let mut frame = self.session.beautify.clone();
                let columns = if ui.available_width() < 720.0 { 2 } else { 4 };
                let slider_width =
                    (ui.available_width() / columns as f32 - 60.0).clamp(44.0, 112.0);
                egui::Grid::new("editor-beautify-settings")
                    .num_columns(columns)
                    .show(ui, |ui| {
                        for (index, (name, slider)) in [
                            (
                                label("StohsUi_EditorBeautifyPadding", "Padding"),
                                egui::Slider::new(&mut frame.padding, 0..=512),
                            ),
                            (
                                label("StohsUi_EditorBeautifyCornerRadius", "Corner radius"),
                                egui::Slider::new(&mut frame.corner_radius, 0.0..=128.0),
                            ),
                            (
                                label("StohsUi_EditorBeautifyShadowOpacity", "Shadow opacity"),
                                egui::Slider::new(&mut frame.shadow_alpha, 0..=255),
                            ),
                            (
                                label("StohsUi_EditorBeautifyShadowOffset", "Shadow offset"),
                                egui::Slider::new(&mut frame.shadow_offset_y, -64..=64),
                            ),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            ui.vertical(|ui| {
                                ui.spacing_mut().slider_width = slider_width;
                                ui.spacing_mut().interact_size.y = 44.0;
                                let description = ui.label(name);
                                ui.add(slider).labelled_by(description.id);
                            });
                            if (index + 1) % columns == 0 {
                                ui.end_row();
                            }
                        }
                    });
                ui.horizontal_wrapped(|ui| {
                    for (name, color) in [
                        (
                            label("StohsUi_EditorBeautifyBackgroundStart", "Background start"),
                            &mut frame.bg_color_start,
                        ),
                        (
                            label("StohsUi_EditorBeautifyBackgroundEnd", "Background end"),
                            &mut frame.bg_color_end,
                        ),
                    ] {
                        let label = ui.label(name);
                        let mut rgba = [color.r, color.g, color.b, color.a];
                        if ui
                            .color_edit_button_srgba_unmultiplied(&mut rgba)
                            .labelled_by(label.id)
                            .changed()
                        {
                            *color = ColorRgba::new(rgba[0], rgba[1], rgba[2], rgba[3]);
                        }
                    }
                });
                if frame != self.session.beautify {
                    self.session.set_beautify(frame);
                    self.mark_dirty();
                }
            }
            if self.photo_tools {
                ui.horizontal_wrapped(|ui| {
                    let width = (action_width(ui, 4) - 1.0).clamp(44.0, 92.0);
                    if compact_tools {
                        editor_toolbar_menu(
                            ui,
                            label("StohsUi_EditorTools", "Tools"),
                            width,
                            |ui| self.render_tools(ui, true),
                        );
                    }
                    self.render_annotation_actions(ui, width);
                    if ui
                        .add_sized(
                            egui::vec2(width, 44.0),
                            egui::Button::selectable(
                                self.photo_layers_open,
                                label("StohsUi_EditLayers", "Layers"),
                            )
                            .frame_when_inactive(true)
                            .corner_radius(8.0)
                            .truncate(),
                        )
                        .on_hover_text(label("StohsUi_EditLayers", "Layers"))
                        .clicked()
                    {
                        self.photo_layers_open = !self.photo_layers_open;
                    }
                    self.render_beautify_toggle(ui, width);
                    if compact_tools {
                        ui.end_row();
                    }
                    let selection = label("StohsUi_EditSelect", "Selection");
                    editor_toolbar_menu(ui, selection, width, |ui| {
                        for (label, shape) in [
                            (
                                label("StohsUi_PhotoRectangleSelection", "Rectangle selection"),
                                MarqueeShape::Rectangle,
                            ),
                            (
                                label("StohsUi_PhotoEllipseSelection", "Elliptical selection"),
                                MarqueeShape::Ellipse,
                            ),
                            (
                                label("StohsUi_PhotoRowSelection", "Single row selection"),
                                MarqueeShape::Row,
                            ),
                            (
                                label("StohsUi_PhotoColumnSelection", "Single column selection"),
                                MarqueeShape::Column,
                            ),
                        ] {
                            if ui
                                .selectable_label(self.photo_marquee == Some(shape), label)
                                .clicked()
                            {
                                self.session.active_tool = EditorTool::Rectangle;
                                self.photo_marquee = Some(shape);
                                self.session.selected_id = None;
                                ui.close();
                            }
                        }
                        if ui
                            .button(label("StohsUi_PhotoSelectAll", "Select all"))
                            .clicked()
                        {
                            self.select_all_photo();
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.session.photo_selection.is_some(),
                                egui::Button::new(label("StohsUi_PhotoDeselect", "Deselect")),
                            )
                            .clicked()
                        {
                            self.change_photo_selection(false);
                            ui.close();
                        }
                        if ui
                            .add_enabled(
                                self.session.last_photo_selection.is_some(),
                                egui::Button::new(label("StohsUi_PhotoReselect", "Reselect")),
                            )
                            .clicked()
                        {
                            self.change_photo_selection(true);
                            ui.close();
                        }
                        if ui
                            .button(label("StohsUi_PhotoInverse", "Inverse"))
                            .clicked()
                        {
                            self.apply_selection_edit(SelectionEdit::Inverse, 0.0);
                            ui.close();
                        }
                        ui.separator();
                        for (edit, size) in [
                            (SelectionEdit::Border, 10.0),
                            (SelectionEdit::Smooth, 2.0),
                            (SelectionEdit::Expand, 5.0),
                            (SelectionEdit::Contract, 5.0),
                            (SelectionEdit::Feather, 5.0),
                        ] {
                            if ui
                                .add_enabled(
                                    self.session.photo_selection.is_some(),
                                    egui::Button::new(format!(
                                        "{}…",
                                        selection_edit_text(language, edit).0
                                    )),
                                )
                                .clicked()
                            {
                                self.selection_edit = Some((edit, size));
                                ui.close();
                            }
                        }
                    });
                    editor_toolbar_menu(ui, label("StohsUi_EditFilters", "Filters"), width, |ui| {
                        ui.add_enabled_ui(self.session.can_adjust_photo_layer(), |ui| {
                            if ui
                                .add_enabled(
                                    self.last_photo_filter.is_some(),
                                    egui::Button::new(label(
                                        "StohsUi_PhotoLastFilter",
                                        "Last filter",
                                    )),
                                )
                                .clicked()
                                && let Some(filter) = self.last_photo_filter
                            {
                                self.apply_photo_filter(filter);
                                ui.close();
                            }
                            ui.separator();
                            for (label, filter) in [
                                (label("StohsUi_ToolBlur", "Blur"), PhotoFilter::Blur),
                                (
                                    label("StohsUi_PhotoSharpen", "Sharpen"),
                                    PhotoFilter::Sharpen,
                                ),
                                (
                                    label("StohsUi_PhotoSharpenMore", "Sharpen More"),
                                    PhotoFilter::SharpenMore,
                                ),
                                (
                                    label("StohsUi_PhotoFindEdges", "Find Edges"),
                                    PhotoFilter::FindEdges,
                                ),
                                (
                                    label("StohsUi_PhotoSolarize", "Solarize"),
                                    PhotoFilter::Solarize,
                                ),
                            ] {
                                if ui.button(label).clicked() {
                                    self.apply_photo_filter(filter);
                                    ui.close();
                                }
                            }
                            if ui
                                .button(label("StohsUi_PhotoEmbossEllipsis", "Emboss…"))
                                .clicked()
                            {
                                self.emboss_settings = Some([135.0, 3.0, 100.0]);
                                ui.close();
                            }
                        });
                    });
                    let adjustments = label("StohsUi_EditorAdjustments", "Adjustments");
                    editor_toolbar_menu(ui, adjustments, width, |ui| {
                        if ui
                            .button(label("StohsUi_PhotoInvert", "Invert colors"))
                            .clicked()
                        {
                            self.session.apply_photo_adjustment(PhotoAdjustment::Invert);
                            self.mark_dirty();
                            ui.close();
                        }
                        if ui
                            .button(label("StohsUi_PhotoGrayscale", "Grayscale"))
                            .clicked()
                        {
                            self.session
                                .apply_photo_adjustment(PhotoAdjustment::Desaturate);
                            self.mark_dirty();
                            ui.close();
                        }
                        for (label, adjustment) in [
                            (
                                label("StohsUi_PhotoBrightnessContrast", "Brightness / Contrast"),
                                PhotoAdjustment::BrightnessContrast(
                                    PhotoBrightnessContrast::default(),
                                ),
                            ),
                            (
                                label("StohsUi_PhotoExposure", "Exposure"),
                                PhotoAdjustment::Exposure {
                                    stops_hundredths: 0,
                                    offset_ten_thousandths: 0,
                                    gamma_hundredths: 100,
                                },
                            ),
                            (
                                label("StohsUi_PhotoLevels", "Levels"),
                                PhotoAdjustment::Levels([PhotoLevels::default(); 4]),
                            ),
                            (
                                label("StohsUi_PhotoVibrance", "Vibrance"),
                                PhotoAdjustment::Vibrance {
                                    vibrance: 0,
                                    saturation: 0,
                                },
                            ),
                            (
                                label("StohsUi_PhotoHueSaturation", "Hue / Saturation"),
                                PhotoAdjustment::HueSaturation {
                                    hue: 0,
                                    saturation: 0,
                                    lightness: 0,
                                    colorize: false,
                                },
                            ),
                            (
                                label("StohsUi_PhotoColorBalance", "Color Balance"),
                                PhotoAdjustment::ColorBalance {
                                    ranges: [[0; 3]; 3],
                                    preserve_luminosity: true,
                                },
                            ),
                            (
                                label("StohsUi_PhotoBlackWhite", "Black & White"),
                                PhotoAdjustment::BLACK_AND_WHITE,
                            ),
                            (
                                label("StohsUi_PhotoFilter", "Photo Filter"),
                                PhotoAdjustment::PhotoFilter {
                                    color: [0xec, 0x8a, 0],
                                    density: 25,
                                    preserve_luminosity: true,
                                },
                            ),
                            (
                                label("StohsUi_PhotoChannelMixer", "Channel Mixer"),
                                PhotoAdjustment::ChannelMixer {
                                    channels: [[100, 0, 0, 0], [0, 100, 0, 0], [0, 0, 100, 0]],
                                    monochrome: false,
                                },
                            ),
                            (
                                label("StohsUi_PhotoPosterize", "Posterize"),
                                PhotoAdjustment::Posterize(4),
                            ),
                            (
                                label("StohsUi_PhotoThreshold", "Threshold"),
                                PhotoAdjustment::Threshold(128),
                            ),
                        ] {
                            if ui.button(label).clicked() {
                                self.open_photo_adjustment(adjustment);
                                ui.close();
                            }
                        }
                    });
                    if self.session.photo_project().is_some()
                        && action_button(
                            ui,
                            label("StohsUi_PhotoExport", "Export image…"),
                            width,
                            false,
                        )
                        .clicked()
                        && let Some(image) = self.flatten_current()
                    {
                        self.pending_actions
                            .push(EditorAction::ExportFlat { image });
                    }
                });
            }
            ui.add_space(4.0);
        });

        // 2. Contextual style inspector bar
        egui::Panel::bottom("editor_style_bar").show(ui, |ui| {
            ui.add_space(4.0);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.spacing_mut().slider_width = (ui.available_width() * 0.22).clamp(56.0, 96.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(label("StohsUi_EditStroke", "Stroke:"));
                for (name, col) in [
                    ("Red", ColorRgba::PRIMARY_RED),
                    ("Blue", ColorRgba::new(32, 132, 240, 255)),
                    ("Green", ColorRgba::new(46, 185, 92, 255)),
                    ("Yellow", ColorRgba::new(245, 200, 35, 255)),
                    ("White", ColorRgba::WHITE),
                    ("Black", ColorRgba::BLACK),
                ] {
                    let active = self.session.default_style.stroke_color == col;
                    let sw = Color32::from_rgba_unmultiplied(col.r, col.g, col.b, 255);
                    let swatch_stroke = if active {
                        Stroke::new(2.5, tokens.accent)
                    } else {
                        Stroke::new(1.0, tokens.border_hairline)
                    };
                    let btn = egui::Button::new(" ")
                        .fill(sw)
                        .stroke(swatch_stroke)
                        .min_size(egui::vec2(20.0, 20.0));
                    let resp = ui.add(btn).on_hover_text(name);
                    resp.widget_info(|| {
                        egui::WidgetInfo::labeled(
                            egui::Role::Button,
                            ui.is_enabled(),
                            format!("Stroke color {name}"),
                        )
                    });
                    if resp.clicked() {
                        self.session.default_style.stroke_color = col;
                        if self
                            .session
                            .update_selected_annotation(|a| a.style.stroke_color = col)
                        {
                            self.mark_dirty();
                        }
                    }
                }

                if compact_tools {
                    ui.end_row();
                } else {
                    ui.separator();
                }
                let w_resp = ui.add(
                    egui::Slider::new(&mut self.session.default_style.stroke_width, 1.0..=24.0)
                        .text(label("StohsUi_EditWidth", "Width")),
                );
                if w_resp.changed() {
                    let w = self.session.default_style.stroke_width;
                    if self
                        .session
                        .update_selected_annotation(|a| a.style.stroke_width = w)
                    {
                        self.mark_dirty();
                    }
                }

                ui.separator();
                if matches!(
                    self.session.active_tool,
                    EditorTool::Text | EditorTool::SpeechBalloon
                ) {
                    let lbl = ui.label(label("StohsUi_ToolText", "Text"));
                    ui.add(
                        egui::TextEdit::multiline(&mut self.text_draft)
                            .desired_width(145.0)
                            .desired_rows(2),
                    )
                    .labelled_by(lbl.id);
                    let size = ui.add(
                        egui::DragValue::new(&mut self.session.default_style.font_size)
                            .range(6.0..=256.0)
                            .suffix(" px"),
                    );
                    if size.changed() {
                        let font_size = self.session.default_style.font_size;
                        if self.session.update_selected_annotation(|annotation| {
                            annotation.style.font_size = font_size
                        }) {
                            self.mark_dirty();
                        }
                    }
                } else if self.session.active_tool == EditorTool::Cursor {
                    ComboBox::from_label("Cursor shape")
                        .selected_text(format!("{:?}", self.cursor_stamp))
                        .show_ui(ui, |ui| {
                            for (kind, name) in [
                                (CursorStamp::Arrow, "Arrow"),
                                (CursorStamp::Hand, "Hand"),
                                (CursorStamp::Crosshair, "Crosshair"),
                                (CursorStamp::Text, label("StohsUi_ToolText", "Text")),
                                (CursorStamp::Wait, "Wait"),
                                (CursorStamp::Help, "Help"),
                                (CursorStamp::Move, "Move"),
                            ] {
                                ui.selectable_value(&mut self.cursor_stamp, kind, name);
                            }
                        });
                } else if self.session.active_tool == EditorTool::Emoji {
                    let label = ui.label("Emoji");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.sticker_draft).desired_width(120.0),
                    )
                    .labelled_by(label.id);
                } else if self.session.active_tool == EditorTool::Image {
                    if ui.button("Choose image…").clicked() {
                        self.pending_actions.push(EditorAction::BrowseImage);
                    }
                } else if self.session.active_tool == EditorTool::Arrow {
                    ComboBox::from_label("Arrow")
                        .selected_text(format!("{:?}", self.session.default_style.arrow_style))
                        .show_ui(ui, |ui| {
                            for st in [
                                ArrowStyle::Classic,
                                ArrowStyle::Modern,
                                ArrowStyle::Double,
                                ArrowStyle::Basic,
                                ArrowStyle::Line,
                            ] {
                                ui.selectable_value(
                                    &mut self.session.default_style.arrow_style,
                                    st,
                                    format!("{st:?}"),
                                );
                            }
                        });
                } else if self.session.active_tool == EditorTool::Step {
                    ComboBox::from_label("Step")
                        .selected_text(format!("{:?}", self.session.default_style.step_type))
                        .show_ui(ui, |ui| {
                            for st in [
                                StepType::Numeric,
                                StepType::UppercaseLetter,
                                StepType::LowercaseLetter,
                                StepType::UppercaseRoman,
                                StepType::LowercaseRoman,
                            ] {
                                ui.selectable_value(
                                    &mut self.session.default_style.step_type,
                                    st,
                                    format!("{st:?}"),
                                );
                            }
                        });
                } else {
                    ComboBox::from_label(label("StohsUi_EditBorder", "Border"))
                        .selected_text(border_style_label(
                            language,
                            self.session.default_style.border_style,
                        ))
                        .show_ui(ui, |ui| {
                            for st in [
                                BorderStyle::Solid,
                                BorderStyle::Dash,
                                BorderStyle::Dot,
                                BorderStyle::DashDot,
                                BorderStyle::DashDotDot,
                            ] {
                                ui.selectable_value(
                                    &mut self.session.default_style.border_style,
                                    st,
                                    border_style_label(language, st),
                                );
                            }
                        });
                }

                ui.checkbox(
                    &mut self.session.default_style.shadow,
                    label("StohsUi_EditShadow", "Shadow"),
                );
            });
            if let Some(status) = &self.status {
                let (message, color, wrap) = match status {
                    EditorStatus::Note(message) => {
                        (message, tokens.text_secondary, egui::TextWrapMode::Truncate)
                    }
                    EditorStatus::Error(message) | EditorStatus::RenderError(message) => {
                        (message, tokens.danger, egui::TextWrapMode::Wrap)
                    }
                };
                ui.add(egui::Label::new(RichText::new(message).color(color)).wrap_mode(wrap))
                    .on_hover_text(message);
            }
        });

        if !compact_tools {
            egui::Panel::left("editor_tools")
                .default_size(152.0)
                .resizable(false)
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.heading(label("StohsUi_EditorTools", "Tools"));
                    ui.separator();
                    ScrollArea::vertical().show(ui, |ui| self.render_tools(ui, false));
                });
        }

        if self.photo_layers_open {
            egui::Panel::right("photo_layers")
                .default_size(156.0)
                .resizable(false)
                .show(ui, |ui| {
                    ScrollArea::vertical().show(ui, |ui| self.render_photo_layers(ui));
                });
        }

        // 4. Central interactive canvas
        egui::CentralPanel::default().show(ui, |ui| {
            let had_preview = self.texture.is_some();
            self.ensure_rendered_texture(ui.ctx());
            self.update_photo_selection_outline();

            let avail = ui.available_rect_before_wrap();
            ui.painter()
                .rect_filled(avail, CornerRadius::same(7), tokens.bg_nav);
            let resp = ui.allocate_rect(avail, Sense::click_and_drag());
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(
                    egui::Role::Image,
                    true,
                    label("StohsUi_EditorImageCanvas", "Image canvas"),
                )
            });

            let [img_w, img_h] = self.rendered_size.map(|side| side as f32);
            let image_size = Vec2::new(img_w, img_h);
            if self.texture.is_some() {
                let viewport = (avail.size() - Vec2::splat(16.0)).max(Vec2::splat(1.0));
                let fit_zoom = (viewport.x / img_w).min(viewport.y / img_h).min(1.0);
                self.zoom_floor = fit_zoom.min(MIN_ZOOM);
                if !had_preview && self.zoom == 1.0 && fit_zoom < MIN_ZOOM {
                    self.fit_view = true;
                }
                if self.fit_view && self.zoom != fit_zoom {
                    self.zoom = fit_zoom;
                    self.pan = Vec2::ZERO;
                    ui.ctx().request_repaint();
                }
                if let Some(pointer) = resp.hover_pos() {
                    let scroll_y = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll_y.abs() > 0.1 {
                        let factor = if scroll_y > 0.0 { 1.1 } else { 0.9 };
                        self.zoom_by(factor, pointer - avail.center());
                        ui.ctx().request_repaint();
                    }
                }
            }
            if let Some(ref tex) = self.texture {
                let image_center = avail.center() + self.pan;
                let img_rect = Rect::from_center_size(image_center, image_size * self.zoom);

                ui.painter().with_clip_rect(avail).rect_stroke(
                    img_rect,
                    CornerRadius::ZERO,
                    Stroke::new(1.0, tokens.border_hairline),
                    egui::StrokeKind::Outside,
                );
                ui.painter().with_clip_rect(avail).image(
                    tex.id(),
                    img_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );

                // Selection outline + resize handle markers
                let image_origin = self.image_origin(img_rect);
                if !self.selection_edges.is_empty() {
                    let painter = ui.painter().with_clip_rect(img_rect.intersect(avail));
                    for edge in &self.selection_edges {
                        painter.line_segment(
                            edge.map(|(x, y)| {
                                image_origin + Vec2::new(x as f32, y as f32) * self.zoom
                            }),
                            Stroke::new(1.5, tokens.accent),
                        );
                    }
                } else if let Some(selection) = self.selection_outline {
                    let min = image_origin + Vec2::new(selection.x, selection.y) * self.zoom;
                    let max = min + Vec2::new(selection.width, selection.height) * self.zoom;
                    ui.painter()
                        .with_clip_rect(img_rect.intersect(avail))
                        .rect_stroke(
                            Rect::from_min_max(min, max),
                            CornerRadius::ZERO,
                            Stroke::new(1.5, tokens.accent),
                            egui::StrokeKind::Inside,
                        );
                }
                if let Some(sel_id) = self.session.selected_id
                    && let Some(ann) = self.session.annotations.iter().find(|a| a.id == sel_id)
                {
                    let br = ann.bounding_rect().normalized();
                    let min_s = Pos2::new(
                        image_origin.x + br.x * self.zoom,
                        image_origin.y + br.y * self.zoom,
                    );
                    let max_s = Pos2::new(
                        image_origin.x + (br.x + br.width) * self.zoom,
                        image_origin.y + (br.y + br.height) * self.zoom,
                    );
                    ui.painter().rect_stroke(
                        Rect::from_min_max(min_s, max_s),
                        CornerRadius::ZERO,
                        Stroke::new(1.5, tokens.accent),
                        egui::StrokeKind::Outside,
                    );
                }

                // Live preview while dragging a shape/region
                if let (Some(a), Some(b)) = (self.drag_start_canvas, self.drag_current_canvas) {
                    let r = Rect2f::from_points(a, b);
                    let min_s = Pos2::new(
                        image_origin.x + r.x * self.zoom,
                        image_origin.y + r.y * self.zoom,
                    );
                    let max_s = Pos2::new(
                        image_origin.x + (r.x + r.width) * self.zoom,
                        image_origin.y + (r.y + r.height) * self.zoom,
                    );
                    let rect = Rect::from_min_max(min_s, max_s);
                    let stroke = Stroke::new(1.5, Color32::YELLOW);
                    if self.photo_marquee == Some(MarqueeShape::Ellipse) {
                        ui.painter().add(egui::epaint::EllipseShape::stroke(
                            rect.center(),
                            rect.size() / 2.0,
                            stroke,
                        ));
                    } else if !matches!(
                        self.photo_marquee,
                        Some(MarqueeShape::Row | MarqueeShape::Column)
                    ) {
                        ui.painter().rect_stroke(
                            rect,
                            CornerRadius::ZERO,
                            stroke,
                            egui::StrokeKind::Outside,
                        );
                    }
                }

                self.handle_canvas_input(ui, &resp, img_rect);
            }
        });
        if let Some(image) = &self.pending_insert {
            let size = (image.width, image.height);
            let choice =
                editor_modal(ui, "stohs_editor_insert_image_placement").show(ui.ctx(), |ui| {
                    ui.heading(label("StohsUi_EditInsertImage", "Insert image"));
                    ui.label(format!("{} × {} px", size.0, size.1));
                    let mut placement = None;
                    ui.horizontal_wrapped(|ui| {
                        for (name, option) in [
                            (
                                label("StohsUi_EditPlaceCenter", "Center"),
                                ImagePlacement::Center,
                            ),
                            (
                                label("StohsUi_EditPlaceBelow", "Below"),
                                ImagePlacement::Below,
                            ),
                            (
                                label("StohsUi_EditPlaceRight", "Right"),
                                ImagePlacement::Right,
                            ),
                        ] {
                            if ui.button(name).clicked() {
                                placement = Some(option);
                            }
                        }
                        if ui.button(label("StohsUi_Cancel", "Cancel")).clicked() {
                            ui.close();
                        }
                    });
                    placement
                });
            if let Some(placement) = choice.inner {
                if let Some(image) = self.pending_insert.take() {
                    self.place_external_image(image, placement);
                }
            } else if choice.should_close() {
                self.pending_insert = None;
            }
        }
        if let Some((edit, size)) = &mut self.selection_edit {
            let dialog = editor_modal(ui, "photo_selection_edit").show(ui.ctx(), |ui| {
                ui.spacing_mut().interact_size.y = 44.0;
                ui.heading(selection_edit_text(language, *edit).1);
                let size_label = ui.label(if *edit == SelectionEdit::Border {
                    label("StohsUi_PhotoWidthPx", "Width (px)")
                } else {
                    label("StohsUi_PhotoRadiusPx", "Radius (px)")
                });
                ui.add(
                    egui::DragValue::new(size)
                        .range(0.5..=1000.0)
                        .speed(0.5)
                        .max_decimals(1),
                )
                .labelled_by(size_label.id);
                editor_modal_actions(
                    ui,
                    label("StohsUi_Cancel", "Cancel"),
                    label("StohsUi_PhotoApplySelection", "Apply selection"),
                )
            });
            if dialog.inner {
                let (edit, size) = (*edit, *size);
                self.selection_edit = None;
                self.apply_selection_edit(edit, size);
            } else if dialog.should_close() {
                self.selection_edit = None;
            }
        }
        if let Some([angle, height, amount]) = &mut self.emboss_settings {
            let dialog = editor_modal(ui, "photo_filter_emboss").show(ui.ctx(), |ui| {
                ui.spacing_mut().interact_size.y = 44.0;
                ui.spacing_mut().slider_width = 85.0;
                ui.heading(label("StohsUi_PhotoEmboss", "Emboss"));
                for (label, value, range) in [
                    (
                        label("StohsUi_PhotoAngle", "Angle"),
                        &mut *angle,
                        -180.0..=180.0,
                    ),
                    (
                        label("StohsUi_PhotoHeightPx", "Height (px)"),
                        &mut *height,
                        1.0..=10.0,
                    ),
                    (
                        label("StohsUi_PhotoAmountPercent", "Amount (%)"),
                        &mut *amount,
                        1.0..=500.0,
                    ),
                ] {
                    ui.add(egui::Slider::new(value, range).step_by(1.0).text(label));
                }
                editor_modal_actions(
                    ui,
                    label("StohsUi_Cancel", "Cancel"),
                    label("StohsUi_PhotoApplyFilter", "Apply filter"),
                )
            });
            if dialog.inner {
                let filter = PhotoFilter::Emboss {
                    angle: *angle,
                    height: *height,
                    amount: *amount,
                };
                self.emboss_settings = None;
                self.apply_photo_filter(filter);
            } else if dialog.should_close() {
                self.emboss_settings = None;
            }
        }
        if let Some(draft) = &mut self.photo_adjustment {
            let previous = (*draft, self.photo_preview_enabled);
            let result = editor_modal(ui, "photo_adjustment").show(ui.ctx(), |ui| {
                let viewport = ui.ctx().content_rect();
                let width = (viewport.width() - 48.0).clamp(150.0, 360.0);
                ui.set_width(width);
                ui.spacing_mut().slider_width = (width * 0.37).max(45.0);
                ui.spacing_mut().interact_size.y = 34.0;
                let body_height = viewport.height() - 150.0;
                ScrollArea::vertical()
                    .max_height(body_height.max(72.0))
                    .show(ui, |ui| match draft {
                        PhotoAdjustment::BrightnessContrast(settings) => {
                            ui.heading(label(
                                "StohsUi_PhotoBrightnessContrast",
                                "Brightness / Contrast",
                            ));
                            ui.add(
                                egui::Slider::new(&mut settings.brightness, -150..=150)
                                    .text(label("StohsUi_PhotoBrightness", "Brightness")),
                            );
                            ui.add(
                                egui::Slider::new(&mut settings.contrast, -50..=100)
                                    .text(label("StohsUi_PhotoContrast", "Contrast")),
                            );
                            ui.checkbox(
                                &mut settings.legacy,
                                label("StohsUi_PhotoLegacy", "Use legacy"),
                            );
                        }
                        PhotoAdjustment::Exposure {
                            stops_hundredths,
                            offset_ten_thousandths,
                            gamma_hundredths,
                        } => {
                            ui.heading(label("StohsUi_PhotoExposure", "Exposure"));
                            let mut stops = f32::from(*stops_hundredths) / 100.0;
                            let mut offset = f32::from(*offset_ten_thousandths) / 10_000.0;
                            let mut gamma = f32::from(*gamma_hundredths) / 100.0;
                            ui.add(
                                egui::Slider::new(&mut stops, -20.0..=20.0)
                                    .step_by(0.01)
                                    .text(label("StohsUi_PhotoExposureStops", "Exposure stops")),
                            );
                            ui.add(
                                egui::Slider::new(&mut offset, -0.5..=0.5)
                                    .step_by(0.0001)
                                    .text(label("StohsUi_PhotoOffset", "Offset")),
                            );
                            ui.add(
                                egui::Slider::new(&mut gamma, 0.01..=9.99)
                                    .step_by(0.01)
                                    .text(label(
                                        "StohsUi_PhotoGammaCorrection",
                                        "Gamma correction",
                                    )),
                            );
                            *stops_hundredths = (stops * 100.0).round() as i16;
                            *offset_ten_thousandths = (offset * 10_000.0).round() as i16;
                            *gamma_hundredths = (gamma * 100.0).round() as u16;
                        }
                        PhotoAdjustment::Levels(channels) => {
                            ui.heading(label("StohsUi_PhotoLevels", "Levels"));
                            let names = ["RGB", "Red", "Green", "Blue"];
                            ComboBox::new(
                                "photo_adjustment_channel",
                                label("StohsUi_PhotoChannel", "Channel"),
                            )
                            .selected_text(names[self.photo_adjustment_channel])
                            .show_ui(ui, |ui| {
                                for (index, name) in names.into_iter().enumerate() {
                                    ui.selectable_value(
                                        &mut self.photo_adjustment_channel,
                                        index,
                                        name,
                                    );
                                }
                            });
                            if let Some(histograms) = &self.photo_histogram {
                                draw_photo_histogram(
                                    ui,
                                    &histograms[self.photo_adjustment_channel],
                                );
                                if ui.button(label("StohsUi_PhotoAuto", "Auto")).clicked() {
                                    for (channel, histogram) in
                                        channels[1..].iter_mut().zip(&histograms[1..])
                                    {
                                        channel.set_auto_input_range(histogram);
                                    }
                                }
                            }
                            let channel = &mut channels[self.photo_adjustment_channel];
                            ui.add(
                                egui::Slider::new(&mut channel.input_black, 0..=253)
                                    .text(label("StohsUi_PhotoInputBlack", "Input black")),
                            );
                            let mut gamma = f32::from(channel.gamma_hundredths) / 100.0;
                            ui.add(
                                egui::Slider::new(&mut gamma, 0.1..=9.99)
                                    .step_by(0.01)
                                    .text("Gamma"),
                            );
                            channel.gamma_hundredths = (gamma * 100.0).round() as u16;
                            ui.add(
                                egui::Slider::new(&mut channel.input_white, 2..=255)
                                    .text(label("StohsUi_PhotoInputWhite", "Input white")),
                            );
                            ui.add(
                                egui::Slider::new(&mut channel.output_black, 0..=255)
                                    .text(label("StohsUi_PhotoOutputBlack", "Output black")),
                            );
                            ui.add(
                                egui::Slider::new(&mut channel.output_white, 0..=255)
                                    .text(label("StohsUi_PhotoOutputWhite", "Output white")),
                            );
                        }
                        PhotoAdjustment::Vibrance {
                            vibrance,
                            saturation,
                        } => {
                            ui.heading(label("StohsUi_PhotoVibrance", "Vibrance"));
                            ui.add(
                                egui::Slider::new(vibrance, -100..=100)
                                    .text(label("StohsUi_PhotoVibranceAmount", "Vibrance amount")),
                            );
                            ui.add(
                                egui::Slider::new(saturation, -100..=100)
                                    .text(label("StohsUi_PhotoSaturation", "Saturation")),
                            );
                        }
                        PhotoAdjustment::HueSaturation {
                            hue,
                            saturation,
                            lightness,
                            colorize,
                        } => {
                            ui.heading(label("StohsUi_PhotoHueSaturation", "Hue / Saturation"));
                            ui.add(
                                egui::Slider::new(hue, -180..=180)
                                    .text(label("StohsUi_PhotoHue", "Hue")),
                            );
                            ui.add(
                                egui::Slider::new(saturation, -100..=100)
                                    .text(label("StohsUi_PhotoSaturation", "Saturation")),
                            );
                            ui.add(
                                egui::Slider::new(lightness, -100..=100)
                                    .text(label("StohsUi_PhotoLightness", "Lightness")),
                            );
                            ui.checkbox(colorize, label("StohsUi_PhotoColorize", "Colorize"));
                        }
                        PhotoAdjustment::ColorBalance {
                            ranges,
                            preserve_luminosity,
                        } => {
                            ui.heading(label("StohsUi_PhotoColorBalance", "Color Balance"));
                            let tones = [
                                label("StohsUi_PhotoShadows", "Shadows"),
                                label("StohsUi_PhotoMidtones", "Midtones"),
                                label("StohsUi_PhotoHighlights", "Highlights"),
                            ];
                            ComboBox::new("photo_balance_tone", label("StohsUi_PhotoTone", "Tone"))
                                .selected_text(tones[self.photo_adjustment_channel])
                                .show_ui(ui, |ui| {
                                    for (index, name) in tones.into_iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.photo_adjustment_channel,
                                            index,
                                            name,
                                        );
                                    }
                                });
                            for (label, value) in [
                                label("StohsUi_PhotoCyanRed", "Cyan / Red"),
                                label("StohsUi_PhotoMagentaGreen", "Magenta / Green"),
                                label("StohsUi_PhotoYellowBlue", "Yellow / Blue"),
                            ]
                            .into_iter()
                            .zip(&mut ranges[self.photo_adjustment_channel])
                            {
                                ui.add(egui::Slider::new(value, -100..=100).text(label));
                            }
                            ui.checkbox(
                                preserve_luminosity,
                                label("StohsUi_PhotoPreserveLuminosity", "Preserve luminosity"),
                            );
                        }
                        PhotoAdjustment::BlackAndWhite {
                            weights,
                            tint,
                            color,
                        } => {
                            ui.heading(label("StohsUi_PhotoBlackWhite", "Black & White"));
                            for (name, weight) in [
                                label("StohsUi_PhotoReds", "Reds"),
                                label("StohsUi_PhotoYellows", "Yellows"),
                                label("StohsUi_PhotoGreens", "Greens"),
                                label("StohsUi_PhotoCyans", "Cyans"),
                                label("StohsUi_PhotoBlues", "Blues"),
                                label("StohsUi_PhotoMagentas", "Magentas"),
                            ]
                            .into_iter()
                            .zip(weights)
                            {
                                ui.add(egui::Slider::new(weight, -200..=300).text(name));
                            }
                            ui.checkbox(tint, label("StohsUi_PhotoTint", "Tint"));
                            ui.add_enabled_ui(*tint, |ui| {
                                ui.horizontal(|ui| {
                                    let label =
                                        ui.label(label("StohsUi_PhotoTintColor", "Tint color"));
                                    ui.color_edit_button_srgb(color).labelled_by(label.id);
                                });
                            });
                        }
                        PhotoAdjustment::PhotoFilter {
                            color,
                            density,
                            preserve_luminosity,
                        } => {
                            ui.heading(label("StohsUi_PhotoFilter", "Photo Filter"));
                            ui.horizontal(|ui| {
                                let label =
                                    ui.label(label("StohsUi_PhotoFilterColor", "Filter color"));
                                ui.color_edit_button_srgb(color).labelled_by(label.id);
                            });
                            ui.add(
                                egui::Slider::new(density, 1..=100)
                                    .text(label("StohsUi_PhotoDensity", "Density")),
                            );
                            ui.checkbox(
                                preserve_luminosity,
                                label("StohsUi_PhotoPreserveLuminosity", "Preserve luminosity"),
                            );
                        }
                        PhotoAdjustment::ChannelMixer {
                            channels,
                            monochrome,
                        } => {
                            ui.heading(label("StohsUi_PhotoChannelMixer", "Channel Mixer"));
                            ui.checkbox(monochrome, label("StohsUi_PhotoMonochrome", "Monochrome"));
                            let names = ["Red", "Green", "Blue"];
                            let index = if *monochrome {
                                0
                            } else {
                                self.photo_adjustment_channel
                            };
                            ui.add_enabled_ui(!*monochrome, |ui| {
                                ComboBox::new(
                                    "photo_mixer_channel",
                                    label("StohsUi_PhotoOutputChannel", "Output channel"),
                                )
                                .selected_text(names[index])
                                .show_ui(ui, |ui| {
                                    for (index, name) in names.into_iter().enumerate() {
                                        ui.selectable_value(
                                            &mut self.photo_adjustment_channel,
                                            index,
                                            name,
                                        );
                                    }
                                });
                            });
                            let index = if *monochrome {
                                0
                            } else {
                                self.photo_adjustment_channel
                            };
                            for (name, value) in [
                                label("StohsUi_PhotoRedContribution", "Red contribution"),
                                label("StohsUi_PhotoGreenContribution", "Green contribution"),
                                label("StohsUi_PhotoBlueContribution", "Blue contribution"),
                                label("StohsUi_PhotoConstant", "Constant"),
                            ]
                            .into_iter()
                            .zip(&mut channels[index])
                            {
                                ui.add(egui::Slider::new(value, -200..=200).text(name));
                            }
                        }
                        PhotoAdjustment::Posterize(levels) => {
                            ui.heading(label("StohsUi_PhotoPosterize", "Posterize"));
                            ui.add(
                                egui::Slider::new(levels, 2..=255)
                                    .text(label("StohsUi_PhotoLevels", "Levels")),
                            );
                        }
                        PhotoAdjustment::Threshold(level) => {
                            ui.heading(label("StohsUi_PhotoThreshold", "Threshold"));
                            if let Some(histograms) = &self.photo_histogram {
                                draw_photo_histogram(ui, &histograms[0]);
                            }
                            ui.add(
                                egui::Slider::new(level, 1..=255)
                                    .text(label("StohsUi_PhotoThresholdLevel", "Threshold level")),
                            );
                        }
                        PhotoAdjustment::Desaturate | PhotoAdjustment::Invert => {}
                    });
                ui.spacing_mut().interact_size.y = 44.0;
                ui.checkbox(
                    &mut self.photo_preview_enabled,
                    label("StohsUi_EditPreview", "Preview"),
                );
                editor_modal_actions(
                    ui,
                    label("StohsUi_Cancel", "Cancel"),
                    label("StohsUi_Apply", "Apply"),
                )
            });
            let changed = previous != (*draft, self.photo_preview_enabled);
            if result.inner {
                self.session.apply_photo_adjustment(*draft);
                self.photo_adjustment = None;
                self.mark_dirty();
            } else if result.should_close() {
                self.photo_adjustment = None;
            }
            if self.photo_adjustment.is_none() {
                self.photo_histogram = None;
            }
            if changed || self.photo_adjustment.is_none() {
                ui.ctx().request_repaint();
            }
        }
    }

    fn ensure_rendered_texture(&mut self, ctx: &egui::Context) {
        let preview = self.photo_adjustment.filter(|_| self.photo_preview_enabled);
        if self.rendered_revision == self.revision
            && self.rendered_adjustment == preview
            && self.texture.is_some()
        {
            return;
        }
        let prepared = preview.map(PhotoAdjustment::prepare);
        if let Ok(flat) = render_with_photo_preview(&self.session, prepared.as_ref())
            && let Ok(texture_image) = rgba_preview(ctx, &flat)
        {
            match self.texture {
                Some(ref mut tex) => tex.set(texture_image, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "stohs_editor_canvas",
                        texture_image,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.rendered_size = [flat.width, flat.height];
            self.rendered_revision = self.revision;
            self.rendered_adjustment = preview;
        }
    }

    fn render_annotation_actions(&mut self, ui: &mut Ui, width: f32) {
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        let has_selection = self.session.selected_id.is_some();
        ui.add_enabled_ui(has_selection, |ui| {
            editor_toolbar_menu(
                ui,
                label("StohsUi_EditorMarkup", "Annotations"),
                width,
                |ui| {
                    if ui
                        .button(label("StohsUi_EditDuplicate", "Duplicate"))
                        .on_hover_text("Ctrl+D")
                        .clicked()
                        && self.session.duplicate_selected(16.0).is_some()
                    {
                        self.mark_dirty();
                        ui.close();
                    }
                    if ui
                        .button(label("StohsUi_EditDelete", "Delete"))
                        .on_hover_text("Delete")
                        .clicked()
                        && self.session.delete_selected()
                    {
                        self.mark_dirty();
                        ui.close();
                    }
                    if ui.button(label("StohsUi_EditFront", "Front")).clicked()
                        && self.session.bring_to_front()
                    {
                        self.mark_dirty();
                        ui.close();
                    }
                    if ui.button(label("StohsUi_EditBack", "Back")).clicked()
                        && self.session.send_to_back()
                    {
                        self.mark_dirty();
                        ui.close();
                    }
                },
            );
        });
    }

    fn render_beautify_toggle(&mut self, ui: &mut Ui, width: f32) {
        let label = translate(self.language, "StohsUi_EditorBeautify", "Beautify");
        if ui
            .add_sized(
                egui::vec2(width, 44.0),
                egui::Button::selectable(self.session.beautify.enabled, label)
                    .frame_when_inactive(true)
                    .corner_radius(8.0)
                    .truncate(),
            )
            .on_hover_text(label)
            .clicked()
        {
            let mut settings = self.session.beautify.clone();
            settings.enabled = !settings.enabled;
            self.session.set_beautify(settings);
            self.mark_dirty();
        }
    }

    fn render_tools(&mut self, ui: &mut Ui, close_on_selection: bool) {
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        let tokens = ThemeTokens::for_ui(ui);
        use EditorTool::*;

        for (heading, tools) in [
            (
                label("StohsUi_EditorMarkup", "Markup"),
                &[
                    Select,
                    Rectangle,
                    Ellipse,
                    Line,
                    Arrow,
                    Freehand,
                    Text,
                    SpeechBalloon,
                    Step,
                    Highlight,
                ][..],
            ),
            (
                label("StohsUi_EditorInsert", "Insert"),
                &[Image, Emoji, Cursor][..],
            ),
            (
                label("StohsUi_EditorRetouch", "Retouch"),
                &[Clone, SmartEraser, Blur, Pixelate, Magnify, Spotlight][..],
            ),
            (
                label("StohsUi_EditorTransform", "Transform"),
                &[Crop, CutOut][..],
            ),
        ] {
            ui.add_space(7.0);
            ui.colored_label(
                tokens.text_secondary,
                RichText::new(heading).small().strong(),
            );
            for &tool in tools {
                let selected = self.photo_marquee.is_none() && self.session.active_tool == tool;
                let label = format!(
                    "{} ({})",
                    localized_editor_tool_label(tool, language),
                    tool.shortcut_key()
                );
                let button = ui
                    .add(
                        egui::Button::selectable(selected, &label)
                            .min_size(egui::vec2(ui.available_width(), 44.0))
                            .wrap(),
                    )
                    .on_hover_text(label);
                let _ = ui.ctx().accesskit_node_builder(button.id, |node| {
                    node.add_action(egui::accesskit::Action::ScrollIntoView);
                });
                if button.clicked() {
                    self.set_tool(tool);
                    if close_on_selection {
                        ui.close();
                    }
                }
            }
        }
    }

    fn render_photo_layers(&mut self, ui: &mut Ui) {
        let language = self.language;
        let label = |key, english| translate(language, key, english);
        ui.spacing_mut().slider_width = (ui.available_width() * 0.38).max(40.0);
        ui.heading(label("StohsUi_EditLayers", "Layers"));
        ui.add_space(5.0);
        if ui
            .button(label("StohsUi_PhotoNewLayer", "New layer"))
            .clicked()
        {
            if self.session.new_photo_layer() {
                self.layer_name_edit = None;
                self.mark_dirty();
            } else {
                self.set_status_note("The new layer would exceed the supported size.".into());
            }
        }
        if ui
            .button(label("StohsUi_PhotoAddImageLayer", "Add image layer…"))
            .clicked()
        {
            self.pending_actions.push(EditorAction::BrowsePhotoLayer);
        }
        ui.menu_button(label("StohsUi_PhotoGroups", "Groups"), |ui| {
            let command = if ui
                .button(label("StohsUi_PhotoNewGroup", "New group"))
                .clicked()
            {
                Some(self.session.new_photo_group(false))
            } else if ui
                .button(label("StohsUi_PhotoGroupLayer", "Group active layer"))
                .clicked()
            {
                Some(self.session.new_photo_group(true))
            } else if ui
                .add_enabled(
                    self.session
                        .photo_project()
                        .is_some_and(|project| project.layers[project.active].is_group()),
                    egui::Button::new(label("StohsUi_PhotoUngroup", "Ungroup")),
                )
                .clicked()
            {
                Some(self.session.ungroup_photo_layer())
            } else {
                None
            };
            if let Some(changed) = command {
                if changed {
                    self.layer_name_edit = None;
                    self.mark_dirty();
                }
                ui.close();
            }
        });
        ui.separator();
        let Some(project) = self.session.photo_project() else {
            ui.label(label("StohsUi_PhotoBackground", "Background"));
            return;
        };
        let previous_layer = project.active;
        let mut selected = previous_layer;
        ScrollArea::vertical()
            .max_height(ui.spacing().interact_size.y * 4.0)
            .show(ui, |ui| {
                for index in project.panel_order() {
                    let layer = &project.layers[index];
                    ui.horizontal(|ui| {
                        ui.add_space(8.0 * layer.depth.min(8) as f32);
                        if ui
                            .selectable_label(index == selected, &layer.name)
                            .clicked()
                        {
                            selected = index;
                        }
                    });
                }
            });
        let layer = &project.layers[selected];
        let mut visible = layer.visible;
        let mut opacity = (layer.opacity * 100.0).round() as u8;
        let mut locked = layer.lock_all;
        let mut blend_mode = layer.blend_mode;
        let mut mask_enabled = layer.mask_enabled;
        let has_mask = layer.mask.is_some();
        let group = layer.is_group();
        let previous_name = if selected != previous_layer {
            self.layer_name_edit
                .take()
                .map(|name| name.trim().to_owned())
                .filter(|name| !name.is_empty() && *name != project.layers[previous_layer].name)
        } else {
            None
        };
        let name = self
            .layer_name_edit
            .get_or_insert_with(|| layer.name.clone());
        let name_label = ui.label(label("StohsUi_PhotoLayerName", "Layer name"));
        let response = ui
            .add(
                egui::TextEdit::singleline(name)
                    .id_salt(("layer_name", selected))
                    .desired_width(ui.available_width()),
            )
            .labelled_by(name_label.id);
        let rename = response.lost_focus().then(|| name.trim().to_owned());
        let can_move_up = project.sibling(selected, true).is_some();
        let can_move_down = project.sibling(selected, false).is_some();
        let can_delete = project.subtree_end(selected) - selected < project.layers.len() && !locked;
        self.session.select_photo_layer(selected);
        if let Some(name) = previous_name
            && self.session.edit_photo_layers(|project| {
                project.layers[previous_layer].name = name;
                true
            })
        {
            self.mark_dirty();
        }
        if ui
            .button(label("StohsUi_PhotoDuplicateLayer", "Duplicate layer"))
            .clicked()
        {
            if self.session.duplicate_photo_layer() {
                self.layer_name_edit = None;
                self.mark_dirty();
            } else {
                self.set_status_note("The duplicate layer would exceed the supported size.".into());
            }
            return;
        }
        let visibility_changed = ui
            .checkbox(&mut visible, label("StohsUi_PhotoVisible", "Visible"))
            .changed();
        let locked_changed = ui
            .checkbox(&mut locked, label("StohsUi_PhotoLockLayer", "Lock layer"))
            .changed();
        let alpha = ui.add(
            egui::Slider::new(&mut opacity, 0..=100).text(label("StohsUi_PhotoOpacity", "Opacity")),
        );
        let opacity_change = alpha.changed() || alpha.drag_stopped();
        let (mut movement, mut delete) = (0, false);
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    can_move_up,
                    egui::Button::new(label("StohsUi_PhotoMoveUp", "Move up")),
                )
                .clicked()
            {
                movement = 1;
            }
            if ui
                .add_enabled(
                    can_move_down,
                    egui::Button::new(label("StohsUi_PhotoMoveDown", "Move down")),
                )
                .clicked()
            {
                movement = -1;
            }
            delete = ui
                .add_enabled(
                    can_delete,
                    egui::Button::new(label("StohsUi_PhotoDeleteLayer", "Delete layer")),
                )
                .clicked();
        });
        let previous_blend = blend_mode;
        let blend_label = ui.label(label("StohsUi_PhotoBlendMode", "Blend mode"));
        ComboBox::from_id_salt("photo_blend_mode")
            .width(ui.available_width())
            .selected_text(photo_blend_label(language, blend_mode))
            .show_ui(ui, |ui| {
                if group {
                    ui.selectable_value(
                        &mut blend_mode,
                        PhotoBlendMode::PassThrough,
                        photo_blend_label(language, PhotoBlendMode::PassThrough),
                    );
                }
                for mode in PhotoBlendMode::ALL {
                    ui.selectable_value(&mut blend_mode, mode, photo_blend_label(language, mode));
                }
            })
            .response
            .labelled_by(blend_label.id);
        let mut remove_mask = false;
        let mut mask_changed = false;
        ui.add_enabled_ui(!locked, |ui| {
            if ui
                .button(if has_mask {
                    label("StohsUi_PhotoReplaceMask", "Replace mask…")
                } else {
                    label("StohsUi_PhotoAddMask", "Add mask…")
                })
                .clicked()
            {
                self.pending_actions.push(EditorAction::BrowsePhotoMask);
            }
        });
        if has_mask {
            mask_changed = ui
                .checkbox(
                    &mut mask_enabled,
                    label("StohsUi_PhotoEnableMask", "Enable layer mask"),
                )
                .changed();
            remove_mask = ui
                .add_enabled(
                    !locked,
                    egui::Button::new(label("StohsUi_PhotoRemoveMask", "Remove mask")),
                )
                .clicked();
        }
        let blend_changed = previous_blend != blend_mode;
        if (visibility_changed
            || locked_changed
            || opacity_change
            || rename.is_some()
            || movement != 0
            || delete
            || blend_changed
            || mask_changed
            || remove_mask)
            && self.session.edit_photo_layers(|project| {
                let active = project.active;
                if delete {
                    return project.delete_active();
                }
                let layer = &mut project.layers[active];
                let name_changed = rename
                    .as_ref()
                    .is_some_and(|name| !name.is_empty() && name != &layer.name);
                if let Some(name) = rename.filter(|_| name_changed) {
                    layer.name = name;
                }
                layer.visible = visible;
                layer.lock_all = locked;
                layer.blend_mode = blend_mode;
                layer.mask_enabled = mask_enabled;
                if remove_mask {
                    layer.mask = None;
                }
                if opacity_change {
                    layer.opacity = f32::from(opacity) / 100.0;
                }
                if movement != 0 {
                    project.move_active(movement > 0);
                }
                visibility_changed
                    || locked_changed
                    || opacity_change
                    || name_changed
                    || movement != 0
                    || blend_changed
                    || mask_changed
                    || remove_mask
            })
        {
            if delete {
                self.layer_name_edit = None;
            }
            self.mark_dirty();
        }
    }

    fn handle_shortcuts(&mut self, ui: &mut Ui) {
        if ui.ctx().egui_wants_keyboard_input() {
            return;
        }
        if ui.input(|i| i.key_pressed(Key::Escape)) {
            self.pending_actions.push(EditorAction::CancelTask);
            return;
        }
        if !self.session.is_task_mode {
            let save_as =
                egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::S);
            let save = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::S);
            let as_new = ui.input_mut(|i| i.consume_shortcut(&save_as));
            if (as_new || ui.input_mut(|i| i.consume_shortcut(&save)))
                && let Some(image) = self.flatten_current()
            {
                self.pending_actions.push(if as_new {
                    EditorAction::SaveAs { image }
                } else {
                    EditorAction::Save { image }
                });
                return;
            }
        }
        if self.photo_tools {
            let inverse =
                egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::I);
            if ui.input_mut(|i| i.consume_shortcut(&inverse)) {
                self.apply_selection_edit(SelectionEdit::Inverse, 0.0);
                return;
            }
            let feather = egui::KeyboardShortcut::new(Modifiers::SHIFT, Key::F6);
            if self.session.photo_selection.is_some()
                && ui.input_mut(|i| i.consume_shortcut(&feather))
            {
                self.selection_edit = Some((SelectionEdit::Feather, 5.0));
                return;
            }
            let repeat = egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::ALT, Key::F);
            if let Some(filter) = self.last_photo_filter
                && self.session.can_adjust_photo_layer()
                && ui.input_mut(|i| i.consume_shortcut(&repeat))
            {
                self.apply_photo_filter(filter);
                return;
            }
            let select_all = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::A);
            let reselect =
                egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::D);
            let deselect = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
            if ui.input_mut(|i| i.consume_shortcut(&select_all)) {
                self.select_all_photo();
                return;
            }
            if ui.input_mut(|i| i.consume_shortcut(&reselect)) {
                self.change_photo_selection(true);
                return;
            }
            if ui.input_mut(|i| i.consume_shortcut(&deselect)) {
                self.change_photo_selection(false);
                return;
            }
            let levels = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::L);
            let invert = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::I);
            let black_and_white = egui::KeyboardShortcut::new(
                Modifiers::COMMAND | Modifiers::SHIFT | Modifiers::ALT,
                Key::B,
            );
            let desaturate =
                egui::KeyboardShortcut::new(Modifiers::COMMAND | Modifiers::SHIFT, Key::U);
            if ui.input_mut(|i| i.consume_shortcut(&levels)) {
                self.open_photo_adjustment(PhotoAdjustment::Levels([PhotoLevels::default(); 4]));
                return;
            }
            if ui.input_mut(|i| i.consume_shortcut(&black_and_white)) {
                self.open_photo_adjustment(PhotoAdjustment::BLACK_AND_WHITE);
                return;
            }
            let adjustment = if ui.input_mut(|i| i.consume_shortcut(&invert)) {
                Some(PhotoAdjustment::Invert)
            } else if ui.input_mut(|i| i.consume_shortcut(&desaturate)) {
                Some(PhotoAdjustment::Desaturate)
            } else {
                None
            };
            if let Some(adjustment) = adjustment {
                self.session.apply_photo_adjustment(adjustment);
                self.mark_dirty();
                return;
            }
        }

        let undo_sc = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Z);
        let redo_sc = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::Y);
        let dup_sc = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::D);
        let copy_sc = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::C);
        let paste_sc = egui::KeyboardShortcut::new(Modifiers::COMMAND, Key::V);

        if ui.input_mut(|i| i.consume_shortcut(&paste_sc)) {
            self.pending_actions.push(EditorAction::PasteImage);
            return;
        }
        if ui.input_mut(|i| i.consume_shortcut(&undo_sc)) {
            self.undo();
            return;
        }
        if ui.input_mut(|i| i.consume_shortcut(&redo_sc)) {
            self.redo();
            return;
        }
        if ui.input_mut(|i| i.consume_shortcut(&dup_sc))
            && self.session.duplicate_selected(16.0).is_some()
        {
            self.mark_dirty();
            return;
        }
        if ui.input_mut(|i| i.consume_shortcut(&copy_sc))
            && let Some(img) = self.flatten_current()
        {
            self.pending_actions
                .push(EditorAction::CopyImage { image: img });
            return;
        }
        if ui.input(|i| i.key_pressed(Key::Delete)) && self.session.delete_selected() {
            self.mark_dirty();
            return;
        }

        // Single-key tool switching when no modifier held
        if let Some(tool) = ui.input(|input| {
            (!input.modifiers.any())
                .then(|| {
                    EditorTool::ALL.iter().copied().find(|tool| {
                        char_to_egui_key(tool.shortcut_key())
                            .is_some_and(|key| input.key_pressed(key))
                    })
                })
                .flatten()
        }) {
            self.set_tool(tool);
        }
    }

    fn image_origin(&self, img_rect: Rect) -> Pos2 {
        let padding = if self.session.beautify.enabled {
            self.session.beautify.padding.min(512) as f32
        } else {
            0.0
        };
        let (crop_x, crop_y) = self
            .session
            .crop
            .map_or((0.0, 0.0), |crop| (crop.x as f32, crop.y as f32));
        img_rect.min + Vec2::new(padding - crop_x, padding - crop_y) * self.zoom
    }

    fn zoom_by(&mut self, factor: f32, anchor: Vec2) {
        let zoom = (self.zoom * factor).clamp(self.zoom_floor.min(self.zoom), MAX_ZOOM);
        if factor < 1.0 && self.zoom_floor < MIN_ZOOM && zoom == self.zoom_floor {
            self.fit_view = true;
            self.pan = Vec2::ZERO;
        } else if zoom != self.zoom {
            self.fit_view = false;
            self.pan += (anchor - self.pan) * (1.0 - zoom / self.zoom);
        }
        self.zoom = zoom;
    }

    fn handle_canvas_input(&mut self, ui: &mut Ui, resp: &egui::Response, img_rect: Rect) {
        // Middle mouse pan
        let middle_down = ui.input(|i| i.pointer.middle_down());
        if middle_down {
            if let Some(pos) = resp.interact_pointer_pos() {
                if let Some(prev) = self.last_pan_screen
                    && pos != prev
                {
                    self.fit_view = false;
                    self.pan += pos - prev;
                }
                self.last_pan_screen = Some(pos);
            }
            return;
        } else {
            self.last_pan_screen = None;
        }

        let image_origin = self.image_origin(img_rect);
        let to_canvas = |pos: Pos2| -> Point2f {
            Point2f::new(
                (pos.x - image_origin.x) / self.zoom,
                (pos.y - image_origin.y) / self.zoom,
            )
        };

        if resp.drag_started_by(egui::PointerButton::Primary)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let start = ui
                .input(|input| input.pointer.press_origin())
                .unwrap_or(pos);
            let cp = to_canvas(start);
            if self.session.active_tool == EditorTool::Select {
                if let Some(h) = self.session.hit_test_resize_handle(cp, 8.0 / self.zoom) {
                    self.active_resize = Some(h);
                } else if self.session.select_at(cp, 6.0 / self.zoom).is_some() {
                    self.moving_selected = true;
                }
                self.drag_current_canvas = Some(cp);
            } else if self.session.active_tool == EditorTool::Step {
                let n = self.session.allocate_step_number();
                self.session.add_annotation(
                    AnnotationKind::Step {
                        center: cp,
                        radius: 16.0,
                        number: n,
                        tail: None,
                    },
                    None,
                );
                self.mark_dirty();
            } else {
                self.drag_start_canvas = Some(cp);
                self.drag_current_canvas = Some(to_canvas(pos));
                if self.photo_marquee.is_some() {
                    self.marquee_mode = ui.input(|input| marquee_mode(input.modifiers));
                }
                if self.session.active_tool == EditorTool::Freehand {
                    self.freehand_pts = vec![cp, to_canvas(pos)];
                }
            }
        } else if resp.dragged_by(egui::PointerButton::Primary)
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let cp = to_canvas(pos);
            if let Some(handle) = self.active_resize {
                if let Some(prev) = self.drag_current_canvas {
                    let dx = cp.x - prev.x;
                    let dy = cp.y - prev.y;
                    if self.session.update_selected_annotation(|ann| {
                        let next_r = handle.apply_drag(ann.bounding_rect(), dx, dy);
                        set_annotation_rect(&mut ann.kind, next_r);
                    }) {
                        self.mark_dirty();
                    }
                }
                self.drag_current_canvas = Some(cp);
            } else if self.moving_selected {
                if let Some(prev) = self.drag_current_canvas
                    && self.session.nudge_selected(cp.x - prev.x, cp.y - prev.y)
                {
                    self.mark_dirty();
                }
                self.drag_current_canvas = Some(cp);
            } else if self.drag_start_canvas.is_some() {
                self.drag_current_canvas = Some(cp);
                if self.session.active_tool == EditorTool::Freehand {
                    self.freehand_pts.push(cp);
                }
            }
        } else if resp.drag_stopped_by(egui::PointerButton::Primary) {
            self.active_resize = None;
            self.moving_selected = false;
            let end = resp
                .interact_pointer_pos()
                .map(to_canvas)
                .or(self.drag_current_canvas.take());
            if let (Some(a), Some(b)) = (self.drag_start_canvas.take(), end) {
                if self.session.active_tool == EditorTool::Freehand {
                    self.freehand_pts.push(b);
                }
                self.commit_drawn_tool(a, b);
            }
            self.freehand_pts.clear();
        } else if resp.clicked()
            && let Some(pos) = resp.interact_pointer_pos()
        {
            let cp = to_canvas(pos);
            if let Some(shape) = self.photo_marquee {
                let mode = ui.input(|input| marquee_mode(input.modifiers));
                if matches!(shape, MarqueeShape::Row | MarqueeShape::Column) {
                    self.select_photo_marquee(Rect2f::new(cp.x, cp.y, 0.0, 0.0), shape, mode);
                } else if mode == SelectionMode::Replace {
                    self.change_photo_selection(false);
                }
            } else if self.session.active_tool == EditorTool::Select {
                self.session.select_at(cp, 6.0 / self.zoom);
            } else if self.session.active_tool == EditorTool::Cursor {
                self.pending_actions.push(EditorAction::InsertCursor {
                    kind: self.cursor_stamp,
                    rect: Rect2f::new(cp.x, cp.y, 32.0, 32.0),
                });
            }
        }
    }

    fn commit_drawn_tool(&mut self, a: Point2f, b: Point2f) {
        let rect = Rect2f::from_points(a, b);
        if let Some(shape) = self.photo_marquee {
            let rect = if matches!(shape, MarqueeShape::Row | MarqueeShape::Column) {
                Rect2f::new(a.x, a.y, 0.0, 0.0)
            } else {
                rect
            };
            self.select_photo_marquee(rect, shape, self.marquee_mode);
            return;
        }
        if rect.width < 3.0 && rect.height < 3.0 && self.session.active_tool != EditorTool::Freehand
        {
            return;
        }
        let kind = match self.session.active_tool {
            EditorTool::Select => return,
            EditorTool::Rectangle => AnnotationKind::Rectangle { rect },
            EditorTool::Ellipse => AnnotationKind::Ellipse { rect },
            EditorTool::Line => AnnotationKind::Line { start: a, end: b },
            EditorTool::Arrow => AnnotationKind::Arrow { start: a, end: b },
            EditorTool::Freehand if self.session.photo_project().is_some() => {
                let points = std::mem::take(&mut self.freehand_pts);
                match self.session.paint_photo_layer(&points) {
                    Ok(true) => self.mark_dirty(),
                    Ok(false) if !self.session.can_adjust_photo_layer() => {
                        self.set_status_note("Show and unlock this layer before painting.".into());
                    }
                    Ok(false) => {}
                    Err(error) => self.set_status_note(error.to_string()),
                }
                return;
            }
            EditorTool::Freehand => AnnotationKind::Freehand {
                points: std::mem::take(&mut self.freehand_pts),
            },
            EditorTool::Text => AnnotationKind::Text {
                rect,
                text: self.text_draft.clone(),
            },
            EditorTool::SpeechBalloon => AnnotationKind::SpeechBalloon {
                rect,
                text: self.text_draft.clone(),
                tail: None,
            },
            EditorTool::Step => {
                let n = self.session.allocate_step_number();
                AnnotationKind::Step {
                    center: a,
                    radius: 16.0,
                    number: n,
                    tail: Some(b),
                }
            }
            EditorTool::Highlight => AnnotationKind::Highlight { rect },
            EditorTool::SmartEraser => AnnotationKind::SmartEraser { rect },
            EditorTool::Blur => AnnotationKind::Blur { rect },
            EditorTool::Pixelate => AnnotationKind::Pixelate { rect },
            EditorTool::Magnify => AnnotationKind::Magnify {
                rect,
                ellipse: true,
            },
            EditorTool::Spotlight => AnnotationKind::Spotlight {
                rect,
                ellipse: false,
            },
            EditorTool::Clone => AnnotationKind::CloneStamp {
                src_origin: Point2f::new((rect.x - 40.0).max(0.0), rect.y),
                dst_rect: rect,
            },
            EditorTool::Emoji => {
                if !self.sticker_draft.trim().is_empty() {
                    self.pending_actions.push(EditorAction::InsertSticker {
                        label: self.sticker_draft.clone(),
                        rect,
                    });
                }
                return;
            }
            EditorTool::Cursor => {
                self.pending_actions.push(EditorAction::InsertCursor {
                    kind: self.cursor_stamp,
                    rect,
                });
                return;
            }
            EditorTool::Image => return,
            EditorTool::Crop => {
                let _ = self.session.set_crop(PixelRect {
                    x: rect.x.max(0.0) as u32,
                    y: rect.y.max(0.0) as u32,
                    width: rect.width.max(1.0) as u32,
                    height: rect.height.max(1.0) as u32,
                });
                self.mark_dirty();
                return;
            }
            EditorTool::CutOut => {
                let base = self.session.base_image();
                let (axis, start, extent, limit) = if rect.width > rect.height {
                    (CutAxis::Columns, rect.x, rect.width, base.width)
                } else {
                    (CutAxis::Rows, rect.y, rect.height, base.height)
                };
                let end = ((start + extent).round() as u32).min(limit);
                match self.session.cut_out(axis, start.round() as u32, end) {
                    Ok(()) => self.mark_dirty(),
                    Err(error) => self.set_status_note(error.to_string()),
                }
                return;
            }
        };
        self.session.add_annotation(kind, None);
        self.mark_dirty();
    }

    fn select_photo_marquee(&mut self, rect: Rect2f, shape: MarqueeShape, mode: SelectionMode) {
        match self.session.select_photo_marquee(rect, shape, mode) {
            Ok(true) => self.mark_dirty(),
            Ok(false) => {}
            Err(error) => self.set_status_note(error.to_string()),
        }
    }

    fn select_all_photo(&mut self) {
        let base = self.session.base_image();
        let crop = self.session.crop.unwrap_or(PixelRect {
            x: 0,
            y: 0,
            width: base.width,
            height: base.height,
        });
        self.select_photo_marquee(
            Rect2f::new(
                crop.x as f32,
                crop.y as f32,
                crop.width as f32,
                crop.height as f32,
            ),
            MarqueeShape::Rectangle,
            SelectionMode::Replace,
        );
    }

    fn change_photo_selection(&mut self, reselect: bool) {
        let changed = if reselect {
            self.session.reselect_photo()
        } else {
            self.session.set_photo_selection(None)
        };
        if changed {
            self.mark_dirty();
        }
    }

    fn apply_selection_edit(&mut self, edit: SelectionEdit, size: f32) {
        match self.session.modify_photo_selection(edit, size) {
            Ok(true) => self.mark_dirty(),
            Ok(false) => {}
            Err(error) => self.set_status_note(error.to_string()),
        }
    }

    fn apply_photo_filter(&mut self, filter: PhotoFilter) {
        self.last_photo_filter = Some(filter);
        if self.session.apply_photo_filter(filter) {
            self.mark_dirty();
        }
    }

    fn update_photo_selection_outline(&mut self) {
        let current = &self.session.photo_selection;
        match (&self.selection_outline_source, current) {
            (Some(previous), Some(current)) if Arc::ptr_eq(previous, current) => return,
            (None, None) => return,
            _ => {}
        }
        self.selection_outline_source.clone_from(current);
        self.selection_edges.clear();
        self.selection_outline = current.as_ref().and_then(|mask| {
            if let Some(edges) = stohs_editor::photo_selection::outline(mask) {
                self.selection_edges = edges;
                return None;
            }
            let (mut left, mut top, mut right, mut bottom) = (mask.width, mask.height, 0, 0);
            for (y, row) in mask
                .pixels
                .chunks_exact(mask.width as usize * 4)
                .enumerate()
            {
                for (x, pixel) in row.as_chunks::<4>().0.iter().enumerate() {
                    if pixel[3] != 0 && pixel[..3].iter().any(|&channel| channel != 0) {
                        left = left.min(x as u32);
                        top = top.min(y as u32);
                        right = right.max(x as u32 + 1);
                        bottom = bottom.max(y as u32 + 1);
                    }
                }
            }
            // shortcut: show bounds when the contour exceeds the interactive draw budget.
            (left < right && top < bottom).then(|| {
                Rect2f::new(
                    left as f32,
                    top as f32,
                    (right - left) as f32,
                    (bottom - top) as f32,
                )
            })
        });
    }
}

fn marquee_mode(modifiers: Modifiers) -> SelectionMode {
    match (modifiers.shift, modifiers.alt) {
        (true, true) => SelectionMode::Intersect,
        (true, false) => SelectionMode::Add,
        (false, true) => SelectionMode::Subtract,
        (false, false) => SelectionMode::Replace,
    }
}

fn set_annotation_rect(kind: &mut AnnotationKind, new_r: Rect2f) {
    match kind {
        AnnotationKind::Rectangle { rect }
        | AnnotationKind::Ellipse { rect }
        | AnnotationKind::Highlight { rect }
        | AnnotationKind::SmartEraser { rect }
        | AnnotationKind::Blur { rect }
        | AnnotationKind::Pixelate { rect }
        | AnnotationKind::Magnify { rect, .. }
        | AnnotationKind::Spotlight { rect, .. }
        | AnnotationKind::Text { rect, .. }
        | AnnotationKind::SpeechBalloon { rect, .. }
        | AnnotationKind::StickerEmoji { rect, .. }
        | AnnotationKind::OverlayImage { rect, .. } => *rect = new_r,
        AnnotationKind::Line { start, end } | AnnotationKind::Arrow { start, end } => {
            *start = Point2f::new(new_r.x, new_r.y);
            *end = Point2f::new(new_r.x + new_r.width, new_r.y + new_r.height);
        }
        _ => {}
    }
}

fn char_to_egui_key(ch: char) -> Option<Key> {
    Some(match ch.to_ascii_uppercase() {
        'A' => Key::A,
        'B' => Key::B,
        'C' => Key::C,
        'D' => Key::D,
        'E' => Key::E,
        'F' => Key::F,
        'H' => Key::H,
        'I' => Key::I,
        'J' => Key::J,
        'K' => Key::K,
        'L' => Key::L,
        'M' => Key::M,
        'N' => Key::N,
        'O' => Key::O,
        'P' => Key::P,
        'R' => Key::R,
        'S' => Key::S,
        'T' => Key::T,
        'U' => Key::U,
        'V' => Key::V,
        'W' => Key::W,
        _ => return None,
    })
}

fn editor_toolbar_menu(ui: &mut Ui, label: &str, width: f32, content: impl FnOnce(&mut Ui)) {
    let (response, _) = egui::containers::menu::MenuButton::from_button(
        egui::Button::new(label)
            .min_size(egui::vec2(width, 44.0))
            .corner_radius(8.0)
            .truncate(),
    )
    .ui(ui, content);
    response.on_hover_text(label);
}

fn file_command(
    ui: &mut Ui,
    caption: &str,
    name: &str,
    shortcut: &str,
    width: f32,
    primary: bool,
) -> bool {
    let tokens = ThemeTokens::for_ui(ui);
    let color = if primary {
        tokens.accent_fg
    } else {
        tokens.text_primary
    };
    let mut text = egui::text::LayoutJob {
        halign: egui::Align::Center,
        ..Default::default()
    };
    text.append(
        caption,
        0.0,
        egui::TextFormat::simple(egui::FontId::proportional(14.0), color),
    );
    text.append(
        &format!("\n{}", shortcut.replace(" + ", "+")),
        0.0,
        egui::TextFormat::simple(
            egui::FontId::monospace(10.0),
            if primary {
                tokens.accent_fg
            } else {
                tokens.text_secondary
            },
        ),
    );
    let mut button = egui::Button::new(text).corner_radius(8.0);
    if primary {
        button = button.fill(tokens.accent);
    }
    let response = ui.add_sized(egui::vec2(width, 54.0), button);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
    ui.ctx()
        .accesskit_node_builder(response.id, |node| node.set_keyboard_shortcut(shortcut));
    response.on_hover_text(name).clicked()
}

fn zoom_button(ui: &mut Ui, text: &str, description: &str, width: f32) -> bool {
    let response = ui.add_sized(
        egui::vec2(width, 44.0),
        egui::Button::new(text).corner_radius(8.0).truncate(),
    );
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, description));
    response.on_hover_text(description).clicked()
}

fn editor_modal(ui: &Ui, name: &'static str) -> egui::Modal {
    egui::Modal::new(egui::Id::unique(name)).frame(section_card_frame(ui))
}

fn editor_modal_actions(ui: &mut Ui, cancel: &str, apply: &str) -> bool {
    ui.add_space(6.0);
    ui.separator();
    ui.horizontal_wrapped(|ui| {
        let width = action_width(ui, 2);
        if action_button(ui, cancel, width, false).clicked() {
            ui.close();
        }
        action_button(ui, apply, width, true).clicked()
    })
    .inner
}

fn photo_blend_label(language: SupportedLanguage, mode: PhotoBlendMode) -> &'static str {
    let key = match mode {
        PhotoBlendMode::PassThrough => "StohsUi_BlendPassThrough",
        PhotoBlendMode::Normal => "StohsUi_BlendNormal",
        PhotoBlendMode::Darken => "StohsUi_BlendDarken",
        PhotoBlendMode::Multiply => "StohsUi_BlendMultiply",
        PhotoBlendMode::ColorBurn => "StohsUi_BlendColorBurn",
        PhotoBlendMode::Lighten => "StohsUi_BlendLighten",
        PhotoBlendMode::Screen => "StohsUi_BlendScreen",
        PhotoBlendMode::ColorDodge => "StohsUi_BlendColorDodge",
        PhotoBlendMode::Overlay => "StohsUi_BlendOverlay",
        PhotoBlendMode::SoftLight => "StohsUi_BlendSoftLight",
        PhotoBlendMode::HardLight => "StohsUi_BlendHardLight",
        PhotoBlendMode::Difference => "StohsUi_BlendDifference",
        PhotoBlendMode::Exclusion => "StohsUi_BlendExclusion",
        PhotoBlendMode::Hue => "StohsUi_BlendHue",
        PhotoBlendMode::Saturation => "StohsUi_BlendSaturation",
        PhotoBlendMode::Color => "StohsUi_BlendColor",
        PhotoBlendMode::Luminosity => "StohsUi_BlendLuminosity",
        PhotoBlendMode::Behind => "StohsUi_BlendBehind",
        PhotoBlendMode::Clear => "StohsUi_BlendClear",
    };
    translate(language, key, mode.label())
}

fn selection_edit_text(
    language: SupportedLanguage,
    edit: SelectionEdit,
) -> (&'static str, &'static str) {
    let (short_key, short, title_key, title) = match edit {
        SelectionEdit::Border => (
            "StohsUi_PhotoBorder",
            "Border",
            "StohsUi_PhotoBorderSelection",
            "Border selection",
        ),
        SelectionEdit::Smooth => (
            "StohsUi_PhotoSmooth",
            "Smooth",
            "StohsUi_PhotoSmoothSelection",
            "Smooth selection",
        ),
        SelectionEdit::Expand => (
            "StohsUi_PhotoExpand",
            "Expand",
            "StohsUi_PhotoExpandSelection",
            "Expand selection",
        ),
        SelectionEdit::Contract => (
            "StohsUi_PhotoContract",
            "Contract",
            "StohsUi_PhotoContractSelection",
            "Contract selection",
        ),
        SelectionEdit::Feather => (
            "StohsUi_PhotoFeather",
            "Feather",
            "StohsUi_PhotoFeatherSelection",
            "Feather selection",
        ),
        SelectionEdit::Inverse => (
            "StohsUi_PhotoInverse",
            "Inverse",
            "StohsUi_PhotoInverseSelection",
            "Inverse selection",
        ),
    };
    (
        translate(language, short_key, short),
        translate(language, title_key, title),
    )
}

fn draw_photo_histogram(ui: &mut Ui, counts: &[u32; 256]) {
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().min(320.0), 80.0),
        Sense::hover(),
    );
    let max = counts.iter().copied().max().unwrap_or(0).max(1) as f32;
    let stroke = Stroke::new(1.0, ui.visuals().text_color());
    for (index, count) in counts
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, count)| *count > 0)
    {
        let x = rect.left() + rect.width() * index as f32 / 255.0;
        let height = rect.height() * count as f32 / max;
        ui.painter()
            .vline(x, (rect.bottom() - height)..=rect.bottom(), stroke);
    }
}
