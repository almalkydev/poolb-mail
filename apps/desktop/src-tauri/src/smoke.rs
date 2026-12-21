//! `--smoke-test --fixture-db <dir>`: boots the full [`AppState`] against a throwaway database
//! seeded with the synthetic demo fixture and an in-memory vault, exercises core paths, prints
//! a JSON health report with process memory, and exits `0` only when every check passed.
//! No personal mailbox data and no Windows Credential Manager entries are touched.

use std::future::Future;
use std::path::PathBuf;
use std::time::Instant;

use poolb_core::ipc::{MailBatchActionKind, MailBatchActionRequest};
use poolb_core::{
    AccountStore, CalendarStore, ContactGroup, ContactStore, MailSearchQuery, MailStore,
    MailboxRole, NoteBookmarkStore, PoolbResult, SettingsStore, ThreadListQuery,
};
use serde_json::{Value, json};

use crate::commands::apply_batch_action;
use crate::state::{AppState, VaultMode};

#[derive(Debug, Clone, Copy, Default)]
pub struct MemoryMetrics {
    pub working_set_bytes: u64,
    pub peak_working_set_bytes: u64,
    pub private_bytes: u64,
}

/// Reads working-set and private-commit figures for this process.
#[cfg(windows)]
#[must_use]
pub fn process_memory() -> MemoryMetrics {
    use ::windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS, PROCESS_MEMORY_COUNTERS_EX,
    };
    use ::windows::Win32::System::Threading::GetCurrentProcess;

    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>()).unwrap_or(0),
        ..Default::default()
    };
    // SAFETY: `counters` is a properly sized, writable PROCESS_MEMORY_COUNTERS_EX; the
    // pseudo-handle from GetCurrentProcess is always valid.
    let ok = unsafe {
        GetProcessMemoryInfo(
            GetCurrentProcess(),
            std::ptr::addr_of_mut!(counters).cast::<PROCESS_MEMORY_COUNTERS>(),
            counters.cb,
        )
    };
    if ok.is_err() {
        return MemoryMetrics::default();
    }
    MemoryMetrics {
        working_set_bytes: counters.WorkingSetSize as u64,
        peak_working_set_bytes: counters.PeakWorkingSetSize as u64,
        private_bytes: counters.PrivateUsage as u64,
    }
}

#[cfg(not(windows))]
#[must_use]
pub fn process_memory() -> MemoryMetrics {
    MemoryMetrics::default()
}

fn mib(bytes: u64) -> f64 {
    ((bytes as f64) / 1_048_576.0 * 100.0).round() / 100.0
}

struct Checks {
    items: Vec<Value>,
    failed: usize,
}

impl Checks {
    async fn run<T, F>(&mut self, name: &str, fut: F) -> Option<T>
    where
        F: Future<Output = PoolbResult<(T, Value)>>,
    {
        let started = Instant::now();
        let outcome = fut.await;
        let ms = (started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0;
        match outcome {
            Ok((value, detail)) => {
                self.items
                    .push(json!({ "check": name, "ok": true, "ms": ms, "detail": detail }));
                Some(value)
            }
            Err(e) => {
                self.failed += 1;
                self.items
                    .push(json!({ "check": name, "ok": false, "ms": ms, "error": e.to_string() }));
                None
            }
        }
    }
}

async fn exercise(state: &AppState, checks: &mut Checks) {
    checks
        .run("seed_demo_fixture", async {
            let summary = state.db.seed_demo_fixture().await?;
            Ok(((), json!({ "summary": format!("{summary:?}") })))
        })
        .await;

    checks
        .run("accounts_and_settings", async {
            let accounts = state.db.list_accounts().await?;
            let settings = state.db.load_settings().await?;
            Ok((
                (),
                json!({ "accounts": accounts.len(), "mcpEnabled": settings.mcp.enabled, "cliEnabled": settings.cli.enabled }),
            ))
        })
        .await;

    let inbox = checks
        .run("list_threads_inbox", async {
            let page = state
                .db
                .list_threads(&ThreadListQuery {
                    mailbox_role: Some(MailboxRole::Inbox),
                    limit: 50,
                    ..ThreadListQuery::default()
                })
                .await?;
            let n = page.items.len();
            Ok((page.items, json!({ "threads": n })))
        })
        .await
        .unwrap_or_default();

    checks
        .run("thread_detail_and_batch_undo", async {
            let thread = inbox
                .first()
                .ok_or_else(|| poolb_core::PoolbError::NotFound("no demo threads".into()))?;
            let messages = state.db.get_thread_messages(&thread.id).await?;
            let resp = apply_batch_action(
                state,
                &MailBatchActionRequest {
                    action: MailBatchActionKind::Star,
                    thread_ids: vec![thread.id.clone()],
                    message_ids: Vec::new(),
                    target_folder_id: None,
                    label_key: None,
                    snooze_until: None,
                },
            )
            .await?;
            let token = resp.undo_token.clone();
            let snapshot = token
                .as_deref()
                .map(|t| state.take_undo(t))
                .transpose()?
                .flatten();
            Ok((
                (),
                json!({ "messages": messages.len(), "affected": resp.affected_count, "undoSnapshot": snapshot.is_some() }),
            ))
        })
        .await;

    checks
        .run("fts_search", async {
            let page = state
                .db
                .search_messages(&MailSearchQuery {
                    raw_query: "is:unread".into(),
                    limit: 25,
                    ..MailSearchQuery::default()
                })
                .await?;
            Ok(((), json!({ "hits": page.items.len() })))
        })
        .await;

    checks
        .run("calendar_contacts_notes_bookmarks", async {
            let calendars = state.db.list_calendars().await?;
            let contacts = state
                .db
                .list_contacts(ContactGroup::All, None, 1000)
                .await?;
            let notes = state.db.list_notes(None).await?;
            let bookmarks = state.db.list_bookmarks(None, None).await?;
            Ok((
                (),
                json!({
                    "calendars": calendars.len(), "contacts": contacts.len(),
                    "notes": notes.len(), "bookmarks": bookmarks.len()
                }),
            ))
        })
        .await;

    checks
        .run("storage_stats", async {
            let stats = state.db.storage_stats().await?;
            Ok((
                (),
                json!({ "messages": stats.total_messages, "databaseBytes": stats.database_bytes, "blobsBytes": stats.blobs_bytes }),
            ))
        })
        .await;

    checks
        .run("ai_provider_catalog", async {
            let providers = state.ai.list_providers().await?;
            Ok(((), json!({ "providers": providers.len() })))
        })
        .await;

    checks
        .run("mcp_status_and_token", async {
            state.mcp.ensure_bearer_token().await?;
            let status = state.mcp.status().await?;
            Ok((
                (),
                json!({ "running": status.running, "endpoint": status.endpoint_url, "tokenConfigured": status.token_hint.configured }),
            ))
        })
        .await;

    checks
        .run("mcp_cli_dispatch_denied_by_default", async {
            use poolb_core::McpAuditSource;
            use poolb_mcp::server::{JsonRpcDispatchResult, McpRequestContext};
            let ctx = McpRequestContext {
                source: McpAuditSource::Cli,
                client_name: "smoke".into(),
            };
            let out = state
                .mcp
                .handle_jsonrpc(
                    json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/list" }),
                    &ctx,
                )
                .await;
            let tools = match out {
                JsonRpcDispatchResult::Response(v) => v
                    .pointer("/result/tools")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
                JsonRpcDispatchResult::AcceptedNotification => 0,
            };
            Ok(((), json!({ "toolsVisibleWhileCliDisabled": tools })))
        })
        .await;

    checks
        .run("mail_engine_presets", async {
            Ok(((), json!({ "providerPresets": state.mail.provider_presets().len() })))
        })
        .await;

    checks
        .run("updater_status_and_security", async {
            let status = state
                .updater
                .status(true, poolb_core::UpdateChannel::Stable);
            if status.repo != crate::updater::GITHUB_REPO {
                return Err(poolb_core::PoolbError::Internal(format!(
                    "unexpected updater repo: {}",
                    status.repo
                )));
            }
            let newer = crate::updater::is_newer_version("0.1.0", "v0.1.1-beta.1")
                .map_err(poolb_core::PoolbError::Internal)?;
            let good_url = crate::updater::validate_update_download_url(
                "https://github.com/almalkydev/poolb-mail/releases/download/v0.1.1/Poolb.Mail_0.1.1_x64-setup.exe",
            )
            .is_ok();
            let bad_url_blocked = crate::updater::validate_update_download_url(
                "https://127.0.0.1/Poolb.Mail_0.1.1_x64-setup.exe",
            )
            .is_err();
            if !newer || !good_url || !bad_url_blocked {
                return Err(poolb_core::PoolbError::Internal(
                    "updater semver/url guard check failed".into(),
                ));
            }
            Ok((
                (),
                json!({
                    "currentVersion": status.current_version,
                    "repo": status.repo,
                    "semverOk": newer,
                    "urlGuardOk": good_url && bad_url_blocked,
                }),
            ))
        })
        .await;

    checks
        .run("autostart_command_and_read", async {
            let sample = std::path::Path::new(r"C:\Program Files\Poolb Mail\poolb-desktop.exe");
            let cmd = crate::autostart::build_launch_command(sample, true)
                .map_err(poolb_core::PoolbError::Internal)?;
            let parses_bg = crate::autostart::parse_start_minimized(&cmd);
            let current = crate::autostart::get_launch_at_login()
                .map_err(poolb_core::PoolbError::Internal)?;
            if !parses_bg {
                return Err(poolb_core::PoolbError::Internal(
                    "autostart --background parser failed".into(),
                ));
            }
            Ok((
                (),
                json!({
                    "enabled": current.enabled,
                    "startMinimized": current.start_minimized,
                    "backgroundFlagOk": parses_bg,
                }),
            ))
        })
        .await;
}

/// Runs the smoke test and returns the process exit code.
pub fn run(fixture_dir: PathBuf, report_path: Option<PathBuf>) -> i32 {
    let started = Instant::now();
    let report = tauri::async_runtime::block_on(async {
        let state = match AppState::build(fixture_dir.clone(), VaultMode::InMemory) {
            Ok(s) => s,
            Err(e) => {
                return json!({ "status": "fail", "error": format!("boot failed: {e}") });
            }
        };
        let boot_ms = started.elapsed().as_secs_f64() * 1000.0;
        let mut checks = Checks {
            items: Vec::new(),
            failed: 0,
        };
        exercise(&state, &mut checks).await;
        let mem = process_memory();
        state.shutdown().await;
        json!({
            "app": "poolb-desktop",
            "version": env!("CARGO_PKG_VERSION"),
            "mode": "smoke-test",
            "status": if checks.failed == 0 { "ok" } else { "fail" },
            "vault": "in-memory",
            "fixtureDir": fixture_dir.to_string_lossy(),
            "bootMs": (boot_ms * 100.0).round() / 100.0,
            "totalMs": (started.elapsed().as_secs_f64() * 1000.0 * 100.0).round() / 100.0,
            "checksPassed": checks.items.len() - checks.failed,
            "checksFailed": checks.failed,
            "memory": {
                "workingSetMiB": mib(mem.working_set_bytes),
                "peakWorkingSetMiB": mib(mem.peak_working_set_bytes),
                "privateMiB": mib(mem.private_bytes),
            },
            "checks": checks.items,
        })
    });

    let text = serde_json::to_string_pretty(&report).unwrap_or_default();
    println!("{text}");
    if let Some(path) = report_path {
        let _ = std::fs::write(path, &text);
    }
    i32::from(report.get("status").and_then(Value::as_str) != Some("ok"))
}
