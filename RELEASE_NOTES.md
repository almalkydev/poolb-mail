## Poolb Mail v1.0.0 — First Stable Release

Poolb Mail v1.0.0 is our first stable release for Windows (x64): a fast, local-first desktop email client written in Rust + Tauri v2 with built-in Calendar, Contacts, Markdown Notes, Bookmarks, and optional bring-your-own AI.

### Highlights & What's Included

- **Multi-Account Mail Sync (Fast Progressive IMAP & Microsoft Graph)**
  - Connects directly to **Gmail**, **Outlook / Microsoft 365**, **iCloud**, **Yahoo**, **AOL**, **Fastmail**, **Zoho**, and any custom **IMAP / SMTP** server — zero cloud proxy between you and your mail.
  - Automatic immediate sync on first login and startup, plus 90-second background refresh.
  - Progressive 2-stage inbox sync fetches your newest 25 emails first (usually in ~1–2 seconds), streams older mail right behind it, and syncs Sent, Drafts, Archive, Junk, and Trash automatically.
  - Historical emails from before you added an account start marked read so newly connected mailboxes stay clean, while every new message from that point forward tracks live read/unread state.

- **Guided First-Time Onboarding & Easy Sign-In**
  - Minimalist Poolb monogram startup reveal that flows straight into a 7-step first-time setup wizard (Welcome, Restore or Link Device, Accounts, Layout & Theme, Inbox Tabs, Keyboard Shortcuts, AI Setup, and Privacy/Notifications).
  - Clean two-tab sign-in for Gmail (App Password + Browser OAuth2) and Outlook (Microsoft Graph OAuth2 + App Password), automatic domain/MX server discovery, 1-click provider security links, and an inline Retry banner if an account signs out.

- **Faster, More Reliable Bring-Your-Own AI**
  - Supports **Google Gemini** (including free API key setup), **OpenAI**, **Anthropic Claude**, **xAI Grok**, **7 OpenAI-compatible presets** (Ollama, LM Studio, OpenRouter, Groq, Together, DeepSeek, Mistral), and **6 local CLI agents**.
  - Disabled hidden thinking overhead on Gemini Flash models by default for much faster replies, rewrites, summaries, and chat responses, with automatic fallback if a model rejects the parameter.
  - Live tool status pills (*Sending mail…* / *Mail sent*, *Draft ready*, *Searched mail*), live confirmation cards before sending mail, proper paragraph formatting in AI-sent emails, and a **square red Cancel button** in Chat, Compose AI, and Reply AI.
  - Clear, human-readable error cards and toasts for rate limits, exceeded API quotas, invalid keys, and network timeouts.

- **Redesigned Notes, Calendar, Contacts & Bookmarks**
  - Studio-style Markdown **Notes** workspace with starter templates (*Blank Scratchpad*, *Meeting Notes*, *Daily Checklist*, *Email Outline*), `All / Pinned / Linked` filters, interactive checklists, and 1-click *Send as Email*.
  - Full **Calendar** (Day, Week, Month, Year, extra time zones, inline `.ics` RSVP), **Contacts** (vCard import/export, 14-day upcoming birthdays), and **Bookmarks**.

- **Privacy, Email Images & Verified Auto-Updates**
  - Email images load cleanly through the SSRF-hardened local proxy by default while 55+ tracking pixel domains stay blocked — and you can turn off remote images anytime in **Settings > Security**.
  - All external links across setup, settings, and updates open directly in your default browser.
  - Built-in **GitHub Releases Auto-Updater** (`Settings > Software Update`) checks `almalkydev/poolb-mail` releases over `rustls`, verifies downloads with SHA-256 (`SHA256SUMS.txt` / `latest.json`), and launches the branded Windows setup installer (`Poolb-Mail-1.0.0-x64-setup.exe`).

### Performance & Footprint
- **Installer size:** ~7.2 MB (`Poolb-Mail-1.0.0-x64-setup.exe`, includes `WebView2Loader.dll`)
- **Host process RAM:** ~16.7 MB working set (~5.4 MB private)
- **Local storage:** SQLite WAL + FTS5 full-text search + BLAKE3/LZ4 content-addressed blob cache
- **Cold JS bundle:** Code-split with `React.lazy` (44% smaller initial load)

### Downloads
- **`Poolb-Mail-1.0.0-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client (disabled by default; enable in *Settings > Command Line*)
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
