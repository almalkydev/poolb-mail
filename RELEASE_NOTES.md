## Poolb Mail v1.0.4 — Seamless Background Auto-Updater

Poolb Mail v1.0.4 replaces the setup-wizard update flow with a seamless background updater. Updates download, verify, and stage quietly behind the app while you keep working, then apply silently and relaunch automatically when you click **Restart to Update**.

### What's New & Improved

- **Zero-Wizard Background Auto-Updater**
  - Updates download, verify SHA-256 checksums (and optional Ed25519 signatures), and stage completely behind the app without opening the Windows setup wizard.
  - Enabled automatic background download by default along with a quiet 4-hour periodic re-check while Poolb Mail stays open.
  - Clicking **Restart to Update** re-verifies the staged package on disk, cleanly flushes SQLite and closes WebView2 handles, applies the update silently in place (`/S /UPDATE /R`), and automatically reopens the new version.
  - Added polite file-lock waiting during silent NSIS updates and automatic cleanup of old temp installers with a post-update confirmation toast on next launch.

- **Clean Progress & Restart-When-Ready UI**
  - Live download, verification, and staging progress in both the bottom-right update toast and **Settings > Software Update**, with a **Hide** option that keeps working quietly in the background.
  - When ready, a compact green **Restart to update** pill in the title bar, a green indicator on the Activity Rail version badge, and the **Restart to Update** button let you apply the update whenever it suits you.

### Downloads
- **`Poolb-Mail-1.0.4-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
