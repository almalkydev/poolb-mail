//! Ask AI Tool Definitions, Executors (11 Mail + 5 Calendar tools), Natural-Language
//! Inbox Search parser, and Human-in-the-Loop `ApprovalHub` (pause/resume via `oneshot`).

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveDate, TimeZone, Utc};
use dashmap::DashMap;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;

use poolb_core::ipc::AiApprovalDecisionRequest;
use poolb_core::{
    AccountId, AccountStore, AiApprovalKind, AiApprovalRequest,
    AiApprovalStatus, AiChatScope, AppEvent, ApprovalId, Attendee, CalendarEvent,
    CalendarEventLook, CalendarSource, CalendarStore, ChatMessageId, ChatSessionId, Draft,
    DraftAttachment, EmailAddress, EventBus, Folder, MailCategory, MailSearchQuery, MailStore,
    MailboxRole, Message, MessageFlagUpdate, MessageId, OutboxEntry, OutboxStatus, PoolbError,
    PoolbResult, RsvpStatus, SettingsStore, SnoozedMessage, ThreadListQuery, TimestampMs,
    UndoToastKind, new_id, now_ms,
};

use crate::memory::strip_quoted_reply;
use crate::providers::LlmToolDefinition;
use crate::shield::{
    TRASH_FORBIDDEN_ERROR, extract_readable_body, is_message_otp_shielded,
    is_message_visible_to_ai, is_sign_in_or_otp_email, is_trash_folder, is_trash_mailbox_name,
    truncate_chars, wrap_untrusted_payload,
};

/// Maximum message IDs allowed in a single `propose_action` batch.
pub const MAX_PROPOSE_ACTION_IDS: usize = 200;
/// Maximum characters returned by `read_email`.
pub const MAX_READ_EMAIL_CHARS: usize = 30_000;
/// Maximum characters per message returned by `read_thread`.
pub const MAX_READ_THREAD_MSG_CHARS: usize = 8_000;
/// Maximum messages returned by `read_thread`.
pub const MAX_READ_THREAD_MSGS: usize = 25;

/// All 14 supported `propose_action` action names.
pub const SUPPORTED_PROPOSE_ACTIONS: [&str; 14] = [
    "archive",
    "trash",
    "junk",
    "not_junk",
    "mark_read",
    "mark_unread",
    "flag",
    "unflag",
    "move",
    "snooze",
    "unsnooze",
    "add_label",
    "remove_label",
    "follow_up_done",
];

struct PendingApproval {
    request: AiApprovalRequest,
    tx: oneshot::Sender<AiApprovalDecisionRequest>,
}

/// Thread-safe Human-in-the-Loop approval coordinator using `tokio::sync::oneshot`.
#[derive(Default)]
pub struct ApprovalHub {
    pending: DashMap<ApprovalId, PendingApproval>,
}

impl ApprovalHub {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Emits `AppEvent::AiApprovalRequested` and suspends until the user approves, rejects,
    /// answers, or cancels the chat turn.
    pub async fn request_approval(
        &self,
        request: AiApprovalRequest,
        event_bus: &Arc<dyn EventBus>,
        cancel: &CancellationToken,
    ) -> PoolbResult<AiApprovalDecisionRequest> {
        let approval_id = request.id.clone();
        let (tx, rx) = oneshot::channel();
        self.pending.insert(
            approval_id.clone(),
            PendingApproval {
                request: request.clone(),
                tx,
            },
        );
        event_bus.emit(AppEvent::AiApprovalRequested {
            request: Box::new(request),
        });

        let result = tokio::select! {
            _ = cancel.cancelled() => {
                self.pending.remove(&approval_id);
                Err(PoolbError::Cancelled)
            }
            res = rx => {
                match res {
                    Ok(decision) => Ok(decision),
                    Err(_) => Err(PoolbError::Cancelled),
                }
            }
        };
        result
    }

    /// Resolves a pending approval request from the UI / IPC handler, waking the blocked tool call.
    pub fn resolve(&self, decision: AiApprovalDecisionRequest) -> PoolbResult<()> {
        let Some((_, pending)) = self.pending.remove(&decision.approval_id) else {
            return Err(PoolbError::NotFound(format!(
                "approval request {} not found or already resolved",
                decision.approval_id
            )));
        };
        let _ = pending.tx.send(decision);
        Ok(())
    }

    /// Lists all currently pending human-in-the-loop approval requests.
    #[must_use]
    pub fn list_pending(&self) -> Vec<AiApprovalRequest> {
        self.pending
            .iter()
            .map(|entry| entry.value().request.clone())
            .collect()
    }
}

/// Execution context for a single Ask AI tool invocation.
#[derive(Clone)]
pub struct ToolExecutionContext {
    pub session_id: ChatSessionId,
    pub message_id: ChatMessageId,
    pub allowed_accounts: Option<Vec<AccountId>>,
    pub question_attachments: Vec<DraftAttachment>,
}

/// Executes all 11 Mail Chat tools + 5 Calendar AI tools against `poolb-core` trait ports.
pub struct AiToolbox {
    mail_store: Arc<dyn MailStore>,
    account_store: Arc<dyn AccountStore>,
    calendar_store: Arc<dyn CalendarStore>,
    settings_store: Arc<dyn SettingsStore>,
    event_bus: Arc<dyn EventBus>,
    approvals: Arc<ApprovalHub>,
}

impl AiToolbox {
    #[must_use]
    pub fn new(
        mail_store: Arc<dyn MailStore>,
        account_store: Arc<dyn AccountStore>,
        calendar_store: Arc<dyn CalendarStore>,
        settings_store: Arc<dyn SettingsStore>,
        event_bus: Arc<dyn EventBus>,
        approvals: Arc<ApprovalHub>,
    ) -> Self {
        Self {
            mail_store,
            account_store,
            calendar_store,
            settings_store,
            event_bus,
            approvals,
        }
    }

    /// Resolves an `AiChatScope` into an optional allowlist of `AccountId`s.
    pub async fn resolve_scope_accounts(
        &self,
        scope: &AiChatScope,
    ) -> PoolbResult<Option<Vec<AccountId>>> {
        match scope {
            AiChatScope::AllAccounts => Ok(None),
            AiChatScope::Account { account_id } => Ok(Some(vec![account_id.clone()])),
            AiChatScope::Workspace { workspace_id } => {
                let workspaces = self.account_store.list_workspaces().await?;
                if let Some(ws) = workspaces.into_iter().find(|w| &w.id == workspace_id) {
                    Ok(Some(ws.account_ids))
                } else {
                    Ok(Some(Vec::new()))
                }
            }
            AiChatScope::OpenMessage { message_id } => {
                if let Some(msg) = self.mail_store.get_message(message_id).await? {
                    Ok(Some(vec![msg.account_id]))
                } else {
                    Ok(None)
                }
            }
        }
    }

    /// Dispatches a tool call by name and returns `(json_output, optional_resolved_approval)`.
    pub async fn execute(
        &self,
        tool_call_id: &str,
        name: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        match name {
            // 11 Mail Chat Tools
            "list_accounts" => Ok((self.tool_list_accounts(ctx).await?, None)),
            "list_emails" => Ok((self.tool_list_emails(args, ctx).await?, None)),
            "search_emails" => Ok((self.tool_search_emails(args, ctx).await?, None)),
            "list_folders" => Ok((self.tool_list_folders(args, ctx).await?, None)),
            "list_labels" => Ok((self.tool_list_labels().await?, None)),
            "read_email" => Ok((self.tool_read_email(args, ctx).await?, None)),
            "read_thread" => Ok((self.tool_read_thread(args, ctx).await?, None)),
            "draft_email" => self.tool_draft_email(tool_call_id, args, ctx, cancel).await,
            "send_email" => self.tool_send_email(tool_call_id, args, ctx, cancel).await,
            "propose_action" => {
                self.tool_propose_action(tool_call_id, args, ctx, cancel)
                    .await
            }
            "ask_question" => {
                self.tool_ask_question(tool_call_id, args, ctx, cancel)
                    .await
            }
            // 5 Calendar AI Tools
            "list_events" => Ok((self.tool_list_events(args, ctx).await?, None)),
            "create_event" => self.tool_create_event(tool_call_id, args, ctx, cancel).await,
            "change_event" => self.tool_change_event(tool_call_id, args, ctx, cancel).await,
            "delete_event" => self.tool_delete_event(tool_call_id, args, ctx, cancel).await,
            "respond_to_invite" => {
                self.tool_respond_to_invite(tool_call_id, args, ctx, cancel)
                    .await
            }
            other => Err(PoolbError::InvalidInput(format!("Unknown AI tool: {other}"))),
        }
    }

    async fn tool_list_accounts(&self, ctx: &ToolExecutionContext) -> PoolbResult<String> {
        let accounts = self.account_store.list_accounts().await?;
        let filtered: Vec<Value> = accounts
            .into_iter()
            .filter(|a| {
                ctx.allowed_accounts
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&a.id))
            })
            .map(|a| {
                json!({
                    "id": a.id,
                    "email": a.email,
                    "name": a.display_name,
                    "account_name": a.account_name,
                    "provider": a.provider,
                    "selected": true,
                    "unread_in_inbox": a.unread_count,
                })
            })
            .collect();
        Ok(json!({ "accounts": filtered }).to_string())
    }

    async fn tool_list_emails(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let mailbox = args
            .get("mailbox")
            .and_then(Value::as_str)
            .unwrap_or("inbox");
        if is_trash_mailbox_name(mailbox) {
            return Err(PoolbError::PermissionDenied(
                TRASH_FORBIDDEN_ERROR.to_string(),
            ));
        }

        let role = parse_mailbox_role(mailbox);
        let unread_only = args
            .get("unread_only")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32;

        let categories = args
            .get("category")
            .and_then(Value::as_str)
            .map(parse_category_csv)
            .filter(|v| !v.is_empty());

        let account_filter = self
            .resolve_account_filter(args.get("account").and_then(Value::as_str), ctx)
            .await?;

        let query = ThreadListQuery {
            account_ids: account_filter,
            mailbox_role: role,
            categories,
            unread_only,
            starred_only: mailbox.eq_ignore_ascii_case("flagged")
                || mailbox.eq_ignore_ascii_case("starred"),
            limit: limit.saturating_mul(2).min(100),
            ..ThreadListQuery::default()
        };

        let page = self.mail_store.list_threads(&query).await?;
        let mut items = Vec::new();
        let mut seen = HashSet::new();

        for thread in page.items {
            if items.len() >= limit as usize {
                break;
            }
            if is_sign_in_or_otp_email(&thread.subject, &thread.snippet) {
                continue;
            }
            if !seen.insert(thread.id.clone()) {
                continue;
            }
            items.push(json!({
                "id": thread.id,
                "account": thread.account_id,
                "mailbox": mailbox,
                "from": thread.last_sender.display(),
                "to": thread.participants.iter().map(EmailAddress::display).collect::<Vec<_>>(),
                "subject": thread.subject,
                "date": format_iso_ms(thread.last_message_at),
                "unread": !thread.is_read,
                "flagged": thread.is_starred,
                "has_attachments": thread.has_attachments,
                "category": category_label(thread.category),
                "labels": thread.label_keys,
                "preview": truncate_chars(&thread.snippet, 240),
                "snoozed_until": thread.snooze_until.map(format_iso_ms),
            }));
        }

        Ok(wrap_untrusted_payload(json!({
            "count": items.len(),
            "emails": items,
        }))
        .to_string())
    }

    async fn tool_search_emails(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let raw_query = args
            .get("query")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .ok_or_else(|| PoolbError::InvalidInput("search_emails requires `query`".to_string()))?;

        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(20)
            .clamp(1, 50) as u32;

        let parsed = parse_natural_inbox_search(raw_query, now_ms());
        let search = MailSearchQuery {
            raw_query: parsed.cleaned_terms.clone(),
            account_ids: ctx.allowed_accounts.clone(),
            include_trash: false,
            include_junk: false,
            unread_only: parsed.unread_only,
            after_ts: parsed.after_ts,
            limit: limit.saturating_mul(2).min(100),
            ..MailSearchQuery::default()
        };

        let page = self.mail_store.search_messages(&search).await?;
        let mut scored: Vec<(f32, Value)> = Vec::new();
        let now = now_ms();

        for thread in page.items {
            if thread.is_draft || is_sign_in_or_otp_email(&thread.subject, &thread.snippet) {
                continue;
            }
            if parsed.excluded_categories.contains(&thread.category) {
                continue;
            }
            let score = score_search_thread(&thread, &parsed.keywords, now);
            scored.push((
                score,
                json!({
                    "id": thread.id,
                    "account": thread.account_id,
                    "from": thread.last_sender.display(),
                    "subject": thread.subject,
                    "date": format_iso_ms(thread.last_message_at),
                    "unread": !thread.is_read,
                    "flagged": thread.is_starred,
                    "has_attachments": thread.has_attachments,
                    "category": category_label(thread.category),
                    "labels": thread.label_keys,
                    "preview": truncate_chars(&thread.snippet, 240),
                }),
            ));
        }

        if parsed.sort_newest {
            // Keep store newest-first order
        } else {
            scored.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        }
        let emails: Vec<Value> = scored
            .into_iter()
            .take(limit as usize)
            .map(|(_, v)| v)
            .collect();

        Ok(wrap_untrusted_payload(json!({
            "query": raw_query,
            "count": emails.len(),
            "emails": emails,
        }))
        .to_string())
    }

    async fn tool_list_folders(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let acct_filter = self
            .resolve_account_filter(args.get("account").and_then(Value::as_str), ctx)
            .await?;
        let folders = self.mail_store.list_folders(None).await?;
        let items: Vec<Value> = folders
            .into_iter()
            .filter(|f| !is_trash_folder(f.role, &f.name, &f.path))
            .filter(|f| {
                acct_filter
                    .as_ref()
                    .is_none_or(|ids| ids.contains(&f.account_id))
            })
            .map(|f| {
                json!({
                    "id": f.id,
                    "account_id": f.account_id,
                    "name": f.name,
                    "path": f.path,
                    "kind": f.role,
                    "unread_count": f.unread_count,
                })
            })
            .collect();
        Ok(json!({ "folders": items }).to_string())
    }

    async fn tool_list_labels(&self) -> PoolbResult<String> {
        let labels = self.mail_store.list_labels().await?;
        let items: Vec<Value> = labels
            .into_iter()
            .map(|l| json!({ "key": l.key, "name": l.name }))
            .collect();
        Ok(json!({ "labels": items }).to_string())
    }

    async fn tool_read_email(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("read_email requires `id`".to_string()))?;

        let msg = self.resolve_visible_message(id, ctx).await?;
        let body = extract_readable_body(&msg, MAX_READ_EMAIL_CHARS);
        let attachments: Vec<&str> = msg
            .attachments
            .iter()
            .filter(|a| !a.is_inline)
            .map(|a| a.filename.as_str())
            .collect();

        Ok(wrap_untrusted_payload(json!({
            "id": msg.id,
            "thread_id": msg.thread_id,
            "account_id": msg.account_id,
            "from": msg.from.display(),
            "to": msg.to.iter().map(EmailAddress::display).collect::<Vec<_>>(),
            "cc": msg.cc.iter().map(EmailAddress::display).collect::<Vec<_>>(),
            "subject": msg.subject,
            "date": format_iso_ms(msg.date),
            "unread": !msg.is_read,
            "flagged": msg.is_starred,
            "labels": msg.label_keys,
            "attachments": attachments,
            "body": body,
        }))
        .to_string())
    }

    async fn tool_read_thread(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let id = args
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("read_thread requires `id`".to_string()))?;

        // Accept either a thread_id or a message_id
        let thread_id = if let Some(msg) = self.mail_store.get_message(&id.to_string()).await? {
            msg.thread_id
        } else {
            id.to_string()
        };

        let folder_roles = self.folder_role_map().await?;
        let mut msgs = self.mail_store.get_thread_messages(&thread_id).await?;
        msgs.sort_by_key(|m| m.date);

        let mut visible: Vec<Message> = msgs
            .into_iter()
            .filter(|m| {
                is_message_visible_to_ai(
                    m,
                    folder_roles.get(&m.folder_id).copied(),
                    ctx.allowed_accounts.as_deref(),
                )
            })
            .collect();

        if visible.is_empty() {
            return Err(PoolbError::NotFound(format!(
                "No visible messages found for thread {id}"
            )));
        }

        if visible.len() > MAX_READ_THREAD_MSGS {
            let drain_count = visible.len() - MAX_READ_THREAD_MSGS;
            visible.drain(..drain_count);
        }

        let items: Vec<Value> = visible
            .into_iter()
            .map(|m| {
                let raw = extract_readable_body(&m, MAX_READ_THREAD_MSG_CHARS * 2);
                let own = strip_quoted_reply(&raw);
                let text = truncate_chars(if own.is_empty() { &raw } else { &own }, MAX_READ_THREAD_MSG_CHARS);
                json!({
                    "id": m.id,
                    "from": m.from.display(),
                    "to": m.to.iter().map(EmailAddress::display).collect::<Vec<_>>(),
                    "subject": m.subject,
                    "date": format_iso_ms(m.date),
                    "body": text,
                })
            })
            .collect();

        Ok(wrap_untrusted_payload(json!({
            "thread_id": thread_id,
            "count": items.len(),
            "messages": items,
        }))
        .to_string())
    }

    async fn tool_draft_email(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let raw_body = args
            .get("body")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("draft_email requires `body`".to_string()))?;
        let body = normalize_ai_email_body(raw_body);
        let to = parse_address_list(args.get("to"));
        let cc = parse_address_list(args.get("cc"));
        let subject = args
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let reply_to_id = args
            .get("reply_to_id")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let from_account_id = self
            .resolve_default_account_id(args.get("from").and_then(Value::as_str), ctx)
            .await?;

        let attachment_names: Vec<String> = ctx
            .question_attachments
            .iter()
            .map(|a| a.filename.clone())
            .collect();

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::DraftEmail {
                to: to.clone(),
                cc: cc.clone(),
                subject: subject.clone(),
                body: body.clone(),
                from_account_id: from_account_id.clone(),
                reply_to_message_id: reply_to_id.clone(),
                attachments: attachment_names,
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if decision.approved {
            approval.status = AiApprovalStatus::Approved;
            approval.user_response = decision.user_response.clone();
            let draft_id = new_id();
            let now = now_ms();
            let draft = Draft {
                id: draft_id.clone(),
                account_id: from_account_id,
                alias_id: None,
                from: None,
                to,
                cc,
                bcc: Vec::new(),
                subject,
                html_body: plain_body_to_html(&body),
                plain_body: body,
                quote_html: None,
                quote_text: None,
                in_reply_to: None,
                references: Vec::new(),
                reply_to_message_id: reply_to_id,
                reply_mode: None,
                attachments: ctx.question_attachments.clone(),
                signature_id: None,
                remote_uid: None,
                created_at: now,
                updated_at: now,
            };
            self.mail_store.upsert_draft(&draft).await?;
            Ok((
                json!({
                    "status": "draft_saved",
                    "draft_id": draft_id,
                    "open_in_compose": decision.open_in_compose,
                })
                .to_string(),
                Some(approval),
            ))
        } else {
            approval.status = AiApprovalStatus::Rejected;
            approval.user_response = decision.user_response;
            Ok((
                json!({ "status": "cancelled", "message": "User dismissed the draft." }).to_string(),
                Some(approval),
            ))
        }
    }

    async fn tool_send_email(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let raw_body = args
            .get("body")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("send_email requires `body`".to_string()))?;
        let body = normalize_ai_email_body(raw_body);
        let to = parse_address_list(args.get("to"));
        if to.is_empty() {
            return Err(PoolbError::InvalidInput(
                "send_email requires at least one valid `to` email address".to_string(),
            ));
        }
        let cc = parse_address_list(args.get("cc"));
        let bcc = parse_address_list(args.get("bcc"));
        let subject = args
            .get("subject")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let reply_to_id = args
            .get("reply_to_id")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let send_at = args
            .get("send_at")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms);
        let from_account_id = self
            .resolve_default_account_id(args.get("from").and_then(Value::as_str), ctx)
            .await?;

        let attachment_names: Vec<String> = ctx
            .question_attachments
            .iter()
            .map(|a| a.filename.clone())
            .collect();

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::SendEmail {
                to: to.clone(),
                cc: cc.clone(),
                bcc: bcc.clone(),
                subject: subject.clone(),
                body: body.clone(),
                from_account_id: from_account_id.clone(),
                reply_to_message_id: reply_to_id.clone(),
                send_at,
                attachments: attachment_names,
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            approval.user_response = decision.user_response;
            return Ok((
                json!({ "status": "cancelled", "sent": false, "message": "User cancelled sending the email." })
                    .to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        approval.user_response = decision.user_response;

        let settings = self.settings_store.load_settings().await?;
        let now = now_ms();
        let undo_ms = i64::from(settings.composing.undo_send_secs) * 1000;
        let (status, effective_send_at, undo_until) = if let Some(sched) = send_at {
            if sched > now {
                (OutboxStatus::Scheduled, sched, None)
            } else {
                (OutboxStatus::PendingUndo, now, None)
            }
        } else if undo_ms > 0 {
            (OutboxStatus::PendingUndo, now + undo_ms, Some(now + undo_ms))
        } else {
            // Immediate dispatch: outbox worker polls PendingUndo entries with send_at <= now.
            (OutboxStatus::PendingUndo, now, None)
        };

        let entry = OutboxEntry {
            id: new_id(),
            account_id: from_account_id,
            alias_id: None,
            draft_id: None,
            status,
            undo_until,
            scheduled_at: send_at,
            send_at: effective_send_at,
            attempts: 0,
            last_attempt_at: None,
            failure_reason: None,
            reopens_compose: false,
            to,
            cc,
            bcc,
            subject,
            html_body: plain_body_to_html(&body),
            plain_body: body,
            in_reply_to: None,
            references: Vec::new(),
            answering_message_id: reply_to_id,
            attachments: ctx.question_attachments.clone(),
            created_at: now,
            updated_at: now,
        };
        let outbox_id = entry.id.clone();
        self.mail_store.upsert_outbox_entry(&entry).await?;
        self.event_bus.emit(AppEvent::OutboxUpdated {
            entry: Box::new(entry),
        });

        Ok((
            json!({
                "status": if send_at.is_some() { "scheduled" } else { "queued_to_send" },
                "sent": true,
                "outbox_id": outbox_id,
            })
            .to_string(),
            Some(approval),
        ))
    }

    async fn tool_propose_action(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let action = args
            .get("action")
            .and_then(Value::as_str)
            .map(str::trim)
            .unwrap_or("")
            .to_ascii_lowercase();
        if !SUPPORTED_PROPOSE_ACTIONS.contains(&action.as_str()) {
            return Err(PoolbError::InvalidInput(format!(
                "Unsupported propose_action `{action}`. Supported: {}",
                SUPPORTED_PROPOSE_ACTIONS.join(", ")
            )));
        }

        let ids = parse_id_list(args.get("ids"));
        if ids.is_empty() {
            return Err(PoolbError::InvalidInput(
                "propose_action requires at least one message id in `ids`".to_string(),
            ));
        }
        if ids.len() > MAX_PROPOSE_ACTION_IDS {
            return Err(PoolbError::InvalidInput(format!(
                "propose_action supports at most {MAX_PROPOSE_ACTION_IDS} ids per call"
            )));
        }

        let folder = args
            .get("folder")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let label = args
            .get("label")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let until = args
            .get("until")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms);
        let reason = args
            .get("reason")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let mut subjects = Vec::with_capacity(ids.len());
        let mut resolved_ids = Vec::with_capacity(ids.len());
        for id in &ids {
            if let Ok(msg) = self.resolve_visible_message(id, ctx).await {
                resolved_ids.push(msg.id);
                subjects.push(msg.subject);
            }
        }
        if resolved_ids.is_empty() {
            return Err(PoolbError::NotFound(
                "None of the specified emails are accessible in the current scope.".to_string(),
            ));
        }

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::ProposeAction {
                action: action.clone(),
                message_ids: resolved_ids.clone(),
                message_subjects: subjects,
                folder: folder.clone(),
                label: label.clone(),
                until,
                reason,
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            approval.user_response = decision.user_response;
            return Ok((
                json!({
                    "status": "cancelled",
                    "action": action,
                    "affected": 0,
                    "message": "User cancelled the proposed action."
                })
                .to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        approval.user_response = decision.user_response;

        let affected = self
            .apply_mail_action(
                &action,
                &resolved_ids,
                folder.as_deref(),
                label.as_deref(),
                until,
            )
            .await?;

        Ok((
            json!({
                "status": "completed",
                "action": action,
                "affected": affected,
            })
            .to_string(),
            Some(approval),
        ))
    }

    async fn tool_ask_question(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let question = args
            .get("question")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|q| !q.is_empty())
            .ok_or_else(|| {
                PoolbError::InvalidInput("ask_question requires `question`".to_string())
            })?
            .to_string();

        let choices: Vec<String> = match args.get("choices") {
            Some(Value::Array(arr)) => arr
                .iter()
                .filter_map(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .take(4)
                .map(ToString::to_string)
                .collect(),
            Some(Value::String(s)) => s
                .split(['\n', '|'])
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .take(4)
                .map(ToString::to_string)
                .collect(),
            _ => Vec::new(),
        };

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::AskQuestion {
                question,
                choices,
                allow_freeform: true,
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if decision.approved {
            approval.status = AiApprovalStatus::Answered;
            approval.user_response = decision.user_response.clone();
            Ok((
                json!({
                    "answered": true,
                    "response": decision.user_response.unwrap_or_default(),
                })
                .to_string(),
                Some(approval),
            ))
        } else {
            approval.status = AiApprovalStatus::Rejected;
            Ok((
                json!({ "answered": false, "message": "User skipped the question." }).to_string(),
                Some(approval),
            ))
        }
    }

    // -----------------------------------------------------------------------
    // 5 Calendar AI Tools
    // -----------------------------------------------------------------------

    async fn tool_list_events(
        &self,
        args: &Value,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<String> {
        let now = now_ms();
        let from_ms = args
            .get("from")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
            .unwrap_or(now);
        let to_ms = args
            .get("to")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
            .unwrap_or(from_ms + 14 * 86_400_000);
        let limit = args
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(50)
            .clamp(1, 100) as usize;

        let events = self
            .calendar_store
            .list_events(from_ms, to_ms, None)
            .await?;
        let items: Vec<Value> = events
            .into_iter()
            .filter(|e| {
                ctx.allowed_accounts.as_ref().is_none_or(|allowed| {
                    e.account_id
                        .as_ref()
                        .is_none_or(|aid| allowed.contains(aid))
                })
            })
            .take(limit)
            .map(|e| {
                json!({
                    "event_id": e.id,
                    "title": e.title,
                    "start": format_iso_ms(e.start_at),
                    "end": format_iso_ms(e.end_at),
                    "all_day": e.all_day,
                    "calendar": e.calendar_id,
                    "account": e.account_id,
                    "attendees": e.attendees.iter().take(30).map(|a| json!({
                        "email": a.email,
                        "name": a.name,
                        "status": a.status,
                    })).collect::<Vec<_>>(),
                    "can_respond": e.my_rsvp.is_some(),
                    "can_change": e.can_edit,
                    "your_response": e.my_rsvp,
                    "location": e.location,
                    "organizer": e.organizer.as_ref().map(EmailAddress::display),
                    "meeting_url": e.meeting_url,
                    "repeats": e.recurrence.as_ref().map(|r| &r.raw_rrule),
                    "notes": e.description.as_deref().map(|d| truncate_chars(d, 1000)),
                    "email_id": e.linked_message_id,
                })
            })
            .collect();

        Ok(wrap_untrusted_payload(json!({
            "count": items.len(),
            "events": items,
        }))
        .to_string())
    }

    async fn tool_create_event(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let title = args
            .get("title")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("create_event requires `title`".to_string()))?
            .to_string();
        let start_at = args
            .get("start")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
            .ok_or_else(|| PoolbError::InvalidInput("create_event requires valid `start`".to_string()))?;
        let duration_min = args
            .get("duration_minutes")
            .and_then(Value::as_i64)
            .unwrap_or(60)
            .max(5);
        let end_at = args
            .get("end")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
            .unwrap_or(start_at + duration_min * 60_000);
        let all_day = args
            .get("all_day")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let location = args
            .get("location")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let notes = args
            .get("notes")
            .and_then(Value::as_str)
            .map(ToString::to_string);
        let call_link = args
            .get("call_link")
            .and_then(Value::as_str)
            .map(ToString::to_string);

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::CalendarMutation {
                operation: "create_event".to_string(),
                title: title.clone(),
                start_at: Some(start_at),
                end_at: Some(end_at),
                event_id: None,
                details: format!("Create event '{title}' at {}", format_iso_ms(start_at)),
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            return Ok((
                json!({ "status": "cancelled", "created": false }).to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        let calendars = self.calendar_store.list_calendars().await?;
        let calendar_id = args
            .get("calendar")
            .and_then(Value::as_str)
            .map(ToString::to_string)
            .or_else(|| {
                calendars
                    .iter()
                    .find(|c| c.is_primary)
                    .or_else(|| calendars.first())
                    .map(|c| c.id.clone())
            })
            .unwrap_or_else(|| "local".to_string());

        let attendees: Vec<Attendee> = parse_address_list(args.get("invitees"))
            .into_iter()
            .map(|a| Attendee {
                email: a.email,
                name: a.name,
                status: RsvpStatus::NeedsAction,
                is_organizer: false,
                is_optional: false,
                is_self: false,
            })
            .collect();

        let now = now_ms();
        let event = CalendarEvent {
            id: new_id(),
            calendar_id,
            account_id: ctx.allowed_accounts.as_ref().and_then(|v| v.first().cloned()),
            source: CalendarSource::Local,
            remote_id: None,
            remote_etag: None,
            ical_uid: Some(format!("{}@poolb.local", new_id())),
            title,
            description: notes,
            location,
            meeting_url: call_link,
            start_at,
            end_at,
            all_day,
            time_zone: None,
            recurrence: None,
            recurrence_master_id: None,
            attendees,
            organizer: None,
            my_rsvp: Some(RsvpStatus::Accepted),
            look: CalendarEventLook::Standard,
            is_cancelled: false,
            reminder_minutes: Some(15),
            linked_message_id: None,
            color_override: None,
            can_edit: true,
            created_at: now,
            updated_at: now,
        };
        let event_id = event.id.clone();
        self.calendar_store.upsert_event(&event).await?;
        Ok((
            json!({ "status": "created", "event_id": event_id }).to_string(),
            Some(approval),
        ))
    }

    async fn tool_change_event(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let event_id = args
            .get("event_id")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("change_event requires `event_id`".to_string()))?
            .to_string();
        let mut event = self
            .calendar_store
            .get_event(&event_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("event {event_id}")))?;

        if let Some(t) = args.get("title").and_then(Value::as_str) {
            event.title = t.to_string();
        }
        if let Some(s) = args
            .get("start")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
        {
            event.start_at = s;
        }
        if let Some(e) = args
            .get("end")
            .and_then(Value::as_str)
            .and_then(parse_iso_or_date_ms)
        {
            event.end_at = e;
        }
        if let Some(loc) = args.get("location").and_then(Value::as_str) {
            event.location = Some(loc.to_string());
        }
        if let Some(notes) = args.get("notes").and_then(Value::as_str) {
            event.description = Some(notes.to_string());
        }

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::CalendarMutation {
                operation: "change_event".to_string(),
                title: event.title.clone(),
                start_at: Some(event.start_at),
                end_at: Some(event.end_at),
                event_id: Some(event_id.clone()),
                details: format!("Update event '{}'", event.title),
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            return Ok((
                json!({ "status": "cancelled", "updated": false }).to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        event.updated_at = now_ms();
        self.calendar_store.upsert_event(&event).await?;
        Ok((
            json!({ "status": "updated", "event_id": event_id }).to_string(),
            Some(approval),
        ))
    }

    async fn tool_delete_event(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let event_id = args
            .get("event_id")
            .and_then(Value::as_str)
            .ok_or_else(|| PoolbError::InvalidInput("delete_event requires `event_id`".to_string()))?
            .to_string();
        let event = self
            .calendar_store
            .get_event(&event_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("event {event_id}")))?;

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::CalendarMutation {
                operation: "delete_event".to_string(),
                title: event.title.clone(),
                start_at: Some(event.start_at),
                end_at: Some(event.end_at),
                event_id: Some(event_id.clone()),
                details: format!("Delete event '{}'", event.title),
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            return Ok((
                json!({ "status": "cancelled", "deleted": false }).to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        self.calendar_store.delete_event(&event_id).await?;
        Ok((
            json!({ "status": "deleted", "event_id": event_id }).to_string(),
            Some(approval),
        ))
    }

    async fn tool_respond_to_invite(
        &self,
        tool_call_id: &str,
        args: &Value,
        ctx: &ToolExecutionContext,
        cancel: &CancellationToken,
    ) -> PoolbResult<(String, Option<AiApprovalRequest>)> {
        let event_id = args
            .get("event_id")
            .and_then(Value::as_str)
            .ok_or_else(|| {
                PoolbError::InvalidInput("respond_to_invite requires `event_id`".to_string())
            })?
            .to_string();
        let resp_str = args
            .get("response")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_ascii_lowercase();
        let rsvp = match resp_str.as_str() {
            "accept" | "accepted" => RsvpStatus::Accepted,
            "maybe" | "tentative" => RsvpStatus::Tentative,
            "decline" | "declined" => RsvpStatus::Declined,
            _ => {
                return Err(PoolbError::InvalidInput(
                    "respond_to_invite `response` must be accept, maybe, or decline".to_string(),
                ));
            }
        };

        let event = self
            .calendar_store
            .get_event(&event_id)
            .await?
            .ok_or_else(|| PoolbError::NotFound(format!("event {event_id}")))?;

        let mut approval = AiApprovalRequest {
            id: new_id(),
            session_id: ctx.session_id.clone(),
            message_id: ctx.message_id.clone(),
            tool_call_id: tool_call_id.to_string(),
            kind: AiApprovalKind::CalendarMutation {
                operation: "respond_to_invite".to_string(),
                title: event.title.clone(),
                start_at: Some(event.start_at),
                end_at: Some(event.end_at),
                event_id: Some(event_id.clone()),
                details: format!("RSVP '{resp_str}' to '{}'", event.title),
            },
            status: AiApprovalStatus::Pending,
            user_response: None,
            created_at: now_ms(),
        };

        let decision = self
            .approvals
            .request_approval(approval.clone(), &self.event_bus, cancel)
            .await?;

        if !decision.approved {
            approval.status = AiApprovalStatus::Rejected;
            return Ok((
                json!({ "status": "cancelled", "sent": false }).to_string(),
                Some(approval),
            ));
        }

        approval.status = AiApprovalStatus::Approved;
        self.calendar_store.update_rsvp(&event_id, rsvp).await?;
        Ok((
            json!({ "status": "responded", "event_id": event_id, "response": resp_str }).to_string(),
            Some(approval),
        ))
    }

    // -----------------------------------------------------------------------
    // Helpers
    // -----------------------------------------------------------------------

    async fn apply_mail_action(
        &self,
        action: &str,
        message_ids: &[MessageId],
        folder: Option<&str>,
        label: Option<&str>,
        until: Option<TimestampMs>,
    ) -> PoolbResult<usize> {
        let folders = self.mail_store.list_folders(None).await?;
        let count = message_ids.len();

        match action {
            "mark_read" => {
                self.mail_store
                    .update_message_flags(&MessageFlagUpdate {
                        message_ids: message_ids.to_vec(),
                        is_read: Some(true),
                        ..MessageFlagUpdate::default()
                    })
                    .await?;
            }
            "mark_unread" => {
                self.mail_store
                    .update_message_flags(&MessageFlagUpdate {
                        message_ids: message_ids.to_vec(),
                        is_read: Some(false),
                        ..MessageFlagUpdate::default()
                    })
                    .await?;
            }
            "flag" => {
                self.mail_store
                    .update_message_flags(&MessageFlagUpdate {
                        message_ids: message_ids.to_vec(),
                        is_starred: Some(true),
                        ..MessageFlagUpdate::default()
                    })
                    .await?;
            }
            "unflag" => {
                self.mail_store
                    .update_message_flags(&MessageFlagUpdate {
                        message_ids: message_ids.to_vec(),
                        is_starred: Some(false),
                        ..MessageFlagUpdate::default()
                    })
                    .await?;
            }
            "archive" => {
                self.move_to_role_folder(message_ids, &folders, MailboxRole::Archive)
                    .await?;
                self.emit_undo_toast(UndoToastKind::Archive, format!("Archived {count} email(s)"));
            }
            "trash" => {
                self.move_to_role_folder(message_ids, &folders, MailboxRole::Trash)
                    .await?;
                self.emit_undo_toast(
                    UndoToastKind::Delete,
                    format!("Moved {count} email(s) to Trash"),
                );
            }
            "junk" => {
                self.move_to_role_folder(message_ids, &folders, MailboxRole::Junk)
                    .await?;
                self.emit_undo_toast(UndoToastKind::Move, format!("Marked {count} email(s) as Junk"));
            }
            "not_junk" => {
                self.move_to_role_folder(message_ids, &folders, MailboxRole::Inbox)
                    .await?;
                self.emit_undo_toast(UndoToastKind::Move, format!("Moved {count} email(s) to Inbox"));
            }
            "move" => {
                let target_name = folder.ok_or_else(|| {
                    PoolbError::InvalidInput("`move` action requires `folder`".to_string())
                })?;
                let target = folders
                    .iter()
                    .find(|f| {
                        f.id == target_name
                            || f.name.eq_ignore_ascii_case(target_name)
                            || f.path.eq_ignore_ascii_case(target_name)
                    })
                    .ok_or_else(|| PoolbError::NotFound(format!("folder '{target_name}'")))?;
                self.mail_store
                    .move_messages_local(message_ids, &target.id)
                    .await?;
                self.emit_undo_toast(
                    UndoToastKind::Move,
                    format!("Moved {count} email(s) to {}", target.name),
                );
            }
            "add_label" => {
                let lbl = label.ok_or_else(|| {
                    PoolbError::InvalidInput("`add_label` requires `label`".to_string())
                })?;
                self.mail_store
                    .set_message_labels(message_ids, &[lbl.to_string()], &[])
                    .await?;
            }
            "remove_label" => {
                let lbl = label.ok_or_else(|| {
                    PoolbError::InvalidInput("`remove_label` requires `label`".to_string())
                })?;
                self.mail_store
                    .set_message_labels(message_ids, &[], &[lbl.to_string()])
                    .await?;
            }
            "snooze" => {
                let wake_at = until.ok_or_else(|| {
                    PoolbError::InvalidInput("`snooze` requires `until` timestamp".to_string())
                })?;
                for mid in message_ids {
                    if let Some(msg) = self.mail_store.get_message(mid).await? {
                        let item = SnoozedMessage {
                            id: new_id(),
                            account_id: msg.account_id,
                            message_id: msg.id.clone(),
                            rfc_message_id: msg.rfc_message_id.unwrap_or_else(|| msg.id.clone()),
                            until: wake_at,
                            snooze_folder: "Snoozed".to_string(),
                            return_folder: msg.folder_id,
                        };
                        self.mail_store.upsert_snoozed(&item).await?;
                    }
                }
                self.emit_undo_toast(UndoToastKind::Snooze, format!("Snoozed {count} email(s)"));
            }
            "unsnooze" => {
                let snoozed = self.mail_store.list_snoozed().await?;
                for item in snoozed {
                    if message_ids.contains(&item.message_id) {
                        self.mail_store.delete_snoozed(&item.id).await?;
                    }
                }
            }
            "follow_up_done" => {
                self.mail_store
                    .set_message_labels(message_ids, &[], &["followup".to_string()])
                    .await?;
            }
            other => {
                return Err(PoolbError::InvalidInput(format!(
                    "Unsupported mail action: {other}"
                )));
            }
        }

        Ok(count)
    }

    async fn move_to_role_folder(
        &self,
        message_ids: &[MessageId],
        folders: &[Folder],
        role: MailboxRole,
    ) -> PoolbResult<()> {
        let mut by_account: HashMap<AccountId, Vec<MessageId>> = HashMap::new();
        for mid in message_ids {
            if let Some(msg) = self.mail_store.get_message(mid).await? {
                by_account.entry(msg.account_id).or_default().push(msg.id);
            }
        }
        for (aid, ids) in by_account {
            if let Some(target) = folders
                .iter()
                .find(|f| f.account_id == aid && f.role == role)
            {
                self.mail_store.move_messages_local(&ids, &target.id).await?;
            }
        }
        Ok(())
    }

    fn emit_undo_toast(&self, kind: UndoToastKind, label: String) {
        self.event_bus.emit(AppEvent::UndoToast {
            id: new_id(),
            label,
            kind,
            expires_at: now_ms() + 5000,
        });
    }

    async fn folder_role_map(&self) -> PoolbResult<HashMap<String, MailboxRole>> {
        let folders = self.mail_store.list_folders(None).await?;
        Ok(folders.into_iter().map(|f| (f.id, f.role)).collect())
    }

    async fn resolve_visible_message(
        &self,
        id: &str,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<Message> {
        let msg = if let Some(m) = self.mail_store.get_message(&id.to_string()).await? {
            m
        } else {
            // Also allow resolving by thread_id -> latest message in thread
            let msgs = self.mail_store.get_thread_messages(&id.to_string()).await?;
            msgs.into_iter()
                .max_by_key(|m| m.date)
                .ok_or_else(|| PoolbError::NotFound(format!("email {id} not found")))?
        };

        let folder_roles = self.folder_role_map().await?;
        let role = folder_roles.get(&msg.folder_id).copied();
        if role == Some(MailboxRole::Trash) {
            return Err(PoolbError::PermissionDenied(
                TRASH_FORBIDDEN_ERROR.to_string(),
            ));
        }
        if is_message_otp_shielded(&msg) {
            return Err(PoolbError::PermissionDenied(
                "Sign-in and verification emails are shielded from AI.".to_string(),
            ));
        }
        if !is_message_visible_to_ai(&msg, role, ctx.allowed_accounts.as_deref()) {
            return Err(PoolbError::PermissionDenied(
                "Email is outside the active account scope.".to_string(),
            ));
        }
        Ok(msg)
    }

    async fn resolve_account_filter(
        &self,
        account_param: Option<&str>,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<Option<Vec<AccountId>>> {
        let Some(needle) = account_param.map(str::trim).filter(|s| !s.is_empty()) else {
            return Ok(ctx.allowed_accounts.clone());
        };
        let accounts = self.account_store.list_accounts().await?;
        let matched = accounts
            .into_iter()
            .find(|a| {
                a.id == needle
                    || a.email.eq_ignore_ascii_case(needle)
                    || a.account_name.eq_ignore_ascii_case(needle)
            })
            .ok_or_else(|| PoolbError::NotFound(format!("account '{needle}'")))?;

        if let Some(ref allowed) = ctx.allowed_accounts
            && !allowed.contains(&matched.id)
        {
            return Err(PoolbError::PermissionDenied(format!(
                "Account '{needle}' is outside the active chat scope."
            )));
        }
        Ok(Some(vec![matched.id]))
    }

    async fn resolve_default_account_id(
        &self,
        from_param: Option<&str>,
        ctx: &ToolExecutionContext,
    ) -> PoolbResult<AccountId> {
        if let Some(ids) = self.resolve_account_filter(from_param, ctx).await?
            && let Some(first) = ids.into_iter().next()
        {
            return Ok(first);
        }
        let accounts = self.account_store.list_accounts().await?;
        accounts
            .into_iter()
            .next()
            .map(|a| a.id)
            .ok_or_else(|| PoolbError::NotFound("no configured mail account".to_string()))
    }
}

// ---------------------------------------------------------------------------
// Natural-Language InboxSearch Parser (`spec-ai.md` Section 2.4)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct ParsedInboxSearch {
    pub cleaned_terms: String,
    pub keywords: Vec<String>,
    pub after_ts: Option<TimestampMs>,
    pub unread_only: bool,
    pub sort_newest: bool,
    pub excluded_categories: HashSet<MailCategory>,
}

/// Parses natural-language phrases (`today`, `this week`, `unread`, `no newsletters`, etc.).
#[must_use]
pub fn parse_natural_inbox_search(raw: &str, reference_now_ms: TimestampMs) -> ParsedInboxSearch {
    let lower = raw.to_ascii_lowercase();
    let mut out = ParsedInboxSearch::default();

    const DAY_MS: i64 = 86_400_000;
    if lower.contains("today") || lower.contains("did i miss") || lower.contains("what's new") {
        out.after_ts = Some(reference_now_ms - DAY_MS);
    } else if lower.contains("yesterday") {
        out.after_ts = Some(reference_now_ms - 2 * DAY_MS);
    } else if lower.contains("this week") {
        out.after_ts = Some(reference_now_ms - 7 * DAY_MS);
    } else if lower.contains("last week") || lower.contains("past week") {
        out.after_ts = Some(reference_now_ms - 14 * DAY_MS);
    } else if lower.contains("this month") {
        out.after_ts = Some(reference_now_ms - 31 * DAY_MS);
    } else if lower.contains("last month") {
        out.after_ts = Some(reference_now_ms - 62 * DAY_MS);
    }

    if lower.contains("unread") || lower.contains("haven't read") || lower.contains("havent read") {
        out.unread_only = true;
    }
    if lower.contains("latest") || lower.contains("newest") || lower.contains("recent") {
        out.sort_newest = true;
    }

    for (phrase, cat) in [
        ("no newsletters", MailCategory::Newsletters),
        ("without newsletters", MailCategory::Newsletters),
        ("no promotions", MailCategory::Promotions),
        ("without promotions", MailCategory::Promotions),
        ("no receipts", MailCategory::Receipts),
        ("no social", MailCategory::Social),
    ] {
        if lower.contains(phrase) {
            out.excluded_categories.insert(cat);
        }
    }

    let stop: &[&str] = &[
        "the", "and", "for", "from", "with", "about", "what", "which", "emails", "email", "mail",
        "messages", "message", "show", "find", "list", "get", "today", "yesterday", "week",
        "month", "unread", "latest", "newest", "recent", "this", "last", "past", "that", "have",
        "are", "any", "all",
    ];
    let keywords: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '@' && c != '.')
        .filter(|w| w.len() >= 2 && !stop.contains(w))
        .map(ToString::to_string)
        .collect();

    out.cleaned_terms = if keywords.is_empty() {
        raw.trim().to_string()
    } else {
        keywords.join(" ")
    };
    out.keywords = keywords;
    out
}

fn score_search_thread(
    thread: &poolb_core::Thread,
    keywords: &[String],
    reference_now_ms: TimestampMs,
) -> f32 {
    let subj = thread.subject.to_ascii_lowercase();
    let from = thread.last_sender.display().to_ascii_lowercase();
    let snip = thread.snippet.to_ascii_lowercase();

    let mut score = 0.0f32;
    for kw in keywords {
        if subj.contains(kw) {
            score += 3.0;
        }
        if from.contains(kw) {
            score += 3.0;
        }
        if snip.contains(kw) {
            score += 1.0;
        }
    }
    let days = ((reference_now_ms - thread.last_message_at).max(0) as f32) / 86_400_000.0;
    score + (2.0 - days / 30.0).max(0.0)
}

// ---------------------------------------------------------------------------
// Tool JSON Schema Definitions (11 Mail + 5 Calendar)
// ---------------------------------------------------------------------------

/// Returns JSON Schema definitions for all 11 Mail Chat tools.
#[must_use]
pub fn mail_chat_tool_definitions() -> Vec<LlmToolDefinition> {
    vec![
        LlmToolDefinition {
            name: "list_accounts".into(),
            description: "List the user's scoped mail accounts with unread counts.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        LlmToolDefinition {
            name: "list_emails".into(),
            description: "List emails in a mailbox (inbox, sent, drafts, archive, flagged, snoozed, all). Trash is never accessible.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "mailbox": { "type": "string", "enum": ["inbox", "sent", "drafts", "archive", "flagged", "snoozed", "all"] },
                    "unread_only": { "type": "boolean" },
                    "category": { "type": "string", "description": "Comma-separated: newsletters,promotions,receipts,social,updates,security" },
                    "account": { "type": "string" },
                    "limit": { "type": "integer", "description": "Max emails to return (1-50)" }
                }
            }),
        },
        LlmToolDefinition {
            name: "search_emails".into(),
            description: "Search emails by keywords, sender, subject, or natural-language time phrases.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "query": { "type": "string" },
                    "limit": { "type": "integer", "description": "Max emails to return (1-50)" }
                },
                "required": ["query"]
            }),
        },
        LlmToolDefinition {
            name: "list_folders".into(),
            description: "List non-Trash folders per account.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "account": { "type": "string" } }
            }),
        },
        LlmToolDefinition {
            name: "list_labels".into(),
            description: "List all Poolb Mail labels.".into(),
            parameters: json!({ "type": "object", "properties": {} }),
        },
        LlmToolDefinition {
            name: "read_email".into(),
            description: "Read the full readable body and attachment list of a single email by id.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
        },
        LlmToolDefinition {
            name: "read_thread".into(),
            description: "Read up to the last 25 messages of a conversation thread, oldest first.".into(),
            parameters: json!({
                "type": "object",
                "properties": { "id": { "type": "string" } },
                "required": ["id"]
            }),
        },
        LlmToolDefinition {
            name: "draft_email".into(),
            description: "Create an email or reply draft for the user to review and open in Compose (never sends).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" },
                    "subject": { "type": "string" },
                    "from": { "type": "string" },
                    "reply_to_id": { "type": "string" },
                    "reply_all": { "type": "boolean" }
                },
                "required": ["body"]
            }),
        },
        LlmToolDefinition {
            name: "send_email".into(),
            description: "Propose sending or scheduling an email; pauses for explicit user approval before sending.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "body": { "type": "string" },
                    "to": { "type": "string" },
                    "cc": { "type": "string" },
                    "bcc": { "type": "string" },
                    "subject": { "type": "string" },
                    "reply_to_id": { "type": "string" },
                    "reply_all": { "type": "boolean" },
                    "from": { "type": "string" },
                    "send_at": { "type": "string", "description": "Optional ISO-8601 timestamp or YYYY-MM-DD" }
                },
                "required": ["body", "to"]
            }),
        },
        LlmToolDefinition {
            name: "propose_action".into(),
            description: "Propose an organization action on up to 200 emails; pauses for user approval before executing.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "action": {
                        "type": "string",
                        "enum": [
                            "archive", "trash", "junk", "not_junk", "mark_read", "mark_unread",
                            "flag", "unflag", "move", "snooze", "unsnooze", "add_label",
                            "remove_label", "follow_up_done"
                        ]
                    },
                    "ids": { "type": "string", "description": "Comma or whitespace separated email IDs (max 200)" },
                    "folder": { "type": "string" },
                    "label": { "type": "string" },
                    "until": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["action", "ids"]
            }),
        },
        LlmToolDefinition {
            name: "ask_question".into(),
            description: "Ask the user one short clarifying question with 2 to 4 likely choices.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "question": { "type": "string" },
                    "choices": { "type": "string", "description": "2-4 options separated by newline or |" }
                },
                "required": ["question", "choices"]
            }),
        },
    ]
}

/// Returns JSON Schema definitions for all 5 Calendar AI tools.
#[must_use]
pub fn calendar_chat_tool_definitions() -> Vec<LlmToolDefinition> {
    vec![
        LlmToolDefinition {
            name: "list_events".into(),
            description: "List calendar events within a date range (default today to +14 days).".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "from": { "type": "string" },
                    "to": { "type": "string" },
                    "limit": { "type": "integer", "description": "Max events to return (1-100)" }
                }
            }),
        },
        LlmToolDefinition {
            name: "create_event".into(),
            description: "Propose creating a calendar event; requires user approval.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "start": { "type": "string" },
                    "end": { "type": "string" },
                    "duration_minutes": { "type": "integer" },
                    "all_day": { "type": "boolean" },
                    "location": { "type": "string" },
                    "notes": { "type": "string" },
                    "video_call": { "type": "boolean" },
                    "call_link": { "type": "string" },
                    "invitees": { "type": "string" },
                    "calendar": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["title", "start"]
            }),
        },
        LlmToolDefinition {
            name: "change_event".into(),
            description: "Propose updating an existing calendar event; requires user approval.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "event_id": { "type": "string" },
                    "title": { "type": "string" },
                    "start": { "type": "string" },
                    "end": { "type": "string" },
                    "location": { "type": "string" },
                    "notes": { "type": "string" },
                    "all_future": { "type": "boolean" }
                },
                "required": ["event_id"]
            }),
        },
        LlmToolDefinition {
            name: "delete_event".into(),
            description: "Propose deleting a calendar event; requires user approval.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "event_id": { "type": "string" },
                    "all_future": { "type": "boolean" },
                    "reason": { "type": "string" }
                },
                "required": ["event_id"]
            }),
        },
        LlmToolDefinition {
            name: "respond_to_invite".into(),
            description: "Propose responding (accept/maybe/decline) to a calendar invitation; requires user approval.".into(),
            parameters: json!({
                "type": "object",
                "properties": {
                    "event_id": { "type": "string" },
                    "response": { "type": "string", "enum": ["accept", "maybe", "decline"] },
                    "reason": { "type": "string" }
                },
                "required": ["event_id", "response"]
            }),
        },
    ]
}

fn parse_mailbox_role(name: &str) -> Option<MailboxRole> {
    match name.trim().to_ascii_lowercase().as_str() {
        "inbox" => Some(MailboxRole::Inbox),
        "sent" => Some(MailboxRole::Sent),
        "drafts" => Some(MailboxRole::Drafts),
        "archive" => Some(MailboxRole::Archive),
        "flagged" | "starred" => Some(MailboxRole::Flagged),
        "snoozed" => Some(MailboxRole::Snoozed),
        "spam" | "junk" => Some(MailboxRole::Junk),
        "all" => None,
        _ => Some(MailboxRole::Inbox),
    }
}

fn parse_category_csv(csv: &str) -> Vec<MailCategory> {
    csv.split(',')
        .filter_map(|s| match s.trim().to_ascii_lowercase().as_str() {
            "primary" | "personal" => Some(MailCategory::Primary),
            "updates" => Some(MailCategory::Updates),
            "promotions" => Some(MailCategory::Promotions),
            "social" => Some(MailCategory::Social),
            "newsletters" => Some(MailCategory::Newsletters),
            "receipts" => Some(MailCategory::Receipts),
            "security" => Some(MailCategory::Security),
            "waiting_for_reply" | "followup" => Some(MailCategory::WaitingForReply),
            _ => None,
        })
        .collect()
}

fn category_label(cat: MailCategory) -> &'static str {
    match cat {
        MailCategory::Primary => "personal",
        MailCategory::Updates => "updates",
        MailCategory::Promotions => "promotions",
        MailCategory::Social => "social",
        MailCategory::Newsletters => "newsletters",
        MailCategory::Receipts => "receipts",
        MailCategory::Security => "security",
        MailCategory::WaitingForReply => "waiting_for_reply",
    }
}

pub(crate) fn parse_address_list(val: Option<&Value>) -> Vec<EmailAddress> {
    let mut out = Vec::new();
    match val {
        Some(Value::String(s)) => {
            for part in s.split([',', ';']) {
                let t = part.trim();
                if t.contains('@') {
                    out.push(EmailAddress::new(t, None));
                }
            }
        }
        Some(Value::Array(arr)) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    let t = s.trim();
                    if t.contains('@') {
                        out.push(EmailAddress::new(t, None));
                    }
                }
            }
        }
        _ => {}
    }
    out
}

pub(crate) fn parse_id_list(val: Option<&Value>) -> Vec<String> {
    match val {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect(),
        Some(Value::String(s)) => s
            .split(|c: char| c == ',' || c.is_whitespace())
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(ToString::to_string)
            .collect(),
        _ => Vec::new(),
    }
}

pub(crate) fn parse_iso_or_date_ms(raw: &str) -> Option<TimestampMs> {
    let trimmed = raw.trim();
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return Some(dt.timestamp_millis());
    }
    if let Ok(date) = NaiveDate::parse_from_str(trimmed, "%Y-%m-%d") {
        let dt = date.and_hms_opt(9, 0, 0)?;
        return Some(Utc.from_utc_datetime(&dt).timestamp_millis());
    }
    if let Ok(ms) = trimmed.parse::<i64>() {
        return Some(ms);
    }
    None
}

pub(crate) fn format_iso_ms(ms: TimestampMs) -> String {
    DateTime::from_timestamp_millis(ms)
        .map(|dt| dt.to_rfc3339())
        .unwrap_or_else(|| ms.to_string())
}

/// Normalizes an AI-generated email body so double-escaped newline sequences
/// (e.g. literal `\n` or `\r\n` emitted inside JSON tool arguments) become real line breaks.
pub(crate) fn normalize_ai_email_body(raw: &str) -> String {
    let unified = raw
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace("\\r\\n", "\n")
        .replace("\\n", "\n")
        .replace("\\t", "    ");
    unified.trim().to_string()
}

/// Converts a plain-text email body into clean HTML paragraphs for multipart MIME / draft storage.
pub(crate) fn plain_body_to_html(plain: &str) -> String {
    if plain.trim().is_empty() {
        return String::new();
    }
    let escaped = plain
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");

    let mut paragraphs = Vec::new();
    let mut current: Vec<&str> = Vec::new();

    for line in escaped.split('\n') {
        if line.trim().is_empty() {
            if !current.is_empty() {
                paragraphs.push(format!("<p>{}</p>", current.join("<br/>")));
                current.clear();
            }
        } else {
            current.push(line);
        }
    }
    if !current.is_empty() {
        paragraphs.push(format!("<p>{}</p>", current.join("<br/>")));
    }

    paragraphs.join("\n")
}

#[cfg(test)]
mod body_formatting_tests {
    use super::*;

    #[test]
    fn normalizes_double_escaped_newlines_and_builds_html() {
        let raw = r"Hi Alex,\n\nI'm writing this test email.\nSecond line.\n\nBest regards,\nAhmed";
        let plain = normalize_ai_email_body(raw);
        assert!(!plain.contains(r"\n"));
        assert_eq!(
            plain,
            "Hi Alex,\n\nI'm writing this test email.\nSecond line.\n\nBest regards,\nAhmed"
        );

        let html = plain_body_to_html(&plain);
        assert_eq!(
            html,
            "<p>Hi Alex,</p>\n<p>I'm writing this test email.<br/>Second line.</p>\n<p>Best regards,<br/>Ahmed</p>"
        );
    }

    #[test]
    fn escapes_html_special_chars_in_plain_body_to_html() {
        let html = plain_body_to_html("Check A & B <script>");
        assert_eq!(html, "<p>Check A &amp; B &lt;script&gt;</p>");
    }
}
