## Poolb Mail v1.0.8 — Full Resend Inboxes API Support, Sub-Second Updates & MCP/CLI Overhaul

Poolb Mail v1.0.8 adds full support for **Resend Inboxes** (`GET /inboxes`, threads, and full thread emails across Inbox, Sent, Archive, Spam, and Trash), resolving empty Resend inboxes on Resend Forge domains (`*.forge.rmta.net`), alongside pooled HTTP/2 sync, sub-second atomic updates, and the MCP/CLI overhaul.

### What's Fixed & Improved

- **Fixed Empty Resend Inboxes (Resend Inboxes API + Receiving + Transactional Sync)**
  - Added full **Resend Inboxes API** integration (`GET /inboxes`, `GET /inboxes/{idOrEmail}/threads`, and `GET /inboxes/{idOrEmail}/threads/{threadId}/emails`), syncing all older and newer threads across **Inbox**, **Sent**, **Archive**, **Spam**, and **Trash** while preserving Resend's native conversation threading and read status.
  - Kept compatibility with Resend's legacy Receiving (`GET /emails/receiving`) and Transactional Sent (`GET /emails`) endpoints with RFC `Message-ID` deduplication and automatic backfill migration (`resend_backfill_v3`) for existing Resend accounts.
  - Added SSRF-pinned HTTP/2 connection pooling (60s TTL), null-safe JSON deserialization for all Resend fields, rate-limit-header pacing (`ratelimit-remaining` / `ratelimit-reset`), on-demand thread hydration when clicking older threads, and clear diagnostics if an API key is sending-only (`HTTP 403`).
- **Sub-Second Native Atomic Restart-to-Update**
  - Ships a pre-extracted fast-update ZIP payload (`Poolb-Mail-1.0.8-x64-update.zip`) verified by SHA-256 (and optional Ed25519 signature) + per-file CRC-32 with a strict flat filename allowlist.
  - Pre-stages updates into `<install_dir>\.update-staging` before showing **Restart to Update**, then swaps binaries atomically via a native `--apply-update` helper (`WaitForSingleObject` + O(1) NTFS rename) with automatic rollback and silent NSIS fallback for read-only install locations.
- **Bundled `poolb.exe` CLI & MCP Reliability Fixes**
  - Bundles `poolb.exe` alongside `poolb-desktop.exe` in both the NSIS installer and fast-update ZIP with direct Win32 Registry PATH installation and automatic post-update CLI syncing.
  - Dynamic MCP port auto-discovery, lazy Bearer token loading, native Win32 confirmation dialogs (`MessageBoxW`) for high-risk `send_email`/`reply_to_email` actions, fixed immediate outbox delivery (`undo_send_secs = 0`), Trash exclusion in `list_emails`, live MCP audit streaming, and full MCP/CLI settings controls.

### Downloads
- **`Poolb-Mail-1.0.8-x64-setup.exe`** — Windows 10/11 (x64) installer (includes `poolb.exe`)
- **`Poolb-Mail-1.0.8-x64-update.zip`** — Fast-update payload for sub-second automatic updates
- **`poolb.exe`** — Standalone command-line & MCP stdio bridge binary
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
