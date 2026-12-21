//! Windows Launch-at-Login management via `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//!
//! Uses the Win32 Registry API directly (no `reg.exe` / shell spawning, zero command injection).

use std::ffi::OsString;
use std::path::Path;

use serde::{Deserialize, Serialize};

/// Windows per-user Run registry key path (relative to `HKEY_CURRENT_USER`).
pub const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
/// Registry value name for Poolb Mail.
pub const RUN_VALUE_NAME: &str = "PoolbMail";
/// CLI flag appended when starting silently in the system tray at login.
pub const BACKGROUND_FLAG: &str = "--background";

/// Status returned by `system_get_launch_at_login` / `system_set_launch_at_login`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchAtLoginStatus {
    pub enabled: bool,
    pub start_minimized: bool,
    pub command: Option<String>,
}

/// Returns `true` when CLI arguments ask Poolb Mail to start hidden in the tray.
#[must_use]
pub fn has_background_flag(args: &[OsString]) -> bool {
    args.iter().any(|a| {
        matches!(
            a.to_string_lossy().as_ref(),
            "--background" | "--minimized"
        )
    })
}

/// Builds a properly quoted command string for the Windows Run key.
///
/// Rejects embedded quotes, NUL bytes, or newlines to guarantee argument safety.
pub fn build_launch_command(exe_path: &Path, start_minimized: bool) -> Result<String, String> {
    let raw = exe_path
        .to_str()
        .ok_or_else(|| "executable path is not valid UTF-8".to_string())?
        .trim();
    if raw.is_empty() {
        return Err("executable path is empty".to_string());
    }
    if raw.contains(['"', '\0', '\r', '\n']) {
        return Err("executable path contains disallowed characters".to_string());
    }
    if start_minimized {
        Ok(format!("\"{raw}\" {BACKGROUND_FLAG}"))
    } else {
        Ok(format!("\"{raw}\""))
    }
}

/// Parses whether a Run-key command line requests background/minimized startup.
#[must_use]
pub fn parse_start_minimized(command: &str) -> bool {
    let trimmed = command.trim();
    let tail = if let Some(rest) = trimmed.strip_prefix('"') {
        rest.split_once('"').map_or("", |(_, after)| after)
    } else {
        trimmed
            .split_once(char::is_whitespace)
            .map_or("", |(_, after)| after)
    };
    tail.split_whitespace()
        .any(|tok| tok == BACKGROUND_FLAG || tok == "--minimized")
}

/// Reads the current Launch-at-Login state from `HKCU\...\Run\PoolbMail`.
pub fn get_launch_at_login() -> Result<LaunchAtLoginStatus, String> {
    #[cfg(windows)]
    {
        win::read_entry(RUN_SUBKEY, RUN_VALUE_NAME)
    }
    #[cfg(not(windows))]
    {
        Ok(LaunchAtLoginStatus {
            enabled: false,
            start_minimized: false,
            command: None,
        })
    }
}

/// Enables or disables Launch-at-Login in `HKCU\...\Run\PoolbMail`.
pub fn set_launch_at_login(
    enabled: bool,
    start_minimized: bool,
) -> Result<LaunchAtLoginStatus, String> {
    #[cfg(windows)]
    {
        if !enabled {
            win::delete_entry(RUN_SUBKEY, RUN_VALUE_NAME)?;
            return Ok(LaunchAtLoginStatus {
                enabled: false,
                start_minimized: false,
                command: None,
            });
        }
        let exe = std::env::current_exe()
            .map_err(|e| format!("failed to locate current executable: {e}"))?;
        let command = build_launch_command(&exe, start_minimized)?;
        win::write_entry(RUN_SUBKEY, RUN_VALUE_NAME, &command)?;
        Ok(LaunchAtLoginStatus {
            enabled: true,
            start_minimized,
            command: Some(command),
        })
    }
    #[cfg(not(windows))]
    {
        let _ = (enabled, start_minimized);
        Err("Launch at login is only implemented on Windows in this build.".to_string())
    }
}

#[cfg(windows)]
mod win {
    use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    #[cfg(test)]
    use ::windows::Win32::System::Registry::RegDeleteKeyW;
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ,
        REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
        RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use ::windows::core::PCWSTR;

    use super::{LaunchAtLoginStatus, parse_start_minimized};

    struct OwnedKey(HKEY);

    impl Drop for OwnedKey {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was successfully opened/created by RegOpenKeyExW/RegCreateKeyExW
                // and has not been closed yet.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    pub(crate) fn write_entry(subkey: &str, name: &str, value: &str) -> Result<(), String> {
        let subkey_w = to_wide_nul(subkey);
        let name_w = to_wide_nul(name);
        let value_w = to_wide_nul(value);
        let mut hkey = HKEY::default();

        // SAFETY: all pointers reference live null-terminated UTF-16 buffers for the call duration.
        let open_err = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                None,
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut hkey,
                None,
            )
        };
        if open_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to open Run registry key (code {})",
                open_err.0
            ));
        }
        let _guard = OwnedKey(hkey);

        let byte_len = value_w
            .len()
            .checked_mul(std::mem::size_of::<u16>())
            .ok_or_else(|| "registry value too large".to_string())?;
        // SAFETY: `value_w` is valid for `byte_len` bytes and aligned for `u16`.
        let bytes = unsafe { std::slice::from_raw_parts(value_w.as_ptr().cast::<u8>(), byte_len) };

        // SAFETY: `hkey` is open with KEY_SET_VALUE and `name_w`/`bytes` stay valid across the call.
        let set_err = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                REG_SZ,
                Some(bytes),
            )
        };
        if set_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to write Run registry value (code {})",
                set_err.0
            ));
        }
        Ok(())
    }

    pub(crate) fn read_entry(subkey: &str, name: &str) -> Result<LaunchAtLoginStatus, String> {
        let subkey_w = to_wide_nul(subkey);
        let name_w = to_wide_nul(name);
        let mut hkey = HKEY::default();

        // SAFETY: `subkey_w` is null-terminated and lives for the duration of the call.
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_QUERY_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(LaunchAtLoginStatus {
                enabled: false,
                start_minimized: false,
                command: None,
            });
        }
        if open_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to open Run registry key (code {})",
                open_err.0
            ));
        }
        let _guard = OwnedKey(hkey);

        let mut val_type = REG_VALUE_TYPE::default();
        let mut size_bytes: u32 = 0;
        // SAFETY: querying required byte length with null data pointer.
        let query_len_err = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut size_bytes),
            )
        };
        if query_len_err == ERROR_FILE_NOT_FOUND {
            return Ok(LaunchAtLoginStatus {
                enabled: false,
                start_minimized: false,
                command: None,
            });
        }
        if query_len_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to query Run registry value size (code {})",
                query_len_err.0
            ));
        }
        if val_type != REG_SZ && val_type != REG_EXPAND_SZ {
            return Err(format!(
                "unexpected Run registry value type ({})",
                val_type.0
            ));
        }
        if size_bytes == 0 {
            return Ok(LaunchAtLoginStatus {
                enabled: false,
                start_minimized: false,
                command: None,
            });
        }

        let word_len = (size_bytes as usize).div_ceil(std::mem::size_of::<u16>());
        let mut buf: Vec<u16> = vec![0u16; word_len];
        let mut actual_bytes = u32::try_from(buf.len() * std::mem::size_of::<u16>())
            .map_err(|_| "registry buffer size overflow".to_string())?;

        // SAFETY: `buf` is writable for `actual_bytes` bytes.
        let read_err = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut val_type),
                Some(buf.as_mut_ptr().cast::<u8>()),
                Some(&mut actual_bytes),
            )
        };
        if read_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to read Run registry value (code {})",
                read_err.0
            ));
        }

        let words_read = (actual_bytes as usize) / std::mem::size_of::<u16>();
        let slice = &buf[..words_read.min(buf.len())];
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        let command = String::from_utf16_lossy(&slice[..end]).trim().to_string();
        if command.is_empty() {
            return Ok(LaunchAtLoginStatus {
                enabled: false,
                start_minimized: false,
                command: None,
            });
        }
        let start_minimized = parse_start_minimized(&command);
        Ok(LaunchAtLoginStatus {
            enabled: true,
            start_minimized,
            command: Some(command),
        })
    }

    pub(crate) fn delete_entry(subkey: &str, name: &str) -> Result<(), String> {
        let subkey_w = to_wide_nul(subkey);
        let name_w = to_wide_nul(name);
        let mut hkey = HKEY::default();

        // SAFETY: `subkey_w` is null-terminated and lives for the call.
        let open_err = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey_w.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut hkey,
            )
        };
        if open_err == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open_err != ERROR_SUCCESS {
            return Err(format!(
                "failed to open Run registry key (code {})",
                open_err.0
            ));
        }
        let _guard = OwnedKey(hkey);

        // SAFETY: `hkey` is open with KEY_SET_VALUE and `name_w` is null-terminated.
        let del_err = unsafe { RegDeleteValueW(hkey, PCWSTR(name_w.as_ptr())) };
        if del_err != ERROR_SUCCESS && del_err != ERROR_FILE_NOT_FOUND {
            return Err(format!(
                "failed to delete Run registry value (code {})",
                del_err.0
            ));
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn delete_test_subkey(subkey: &str) {
        let subkey_w = to_wide_nul(subkey);
        // SAFETY: test cleanup only targets a throwaway subkey created by the test.
        unsafe {
            let _ = RegDeleteKeyW(HKEY_CURRENT_USER, PCWSTR(subkey_w.as_ptr()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_and_parses_launch_commands() {
        let p = Path::new(r"C:\Program Files\Poolb Mail\poolb-desktop.exe");
        let normal = build_launch_command(p, false).expect("normal command");
        assert_eq!(normal, r#""C:\Program Files\Poolb Mail\poolb-desktop.exe""#);
        assert!(!parse_start_minimized(&normal));

        let bg = build_launch_command(p, true).expect("background command");
        assert_eq!(
            bg,
            r#""C:\Program Files\Poolb Mail\poolb-desktop.exe" --background"#
        );
        assert!(parse_start_minimized(&bg));

        assert!(parse_start_minimized(r#""C:\a\poolb-desktop.exe" --minimized"#));
        assert!(!parse_start_minimized(r#""C:\--background\poolb-desktop.exe""#));
    }

    #[test]
    fn rejects_unsafe_exe_paths() {
        assert!(build_launch_command(Path::new(""), false).is_err());
        assert!(build_launch_command(Path::new("C:\\bad\"path.exe"), false).is_err());
        assert!(build_launch_command(Path::new("C:\\bad\npath.exe"), false).is_err());
    }

    #[test]
    fn detects_background_cli_flags() {
        assert!(has_background_flag(&[OsString::from("--background")]));
        assert!(has_background_flag(&[
            OsString::from("poolb-desktop.exe"),
            OsString::from("--minimized"),
        ]));
        assert!(!has_background_flag(&[OsString::from("--smoke-test")]));
    }

    #[cfg(windows)]
    #[test]
    fn windows_registry_round_trip_isolated_key() {
        let subkey = format!(r"Software\PoolbMailAutostartTest_{}", std::process::id());
        let cmd = r#""C:\Program Files\Poolb Mail\poolb-desktop.exe" --background"#;
        win::write_entry(&subkey, "PoolbMailTest", cmd).expect("write test registry value");
        let read = win::read_entry(&subkey, "PoolbMailTest").expect("read test registry value");
        assert!(read.enabled);
        assert!(read.start_minimized);
        assert_eq!(read.command.as_deref(), Some(cmd));

        win::delete_entry(&subkey, "PoolbMailTest").expect("delete test registry value");
        let after = win::read_entry(&subkey, "PoolbMailTest").expect("read after delete");
        assert!(!after.enabled);
        assert!(after.command.is_none());

        // Deleting a missing entry must be idempotent.
        win::delete_entry(&subkey, "PoolbMailTest").expect("idempotent delete");
        win::delete_test_subkey(&subkey);
    }
}
