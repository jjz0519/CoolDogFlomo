use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use core_rs::embedding::{quantize_f32_to_i8, EMBEDDING_DIM};

use crate::embedding::{EmbeddingClient, EmbeddingTaskType};
use crate::error::{ServerError, ServerResult};

/// Deterministic local mock embedding client for Memory mode and integration tests.
///
/// Hashes normalized character unigrams, bigrams, and whitespace tokens into 256 signed buckets
/// so texts sharing concepts/substrings produce high cosine similarity while unrelated texts stay
/// near-orthogonal.
/// Texts containing this marker make the mock fail with a permanent `BadRequest`
/// (simulating Vertex AI rejecting a specific input with HTTP 400).
pub const MOCK_PERMANENT_FAILURE_MARKER: &str = "[[mock-embedding-rejected]]";

#[derive(Clone, Default)]
pub struct MockEmbeddingClient {
    calls: Arc<AtomicUsize>,
    fail_mode: Arc<AtomicBool>,
}

impl MockEmbeddingClient {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn call_count(&self) -> usize {
        self.calls.load(Ordering::SeqCst)
    }

    pub fn set_fail_mode(&self, fail: bool) {
        self.fail_mode.store(fail, Ordering::SeqCst);
    }
}

#[async_trait]
impl EmbeddingClient for MockEmbeddingClient {
    async fn embed_one(&self, text: &str, _task: EmbeddingTaskType) -> ServerResult<Vec<u8>> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        if self.fail_mode.load(Ordering::SeqCst) {
            return Err(ServerError::Upstream("mock embedding failure".into()));
        }
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return Err(ServerError::BadRequest("cannot embed empty text".into()));
        }
        if trimmed.contains(MOCK_PERMANENT_FAILURE_MARKER) {
            return Err(ServerError::BadRequest("mock embedding rejected input".into()));
        }

        let mut vec = vec![0.0f32; EMBEDDING_DIM];
        let lower = trimmed.to_lowercase();

        // Word-level features (strongest weight)
        for token in lower.split(|c: char| !c.is_alphanumeric()) {
            if token.is_empty() {
                continue;
            }
            add_feature(&mut vec, token.as_bytes(), 2.5);
        }

        // Character bigram + unigram features (works cleanly for Chinese/CJK text too)
        let chars: Vec<char> = lower.chars().filter(|c| !c.is_whitespace()).collect();
        let mut buf = [0u8; 8];
        for &ch in &chars {
            let s = ch.encode_utf8(&mut buf);
            add_feature(&mut vec, s.as_bytes(), 1.0);
        }
        for win in chars.windows(2) {
            let mut s = String::with_capacity(8);
            s.push(win[0]);
            s.push(win[1]);
            add_feature(&mut vec, s.as_bytes(), 1.8);
        }

        // Guarantee non-zero even if input had only punctuation
        if vec.iter().all(|&v| v.abs() <= 1e-9) {
            add_feature(&mut vec, lower.as_bytes(), 1.0);
        }

        quantize_f32_to_i8(&vec).map_err(|e| ServerError::Internal(e.to_string()))
    }
}

fn add_feature(vec: &mut [f32], bytes: &[u8], weight: f32) {
    // Two independent FNV-1a hashes to reduce bucket collisions
    let h1 = fnv1a_64(bytes, 0xcbf29ce484222325);
    let h2 = fnv1a_64(bytes, 0x84222325cbf29ce4);
    let idx1 = (h1 as usize) % EMBEDDING_DIM;
    let sign1 = if (h1 >> 63) == 0 { 1.0 } else { -1.0 };
    vec[idx1] += sign1 * weight;

    let idx2 = (h2 as usize) % EMBEDDING_DIM;
    let sign2 = if (h2 >> 63) == 0 { 1.0 } else { -1.0 };
    vec[idx2] += sign2 * (weight * 0.6);
}

fn fnv1a_64(bytes: &[u8], seed: u64) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
