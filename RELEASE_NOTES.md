## Poolb Mail v1.0.2 — Instant Tab Switching, Unread Indicators, Button-Aligned Menus & Cleaner Emails

Poolb Mail v1.0.2 focuses on speed, visual clarity, and everyday polish across the desktop client.

### What's New & Fixed

- **Instant Tab Switching on Fresh Starts**
  - Statically bundled and pre-warmed Calendar, Contacts, Notes, and Bookmarks views while splitting fast local SQLite hydration from background AI CLI probes, eliminating the blank screen delay when switching tabs right after launch.
  - Switched primary views to keep-alive toggling with a crisp compositor fade so scroll positions and editor state stay intact across switches, while pausing idle Calendar timers when hidden.

- **Clear Unread Location Indicators & Unclipped Ping Badges**
  - Added crisp red unread count badges to inactive Inbox category tabs (`Primary`, `Updates`, `Promotions`, `Social`) and inline pill counts on active tabs so unread messages outside Primary are never hidden.
  - Upgraded the TitleBar **Notifications** popover to list each unread email with sender, subject, relative time, and its category tab badge—clicking any item jumps straight to that tab and opens the message.
  - Fixed top/side clipping on unread ping numbers in both the Inbox category tab bar and the left Activity Rail, and capped high counts cleanly to `99+`.

- **Button-Aligned Universal Context Menus**
  - Context menus now anchor cleanly to the exact button, tab, sidebar row, or rail icon you right-click (with smart viewport edge flipping and subtle active-button highlighting) while suppressing Edge WebView2's native browser menu everywhere and staying quiet on blank background areas.
  - Added tailored right-click actions across the Activity Rail, TitleBar, Mailbox Sidebar, Inbox category tabs and filters, Mail rows, Drafts, Reader, Ask AI bubbles, Notes, Calendar, Contacts, and Bookmarks.

- **Compact Email Reading View**
  - Trimmed trailing empty whitespace and excessive spacer padding inside HTML emails and switched the sandboxed email frame to auto-size cleanly to real content height.

- **Updated Web Domain (`poolb.email`)**
  - Updated the app website and notification domain references from `poolb.app` to `poolb.email`.

### Downloads
- **`Poolb-Mail-1.0.2-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
