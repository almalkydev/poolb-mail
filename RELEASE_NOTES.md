## Poolb Mail v1.0.3 — Working Labels & Updates View, Fixed Windows Notch HUD & Updater Polish

Poolb Mail v1.0.3 fixes sidebar Labels (`Updates`, `Receipts`, `Promotions`, `Security`, `Social`, `Newsletters`, and `Waiting for Reply`), overhauls the floating Windows Notch HUD, and polishes release notes formatting.

### What's New & Fixed

- **Working Sidebar Labels (`Updates`, `Receipts`, `Promotions`, `Security`, `Social`, `Newsletters`, `Waiting for Reply`)**
  - Fixed sidebar Label views showing `0 messages / is empty`: clicking **Updates** or any built-in Label now matches both explicitly labeled threads and offline-classified emails across all synced accounts (excluding Trash and Junk).
  - Searching inside a Label view now finds matching emails accurately.
  - Newly synced IMAP/Gmail and Microsoft Graph emails now automatically attach their matching built-in category label key, and toggling a built-in label from the Reader Label Picker or message chip stays bidirectionally in sync with Inbox category tabs.
  - Inline colored label pills and Label Picker checkmarks now appear immediately on both existing and newly synced emails.

- **Fixed Windows Notch HUD (True Transparency, Dynamic Sizing & Live Interactions)**
  - Removed the solid black rectangle behind the floating Notch HUD and Tray Popup on Windows WebView2 by setting true `Color(0, 0, 0, 0)` transparency, `shadow(false)`, and transparent auxiliary window backgrounds.
  - Added dynamic native window sizing and DPI-aware top-center positioning so the collapsed pill stays compact without blocking browser tabs underneath, and the expanded card fits completely with zero bottom clipping.
  - Added working **Open**, **Hide (`X`)**, **Read / Archive / Snooze / Trash**, **Copy OTP**, **Quick Ask AI** handoff into the main window, and a working **Settings > Notch Actions > Show Preview** trigger.

- **Cleaner Release Notes & Auto-Updater Hardening**
  - Fixed UTF-8 encoding when generating `latest.json` release manifests and added defensive BOM stripping and `github-releases.githubusercontent.com` host allowlisting in the auto-updater.

### Downloads
- **`Poolb-Mail-1.0.3-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
