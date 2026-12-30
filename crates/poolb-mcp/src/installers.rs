//! Safe, non-destructive one-click MCP client config installers for all 6 targets:
//! Claude Desktop, Claude Code, Codex (TOML), Cursor, Antigravity, and fx.
//!
//! Features:
//! - Exact config path discovery matching `spec-ai.md` Section 7.3.
//! - Live preview diff (`preview_install`) before touching any file.
//! - Timestamped `.bak` backup + atomic `.tmp` -> rename write.
//! - Preserves all unrelated JSON keys, other `mcpServers`, and TOML comments/tables.

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use poolb_core::ipc::McpClientInstallStatus;
use poolb_core::{McpClientInstallTarget, PoolbError, PoolbResult, now_ms};

/// Server entry key written into every external MCP client config.
pub const POOLB_MCP_SERVER_KEY: &str = "poolb";

/// Optional directory overrides for deterministic unit testing without touching real user configs.
#[derive(Debug, Clone, Default)]
pub struct InstallerPathOverrides {
    pub home_dir: Option<PathBuf>,
    pub roaming_appdata: Option<PathBuf>,
    pub local_appdata: Option<PathBuf>,
}

/// Non-destructive preview returned prior to writing a client configuration file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallPreview {
    pub target: McpClientInstallTarget,
    pub config_path: PathBuf,
    pub already_installed: bool,
    pub before: String,
    pub after: String,
    pub diff: String,
}

/// Result of applying an install or uninstall operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallResult {
    pub target: McpClientInstallTarget,
    pub config_path: PathBuf,
    pub backup_path: Option<PathBuf>,
    pub installed: bool,
}

/// Resolves the canonical config file path for any of the 6 supported MCP clients.
#[must_use]
pub fn resolve_client_config_path(
    target: McpClientInstallTarget,
    overrides: Option<&InstallerPathOverrides>,
) -> PathBuf {
    let home = overrides
        .and_then(|o| o.home_dir.clone())
        .or_else(dirs::home_dir)
        .unwrap_or_else(|| PathBuf::from("."));
    let roaming = overrides
        .and_then(|o| o.roaming_appdata.clone())
        .or_else(dirs::config_dir)
        .unwrap_or_else(|| home.join("AppData").join("Roaming"));
    let local = overrides
        .and_then(|o| o.local_appdata.clone())
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(|| home.join("AppData").join("Local"));

    match target {
        McpClientInstallTarget::ClaudeDesktop => {
            // Check MSIX Store package path `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming\Claude\...`
            let packages = local.join("Packages");
            if let Ok(entries) = fs::read_dir(&packages) {
                for entry in entries.flatten() {
                    let name = entry.file_name().to_string_lossy().to_string();
                    if name.starts_with("Claude_") {
                        let candidate = entry
                            .path()
                            .join("LocalCache")
                            .join("Roaming")
                            .join("Claude")
                            .join("claude_desktop_config.json");
                        if candidate.parent().is_some_and(Path::exists) {
                            return candidate;
                        }
                    }
                }
            }
            roaming.join("Claude").join("claude_desktop_config.json")
        }
        McpClientInstallTarget::ClaudeCode => home.join(".claude.json"),
        McpClientInstallTarget::Codex => home.join(".codex").join("config.toml"),
        McpClientInstallTarget::Cursor => home.join(".cursor").join("mcp.json"),
        McpClientInstallTarget::Antigravity => {
            home.join(".gemini").join("config").join("mcp_config.json")
        }
        McpClientInstallTarget::Fx => home.join(".fx").join("mcp.json"),
    }
}

/// Formats a copy-pasteable manual configuration snippet for a client target.
#[must_use]
pub fn manual_config_snippet(target: McpClientInstallTarget, exe_path: &Path) -> String {
    let exe_str = exe_path.to_string_lossy();
    match target {
        McpClientInstallTarget::Codex => format!(
            "[mcp_servers.{POOLB_MCP_SERVER_KEY}]\ncommand = \"{}\"\nargs = [\"--mcp\"]\n",
            escape_toml_string(&exe_str)
        ),
        _ => {
            let entry = build_json_server_entry(target, &exe_str);
            serde_json::to_string_pretty(&json!({
                "mcpServers": {
                    POOLB_MCP_SERVER_KEY: entry
                }
            }))
            .unwrap_or_default()
        }
    }
}

/// Inspects installation status for all 6 supported MCP clients.
#[must_use]
pub fn inspect_all_clients(
    exe_path: &Path,
    overrides: Option<&InstallerPathOverrides>,
) -> Vec<McpClientInstallStatus> {
    McpClientInstallTarget::all()
        .into_iter()
        .map(|target| {
            let config_path = resolve_client_config_path(target, overrides);
            let installed = is_installed_at(target, &config_path);
            McpClientInstallStatus {
                target,
                display_name: target.display_name().to_string(),
                config_path: config_path.to_string_lossy().to_string(),
                installed,
                manual_snippet: manual_config_snippet(target, exe_path),
            }
        })
        .collect()
}

/// Computes a non-destructive preview & unified diff for installing Poolb Mail into a client.
pub fn preview_install(
    target: McpClientInstallTarget,
    exe_path: &Path,
    overrides: Option<&InstallerPathOverrides>,
) -> PoolbResult<InstallPreview> {
    let config_path = resolve_client_config_path(target, overrides);
    let before = if config_path.is_file() {
        fs::read_to_string(&config_path)?
    } else {
        String::new()
    };
    let already_installed = is_installed_in_content(target, &before);
    let exe_str = exe_path.to_string_lossy();
    let after = patch_install_content(target, &before, &exe_str)?;
    let diff = compute_line_diff(&before, &after);

    Ok(InstallPreview {
        target,
        config_path,
        already_installed,
        before,
        after,
        diff,
    })
}

/// Safely patches a client's config file (creating a timestamped `.bak` backup + atomic write).
pub fn install_client(
    target: McpClientInstallTarget,
    exe_path: &Path,
    overrides: Option<&InstallerPathOverrides>,
) -> PoolbResult<InstallResult> {
    let preview = preview_install(target, exe_path, overrides)?;
    let backup_path = write_config_with_backup(&preview.config_path, &preview.after)?;
    Ok(InstallResult {
        target,
        config_path: preview.config_path,
        backup_path,
        installed: true,
    })
}

/// Safely removes ONLY the `poolb` MCP entry from a client's config file (creating `.bak` backup).
pub fn uninstall_client(
    target: McpClientInstallTarget,
    overrides: Option<&InstallerPathOverrides>,
) -> PoolbResult<InstallResult> {
    let config_path = resolve_client_config_path(target, overrides);
    if !config_path.is_file() {
        return Ok(InstallResult {
            target,
            config_path,
            backup_path: None,
            installed: false,
        });
    }
    let before = fs::read_to_string(&config_path)?;
    let after = patch_uninstall_content(target, &before)?;
    let backup_path = write_config_with_backup(&config_path, &after)?;
    Ok(InstallResult {
        target,
        config_path,
        backup_path,
        installed: false,
    })
}

fn is_installed_at(target: McpClientInstallTarget, path: &Path) -> bool {
    fs::read_to_string(path)
        .ok()
        .is_some_and(|content| is_installed_in_content(target, &content))
}

fn is_installed_in_content(target: McpClientInstallTarget, content: &str) -> bool {
    if content.trim().is_empty() {
        return false;
    }
    match target {
        McpClientInstallTarget::Codex => {
            let header = format!("[mcp_servers.{POOLB_MCP_SERVER_KEY}]");
            content.lines().any(|l| l.trim() == header)
        }
        _ => serde_json::from_str::<Value>(content)
            .ok()
            .and_then(|v| v.pointer(&format!("/mcpServers/{POOLB_MCP_SERVER_KEY}")).cloned())
            .is_some(),
    }
}

fn build_json_server_entry(target: McpClientInstallTarget, exe_str: &str) -> Value {
    match target {
        McpClientInstallTarget::ClaudeCode => json!({
            "type": "stdio",
            "command": exe_str,
            "args": ["--mcp"],
            "env": {}
        }),
        McpClientInstallTarget::Fx => json!({
            "type": "stdio",
            "command": exe_str,
            "args": ["--mcp"]
        }),
        _ => json!({
            "command": exe_str,
            "args": ["--mcp"]
        }),
    }
}

fn patch_install_content(
    target: McpClientInstallTarget,
    existing: &str,
    exe_str: &str,
) -> PoolbResult<String> {
    match target {
        McpClientInstallTarget::Codex => Ok(patch_toml_install(existing, exe_str)),
        _ => patch_json_install(target, existing, exe_str),
    }
}

fn patch_uninstall_content(target: McpClientInstallTarget, existing: &str) -> PoolbResult<String> {
    match target {
        McpClientInstallTarget::Codex => Ok(patch_toml_uninstall(existing)),
        _ => patch_json_uninstall(existing),
    }
}

fn patch_json_install(
    target: McpClientInstallTarget,
    existing: &str,
    exe_str: &str,
) -> PoolbResult<String> {
    let mut root: Value = if existing.trim().is_empty() {
        Value::Object(Map::new())
    } else {
        serde_json::from_str(existing).map_err(|e| {
            PoolbError::InvalidInput(format!(
                "Existing {} config is not valid JSON: {e}",
                target.display_name()
            ))
        })?
    };

    let obj = root.as_object_mut().ok_or_else(|| {
        PoolbError::InvalidInput("MCP client JSON config root must be an object".to_string())
    })?;

    let servers = obj
        .entry("mcpServers".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    let servers_map = servers.as_object_mut().ok_or_else(|| {
        PoolbError::InvalidInput("`mcpServers` field must be a JSON object".to_string())
    })?;

    servers_map.insert(
        POOLB_MCP_SERVER_KEY.to_string(),
        build_json_server_entry(target, exe_str),
    );

    let mut out = serde_json::to_string_pretty(&root)?;
    out.push('\n');
    Ok(out)
}

fn patch_json_uninstall(existing: &str) -> PoolbResult<String> {
    if existing.trim().is_empty() {
        return Ok(String::new());
    }
    let mut root: Value = serde_json::from_str(existing)
        .map_err(|e| PoolbError::InvalidInput(format!("Existing JSON config invalid: {e}")))?;
    if let Some(servers) = root.get_mut("mcpServers").and_then(Value::as_object_mut) {
        servers.remove(POOLB_MCP_SERVER_KEY);
    }
    let mut out = serde_json::to_string_pretty(&root)?;
    out.push('\n');
    Ok(out)
}

/// Losslessly patches `[mcp_servers.poolb]` in Codex's `config.toml`, preserving all other
/// comments, keys, and sections verbatim.
fn patch_toml_install(existing: &str, exe_str: &str) -> String {
    let block = format!(
        "[mcp_servers.{POOLB_MCP_SERVER_KEY}]\ncommand = \"{}\"\nargs = [\"--mcp\"]\n",
        escape_toml_string(exe_str)
    );
    let stripped = patch_toml_uninstall(existing);
    if stripped.trim().is_empty() {
        return block;
    }
    let trimmed_end = stripped.trim_end_matches(['\r', '\n']);
    format!("{trimmed_end}\n\n{block}")
}

/// Losslessly removes `[mcp_servers.poolb]` (and any nested `[mcp_servers.poolb.*]` subtables)
/// from Codex's `config.toml` while preserving every other line verbatim.
fn patch_toml_uninstall(existing: &str) -> String {
    let target_header = format!("[mcp_servers.{POOLB_MCP_SERVER_KEY}]");
    let target_prefix = format!("[mcp_servers.{POOLB_MCP_SERVER_KEY}.");

    let mut kept = Vec::new();
    let mut skipping = false;

    for line in existing.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with('[') && trimmed.ends_with(']') {
            if trimmed == target_header || trimmed.starts_with(&target_prefix) {
                skipping = true;
                continue;
            }
            skipping = false;
        }
        if !skipping {
            kept.push(line);
        }
    }

    let joined = kept.join("\n").trim_end().to_string();
    if joined.is_empty() {
        String::new()
    } else {
        format!("{joined}\n")
    }
}

fn escape_toml_string(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn write_config_with_backup(path: &Path, content: &str) -> PoolbResult<Option<PathBuf>> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let backup_path = if path.is_file() {
        let bak = PathBuf::from(format!("{}.{}.bak", path.display(), now_ms()));
        fs::copy(path, &bak)?;
        Some(bak)
    } else {
        None
    };

    let tmp_path = PathBuf::from(format!("{}.{}.tmp", path.display(), uuid::Uuid::new_v4()));
    fs::write(&tmp_path, content)?;
    if let Err(err) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(err.into());
    }
    Ok(backup_path)
}

fn compute_line_diff(before: &str, after: &str) -> String {
    let old_lines: Vec<&str> = before.lines().collect();
    let new_lines: Vec<&str> = after.lines().collect();
    let mut diff = String::new();
    let max_len = old_lines.len().max(new_lines.len());
    for i in 0..max_len {
        match (old_lines.get(i), new_lines.get(i)) {
            (Some(a), Some(b)) if a == b => {
                diff.push_str(&format!("  {a}\n"));
            }
            (Some(a), Some(b)) => {
                diff.push_str(&format!("- {a}\n+ {b}\n"));
            }
            (Some(a), None) => {
                diff.push_str(&format!("- {a}\n"));
            }
            (None, Some(b)) => {
                diff.push_str(&format!("+ {b}\n"));
            }
            (None, None) => {}
        }
    }
    diff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_6_client_installers_roundtrip_non_destructively_with_backups() {
        let root = std::env::temp_dir().join(format!("poolb-mcp-inst-{}", uuid::Uuid::new_v4()));
        fs::create_dir_all(&root).unwrap();

        let overrides = InstallerPathOverrides {
            home_dir: Some(root.join("home")),
            roaming_appdata: Some(root.join("roaming")),
            local_appdata: Some(root.join("local")),
        };
        let exe = PathBuf::from(r"C:\Program Files\Poolb Mail\poolb-mail.exe");

        // Pre-seed existing configs with unrelated entries & comments to prove non-destructive patching
        let codex_path = resolve_client_config_path(McpClientInstallTarget::Codex, Some(&overrides));
        fs::create_dir_all(codex_path.parent().unwrap()).unwrap();
        fs::write(
            &codex_path,
            "# User Codex config\nmodel = \"o3\"\n\n[mcp_servers.other]\ncommand = \"other-mcp\"\n",
        )
        .unwrap();

        let claude_path =
            resolve_client_config_path(McpClientInstallTarget::ClaudeDesktop, Some(&overrides));
        fs::create_dir_all(claude_path.parent().unwrap()).unwrap();
        fs::write(
            &claude_path,
            r#"{"theme":"dark","mcpServers":{"existing":{"command":"keep-me"}}}"#,
        )
        .unwrap();

        for target in McpClientInstallTarget::all() {
            let preview = preview_install(target, &exe, Some(&overrides)).unwrap();
            assert!(!preview.already_installed);
            assert!(preview.diff.contains("poolb"));

            let installed = install_client(target, &exe, Some(&overrides)).unwrap();
            assert!(installed.installed);
            assert!(installed.config_path.is_file());

            // Existing files must have generated a .bak backup
            if matches!(
                target,
                McpClientInstallTarget::Codex | McpClientInstallTarget::ClaudeDesktop
            ) {
                let bak = installed.backup_path.expect("backup created");
                assert!(bak.is_file());
            }

            // Re-inspecting confirms installed == true
            let after_preview = preview_install(target, &exe, Some(&overrides)).unwrap();
            assert!(after_preview.already_installed);
        }

        // Verify unrelated settings survived intact
        let codex_content = fs::read_to_string(&codex_path).unwrap();
        assert!(codex_content.contains("# User Codex config"));
        assert!(codex_content.contains("[mcp_servers.other]"));
        assert!(codex_content.contains("[mcp_servers.poolb]"));

        let claude_val: Value =
            serde_json::from_str(&fs::read_to_string(&claude_path).unwrap()).unwrap();
        assert_eq!(claude_val["theme"], "dark");
        assert_eq!(claude_val["mcpServers"]["existing"]["command"], "keep-me");
        assert_eq!(
            claude_val["mcpServers"]["poolb"]["args"],
            json!(["--mcp"])
        );

        // Uninstall all 6 cleanly and verify unrelated entries remain
        for target in McpClientInstallTarget::all() {
            let res = uninstall_client(target, Some(&overrides)).unwrap();
            assert!(!res.installed);
        }
        let codex_after_uninstall = fs::read_to_string(&codex_path).unwrap();
        assert!(codex_after_uninstall.contains("[mcp_servers.other]"));
        assert!(!codex_after_uninstall.contains("[mcp_servers.poolb]"));

        let _ = fs::remove_dir_all(&root);
    }
}
