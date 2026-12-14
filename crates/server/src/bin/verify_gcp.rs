use cooldog_server::config::ServerConfig;
use cooldog_server::drive::google::GoogleDriveStorage;
use cooldog_server::embedding::vertex::VertexAiEmbeddingClient;
use cooldog_server::embedding::{EmbeddingClient, EmbeddingTaskType};
use cooldog_server::gcp_auth::GcpAccessTokenProvider;
use cooldog_server::repository::firestore::FirestoreRepository;
use core_rs::embedding::{cosine_similarity_i8, EMBEDDING_DIM};

/// Minimal verification binary for Rust -> Firestore REST v1, Google Drive REST v3,
/// and Vertex AI `gemini-embedding-001` (256-dim int8 quantized).
///
/// Usage:
///   GCP_PROJECT_ID=... DRIVE_CLIENT_ID=... DRIVE_CLIENT_SECRET=... DRIVE_REFRESH_TOKEN=... \
///   cargo run -p cooldog-server --bin verify-gcp
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = ServerConfig::from_env().await?;
    let mut ran_any = false;
    let provider = GcpAccessTokenProvider::new();

    if !config.gcp_project_id.trim().is_empty() {
        ran_any = true;
        println!(
            "[1/3] Verifying Firestore REST v1 (project={}, database={})...",
            config.gcp_project_id, config.firestore_database
        );
        let fs = FirestoreRepository::new(
            &config.gcp_project_id,
            &config.firestore_database,
            provider.clone(),
        )?;
        let commit_time = fs.smoke_test_connection().await?;
        println!("  OK! Firestore write/read/REQUEST_TIME/delete succeeded (commitTime={commit_time})");
    } else {
        println!("[1/3] Skipping Firestore check (set GCP_PROJECT_ID to enable).");
    }

    if config.has_drive_credentials() {
        ran_any = true;
        println!(
            "[2/3] Verifying Google Drive REST v3 (root_folder={})...",
            config.drive_root_folder
        );
        let drive = GoogleDriveStorage::new(
            config.secrets.drive_client_id.clone(),
            config.secrets.drive_client_secret.clone(),
            config.secrets.drive_refresh_token.clone(),
        )?;
        let root_id = drive
            .smoke_test_connection(&config.drive_root_folder)
            .await?;
        println!(
            "  OK! Drive OAuth refresh + folder + multipart upload + in-place media update + download + delete succeeded (root_folder_id={root_id})"
        );
    } else {
        println!(
            "[2/3] Skipping Google Drive check (set DRIVE_CLIENT_ID, DRIVE_CLIENT_SECRET, DRIVE_REFRESH_TOKEN or COOLDOG_SECRET_JSON)."
        );
    }

    if !config.gcp_project_id.trim().is_empty() {
        ran_any = true;
        println!(
            "[3/3] Verifying Vertex AI Embedding (project={}, location={}, model={}, dim={})...",
            config.gcp_project_id,
            config.vertex_ai_location,
            config.vertex_ai_embedding_model,
            EMBEDDING_DIM
        );
        let vertex = VertexAiEmbeddingClient::new(
            &config.gcp_project_id,
            &config.vertex_ai_location,
            &config.vertex_ai_embedding_model,
            provider,
        )?;
        let doc_vec = vertex
            .embed_one(
                "CoolDogFlomo 手冲咖啡萃取笔记 #生活",
                EmbeddingTaskType::RetrievalDocument,
            )
            .await?;
        let query_vec = vertex
            .embed_one("咖啡冲煮参数", EmbeddingTaskType::RetrievalQuery)
            .await?;
        assert_eq!(doc_vec.len(), EMBEDDING_DIM);
        assert_eq!(query_vec.len(), EMBEDDING_DIM);
        let sim = cosine_similarity_i8(&doc_vec, &query_vec);
        println!(
            "  OK! Vertex AI {} returned {}-byte int8 vectors (sample cosine similarity = {:.4})",
            config.vertex_ai_embedding_model, EMBEDDING_DIM, sim
        );
    } else {
        println!("[3/3] Skipping Vertex AI Embedding check (set GCP_PROJECT_ID to enable).");
    }

    if !ran_any {
        eprintln!(
            "No live GCP/Drive credentials provided. Set GCP_PROJECT_ID and/or DRIVE_* env vars and retry."
        );
        std::process::exit(2);
    }

    println!("All requested live GCP/Drive/Vertex AI verifications passed.");
    Ok(())
}
