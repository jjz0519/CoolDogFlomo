use base64::engine::general_purpose::STANDARD;
use base64::Engine;

use crate::error::{CoreError, CoreResult};

/// Fixed embedding dimensionality for Vertex AI `gemini-embedding-001` (`outputDimensionality = 256`).
pub const EMBEDDING_DIM: usize = 256;

/// Quantize a 256-dimensional `f32` embedding vector into 256 signed `i8` bytes (stored as `Vec<u8>`).
///
/// The vector is L2-normalized first (defensive, even if already normalized by Vertex AI) and then
/// scaled by its maximum absolute component into `[-127, 127]`.
pub fn quantize_f32_to_i8(raw: &[f32]) -> CoreResult<Vec<u8>> {
    if raw.len() != EMBEDDING_DIM {
        return Err(CoreError::InvalidArgument(format!(
            "embedding dimension mismatch: expected {EMBEDDING_DIM}, got {}",
            raw.len()
        )));
    }
    let mut norm_sq = 0.0f64;
    for &v in raw {
        if !v.is_finite() {
            return Err(CoreError::InvalidArgument(
                "embedding vector contains non-finite value (NaN or Inf)".into(),
            ));
        }
        norm_sq += (v as f64) * (v as f64);
    }
    let norm = norm_sq.sqrt();
    if norm <= 1e-12 {
        return Err(CoreError::InvalidArgument(
            "embedding vector is all-zero or near-zero".into(),
        ));
    }

    let normalized: Vec<f32> = raw.iter().map(|&v| ((v as f64) / norm) as f32).collect();
    let max_abs = normalized
        .iter()
        .map(|v| v.abs())
        .fold(0.0f32, f32::max);
    if max_abs <= 1e-12 {
        return Err(CoreError::InvalidArgument(
            "embedding vector max_abs is near-zero".into(),
        ));
    }

    let mut out = Vec::with_capacity(EMBEDDING_DIM);
    for v in normalized {
        let q = ((v / max_abs) * 127.0).round().clamp(-127.0, 127.0) as i8;
        out.push(q as u8);
    }
    Ok(out)
}

/// Encode raw quantized embedding bytes into standard Base64.
pub fn encode_embedding_b64(bytes: &[u8]) -> String {
    STANDARD.encode(bytes)
}

/// Decode a Base64-encoded 256-byte quantized embedding and verify its exact length.
pub fn decode_embedding_b64(s: &str) -> CoreResult<Vec<u8>> {
    let bytes = STANDARD
        .decode(s.trim())
        .map_err(|e| CoreError::InvalidArgument(format!("invalid base64 embedding: {e}")))?;
    if bytes.len() != EMBEDDING_DIM {
        return Err(CoreError::InvalidArgument(format!(
            "decoded embedding length mismatch: expected {EMBEDDING_DIM}, got {}",
            bytes.len()
        )));
    }
    Ok(bytes)
}

/// Fast integer cosine similarity between two 256-byte `i8` quantized vectors.
///
/// Maximum squared norm is `256 * 127 * 127 = 4,129,024`, well within `i32::MAX`,
/// enabling overflow-free integer accumulation and auto-vectorization (SIMD/NEON).
pub fn cosine_similarity_i8(a: &[u8], b: &[u8]) -> f32 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot: i32 = 0;
    let mut norm_a_sq: i32 = 0;
    let mut norm_b_sq: i32 = 0;
    for (&ua, &ub) in a.iter().zip(b.iter()) {
        let ia = (ua as i8) as i32;
        let ib = (ub as i8) as i32;
        dot += ia * ib;
        norm_a_sq += ia * ia;
        norm_b_sq += ib * ib;
    }
    if norm_a_sq == 0 || norm_b_sq == 0 {
        return 0.0;
    }
    let denom = (norm_a_sq as f32).sqrt() * (norm_b_sq as f32).sqrt();
    if denom <= 0.0 {
        0.0
    } else {
        (dot as f32 / denom).clamp(-1.0, 1.0)
    }
}

/// Cosine similarity between an unquantized `f32` query vector and a quantized `i8` document vector.
pub fn cosine_similarity_f32_i8(query: &[f32], doc_i8: &[u8]) -> f32 {
    if query.len() != doc_i8.len() || query.is_empty() {
        return 0.0;
    }
    let mut dot: f64 = 0.0;
    let mut norm_q_sq: f64 = 0.0;
    let mut norm_d_sq: i32 = 0;
    for (&q, &ud) in query.iter().zip(doc_i8.iter()) {
        if !q.is_finite() {
            return 0.0;
        }
        let d = (ud as i8) as i32;
        dot += (q as f64) * (d as f64);
        norm_q_sq += (q as f64) * (q as f64);
        norm_d_sq += d * d;
    }
    if norm_q_sq <= 1e-18 || norm_d_sq == 0 {
        return 0.0;
    }
    let denom = norm_q_sq.sqrt() * (norm_d_sq as f64).sqrt();
    if denom <= 0.0 {
        0.0
    } else {
        (dot / denom).clamp(-1.0, 1.0) as f32
    }
}
