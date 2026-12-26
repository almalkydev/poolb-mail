## Poolb Mail v1.0.1 — Smooth Startup, Working Images, Drafts, Translations & Universal UI

Poolb Mail v1.0.1 fixes a wide set of everyday issues reported right after our v1.0.0 launch and brings cleaner, consistent controls across the whole app.

### What's New & Fixed

- **Smoother, Faster Startup on Laptops & Windows Devices**
  - Removed per-frame blur filters, 3D hover re-render loops, and overlapping pane transforms during the startup reveal so cold launch stays smooth on integrated laptop GPUs.
  - Inbox data now loads immediately while secondary views (Calendar, Contacts, Notes, Bookmarks, and AI CLI probes) hydrate in the background, and initial IMAP/Graph sync waits briefly until the splash finishes.

- **One-Click "Mark All Read" & Persistent Unread Badges**
  - Added a **Mark all as read** button in the Inbox header, inside the TitleBar **Notifications** popover, and in the System Tray popup to clear every unread badge and alert in one click.
  - Fixed a sync bug where restarting Poolb Mail could restore raw historical IMAP server unread counts (such as `99+` or `49014`) on accounts you had already marked read.

- **Email Images Loading Properly by Default**
  - Existing v1.0.0 installs now migrate once to load remote images by default while preserving your toggle in **Settings > Security** if you prefer to turn them off.
  - Inline `cid:` attachments are now inlined directly from the local blob store and safe raster `data:image/*` logos are preserved, fixing broken logos inside sandboxed emails while keeping tracker domains and SVG/script vectors blocked.

- **Complete End-to-End Drafts Workflow**
  - Composing now auto-saves to SQLite as you type, saves non-empty drafts automatically when closing Compose (`X`, backdrop, or `Escape`), deletes drafts cleanly on **Discard**, and removes drafts automatically once sent.
  - Clicking **Drafts** in the sidebar now displays all saved local and AI-created drafts with live counts, hover delete, and 1-click reopening back into Compose with every field restored.

- **Working Email Translations & Language Packs**
  - Fixed blank translation cards on HTML emails so clicking **Translate** cleanly displays translated text.
  - Fixed language pack installation in **Settings > Translation** so downloads complete and persist instead of stalling at 45%.

- **Easier Note Deletion**
  - Fixed an auto-save race condition that could bring deleted notes back, added a clear red **Delete** button in the note editor toolbar, and added a 1-click hover **Delete** icon on every note card in the sidebar.

- **Fixed Calendar Event Creation & Universal Pickers/Dropdowns**
  - Fresh accounts now automatically get a default **Personal** calendar so creating events always saves cleanly with valid start/end times.
  - Replaced native browser date pickers, time pickers, and `<select>` menus across Calendar, Compose, and all 39 Settings panels with universal Poolb-styled popovers (`PoolbDatePicker`, `PoolbTimePicker`, `PoolbSelect`).

- **AI Reliability & Cleaner Software Update**
  - Fixed Gemini `HTTP 400 INVALID_ARGUMENT` errors on multi-tool prompts like *"Catch me up on today"* by fixing parallel tool-call stream merging and sanitizing Gemini parameter schemas.
  - Simplified **Settings > Software Update** to show only Version, Update Branch (`Stable` / `Beta`), and automatic update controls.

### Downloads
- **`Poolb-Mail-1.0.1-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
