## Poolb Mail v1.0.9 — Real-Time Gmail/IMAP Push, Full Mail Delivery Reliability & App-Wide Bug Fixes

Poolb Mail v1.0.9 resolves Gmail & IMAP mail fetching gaps, adds real-time IMAP IDLE push delivery, fixes sending & attachments across all 9 mail providers (Gmail, Outlook, iCloud, Yahoo, AOL, Fastmail, Zoho, Resend, and custom IMAP/SMTP), and fixes several Compose, Reader, and UI bugs.

### What's Fixed & Improved

- **Real-Time Gmail & IMAP Receiving + Older Message Fetching**
  - Enabled persistent RFC 2177 **IMAP IDLE** watchers for every connected IMAP account (`Gmail`, `iCloud`, `Fastmail`, `Yahoo`, `AOL`, `Zoho`, `Outlook IMAP`, and custom IMAP) so new emails arrive in under a second instead of waiting for periodic polling, alongside a faster 45-second fallback sync interval.
  - Rebuilt incremental IMAP delta sync (`fetch_delta`) to handle servers that omit `UIDNEXT`, merge interleaved untagged `FETCH` responses without dropping bodies, paginate large bursts in 25-message chunks without ever advancing `uid_next` past unfetched mail, sync `CONDSTORE` flag updates (`\Seen`, `\Flagged`, `\Answered`) from other devices, handle `UIDVALIDITY` resets cleanly, and sync `[Gmail]/Starred`.
  - Added server-side **Load older messages** (`fetch_older_messages`) for Gmail and all IMAP accounts so you can load historical messages beyond the initial sync window in Inbox, Sent, Archive, Spam, and Trash.
  - Made IMAP message IDs deterministic with `(account_id, folder_id, uid)` deduplication so re-syncing never creates duplicate rows, and fixed thread folder priority so replying to an Inbox thread no longer moves the conversation out of Inbox (while still appearing in Sent).
  - Improved offline classification so direct replies, login/magic links, and `Waiting for Reply` threads stay visible in Primary.
- **Reliable Sending, Attachments & Remote Sync Across All 9 Mail Providers**
  - Wired real CAS-backed file attachments in **Compose** (`stage_outgoing_attachment`), added file attachments + `In-Reply-To`/`References` headers to **Microsoft Graph** (`/me/sendMail`), widened **Resend**'s automatic HTTPS `POST /emails` fallback for any non-auth pre-DATA SMTP failure, and added automatic post-send `IMAP APPEND` to `Sent` for providers that do not auto-save SMTP sends (`iCloud`, `Yahoo`, `AOL`, `Fastmail`, `Zoho`, custom IMAP) plus instant post-send `Sent` refresh.
  - Added live `outbox_updated` event handling so delivery confirmations, `Sent` updates, and SMTP/API send failures always surface immediately instead of failing silently, plus crash-safe startup recovery (`Sending` → `MaybeSent`).
  - Preserved drafts throughout the Undo Send window and automatically reopened Compose with the restored draft (recipients, body, threading headers, and attachments) when clicking **Undo**.
  - Mirrored local Read/Unread, Star, Archive, Trash, Junk, Move, and Delete actions back to IMAP, Microsoft Graph, and Resend Inboxes asynchronously.
  - Auto-paired custom IMAP/SMTP ports with matching TLS modes (`587`/`2587` → `STARTTLS`, `465` → `Implicit TLS`, `143` → `STARTTLS`, `993` → `Implicit TLS`).
- **App-Wide Compose, Reader & UI Bug Fixes**
  - Fixed Compose dropping typed `Cc`/`Bcc` recipients on send, missing HTML escaping in outgoing bodies, missing `In-Reply-To`/`References` threading headers, and non-functional Emoji picker search.
  - Fixed Reader inline Reply & Reply All (respects `Reply-To`, never replies to yourself on threads where you sent the last message, deduplicates `Reply All` recipients, prevents `Re: Re:` / `Fwd: Fwd:` prefixes, and wires `R`/`A`/`F` shortcuts properly).
  - Replaced stub handlers in Reader with real attachment downloads (`read_attachment_blob`), real `List-Unsubscribe` link opening, real `More Actions` context menu, and real `.ics` Calendar RSVP persistence.
  - Added out-of-order response protection to `refreshThreads` and surfaced per-account sync status warnings in the sidebar.

### Downloads
- **`Poolb-Mail-1.0.9-x64-setup.exe`** — Windows 10/11 (x64) installer (includes `poolb.exe`)
- **`Poolb-Mail-1.0.9-x64-update.zip`** — Fast-update payload for sub-second automatic updates
- **`poolb.exe`** — Standalone command-line & MCP stdio bridge binary
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
