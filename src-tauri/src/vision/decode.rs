// SPDX-License-Identifier: GPL-3.0-or-later

//! Safe image decoding with magic-byte validation, file size limits, and pixel limits.

use std::fs;
use std::io::Cursor;
use std::path::Path;

use image::{ImageFormat, ImageReader, Limits, Rgb, RgbImage};
use serde::{Deserialize, Serialize};

use super::error::VisionError;

/// Maximum input file size accepted by default (25 MiB).
pub const DEFAULT_MAX_FILE_BYTES: u64 = 25 * 1024 * 1024;

/// Maximum total pixel count accepted by default (25 megapixels).
pub const DEFAULT_MAX_PIXELS: u64 = 25_000_000;

/// Maximum single image edge length accepted by default.
pub const DEFAULT_MAX_DIMENSION: u32 = 12_000;

/// Maximum memory allocation permitted inside the `image` decoder (256 MiB).
const DEFAULT_MAX_ALLOC_BYTES: u64 = 256 * 1024 * 1024;

/// Supported screenshot raster formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageFormatKind {
    Png,
    Jpeg,
    Webp,
}

impl ImageFormatKind {
    /// Converts into `image::ImageFormat`.
    #[must_use]
    pub const fn to_image_format(self) -> ImageFormat {
        match self {
            Self::Png => ImageFormat::Png,
            Self::Jpeg => ImageFormat::Jpeg,
            Self::Webp => ImageFormat::WebP,
        }
    }
}

/// Configurable safety bounds enforced prior to full image decompression.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DecodeLimits {
    pub max_file_bytes: u64,
    pub max_pixels: u64,
    pub max_dimension: u32,
}

impl Default for DecodeLimits {
    fn default() -> Self {
        Self {
            max_file_bytes: DEFAULT_MAX_FILE_BYTES,
            max_pixels: DEFAULT_MAX_PIXELS,
            max_dimension: DEFAULT_MAX_DIMENSION,
        }
    }
}

/// Safely decoded screenshot converted to opaque 8-bit RGB.
#[derive(Debug, Clone)]
pub struct DecodedImage {
    pub format: ImageFormatKind,
    pub width: u32,
    pub height: u32,
    pub byte_len: u64,
    pub image: RgbImage,
}

/// Validates leading magic bytes for PNG, JPEG, or WebP without trusting file extensions.
pub fn detect_magic_format(bytes: &[u8]) -> Result<ImageFormatKind, VisionError> {
    if bytes.is_empty() {
        return Err(VisionError::EmptyImage);
    }
    const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() >= PNG_MAGIC.len() && bytes[..PNG_MAGIC.len()] == PNG_MAGIC {
        return Ok(ImageFormatKind::Png);
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Ok(ImageFormatKind::Jpeg);
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Ok(ImageFormatKind::Webp);
    }
    Err(VisionError::UnsupportedFormat)
}

/// Decodes raw PNG/JPEG/WebP bytes using [`DecodeLimits::default`].
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DecodedImage, VisionError> {
    decode_image_bytes_with_limits(bytes, DecodeLimits::default())
}

/// Decodes raw PNG/JPEG/WebP bytes while strictly enforcing `limits` before pixel allocation.
pub fn decode_image_bytes_with_limits(
    bytes: &[u8],
    limits: DecodeLimits,
) -> Result<DecodedImage, VisionError> {
    if bytes.is_empty() {
        return Err(VisionError::EmptyImage);
    }
    let byte_len = bytes.len() as u64;
    if byte_len > limits.max_file_bytes {
        return Err(VisionError::FileTooLarge {
            actual: byte_len,
            limit: limits.max_file_bytes,
        });
    }

    let format = detect_magic_format(bytes)?;

    let mut decoder_limits = Limits::default();
    decoder_limits.max_image_width = Some(limits.max_dimension);
    decoder_limits.max_image_height = Some(limits.max_dimension);
    decoder_limits.max_alloc = Some(DEFAULT_MAX_ALLOC_BYTES);

    let mut dim_reader = ImageReader::with_format(Cursor::new(bytes), format.to_image_format());
    dim_reader.limits(decoder_limits.clone());
    let (width, height) =
        dim_reader
            .into_dimensions()
            .map_err(|err| VisionError::DecodeFailed {
                reason: err.to_string(),
            })?;

    let pixels = u64::from(width).saturating_mul(u64::from(height));
    if width == 0 || height == 0 {
        return Err(VisionError::DecodeFailed {
            reason: format!("zero image dimension {width}x{height}"),
        });
    }
    if width > limits.max_dimension || height > limits.max_dimension || pixels > limits.max_pixels {
        return Err(VisionError::ImageDimensionsExceeded {
            width,
            height,
            pixels,
            limit: limits.max_pixels,
        });
    }

    let mut reader = ImageReader::with_format(Cursor::new(bytes), format.to_image_format());
    reader.limits(decoder_limits);
    let dynamic = reader.decode().map_err(|err| VisionError::DecodeFailed {
        reason: err.to_string(),
    })?;

    let rgb = if dynamic.color().has_alpha() {
        let rgba = dynamic.into_rgba8();
        let mut out = RgbImage::new(rgba.width(), rgba.height());
        for (x, y, px) in rgba.enumerate_pixels() {
            let alpha = u16::from(px[3]);
            if alpha == 255 {
                out.put_pixel(x, y, Rgb([px[0], px[1], px[2]]));
            } else {
                // Composite transparent pixels over a neutral light background.
                let inv = 255u16.saturating_sub(alpha);
                let r = ((u16::from(px[0]) * alpha + 255 * inv) / 255) as u8;
                let g = ((u16::from(px[1]) * alpha + 255 * inv) / 255) as u8;
                let b = ((u16::from(px[2]) * alpha + 255 * inv) / 255) as u8;
                out.put_pixel(x, y, Rgb([r, g, b]));
            }
        }
        out
    } else {
        dynamic.into_rgb8()
    };

    Ok(DecodedImage {
        format,
        width: rgb.width(),
        height: rgb.height(),
        byte_len,
        image: rgb,
    })
}

/// Reads and safely decodes a local image file using [`DecodeLimits::default`].
pub fn decode_image_file(path: &Path) -> Result<DecodedImage, VisionError> {
    decode_image_file_with_limits(path, DecodeLimits::default())
}

/// Checks file size metadata before reading bytes from disk, then decodes safely.
pub fn decode_image_file_with_limits(
    path: &Path,
    limits: DecodeLimits,
) -> Result<DecodedImage, VisionError> {
    let meta = fs::metadata(path).map_err(|err| VisionError::IoError {
        path: path.display().to_string(),
        reason: err.to_string(),
    })?;
    if !meta.is_file() {
        return Err(VisionError::IoError {
            path: path.display().to_string(),
            reason: "path is not a regular file".to_string(),
        });
    }
    if meta.len() > limits.max_file_bytes {
        return Err(VisionError::FileTooLarge {
            actual: meta.len(),
            limit: limits.max_file_bytes,
        });
    }
    let bytes = fs::read(path).map_err(|err| VisionError::IoError {
        path: path.display().to_string(),
        reason: err.to_string(),
    })?;
    decode_image_bytes_with_limits(&bytes, limits)
}
