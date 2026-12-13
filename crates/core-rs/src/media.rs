use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use chrono_tz::Tz;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, GenericImageView, ImageDecoder, ImageFormat, ImageReader, Limits};

use crate::error::{CoreError, CoreResult};
use crate::models::sha256_hex;
use crate::time::{next_ulid, now_utc_iso, utc_to_local_year_month};

pub const MAX_IMAGE_DIM: u32 = 2048;
pub const THUMB_IMAGE_DIM: u32 = 300;
/// Maximum accepted raw input image size (25 MiB).
pub const MAX_INPUT_IMAGE_BYTES: usize = 25 * 1024 * 1024;
/// Maximum decoded image dimension to defend against decompression bombs.
pub const MAX_DECODE_DIM: u32 = 16_384;
/// Maximum decoded pixel buffer allocation (256 MiB).
pub const MAX_DECODE_ALLOC: u64 = 256 * 1024 * 1024;
const JPEG_MAIN_QUALITY: u8 = 84;
const JPEG_THUMB_QUALITY: u8 = 80;

pub struct ProcessedImage {
    pub id: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
    pub size_bytes: u64,
    pub sha256: String,
    pub drive_rel_path: String,
    pub local_path: PathBuf,
    pub local_thumb_path: PathBuf,
    pub created_at: String,
}

/// Allowed safe raster image MIME types (excludes SVG/HTML to prevent active content injection).
pub fn is_allowed_image_mime(mime: &str) -> bool {
    let base = mime.split(';').next().unwrap_or("").trim();
    matches!(
        base.to_ascii_lowercase().as_str(),
        "image/webp" | "image/jpeg" | "image/jpg" | "image/png" | "image/gif" | "image/bmp"
    )
}

/// Normalize an image MIME type to a safe canonical value, defaulting to `image/webp` if untrusted.
pub fn sanitize_image_mime(mime: &str) -> String {
    let base = mime.split(';').next().unwrap_or("").trim().to_ascii_lowercase();
    match base.as_str() {
        "image/webp" => "image/webp".to_string(),
        "image/jpeg" | "image/jpg" => "image/jpeg".to_string(),
        "image/png" => "image/png".to_string(),
        "image/gif" => "image/gif".to_string(),
        "image/bmp" => "image/bmp".to_string(),
        _ => "image/webp".to_string(),
    }
}

/// Map a validated image MIME type to its canonical filename extension (without leading dot).
pub fn extension_for_mime(mime: &str) -> &'static str {
    let base = mime.split(';').next().unwrap_or("").trim();
    match base.to_ascii_lowercase().as_str() {
        "image/jpeg" | "image/jpg" => "jpg",
        "image/png" => "png",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        _ => "webp",
    }
}

fn has_meaningful_alpha(img: &DynamicImage) -> bool {
    if !img.color().has_alpha() {
        return false;
    }
    let rgba = img.to_rgba8();
    rgba.pixels().any(|p| p.0[3] < 255)
}

fn encode_image(img: &DynamicImage, use_lossless_webp: bool, jpeg_quality: u8) -> CoreResult<Vec<u8>> {
    let mut buf = Cursor::new(Vec::new());
    if use_lossless_webp {
        img.write_to(&mut buf, ImageFormat::WebP)
            .map_err(|e| CoreError::Image(format!("failed to encode webp: {e}")))?;
    } else {
        let rgb = img.to_rgb8();
        let encoder = JpegEncoder::new_with_quality(&mut buf, jpeg_quality);
        rgb.write_with_encoder(encoder)
            .map_err(|e| CoreError::Image(format!("failed to encode jpeg: {e}")))?;
    }
    Ok(buf.into_inner())
}

/// Decode input image bytes with decompression-bomb limits, apply EXIF orientation,
/// resize to <= 2048px, generate a 300px thumbnail, encode as JPEG (opaque) or WebP (transparent),
/// and write to `<attachments_dir>/YYYY/MM/<id>.<ext>` and `<id>_thumb.<ext>`.
pub fn process_and_save_image(
    attachments_dir: &Path,
    bytes: &[u8],
    tz: Tz,
) -> CoreResult<ProcessedImage> {
    if bytes.is_empty() {
        return Err(CoreError::InvalidArgument("image bytes are empty".into()));
    }
    if bytes.len() > MAX_INPUT_IMAGE_BYTES {
        return Err(CoreError::InvalidArgument(format!(
            "image exceeds maximum allowed size of {} MiB",
            MAX_INPUT_IMAGE_BYTES / (1024 * 1024)
        )));
    }

    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_DECODE_DIM);
    limits.max_image_height = Some(MAX_DECODE_DIM);
    limits.max_alloc = Some(MAX_DECODE_ALLOC);

    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| CoreError::Image(format!("failed to inspect image format: {e}")))?;
    reader.limits(limits);

    let mut decoder = reader
        .into_decoder()
        .map_err(|e| CoreError::Image(format!("failed to decode image header: {e}")))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut img = DynamicImage::from_decoder(decoder)
        .map_err(|e| CoreError::Image(format!("failed to decode image: {e}")))?;
    img.apply_orientation(orientation);

    let (orig_w, orig_h) = img.dimensions();
    if orig_w == 0 || orig_h == 0 {
        return Err(CoreError::Image("decoded image has zero dimensions".into()));
    }

    let main_img = if orig_w > MAX_IMAGE_DIM || orig_h > MAX_IMAGE_DIM {
        img.resize(MAX_IMAGE_DIM, MAX_IMAGE_DIM, FilterType::Lanczos3)
    } else {
        img
    };

    let thumb_img = if main_img.width() > THUMB_IMAGE_DIM || main_img.height() > THUMB_IMAGE_DIM {
        main_img.resize(THUMB_IMAGE_DIM, THUMB_IMAGE_DIM, FilterType::Triangle)
    } else {
        main_img.clone()
    };

    let width = main_img.width();
    let height = main_img.height();

    // Use lossless WebP only when the image genuinely contains transparency; otherwise use lossy JPEG
    // because `image 0.25`'s pure-Rust WebP encoder is lossless-only and bloats photographs 5x-10x.
    let use_webp = has_meaningful_alpha(&main_img);
    let (mime_type, ext) = if use_webp {
        ("image/webp", "webp")
    } else {
        ("image/jpeg", "jpg")
    };

    let main_bytes = encode_image(&main_img, use_webp, JPEG_MAIN_QUALITY)?;
    let thumb_bytes = encode_image(&thumb_img, use_webp, JPEG_THUMB_QUALITY)?;

    let id = next_ulid();
    let created_at = now_utc_iso();
    let (year, month) = utc_to_local_year_month(&created_at, tz)?;

    let rel_dir = format!("{year:04}/{month:02}");
    let target_dir = attachments_dir.join(format!("{year:04}")).join(format!("{month:02}"));
    fs::create_dir_all(&target_dir)?;

    let local_path = target_dir.join(format!("{id}.{ext}"));
    let local_thumb_path = target_dir.join(format!("{id}_thumb.{ext}"));

    fs::write(&local_path, &main_bytes)?;
    fs::write(&local_thumb_path, &thumb_bytes)?;

    let sha256 = sha256_hex(&main_bytes);
    let size_bytes = main_bytes.len() as u64;
    let drive_rel_path = format!("Attachments/{rel_dir}/{id}.{ext}");

    Ok(ProcessedImage {
        id,
        mime_type: mime_type.to_string(),
        width,
        height,
        size_bytes,
        sha256,
        drive_rel_path,
        local_path,
        local_thumb_path,
        created_at,
    })
}
