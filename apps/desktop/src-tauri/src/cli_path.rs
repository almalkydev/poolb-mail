//! Native Windows User `PATH` installation and `poolb.exe` binary discovery/sync.
//!
//! Uses the Win32 Registry API (`HKCU\Environment\Path`) + `WM_SETTINGCHANGE` broadcast directly
//! (zero PowerShell spawning, instant execution, preserves `REG_EXPAND_SZ` expansions).

use std::path::{Path, PathBuf};

use poolb_core::{PoolbError, PoolbResult};

/// Canonical per-user CLI binary directory (`%LOCALAPPDATA%\PoolbMail\bin`).
#[must_use]
pub fn cli_bin_dir() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .map(|base| base.join("PoolbMail").join("bin"))
}

/// Resolves the best `poolb` CLI binary path for MCP client configs (`--mcp`):
/// 1. Sibling `poolb.exe` beside `poolb-desktop.exe` (standard installer & local build layout).
/// 2. Installed `%LOCALAPPDATA%\PoolbMail\bin\poolb.exe`.
/// 3. Fallback to the running `poolb-desktop.exe` (which also handles `--mcp`).
#[must_use]
pub fn cli_exe_path() -> PathBuf {
    let bin_name = if cfg!(windows) { "poolb.exe" } else { "poolb" };
    let current = std::env::current_exe().unwrap_or_else(|_| PathBuf::from(bin_name));
    let sibling = current.with_file_name(bin_name);
    if sibling.is_file() {
        return sibling;
    }
    if let Some(installed) = cli_bin_dir().map(|d| d.join(bin_name))
        && installed.is_file()
    {
        return installed;
    }
    current
}

fn normalize_dir(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"');
    let without_trailing = trimmed.trim_end_matches(['\\', '/']);
    #[cfg(windows)]
    {
        without_trailing.to_ascii_lowercase()
    }
    #[cfg(not(windows))]
    {
        without_trailing.to_string()
    }
}

/// Checks whether a semicolon-delimited `PATH` string already contains `dir`.
#[must_use]
pub fn path_contains_dir(path_value: &str, dir: &str) -> bool {
    let target = normalize_dir(dir);
    if target.is_empty() {
        return false;
    }
    path_value
        .split(';')
        .any(|entry| normalize_dir(entry) == target)
}

/// Appends `dir` to a semicolon-delimited `PATH` string if not already present.
/// Returns `(merged_path, changed)`.
#[must_use]
pub fn merge_dir_into_path(existing: &str, dir: &str) -> (String, bool) {
    let clean_dir = dir.trim().trim_matches('"');
    if clean_dir.is_empty() || path_contains_dir(existing, clean_dir) {
        return (existing.to_string(), false);
    }
    let mut parts: Vec<&str> = existing
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    parts.push(clean_dir);
    (parts.join(";"), true)
}

/// Returns `true` when `poolb.exe` exists in `%LOCALAPPDATA%\PoolbMail\bin` AND that directory
/// is present in `HKCU\Environment\Path`.
#[must_use]
pub fn is_installed_on_path() -> bool {
    let bin_name = if cfg!(windows) { "poolb.exe" } else { "poolb" };
    let Some(bin_dir) = cli_bin_dir() else {
        return false;
    };
    if !bin_dir.join(bin_name).is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        win::read_user_path()
            .ok()
            .flatten()
            .is_some_and(|(path_val, _)| path_contains_dir(&path_val, &bin_dir.to_string_lossy()))
    }
    #[cfg(not(windows))]
    {
        true
    }
}

/// Copies `poolb.exe` into `%LOCALAPPDATA%\PoolbMail\bin` and adds that directory to
/// `HKCU\Environment\Path`, broadcasting `WM_SETTINGCHANGE` so new shells see it immediately.
pub fn install_on_path() -> PoolbResult<()> {
    let bin_name = if cfg!(windows) { "poolb.exe" } else { "poolb" };
    let bin_dir = cli_bin_dir()
        .ok_or_else(|| PoolbError::Internal("LOCALAPPDATA environment variable is not set".into()))?;
    std::fs::create_dir_all(&bin_dir).map_err(|e| {
        PoolbError::Internal(format!("failed to create {}: {e}", bin_dir.display()))
    })?;

    let dst = bin_dir.join(bin_name);
    let sibling = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name(bin_name))
        .filter(|p| p.is_file());

    if let Some(src) = sibling {
        if src != dst {
            copy_binary_safely(&src, &dst)?;
        }
    } else if !dst.is_file() {
        return Err(PoolbError::NotFound(
            "poolb.exe CLI binary was not found next to Poolb Mail. Reinstall Poolb Mail or place poolb.exe alongside poolb-desktop.exe, then try again."
                .into(),
        ));
    }

    #[cfg(windows)]
    {
        let bin_str = bin_dir.to_string_lossy();
        let existing = win::read_user_path()
            .map_err(PoolbError::Internal)?
            .unwrap_or_else(|| (String::new(), true));
        let (merged, changed) = merge_dir_into_path(&existing.0, &bin_str);
        if changed {
            win::write_user_path(&merged, existing.1).map_err(PoolbError::Internal)?;
            win::broadcast_environment_change();
        }
    }

    Ok(())
}

/// Best-effort startup sync: if the user previously installed `poolb.exe` on PATH and the app
/// has been upgraded (sibling `poolb.exe` differs), update `%LOCALAPPDATA%\PoolbMail\bin\poolb.exe`.
pub fn sync_installed_cli_binary() {
    let bin_name = if cfg!(windows) { "poolb.exe" } else { "poolb" };
    let Some(bin_dir) = cli_bin_dir() else {
        return;
    };
    let dst = bin_dir.join(bin_name);
    if !dst.is_file() {
        return;
    }
    let Some(src) = std::env::current_exe()
        .ok()
        .map(|p| p.with_file_name(bin_name))
        .filter(|p| p.is_file())
    else {
        return;
    };
    if src == dst {
        return;
    }
    let needs_update = match (std::fs::metadata(&src), std::fs::metadata(&dst)) {
        (Ok(sm), Ok(dm)) => {
            sm.len() != dm.len()
                || sm
                    .modified()
                    .ok()
                    .zip(dm.modified().ok())
                    .is_some_and(|(s, d)| s > d)
        }
        _ => false,
    };
    if needs_update && let Err(e) = copy_binary_safely(&src, &dst) {
        tracing::debug!("could not refresh installed CLI binary {}: {e}", dst.display());
    }
}

fn copy_binary_safely(src: &Path, dst: &Path) -> PoolbResult<()> {
    let tmp = dst.with_extension("exe.tmp");
    std::fs::copy(src, &tmp)
        .map_err(|e| PoolbError::Internal(format!("failed to copy poolb.exe: {e}")))?;
    if let Err(rename_err) = std::fs::rename(&tmp, dst) {
        // If `dst` is locked by a running CLI process, clean up temp file and report clearly.
        let _ = std::fs::remove_file(&tmp);
        return Err(PoolbError::Internal(format!(
            "failed to update {} (close any running poolb CLI processes and retry): {rename_err}",
            dst.display()
        )));
    }
    Ok(())
}

#[cfg(windows)]
mod win {
    use ::windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS, LPARAM, WPARAM};
    use ::windows::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_EXPAND_SZ,
        REG_OPTION_NON_VOLATILE, REG_SZ, REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW,
        RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    };
    use ::windows::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };
    use ::windows::core::PCWSTR;

    const ENV_SUBKEY: &str = "Environment";
    const PATH_VALUE: &str = "Path";

    struct OwnedKey(HKEY);

    impl Drop for OwnedKey {
        fn drop(&mut self) {
            if !self.0.is_invalid() {
                // SAFETY: `self.0` was opened via Win32 Registry API and has not been closed yet.
                unsafe {
                    let _ = RegCloseKey(self.0);
                }
            }
        }
    }

    fn to_wide_nul(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    /// Reads `HKCU\Environment\Path`, returning `Some((value, is_expand_sz))`.
    pub(crate) fn read_user_path() -> Result<Option<(String, bool)>, String> {
        let subkey_w = to_wide_nul(ENV_SUBKEY);
        let name_w = to_wide_nul(PATH_VALUE);
        let mut hkey = HKEY::default();

        // SAFETY: null-terminated UTF-16 key name lives for the call duration.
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
            return Ok(None);
        }
        if open_err != ERROR_SUCCESS {
            return Err(format!("failed to open HKCU\\Environment (code {})", open_err.0));
        }
        let _guard = OwnedKey(hkey);

        let mut val_type = REG_VALUE_TYPE::default();
        let mut size_bytes: u32 = 0;
        // SAFETY: querying required byte length with null data pointer.
        let len_err = unsafe {
            RegQueryValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                Some(&mut val_type),
                None,
                Some(&mut size_bytes),
            )
        };
        if len_err == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if len_err != ERROR_SUCCESS {
            return Err(format!("failed to query User PATH length (code {})", len_err.0));
        }
        if size_bytes == 0 {
            return Ok(Some((String::new(), val_type == REG_EXPAND_SZ)));
        }

        let wide_len = (size_bytes as usize).div_ceil(2);
        let mut buf: Vec<u16> = vec![0; wide_len];
        let mut actual_bytes = size_bytes;
        // SAFETY: `buf` is at least `size_bytes` bytes long and writable.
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
            return Err(format!("failed to read User PATH (code {})", read_err.0));
        }
        let units = (actual_bytes as usize) / 2;
        let slice = &buf[..units.min(buf.len())];
        let trimmed = slice
            .iter()
            .position(|&c| c == 0)
            .map_or(slice, |nul| &slice[..nul]);
        let text = String::from_utf16_lossy(trimmed);
        let is_expand = val_type == REG_EXPAND_SZ || text.contains('%');
        Ok(Some((text, is_expand)))
    }

    /// Writes `HKCU\Environment\Path` using `REG_EXPAND_SZ` (preserving `%VAR%` references) or `REG_SZ`.
    pub(crate) fn write_user_path(value: &str, use_expand_sz: bool) -> Result<(), String> {
        let subkey_w = to_wide_nul(ENV_SUBKEY);
        let name_w = to_wide_nul(PATH_VALUE);
        let value_w = to_wide_nul(value);
        let mut hkey = HKEY::default();

        // SAFETY: all pointers reference valid null-terminated UTF-16 buffers.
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
                "failed to open HKCU\\Environment for write (code {})",
                open_err.0
            ));
        }
        let _guard = OwnedKey(hkey);

        let byte_len = value_w
            .len()
            .checked_mul(std::mem::size_of::<u16>())
            .ok_or_else(|| "User PATH value too large".to_string())?;
        // SAFETY: `value_w` stays alive across the registry call.
        let bytes = unsafe { std::slice::from_raw_parts(value_w.as_ptr().cast::<u8>(), byte_len) };
        let reg_type = if use_expand_sz || value.contains('%') {
            REG_EXPAND_SZ
        } else {
            REG_SZ
        };

        // SAFETY: `hkey` is open with `KEY_SET_VALUE` and `bytes` is valid UTF-16 with NUL terminator.
        let set_err = unsafe {
            RegSetValueExW(
                hkey,
                PCWSTR(name_w.as_ptr()),
                None,
                reg_type,
                Some(bytes),
            )
        };
        if set_err != ERROR_SUCCESS {
            return Err(format!("failed to write User PATH (code {})", set_err.0));
        }
        Ok(())
    }

    /// Notifies Windows Explorer and newly opened terminals that `HKCU\Environment` changed.
    pub(crate) fn broadcast_environment_change() {
        let env_w = to_wide_nul("Environment");
        // SAFETY: `env_w` is a null-terminated UTF-16 string alive across the synchronous broadcast.
        unsafe {
            let _ = SendMessageTimeoutW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                WPARAM(0),
                LPARAM(env_w.as_ptr() as isize),
                SMTO_ABORTIFHUNG,
                1000,
                None,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn path_merge_is_idempotent_and_case_insensitive_on_windows() {
        let bin = r"C:\Users\alice\AppData\Local\PoolbMail\bin";
        let (merged, changed) = merge_dir_into_path(r"C:\Tools;%USERPROFILE%\.cargo\bin", bin);
        assert!(changed);
        assert!(path_contains_dir(&merged, bin));
        assert!(path_contains_dir(&merged, &format!("{bin}\\")));

        let (again, changed_again) = merge_dir_into_path(&merged, &format!("{bin}\\"));
        assert!(!changed_again);
        assert_eq!(again, merged);

        #[cfg(windows)]
        {
            assert!(path_contains_dir(&merged, &bin.to_ascii_uppercase()));
        }
    }

    #[test]
    fn path_merge_handles_empty_existing_path() {
        let bin = r"C:\Users\alice\AppData\Local\PoolbMail\bin";
        let (merged, changed) = merge_dir_into_path("", bin);
        assert!(changed);
        assert_eq!(merged, bin);
    }
}
