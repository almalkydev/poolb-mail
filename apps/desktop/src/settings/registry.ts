import type { SettingsGroupId, SettingsSectionId, SettingsSectionMeta } from "./types";

export const SETTINGS_GROUPS: Array<{ id: SettingsGroupId; label: string }> = [
  { id: "core", label: "Core" },
  { id: "intelligence", label: "Intelligence & Automation" },
  { id: "interface", label: "Interface & Reading" },
  { id: "organization", label: "Organization & Input" },
  { id: "system", label: "Data, Sync & System" },
];

/**
 * Exhaustive catalog of all Poolb Mail Settings sections across the 5 sidebar groups
 * (omitting Bloop's commercial License section; cleanly branded Poolb Mail).
 * Order & Apple-system squircle tints mirror the verified visual reference screenshots.
 */
export const SETTINGS_SECTIONS: SettingsSectionMeta[] = [
  // -------------------------------------------------------------------------
  // Group 1 — Core (8 sections)
  // -------------------------------------------------------------------------
  {
    id: "general",
    group: "core",
    title: "General",
    subtitle: "Choose how Poolb Mail starts up.",
    tint: "gray",
    iconName: "settings",
    keywords: ["startup", "login", "autostart", "minimized", "tray", "language", "undo", "tour", "onboarding", "welcome"],
    controls: [
      { label: "Launch at login", keywords: ["autostart", "boot", "windows", "startup"] },
      { label: "Start minimized to tray", keywords: ["minimized", "background", "system tray", "hidden"] },
      { label: "Language", keywords: ["locale", "region", "english", "display language"] },
      { label: "Undo time limit", keywords: ["ctrl+z", "undo", "archive", "delete", "move"] },
      { label: "Welcome tour", keywords: ["onboarding", "introduction", "show again"] },
    ],
  },
  {
    id: "accounts",
    group: "core",
    title: "Accounts",
    subtitle: "Manage your connected email accounts, aliases, and server connections.",
    tint: "blue",
    iconName: "at-sign",
    keywords: ["imap", "smtp", "gmail", "outlook", "icloud", "fastmail", "zoho", "yahoo", "oauth", "aliases", "password"],
    controls: [
      { label: "Connected accounts", keywords: ["email", "provider", "re-auth", "signature"] },
      { label: "Aliases & sending identities", keywords: ["wildcard", "fastmail", "jmap", "custom smtp"] },
      { label: "Add Account", keywords: ["new account", "sign in", "app password"] },
    ],
  },
  {
    id: "workspaces",
    group: "core",
    title: "Workspaces",
    subtitle: "Group accounts into focused workspaces and silence distractions outside them.",
    tint: "indigo",
    iconName: "layers",
    keywords: ["groups", "focus", "focus mode", "alt+0", "tabs", "work", "personal"],
    controls: [
      { label: "All Accounts unread count", keywords: ["badge", "alt+0"] },
      { label: "Workspace Focus Mode", keywords: ["mute", "suppress", "notifications", "distractions"] },
      { label: "New Workspace", keywords: ["create", "emoji", "color", "accounts"] },
    ],
  },
  {
    id: "calendar",
    group: "core",
    title: "Calendar",
    subtitle: "Configure your calendar view, reminders, weekends, and extra time zones.",
    tint: "red",
    iconName: "calendar",
    keywords: ["events", "reminders", "timezone", "time zones", "ics", "weekends", "week numbers", "declined"],
    controls: [
      { label: "Default calendar view", keywords: ["day", "week", "month", "year"] },
      { label: "Event reminders", keywords: ["alert", "minutes before"] },
      { label: "Show weekends & week numbers", keywords: ["saturday", "sunday", "declined"] },
      { label: "Extra time zones", keywords: ["utc", "london", "tokyo", "new york", "gutter"] },
    ],
  },
  {
    id: "notifications",
    group: "core",
    title: "Notifications",
    subtitle: "Control desktop toasts, quiet hours, VIP filters, and alert sounds.",
    tint: "red",
    iconName: "bell",
    keywords: ["alerts", "toast", "winrt", "sound", "pause", "quiet", "vip", "burst"],
    controls: [
      { label: "Desktop notifications", keywords: ["toasts", "new mail alerts", "inline reply"] },
      { label: "Pause alerts", keywords: ["snooze", "quiet hours", "1 hour"] },
      { label: "Notification sound", keywords: ["chime", "audio"] },
      { label: "Burst collapse threshold", keywords: ["summary toast", "batch"] },
      { label: "Test notification", keywords: ["preview", "send test"] },
    ],
  },
  {
    id: "notch_actions",
    group: "core",
    title: "Notch Actions",
    subtitle: "Quick notification HUD and action buttons that stay quiet when you are busy.",
    tint: "indigo",
    iconName: "panel-top",
    keywords: ["hud", "quick actions", "dnd", "do not disturb", "fullscreen", "call", "microphone", "camera", "presenting"],
    controls: [
      { label: "Enable Notch HUD & Quick Actions", keywords: ["pill", "top bar", "hover"] },
      { label: "Buttons that fit the email", keywords: ["smart", "otp", "newsletter"] },
      { label: "3 Quick Action slots", keywords: ["archive", "mark read", "delete", "star", "snooze"] },
      { label: "Quiet while presenting / fullscreen / on a call", keywords: ["mic", "cam", "dnd", "focus assist"] },
    ],
  },
  {
    id: "menu_bar",
    group: "core",
    title: "Menu Bar",
    subtitle: "Keep Poolb Mail in the Windows system tray with unread counts and quick access.",
    tint: "blue",
    iconName: "app-window",
    keywords: ["system tray", "tray", "badge", "minimize", "close", "global hotkey", "waiting on you"],
    controls: [
      { label: "Show in system tray", keywords: ["notification area", "tray icon"] },
      { label: "Minimize to tray on close", keywords: ["background", "keep running"] },
      { label: "Tray icon style & unread badge", keywords: ["monochrome", "important only", "count"] },
      { label: "Global hotkey", keywords: ["ctrl+alt+p", "quick open"] },
    ],
  },
  {
    id: "security",
    group: "core",
    title: "Security",
    subtitle: "Block tracking pixels, isolate remote images, and keep credentials in Windows Credential Manager.",
    tint: "teal",
    iconName: "shield-check",
    keywords: ["privacy", "remote images", "trackers", "pixel", "phishing", "spf", "dkim", "dmarc", "credential manager", "ssrf", "utm"],
    controls: [
      { label: "Always load remote images", keywords: ["block", "proxy", "poolb-proxy"] },
      { label: "Tracker pixel shield", keywords: ["1x1", "spy", "analytics"] },
      { label: "Strip URL tracking parameters", keywords: ["utm", "fbclid", "gclid"] },
      { label: "Phishing link warnings", keywords: ["punycode", "homograph", "mismatch"] },
      { label: "Windows Credential Manager status", keywords: ["dpapi", "keychain", "secrets"] },
    ],
  },

  // -------------------------------------------------------------------------
  // Group 2 — Intelligence & Automation (8 sections)
  // -------------------------------------------------------------------------
  {
    id: "ai",
    group: "intelligence",
    title: "AI",
    subtitle: "Private on-device coordination with your chosen AI provider, keeping OTPs and Trash strictly hidden.",
    tint: "purple",
    iconName: "sparkles",
    keywords: ["assistant", "gemini", "openai", "claude", "otp", "2fa", "trash", "streaming", "model"],
    controls: [
      { label: "Enable AI features", keywords: ["master toggle", "sparkle", "summaries"] },
      { label: "Active AI provider & model", keywords: ["default chat model", "switch"] },
      { label: "OTP / 2FA shield & Trash exclusion", keywords: ["privacy guardrail", "verification code"] },
    ],
  },
  {
    id: "auto_suggest",
    group: "intelligence",
    title: "Auto Suggest Replies",
    subtitle: "Offer three concise reply stances automatically on human emails you have not answered yet.",
    tint: "blue",
    iconName: "message-square-reply",
    keywords: ["smart reply", "suggestions", "chips", "primary", "support", "stance"],
    controls: [
      { label: "Suggest replies automatically", keywords: ["auto", "human mail", "chips"] },
      { label: "Scope (Primary + support emails)", keywords: ["newsletters", "no-reply", "filter"] },
    ],
  },
  {
    id: "ai_providers",
    group: "intelligence",
    title: "AI Providers",
    subtitle: "Connect API keys, local Ollama or LM Studio servers, or your existing CLI coding plans.",
    tint: "indigo",
    iconName: "cpu",
    keywords: ["openai", "anthropic", "claude", "gemini", "xai", "grok", "ollama", "lm studio", "openrouter", "groq", "deepseek", "together", "mistral", "claude code", "codex", "antigravity", "opencode", "fx", "free ai", "acp"],
    controls: [
      { label: "Set Up Free AI (Google Gemini)", keywords: ["free", "aistudio", "wizard"] },
      { label: "HTTP API Providers (OpenAI, Claude, Gemini, Grok)", keywords: ["api key", "test connection"] },
      { label: "Custom OpenAI-Compatible (7 presets)", keywords: ["ollama", "lm studio", "openrouter", "groq", "deepseek", "mistral", "together"] },
      { label: "Local CLI Subscription ACP Agents (6 CLIs)", keywords: ["claude code", "codex", "antigravity", "grok cli", "fx", "opencode"] },
    ],
  },
  {
    id: "ai_memory",
    group: "intelligence",
    title: "AI Memory",
    subtitle: "Learn your greeting, sign-off, and tone locally from Sent mail with TF-IDF retrieval — zero cloud storage.",
    tint: "pink",
    iconName: "brain",
    keywords: ["tfidf", "sent mail", "writing style", "greeting", "sign-off", "forget", "blocklist", "rebuild", "habits"],
    controls: [
      { label: "Learn from my sent mail", keywords: ["enable", "index", "local"] },
      { label: "Past emails to show AI", keywords: ["fewer", "standard", "more", "examples"] },
      { label: "Agentic lookups while writing", keywords: ["search past replies", "style"] },
      { label: "Writing style profile & Top recipients", keywords: ["forget", "blocklist", "learn again"] },
    ],
  },
  {
    id: "email_classifier",
    group: "intelligence",
    title: "Email Classifier",
    subtitle: "Combine instant offline rules with optional batched AI triage across customizable inbox groups.",
    tint: "orange",
    iconName: "filter",
    keywords: ["triage", "jev", "typesafe", "groups", "categories", "sort now", "photos", "minimal"],
    controls: [
      { label: "Sort mail with AI", keywords: ["tier-2", "triage", "classify"] },
      { label: "Classifier backend (Jev / Primary AI / Custom / Local)", keywords: ["typesafe", "provider"] },
      { label: "Triage groups (19 defaults, up to 24)", keywords: ["edit groups", "customers", "bills", "restore defaults"] },
      { label: "Sort Now", keywords: ["reclassify", "batch"] },
    ],
  },
  {
    id: "mcp",
    group: "intelligence",
    title: "MCP",
    subtitle: "Expose Poolb Mail tools safely to external AI apps over loopback 127.0.0.1 with strict capability gates.",
    tint: "teal",
    iconName: "plug",
    keywords: ["model context protocol", "47800", "bearer", "token", "claude desktop", "claude code", "codex", "cursor", "antigravity", "fx", "audit log", "allows sending"],
    controls: [
      { label: "Enable local MCP server (127.0.0.1:47800)", keywords: ["http", "streamable", "port"] },
      { label: "Bearer token (copy / rotate)", keywords: ["secret", "regenerate", "auth"] },
      { label: "Capability matrix (Sending OFF by default)", keywords: ["read", "organize", "draft", "send", "delete", "calendar"] },
      { label: "One-click AI Client Installers (6 apps)", keywords: ["claude desktop", "cursor", "codex", "antigravity", "fx"] },
      { label: "MCP Audit Log", keywords: ["recent activity", "history"] },
    ],
  },
  {
    id: "command_line",
    group: "intelligence",
    title: "Command Line",
    subtitle: "Script and inspect your inbox from PowerShell or terminal via the native poolb CLI.",
    tint: "gray",
    iconName: "terminal",
    keywords: ["cli", "poolb", "powershell", "path", "named pipe", "ipc", "token", "permissions"],
    controls: [
      { label: "Enable CLI IPC", keywords: ["terminal", "command line"] },
      { label: "Add poolb to Windows PATH", keywords: ["install", "shim", "bin"] },
      { label: "CLI permissions & token", keywords: ["capabilities", "copy", "rotate"] },
    ],
  },
  {
    id: "ask_ai",
    group: "intelligence",
    title: "Ask AI",
    subtitle: "Customize the Ask AI panel, rewrite styles, answer length, instructions, and quick prompt starters.",
    tint: "indigo",
    iconName: "wand-sparkles",
    keywords: ["chat", "starters", "greeting", "rewrite", "shorter", "friendlier", "formal", "proofread", "instructions", "follow-ups", "wide", "window"],
    controls: [
      { label: "Open Ask AI in Main vs Separate Window", keywords: ["floating", "always on top", "sidebar"] },
      { label: "Answer length & Follow-ups", keywords: ["short", "balanced", "detailed", "open email"] },
      { label: "Custom instructions", keywords: ["system prompt", "preferences"] },
      { label: "5 Inline Compose Rewrite Styles", keywords: ["sound like me", "shorter", "friendlier", "formal", "grammar"] },
      { label: "Greeting & 4 Quick Prompt Starters", keywords: ["needs reply", "catch up", "urgent", "newsletters"] },
    ],
  },

  // -------------------------------------------------------------------------
  // Group 3 — Interface & Reading (11 sections)
  // -------------------------------------------------------------------------
  {
    id: "layout",
    group: "interface",
    title: "Layout",
    subtitle: "Switch between four workspace layouts, list density, and activity rail shortcuts.",
    tint: "teal",
    iconName: "layout-panel-left",
    keywords: ["panels", "wide", "spark", "minimal", "density", "compact", "roomy", "rail", "account bar", "shortcuts"],
    controls: [
      { label: "Layout Mode (Panels, Wide, Spark, Minimal)", keywords: ["view", "columns", "calm home"] },
      { label: "Message Density", keywords: ["compact", "standard", "roomy"] },
      { label: "Activity Rail & Top Bar shortcuts", keywords: ["calendar", "contacts", "notes", "bookmarks", "badges"] },
    ],
  },
  {
    id: "sidebar",
    group: "interface",
    title: "Sidebar",
    subtitle: "Reorder mailboxes, control per-account nesting, and customize account colors.",
    tint: "purple",
    iconName: "panel-left",
    keywords: ["mailboxes", "order", "all inboxes", "color line", "picture", "account header"],
    controls: [
      { label: "Show account at top of sidebar", keywords: ["header", "copy address"] },
      { label: "Standard Mailboxes order & visibility", keywords: ["inbox", "drafts", "sent", "archive", "snoozed"] },
      { label: "Account colors in message list", keywords: ["stripe", "palette"] },
    ],
  },
  {
    id: "inbox_tabs",
    group: "interface",
    title: "Inbox Tabs",
    subtitle: "Split your Inbox into Primary, Updates, Promotions, Social, and custom label tabs.",
    tint: "blue",
    iconName: "columns-3",
    keywords: ["primary", "updates", "promotions", "social", "all tab", "custom tabs", "categories"],
    controls: [
      { label: "Split Inbox into tabs", keywords: ["enable", "category pills"] },
      { label: "Default tabs (Primary, Updates, Promotions, Social)", keywords: ["toggle", "all tab"] },
      { label: "Custom label-backed tabs", keywords: ["new tab", "labels"] },
    ],
  },
  {
    id: "appearance",
    group: "interface",
    title: "Appearance",
    subtitle: "Fine-tune Dark or Light themes, accents, Windows 11 vibrancy, and all five surface colors.",
    tint: "indigo",
    iconName: "palette",
    keywords: ["theme", "dark", "light", "system", "accent", "multicolour", "surfaces", "mica", "acrylic", "vibrancy", "contrast", "wcag", "fix", "zoom"],
    controls: [
      { label: "Theme (Dark / Light / System)", keywords: ["color mode", "auto"] },
      { label: "Accent Color (10 presets + custom hex)", keywords: ["multicolour", "blue", "purple", "pink", "graphite"] },
      { label: "Windows 11 Vibrancy (Mica / Mica Alt / Acrylic)", keywords: ["backdrop", "opaque", "dwm"] },
      { label: "5 Per-Surface Colors & WCAG Contrast Fix", keywords: ["frame", "sidebar", "list", "reader", "assistant", "hard to read"] },
    ],
  },
  {
    id: "font",
    group: "interface",
    title: "Font",
    subtitle: "Choose your reading typeface and adjust app zoom, UI text size, and email body scale.",
    tint: "gray",
    iconName: "type",
    keywords: ["typeface", "inter", "georgia", "rounded", "monospace", "zoom", "text scale", "email scale"],
    controls: [
      { label: "Application typeface (8 fonts)", keywords: ["inter", "serif", "monospaced", "avenir"] },
      { label: "App Zoom (80%–160%)", keywords: ["ctrl+=", "magnify"] },
      { label: "UI Text Scale & Email Text Scale", keywords: ["size", "readable", "200%"] },
    ],
  },
  {
    id: "app_icon",
    group: "interface",
    title: "App Icon",
    subtitle: "Pick from nine original Poolb Mail taskbar and window icon finishes.",
    tint: "blue",
    iconName: "sparkles-icon",
    keywords: ["taskbar", "logo", "classic", "tinted", "leather", "blueprint", "cloud", "chrome", "comic", "airmail", "bold"],
    controls: [
      { label: "Taskbar icon style (9 variants)", keywords: ["restore default", "icon"] },
    ],
  },
  {
    id: "reading",
    group: "interface",
    title: "Reading",
    subtitle: "Configure OKLab dark-mode emails, mark-as-read timing, threading, and message list previews.",
    tint: "blue",
    iconName: "book-open",
    keywords: ["dark mode", "oklab", "mark as read", "delay", "threading", "conversations", "auto-advance", "preview lines", "alignment", "avatars"],
    controls: [
      { label: "Dark mode for emails (OKLab transform)", keywords: ["recolor", "invert", "legible"] },
      { label: "Mark as read delay", keywords: ["immediately", "1s", "3s", "5s", "manual"] },
      { label: "Group conversations & Newest first", keywords: ["threads", "order"] },
      { label: "After removing a message", keywords: ["auto-advance", "next", "previous", "back to list"] },
      { label: "Message preview lines & Reader alignment", keywords: ["0-4 lines", "center", "left", "sender pictures"] },
    ],
  },
  {
    id: "composing",
    group: "interface",
    title: "Composing",
    subtitle: "Set your default sending account, reply window style, Undo Send window, and follow-up nudges.",
    tint: "green",
    iconName: "pen-line",
    keywords: ["reply", "undo send", "attachment reminder", "follow-ups", "waiting for reply", "send later", "default account"],
    controls: [
      { label: "Default account for new emails", keywords: ["from", "last used"] },
      { label: "Open replies inline or in separate window", keywords: ["compose window"] },
      { label: "Undo Send delay (0–30s)", keywords: ["cancel", "outbox"] },
      { label: "Forgotten attachment reminder", keywords: ["keywords", "attached"] },
      { label: "Follow-up reminders (Waiting for Reply)", keywords: ["days", "nudge"] },
    ],
  },
  {
    id: "signatures",
    group: "interface",
    title: "Signatures",
    subtitle: "Create rich text or HTML signatures and assign defaults per account for new mail and replies.",
    tint: "brown",
    iconName: "signature",
    keywords: ["sign off", "html", "dash separator", "per-account", "white background"],
    controls: [
      { label: "Put \"-- \" separator above signature", keywords: ["rfc", "dashes"] },
      { label: "Signature editor (Rich / HTML / Light preview)", keywords: ["new", "delete", "rename"] },
      { label: "Default signature per account", keywords: ["new emails", "replies"] },
    ],
  },
  {
    id: "templates",
    group: "interface",
    title: "Templates",
    subtitle: "Save reusable messages with {{variables}} for fast replies and repeated outreach.",
    tint: "teal",
    iconName: "file-text",
    keywords: ["snippets", "canned", "variables", "subject", "reusable", "compose"],
    controls: [
      { label: "Email templates library", keywords: ["add", "duplicate", "delete", "variables"] },
    ],
  },
  {
    id: "translation",
    group: "interface",
    title: "Translation",
    subtitle: "Translate emails 100% offline with Mozilla Bergamot neural packs, with optional AI fallback.",
    tint: "blue",
    iconName: "languages",
    keywords: ["bergamot", "offline", "language packs", "auto-detect", "target language", "ai fallback", "translate"],
    controls: [
      { label: "Target language", keywords: ["default language", "auto-detect"] },
      { label: "Offline Bergamot language packs", keywords: ["download", "remove", "local"] },
      { label: "AI translation fallback", keywords: ["llm", "rare languages"] },
    ],
  },

  // -------------------------------------------------------------------------
  // Group 4 — Organization & Input (5 sections)
  // -------------------------------------------------------------------------
  {
    id: "rules",
    group: "organization",
    title: "Rules",
    subtitle: "Automate incoming mail with 12-field conditions, AI natural-language authoring, and 200-entry undo.",
    tint: "orange",
    iconName: "git-branch",
    keywords: ["filters", "automation", "ai rule", "conditions", "actions", "undo log", "run now", "loop protection", "forward", "auto-reply"],
    controls: [
      { label: "AI Rule Writer (natural language)", keywords: ["describe", "generate", "edit"] },
      { label: "Visual Rule Builder (12 fields / 12 actions)", keywords: ["from", "subject", "regex", "move", "label", "archive"] },
      { label: "Loop protection guardrails", keywords: ["noreply", "auto-submitted", "rate limit"] },
      { label: "Rule Undo Log (last 200 executions)", keywords: ["reverse", "history", "activity"] },
    ],
  },
  {
    id: "labels",
    group: "organization",
    title: "Labels",
    subtitle: "Organize threads with seven built-in colored labels and unlimited custom tags.",
    tint: "pink",
    iconName: "tag",
    keywords: ["tags", "waiting for reply", "receipts", "promotions", "security", "social", "updates", "newsletters", "auto-label", "colors"],
    controls: [
      { label: "Auto-label new mail", keywords: ["local classifier", "automatic"] },
      { label: "Show labels in message list & sidebar", keywords: ["visibility", "pills"] },
      { label: "7 Default Labels & Custom Labels CRUD", keywords: ["color", "icon", "create"] },
    ],
  },
  {
    id: "folders",
    group: "organization",
    title: "Folders",
    subtitle: "Manage IMAP/Graph folders, sidebar visibility, and dynamic Smart Search Folders.",
    tint: "cyan",
    iconName: "folder",
    keywords: ["imap", "smart folders", "search folders", "sidebar", "create folder", "mapping"],
    controls: [
      { label: "Show Folders in sidebar", keywords: ["visibility"] },
      { label: "Account Folders manager", keywords: ["search", "new folder", "batch", "delete"] },
      { label: "Smart Search Folders", keywords: ["saved query", "dynamic", "unread", "attachments"] },
    ],
  },
  {
    id: "swipe_hover",
    group: "organization",
    title: "Swipe & Hover",
    subtitle: "Assign quick actions to two-finger trackpad swipes and message row hover buttons.",
    tint: "indigo",
    iconName: "move-horizontal",
    keywords: ["gestures", "trackpad", "swipe left", "swipe right", "full swipe", "hover actions", "move folder"],
    controls: [
      { label: "Swipe Right (Full & Second action)", keywords: ["toggle read", "snooze", "star"] },
      { label: "Swipe Left (Full & Second action)", keywords: ["archive", "delete", "junk"] },
      { label: "Hover Quick Actions (3 slots)", keywords: ["buttons on hover", "restore defaults"] },
    ],
  },
  {
    id: "shortcuts",
    group: "organization",
    title: "Keyboard Shortcuts",
    subtitle: "Switch between Poolb, Apple Mail, Gmail, or Superhuman presets, or record custom bindings.",
    tint: "gray",
    iconName: "keyboard",
    keywords: ["hotkeys", "keybindings", "apple mail", "gmail", "superhuman", "record", "preset", "ctrl+k"],
    controls: [
      { label: "Shortcut Preset (Poolb / Apple Mail / Gmail / Superhuman)", keywords: ["switch", "restore defaults"] },
      { label: "24 Customizable Action Bindings", keywords: ["record", "compose", "triage", "navigation"] },
      { label: "Always Available Reserved Shortcuts", keywords: ["ctrl+z", "ctrl+,", "alt+left"] },
    ],
  },

  // -------------------------------------------------------------------------
  // Group 5 — Data, Sync & System (8 sections)
  // -------------------------------------------------------------------------
  {
    id: "storage",
    group: "system",
    title: "Storage",
    subtitle: "Monitor SQLite WAL database size, content-addressed blob cache, and local retention.",
    tint: "gray",
    iconName: "hard-drive",
    keywords: ["disk", "cache", "sqlite", "wal", "blobs", "cas", "retention", "vacuum", "optimize", "clear cache"],
    controls: [
      { label: "Database & CAS Blob Cache footprint", keywords: ["bytes", "mb", "per-account"] },
      { label: "Keep mail locally for", keywords: ["30 days", "90 days", "1 year", "everything"] },
      { label: "Vacuum / Optimize & Clear local cache", keywords: ["compact", "prune"] },
    ],
  },
  {
    id: "backup",
    group: "system",
    title: "Backup",
    subtitle: "Create Argon2id + AES-256-GCM encrypted .poolbbackup archives with optional recovery keys.",
    tint: "blue",
    iconName: "archive",
    keywords: ["export", "poolbbackup", "argon2id", "aes-256-gcm", "passphrase", "recovery key", "schedule", "attachments"],
    controls: [
      { label: "Create encrypted .poolbbackup", keywords: ["passphrase", "strength", "recovery key", "back up now"] },
      { label: "Include attachments & opt-in credentials", keywords: ["blobs", "secrets"] },
      { label: "Automatic backup schedule & retention", keywords: ["daily", "weekly", "keep last 30"] },
    ],
  },
  {
    id: "restore",
    group: "system",
    title: "Restore",
    subtitle: "Restore an encrypted .poolbbackup archive or migrate read-only from a legacy .bloopbackup file.",
    tint: "orange",
    iconName: "rotate-ccw",
    keywords: ["import", "bloopbackup", "poolbbackup", "migrate", "undo restore", "recovery key"],
    controls: [
      { label: "Restore .poolbbackup archive", keywords: ["poolb1", "decrypt"] },
      { label: "Import legacy .bloopbackup (read-only)", keywords: ["migration", "pbkdf2"] },
      { label: "Undo last restore", keywords: ["safety net", "rollback"] },
    ],
  },
  {
    id: "devices",
    group: "system",
    title: "Devices",
    subtitle: "Manage paired computers synced directly over encrypted peer-to-peer LAN Noise channels.",
    tint: "teal",
    iconName: "monitor-smartphone",
    keywords: ["lan", "sync", "noise", "paired", "revoke", "peer-to-peer", "mdns"],
    controls: [
      { label: "Peer-to-peer LAN Sync toggle", keywords: ["enable", "device name"] },
      { label: "Paired devices list & Revoke", keywords: ["remove", "last synced"] },
    ],
  },
  {
    id: "link_device",
    group: "system",
    title: "Link Device",
    subtitle: "Pair another device on your local network using a QR code or 6-digit verification code.",
    tint: "green",
    iconName: "qr-code",
    keywords: ["qr", "pair", "6-digit", "sas", "nearby", "mdns", "invite code"],
    controls: [
      { label: "Show QR Code & 6-digit pairing code", keywords: ["scan", "sas", "regenerate"] },
      { label: "Find Nearby (LAN mDNS discovery)", keywords: ["local network", "discover"] },
      { label: "Enter Code manually", keywords: ["join", "invite"] },
    ],
  },
  {
    id: "software_update",
    group: "system",
    title: "Software Update",
    subtitle: "Stay current with signed GitHub Releases on Stable or Beta channels.",
    tint: "gray",
    iconName: "refresh-cw",
    keywords: ["updates", "version", "channel", "stable", "beta", "pre-release", "github", "releases", "sha256", "manifest", "check now", "auto-update", "download", "install"],
    controls: [
      { label: "Check for Updates", keywords: ["version", "download", "install", "github"] },
      { label: "Update channel (Stable / Beta / Pre-release)", keywords: ["release", "pre-release"] },
      { label: "Release notes & SHA-256 verification", keywords: ["changelog", "signed", "manifest"] },
      { label: "Automatic update checks & installs", keywords: ["background", "startup"] },
    ],
  },
  {
    id: "about",
    group: "system",
    title: "About",
    subtitle: "Open-source Poolb Mail built in pure Rust + Tauri v2 for speed, security, and local privacy.",
    tint: "indigo",
    iconName: "info",
    keywords: ["version", "open source", "mit", "rust", "tauri", "credits", "licenses", "repository", "website"],
    controls: [
      { label: "Poolb Mail version & Rust + Tauri v2 stack", keywords: ["performance", "sqlite", "ammonia"] },
      { label: "Open-source licenses & links", keywords: ["mit", "github", "docs"] },
    ],
  },
  {
    id: "diagnostics",
    group: "system",
    title: "Diagnostics",
    subtitle: "Inspect live Rust core health metrics, test connections, and export PII-redacted logs.",
    tint: "green",
    iconName: "stethoscope",
    keywords: ["logs", "health", "ram", "sqlite", "wal", "fts5", "redact", "pii", "debug", "export", "support"],
    controls: [
      { label: "Live Rust core telemetry (RAM / WAL / FTS5)", keywords: ["metrics", "status", "connection health"] },
      { label: "PII-redacted diagnostic report", keywords: ["copy", "export", "refresh", "verbose"] },
    ],
  },
];

export const SECTION_BY_ID: Record<SettingsSectionId, SettingsSectionMeta> =
  SETTINGS_SECTIONS.reduce(
    (acc, sec) => {
      acc[sec.id] = sec;
      return acc;
    },
    {} as Record<SettingsSectionId, SettingsSectionMeta>
  );

export interface SettingsSearchHit {
  section: SettingsSectionMeta;
  score: number;
  matchedControls: string[];
}

/**
 * Fast client-side fuzzy/substring search across all 40 sections and every indexed control.
 */
export function searchSettingsSections(query: string): SettingsSearchHit[] {
  const q = query.trim().toLowerCase();
  if (!q) {
    return SETTINGS_SECTIONS.map((section) => ({
      section,
      score: 1,
      matchedControls: [],
    }));
  }

  const tokens = q.split(/\s+/).filter(Boolean);
  const hits: SettingsSearchHit[] = [];

  for (const section of SETTINGS_SECTIONS) {
    const titleLower = section.title.toLowerCase();
    const subLower = section.subtitle.toLowerCase();
    const kwJoined = section.keywords.join(" ").toLowerCase();

    let score = 0;
    const matchedControls: string[] = [];

    if (titleLower === q) score += 120;
    else if (titleLower.startsWith(q)) score += 90;
    else if (titleLower.includes(q)) score += 65;

    if (subLower.includes(q)) score += 30;
    if (kwJoined.includes(q)) score += 40;

    // Fuzzy subsequence check on title
    if (score === 0 && isSubsequence(q, titleLower)) {
      score += 25;
    }

    // Match individual controls
    for (const ctrl of section.controls) {
      const ctrlHaystack = `${ctrl.label} ${ctrl.keywords.join(" ")}`.toLowerCase();
      if (ctrlHaystack.includes(q) || tokens.every((t) => ctrlHaystack.includes(t))) {
        matchedControls.push(ctrl.label);
        score += 35;
      }
    }

    // Multi-token check across full section text
    if (score === 0 && tokens.length > 1) {
      const allText = `${titleLower} ${subLower} ${kwJoined} ${section.controls
        .map((c) => `${c.label} ${c.keywords.join(" ")}`)
        .join(" ")
        .toLowerCase()}`;
      if (tokens.every((t) => allText.includes(t))) {
        score += 28;
      }
    }

    if (score > 0) {
      hits.push({ section, score, matchedControls });
    }
  }

  return hits.sort((a, b) => b.score - a.score);
}

function isSubsequence(needle: string, haystack: string): boolean {
  let ni = 0;
  for (let hi = 0; hi < haystack.length && ni < needle.length; hi += 1) {
    if (haystack[hi] === needle[ni]) ni += 1;
  }
  return ni === needle.length;
}
