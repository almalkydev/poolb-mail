//! `poolb` — Command-line interface and MCP stdio bridge for Poolb Mail.
//!
//! Talks to a running `poolb-desktop` instance over the per-user Windows Named Pipe
//! (`\\.\pipe\poolb-mail-ipc-<user>`) or loopback MCP HTTP endpoint, or operates directly
//! against a local SQLite database when `--db <dir>` is supplied.

use std::path::PathBuf;
use std::sync::Arc;

use clap::{Parser, Subcommand};
use poolb_ai::{AiEngine, AiEngineDeps};
use poolb_core::{
    AccountStore, EventBus, InMemoryEventBus, InMemorySecretVault, MailStore, McpAuditSource,
    PoolbError, PoolbResult, SecretScope, SecretVault, SettingsStore, WindowsCredentialVault,
};
use poolb_db::PoolbDb;
use poolb_mcp::server::{JsonRpcDispatchResult, McpRequestContext};
use poolb_mcp::{McpServer, McpServerDeps};
use secrecy::ExposeSecret;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[derive(Debug, Parser)]
#[command(
    name = "poolb",
    version,
    about = "Poolb Mail CLI & MCP stdio bridge",
    arg_required_else_help = true
)]
struct Cli {
    /// Run as an MCP 2025-06-18 stdio server/bridge for Claude Desktop, Cursor, Codex, etc.
    #[arg(long, global = true)]
    mcp: bool,

    /// Emit raw machine-readable JSON output.
    #[arg(long, global = true)]
    json: bool,

    /// Operate directly against a local Poolb Mail data directory (offline mode).
    #[arg(long, value_name = "DIR", global = true)]
    db: Option<PathBuf>,

    /// Loopback MCP HTTP port (default: 47800).
    #[arg(long, default_value_t = 47800, global = true)]
    port: u16,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// List inbox threads/messages.
    Inbox {
        #[arg(long)]
        account: Option<String>,
        #[arg(long)]
        unread: bool,
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// Search mail using FTS5 and Gmail-style operators.
    Search {
        query: String,
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// Read a single message by ID.
    Read { id: String },
    /// Read an entire thread by ID.
    Thread { id: String },
    /// Send an email (respects MCP/CLI send permission gate).
    Send {
        #[arg(long)]
        to: String,
        #[arg(long)]
        subject: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        cc: Option<String>,
        #[arg(long)]
        bcc: Option<String>,
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        send_at: Option<String>,
    },
    /// Create a draft email.
    Draft {
        #[arg(long)]
        to: Option<String>,
        #[arg(long)]
        subject: Option<String>,
        #[arg(long)]
        body: String,
        #[arg(long)]
        cc: Option<String>,
        #[arg(long)]
        from: Option<String>,
    },
    /// Reply to an existing message.
    Reply {
        id: String,
        #[arg(long)]
        body: String,
        #[arg(long)]
        all: bool,
        #[arg(long)]
        cc: Option<String>,
    },
    /// Archive one or more messages.
    Archive {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Move one or more messages to Trash.
    Delete {
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Move one or more messages to a target folder.
    Move {
        #[arg(long)]
        folder: String,
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Add or remove a label on messages.
    Label {
        #[arg(long)]
        label: String,
        #[arg(long)]
        remove: bool,
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Star or unstar messages.
    Star {
        #[arg(long)]
        unstar: bool,
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Mark messages as read or unread.
    MarkRead {
        #[arg(long)]
        unread: bool,
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// Snooze messages until an ISO-8601 timestamp or natural phrase.
    Snooze {
        #[arg(long)]
        until: String,
        #[arg(required = true)]
        ids: Vec<String>,
    },
    /// List configured accounts.
    Accounts,
    /// List folders (optionally for one account).
    Folders {
        #[arg(long)]
        account: Option<String>,
    },
    /// List labels.
    Labels,
    /// List upcoming calendar events.
    Calendar {
        #[arg(long)]
        from: Option<String>,
        #[arg(long)]
        to: Option<String>,
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// Search contacts.
    Contacts {
        #[arg(long)]
        query: Option<String>,
        #[arg(long, default_value_t = 25)]
        limit: u32,
    },
    /// Search notes.
    Notes {
        #[arg(long)]
        query: Option<String>,
    },
    /// Search bookmarks.
    Bookmarks {
        #[arg(long)]
        query: Option<String>,
        #[arg(long)]
        folder: Option<String>,
    },
    /// Summarize an email or query AI memory.
    Ai {
        /// Message ID to summarize, or free-text query for AI memory when `--memory` is set.
        target: String,
        #[arg(long)]
        memory: bool,
    },
    /// Show Poolb Mail desktop/database & MCP status.
    Status,
}

fn pipe_name() -> String {
    let user: String = std::env::var("USERNAME")
        .unwrap_or_else(|_| "user".into())
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!(r"\\.\pipe\poolb-mail-ipc-{user}")
}

fn tool_call_payload(name: &str, arguments: Value) -> Value {
    json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {
            "name": name,
            "arguments": arguments,
        }
    })
}

fn build_request(cmd: &Command) -> Value {
    match cmd {
        Command::Inbox {
            account,
            unread,
            limit,
        } => tool_call_payload(
            "list_emails",
            json!({
                "mailbox": "inbox",
                "account": account,
                "unread_only": unread,
                "limit": limit,
            }),
        ),
        Command::Search { query, limit } => {
            tool_call_payload("search_emails", json!({ "query": query, "limit": limit }))
        }
        Command::Read { id } => tool_call_payload("read_email", json!({ "id": id })),
        Command::Thread { id } => tool_call_payload("read_thread", json!({ "id": id })),
        Command::Send {
            to,
            subject,
            body,
            cc,
            bcc,
            from,
            send_at,
        } => tool_call_payload(
            "send_email",
            json!({
                "to": to,
                "subject": subject,
                "body": body,
                "cc": cc,
                "bcc": bcc,
                "from": from,
                "send_at": send_at,
            }),
        ),
        Command::Draft {
            to,
            subject,
            body,
            cc,
            from,
        } => tool_call_payload(
            "draft_email",
            json!({
                "to": to,
                "subject": subject,
                "body": body,
                "cc": cc,
                "from": from,
            }),
        ),
        Command::Reply { id, body, all, cc } => tool_call_payload(
            "reply_to_email",
            json!({ "id": id, "body": body, "reply_all": all, "cc": cc }),
        ),
        Command::Archive { ids } => tool_call_payload("archive_emails", json!({ "ids": ids })),
        Command::Delete { ids } => tool_call_payload("trash_emails", json!({ "ids": ids })),
        Command::Move { folder, ids } => {
            tool_call_payload("move_emails", json!({ "ids": ids, "folder": folder }))
        }
        Command::Label { label, remove, ids } => tool_call_payload(
            "label_emails",
            json!({ "ids": ids, "label": label, "remove": remove }),
        ),
        Command::Star { unstar, ids } => tool_call_payload(
            "mark_emails",
            json!({ "ids": ids, "as": if *unstar { "unstarred" } else { "starred" } }),
        ),
        Command::MarkRead { unread, ids } => tool_call_payload(
            "mark_emails",
            json!({ "ids": ids, "as": if *unread { "unread" } else { "read" } }),
        ),
        Command::Snooze { until, ids } => {
            tool_call_payload("snooze_emails", json!({ "ids": ids, "until": until }))
        }
        Command::Accounts => tool_call_payload("list_accounts", json!({})),
        Command::Folders { account } => {
            tool_call_payload("list_folders", json!({ "account": account }))
        }
        Command::Labels => tool_call_payload("list_labels", json!({})),
        Command::Calendar { from, to, limit } => tool_call_payload(
            "list_calendar_events",
            json!({ "from": from, "to": to, "limit": limit }),
        ),
        Command::Contacts { query, limit } => {
            tool_call_payload("search_contacts", json!({ "query": query, "limit": limit }))
        }
        Command::Notes { query } => tool_call_payload("search_notes", json!({ "query": query })),
        Command::Bookmarks { query, folder } => tool_call_payload(
            "search_bookmarks",
            json!({ "query": query, "folder": folder }),
        ),
        Command::Ai { target, memory } => {
            if *memory {
                tool_call_payload("search_ai_memory", json!({ "query": target }))
            } else {
                tool_call_payload("summarize_email", json!({ "id": target }))
            }
        }
        Command::Status => json!({ "jsonrpc": "2.0", "id": 1, "method": "poolb/status" }),
    }
}

#[cfg(windows)]
async fn send_over_pipe(request: &Value) -> PoolbResult<Value> {
    use tokio::net::windows::named_pipe::ClientOptions;

    let mut client = ClientOptions::new()
        .open(pipe_name())
        .map_err(|e| PoolbError::Network(format!("named pipe connect failed: {e}")))?;
    let mut line = serde_json::to_vec(request)?;
    line.push(b'\n');
    client.write_all(&line).await?;
    client.flush().await?;

    let mut reader = BufReader::new(client);
    let mut resp = String::new();
    let n = reader.read_line(&mut resp).await?;
    if n == 0 {
        return Err(PoolbError::Network(
            "poolb-desktop closed the IPC pipe without a response".into(),
        ));
    }
    Ok(serde_json::from_str(resp.trim())?)
}

#[cfg(not(windows))]
async fn send_over_pipe(_request: &Value) -> PoolbResult<Value> {
    Err(PoolbError::Network(
        "named pipe IPC is only supported on Windows".into(),
    ))
}

async fn send_over_http(port: u16, request: &Value) -> PoolbResult<Value> {
    let vault = WindowsCredentialVault::new();
    let token = vault
        .get_secret(&SecretScope::McpBearerToken, "default")
        .await?
        .ok_or_else(|| {
            PoolbError::Unauthorized(
                "MCP bearer token not found; enable MCP in Poolb Mail Settings or start poolb-desktop"
                    .into(),
            )
        })?;
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| PoolbError::Network(e.to_string()))?;
    let url = format!("http://127.0.0.1:{port}/mcp");
    let resp = client
        .post(&url)
        .bearer_auth(token.expose_secret())
        .header("Accept", "application/json")
        .json(request)
        .send()
        .await
        .map_err(|e| PoolbError::Network(format!("HTTP request to {url} failed: {e}")))?;
    if !resp.status().is_success() {
        return Err(PoolbError::Protocol(format!(
            "loopback MCP server returned HTTP {}",
            resp.status()
        )));
    }
    resp.json::<Value>()
        .await
        .map_err(|e| PoolbError::Protocol(e.to_string()))
}

async fn run_offline(db_dir: PathBuf, request: Value) -> PoolbResult<Value> {
    let db = Arc::new(PoolbDb::open(&db_dir)?);
    let vault: Arc<dyn SecretVault> = Arc::new(InMemorySecretVault::new());
    let bus: Arc<dyn EventBus> = Arc::new(InMemoryEventBus::new());
    let ai = Arc::new(AiEngine::new(AiEngineDeps {
        mail_store: db.clone(),
        account_store: db.clone(),
        calendar_store: db.clone(),
        memory_store: db.clone(),
        settings_store: db.clone(),
        secrets: vault.clone(),
        event_bus: bus.clone(),
        translation_models_dir: Some(db_dir.join("translation-models")),
    })?);
    let mcp = McpServer::new(McpServerDeps {
        mail_store: db.clone(),
        account_store: db.clone(),
        calendar_store: db.clone(),
        contact_store: db.clone(),
        note_bookmark_store: db.clone(),
        memory_store: db.clone(),
        settings_store: db.clone(),
        audit_store: db.clone(),
        secrets: vault,
        event_bus: bus,
        ai_engine: Some(ai),
        confirmation_handler: None,
    });

    if request.get("method").and_then(Value::as_str) == Some("poolb/status") {
        let settings = db.load_settings().await?;
        let accounts = db.list_accounts().await?.len();
        let stats = db.storage_stats().await?;
        let resp = json!({
            "jsonrpc": "2.0",
            "id": 1,
            "result": {
                "mode": "offline",
                "dbDir": db_dir.to_string_lossy(),
                "accounts": accounts,
                "messages": stats.total_messages,
                "cliEnabled": settings.cli.enabled,
                "mcpEnabled": settings.mcp.enabled,
            }
        });
        db.shutdown();
        return Ok(resp);
    }

    let ctx = McpRequestContext {
        source: McpAuditSource::Cli,
        client_name: "poolb-cli-offline".into(),
    };
    let out = match mcp.handle_jsonrpc(request, &ctx).await {
        JsonRpcDispatchResult::Response(v) => v,
        JsonRpcDispatchResult::AcceptedNotification => json!({ "ok": true }),
    };
    db.shutdown();
    Ok(out)
}

fn print_response(resp: &Value, raw_json: bool) -> i32 {
    if raw_json {
        println!(
            "{}",
            serde_json::to_string_pretty(resp).unwrap_or_else(|_| resp.to_string())
        );
        return i32::from(resp.get("error").is_some());
    }
    if let Some(err) = resp.get("error") {
        let msg = err
            .get("message")
            .and_then(Value::as_str)
            .unwrap_or("unknown error");
        eprintln!("error: {msg}");
        return 1;
    }
    if let Some(content) = resp.pointer("/result/content").and_then(Value::as_array) {
        let is_err = resp
            .pointer("/result/isError")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        for item in content {
            if let Some(text) = item.get("text").and_then(Value::as_str) {
                if is_err {
                    eprintln!("{text}");
                } else {
                    println!("{text}");
                }
            }
        }
        return i32::from(is_err);
    }
    let result = resp.get("result").unwrap_or(resp);
    println!(
        "{}",
        serde_json::to_string_pretty(result).unwrap_or_else(|_| result.to_string())
    );
    0
}

#[tokio::main]
async fn main() {
    #[allow(deprecated)]
    let _ = rustls::crypto::ring::default_provider().install_default();

    let cli = Cli::parse();

    if cli.mcp {
        let exit = if let Some(db_dir) = cli.db {
            run_offline_mcp_stdio(db_dir).await
        } else {
            let vault: Arc<dyn SecretVault> = Arc::new(WindowsCredentialVault::new());
            poolb_mcp::stdio::run_stdio_bridge(cli.port, vault).await
        };
        if let Err(e) = exit {
            eprintln!("poolb --mcp error: {e}");
            std::process::exit(1);
        }
        return;
    }

    let Some(command) = cli.command else {
        eprintln!("no subcommand provided; run `poolb --help`");
        std::process::exit(2);
    };

    let request = build_request(&command);
    let response = if let Some(db_dir) = cli.db {
        run_offline(db_dir, request).await
    } else {
        match send_over_pipe(&request).await {
            Ok(v) => Ok(v),
            Err(pipe_err) => match send_over_http(cli.port, &request).await {
                Ok(v) => Ok(v),
                Err(http_err) => Err(PoolbError::Network(format!(
                    "could not reach running Poolb Mail (pipe: {pipe_err}; loopback HTTP: {http_err}). Start Poolb Mail or pass --db <dir>."
                ))),
            },
        }
    };

    match response {
        Ok(val) => std::process::exit(print_response(&val, cli.json)),
        Err(e) => {
            if cli.json {
                println!("{}", json!({ "error": e.to_string() }));
            } else {
                eprintln!("error: {e}");
            }
            std::process::exit(1);
        }
    }
}

async fn run_offline_mcp_stdio(db_dir: PathBuf) -> PoolbResult<()> {
    let db = Arc::new(PoolbDb::open(&db_dir)?);
    let vault: Arc<dyn SecretVault> = Arc::new(InMemorySecretVault::new());
    let bus: Arc<dyn EventBus> = Arc::new(InMemoryEventBus::new());
    let ai = Arc::new(AiEngine::new(AiEngineDeps {
        mail_store: db.clone(),
        account_store: db.clone(),
        calendar_store: db.clone(),
        memory_store: db.clone(),
        settings_store: db.clone(),
        secrets: vault.clone(),
        event_bus: bus.clone(),
        translation_models_dir: Some(db_dir.join("translation-models")),
    })?);
    let mcp = McpServer::new(McpServerDeps {
        mail_store: db.clone(),
        account_store: db.clone(),
        calendar_store: db.clone(),
        contact_store: db.clone(),
        note_bookmark_store: db.clone(),
        memory_store: db.clone(),
        settings_store: db.clone(),
        audit_store: db.clone(),
        secrets: vault,
        event_bus: bus,
        ai_engine: Some(ai),
        confirmation_handler: None,
    });
    let res = mcp.run_stdio().await;
    db.shutdown();
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_core_subcommands_and_flags() {
        let cli = Cli::try_parse_from(["poolb", "--json", "inbox", "--unread", "--limit", "10"])
            .expect("parse inbox");
        assert!(cli.json);
        assert!(matches!(
            cli.command,
            Some(Command::Inbox {
                unread: true,
                limit: 10,
                ..
            })
        ));

        let mcp = Cli::try_parse_from(["poolb", "--mcp", "--port", "47801"]).expect("parse mcp");
        assert!(mcp.mcp);
        assert_eq!(mcp.port, 47801);

        let status = Cli::try_parse_from(["poolb", "status"]).expect("parse status");
        assert!(matches!(status.command, Some(Command::Status)));
    }
}
