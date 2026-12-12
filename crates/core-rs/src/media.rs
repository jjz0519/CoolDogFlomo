use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use chrono_tz::Tz;
use image::imageops::FilterType;
use image::ImageFormat;

use crate::error::{CoreError, CoreResult};
use crate::models::sha256_hex;
use crate::time::{next_ulid, now_utc_iso, utc_to_local_year_month};

pub const MAX_IMAGE_DIM: u32 = 2048;
pub const THUMB_IMAGE_DIM: u32 = 300;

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

/// Decode input image bytes, resize to <= 2048px, generate a 300px thumbnail,
/// encode both as WebP, and write to `<attachments_dir>/YYYY/MM/<id>.webp` and `<id>_thumb.webp`.
pub fn process_and_save_image(
    attachments_dir: &Path,
    bytes: &[u8],
    tz: Tz,
) -> CoreResult<ProcessedImage> {
    if bytes.is_empty() {
        return Err(CoreError::InvalidArgument("image bytes are empty".into()));
    }

    let img = image::load_from_memory(bytes)
        .map_err(|e| CoreError::Image(format!("failed to decode image: {e}")))?;

    let main_img = if img.width() > MAX_IMAGE_DIM || img.height() > MAX_IMAGE_DIM {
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

    let mut main_buf = Cursor::new(Vec::new());
    main_img
        .write_to(&mut main_buf, ImageFormat::WebP)
        .map_err(|e| CoreError::Image(format!("failed to encode webp: {e}")))?;
    let main_bytes = main_buf.into_inner();

    let mut thumb_buf = Cursor::new(Vec::new());
    thumb_img
        .write_to(&mut thumb_buf, ImageFormat::WebP)
        .map_err(|e| CoreError::Image(format!("failed to encode thumb webp: {e}")))?;
    let thumb_bytes = thumb_buf.into_inner();

    let id = next_ulid();
    let created_at = now_utc_iso();
    let (year, month) = utc_to_local_year_month(&created_at, tz)?;

    let rel_dir = format!("{year:04}/{month:02}");
    let target_dir = attachments_dir.join(format!("{year:04}")).join(format!("{month:02}"));
    fs::create_dir_all(&target_dir)?;

    let local_path = target_dir.join(format!("{id}.webp"));
    let local_thumb_path = target_dir.join(format!("{id}_thumb.webp"));

    fs::write(&local_path, &main_bytes)?;
    fs::write(&local_thumb_path, &thumb_bytes)?;

    let sha256 = sha256_hex(&main_bytes);
    let size_bytes = main_bytes.len() as u64;
    let drive_rel_path = format!("Attachments/{rel_dir}/{id}.webp");

    Ok(ProcessedImage {
        id,
        mime_type: "image/webp".to_string(),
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
