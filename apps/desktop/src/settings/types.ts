import type {
  AboutInfo,
  AiCustomPresetInfo,
  AiProviderInfoResponse,
  AiProviderKind,
  AppAccent,
  AppFontChoice,
  AppIconVariant,
  AppSettings,
  Calendar,
  DiagnosticsReportResponse,
  EmailTemplate,
  Folder,
  LabelColor,
  LanguagePack,
  MailAccount,
  MailLabel,
  MailRule,
  McpAuditEntry,
  McpClientInstallStatus,
  McpClientInstallTarget,
  McpServerStatusResponse,
  PaletteColor,
  RuleUndoEntry,
  SavedSignature,
  SearchFolder,
  ShortcutAction,
  ShortcutPreset,
  StorageStats,
  TriageGroup,
  UpdateChannel,
  Workspace,
  WritingStyleProfile,
} from "../lib/bindings";
import type {
  LaunchAtLoginStatus,
  StagedUpdateInfo,
  UpdateCheckResult,
  UpdateInstallResponse,
} from "../lib/transport";
import type { UpdateUiState } from "../stores/useAppStore";

export type SettingsSectionId =
  // Group 1: Core
  | "general"
  | "accounts"
  | "workspaces"
  | "calendar"
  | "notifications"
  | "notch_actions"
  | "menu_bar"
  | "security"
  // Group 2: Intelligence & Automation
  | "ai"
  | "auto_suggest"
  | "ai_providers"
  | "ai_memory"
  | "email_classifier"
  | "mcp"
  | "command_line"
  | "ask_ai"
  // Group 3: Interface & Reading
  | "layout"
  | "sidebar"
  | "inbox_tabs"
  | "appearance"
  | "font"
  | "app_icon"
  | "reading"
  | "composing"
  | "signatures"
  | "templates"
  | "translation"
  // Group 4: Organization & Input
  | "rules"
  | "labels"
  | "folders"
  | "swipe_hover"
  | "shortcuts"
  // Group 5: Data, Sync & System
  | "storage"
  | "backup"
  | "restore"
  | "devices"
  | "link_device"
  | "software_update"
  | "about"
  | "diagnostics";

export type SettingsGroupId =
  | "core"
  | "intelligence"
  | "interface"
  | "organization"
  | "system";

export interface SettingsControlIndexItem {
  label: string;
  keywords: string[];
}

export interface SettingsSectionMeta {
  id: SettingsSectionId;
  group: SettingsGroupId;
  title: string;
  subtitle: string;
  tint: PaletteColor;
  iconName: string;
  keywords: string[];
  controls: SettingsControlIndexItem[];
}

export interface SettingsNavEntry {
  section: SettingsSectionId;
  accountId?: string;
}

export interface SettingsContextValue {
  settings: AppSettings;
  updateSettings: (updater: (prev: AppSettings) => AppSettings) => void;
  patchSettings: <K extends keyof AppSettings>(
    key: K,
    patch: Partial<AppSettings[K]>
  ) => void;
  activeSection: SettingsSectionId;
  activeAccountId: string | null;
  navigate: (section: SettingsSectionId, accountId?: string) => void;
  openAddAccount: () => void;
  openWelcomeTour: () => void;
  openComposeWithText: (subject: string, body: string) => void;
  closeSettings: () => void;
  showToast: (message: string, tone?: "info" | "success" | "warning" | "error") => void;

  // Domain entities & collections
  accounts: MailAccount[];
  updateAccount: (accountId: string, patch: Partial<MailAccount>) => void;
  removeAccount: (accountId: string) => void;
  syncAccount: (accountId?: string) => Promise<void>;
  testAccountConnection: (
    accountId: string,
    override?: {
      imapHost?: string;
      imapPort?: number;
      imapTls?: MailAccount["imapTls"];
      smtpHost?: string;
      smtpPort?: number;
      smtpTls?: MailAccount["smtpTls"];
      username?: string;
      password?: string | null;
    }
  ) => Promise<{ ok: boolean; detail: string }>;

  workspaces: Workspace[];
  saveWorkspace: (ws: Workspace) => void;
  deleteWorkspace: (workspaceId: string) => void;
  reorderWorkspace: (workspaceId: string, direction: "up" | "down") => void;

  calendars: Calendar[];
  labels: MailLabel[];
  saveLabel: (label: MailLabel) => void;
  deleteLabel: (key: string) => void;

  folders: Folder[];
  updateFolder: (folderId: string, patch: Partial<Folder>) => void;
  createFolder: (accountId: string, name: string) => void;
  deleteFolder: (folderId: string) => void;

  searchFolders: SearchFolder[];
  saveSearchFolder: (sf: SearchFolder) => void;
  deleteSearchFolder: (id: string) => void;

  signatures: SavedSignature[];
  saveSignature: (sig: SavedSignature) => void;
  deleteSignature: (id: string) => void;

  templates: EmailTemplate[];
  saveTemplate: (tpl: EmailTemplate) => void;
  deleteTemplate: (id: string) => void;

  rules: MailRule[];
  saveRule: (rule: MailRule) => void;
  deleteRule: (id: string) => void;
  reorderRule: (id: string, direction: "up" | "down") => void;
  runRuleNow: (ruleId: string) => Promise<{ matchedCount: number }>;
  authorRuleWithAi: (prompt: string, existing: MailRule | null) => Promise<MailRule>;
  ruleUndoLog: RuleUndoEntry[];
  undoRuleExecution: (entryId: string) => void;

  // Intelligence & Integrations state
  aiProviders: AiProviderInfoResponse[];
  saveAiApiKey: (
    provider: AiProviderKind,
    apiKey: string,
    customBaseUrl?: string | null,
    customName?: string | null
  ) => Promise<{ ok: boolean; error?: string }>;
  removeAiApiKey: (provider: AiProviderKind) => void;
  testAiProvider: (provider: AiProviderKind) => Promise<{ ok: boolean; detail: string }>;

  writingProfile: WritingStyleProfile;
  rebuildAiMemory: () => Promise<void>;
  forgetAllAiMemory: () => void;
  forgetRecipientMemory: (email: string) => void;
  allowRecipientMemory: (email: string) => void;

  classifierProgress: { running: boolean; processed: number; total: number };
  startClassifyInbox: () => void;
  stopClassifyInbox: () => void;

  mcpStatus: McpServerStatusResponse;
  mcpClients: McpClientInstallStatus[];
  mcpAuditLog: McpAuditEntry[];
  rotateMcpToken: () => Promise<string>;
  copyMcpToken: () => Promise<string>;
  toggleMcpClientInstall: (target: McpClientInstallTarget, install: boolean) => Promise<void>;

  cliTokenPreview: string;
  rotateCliToken: () => Promise<string>;
  copyCliToken: () => Promise<string>;
  installCliPath: () => Promise<boolean>;

  // Translation
  languagePacks: LanguagePack[];
  downloadLanguagePack: (code: string) => void;
  removeLanguagePack: (code: string) => void;

  // Storage, Backup, Restore, Diagnostics, About
  storageStats: StorageStats;
  clearAccountCache: (accountId?: string) => Promise<void>;
  vacuumDatabase: () => Promise<void>;
  createBackup: (opts: {
    destinationPath: string;
    passphrase: string;
    includeAttachments: boolean;
    includeCredentialsOptIn: boolean;
    generateRecoveryKey: boolean;
  }) => Promise<{ filePath: string; sizeBytes: number; recoveryKey: string | null }>;
  restoreBackup: (opts: {
    sourcePath: string;
    passphraseOrRecoveryKey: string;
    format: "poolb1" | "legacy_pbkdf2";
  }) => Promise<{ ok: boolean; message: string }>;

  diagnostics: DiagnosticsReportResponse;
  refreshDiagnostics: () => Promise<void>;
  about: AboutInfo;

  // Updater, Autostart, Notifications & LAN Pairing
  updateState: UpdateUiState;
  checkForUpdates: (opts?: {
    channel?: UpdateChannel;
    includePrerelease?: boolean;
    silent?: boolean;
  }) => Promise<UpdateCheckResult>;
  prepareUpdate: (opts?: { background?: boolean }) => Promise<StagedUpdateInfo | null>;
  applyUpdateAndRestart: () => Promise<UpdateInstallResponse | null>;
  downloadAndInstallUpdate: (silent?: boolean) => Promise<UpdateInstallResponse | null>;
  getLaunchAtLogin: () => Promise<LaunchAtLoginStatus>;
  setLaunchAtLogin: (enabled: boolean, startMinimized?: boolean) => Promise<LaunchAtLoginStatus>;
  sendTestNotification: () => Promise<void>;
  startDevicePairing: () => Promise<{ code: string; qrPayload: string; expiresAt: number }>;
  removePairedDevice: (deviceId: string) => Promise<void>;
}

// ---------------------------------------------------------------------------
// Visual Palette & Design Constants (100% aligned with spec-ui.md)
// ---------------------------------------------------------------------------

export const PALETTE_HEX: Record<PaletteColor, string> = {
  blue: "#0A84FF",
  purple: "#BF5AF2",
  pink: "#FF375F",
  green: "#30D158",
  red: "#FF453A",
  orange: "#FF9F0A",
  yellow: "#FFD60A",
  indigo: "#5E5CE6",
  teal: "#40CBE0",
  mint: "#66D4CF",
  cyan: "#64D2FF",
  brown: "#AC8E68",
  gray: "#8E8E93",
};

export const LABEL_COLOR_HEX: Record<LabelColor, string> = {
  coral: "#E8564A",
  orange: "#ED731A",
  amber: "#D69900",
  green: "#339E4D",
  teal: "#0D999E",
  blue: "#2973EB",
  indigo: "#5B5CE6",
  violet: "#8C52DB",
  rose: "#E33D6B",
  slate: "#7C8594",
};

export const AVATAR_PALETTE = [
  "#0A84FF",
  "#BF5AF2",
  "#FF375F",
  "#FF9F0A",
  "#40C8E0",
  "#5E5CE6",
  "#30D158",
  "#FF453A",
  "#64D2FF",
  "#AC8E68",
] as const;

export const APP_ACCENT_PRESETS: Array<{
  id: AppAccent;
  label: string;
  hex: string | null;
}> = [
  { id: "multicolour", label: "Multicolour", hex: null },
  { id: "blue", label: "Blue", hex: "#007AFF" },
  { id: "purple", label: "Purple", hex: "#A64FA8" },
  { id: "pink", label: "Pink", hex: "#F74F9E" },
  { id: "red", label: "Red", hex: "#FF5257" },
  { id: "orange", label: "Orange", hex: "#F7821C" },
  { id: "yellow", label: "Yellow", hex: "#FFC700" },
  { id: "green", label: "Green", hex: "#61BA45" },
  { id: "graphite", label: "Graphite", hex: "#8C8C8C" },
  { id: "custom", label: "Custom", hex: null },
];

export const APP_FONT_CHOICES: Array<{
  id: AppFontChoice;
  label: string;
  family: string;
  sample: string;
}> = [
  {
    id: "system",
    label: "System (Inter)",
    family: '"Inter", "Segoe UI Variable Text", "Segoe UI", sans-serif',
    sample: "Crisp neutral UI clarity",
  },
  {
    id: "rounded",
    label: "Rounded",
    family: '"Segoe UI Variable", "Nunito", "Arial Rounded MT Bold", sans-serif',
    sample: "Friendly softened letterforms",
  },
  {
    id: "serif",
    label: "Editorial Serif",
    family: 'Georgia, "Times New Roman", serif',
    sample: "Warm bookish reading rhythm",
  },
  {
    id: "monospaced",
    label: "Monospaced",
    family: '"Cascadia Mono", Consolas, "Courier New", monospace',
    sample: "Fixed-width technical precision",
  },
  {
    id: "avenir_next",
    label: "Avenir Next",
    family: '"Avenir Next", "Inter", "Segoe UI", sans-serif',
    sample: "Geometric humanist proportions",
  },
  {
    id: "helvetica_neue",
    label: "Helvetica Neue",
    family: '"Helvetica Neue", Helvetica, Arial, sans-serif',
    sample: "Classic Swiss neo-grotesque",
  },
  {
    id: "gill_sans",
    label: "Gill Sans",
    family: '"Gill Sans", "Gill Sans MT", Calibri, sans-serif',
    sample: "Clean British humanist sans",
  },
  {
    id: "georgia",
    label: "Georgia",
    family: "Georgia, serif",
    sample: "High-legibility screen serif",
  },
];

export const APP_ICON_VARIANTS: Array<{
  id: AppIconVariant;
  label: string;
  bg: string;
  fg: string;
  border: string;
  detail: string;
}> = [
  { id: "classic", label: "Obsidian", bg: "#0B0B0C", fg: "#FFFFFF", border: "rgba(255,255,255,0.18)", detail: "White on black" },
  { id: "tinted", label: "Electric Blue", bg: "linear-gradient(160deg, #4F72FF, #3E62FF)", fg: "#FFFFFF", border: "rgba(255,255,255,0.28)", detail: "Brand blue" },
  { id: "cloud", label: "Monochrome", bg: "#FFFFFF", fg: "#0B0B0C", border: "rgba(11,11,12,0.14)", detail: "Black on white" },
  { id: "blueprint", label: "Blueprint", bg: "linear-gradient(160deg, #16398C, #0B1F54)", fg: "#D9E8FF", border: "rgba(217,232,255,0.32)", detail: "Drafting blue" },
  { id: "chrome", label: "Chrome", bg: "linear-gradient(160deg, #D0D4DC, #6F7682)", fg: "#0B0B0C", border: "rgba(255,255,255,0.5)", detail: "Brushed metal" },
  { id: "leather", label: "Leather", bg: "linear-gradient(160deg, #6E472B, #3B2314)", fg: "#F5DEC4", border: "rgba(245,222,196,0.25)", detail: "Warm saddle" },
  { id: "comic", label: "Solar", bg: "linear-gradient(160deg, #FFD60A, #FF9F0A)", fg: "#0B0B0C", border: "#0B0B0C", detail: "High contrast" },
  { id: "airmail", label: "Airmail", bg: "repeating-linear-gradient(135deg, #E53E3E 0 6px, #FFFFFF 6px 12px, #3E62FF 12px 18px, #FFFFFF 18px 24px)", fg: "#0B0B0C", border: "rgba(255,255,255,0.5)", detail: "Par avion" },
  { id: "bold", label: "Midnight Mint", bg: "#0B0B0C", fg: "#5CE6A0", border: "rgba(92,230,160,0.34)", detail: "Status green" },
];

export const AI_CUSTOM_PRESETS: AiCustomPresetInfo[] = [
  { preset: "open_router", displayName: "OpenRouter", baseUrl: "https://openrouter.ai/api/v1", recommendedModel: "openai/gpt-5-mini", keysUrl: "https://openrouter.ai/keys", isLocal: false },
  { preset: "groq", displayName: "Groq", baseUrl: "https://api.groq.com/openai/v1", recommendedModel: "llama-3.3-70b-versatile", keysUrl: "https://console.groq.com/keys", isLocal: false },
  { preset: "together_ai", displayName: "Together AI", baseUrl: "https://api.together.xyz/v1", recommendedModel: "meta-llama/Llama-3.3-70B-Instruct-Turbo", keysUrl: "https://api.together.ai/settings/api-keys", isLocal: false },
  { preset: "deep_seek", displayName: "DeepSeek", baseUrl: "https://api.deepseek.com/v1", recommendedModel: "deepseek-chat", keysUrl: "https://platform.deepseek.com/api_keys", isLocal: false },
  { preset: "mistral", displayName: "Mistral", baseUrl: "https://api.mistral.ai/v1", recommendedModel: "mistral-small-latest", keysUrl: "https://console.mistral.ai/api-keys", isLocal: false },
  { preset: "ollama", displayName: "Ollama", baseUrl: "http://localhost:11434/v1", recommendedModel: null, keysUrl: null, isLocal: true },
  { preset: "lm_studio", displayName: "LM Studio", baseUrl: "http://localhost:1234/v1", recommendedModel: null, keysUrl: null, isLocal: true },
];

export const AI_PROVIDER_META: Record<
  AiProviderKind,
  {
    displayName: string;
    company: string;
    usesApiKey: boolean;
    defaultModel: string;
    keyPlaceholder?: string;
    keysUrl?: string;
    binary?: string;
    installHint?: string;
    tint: PaletteColor;
  }
> = {
  open_ai: { displayName: "OpenAI", company: "OpenAI", usesApiKey: true, defaultModel: "gpt-5-mini", keyPlaceholder: "sk-…", keysUrl: "https://platform.openai.com/api-keys", tint: "green" },
  anthropic: { displayName: "Claude", company: "Anthropic", usesApiKey: true, defaultModel: "claude-haiku-4-5", keyPlaceholder: "sk-ant-…", keysUrl: "https://console.anthropic.com/settings/keys", tint: "orange" },
  gemini: { displayName: "Gemini", company: "Google", usesApiKey: true, defaultModel: "gemini-flash-latest", keyPlaceholder: "AIza…", keysUrl: "https://aistudio.google.com/apikey", tint: "blue" },
  xai: { displayName: "Grok", company: "xAI", usesApiKey: true, defaultModel: "grok-4-1-fast-non-reasoning", keyPlaceholder: "xai-…", keysUrl: "https://console.x.ai", tint: "gray" },
  custom: { displayName: "Custom AI", company: "OpenAI-Compatible", usesApiKey: true, defaultModel: "", keyPlaceholder: "Optional API key", tint: "indigo" },
  claude_code: { displayName: "Claude Code", company: "Anthropic", usesApiKey: false, defaultModel: "haiku", binary: "claude", installHint: "npm i -g @anthropic-ai/claude-code && claude login", tint: "orange" },
  codex: { displayName: "Codex", company: "OpenAI", usesApiKey: false, defaultModel: "default", binary: "codex", installHint: "npm i -g @openai/codex && codex login", tint: "green" },
  antigravity: { displayName: "Antigravity", company: "Google", usesApiKey: false, defaultModel: "default", binary: "agy", installHint: "Install Antigravity CLI (`agy`) and sign in", tint: "purple" },
  grok_cli: { displayName: "Grok CLI", company: "xAI", usesApiKey: false, defaultModel: "default", binary: "grok", installHint: "Install `grok` CLI and run `grok auth`", tint: "gray" },
  fx: { displayName: "fx", company: "Vercel", usesApiKey: false, defaultModel: "default", binary: "fx", installHint: "Install `fx` CLI and sign in", tint: "teal" },
  open_code: { displayName: "OpenCode", company: "OpenCode", usesApiKey: false, defaultModel: "opencode/flash", binary: "opencode", installHint: "Install `opencode` CLI and run `opencode auth`", tint: "blue" },
};

export const SHORTCUT_ACTION_META: Array<{
  action: ShortcutAction;
  label: string;
  group: "Compose & Reply" | "Triage" | "Navigation" | "Search & AI";
}> = [
  { action: "new_message", label: "New Message", group: "Compose & Reply" },
  { action: "reply", label: "Reply", group: "Compose & Reply" },
  { action: "reply_all", label: "Reply All", group: "Compose & Reply" },
  { action: "forward", label: "Forward", group: "Compose & Reply" },
  { action: "send", label: "Send (in Compose)", group: "Compose & Reply" },
  { action: "attach_files", label: "Attach Files (in Compose)", group: "Compose & Reply" },
  { action: "write_with_ai", label: "Write with AI (in Compose)", group: "Compose & Reply" },
  { action: "archive", label: "Archive", group: "Triage" },
  { action: "delete", label: "Delete", group: "Triage" },
  { action: "toggle_read", label: "Mark as Read / Unread", group: "Triage" },
  { action: "toggle_star", label: "Star / Unstar", group: "Triage" },
  { action: "snooze", label: "Snooze", group: "Triage" },
  { action: "move_to_folder", label: "Move to Folder", group: "Triage" },
  { action: "labels", label: "Labels", group: "Triage" },
  { action: "mark_junk", label: "Mark as Junk / Spam", group: "Triage" },
  { action: "next_message", label: "Next Message", group: "Navigation" },
  { action: "previous_message", label: "Previous Message", group: "Navigation" },
  { action: "go_to_inbox", label: "Go to Inbox", group: "Navigation" },
  { action: "go_to_sent", label: "Go to Sent", group: "Navigation" },
  { action: "go_to_drafts", label: "Go to Drafts", group: "Navigation" },
  { action: "search_palette", label: "Search / Command Palette", group: "Search & AI" },
  { action: "find_in_message", label: "Find in Message", group: "Search & AI" },
  { action: "toggle_ask_ai", label: "Toggle Ask AI", group: "Search & AI" },
  { action: "refresh_sync", label: "Refresh / Sync Now", group: "Search & AI" },
];

export const SHORTCUT_PRESET_DEFAULTS: Record<ShortcutPreset, Record<ShortcutAction, string>> = {
  poolb: {
    new_message: "Ctrl+N",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "Delete",
    toggle_read: "U",
    toggle_star: "S",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "Ctrl+K",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  apple_mail: {
    new_message: "Ctrl+N",
    reply: "Ctrl+R",
    reply_all: "Ctrl+Shift+R",
    forward: "Ctrl+Shift+F",
    send: "Ctrl+Shift+D",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "Ctrl+Shift+E",
    delete: "Delete",
    toggle_read: "Ctrl+Shift+U",
    toggle_star: "Ctrl+Shift+L",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "Ctrl+Shift+J",
    next_message: "ArrowDown",
    previous_message: "ArrowUp",
    go_to_inbox: "Ctrl+1",
    go_to_sent: "Ctrl+2",
    go_to_drafts: "Ctrl+3",
    search_palette: "Ctrl+Alt+F",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  gmail: {
    new_message: "C",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "#",
    toggle_read: "Shift+U",
    toggle_star: "S",
    snooze: "B",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "/",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  superhuman: {
    new_message: "C",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "#",
    toggle_read: "U",
    toggle_star: "S",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "/",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
};

export const DEFAULT_TRIAGE_GROUPS: TriageGroup[] = [
  { id: "customers", name: "Customers", criteria: "Direct emails from customers or users asking questions, reporting issues, or giving feedback.", isForPersonalMail: true, showsInFull: true, canWait: false, sortOrder: 0 },
  { id: "team", name: "Team", criteria: "Emails from coworkers, collaborators, or teammates about work projects and coordination.", isForPersonalMail: true, showsInFull: true, canWait: false, sortOrder: 1 },
  { id: "investors", name: "Investors", criteria: "Direct emails from investors, board members, or advisors.", isForPersonalMail: true, showsInFull: true, canWait: false, sortOrder: 2 },
  { id: "leads", name: "Sales & Leads", criteria: "Warm inquiries from prospective customers, partners, or inbound business leads.", isForPersonalMail: true, showsInFull: true, canWait: false, sortOrder: 3 },
  { id: "recruiting", name: "Recruiting", criteria: "Job applications, candidate conversations, interview scheduling, or recruiter outreach.", isForPersonalMail: false, showsInFull: false, canWait: false, sortOrder: 4 },
  { id: "people", name: "People", criteria: "Personal one-to-one emails from friends, family, or known contacts.", isForPersonalMail: true, showsInFull: true, canWait: false, sortOrder: 5 },
  { id: "bills", name: "Bills to Pay", criteria: "Invoices due, utility bills, subscription renewal warnings, or payment action required.", isForPersonalMail: false, showsInFull: false, canWait: false, sortOrder: 6 },
  { id: "documents", name: "Documents & Legal", criteria: "Contracts, signature requests, legal notices, tax forms, or shared documents needing review.", isForPersonalMail: false, showsInFull: false, canWait: false, sortOrder: 7 },
  { id: "meetings", name: "Meetings", criteria: "Calendar invitations, event updates, RSVP notices, and scheduling requests.", isForPersonalMail: false, showsInFull: false, canWait: false, sortOrder: 8 },
  { id: "travel", name: "Travel", criteria: "Flight confirmations, hotel bookings, boarding passes, itineraries, and trip alerts.", isForPersonalMail: false, showsInFull: false, canWait: false, sortOrder: 9 },
  { id: "money", name: "Receipts & Payments", criteria: "Purchase receipts, paid invoices, refund confirmations, and completed payment notices.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 10 },
  { id: "banking", name: "Bank & Tax", criteria: "Bank statements, credit card alerts, brokerage updates, and tax account notices.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 11 },
  { id: "orders", name: "Orders & Deliveries", criteria: "Order confirmations, shipping notifications, package tracking, and delivery updates.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 12 },
  { id: "notifications", name: "Services", criteria: "Automated app notifications, status alerts, CI/CD notices, and account updates.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 13 },
  { id: "security", name: "Security", criteria: "One-time passcodes, verification codes, sign-in alerts, and password resets.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 14 },
  { id: "social", name: "Social", criteria: "Social network mentions, comments, connection requests, and community digests.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 15 },
  { id: "reading", name: "Newsletters", criteria: "Subscribed newsletters, editorial essays, weekly digests, and reading lists.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 16 },
  { id: "outreach", name: "Cold Outreach", criteria: "Unsolicited sales pitches, cold emails, partnership blasts, and lead-gen sequences.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 17 },
  { id: "promotions", name: "Promotions", criteria: "Marketing deals, discounts, product announcements, sales, and promotional campaigns.", isForPersonalMail: false, showsInFull: false, canWait: true, sortOrder: 18 },
];

export const WORKSPACE_EMOJI_CHOICES = [
  "💼", "🚀", "🏠", "⚡", "🎯", "🛠️", "📈", "🧪",
  "🎨", "📚", "🌍", "💡", "🔥", "⭐", "🧩", "🛡️",
  "📬", "🧭", "💎", "🌿", "🎧", "🏛️", "🤝", "🗓️",
  "🧠", "⚙️", "💻", "📦", "✈️", "🎓", "💬", "🔔",
  "📌", "🏷️", "🔐", "📊", "🌟", "🧡", "💜", "💙",
];

export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes <= 0) return "0 B";
  const units = ["B", "KB", "MB", "GB", "TB"];
  let val = bytes;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val >= 100 || idx === 0 ? val.toFixed(0) : val.toFixed(1)} ${units[idx]}`;
}

export function formatRelativeTime(ts: number | null): string {
  if (!ts) return "Never";
  const diffSec = Math.max(0, Math.floor((Date.now() - ts) / 1000));
  if (diffSec < 15) return "Just now";
  if (diffSec < 60) return `${diffSec}s ago`;
  const min = Math.floor(diffSec / 60);
  if (min < 60) return `${min}m ago`;
  const hr = Math.floor(min / 60);
  if (hr < 24) return `${hr}h ago`;
  const days = Math.floor(hr / 24);
  if (days < 30) return `${days}d ago`;
  return new Date(ts).toLocaleDateString();
}

export function hashAccountColor(seed: string, colorIndex?: number): string {
  if (typeof colorIndex === "number" && colorIndex >= 0) {
    return AVATAR_PALETTE[colorIndex % AVATAR_PALETTE.length];
  }
  let h = 0;
  for (let i = 0; i < seed.length; i += 1) {
    h = (h * 31 + seed.charCodeAt(i)) >>> 0;
  }
  return AVATAR_PALETTE[h % AVATAR_PALETTE.length];
}

export function getInitials(nameOrEmail: string): string {
  const clean = nameOrEmail.trim();
  if (!clean) return "?";
  const parts = clean.split(/[\s._@+-]+/).filter(Boolean);
  if (parts.length >= 2) {
    return (parts[0][0] + parts[1][0]).toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}
