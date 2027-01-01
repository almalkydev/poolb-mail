## Poolb Mail v1.0.10 — Fast Auto-Update Restart Fix & Polished Update UI

Poolb Mail v1.0.10 fixes a critical crash during **Restart to Update** that prevented Poolb Mail from applying staged updates and relaunching automatically, and cleans up the Software Update UI copy.

### What's Fixed & Improved

- **Fixed Critical Crash on Restart to Update (`0xc0000409`)**
  - Fixed the updater handoff thread constructing `tokio::time::timeout` outside an active Tokio runtime context, which caused Poolb Mail to abort before launching the update helper and prevented automatic relaunch.
  - Moved SQLite WAL flush onto a timeout-bounded blocking task (`block_on_bounded`) and ensured IMAP IDLE watchers shut down cleanly before exiting.
  - Hardened the native fast-update helper (`--apply-update`) with safe fallback backup filenames, swap retries, foreground window activation (`AllowSetForegroundWindow` + `show_main` on post-update launch), automatic post-update artifact cleanup, and a lightweight timing log (`%TEMP%\poolb-mail-update\last-apply.log`).
  - Verified live end-to-end on Windows: clicking **Restart to update** cleanly exits (`exitCode=0`), swaps binaries in ~10 ms, and relaunches the updated Poolb Mail window visibly in ~1.4 seconds.
- **Cleaner, Professional Software Update UI**
  - Removed verbose and unnecessary status text across the update banner, titlebar pill, and **Settings -> Software Update** for a cleaner update experience.

> **Note for users upgrading from v1.0.8 or v1.0.9:** Because the restart crash lived inside the older app's shutdown path, run `Poolb-Mail-1.0.10-x64-setup.exe` once to install v1.0.10. All future updates from v1.0.10 onward will install and restart automatically in ~1–2 seconds.

### Downloads
- **`Poolb-Mail-1.0.10-x64-setup.exe`** — Windows 10/11 (x64) installer (includes `poolb.exe`)
- **`Poolb-Mail-1.0.10-x64-update.zip`** — Fast-update payload for automatic updates
- **`poolb.exe`** — Standalone command-line & MCP stdio bridge binary
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and update manifest
