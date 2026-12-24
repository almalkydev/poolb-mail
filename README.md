<p align="center">
  <img src="assets/brand/poolb-hero-banner.png" alt="poolb banner" width="100%" />
</p>

<p align="center">
  <a href="https://github.com/almalkydev/poolb-mail/releases"><img src="https://img.shields.io/github/v/release/almalkydev/poolb-mail?include_prereleases&style=flat-square&color=3E62FF&label=release" alt="Release" /></a>
  <img src="https://img.shields.io/badge/rust-1.99%2B-0B0B0C?style=flat-square&logo=rust&logoColor=white" alt="Rust 1.99+" />
  <img src="https://img.shields.io/badge/tauri-v2-3E62FF?style=flat-square&logo=tauri&logoColor=white" alt="Tauri v2" />
  <img src="https://img.shields.io/badge/windows-10%2F11%20x64-0B0B0C?style=flat-square" alt="Windows x64" />
  <img src="https://img.shields.io/badge/license-MIT-0B0B0C?style=flat-square" alt="MIT License" />
</p>

**poolb** is an open-source Windows desktop email client written in Rust. It started as a ground-up rebuild of Bloop.email with the same layout, panel workflow, multi-account setup, and local AI features, minus the .NET runtime footprint, closed-source licensing, and flat-file storage overhead.

Mail sync, MIME parsing, full-text search, HTML sanitization, rules, AI streaming, encrypted backups, and the optional MCP server all run in native Rust. The interface is a thin Tauri v2 + React 19 shell using the Windows WebView2 runtime already present on Windows 11.

<p align="center">
  <img src="assets/readme/app-preview.png" alt="poolb desktop interface showing three-pane inbox and AI assistant" width="100%" />
</p>

## Poolb vs Bloop.email

Bloop.email v1.0.21 ships as a self-contained .NET 8 and WinUI 3 application (627 files, 209.5 MB on disk) and stores mail in flat JSON and `.eml` files. Rewriting the core in Rust with SQLite WAL and FTS5 changes resource usage and search speed substantially.

<p align="center">
  <img src="assets/readme/bench-comparison.svg" alt="Benchmark comparison between poolb and Bloop.email" width="100%" />
</p>

| Area | poolb (this repo) | Bloop.email v1.0.21 |
| --- | --- | --- |
| Runtime | Native Rust + Tauri v2 (system WebView2) | Self-contained .NET 8.0.34 + WinUI 3 + WebView2 |
| Disk footprint | 7.2 MB NSIS installer, 22.8 MB installed (2 files) | 209.5 MB across 627 files |
| Host process RAM | 16.7 MB working set (5.4 MB private) | 636.6 MB working set (222.4 MB private) |
| Local storage | 1-writer / 4-reader SQLite 3.55 WAL + 256 MiB mmap + FTS5 + BLAKE3/LZ4 CAS | Flat JSON + `.eml` files |
| 50k-email search | 1.94 ms FTS5 BM25 (0.59 ms folder pagination) | ~50 to 150 ms file scan |
| Mail providers | Gmail, Outlook/Graph, iCloud, Yahoo, AOL, Fastmail/JMAP, Zoho, custom IMAP/SMTP | Same 8 providers |
| AI support | OpenAI, Anthropic, Gemini (free key wizard), xAI, 7 custom presets (incl. Ollama/LM Studio), 6 local CLI ACP agents | Same providers + ACP agents |
| HTML email safety | `ammonia` HTML5 allowlist + 55-domain tracker shield + SSRF-pinned `poolb-proxy://` + scriptless sandboxed `<iframe>` | WebView2 sanitizer |
| Backups | Argon2id + streaming AES-256-GCM (`.poolbbackup`) plus read-only `.bloopbackup` import | PBKDF2 `.bloopbackup` |
| Licensing & telemetry | MIT open source, zero telemetry, zero hardcoded provider secrets | Commercial / closed source |

## What is included

Poolb connects directly to Gmail (IMAP `X-GM-EXT-1` with OAuth2 PKCE or app passwords), Outlook and Microsoft 365 (OAuth2 PKCE with Graph delta fallback), iCloud, Yahoo, AOL, Fastmail (including JMAP alias discovery), Zoho (regional MX detection), and custom IMAP/SMTP servers. On top of multi-account sync, it includes workspaces, unified inbox, 4 layout modes (`Panels`, `Wide`, `Spark`, `Minimal`), undo send, scheduled send, snooze, follow-ups, signatures, templates, and a 12-field / 12-action rules engine with a 200-entry undo log.

Alongside mail, the activity rail holds a full Calendar (Day, Week, Month, Year, extra time zones, inline `.ics` RSVP, and an AI scheduling assistant), Contacts (auto-mined from headers, vCard import/export, 14-day upcoming birthdays), Markdown Notes, and Bookmarks with SSRF-checked URL previews.

AI features are optional and bring-your-own-key. Ask AI chat uses human-in-the-loop approval cards before sending or modifying mail, auto-suggest offers quick replies, and local reply memory indexes your sent folder with TF-IDF on device without calling an LLM. A 32-pattern OTP/2FA redaction filter keeps verification codes and Trash out of prompts.

For desktop integration, poolb includes an interactive startup animation, Windows Launch at Login (`HKCU\...\Run` with an optional `--background` tray mode), a system tray popup, an always-on-top Notch Actions HUD, 40 Settings sections, and 4 keyboard shortcut presets (`poolb`, `Apple Mail`, `Gmail`, `Superhuman`). Automation is off by default; when turned on, you get a 23-command `poolb` CLI over a user-SID Named Pipe and a loopback-only MCP server (`127.0.0.1:47800/mcp` and `poolb --mcp`).

## Architecture

<p align="center">
  <img src="assets/readme/architecture.svg" alt="poolb Rust workspace architecture diagram" width="100%" />
</p>

All secrets stay inside Windows Credential Manager (`PoolbMail/<scope>/<id>`) via `SecretVault` and never cross IPC into the WebView. Outbound HTTP calls share one TLS stack (`rustls` + `ring` + `rustls-platform-verifier`). Email images load through the SSRF-safe `poolb-proxy://` proxy by default while tracking pixels stay blocked, and you can turn off remote images anytime in Settings > Security.

## Getting started

### Download installer

Grab the latest Windows x64 installer (`Poolb-Mail-*-x64-setup.exe`) from the [Releases](https://github.com/almalkydev/poolb-mail/releases) page. The app checks GitHub Releases for updates automatically (configurable in Settings > Software Update) and verifies downloads with SHA-256 before launching the installer.

### Build from source

Requirements on Windows 10 or 11 (x64):

- Rust 1.99+ (edition 2024)
- Node.js 22+ and pnpm 8+
- Either Visual Studio C++ Build Tools (`x86_64-pc-windows-msvc`) or portable `llvm-mingw` with `stable-x86_64-pc-windows-gnullvm`

```powershell
# 1. Install frontend dependencies and verify TypeScript
pnpm --dir apps\desktop install
pnpm --dir apps\desktop typecheck
pnpm --dir apps\desktop build

# 2. Run Rust lints and all 84 workspace tests
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace

# 3. Package the Windows NSIS setup installer and CLI
pnpm --dir apps\desktop tauri build --bundles nsis
cargo build --release -p poolb-cli
```

To verify a fresh build without touching any real mail account or credential store, run the headless smoke test against a throwaway directory:

```powershell
.\target\release\poolb-desktop.exe --smoke-test --fixture-db "$env:TEMP\poolb-smoke"
```

## Contributing

Contributions are welcome, from bug reports and protocol edge cases (especially quirky IMAP servers) to UI polish, macOS/Linux port work, and translations.

### Development workflow

1. Fork the repository and create a branch from `main` (for example `fix/imap-utf7-folders` or `feat/linux-keyring`).
2. Keep crate boundaries clean: shared types and async traits live in `crates/poolb-core`, while `poolb-db`, `poolb-mail`, `poolb-ai`, and `poolb-mcp` depend only on `poolb-core` so each crate compiles and tests independently.
3. If you change any IPC struct in `crates/poolb-core/src/ipc.rs` or `models/`, regenerate the TypeScript bindings before committing:
   ```powershell
   cargo test -p poolb-core export_bindings
   ```
4. Run the full verification checks before opening a pull request:
   ```powershell
   pnpm --dir apps\desktop typecheck
   pnpm --dir apps\desktop build
   cargo clippy --workspace --all-targets -- -D warnings
   cargo test --workspace
   ```

### Security and privacy rules for PRs

- Never commit API keys, OAuth client secrets, or personal `.eml` / `.db` fixtures. Use synthetic test data and loopback mock servers (`axum`).
- Do not add `aws-lc-rs` or native OpenSSL dependencies; keep TLS on `rustls` + `ring`.
- Any code that fetches external URLs (images, bookmarks, OAuth, JMAP, Graph) must go through `poolb_core::ssrf` validation.
- Keep MCP and CLI endpoints opt-in and restricted to `127.0.0.1` or user-SID Named Pipes.

### Good places to help

- Real-world IMAP/SMTP/JMAP interoperability tests across smaller mail hosts.
- Linux (`libsecret`) and macOS (`Security.framework`) backends for `SecretVault` and autostart.
- Offline Bergamot translation language-pack downloaders and extra localization files.
- Accessibility audits and keyboard-only navigation improvements.

## License

MIT.
