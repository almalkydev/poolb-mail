## Poolb Mail v1.0.6 — Fixed & Ultra-Fast Restart-to-Update

Poolb Mail v1.0.6 fixes a critical bug where clicking **Restart to Update** closed the app without launching the background updater, and makes silent in-place update restarts dramatically faster.

### What's Fixed & Improved

- **Fixed Restart-to-Update Not Applying or Relaunching**
  - Fixed a premature exit race where destroying WebView2 windows caused Tauri's event loop to terminate the process before the silent NSIS updater was launched.
  - Moved the silent updater handoff onto a dedicated OS thread, guarded `RunEvent::ExitRequested` while handing off, hid windows instantly instead of destroying them prematurely, and added automatic window recovery with an error toast if installer launch ever fails.
- **Much Faster Background Restart**
  - Switched Windows NSIS installer compression from solid LZMA to fast `zlib` (~15–20× faster decompression during silent in-place updates).
  - Eliminated 520 ms of idle handoff sleeps, bounded graceful DB/service shutdown to 350 ms, tightened `NSIS_HOOK_PREINSTALL` lock polling from 150 ms to 20 ms for both `poolb-desktop.exe` and `WebView2Loader.dll`, and skipped synchronous Explorer icon-cache rebuild (`SHChangeNotify`) during silent updates.

### Downloads
- **`Poolb-Mail-1.0.6-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
