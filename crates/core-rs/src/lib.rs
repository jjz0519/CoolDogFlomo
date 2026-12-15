pub mod embedding;
pub mod error;
pub mod media;
pub mod mirror;
pub mod models;
pub mod parser;
pub mod schema;
pub mod store;
pub mod sync;
#[cfg(feature = "sync-http")]
pub mod sync_client;
pub mod sync_store;
pub mod time;

pub use embedding::{
    cosine_similarity_f32_i8, cosine_similarity_i8, decode_embedding_b64, encode_embedding_b64,
    quantize_f32_to_i8, EMBEDDING_DIM,
};
pub use error::{CoreError, CoreResult};
pub use media::{
    extension_for_mime, is_allowed_image_mime, process_and_save_image, sanitize_image_mime,
    ProcessedImage, MAX_INPUT_IMAGE_BYTES,
};
pub use mirror::render_monthly_markdown;
pub use models::*;
pub use parser::{
    expand_tag_ancestors, normalize_tag, parse_content, rewrite_tag_in_content, ParseResult,
    ParsedRefSpan, ParsedTagSpan,
};
pub use store::{heatmap_dot_count, CoolDogStore};
pub use sync::*;
pub use sync_store::SyncProcessLock;
#[cfg(feature = "sync-http")]
pub use sync_client::{validate_server_url, SyncClient, SyncClientConfig};
pub use time::{
    compare_utc_iso, format_local_datetime, is_safe_id, is_safe_setting_key, is_valid_ulid,
    local_month_utc_bounds, normalize_utc_iso, utc_to_local_year_month_str, validate_safe_id,
    validate_safe_setting_key, BUCKET_TIMEZONE, BUCKET_TIMEZONE_NAME,
};
