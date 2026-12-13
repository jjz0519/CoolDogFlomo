#[cfg(any(target_os = "windows", target_os = "macos"))]
use keyring::{Entry, Error as KeyringError};

#[cfg(any(target_os = "windows", target_os = "macos"))]
const CREDENTIAL_SERVICE: &str = "CoolDogFlomo";
#[cfg(any(target_os = "windows", target_os = "macos"))]
const MASTER_TOKEN_ACCOUNT: &str = "master_api_token";

#[cfg(any(target_os = "windows", target_os = "macos"))]
fn entry() -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, MASTER_TOKEN_ACCOUNT)
        .map_err(|e| format!("初始化系统凭据管理器失败: {e}"))
}

/// Load `MASTER_API_TOKEN` from OS keyring (Windows Credential Manager / macOS Keychain).
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn load_master_token() -> Result<Option<String>, String> {
    match entry()?.get_password() {
        Ok(pw) => {
            let trimmed = pw.trim().to_string();
            if trimmed.is_empty() {
                Ok(None)
            } else {
                Ok(Some(trimmed))
            }
        }
        Err(KeyringError::NoEntry) => Ok(None),
        Err(e) => Err(format!("读取系统凭据失败: {e}")),
    }
}

/// Persist `MASTER_API_TOKEN` into OS keyring (Section 6.2).
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn save_master_token(token: &str) -> Result<(), String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return delete_master_token();
    }
    entry()?
        .set_password(trimmed)
        .map_err(|e| format!("保存密钥到系统凭据管理器失败: {e}"))
}

/// Remove `MASTER_API_TOKEN` from OS keyring.
#[cfg(any(target_os = "windows", target_os = "macos"))]
pub fn delete_master_token() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(format!("删除系统凭据失败: {e}")),
    }
}

// Fail explicitly on platforms where no persistent OS keyring backend is compiled in,
// rather than silently falling back to keyring v3's volatile in-memory mock store.
#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn load_master_token() -> Result<Option<String>, String> {
    Err("当前平台未启用持久化系统凭据库（请启用 Linux Secret Service 特性）".to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn save_master_token(_token: &str) -> Result<(), String> {
    Err("当前平台未启用持久化系统凭据库（请启用 Linux Secret Service 特性）".to_string())
}

#[cfg(not(any(target_os = "windows", target_os = "macos")))]
pub fn delete_master_token() -> Result<(), String> {
    Ok(())
}
