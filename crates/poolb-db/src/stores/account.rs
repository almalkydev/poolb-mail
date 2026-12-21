//! `AccountStore` trait implementation and `paired_devices` persistence on `PoolbDb`.

use async_trait::async_trait;
use poolb_core::{
    AccountAlias, AccountId, AccountNotificationMode, AccountStore, AccountSyncState, AuthMode,
    MailAccount, MailProvider, PairedDevice, PoolbResult, SyncStatus, TlsMode, Workspace,
    WorkspaceId,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::PoolbDb;
use crate::codec::{db_to_enum, enum_to_db, map_sql_err};

fn load_account_aliases(conn: &Connection, account_id: &str) -> PoolbResult<Vec<AccountAlias>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, account_id, email, display_name, custom_smtp_host, custom_smtp_port,
                    custom_smtp_tls, custom_smtp_username, has_custom_smtp_password,
                    signature_id, is_wildcard_domain, from_fastmail_jmap
             FROM account_aliases
             WHERE account_id = ?1
             ORDER BY id ASC",
        )
        .map_err(map_sql_err)?;

    let rows = stmt
        .query_map(params![account_id], |row| {
            let tls_str: Option<String> = row.get(6)?;
            Ok(AccountAlias {
                id: row.get(0)?,
                account_id: row.get(1)?,
                email: row.get(2)?,
                display_name: row.get(3)?,
                custom_smtp_host: row.get(4)?,
                custom_smtp_port: row.get::<_, Option<i64>>(5)?.map(|p| p as u16),
                custom_smtp_tls: tls_str.map(|s| db_to_enum::<TlsMode>(&s)),
                custom_smtp_username: row.get(7)?,
                has_custom_smtp_password: row.get::<_, i64>(8)? != 0,
                signature_id: row.get(9)?,
                is_wildcard_domain: row.get::<_, i64>(10)? != 0,
                from_fastmail_jmap: row.get::<_, i64>(11)? != 0,
            })
        })
        .map_err(map_sql_err)?;

    let mut aliases = Vec::new();
    for item in rows {
        aliases.push(item.map_err(map_sql_err)?);
    }
    Ok(aliases)
}

fn load_account_workspace_ids(conn: &Connection, account_id: &str) -> PoolbResult<Vec<WorkspaceId>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT workspace_id FROM workspace_accounts
             WHERE account_id = ?1
             ORDER BY sort_order ASC, workspace_id ASC",
        )
        .map_err(map_sql_err)?;
    let rows = stmt
        .query_map(params![account_id], |row| row.get::<_, String>(0))
        .map_err(map_sql_err)?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item.map_err(map_sql_err)?);
    }
    Ok(out)
}

fn load_workspace_account_ids(conn: &Connection, workspace_id: &str) -> PoolbResult<Vec<AccountId>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT account_id FROM workspace_accounts
             WHERE workspace_id = ?1
             ORDER BY sort_order ASC, account_id ASC",
        )
        .map_err(map_sql_err)?;
    let rows = stmt
        .query_map(params![workspace_id], |row| row.get::<_, String>(0))
        .map_err(map_sql_err)?;
    let mut out = Vec::new();
    for item in rows {
        out.push(item.map_err(map_sql_err)?);
    }
    Ok(out)
}

fn row_to_account_base(row: &Row<'_>) -> rusqlite::Result<MailAccount> {
    let provider_str: String = row.get(1)?;
    let auth_mode_str: String = row.get(2)?;
    let imap_tls_str: String = row.get(9)?;
    let smtp_tls_str: String = row.get(12)?;
    let notif_str: String = row.get(24)?;
    let sync_status_str: String = row.get(26)?;

    Ok(MailAccount {
        id: row.get(0)?,
        provider: db_to_enum::<MailProvider>(&provider_str),
        auth_mode: db_to_enum::<AuthMode>(&auth_mode_str),
        email: row.get(3)?,
        display_name: row.get(4)?,
        account_name: row.get(5)?,
        username: row.get(6)?,
        imap_host: row.get(7)?,
        imap_port: row.get::<_, i64>(8)?.max(0) as u16,
        imap_tls: db_to_enum::<TlsMode>(&imap_tls_str),
        smtp_host: row.get(10)?,
        smtp_port: row.get::<_, i64>(11)?.max(0) as u16,
        smtp_tls: db_to_enum::<TlsMode>(&smtp_tls_str),
        use_graph: row.get::<_, i64>(13)? != 0,
        oauth_client_id_override: row.get(14)?,
        oauth_tenant_id_override: row.get(15)?,
        color_index: row.get::<_, i64>(16)?.clamp(0, 255) as u8,
        avatar_url: row.get(17)?,
        enabled: row.get::<_, i64>(18)? != 0,
        sort_order: row.get(19)?,
        workspace_ids: Vec::new(),
        signature_id: row.get(20)?,
        reply_signature_id: row.get(21)?,
        default_alias_id: row.get(22)?,
        aliases: Vec::new(),
        default_calendar_id: row.get(23)?,
        notification_mode: db_to_enum::<AccountNotificationMode>(&notif_str),
        unread_count: row.get::<_, i64>(25)?.max(0) as u32,
        sync_state: AccountSyncState {
            status: db_to_enum::<SyncStatus>(&sync_status_str),
            last_sync_at: row.get(27)?,
            last_error: row.get(28)?,
            messages_synced: row.get::<_, i64>(29)?.max(0) as u64,
            is_initial_sync: row.get::<_, i64>(30)? != 0,
            backoff_until: row.get(31)?,
        },
        created_at: row.get(32)?,
    })
}

const ACCOUNT_SELECT_COLS: &str = "\
    id, provider, auth_mode, email, display_name, account_name, username, \
    imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, use_graph, \
    oauth_client_id_override, oauth_tenant_id_override, color_index, avatar_url, \
    enabled, sort_order, signature_id, reply_signature_id, default_alias_id, \
    default_calendar_id, notification_mode, unread_count, sync_status, last_sync_at, \
    last_sync_error, messages_synced, is_initial_sync, backoff_until, created_at";

#[async_trait]
impl AccountStore for PoolbDb {
    async fn list_accounts(&self) -> PoolbResult<Vec<MailAccount>> {
        self.engine
            .read(|conn| {
                let sql = format!(
                    "SELECT {ACCOUNT_SELECT_COLS} FROM accounts ORDER BY sort_order ASC, created_at ASC"
                );
                let mut stmt = conn.prepare_cached(&sql).map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], row_to_account_base)
                    .map_err(map_sql_err)?;
                let mut accounts = Vec::new();
                for item in rows {
                    accounts.push(item.map_err(map_sql_err)?);
                }
                for acc in &mut accounts {
                    acc.aliases = load_account_aliases(conn, &acc.id)?;
                    acc.workspace_ids = load_account_workspace_ids(conn, &acc.id)?;
                }
                Ok(accounts)
            })
            .await
    }

    async fn get_account(&self, id: &AccountId) -> PoolbResult<Option<MailAccount>> {
        let id = id.clone();
        self.engine
            .read(move |conn| {
                let sql = format!("SELECT {ACCOUNT_SELECT_COLS} FROM accounts WHERE id = ?1");
                let mut stmt = conn.prepare_cached(&sql).map_err(map_sql_err)?;
                let mut account = stmt
                    .query_row(params![id], row_to_account_base)
                    .optional()
                    .map_err(map_sql_err)?;
                if let Some(ref mut acc) = account {
                    acc.aliases = load_account_aliases(conn, &acc.id)?;
                    acc.workspace_ids = load_account_workspace_ids(conn, &acc.id)?;
                }
                Ok(account)
            })
            .await
    }

    async fn upsert_account(&self, account: &MailAccount) -> PoolbResult<()> {
        let acc = account.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                let provider = enum_to_db(&acc.provider)?;
                let auth_mode = enum_to_db(&acc.auth_mode)?;
                let imap_tls = enum_to_db(&acc.imap_tls)?;
                let smtp_tls = enum_to_db(&acc.smtp_tls)?;
                let notif_mode = enum_to_db(&acc.notification_mode)?;
                let sync_status = enum_to_db(&acc.sync_state.status)?;

                tx.execute(
                    "INSERT INTO accounts (
                        id, provider, auth_mode, email, display_name, account_name, username,
                        imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls, use_graph,
                        oauth_client_id_override, oauth_tenant_id_override, color_index, avatar_url,
                        enabled, sort_order, signature_id, reply_signature_id, default_alias_id,
                        default_calendar_id, notification_mode, unread_count, sync_status,
                        last_sync_at, last_sync_error, messages_synced, is_initial_sync,
                        backoff_until, created_at
                    ) VALUES (
                        ?1, ?2, ?3, ?4, ?5, ?6, ?7,
                        ?8, ?9, ?10, ?11, ?12, ?13, ?14,
                        ?15, ?16, ?17, ?18,
                        ?19, ?20, ?21, ?22, ?23,
                        ?24, ?25, ?26, ?27,
                        ?28, ?29, ?30, ?31,
                        ?32, ?33
                    )
                    ON CONFLICT(id) DO UPDATE SET
                        provider = excluded.provider,
                        auth_mode = excluded.auth_mode,
                        email = excluded.email,
                        display_name = excluded.display_name,
                        account_name = excluded.account_name,
                        username = excluded.username,
                        imap_host = excluded.imap_host,
                        imap_port = excluded.imap_port,
                        imap_tls = excluded.imap_tls,
                        smtp_host = excluded.smtp_host,
                        smtp_port = excluded.smtp_port,
                        smtp_tls = excluded.smtp_tls,
                        use_graph = excluded.use_graph,
                        oauth_client_id_override = excluded.oauth_client_id_override,
                        oauth_tenant_id_override = excluded.oauth_tenant_id_override,
                        color_index = excluded.color_index,
                        avatar_url = excluded.avatar_url,
                        enabled = excluded.enabled,
                        sort_order = excluded.sort_order,
                        signature_id = excluded.signature_id,
                        reply_signature_id = excluded.reply_signature_id,
                        default_alias_id = excluded.default_alias_id,
                        default_calendar_id = excluded.default_calendar_id,
                        notification_mode = excluded.notification_mode,
                        unread_count = excluded.unread_count,
                        sync_status = excluded.sync_status,
                        last_sync_at = excluded.last_sync_at,
                        last_sync_error = excluded.last_sync_error,
                        messages_synced = excluded.messages_synced,
                        is_initial_sync = excluded.is_initial_sync,
                        backoff_until = excluded.backoff_until,
                        created_at = excluded.created_at",
                    params![
                        acc.id,
                        provider,
                        auth_mode,
                        acc.email,
                        acc.display_name,
                        acc.account_name,
                        acc.username,
                        acc.imap_host,
                        i64::from(acc.imap_port),
                        imap_tls,
                        acc.smtp_host,
                        i64::from(acc.smtp_port),
                        smtp_tls,
                        i64::from(acc.use_graph),
                        acc.oauth_client_id_override,
                        acc.oauth_tenant_id_override,
                        i64::from(acc.color_index),
                        acc.avatar_url,
                        i64::from(acc.enabled),
                        acc.sort_order,
                        acc.signature_id,
                        acc.reply_signature_id,
                        acc.default_alias_id,
                        acc.default_calendar_id,
                        notif_mode,
                        i64::from(acc.unread_count),
                        sync_status,
                        acc.sync_state.last_sync_at,
                        acc.sync_state.last_error,
                        acc.sync_state.messages_synced as i64,
                        i64::from(acc.sync_state.is_initial_sync),
                        acc.sync_state.backoff_until,
                        acc.created_at,
                    ],
                )
                .map_err(map_sql_err)?;

                // Replace account aliases
                tx.execute(
                    "DELETE FROM account_aliases WHERE account_id = ?1",
                    params![acc.id],
                )
                .map_err(map_sql_err)?;
                {
                    let mut alias_stmt = tx
                        .prepare_cached(
                            "INSERT INTO account_aliases (
                                id, account_id, email, display_name, custom_smtp_host,
                                custom_smtp_port, custom_smtp_tls, custom_smtp_username,
                                has_custom_smtp_password, signature_id, is_wildcard_domain,
                                from_fastmail_jmap
                             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                        )
                        .map_err(map_sql_err)?;
                    for alias in &acc.aliases {
                        let tls = alias
                            .custom_smtp_tls
                            .as_ref()
                            .map(enum_to_db)
                            .transpose()?;
                        alias_stmt
                            .execute(params![
                                alias.id,
                                acc.id,
                                alias.email,
                                alias.display_name,
                                alias.custom_smtp_host,
                                alias.custom_smtp_port.map(i64::from),
                                tls,
                                alias.custom_smtp_username,
                                i64::from(alias.has_custom_smtp_password),
                                alias.signature_id,
                                i64::from(alias.is_wildcard_domain),
                                i64::from(alias.from_fastmail_jmap),
                            ])
                            .map_err(map_sql_err)?;
                    }
                }

                // Sync workspace memberships if provided on the account
                tx.execute(
                    "DELETE FROM workspace_accounts WHERE account_id = ?1",
                    params![acc.id],
                )
                .map_err(map_sql_err)?;
                {
                    let mut ws_stmt = tx
                        .prepare_cached(
                            "INSERT OR IGNORE INTO workspace_accounts (workspace_id, account_id, sort_order)
                             VALUES (?1, ?2, ?3)",
                        )
                        .map_err(map_sql_err)?;
                    for (idx, ws_id) in acc.workspace_ids.iter().enumerate() {
                        ws_stmt
                            .execute(params![ws_id, acc.id, idx as i64])
                            .map_err(map_sql_err)?;
                    }
                }

                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_account(&self, id: &AccountId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                // Explicitly delete messages first so FTS5 AFTER DELETE triggers fire!
                tx.execute("DELETE FROM messages WHERE account_id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.execute("DELETE FROM threads WHERE account_id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.execute("DELETE FROM drafts WHERE account_id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.execute("DELETE FROM outbox WHERE account_id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM snoozed_messages WHERE account_id = ?1",
                    params![id],
                )
                .map_err(map_sql_err)?;
                tx.execute("DELETE FROM follow_ups WHERE account_id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM workspace_accounts WHERE account_id = ?1",
                    params![id],
                )
                .map_err(map_sql_err)?;
                tx.execute("DELETE FROM accounts WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn update_sync_state(
        &self,
        account_id: &AccountId,
        state: &AccountSyncState,
    ) -> PoolbResult<()> {
        let account_id = account_id.clone();
        let state = state.clone();
        self.engine
            .write_interactive(move |conn| {
                let status = enum_to_db(&state.status)?;
                conn.execute(
                    "UPDATE accounts
                     SET sync_status = ?2,
                         last_sync_at = ?3,
                         last_sync_error = ?4,
                         messages_synced = ?5,
                         is_initial_sync = ?6,
                         backoff_until = ?7
                     WHERE id = ?1",
                    params![
                        account_id,
                        status,
                        state.last_sync_at,
                        state.last_error,
                        state.messages_synced as i64,
                        i64::from(state.is_initial_sync),
                        state.backoff_until,
                    ],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn list_workspaces(&self) -> PoolbResult<Vec<Workspace>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, name, icon, color_hex, focus_mode, show_unread_count, sort_order
                         FROM workspaces
                         ORDER BY sort_order ASC, name ASC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(Workspace {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            icon: row.get(2)?,
                            color_hex: row.get(3)?,
                            account_ids: Vec::new(),
                            focus_mode: row.get::<_, i64>(4)? != 0,
                            show_unread_count: row.get::<_, i64>(5)? != 0,
                            sort_order: row.get(6)?,
                        })
                    })
                    .map_err(map_sql_err)?;

                let mut workspaces = Vec::new();
                for item in rows {
                    workspaces.push(item.map_err(map_sql_err)?);
                }
                for ws in &mut workspaces {
                    ws.account_ids = load_workspace_account_ids(conn, &ws.id)?;
                }
                Ok(workspaces)
            })
            .await
    }

    async fn upsert_workspace(&self, workspace: &Workspace) -> PoolbResult<()> {
        let ws = workspace.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                tx.execute(
                    "INSERT INTO workspaces (id, name, icon, color_hex, focus_mode, show_unread_count, sort_order)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                     ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        icon = excluded.icon,
                        color_hex = excluded.color_hex,
                        focus_mode = excluded.focus_mode,
                        show_unread_count = excluded.show_unread_count,
                        sort_order = excluded.sort_order",
                    params![
                        ws.id,
                        ws.name,
                        ws.icon,
                        ws.color_hex,
                        i64::from(ws.focus_mode),
                        i64::from(ws.show_unread_count),
                        ws.sort_order,
                    ],
                )
                .map_err(map_sql_err)?;

                tx.execute(
                    "DELETE FROM workspace_accounts WHERE workspace_id = ?1",
                    params![ws.id],
                )
                .map_err(map_sql_err)?;
                {
                    let mut stmt = tx
                        .prepare_cached(
                            "INSERT OR IGNORE INTO workspace_accounts (workspace_id, account_id, sort_order)
                             VALUES (?1, ?2, ?3)",
                        )
                        .map_err(map_sql_err)?;
                    for (idx, acc_id) in ws.account_ids.iter().enumerate() {
                        stmt.execute(params![ws.id, acc_id, idx as i64])
                            .map_err(map_sql_err)?;
                    }
                }
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    async fn delete_workspace(&self, id: &WorkspaceId) -> PoolbResult<()> {
        let id = id.clone();
        self.engine
            .write_interactive(move |conn| {
                let tx = conn.transaction().map_err(map_sql_err)?;
                tx.execute(
                    "DELETE FROM workspace_accounts WHERE workspace_id = ?1",
                    params![id],
                )
                .map_err(map_sql_err)?;
                tx.execute("DELETE FROM workspaces WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                tx.commit().map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}

impl PoolbDb {
    /// Lists all LAN-paired devices ordered by most recently paired first.
    pub async fn list_paired_devices(&self) -> PoolbResult<Vec<PairedDevice>> {
        self.engine
            .read(|conn| {
                let mut stmt = conn
                    .prepare_cached(
                        "SELECT id, name, platform, paired_at, last_sync_at
                         FROM paired_devices
                         ORDER BY paired_at DESC",
                    )
                    .map_err(map_sql_err)?;
                let rows = stmt
                    .query_map([], |row| {
                        Ok(PairedDevice {
                            id: row.get(0)?,
                            name: row.get(1)?,
                            platform: row.get(2)?,
                            paired_at: row.get(3)?,
                            last_sync_at: row.get(4)?,
                        })
                    })
                    .map_err(map_sql_err)?;
                let mut out = Vec::new();
                for item in rows {
                    out.push(item.map_err(map_sql_err)?);
                }
                Ok(out)
            })
            .await
    }

    /// Inserts or updates a LAN-paired device record.
    pub async fn upsert_paired_device(&self, device: &PairedDevice) -> PoolbResult<()> {
        let dev = device.clone();
        self.engine
            .write_interactive(move |conn| {
                conn.execute(
                    "INSERT INTO paired_devices (id, name, platform, paired_at, last_sync_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)
                     ON CONFLICT(id) DO UPDATE SET
                        name = excluded.name,
                        platform = excluded.platform,
                        paired_at = excluded.paired_at,
                        last_sync_at = excluded.last_sync_at",
                    params![dev.id, dev.name, dev.platform, dev.paired_at, dev.last_sync_at],
                )
                .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }

    /// Removes a paired device by ID.
    pub async fn delete_paired_device(&self, id: &str) -> PoolbResult<()> {
        let id = id.to_string();
        self.engine
            .write_interactive(move |conn| {
                conn.execute("DELETE FROM paired_devices WHERE id = ?1", params![id])
                    .map_err(map_sql_err)?;
                Ok(())
            })
            .await
    }
}
