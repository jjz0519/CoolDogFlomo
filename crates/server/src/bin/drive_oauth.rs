use std::net::SocketAddr;
use std::time::Duration;

use core_rs::sha256_hex;
use core_rs::time::next_ulid;
use reqwest::Client;
use serde::Deserialize;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

const DRIVE_FILE_SCOPE: &str = "https://www.googleapis.com/auth/drive.file";

/// One-time local Google Drive OAuth2 authorization helper (DESIGN.md Section 6.3).
/// Requests minimal `drive.file` scope with `access_type=offline&prompt=consent` to obtain a refresh token
/// for GCP Secret Manager.
///
/// Usage:
///   DRIVE_CLIENT_ID=... DRIVE_CLIENT_SECRET=... cargo run -p cooldog-server --bin drive-oauth
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let client_id = std::env::var("DRIVE_CLIENT_ID")
        .map_err(|_| "DRIVE_CLIENT_ID environment variable is required")?;
    let client_secret = std::env::var("DRIVE_CLIENT_SECRET")
        .map_err(|_| "DRIVE_CLIENT_SECRET environment variable is required")?;

    let listener = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await?;
    let port = listener.local_addr()?.port();
    let redirect_uri = format!("http://127.0.0.1:{port}/callback");

    let state_token = sha256_hex(format!("cooldog-oauth-{}", next_ulid()).as_bytes());
    let auth_url = format!(
        "https://accounts.google.com/o/oauth2/v2/auth?client_id={}&redirect_uri={}&response_type=code&scope={}&access_type=offline&prompt=consent&state={}",
        url_encode(client_id.trim()),
        url_encode(&redirect_uri),
        url_encode(DRIVE_FILE_SCOPE),
        url_encode(&state_token),
    );

    println!("============================================================");
    println!("CoolDogFlomo Google Drive OAuth2 (drive.file minimal scope)");
    println!("============================================================");
    println!("IMPORTANT: Make sure your Google Cloud OAuth consent screen");
    println!("is published to Production (正式版) so the refresh token does");
    println!("NOT expire after 7 days (DESIGN.md Section 6.3).");
    println!();
    println!("Open this URL in your browser and authorize:");
    println!("{auth_url}");
    println!();
    println!("Waiting for OAuth callback on {redirect_uri} ...");

    let code = loop {
        let (mut socket, _) = listener.accept().await?;
        let mut buf = vec![0u8; 8192];
        let n = socket.read(&mut buf).await?;
        let req_str = String::from_utf8_lossy(&buf[..n]);

        let first_line = req_str.lines().next().unwrap_or("");
        let path_and_query = first_line.split_whitespace().nth(1).unwrap_or("");
        let path_only = path_and_query.split('?').next().unwrap_or("");
        if path_only != "/callback" {
            let _ = socket
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                .await;
            continue;
        }

        let got_state = extract_query_param(path_and_query, "state");
        let got_code = extract_query_param(path_and_query, "code");
        let valid = got_code.is_some() && got_state.as_deref() == Some(state_token.as_str());

        let (status_line, html) = if valid {
            (
                "HTTP/1.1 200 OK",
                "<html><body><h2>CoolDogFlomo Authorization Received</h2><p>You can close this tab and return to the terminal.</p></body></html>",
            )
        } else {
            (
                "HTTP/1.1 400 Bad Request",
                "<html><body><h2>Authorization Failed</h2><p>Invalid state or missing ?code= parameter.</p></body></html>",
            )
        };
        let http_resp = format!(
            "{status_line}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
            html.len()
        );
        let _ = socket.write_all(http_resp.as_bytes()).await;

        if !valid {
            return Err("OAuth callback failed state validation or did not include code".into());
        }
        break got_code.unwrap();
    };
    println!("Authorization code received. Exchanging for refresh_token...");

    let http = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()?;
    let resp = http
        .post("https://oauth2.googleapis.com/token")
        .form(&[
            ("code", code.as_str()),
            ("client_id", client_id.trim()),
            ("client_secret", client_secret.trim()),
            ("redirect_uri", redirect_uri.as_str()),
            ("grant_type", "authorization_code"),
        ])
        .send()
        .await?;

    if !resp.status().is_success() {
        let status = resp.status().as_u16();
        let body = resp.text().await.unwrap_or_default();
        return Err(format!("token exchange failed (HTTP {status}): {body}").into());
    }

    #[derive(Deserialize)]
    struct TokenResp {
        #[serde(default)]
        refresh_token: Option<String>,
        #[serde(default)]
        scope: Option<String>,
    }

    let tok: TokenResp = resp.json().await?;
    let refresh_token = tok.refresh_token.ok_or(
        "Google did not return a refresh_token. Revoke previous access in Google Account security settings and re-run.",
    )?;

    println!();
    println!("Success! Scope: {}", tok.scope.unwrap_or_default());
    println!("Add these fields to your single merged GCP Secret Manager JSON:");
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "drive_client_id": client_id.trim(),
            "drive_client_secret": client_secret.trim(),
            "drive_refresh_token": refresh_token,
        }))?
    );
    Ok(())
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char);
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn extract_query_param(path_and_query: &str, key: &str) -> Option<String> {
    let query = path_and_query.split('?').nth(1)?;
    for pair in query.split('&') {
        let mut parts = pair.splitn(2, '=');
        if parts.next() == Some(key) {
            let raw = parts.next().unwrap_or("");
            return Some(url_decode(raw));
        }
    }
    None
}

fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(val) = u8::from_str_radix(hex_str, 16) {
                    out.push(val);
                    i += 3;
                    continue;
                }
            }
        } else if bytes[i] == b'+' {
            out.push(b' ');
            i += 1;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}
