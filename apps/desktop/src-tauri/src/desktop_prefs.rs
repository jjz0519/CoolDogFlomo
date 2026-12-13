use std::fs::{self, File};
use std::io::Write;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

pub const AUTOSTART_ARG: &str = "--autostart";
const PREFS_FILENAME: &str = "desktop_prefs.json";

#[cfg(target_os = "windows")]
const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
#[cfg(target_os = "windows")]
const STARTUP_APPROVED_SUBKEY: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
#[cfg(target_os = "windows")]
const APP_REG_VALUE_NAME: &str = "CoolDogFlomo";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DesktopPrefs {
    #[serde(default)]
    pub minimize_to_tray: bool,
    #[serde(default)]
    pub sync_enabled: bool,
    #[serde(default)]
    pub server_url: String,
    #[serde(default)]
    pub device_name: String,
}

pub fn default_device_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Windows Desktop".to_string())
}

impl DesktopPrefs {
    pub fn prefs_path(data_dir: &Path) -> PathBuf {
        data_dir.join(PREFS_FILENAME)
    }

    pub fn load(data_dir: &Path) -> Self {
        let path = Self::prefs_path(data_dir);
        let raw = match fs::read_to_string(&path) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Self::default(),
            Err(e) => {
                eprintln!("failed to read desktop_prefs.json: {e}");
                return Self::default();
            }
        };
        match serde_json::from_str(&raw) {
            Ok(prefs) => prefs,
            Err(e) => {
                eprintln!("failed to parse desktop_prefs.json (falling back to default): {e}");
                Self::default()
            }
        }
    }

    /// Atomic save: write to a unique sibling temp file, fsync, then replace `desktop_prefs.json`.
    pub fn save(&self, data_dir: &Path) -> Result<(), String> {
        fs::create_dir_all(data_dir)
            .map_err(|e| format!("无法创建配置目录: {e}"))?;
        let path = Self::prefs_path(data_dir);
        let content = serde_json::to_string_pretty(self)
            .map_err(|e| format!("序列化桌面配置失败: {e}"))?;

        let tmp_path = data_dir.join(format!(".{PREFS_FILENAME}.{}.tmp", core_rs::time::next_ulid()));
        {
            let mut file = File::create(&tmp_path)
                .map_err(|e| format!("创建临时配置文件失败: {e}"))?;
            file.write_all(content.as_bytes())
                .map_err(|e| format!("写入临时配置文件失败: {e}"))?;
            let _ = file.sync_all();
        }

        if let Err(rename_err) = fs::rename(&tmp_path, &path) {
            // On Windows, `fs::rename` fails when destination exists; swap via backup file so a crash
            // never leaves `desktop_prefs.json` truncated.
            let bak_path = data_dir.join(format!(".{PREFS_FILENAME}.bak"));
            let _ = fs::remove_file(&bak_path);
            let moved_old = fs::rename(&path, &bak_path).is_ok();
            match fs::rename(&tmp_path, &path) {
                Ok(()) => {
                    if moved_old {
                        let _ = fs::remove_file(&bak_path);
                    }
                }
                Err(_) => {
                    if moved_old {
                        let _ = fs::rename(&bak_path, &path);
                    }
                    let _ = fs::remove_file(&tmp_path);
                    return Err(format!("原子替换桌面配置失败: {rename_err}"));
                }
            }
        }
        Ok(())
    }
}

pub fn is_launched_from_autostart() -> bool {
    std::env::args().any(|arg| arg == AUTOSTART_ARG)
}

#[cfg(any(target_os = "windows", test))]
fn format_windows_run_command(exe_path: &Path) -> String {
    let raw = exe_path.to_string_lossy();
    let cleaned = if let Some(unc_rest) = raw.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc_rest}")
    } else {
        raw.strip_prefix(r"\\?\").unwrap_or(&raw).to_string()
    };
    format!("\"{cleaned}\" {AUTOSTART_ARG}")
}

/// Windows Task Manager disables startup entries by writing a 12-byte REG_BINARY value
/// under `Explorer\StartupApproved\Run` whose first byte is odd (e.g. 0x03 or 0x07),
/// while even first bytes (0x02 / 0x06) indicate enabled.
#[cfg(any(target_os = "windows", test))]
fn is_startup_approved_disabled(bytes: &[u8]) -> bool {
    matches!(bytes.first(), Some(first) if first % 2 == 1)
}

#[cfg(target_os = "windows")]
pub fn is_auto_launch_enabled() -> Result<bool, String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let Ok(run_key) = hkcu.open_subkey(RUN_SUBKEY) else {
        return Ok(false);
    };
    let Ok(val) = run_key.get_value::<String, _>(APP_REG_VALUE_NAME) else {
        return Ok(false);
    };
    if val.trim().is_empty() {
        return Ok(false);
    }

    if let Ok(approved_key) = hkcu.open_subkey(STARTUP_APPROVED_SUBKEY) {
        if let Ok(raw) = approved_key.get_raw_value(APP_REG_VALUE_NAME) {
            if is_startup_approved_disabled(&raw.bytes) {
                return Ok(false);
            }
        }
    }

    Ok(true)
}

#[cfg(target_os = "windows")]
pub fn set_auto_launch(enabled: bool) -> Result<(), String> {
    use winreg::enums::HKEY_CURRENT_USER;
    use winreg::RegKey;

    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let (run_key, _) = hkcu
        .create_subkey(RUN_SUBKEY)
        .map_err(|e| format!("无法打开 Windows 启动项注册表: {e}"))?;

    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        let command = format_windows_run_command(&exe_path);
        run_key
            .set_value(APP_REG_VALUE_NAME, &command)
            .map_err(|e| format!("写入开机启动项失败: {e}"))?;

        // Clear any Task Manager disabled override so enabling in-app actually works.
        if let Ok(approved_key) =
            hkcu.open_subkey_with_flags(STARTUP_APPROVED_SUBKEY, winreg::enums::KEY_SET_VALUE)
        {
            let _ = approved_key.delete_value(APP_REG_VALUE_NAME);
        }
    } else {
        match run_key.delete_value(APP_REG_VALUE_NAME) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("移除开机启动项失败: {e}")),
        }
    }

    Ok(())
}

#[cfg(target_os = "macos")]
fn macos_plist_path() -> Result<PathBuf, String> {
    let home = std::env::var_os("HOME").ok_or_else(|| "无法获取用户目录".to_string())?;
    Ok(PathBuf::from(home)
        .join("Library")
        .join("LaunchAgents")
        .join("com.cooldog.flomo.plist"))
}

#[cfg(target_os = "macos")]
pub fn is_auto_launch_enabled() -> Result<bool, String> {
    Ok(macos_plist_path()?.exists())
}

#[cfg(target_os = "macos")]
pub fn set_auto_launch(enabled: bool) -> Result<(), String> {
    let plist_path = macos_plist_path()?;
    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        if let Some(parent) = plist_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建 LaunchAgents 目录失败: {e}"))?;
        }
        let exe_escaped = exe_path
            .to_string_lossy()
            .replace('&', "&amp;")
            .replace('<', "&lt;")
            .replace('>', "&gt;");
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.cooldog.flomo</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe_escaped}</string>
        <string>{AUTOSTART_ARG}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
</dict>
</plist>
"#
        );
        fs::write(&plist_path, plist).map_err(|e| format!("写入开机启动配置失败: {e}"))?;
    } else if plist_path.exists() {
        fs::remove_file(&plist_path).map_err(|e| format!("移除开机启动配置失败: {e}"))?;
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn linux_desktop_entry_path() -> Result<PathBuf, String> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .ok_or_else(|| "无法获取用户配置目录".to_string())?;
    Ok(base.join("autostart").join("cooldog-flomo.desktop"))
}

#[cfg(target_os = "linux")]
pub fn is_auto_launch_enabled() -> Result<bool, String> {
    Ok(linux_desktop_entry_path()?.exists())
}

#[cfg(any(target_os = "linux", test))]
fn escape_xdg_exec_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 8);
    for ch in s.chars() {
        match ch {
            '\\' => out.push_str(r"\\"),
            '"' => out.push_str(r#"\""#),
            '`' => out.push_str(r"\`"),
            '$' => out.push_str(r"\$"),
            '%' => out.push_str("%%"),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(target_os = "linux")]
pub fn set_auto_launch(enabled: bool) -> Result<(), String> {
    let entry_path = linux_desktop_entry_path()?;
    if enabled {
        let exe_path = std::env::current_exe()
            .map_err(|e| format!("无法获取当前程序路径: {e}"))?;
        if let Some(parent) = entry_path.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("创建 autostart 目录失败: {e}"))?;
        }
        let escaped = escape_xdg_exec_arg(&exe_path.to_string_lossy());
        let content = format!(
            "[Desktop Entry]\nType=Application\nName=CoolDogFlomo\nExec=\"{escaped}\" {AUTOSTART_ARG}\nX-GNOME-Autostart-enabled=true\n"
        );
        fs::write(&entry_path, content).map_err(|e| format!("写入开机启动项失败: {e}"))?;
    } else if entry_path.exists() {
        fs::remove_file(&entry_path).map_err(|e| format!("移除开机启动项失败: {e}"))?;
    }
    Ok(())
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn is_auto_launch_enabled() -> Result<bool, String> {
    Ok(false)
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
pub fn set_auto_launch(_enabled: bool) -> Result<(), String> {
    Err("当前平台暂不支持开机启动设置".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(name: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("cooldog-flomo-{name}-{nanos}"))
    }

    #[test]
    fn desktop_prefs_roundtrip_and_default() {
        let dir = unique_temp_dir("prefs-roundtrip");
        assert_eq!(DesktopPrefs::load(&dir), DesktopPrefs::default());

        let prefs = DesktopPrefs {
            minimize_to_tray: true,
            sync_enabled: true,
            server_url: "https://example.run.app".into(),
            device_name: "My-PC".into(),
        };
        prefs.save(&dir).expect("save prefs");
        assert_eq!(DesktopPrefs::load(&dir), prefs);

        let disabled = DesktopPrefs {
            minimize_to_tray: false,
            ..Default::default()
        };
        disabled.save(&dir).expect("save disabled prefs");
        assert_eq!(DesktopPrefs::load(&dir), disabled);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn desktop_prefs_invalid_json_falls_back_to_default() {
        let dir = unique_temp_dir("prefs-invalid");
        fs::create_dir_all(&dir).unwrap();
        fs::write(DesktopPrefs::prefs_path(&dir), "{ broken json").unwrap();
        assert_eq!(DesktopPrefs::load(&dir), DesktopPrefs::default());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn windows_run_command_strips_verbatim_prefix() {
        let p = Path::new(r"\\?\C:\Program Files\CoolDogFlomo\CoolDogFlomo.exe");
        assert_eq!(
            format_windows_run_command(p),
            r#""C:\Program Files\CoolDogFlomo\CoolDogFlomo.exe" --autostart"#
        );
        let unc = Path::new(r"\\?\UNC\fileserver\share\CoolDogFlomo.exe");
        assert_eq!(
            format_windows_run_command(unc),
            r#""\\fileserver\share\CoolDogFlomo.exe" --autostart"#
        );
        assert_eq!(escape_xdg_exec_arg(r#"/opt/a"b$c%d"#), r#"/opt/a\"b\$c%%d"#);
    }

    #[test]
    fn startup_approved_disabled_detection() {
        assert!(!is_startup_approved_disabled(&[]));
        assert!(!is_startup_approved_disabled(&[0x02, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(!is_startup_approved_disabled(&[0x06, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(is_startup_approved_disabled(&[0x03, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        assert!(is_startup_approved_disabled(&[0x07, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
    }
}
