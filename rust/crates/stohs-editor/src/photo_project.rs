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
    metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct PhotoLayer {
    pub name: String,
    pub image: Arc<RgbaImage>,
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
        Self {
            name,
            image,
            x: 0,
            y: 0,
            visible: true,
            opacity: 1.0,
            blend_mode: PhotoBlendMode::Normal,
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
    #[serde(flatten)]
    metadata: serde_json::Map<String, serde_json::Value>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct LayerEntry {
    kind: String,
    name: String,
    pixels: Option<String>,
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
    pub fn crop(&mut self, rect: PixelRect) -> stohs_core::CoreResult<()> {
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
        let kept: usize = self.layers.iter().map(PhotoLayer::pixel_bytes).sum();
        kept.saturating_sub(removed).saturating_add(added) <= MAX_IMAGE_BYTES
    }

    pub fn from_image(image: Arc<RgbaImage>) -> Self {
        Self {
            width: image.width,
            height: image.height,
            resolution: 72.0,
            active: 0,
            layers: vec![PhotoLayer::new("Background".into(), image)],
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
        let mut layers = Vec::with_capacity(manifest.layers.len());
        for layer in manifest.layers {
            if layer.kind != "Raster"
                || layer.clipped
                || layer.fill_opacity != 1.0
                || !layer.opacity.is_finite()
                || !(0.0..=1.0).contains(&layer.opacity)
                || ["Style", "LabelColor", "Adjustment", "Children"]
                    .iter()
                    .any(|key| {
                        layer
                            .metadata
                            .get(*key)
                            .is_some_and(|value| !value.is_null())
                    })
                || layer
                    .metadata
                    .get("LinkId")
                    .is_some_and(|value| value.as_i64() != Some(0))
            {
                return Err(format!("Layer {} uses SXPE features this build cannot preserve. Open it in the C# Photo Editor.", layer.name).into());
            }
            let name = layer
                .pixels
                .as_deref()
                .ok_or("SXPE raster layer has no pixels.")?;
            let image = read_png(&mut zip, name, &mut budget)?;
            let mask = layer
                .mask
                .as_deref()
                .map(|path| read_png(&mut zip, path, &mut budget))
                .transpose()?;
            if mask
                .as_ref()
                .is_some_and(|mask| mask.width != manifest.width || mask.height != manifest.height)
            {
                return Err("The SXPE layer mask does not match the document size.".into());
            }
            layers.push(PhotoLayer {
                name: layer.name,
                image: Arc::new(image),
                x: layer.offset_x,
                y: layer.offset_y,
                visible: layer.visible,
                opacity: layer.opacity,
                blend_mode: layer.blend_mode,
                mask: mask.map(Arc::new),
                mask_enabled: layer.mask_enabled,
                lock_all: layer.lock_all,
                lock_transparency: layer.lock_transparency,
                lock_pixels: layer.lock_pixels,
                lock_position: layer.lock_position,
                background: layer.background,
                metadata: layer.metadata,
            });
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
            metadata: self.metadata.clone(),
        };
        for (index, layer) in self.layers.iter().enumerate() {
            let pixels = format!("layers/{index:04}.png");
            zip.start_file(
                &pixels,
                SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
            )?;
            zip.write_all(&encode_png(&layer.image, PngBitDepth::Bit32, 1)?)?;
            manifest.layers.push(LayerEntry {
                kind: "Raster".into(),
                name: layer.name.clone(),
                pixels: Some(pixels),
                offset_x: layer.x,
                offset_y: layer.y,
                visible: layer.visible,
                opacity: layer.opacity,
                fill_opacity: 1.0,
                blend_mode: layer.blend_mode,
                mask: if let Some(mask) = &layer.mask {
                    let name = format!("masks/{index:04}.png");
                    zip.start_file(
                        &name,
                        SimpleFileOptions::default()
                            .compression_method(zip::CompressionMethod::Stored),
                    )?;
                    zip.write_all(&encode_png(mask, PngBitDepth::Bit32, 1)?)?;
                    Some(name)
                } else {
                    None
                },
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
        zip.start_file(
            "document.json",
            SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
        )?;
        serde_json::to_writer(&mut zip, &manifest)?;
        Ok(zip.finish()?.into_inner())
    }
}

impl PhotoLayer {
    pub(crate) fn pixel_bytes(&self) -> usize {
        self.image.pixels.len() + self.mask.as_ref().map_or(0, |mask| mask.pixels.len())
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
