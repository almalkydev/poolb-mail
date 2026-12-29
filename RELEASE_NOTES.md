## Poolb Mail v1.0.5 — Security Hardening & Resend Provider

Poolb Mail v1.0.5 delivers a comprehensive security hardening pass across the mail engine, local MCP server, AI providers, custom protocols, and desktop IPC layer, alongside first-class **Resend** email provider support with API key authentication.

### What's New

- **Resend Email Provider (API Key Connect)**
  - Added **Resend** as a built-in provider in **Add Account** and first-time onboarding with pre-configured official server settings (`smtp.resend.com`, port `465` Implicit TLS — also supporting `587` STARTTLS, `2465`, and `2587` — with SMTP username automatically set to `resend`).
  - Paste any Resend API key (`re_...`) stored encrypted in Windows Credential Manager to send mail directly, with automatic HTTPS fallback (`POST https://api.resend.com/emails`) if a firewall blocks SMTP ports.
  - Full-access Resend API keys automatically sync **Received (Inbound)** emails into your Inbox and **Sent** emails into Sent via `api.resend.com`; sending-only keys connect cleanly without sync errors.
  - Added Resend key redaction (`re_...`) in diagnostics logs and masked hints in secret settings.

### Security Fixes & Hardening

- **Outgoing Attachment Exfiltration Protection**: Validated every local attachment file path at both the IPC boundary and Outbox worker — blocking symlinks, UNC/device paths, Poolb's internal data directory, sensitive credential directories (`.ssh`, `.aws`, `.gnupg`, browser/Windows credential stores), and enforcing strict 25 MiB per-file / 50 MiB total size caps.
- **Hardened Loopback MCP & ACP Servers**: Required valid UTF-8 loopback `Host` headers, rejected `Origin: null` (blocking sandboxed-iframe attacks) and non-UTF8 origins, added sliding-window Bearer auth rate limiting (`429 Too Many Requests`), enforced hidden-account isolation on MCP calendar updates/deletions, HTML-escaped MCP outgoing email bodies, and added request body limits + Host/Origin validation on ephemeral ACP loopback servers.
- **Email Reader, Sanitizer & Custom Protocol Hardening**: Enforced raster image magic-byte verification on `poolb-cid://` and inline CID rendering, added `Content-Security-Policy: default-src 'none'; sandbox` on custom protocol responses and removed wildcard CORS, blocked CSS backslash escapes / `position: absolute` / `z-index` overlay attacks, percent-encoded CID path segments, injected a strict `<meta http-equiv="Content-Security-Policy">` + URL/color validation into the sandboxed reader iframe, and expanded anti-phishing detection to catch schemeless lookalike display domains (`paypal.com/verify` pointing elsewhere).
- **SSRF, OAuth2, Backup & Transport Hardening**: Blocked cloud metadata IMDS (`169.254.169.254`, `metadata.google.internal`, `0.0.0.0`) and non-HTTPS remote endpoints on Custom AI base URLs, capped SSE line buffers and error reads, validated bookmark and favicon URLs against SSRF/XSS, added monotonic counter replay protection and QR expiration checks on LAN Device Sync, added archive size/count limits + minimum passphrase length + live-directory guards on backups, fixed OAuth2 loopback listener cleanup on drop, prevented Windows `nslookup` console flashing and flag injection, and switched external URL launching on Windows to native Win32 `ShellExecuteW`.

### Downloads
- **`Poolb-Mail-1.0.5-x64-setup.exe`** — Windows 10/11 (x64) installer
- **`poolb.exe`** — Optional command-line client
- **`SHA256SUMS.txt`** & **`latest.json`** — Verification checksums and auto-updater manifest
