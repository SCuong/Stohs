//! Raster-only subset of the GPL C# Photo Editor's SXPE document format.

use std::fs::File;
use std::io::{self, Cursor, Read, Write};
use std::path::Path;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use stohs_core::config::PngBitDepth;
use stohs_core::image_io::{
    MAX_IMAGE_BYTES, MAX_IMAGE_DIM, PixelRect, RgbaImage, decode_png, encode_png,
};
use zip::{ZipArchive, ZipWriter, write::SimpleFileOptions};

type ProjectResult<T> = Result<T, Box<dyn std::error::Error>>;

pub(crate) const MAX_LAYERS: usize = 1024;
const MAX_MANIFEST_BYTES: u64 = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct PhotoProject {
    pub width: u32,
    pub height: u32,
    pub resolution: f32,
    pub active: usize,
    pub layers: Vec<PhotoLayer>,
    pub selection: Option<Arc<RgbaImage>>,
    metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLayer {
    pub name: String,
    pub image: Option<Arc<RgbaImage>>,
    pub depth: usize,
    pub x: i32,
    pub y: i32,
    pub visible: bool,
    pub opacity: f32,
    pub blend_mode: PhotoBlendMode,
    pub mask: Option<Arc<RgbaImage>>,
    pub mask_enabled: bool,
    pub lock_all: bool,
    pub lock_transparency: bool,
    pub lock_pixels: bool,
    pub lock_position: bool,
    pub background: bool,
    metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PhotoBlendMode {
    PassThrough,
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    ColorDodge,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
    Behind,
    Clear,
}

impl PhotoBlendMode {
    pub const ALL: [Self; 18] = [
        Self::Normal,
        Self::Darken,
        Self::Multiply,
        Self::ColorBurn,
        Self::Lighten,
        Self::Screen,
        Self::ColorDodge,
        Self::Overlay,
        Self::SoftLight,
        Self::HardLight,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
        Self::Behind,
        Self::Clear,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Normal => "Normal",
            Self::PassThrough => "Pass Through",
            Self::Darken => "Darken",
            Self::Multiply => "Multiply",
            Self::ColorBurn => "Color Burn",
            Self::ColorDodge => "Color Dodge",
            Self::Lighten => "Lighten",
            Self::Screen => "Screen",
            Self::Overlay => "Overlay",
            Self::SoftLight => "Soft Light",
            Self::HardLight => "Hard Light",
            Self::Difference => "Difference",
            Self::Exclusion => "Exclusion",
            Self::Hue => "Hue",
            Self::Saturation => "Saturation",
            Self::Color => "Color",
            Self::Luminosity => "Luminosity",
            Self::Behind => "Behind",
            Self::Clear => "Clear",
        }
    }
}

impl PhotoLayer {
    pub fn new(name: String, image: Arc<RgbaImage>) -> Self {
        Self::with_image(name, Some(image), PhotoBlendMode::Normal)
    }

    pub(crate) fn group(name: String) -> Self {
        Self::with_image(name, None, PhotoBlendMode::PassThrough)
    }

    fn with_image(name: String, image: Option<Arc<RgbaImage>>, blend_mode: PhotoBlendMode) -> Self {
        Self {
            name,
            image,
            depth: 0,
            x: 0,
            y: 0,
            visible: true,
            opacity: 1.0,
            blend_mode,
            mask: None,
            mask_enabled: true,
            lock_all: false,
            lock_transparency: false,
            lock_pixels: false,
            lock_position: false,
            background: false,
            metadata: Default::default(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Manifest {
    version: u32,
    width: u32,
    height: u32,
    resolution: f32,
    active_layer_index: i32,
    layers: Vec<LayerEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    selection: Option<String>,
    #[serde(flatten)]
    metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LayerEntry {
    kind: String,
    name: String,
    pixels: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    children: Option<Vec<LayerEntry>>,
    offset_x: i32,
    offset_y: i32,
    visible: bool,
    opacity: f32,
    fill_opacity: f32,
    blend_mode: PhotoBlendMode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mask: Option<String>,
    #[serde(default = "mask_enabled_by_default")]
    mask_enabled: bool,
    clipped: bool,
    lock_all: bool,
    lock_transparency: bool,
    lock_pixels: bool,
    lock_position: bool,
    background: bool,
    #[serde(flatten)]
    metadata: serde_json::Map<String, serde_json::Value>,
}

fn mask_enabled_by_default() -> bool {
    true
}

impl PhotoProject {
    /// Selecting a layer for viewing does not change the saved document contents.
    pub fn contents_match(&self, other: &Self) -> bool {
        self.width == other.width
            && self.height == other.height
            && self.resolution == other.resolution
            && self.layers == other.layers
            && self.selection == other.selection
            && self.metadata == other.metadata
    }

    pub fn panel_order(&self) -> Vec<usize> {
        fn siblings(project: &PhotoProject, start: usize, end: usize, order: &mut Vec<usize>) {
            let mut index = end;
            while index > start {
                let next = index;
                let depth = project.layers[start].depth;
                index -= 1;
                while project.layers[index].depth > depth {
                    index -= 1;
                }
                order.push(index);
                if index + 1 < next {
                    siblings(project, index + 1, next, order);
                }
            }
        }
        let mut order = Vec::with_capacity(self.layers.len());
        siblings(self, 0, self.layers.len(), &mut order);
        order
    }

    pub fn subtree_end(&self, index: usize) -> usize {
        let depth = self.layers[index].depth;
        self.layers[index + 1..]
            .iter()
            .position(|layer| layer.depth <= depth)
            .map_or(self.layers.len(), |offset| index + 1 + offset)
    }

    pub fn sibling(&self, index: usize, above: bool) -> Option<usize> {
        let depth = self.layers[index].depth;
        let sibling = if above {
            Some(self.subtree_end(index))
        } else {
            self.layers[..index]
                .iter()
                .rposition(|layer| layer.depth <= depth)
        }?;
        self.layers
            .get(sibling)
            .filter(|layer| layer.depth == depth)
            .map(|_| sibling)
    }

    pub fn move_active(&mut self, above: bool) {
        let start = self.active;
        let Some(other) = self.sibling(start, above) else {
            return;
        };
        if above {
            let end = self.subtree_end(other);
            let middle = other - start;
            self.layers[start..end].rotate_left(middle);
            self.active = end - middle;
        } else {
            let end = self.subtree_end(start);
            self.layers[other..end].rotate_left(start - other);
            self.active = other;
        }
    }

    pub fn delete_active(&mut self) -> bool {
        let start = self.active;
        let end = self.subtree_end(start);
        if end - start == self.layers.len() || self.layers[start].lock_all {
            return false;
        }
        self.layers.drain(start..end);
        self.active = start.saturating_sub(1);
        true
    }

    pub(crate) fn insert_above(&mut self, mut layer: PhotoLayer) {
        let selected = &self.layers[self.active];
        let into_group = selected.is_group() && selected.depth < 16 && !selected.lock_all;
        layer.depth = selected.depth + usize::from(into_group);
        self.active = self.subtree_end(self.active);
        self.layers.insert(self.active, layer);
    }

    pub fn crop(&mut self, rect: PixelRect) -> stohs_core::CoreResult<()> {
        if let Some(selection) = &mut self.selection {
            *selection = Arc::new(selection.crop(rect)?);
        }
        for layer in &mut self.layers {
            layer.x = layer.x.saturating_sub(rect.x as i32);
            layer.y = layer.y.saturating_sub(rect.y as i32);
            if let Some(mask) = &mut layer.mask {
                *mask = Arc::new(mask.crop(rect)?);
            }
        }
        self.width = rect.width;
        self.height = rect.height;
        Ok(())
    }

    pub(crate) fn fits_layer_bytes(&self, added: usize, removed: usize) -> bool {
        let kept = self
            .layers
            .iter()
            .map(PhotoLayer::pixel_bytes)
            .sum::<usize>()
            + self
                .selection
                .as_ref()
                .map_or(0, |selection| selection.pixels.len());
        kept.saturating_sub(removed).saturating_add(added) <= MAX_IMAGE_BYTES
    }

    pub fn from_image(image: Arc<RgbaImage>) -> Self {
        Self {
            width: image.width,
            height: image.height,
            resolution: 72.0,
            active: 0,
            layers: vec![PhotoLayer::new("Background".into(), image)],
            selection: None,
            metadata: Default::default(),
        }
    }

    pub fn open(path: &Path) -> ProjectResult<Self> {
        let mut zip = ZipArchive::new(File::open(path)?)?;
        let manifest: Manifest =
            serde_json::from_slice(&read_entry(&mut zip, "document.json", MAX_MANIFEST_BYTES)?)?;
        if manifest.version != 1 {
            return Err("Unsupported SXPE version.".into());
        }
        validate_document(manifest.width, manifest.height, manifest.layers.len())?;
        if !manifest.resolution.is_finite() || manifest.resolution <= 0.0 {
            return Err("Invalid SXPE resolution.".into());
        }
        for (name, value) in &manifest.metadata {
            // C# initializes a count group even when no count markers exist on the canvas.
            if !matches!(name.as_str(), "Application" | "CountGroups")
                && !value.is_null()
                && !value.as_array().is_some_and(Vec::is_empty)
            {
                return Err(format!("This project contains {name}. Open it in the C# Photo Editor to preserve that data.").into());
            }
        }
        let mut budget = MAX_IMAGE_BYTES;
        let selection = manifest
            .selection
            .as_deref()
            .map(|name| read_png(&mut zip, name, &mut budget))
            .transpose()?;
        if selection
            .as_ref()
            .is_some_and(|mask| mask.width != manifest.width || mask.height != manifest.height)
        {
            return Err("The SXPE selection does not match the document size.".into());
        }
        let mut layers = Vec::with_capacity(manifest.layers.len());
        read_layers(
            &mut zip,
            manifest.layers,
            &mut layers,
            &mut budget,
            [manifest.width, manifest.height],
            0,
        )?;
        if layers.is_empty() {
            return Err("SXPE contains no layers.".into());
        }
        let active = if manifest.active_layer_index < 0 {
            layers.len() - 1
        } else {
            usize::try_from(manifest.active_layer_index)?
        };
        if active >= layers.len() {
            return Err("Invalid SXPE active layer index.".into());
        }
        Ok(Self {
            width: manifest.width,
            height: manifest.height,
            resolution: manifest.resolution,
            active,
            layers,
            selection: selection.map(Arc::new),
            metadata: manifest.metadata,
        })
    }

    pub fn encode(&self) -> ProjectResult<Vec<u8>> {
        validate_document(self.width, self.height, self.layers.len())?;
        let mut zip = ZipWriter::new(Cursor::new(Vec::new()));
        let mut manifest = Manifest {
            version: 1,
            width: self.width,
            height: self.height,
            resolution: self.resolution,
            active_layer_index: i32::try_from(self.active)?,
            layers: Vec::with_capacity(self.layers.len()),
            selection: None,
            metadata: self.metadata.clone(),
        };
        if let Some(selection) = &self.selection {
            let name = "selection/0000.png";
            zip.start_file(
                name,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )?;
            zip.write_all(&encode_png(selection, PngBitDepth::Bit32, 1)?)?;
            manifest.selection = Some(name.into());
        }
        let mut remaining = self.layers.iter().enumerate().peekable();
        manifest.layers = write_layers(&mut zip, &mut remaining, 0)?;
        zip.start_file(
            "document.json",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        serde_json::to_writer(&mut zip, &manifest)?;
        Ok(zip.finish()?.into_inner())
    }
}

type LayerRows<'a> = std::iter::Peekable<std::iter::Enumerate<std::slice::Iter<'a, PhotoLayer>>>;

fn read_layers(
    zip: &mut ZipArchive<File>,
    entries: Vec<LayerEntry>,
    rows: &mut Vec<PhotoLayer>,
    budget: &mut usize,
    size: [u32; 2],
    depth: usize,
) -> ProjectResult<()> {
    if depth > 16 {
        return Err("SXPE group nesting exceeds the supported limit.".into());
    }
    for mut entry in entries {
        let group = entry.kind == "Group";
        if rows.len() >= MAX_LAYERS
            || (!group && entry.kind != "Raster")
            || entry.clipped
            || entry.fill_opacity != 1.0
            || !(0.0..=1.0).contains(&entry.opacity)
            || ["Style", "LabelColor", "Adjustment", "Artboard"]
                .iter()
                .any(|key| {
                    entry
                        .metadata
                        .get(*key)
                        .is_some_and(|value| !value.is_null())
                })
            || entry
                .metadata
                .get("LinkId")
                .is_some_and(|value| value.as_i64() != Some(0))
            || (!group && entry.children.is_some())
            || (group && entry.pixels.is_some())
        {
            return Err(format!(
                "Layer {} uses unsupported SXPE features. Open the original in C#.",
                entry.name
            )
            .into());
        }
        let image = if group {
            None
        } else {
            Some(Arc::new(read_png(
                zip,
                entry
                    .pixels
                    .as_deref()
                    .ok_or("SXPE raster layer has no pixels.")?,
                budget,
            )?))
        };
        let mask = entry
            .mask
            .as_deref()
            .map(|path| read_png(zip, path, budget))
            .transpose()?;
        if mask
            .as_ref()
            .is_some_and(|mask| [mask.width, mask.height] != size)
        {
            return Err("The SXPE layer mask does not match the document size.".into());
        }
        rows.push(PhotoLayer {
            name: entry.name,
            image,
            depth,
            x: entry.offset_x,
            y: entry.offset_y,
            visible: entry.visible,
            opacity: entry.opacity,
            blend_mode: entry.blend_mode,
            mask: mask.map(Arc::new),
            mask_enabled: entry.mask_enabled,
            lock_all: entry.lock_all,
            lock_transparency: entry.lock_transparency,
            lock_pixels: entry.lock_pixels,
            lock_position: entry.lock_position,
            background: entry.background,
            metadata: entry.metadata,
        });
        if let Some(children) = entry.children.take() {
            read_layers(zip, children, rows, budget, size, depth + 1)?;
        }
    }
    Ok(())
}

fn write_layers(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    rows: &mut LayerRows<'_>,
    depth: usize,
) -> ProjectResult<Vec<LayerEntry>> {
    let mut entries = Vec::new();
    while let Some(&(index, layer)) = rows.peek() {
        if layer.depth < depth {
            break;
        }
        if layer.depth != depth {
            return Err("The SXPE layer order is invalid.".into());
        }
        rows.next();
        let pixels = layer
            .image
            .as_ref()
            .map(|image| write_layer_png(zip, format!("layers/{index:04}.png"), image))
            .transpose()?;
        let mask = layer
            .mask
            .as_ref()
            .map(|image| write_layer_png(zip, format!("masks/{index:04}.png"), image))
            .transpose()?;
        let group = layer.is_group();
        entries.push(LayerEntry {
            kind: if group {
                "Group".into()
            } else {
                "Raster".into()
            },
            name: layer.name.clone(),
            pixels,
            children: if group {
                Some(write_layers(zip, rows, depth + 1)?)
            } else {
                None
            },
            offset_x: layer.x,
            offset_y: layer.y,
            visible: layer.visible,
            opacity: layer.opacity,
            fill_opacity: 1.0,
            blend_mode: layer.blend_mode,
            mask,
            mask_enabled: layer.mask_enabled,
            clipped: false,
            lock_all: layer.lock_all,
            lock_transparency: layer.lock_transparency,
            lock_pixels: layer.lock_pixels,
            lock_position: layer.lock_position,
            background: layer.background,
            metadata: layer.metadata.clone(),
        });
    }
    Ok(entries)
}

fn write_layer_png(
    zip: &mut ZipWriter<Cursor<Vec<u8>>>,
    name: String,
    image: &RgbaImage,
) -> ProjectResult<String> {
    zip.start_file(
        &name,
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )?;
    zip.write_all(&encode_png(image, PngBitDepth::Bit32, 1)?)?;
    Ok(name)
}
pub(crate) fn mask_pixel_coverage([r, g, b, a]: [u8; 4]) -> u8 {
    let luma = 299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b);
    (luma * u32::from(a) / 255_000) as u8
}

pub(crate) fn selection_coverage(selection: &RgbaImage, x: i64, y: i64) -> u8 {
    if !(0..i64::from(selection.width)).contains(&x)
        || !(0..i64::from(selection.height)).contains(&y)
    {
        return 0;
    }
    mask_pixel_coverage(
        selection.pixels.as_chunks::<4>().0[y as usize * selection.width as usize + x as usize],
    )
}

impl PhotoLayer {
    pub fn is_group(&self) -> bool {
        self.image.is_none()
    }

    pub(crate) fn pixel_bytes(&self) -> usize {
        self.image.as_ref().map_or(0, |image| image.pixels.len())
            + self.mask.as_ref().map_or(0, |mask| mask.pixels.len())
    }
}

fn read_png(
    zip: &mut ZipArchive<File>,
    name: &str,
    budget: &mut usize,
) -> ProjectResult<RgbaImage> {
    let bytes = read_entry(zip, name, MAX_IMAGE_BYTES as u64)?;
    // Check the IHDR before allocating the decoded layer or mask.
    let dimensions = bytes.get(16..24).ok_or("Invalid SXPE PNG header.")?;
    let w = u32::from_be_bytes(dimensions[..4].try_into()?);
    let h = u32::from_be_bytes(dimensions[4..].try_into()?);
    let length = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(4);
    if length > *budget as u64 {
        return Err("The decoded SXPE layers and masks exceed the image memory limit.".into());
    }
    let image = decode_png(&bytes)?;
    *budget = budget
        .checked_sub(image.pixels.len())
        .ok_or("SXPE decoded image exceeded its memory limit.")?;
    Ok(image)
}

fn validate_document(width: u32, height: u32, layers: usize) -> ProjectResult<()> {
    if width == 0
        || height == 0
        || width > MAX_IMAGE_DIM
        || height > MAX_IMAGE_DIM
        || u64::from(width) * u64::from(height) * 4 > MAX_IMAGE_BYTES as u64
        || !(1..=MAX_LAYERS).contains(&layers)
    {
        return Err("SXPE dimensions or layer count exceed supported limits.".into());
    }
    Ok(())
}

fn read_entry(zip: &mut ZipArchive<File>, name: &str, limit: u64) -> ProjectResult<Vec<u8>> {
    let entry = zip.by_name(name)?;
    if entry.size() > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "SXPE archive entry exceeds its size limit.",
        )
        .into());
    }
    let mut bytes = Vec::new();
    entry.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err("SXPE archive entry exceeds its size limit.".into());
    }
    Ok(bytes)
}
