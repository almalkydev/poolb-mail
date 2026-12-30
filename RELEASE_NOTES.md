## Poolb Mail v1.0.7 — Sub-Second Updates, Full Resend Sync, and MCP/CLI Overhaul

Poolb Mail v1.0.7 introduces a native sub-second atomic updater, fixes Resend message sync for all older and newer emails, and overhauls the local MCP server and `poolb` CLI.

### What's Fixed & Improved

- **Sub-Second Native Atomic Restart-to-Update (~200–350 ms)**
  - Added a pre-extracted fast-update ZIP payload (`Poolb-Mail-1.0.7-x64-update.zip`) verified by SHA-256 (and optional Ed25519 signature) + per-file CRC-32 with a strict flat filename allowlist.
  - Updates now extract to `<install_dir>\.update-staging` in the background *before* showing **Restart to Update** (so Windows Defender finishes scanning before you even click restart).
  - Clicking **Restart to Update** now swaps binaries atomically via a native `--apply-update` helper using Win32 `WaitForSingleObject` instead of running a 5–9 second NSIS installer, with automatic rollback on any error and automatic fallback to silent NSIS for read-only install folders.
- **Fixed Resend Older & Newer Message Fetching**
  - Fixed a JSON deserialization bug where Resend's explicit `null` fields (`"cc": null`, `"bcc": null`, `"reply_to": null`, `"attachments": null`) silently dropped emails during sync.
  - Implemented full cursor pagination (`limit=100&after=<id>` following `has_more`) for both **Inbox** (`GET /emails/receiving`) and **Sent** (`GET /emails`), ingesting all older and newer messages immediately on every page.
  - Added automatic `429 Too Many Requests` retry-with-backoff respecting `Retry-After` / `ratelimit-remaining` headers, background body hydration, instant on-demand body loading when clicking older Resend emails, and cursor-based **Load older messages** pagination in the message list.
- **`poolb.exe` Bundled in Installer & Native PATH Installation**
  - Bundled `poolb.exe` right alongside `poolb-desktop.exe` in both the NSIS installer and fast-update ZIP so **Settings → Command Line → Add to PATH** and all 6 one-click MCP client installers (`Claude Desktop`, `Claude Code`, `Codex`, `Cursor`, `Antigravity`, `fx`) work out of the box.
  - Replaced the PowerShell PATH script with direct Win32 Registry updates (`HKCU\Environment\Path` preserving `REG_EXPAND_SZ` + `WM_SETTINGCHANGE`), live PATH verification, and automatic CLI binary syncing across upgrades.
- **MCP & CLI Reliability, Security & UI Fixes**
  - `poolb --mcp` and CLI HTTP fallback now auto-discover custom MCP ports dynamically instead of hardcoding `47800`; the stdio bridge loads Bearer tokens lazily without crashing before MCP is enabled and stays silent on JSON-RPC notifications.
  - Wired a native Windows confirmation prompt (`MessageBoxW`) for high-risk `send_email` / `reply_to_email` actions, fixed immediate outbox delivery when Undo Send is `0s`, and preserved `In-Reply-To` / `References` reply headers.
  - Strictly excluded Trash from `list_emails(mailbox: "all" | "flagged")`, fixed `mailbox: "snoozed"`, wired MCP `show_email` and `poolb/compose` to focus Poolb Mail, added live MCP audit streaming, and added independent Calendar, Contacts, AI Memory, Confirmation, and Account Visibility toggles.

### Downloads
- **`Poolb-Mail-1.0.7-x64-setup.exe`** — Windows 10/11 (x64) installer (includes `poolb.exe`)
- **`Poolb-Mail-1.0.7-x64-update.zip`** — Fast-update payload for sub-second automatic updates
- **`poolb.exe`** — Standalone command-line & MCP stdio bridge binary
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
