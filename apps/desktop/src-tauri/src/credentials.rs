use keyring::{Entry, Error as KeyringError};

const CREDENTIAL_SERVICE: &str = "CoolDogFlomo";
const MASTER_TOKEN_ACCOUNT: &str = "master_api_token";

fn entry() -> Result<Entry, String> {
    Entry::new(CREDENTIAL_SERVICE, MASTER_TOKEN_ACCOUNT)
        .map_err(|e| format!("初始化系统凭据管理器失败: {e}"))
}

/// Load `MASTER_API_TOKEN` from Windows Credential Manager (or OS keyring).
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

/// Persist `MASTER_API_TOKEN` into Windows Credential Manager (Section 6.2).
pub fn save_master_token(token: &str) -> Result<(), String> {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return delete_master_token();
    }
    entry()?
        .set_password(trimmed)
        .map_err(|e| format!("保存密钥到 Windows 凭据管理器失败: {e}"))
}

/// Remove `MASTER_API_TOKEN` from Windows Credential Manager.
pub fn delete_master_token() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(KeyringError::NoEntry) => Ok(()),
        Err(e) => Err(format!("删除系统凭据失败: {e}")),
    }
}
