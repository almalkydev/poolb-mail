import type {
  AddAccountRequest,
  AiApprovalDecisionRequest,
  AiApprovalRequest,
  AiChatMessage,
  AiChatSendRequest,
  AiChatSession,
  AiCustomPresetInfo,
  AiExpandReplyRequest,
  AiProviderInfoResponse,
  AiProviderKind,
  AiRewriteRequest,
  AiSuggestRepliesRequest,
  AiSummarizeRequest,
  AppBootstrapResponse,
  AppEvent,
  AppSettings,
  Bookmark,
  Calendar,
  CalendarEvent,
  CalendarEventsQuery,
  CommandPaletteItem,
  Contact,
  ContactGroup,
  CreateBackupRequest,
  CreateBackupResponse,
  DiagnosticsReportResponse,
  Draft,
  EmailTemplate,
  Folder,
  LanguagePack,
  MailAccount,
  MailboxRole,
  MailBatchActionRequest,
  MailBatchActionResponse,
  MailLabel,
  MailRule,
  MailSearchQuery,
  McpAuditEntry,
  McpClientInstallStatus,
  McpClientInstallTarget,
  McpServerStatusResponse,
  Message,
  Note,
  OAuthStartRequest,
  OAuthStartResponse,
  PageResponse,
  ProviderPreset,
  ReplySuggestion,
  RestoreBackupRequest,
  RsvpStatus,
  RuleAuthorRequest,
  RuleUndoEntry,
  SaveAiApiKeyRequest,
  SavedSignature,
  SearchFolder,
  SendMessageRequest,
  SendMessageResponse,
  StorageStats,
  TestAccountConnectionResponse,
  Thread,
  ThreadDetailResponse,
  ThreadListQuery,
  TranslateMessageRequest,
  TranslationResult,
  Workspace,
  WritingStyleProfile,
} from "./bindings";
import {
  createDefaultSettings,
  DEMO_ABOUT,
  DEMO_ACCOUNTS,
  DEMO_AI_PROVIDERS,
  DEMO_AI_SESSIONS,
  DEMO_BOOKMARKS,
  DEMO_CALENDAR_EVENTS,
  DEMO_CALENDARS,
  DEMO_CONTACTS,
  DEMO_CUSTOM_AI_PRESETS,
  DEMO_DRAFTS,
  DEMO_FOLDERS,
  DEMO_LABELS,
  DEMO_LANGUAGE_PACKS,
  DEMO_MCP_AUDIT,
  DEMO_MCP_INSTALLERS,
  DEMO_MESSAGES,
  DEMO_NOTES,
  DEMO_PROVIDER_PRESETS,
  DEMO_RULE_UNDO_LOG,
  DEMO_RULES,
  DEMO_SEARCH_FOLDERS,
  DEMO_SIGNATURES,
  DEMO_STORAGE_STATS,
  DEMO_TEMPLATES,
  DEMO_THREADS,
  DEMO_WORKSPACES,
  DEMO_WRITING_PROFILE,
} from "./demoData";

export type DeepPartial<T> = {
  [K in keyof T]?: T[K] extends Array<infer U>
    ? Array<U>
    : T[K] extends Record<string, unknown>
      ? DeepPartial<T[K]>
      : T[K];
};

export type UpdateChannel = "stable" | "beta";

export interface UpdateCheckResult {
  status: "up_to_date" | "update_available" | "error";
  currentVersion: string;
  latestVersion: string | null;
  channel: UpdateChannel;
  releaseName: string | null;
  releaseNotes: string | null;
  releaseUrl: string | null;
  publishedAt: string | null;
  assetName: string | null;
  assetSize: number | null;
  downloadUrl: string | null;
  sha256: string | null;
  verifiedSource: "signed_manifest" | "github_sha256" | "github_unsigned" | null;
  checkedAt: string;
  error: string | null;
  repo: string;
}

export interface UpdateProgressEvent {
  stage:
    | "downloading"
    | "verifying"
    | "preparing"
    | "ready"
    | "restarting"
    | "launching"
    | "error"
    | "done";
  downloadedBytes: number;
  totalBytes: number | null;
  percent: number;
  message: string;
}

export interface StagedUpdateInfo {
  version: string;
  assetName: string;
  installerPath: string;
  sha256: string;
  totalBytes: number;
  preparedAt: string;
}

export interface RecentlyUpdatedInfo {
  fromVersion: string;
  toVersion: string;
}

export interface UpdateStatusResponse {
  currentVersion: string;
  repo: string;
  lastCheck: UpdateCheckResult | null;
  stagedUpdate: StagedUpdateInfo | null;
  recentlyUpdated: RecentlyUpdatedInfo | null;
  autoCheck: boolean;
  channel: UpdateChannel;
}

export interface UpdateInstallResponse {
  started: boolean;
  installerPath: string;
  verifiedSha256: string | null;
  message: string;
  readyToRestart?: boolean;
  version?: string | null;
}

export interface DetectedProviderResponse {
  provider: ProviderPreset["provider"];
  preset: ProviderPreset;
  imapHost: string;
  imapPort: number;
  imapTls: ProviderPreset["imapTls"];
  smtpHost: string;
  smtpPort: number;
  smtpTls: ProviderPreset["smtpTls"];
  imapFallbackHost: string | null;
  smtpFallbackHost: string | null;
  zohoRegion: string | null;
  detectedViaMx: boolean;
}

export interface LaunchAtLoginStatus {
  enabled: boolean;
  startMinimized: boolean;
  command: string | null;
}

export const POOLB_GITHUB_REPO = "almalkydev/poolb-mail";

export function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

/**
 * Formats any Tauri IPC ErrorPayload (`{ code, message }`), Error, or provider API error
 * into a crisp, human-readable message (never `[object Object]`).
 */
export function extractErrorMessage(err: unknown): string {
  let raw = "";
  let code = "";

  if (err instanceof Error) {
    raw = err.message;
  } else if (typeof err === "string") {
    raw = err;
  } else if (err && typeof err === "object") {
    const rec = err as Record<string, unknown>;
    if (typeof rec.code === "string") code = rec.code;
    if (typeof rec.message === "string" && rec.message.trim()) {
      raw = rec.message;
    } else if (typeof rec.error === "string" && rec.error.trim()) {
      raw = rec.error;
    } else if (
      rec.error &&
      typeof rec.error === "object" &&
      typeof (rec.error as Record<string, unknown>).message === "string"
    ) {
      raw = (rec.error as Record<string, unknown>).message as string;
    } else {
      try {
        raw = JSON.stringify(err);
      } catch {
        raw = "Unexpected error";
      }
    }
  }

  raw = raw.trim();
  if (!raw || raw === "[object Object]") {
    return "Request failed — please try again.";
  }

  const lower = `${code} ${raw}`.toLowerCase();
  if (
    lower.includes("quota") ||
    lower.includes("resource_exhausted") ||
    lower.includes("insufficient_quota") ||
    lower.includes("billing") ||
    lower.includes("exceeded your current") ||
    lower.includes("credit")
  ) {
    return "AI quota exceeded — your API plan limit has been reached. Wait for quota reset or switch models/provider in Settings → AI Providers.";
  }
  if (
    code === "rate_limited" ||
    lower.includes("rate limit") ||
    lower.includes("too many requests") ||
    lower.includes("http 429") ||
    lower.includes("429:")
  ) {
    return "AI rate limit reached — too many requests right now. Wait a few seconds and try again, or switch models in Settings → AI Providers.";
  }
  if (
    code === "unauthorized" ||
    lower.includes("api key") ||
    lower.includes("invalid_api_key") ||
    lower.includes("http 401") ||
    lower.includes("http 403")
  ) {
    return `AI authentication failed — check your API key in Settings → AI Providers. (${raw})`;
  }
  if (
    lower.includes("overloaded") ||
    lower.includes("http 503") ||
    lower.includes("http 529") ||
    lower.includes("service unavailable")
  ) {
    return "AI provider is temporarily overloaded — please try again in a few seconds.";
  }
  if (code === "timeout" || lower.includes("timed out") || lower.includes("timeout")) {
    return "AI request timed out — check your internet connection or try again.";
  }

  return raw;
}

export interface PoolbTransport {
  readonly mode: "tauri" | "mock";

  // Bootstrap & Settings
  bootstrap(): Promise<AppBootstrapResponse>;
  getSettings(): Promise<AppSettings>;
  saveSettings(settings: AppSettings): Promise<AppSettings>;

  // Accounts & Workspaces
  listProviderPresets(): Promise<ProviderPreset[]>;
  detectProviderConfig(email: string): Promise<DetectedProviderResponse>;
  addAccount(req: AddAccountRequest): Promise<MailAccount>;
  updateAccount(account: MailAccount): Promise<MailAccount>;
  removeAccount(accountId: string): Promise<void>;
  testAccountConnection(req: AddAccountRequest): Promise<TestAccountConnectionResponse>;
  startOAuth(req: OAuthStartRequest): Promise<OAuthStartResponse>;
  syncAccount(accountId?: string): Promise<void>;
  fetchOlderMessages(opts: {
    accountId?: string | null;
    folderId?: string | null;
    mailboxRole?: MailboxRole | null;
    count?: number;
  }): Promise<{ fetched: number; hasMore: boolean }>;
  saveWorkspace(workspace: Workspace): Promise<Workspace>;
  deleteWorkspace(workspaceId: string): Promise<void>;

  // Mail, Folders, Labels, Search
  listFolders(accountId?: string): Promise<Folder[]>;
  createFolder(accountId: string, name: string, parentPath?: string): Promise<Folder>;
  updateFolder(folder: Folder): Promise<Folder>;
  deleteFolder(folderId: string): Promise<void>;
  listLabels(): Promise<MailLabel[]>;
  saveLabel(label: MailLabel): Promise<MailLabel>;
  deleteLabel(labelKey: string): Promise<void>;
  saveSearchFolder(sf: SearchFolder): Promise<SearchFolder>;
  deleteSearchFolder(id: string): Promise<void>;
  listThreads(query: ThreadListQuery): Promise<PageResponse<Thread>>;
  getThreadDetail(threadId: string): Promise<ThreadDetailResponse>;
  searchMail(query: MailSearchQuery): Promise<PageResponse<Thread>>;
  batchAction(req: MailBatchActionRequest): Promise<MailBatchActionResponse>;
  markAllRead(opts?: { accountId?: string | null; folderId?: string | null }): Promise<MailBatchActionResponse>;
  undoAction(undoToken: string): Promise<void>;
  commandPaletteSearch(query: string): Promise<CommandPaletteItem[]>;

  // Drafts, Send, Signatures, Templates, Rules
  listDrafts(accountId?: string): Promise<Draft[]>;
  saveDraft(draft: Draft): Promise<Draft>;
  deleteDraft(draftId: string): Promise<void>;
  stageOutgoingAttachment(opts: {
    filename: string;
    contentType: string;
    dataBase64: string;
  }): Promise<{ blobHash: string; filename: string; contentType: string; sizeBytes: number }>;
  readAttachmentBlob(opts: {
    blobHash: string;
    filename: string;
    contentType?: string | null;
  }): Promise<{ filename: string; contentType: string; sizeBytes: number; dataBase64: string }>;
  sendMessage(req: SendMessageRequest): Promise<SendMessageResponse>;
  cancelOutbox(outboxId: string): Promise<Draft | null>;
  listSignatures(): Promise<SavedSignature[]>;
  saveSignature(sig: SavedSignature): Promise<SavedSignature>;
  deleteSignature(id: string): Promise<void>;
  listTemplates(): Promise<EmailTemplate[]>;
  saveTemplate(tpl: EmailTemplate): Promise<EmailTemplate>;
  deleteTemplate(id: string): Promise<void>;
  listRules(): Promise<MailRule[]>;
  saveRule(rule: MailRule): Promise<MailRule>;
  deleteRule(id: string): Promise<void>;
  authorRuleWithAi(req: RuleAuthorRequest): Promise<MailRule>;
  runRulesNow(ruleId?: string): Promise<{ matchedCount: number }>;
  listRuleUndoLog(): Promise<RuleUndoEntry[]>;
  undoRuleExecution(entryId: string): Promise<void>;

  // AI, Chat, Memory, Classifier, Translation
  listAiProviders(): Promise<AiProviderInfoResponse[]>;
  listCustomAiPresets(): Promise<AiCustomPresetInfo[]>;
  saveAiApiKey(req: SaveAiApiKeyRequest): Promise<AiProviderInfoResponse>;
  removeAiApiKey(provider: AiProviderKind): Promise<AiProviderInfoResponse>;
  testAiProvider(provider: AiProviderKind): Promise<AiProviderInfoResponse>;
  listAiSessions(): Promise<AiChatSession[]>;
  sendAiChat(
    req: AiChatSendRequest,
    onChunk?: (chunk: { sessionId: string; messageId: string; deltaText: string; done: boolean }) => void
  ): Promise<AiChatSession>;
  cancelAiChat(): Promise<void>;
  cancelAiInline(): Promise<void>;
  deleteAiSession(sessionId: string): Promise<void>;
  resolveAiApproval(req: AiApprovalDecisionRequest): Promise<AiChatSession>;
  suggestReplies(req: AiSuggestRepliesRequest): Promise<ReplySuggestion[]>;
  expandReply(req: AiExpandReplyRequest): Promise<string>;
  rewriteText(req: AiRewriteRequest): Promise<string>;
  summarizeThread(req: AiSummarizeRequest): Promise<string>;
  translateMessage(req: TranslateMessageRequest): Promise<TranslationResult>;
  listLanguagePacks(): Promise<LanguagePack[]>;
  downloadLanguagePack(code: string): Promise<LanguagePack>;
  removeLanguagePack(code: string): Promise<void>;
  getWritingStyleProfile(): Promise<WritingStyleProfile>;
  rebuildAiMemory(): Promise<WritingStyleProfile>;
  forgetAiMemoryRecipient(email: string): Promise<WritingStyleProfile>;
  clearAiMemory(): Promise<WritingStyleProfile>;
  runClassifierNow(): Promise<{ processed: number }>;

  // Calendar, Contacts, Notes, Bookmarks
  listCalendars(): Promise<Calendar[]>;
  toggleCalendarVisibility(calendarId: string, visible: boolean): Promise<Calendar>;
  listCalendarEvents(query: CalendarEventsQuery): Promise<CalendarEvent[]>;
  saveCalendarEvent(event: CalendarEvent): Promise<CalendarEvent>;
  deleteCalendarEvent(eventId: string): Promise<void>;
  rsvpCalendarEvent(eventId: string, status: RsvpStatus): Promise<CalendarEvent>;
  listContacts(group?: ContactGroup, search?: string): Promise<Contact[]>;
  saveContact(contact: Contact): Promise<Contact>;
  deleteContact(contactId: string): Promise<void>;
  exportContactsVcard(): Promise<string>;
  importContactsVcard(vcardText: string): Promise<Contact[]>;
  listNotes(search?: string): Promise<Note[]>;
  saveNote(note: Note): Promise<Note>;
  deleteNote(noteId: string): Promise<void>;
  listBookmarks(search?: string): Promise<Bookmark[]>;
  addBookmarkFromUrl(url: string, folder?: string, tags?: string[]): Promise<Bookmark>;
  saveBookmark(bookmark: Bookmark): Promise<Bookmark>;
  deleteBookmark(bookmarkId: string): Promise<void>;

  // MCP, CLI, Storage, Backup, Restore, Devices, Diagnostics
  getMcpStatus(): Promise<McpServerStatusResponse>;
  getMcpToken(): Promise<string>;
  rotateMcpToken(): Promise<{ token: string; hint: string }>;
  getCliToken(): Promise<string>;
  rotateCliToken(): Promise<{ token: string; hint: string }>;
  installCliOnPath(): Promise<boolean>;
  listMcpClientInstallers(): Promise<McpClientInstallStatus[]>;
  installMcpClient(target: McpClientInstallTarget): Promise<McpClientInstallStatus>;
  uninstallMcpClient(target: McpClientInstallTarget): Promise<McpClientInstallStatus>;
  listMcpAuditLog(limit?: number): Promise<McpAuditEntry[]>;
  getStorageStats(): Promise<StorageStats>;
  clearAccountCache(accountId?: string): Promise<StorageStats>;
  vacuumDatabase(): Promise<StorageStats>;
  createBackup(req: CreateBackupRequest): Promise<CreateBackupResponse>;
  restoreBackup(req: RestoreBackupRequest): Promise<{ restoredAccounts: number; restoredMessages: number }>;
  startDevicePairing(): Promise<{ code: string; qrPayload: string; expiresAt: number }>;
  removePairedDevice(deviceId: string): Promise<void>;
  getDiagnosticsReport(): Promise<DiagnosticsReportResponse>;
  sendTestNotification(): Promise<void>;

  // Auto-Update & System Launch-at-Login
  updaterCheck(opts?: {
    channel?: UpdateChannel;
    includePrerelease?: boolean;
  }): Promise<UpdateCheckResult>;
  updaterPrepareUpdate(opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    version?: string | null;
  }): Promise<StagedUpdateInfo>;
  updaterApplyAndRestart(): Promise<UpdateInstallResponse>;
  updaterDownloadInstall(opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    silent?: boolean;
  }): Promise<UpdateInstallResponse>;
  updaterGetStatus(): Promise<UpdateStatusResponse>;
  systemSetLaunchAtLogin(
    enabled: boolean,
    startMinimized?: boolean
  ): Promise<LaunchAtLoginStatus>;
  systemGetLaunchAtLogin(): Promise<LaunchAtLoginStatus>;
  openExternalUrl(url: string): Promise<void>;

  subscribeEvents(handler: (event: AppEvent) => void): () => void;
  subscribeUpdateProgress(handler: (event: UpdateProgressEvent) => void): () => void;
}

function uid(prefix: string): string {
  return `${prefix}_${Date.now().toString(36)}_${Math.random().toString(36).slice(2, 7)}`;
}

function clone<T>(v: T): T {
  return JSON.parse(JSON.stringify(v)) as T;
}

const delay = (ms: number) => new Promise((r) => setTimeout(r, ms));

class MockTransport implements PoolbTransport {
  readonly mode = "mock" as const;

  private settings: AppSettings = createDefaultSettings();
  private accounts: MailAccount[] = clone(DEMO_ACCOUNTS);
  private workspaces: Workspace[] = clone(DEMO_WORKSPACES);
  private labels: MailLabel[] = clone(DEMO_LABELS);
  private folders: Folder[] = clone(DEMO_FOLDERS);
  private searchFolders: SearchFolder[] = clone(DEMO_SEARCH_FOLDERS);
  private threads: Thread[] = clone(DEMO_THREADS);
  private messagesByThread: Record<string, Message[]> = clone(DEMO_MESSAGES);
  private drafts: Draft[] = clone(DEMO_DRAFTS);
  private calendars: Calendar[] = clone(DEMO_CALENDARS);
  private events: CalendarEvent[] = clone(DEMO_CALENDAR_EVENTS);
  private contacts: Contact[] = clone(DEMO_CONTACTS);
  private notes: Note[] = clone(DEMO_NOTES);
  private bookmarks: Bookmark[] = clone(DEMO_BOOKMARKS);
  private signatures: SavedSignature[] = clone(DEMO_SIGNATURES);
  private templates: EmailTemplate[] = clone(DEMO_TEMPLATES);
  private rules: MailRule[] = clone(DEMO_RULES);
  private ruleUndoLog: RuleUndoEntry[] = clone(DEMO_RULE_UNDO_LOG);
  private aiProviders: AiProviderInfoResponse[] = clone(DEMO_AI_PROVIDERS);
  private aiSessions: AiChatSession[] = clone(DEMO_AI_SESSIONS);
  private languagePacks: LanguagePack[] = clone(DEMO_LANGUAGE_PACKS);
  private writingProfile: WritingStyleProfile = clone(DEMO_WRITING_PROFILE);
  private mcpInstallers: McpClientInstallStatus[] = clone(DEMO_MCP_INSTALLERS);
  private mcpAudit: McpAuditEntry[] = clone(DEMO_MCP_AUDIT);
  private storageStats: StorageStats = clone(DEMO_STORAGE_STATS);
  private undoSnapshots: Map<string, Thread[]> = new Map();
  private listeners = new Set<(event: AppEvent) => void>();
  private updateProgressListeners = new Set<(event: UpdateProgressEvent) => void>();
  private lastUpdateCheck: UpdateCheckResult | null = null;
  private launchAtLoginState: LaunchAtLoginStatus = {
    enabled: false,
    startMinimized: false,
    command: null,
  };

  private emit(event: AppEvent) {
    this.listeners.forEach((fn) => fn(event));
  }

  private emitUpdateProgress(event: UpdateProgressEvent) {
    this.updateProgressListeners.forEach((fn) => fn(event));
  }

  subscribeEvents(handler: (event: AppEvent) => void): () => void {
    this.listeners.add(handler);
    return () => this.listeners.delete(handler);
  }

  subscribeUpdateProgress(handler: (event: UpdateProgressEvent) => void): () => void {
    this.updateProgressListeners.add(handler);
    return () => this.updateProgressListeners.delete(handler);
  }

  async bootstrap(): Promise<AppBootstrapResponse> {
    return clone({
      settings: this.settings,
      accounts: this.accounts,
      workspaces: this.workspaces,
      labels: this.labels,
      folders: this.folders,
      searchFolders: this.searchFolders,
      about: DEMO_ABOUT,
    });
  }

  async getSettings(): Promise<AppSettings> {
    return clone(this.settings);
  }

  async saveSettings(settings: AppSettings): Promise<AppSettings> {
    this.settings = clone(settings);
    this.emit({ event: "settings_changed", payload: { settings: clone(this.settings) } });
    return clone(this.settings);
  }

  async listProviderPresets(): Promise<ProviderPreset[]> {
    return clone(DEMO_PROVIDER_PRESETS);
  }

  async addAccount(req: AddAccountRequest): Promise<MailAccount> {
    await delay(320);
    const preset = DEMO_PROVIDER_PRESETS.find((p) => p.provider === req.provider) ?? DEMO_PROVIDER_PRESETS[7];
    const id = uid("acc");
    const acc: MailAccount = {
      id,
      provider: req.provider,
      authMode: req.authMode,
      email: req.email,
      displayName: req.displayName || req.email.split("@")[0],
      accountName: req.accountName || preset.displayName,
      username: req.username || req.email,
      imapHost: req.imapHost || preset.imapHost || "imap.example.com",
      imapPort: req.imapPort || preset.imapPort,
      imapTls: req.imapTls || preset.imapTls,
      smtpHost: req.smtpHost || preset.smtpHost || "smtp.example.com",
      smtpPort: req.smtpPort || preset.smtpPort,
      smtpTls: req.smtpTls || preset.smtpTls,
      useGraph: preset.supportsGraphFallback,
      oauthClientIdOverride: req.oauthClientIdOverride,
      oauthTenantIdOverride: req.oauthTenantIdOverride,
      colorIndex: this.accounts.length % 10,
      avatarUrl: null,
      enabled: true,
      sortOrder: this.accounts.length,
      workspaceIds: [],
      signatureId: null,
      replySignatureId: null,
      defaultAliasId: null,
      aliases: [],
      defaultCalendarId: null,
      notificationMode: "all",
      unreadCount: 0,
      syncState: {
        status: "idle",
        lastSyncAt: Date.now(),
        lastError: null,
        messagesSynced: 0,
        isInitialSync: false,
        backoffUntil: null,
      },
      createdAt: Date.now(),
    };
    this.accounts.push(acc);
    const inboxId = uid("fld");
    this.folders.push({
      id: inboxId,
      accountId: id,
      path: "INBOX",
      name: "Inbox",
      delimiter: "/",
      role: "inbox",
      isSelectable: true,
      showInSidebar: true,
      uidValidity: 1,
      uidNext: 1,
      highestModseq: null,
      deltaLink: null,
      unreadCount: 0,
      totalCount: 0,
      sortOrder: 0,
    });
    return clone(acc);
  }

  async updateAccount(account: MailAccount): Promise<MailAccount> {
    const idx = this.accounts.findIndex((a) => a.id === account.id);
    if (idx >= 0) this.accounts[idx] = clone(account);
    return clone(account);
  }

  async removeAccount(accountId: string): Promise<void> {
    this.accounts = this.accounts.filter((a) => a.id !== accountId);
    this.folders = this.folders.filter((f) => f.accountId !== accountId);
    this.threads = this.threads.filter((t) => t.accountId !== accountId);
  }

  async testAccountConnection(req: AddAccountRequest): Promise<TestAccountConnectionResponse> {
    await delay(280);
    if (!req.email.includes("@")) {
      return { imapOk: false, smtpOk: false, graphFallback: false, error: "Please enter a valid email address." };
    }
    return { imapOk: true, smtpOk: true, graphFallback: req.provider === "outlook", error: null };
  }

  async startOAuth(req: OAuthStartRequest): Promise<OAuthStartResponse> {
    await delay(200);
    return {
      authUrl: `https://accounts.example.com/oauth2/authorize?provider=${req.provider}&pkce=S256`,
      stateId: uid("oauth"),
    };
  }

  async detectProviderConfig(email: string): Promise<DetectedProviderResponse> {
    await delay(140);
    const domain = (email.split("@")[1] ?? "").trim().toLowerCase();
    const byDomain = (provider: ProviderPreset["provider"]): DetectedProviderResponse => {
      const preset =
        DEMO_PROVIDER_PRESETS.find((p) => p.provider === provider) ?? DEMO_PROVIDER_PRESETS[0];
      return {
        provider: preset.provider,
        preset: clone(preset),
        imapHost: preset.imapHost,
        imapPort: preset.imapPort,
        imapTls: preset.imapTls,
        smtpHost: preset.smtpHost,
        smtpPort: preset.smtpPort,
        smtpTls: preset.smtpTls,
        imapFallbackHost: null,
        smtpFallbackHost: null,
        zohoRegion: null,
        detectedViaMx: false,
      };
    };
    if (domain === "gmail.com" || domain === "googlemail.com") return byDomain("gmail");
    if (["outlook.com", "hotmail.com", "live.com", "msn.com"].includes(domain)) return byDomain("outlook");
    if (["icloud.com", "me.com", "mac.com"].includes(domain)) return byDomain("i_cloud");
    if (domain.startsWith("yahoo.") || domain === "ymail.com") return byDomain("yahoo");
    if (domain === "aol.com") return byDomain("aol");
    if (domain === "fastmail.com" || domain === "fastmail.fm") return byDomain("fastmail");
    if (domain.startsWith("zoho.") || domain.startsWith("zohomail.")) return byDomain("zoho");
    if (domain === "resend.dev" || domain.endsWith(".resend.app")) return byDomain("resend");
    const otherPreset =
      DEMO_PROVIDER_PRESETS.find((p) => p.provider === "other") ?? DEMO_PROVIDER_PRESETS[0];
    return {
      provider: "other",
      preset: clone(otherPreset),
      imapHost: domain ? `imap.${domain}` : "",
      imapPort: 993,
      imapTls: "implicit_tls",
      smtpHost: domain ? `smtp.${domain}` : "",
      smtpPort: 587,
      smtpTls: "start_tls",
      imapFallbackHost: domain ? `mail.${domain}` : null,
      smtpFallbackHost: domain ? `mail.${domain}` : null,
      zohoRegion: null,
      detectedViaMx: false,
    };
  }

  async syncAccount(accountId?: string): Promise<void> {
    const targets = accountId ? this.accounts.filter((a) => a.id === accountId) : this.accounts;
    for (const acc of targets) {
      acc.syncState = { ...acc.syncState, status: "syncing" };
      this.emit({ event: "account_sync_status", payload: { accountId: acc.id, state: clone(acc.syncState) } });
    }
    await delay(420);
    const now = Date.now();
    for (const acc of targets) {
      acc.syncState = { ...acc.syncState, status: "idle", lastSyncAt: now };
      this.emit({ event: "account_sync_status", payload: { accountId: acc.id, state: clone(acc.syncState) } });
    }
  }

  async saveWorkspace(workspace: Workspace): Promise<Workspace> {
    const idx = this.workspaces.findIndex((w) => w.id === workspace.id);
    if (idx >= 0) this.workspaces[idx] = clone(workspace);
    else this.workspaces.push(clone(workspace));
    return clone(workspace);
  }

  async deleteWorkspace(workspaceId: string): Promise<void> {
    this.workspaces = this.workspaces.filter((w) => w.id !== workspaceId);
  }

  async listFolders(accountId?: string): Promise<Folder[]> {
    return clone(accountId ? this.folders.filter((f) => f.accountId === accountId) : this.folders);
  }

  async createFolder(accountId: string, name: string, parentPath?: string): Promise<Folder> {
    const folder: Folder = {
      id: uid("fld"),
      accountId,
      path: parentPath ? `${parentPath}/${name}` : name,
      name,
      delimiter: "/",
      role: "other",
      isSelectable: true,
      showInSidebar: true,
      uidValidity: 1,
      uidNext: 1,
      highestModseq: null,
      deltaLink: null,
      unreadCount: 0,
      totalCount: 0,
      sortOrder: this.folders.length + 10,
    };
    this.folders.push(folder);
    return clone(folder);
  }

  async updateFolder(folder: Folder): Promise<Folder> {
    const idx = this.folders.findIndex((f) => f.id === folder.id);
    if (idx >= 0) this.folders[idx] = clone(folder);
    return clone(folder);
  }

  async deleteFolder(folderId: string): Promise<void> {
    this.folders = this.folders.filter((f) => f.id !== folderId);
  }

  async listLabels(): Promise<MailLabel[]> {
    return clone(this.labels);
  }

  async saveLabel(label: MailLabel): Promise<MailLabel> {
    const idx = this.labels.findIndex((l) => l.key === label.key);
    if (idx >= 0) this.labels[idx] = clone(label);
    else this.labels.push(clone(label));
    return clone(label);
  }

  async deleteLabel(labelKey: string): Promise<void> {
    this.labels = this.labels.filter((l) => l.key !== labelKey);
  }

  async saveSearchFolder(sf: SearchFolder): Promise<SearchFolder> {
    const idx = this.searchFolders.findIndex((s) => s.id === sf.id);
    if (idx >= 0) this.searchFolders[idx] = clone(sf);
    else this.searchFolders.push(clone(sf));
    return clone(sf);
  }

  async deleteSearchFolder(id: string): Promise<void> {
    this.searchFolders = this.searchFolders.filter((s) => s.id !== id);
  }

  async listThreads(query: ThreadListQuery): Promise<PageResponse<Thread>> {
    let items = this.threads.slice();
    if (query.accountIds && query.accountIds.length > 0) {
      const set = new Set(query.accountIds);
      items = items.filter((t) => set.has(t.accountId));
    }
    if (query.folderId) {
      items = items.filter((t) => t.folderId === query.folderId);
    } else if (query.mailboxRole) {
      if (query.mailboxRole === "flagged") {
        items = items.filter((t) => t.isStarred);
      } else if (query.mailboxRole === "waiting_for_reply") {
        items = items.filter((t) => t.labelKeys.includes("followup") || t.followUpAt !== null);
      } else if (query.mailboxRole === "snoozed") {
        items = items.filter((t) => t.snoozeUntil !== null);
      } else if (query.mailboxRole === "important") {
        items = items.filter((t) => t.isStarred || t.category === "primary");
      } else if (query.mailboxRole !== "all") {
        const matchingFolders = new Set(
          this.folders.filter((f) => f.role === query.mailboxRole).map((f) => f.id)
        );
        items = items.filter((t) => matchingFolders.has(t.folderId));
      }
    }
    if (query.categories && query.categories.length > 0) {
      const cats = new Set(query.categories);
      items = items.filter((t) => cats.has(t.category));
    } else if (query.category) {
      items = items.filter((t) => t.category === query.category);
    }
    if (query.labelKey) {
      const lk = query.labelKey;
      const catMap: Record<string, string> = {
        "cat:updates": "updates",
        "cat:receipts": "receipts",
        "cat:promotions": "promotions",
        "cat:security": "security",
        "cat:social": "social",
        "cat:newsletters": "newsletters",
        followup: "waiting_for_reply",
      };
      const mappedCat = catMap[lk];
      items = items.filter(
        (t) =>
          t.labelKeys.includes(lk) ||
          (mappedCat ? t.category === mappedCat : false) ||
          (lk === "followup" && t.followUpAt !== null)
      );
    }
    if (query.triageGroup) {
      items = items.filter((t) => t.triageGroup === query.triageGroup);
    }
    if (query.unreadOnly) items = items.filter((t) => !t.isRead);
    if (query.starredOnly) items = items.filter((t) => t.isStarred);
    if (query.withAttachments) items = items.filter((t) => t.hasAttachments);

    items.sort((a, b) => Number(b.isPinned) - Number(a.isPinned) || b.lastMessageAt - a.lastMessageAt);
    const sliced = items.slice(0, query.limit || 100);
    return { items: clone(sliced), nextCursor: null, totalEstimate: items.length };
  }

  async getThreadDetail(threadId: string): Promise<ThreadDetailResponse> {
    const thread = this.threads.find((t) => t.id === threadId);
    if (!thread) {
      throw new Error(`Thread not found: ${threadId}`);
    }
    const messages = this.messagesByThread[threadId] ?? [];
    return clone({ thread, messages });
  }

  async searchMail(query: MailSearchQuery): Promise<PageResponse<Thread>> {
    const raw = query.rawQuery.trim().toLowerCase();
    let items = this.threads.slice();
    if (query.accountIds && query.accountIds.length > 0) {
      const set = new Set(query.accountIds);
      items = items.filter((t) => set.has(t.accountId));
    }
    if (raw) {
      const tokens = raw.split(/\s+/);
      for (const tok of tokens) {
        if (tok.startsWith("from:")) {
          const val = tok.slice(5);
          items = items.filter(
            (t) =>
              t.lastSender.email.toLowerCase().includes(val) ||
              (t.lastSender.name?.toLowerCase().includes(val) ?? false)
          );
        } else if (tok === "has:attachment") {
          items = items.filter((t) => t.hasAttachments);
        } else if (tok === "is:unread") {
          items = items.filter((t) => !t.isRead);
        } else if (tok === "is:starred") {
          items = items.filter((t) => t.isStarred);
        } else if (tok.startsWith("label:")) {
          const val = tok.slice(6);
          items = items.filter((t) => t.labelKeys.some((k) => k.toLowerCase().includes(val)));
        } else {
          items = items.filter(
            (t) =>
              t.subject.toLowerCase().includes(tok) ||
              t.snippet.toLowerCase().includes(tok) ||
              t.lastSender.email.toLowerCase().includes(tok) ||
              (t.lastSender.name?.toLowerCase().includes(tok) ?? false)
          );
        }
      }
    }
    return { items: clone(items), nextCursor: null, totalEstimate: items.length };
  }

  async batchAction(req: MailBatchActionRequest): Promise<MailBatchActionResponse> {
    const ids = new Set(req.threadIds);
    const undoToken = uid("undo");
    this.undoSnapshots.set(undoToken, clone(this.threads));
    let affected = 0;

    for (const thread of this.threads) {
      if (!ids.has(thread.id)) continue;
      affected++;
      const msgs = this.messagesByThread[thread.id] ?? [];
      switch (req.action) {
        case "mark_read":
          thread.isRead = true;
          thread.unreadCount = 0;
          msgs.forEach((m) => (m.isRead = true));
          break;
        case "mark_unread":
          thread.isRead = false;
          thread.unreadCount = Math.max(1, thread.unreadCount);
          msgs.forEach((m) => (m.isRead = false));
          break;
        case "star":
          thread.isStarred = true;
          msgs.forEach((m) => (m.isStarred = true));
          break;
        case "unstar":
          thread.isStarred = false;
          msgs.forEach((m) => (m.isStarred = false));
          break;
        case "archive": {
          const arch = this.folders.find((f) => f.accountId === thread.accountId && f.role === "archive");
          if (arch) thread.folderId = arch.id;
          break;
        }
        case "trash": {
          const tr = this.folders.find((f) => f.accountId === thread.accountId && f.role === "trash");
          if (tr) thread.folderId = tr.id;
          break;
        }
        case "mark_junk": {
          const jk = this.folders.find((f) => f.accountId === thread.accountId && f.role === "junk");
          if (jk) thread.folderId = jk.id;
          break;
        }
        case "not_junk": {
          const inbox = this.folders.find((f) => f.accountId === thread.accountId && f.role === "inbox");
          if (inbox) thread.folderId = inbox.id;
          break;
        }
        case "follow_up_done":
          thread.followUpAt = null;
          break;
        case "move":
          if (req.targetFolderId) thread.folderId = req.targetFolderId;
          break;
        case "snooze":
          thread.snoozeUntil = req.snoozeUntil ?? Date.now() + 3 * 3_600_000;
          break;
        case "unsnooze":
          thread.snoozeUntil = null;
          break;
        case "add_label":
          if (req.labelKey && !thread.labelKeys.includes(req.labelKey)) {
            thread.labelKeys.push(req.labelKey);
          }
          break;
        case "remove_label":
          if (req.labelKey) {
            thread.labelKeys = thread.labelKeys.filter((k) => k !== req.labelKey);
          }
          break;
        case "mute":
          thread.isMuted = true;
          break;
        case "unmute":
          thread.isMuted = false;
          break;
        default:
          break;
      }
    }
    if (req.action === "delete_permanently") {
      this.threads = this.threads.filter((t) => !ids.has(t.id));
    }

    const expiresAt = Date.now() + this.settings.general.undoTimeLimitSecs * 1000;
    return {
      affectedCount: affected,
      undoToken,
      undoExpiresAt: expiresAt,
    };
  }

  async markAllRead(opts?: {
    accountId?: string | null;
    folderId?: string | null;
  }): Promise<MailBatchActionResponse> {
    let affected = 0;
    for (const thread of this.threads) {
      if (opts?.accountId && thread.accountId !== opts.accountId) continue;
      if (opts?.folderId && thread.folderId !== opts.folderId) continue;
      if (!thread.isRead || thread.unreadCount > 0) {
        affected++;
        thread.isRead = true;
        thread.unreadCount = 0;
        const msgs = this.messagesByThread[thread.id] ?? [];
        msgs.forEach((m) => (m.isRead = true));
      }
    }
    for (const f of this.folders) {
      if (opts?.accountId && f.accountId !== opts.accountId) continue;
      if (opts?.folderId && f.id !== opts.folderId) continue;
      f.unreadCount = 0;
    }
    for (const acc of this.accounts) {
      if (opts?.accountId && acc.id !== opts.accountId) continue;
      if (!opts?.folderId) {
        acc.unreadCount = 0;
      } else {
        const inbox = this.folders.find((f) => f.accountId === acc.id && f.role === "inbox");
        if (inbox) acc.unreadCount = inbox.unreadCount;
      }
    }
    return { affectedCount: affected, undoToken: null, undoExpiresAt: null };
  }

  async undoAction(undoToken: string): Promise<void> {
    const snap = this.undoSnapshots.get(undoToken);
    if (snap) {
      this.threads = clone(snap);
      this.undoSnapshots.delete(undoToken);
    }
  }

  async commandPaletteSearch(query: string): Promise<CommandPaletteItem[]> {
    const q = query.trim().toLowerCase();
    const results: CommandPaletteItem[] = [
      { id: "cmd:compose", kind: "action", title: "Compose New Message", subtitle: "Open rich message composer", shortcut: "Ctrl+N", score: 100 },
      { id: "cmd:ask_ai", kind: "action", title: "Ask AI Assistant", subtitle: "Search mail, summarize, or draft replies", shortcut: "Ctrl+J", score: 95 },
      { id: "cmd:settings", kind: "action", title: "Open Settings", subtitle: "Configure accounts, theme, AI, MCP, shortcuts", shortcut: "Ctrl+,", score: 90 },
      { id: "cmd:add_account", kind: "action", title: "Add Mail Account", subtitle: "Gmail, Outlook, iCloud, Fastmail, IMAP", shortcut: null, score: 85 },
      { id: "cmd:view:calendar", kind: "view", title: "Go to Calendar", subtitle: "Day, Week, Month & Year views", shortcut: null, score: 80 },
      { id: "cmd:view:contacts", kind: "view", title: "Go to Contacts", subtitle: "Address book & upcoming birthdays", shortcut: null, score: 78 },
      { id: "cmd:view:notes", kind: "view", title: "Go to Notes", subtitle: "Markdown scratchpad & email notes", shortcut: null, score: 76 },
      { id: "cmd:view:bookmarks", kind: "view", title: "Go to Bookmarks", subtitle: "Saved links & read-later messages", shortcut: null, score: 74 },
      { id: "cmd:tour", kind: "action", title: "Show Welcome Tour", subtitle: "Replay Poolb Mail onboarding", shortcut: null, score: 65 },
    ];

    for (const t of this.threads) {
      results.push({
        id: `thread:${t.id}`,
        kind: "thread",
        title: t.subject,
        subtitle: `${t.lastSender.name ?? t.lastSender.email} — ${t.snippet}`,
        shortcut: null,
        score: 70,
      });
    }

    if (!q) return results.slice(0, 12);
    return results
      .filter(
        (r) =>
          r.title.toLowerCase().includes(q) ||
          (r.subtitle?.toLowerCase().includes(q) ?? false)
      )
      .slice(0, 15);
  }

  async listDrafts(accountId?: string): Promise<Draft[]> {
    return clone(accountId ? this.drafts.filter((d) => d.accountId === accountId) : this.drafts);
  }

  async saveDraft(draft: Draft): Promise<Draft> {
    const idx = this.drafts.findIndex((d) => d.id === draft.id);
    const updated = { ...clone(draft), updatedAt: Date.now() };
    if (idx >= 0) this.drafts[idx] = updated;
    else this.drafts.unshift(updated);
    return clone(updated);
  }

  async deleteDraft(draftId: string): Promise<void> {
    this.drafts = this.drafts.filter((d) => d.id !== draftId);
  }

  async sendMessage(req: SendMessageRequest): Promise<SendMessageResponse> {
    await delay(180);
    const now = Date.now();
    const undoSecs = req.undoDelaySecs ?? this.settings.composing.undoSendSecs;
    const isScheduled = Boolean(req.scheduledAt && req.scheduledAt > now);
    const outboxId = uid("out");
    const entry = {
      id: outboxId,
      accountId: req.accountId,
      aliasId: req.aliasId,
      draftId: req.draftId,
      status: isScheduled ? ("scheduled" as const) : undoSecs > 0 ? ("pending_undo" as const) : ("sent" as const),
      undoUntil: !isScheduled && undoSecs > 0 ? now + undoSecs * 1000 : null,
      scheduledAt: req.scheduledAt,
      sendAt: req.scheduledAt ?? now + undoSecs * 1000,
      attempts: 0,
      lastAttemptAt: null,
      failureReason: null,
      reopensCompose: false,
      to: req.to,
      cc: req.cc,
      bcc: req.bcc,
      subject: req.subject,
      htmlBody: req.htmlBody,
      plainBody: req.plainBody,
      inReplyTo: req.inReplyTo,
      references: req.references,
      answeringMessageId: req.answeringMessageId,
      attachments: req.attachments,
      createdAt: now,
      updatedAt: now,
    };

    const acc = this.accounts.find((a) => a.id === req.accountId) ?? this.accounts[0];
    const sentFolder = this.folders.find((f) => f.accountId === acc.id && f.role === "sent");
    if (sentFolder && !isScheduled) {
      const threadId = uid("thr");
      const msgId = uid("msg");
      const snippet = req.plainBody.slice(0, 140) || "(no content)";
      this.threads.unshift({
        id: threadId,
        accountId: acc.id,
        folderId: sentFolder.id,
        threadKey: threadId,
        subject: req.subject || "(No Subject)",
        snippet,
        participants: [{ name: acc.displayName, email: acc.email }, ...req.to],
        lastSender: { name: acc.displayName, email: acc.email },
        messageCount: 1,
        unreadCount: 0,
        isRead: true,
        isStarred: false,
        isPinned: false,
        isMuted: false,
        isAnswered: true,
        isDraft: false,
        hasAttachments: req.attachments.length > 0,
        hasCalendarInvite: false,
        category: "primary",
        triageGroup: "team",
        aiSummary: null,
        labelKeys: [],
        snoozeUntil: null,
        followUpAt: null,
        firstMessageAt: now,
        lastMessageAt: now,
      });
      this.messagesByThread[threadId] = [
        {
          id: msgId,
          threadId,
          accountId: acc.id,
          folderId: sentFolder.id,
          uid: Math.floor(Math.random() * 9000) + 1000,
          remoteId: null,
          rfcMessageId: `<${msgId}@poolb.local>`,
          inReplyTo: req.inReplyTo,
          references: req.references,
          threadKey: threadId,
          from: { name: acc.displayName, email: acc.email },
          to: req.to,
          cc: req.cc,
          bcc: req.bcc,
          replyTo: [],
          subject: req.subject || "(No Subject)",
          snippet,
          sanitizedHtml: req.htmlBody || `<p>${req.plainBody}</p>`,
          plainText: req.plainBody,
          headers: {},
          date: now,
          internalDate: now,
          sizeBytes: req.htmlBody.length + req.plainBody.length,
          isRead: true,
          isStarred: false,
          isAnswered: false,
          isForwarded: false,
          isDraft: false,
          hasAttachments: req.attachments.length > 0,
          listUnsubscribe: null,
          listUnsubscribePost: null,
          listId: null,
          precedence: null,
          category: "primary",
          triageGroup: null,
          labelKeys: [],
          trackingBlockedCount: 0,
          blockedTrackerDomains: [],
          remoteImagesBlocked: false,
          remoteImagesCount: 0,
          phishingWarnings: [],
          authStatus: null,
          inlineCids: [],
          attachments: [],
          calendarInvite: null,
          bodyBlobHash: null,
          aiSummary: null,
        },
      ];
    }

    if (req.draftId) {
      this.drafts = this.drafts.filter((d) => d.id !== req.draftId);
    }

    return { outboxEntry: entry, undoAvailable: !isScheduled && undoSecs > 0 };
  }

  async cancelOutbox(_outboxId: string): Promise<Draft | null> {
    return null;
  }

  async listSignatures(): Promise<SavedSignature[]> {
    return clone(this.signatures);
  }
  async saveSignature(sig: SavedSignature): Promise<SavedSignature> {
    const idx = this.signatures.findIndex((s) => s.id === sig.id);
    if (idx >= 0) this.signatures[idx] = clone(sig);
    else this.signatures.push(clone(sig));
    return clone(sig);
  }
  async deleteSignature(id: string): Promise<void> {
    this.signatures = this.signatures.filter((s) => s.id !== id);
  }

  async listTemplates(): Promise<EmailTemplate[]> {
    return clone(this.templates);
  }
  async saveTemplate(tpl: EmailTemplate): Promise<EmailTemplate> {
    const idx = this.templates.findIndex((t) => t.id === tpl.id);
    if (idx >= 0) this.templates[idx] = clone(tpl);
    else this.templates.push(clone(tpl));
    return clone(tpl);
  }
  async deleteTemplate(id: string): Promise<void> {
    this.templates = this.templates.filter((t) => t.id !== id);
  }

  async listRules(): Promise<MailRule[]> {
    return clone(this.rules);
  }
  async saveRule(rule: MailRule): Promise<MailRule> {
    const idx = this.rules.findIndex((r) => r.id === rule.id);
    if (idx >= 0) this.rules[idx] = clone(rule);
    else this.rules.push(clone(rule));
    return clone(rule);
  }
  async deleteRule(id: string): Promise<void> {
    this.rules = this.rules.filter((r) => r.id !== id);
  }
  async authorRuleWithAi(req: RuleAuthorRequest): Promise<MailRule> {
    await delay(260);
    const now = Date.now();
    return {
      id: req.existingRule?.id ?? uid("rule"),
      name: `AI Rule: ${req.prompt.slice(0, 36)}`,
      enabled: true,
      sortOrder: this.rules.length,
      matchAll: false,
      stopsOtherRules: false,
      accountIds: [],
      conditions: [{ field: "subject", operator: "contains", value: req.prompt.split(" ")[0] || "invoice" }],
      actions: [{ kind: "add_label", labelKey: "cat:receipts" }, { kind: "star" }],
      loopProtection: {
        refuseSelfSender: true,
        refuseAutoSubmitted: true,
        refuseBulkPrecedence: true,
        refuseNoreplySenders: true,
        dedupByMessageId: true,
        maxAutoActionsPerHour: 30,
      },
      createdAt: now,
      updatedAt: now,
    };
  }
  async runRulesNow(_ruleId?: string): Promise<{ matchedCount: number }> {
    await delay(200);
    return { matchedCount: 2 };
  }
  async listRuleUndoLog(): Promise<RuleUndoEntry[]> {
    return clone(this.ruleUndoLog);
  }
  async undoRuleExecution(entryId: string): Promise<void> {
    const e = this.ruleUndoLog.find((x) => x.id === entryId);
    if (e) e.undone = true;
  }

  async listAiProviders(): Promise<AiProviderInfoResponse[]> {
    return clone(this.aiProviders);
  }
  async listCustomAiPresets(): Promise<AiCustomPresetInfo[]> {
    return clone(DEMO_CUSTOM_AI_PRESETS);
  }
  async saveAiApiKey(req: SaveAiApiKeyRequest): Promise<AiProviderInfoResponse> {
    await delay(250);
    const p = this.aiProviders.find((x) => x.provider === req.provider);
    if (!p) throw new Error("Unknown provider");
    const tail = req.apiKey.slice(-4) || "demo";
    p.status = "ready";
    p.keyHint = { configured: true, hint: `••••${tail}` };
    p.error = null;
    this.settings.ai.activeProvider = req.provider;
    return clone(p);
  }
  async removeAiApiKey(provider: AiProviderKind): Promise<AiProviderInfoResponse> {
    const p = this.aiProviders.find((x) => x.provider === provider);
    if (!p) throw new Error("Unknown provider");
    p.status = "not_configured";
    p.keyHint = { configured: false, hint: null };
    return clone(p);
  }
  async testAiProvider(provider: AiProviderKind): Promise<AiProviderInfoResponse> {
    await delay(260);
    const p = this.aiProviders.find((x) => x.provider === provider);
    if (!p) throw new Error("Unknown provider");
    if (p.keyHint.configured) p.status = "ready";
    return clone(p);
  }
  async listAiSessions(): Promise<AiChatSession[]> {
    return clone(this.aiSessions);
  }
  async sendAiChat(
    req: AiChatSendRequest,
    onChunk?: (chunk: { sessionId: string; messageId: string; deltaText: string; done: boolean }) => void
  ): Promise<AiChatSession> {
    const now = Date.now();
    let session = req.sessionId ? this.aiSessions.find((s) => s.id === req.sessionId) : undefined;
    if (!session) {
      session = {
        id: uid("chat"),
        title: req.prompt.slice(0, 46),
        scope: req.scope,
        provider: req.providerOverride ?? this.settings.ai.activeProvider,
        model: req.modelOverride ?? this.settings.ai.selectedModels[this.settings.ai.activeProvider] ?? "gemini-2.5-flash",
        messages: [],
        totalInputTokens: 0,
        totalOutputTokens: 0,
        createdAt: now,
        updatedAt: now,
      };
      this.aiSessions.unshift(session);
    }

    const userMsg: AiChatMessage = {
      id: uid("cmsg"),
      sessionId: session.id,
      role: "user",
      content: req.prompt,
      toolCalls: [],
      approvals: [],
      referencedEmails: [],
      followUps: [],
      attachments: req.attachments,
      answeredByModel: null,
      inputTokens: 0,
      outputTokens: 0,
      elapsedMs: null,
      isError: false,
      createdAt: now,
    };
    session.messages.push(userMsg);

    const lower = req.prompt.toLowerCase();
    const assistantMsgId = uid("cmsg");
    const approvals: AiApprovalRequest[] = [];
    let fullResponse = "";
    let followUps = ["Draft a reply to Maya", "Check my schedule for Thursday", "Summarize Elena's audit"];

    if (lower.includes("newsletter") || lower.includes("clear") || lower.includes("clean")) {
      fullResponse =
        "I found **1 unread newsletter** (`Systems Engineering Weekly #412`) and **1 receipt** in your non-Primary tabs. Approve below to archive newsletters cleanly (with full Undo support).";
      approvals.push({
        id: uid("appr"),
        sessionId: session.id,
        messageId: assistantMsgId,
        toolCallId: uid("tc"),
        status: "pending",
        userResponse: null,
        createdAt: Date.now(),
        kind: {
          kind: "propose_action",
          action: "archive",
          messageIds: ["msg_6a"],
          messageSubjects: ["Systems Engineering Weekly #412: SQLite WAL, FTS5 & 120fps UIs"],
          folder: "Archive",
          label: null,
          until: null,
          reason: "Bulk clean up unread newsletter subscriptions",
        },
      });
      followUps = ["Unsubscribe from Systems Weekly", "Show all promotional mail"];
    } else if (lower.includes("draft") || lower.includes("send")) {
      fullResponse = "I prepared a concise reply matching your writing style for **Maya Patel**. Review and approve to open or send:";
      approvals.push({
        id: uid("appr"),
        sessionId: session.id,
        messageId: assistantMsgId,
        toolCallId: uid("tc"),
        status: "pending",
        userResponse: null,
        createdAt: Date.now(),
        kind: {
          kind: "draft_email",
          to: [{ name: "Maya Patel", email: "maya.patel@northstar.studio" }],
          cc: [{ name: "Liam Okafor", email: "liam.okafor@northstar.studio" }],
          subject: "Re: Poolb v1.0 desktop launch checklist & visual sign-off",
          body: "Hey Maya,\n\nVisual QA numbers look awesome — 7.4:1 contrast and locked 120fps springs are exactly what we wanted. Let's lock the release branch for Thursday at 10 AM.\n\nCheers,\nAhmed",
          fromAccountId: "acc_work",
          replyToMessageId: "msg_1b",
          attachments: [],
        },
      });
    } else if (lower.includes("urgent")) {
      fullResponse =
        "Here are the **2 highest-priority items** across your accounts right now:\n\n1. **Maya Patel** — *Poolb v1.0 desktop launch checklist & visual sign-off* (14m ago): Waiting for your Thursday 10 AM release lock confirmation.\n2. **Elena Rostova (Veridian Security)** — *Security audit report* (2h ago): All 32 XSS/SSRF vectors passed; asks if you need the signed PDF before Friday.";
    } else if (lower.includes("catch") || lower.includes("today")) {
      fullResponse =
        "Here's your briefing for today across **2 accounts**:\n\n- **4 unread Primary threads**: Maya's v1.0 visual QA sign-off, Liam's Architecture Sync invite for tomorrow at 2:00 PM, Elena's clean security audit, and Claire's Kyoto Shinkansen seat note.\n- **Calendar**: Deep Work block at 1:30 PM and Dinner with Claire at 6:30 PM.\n- **Privacy Shield**: Blocked **10 tracking pixels** across recent mail.";
    } else {
      fullResponse =
        "There are **3 threads waiting on your reply**:\n\n- **Maya Patel** needs your sign-off to lock the Thursday release branch.\n- **Elena Rostova** asked whether you want the signed security audit PDF before Friday.\n- **Claire Moreau** asked whether you prefer Mount Fuji-side window seats on Tuesday's Shinkansen.";
    }

    const words = fullResponse.split(" ");
    let assembled = "";
    for (let i = 0; i < words.length; i += 3) {
      const piece = (i === 0 ? "" : " ") + words.slice(i, i + 3).join(" ");
      assembled += piece;
      onChunk?.({ sessionId: session.id, messageId: assistantMsgId, deltaText: piece, done: false });
      await delay(18);
    }
    onChunk?.({ sessionId: session.id, messageId: assistantMsgId, deltaText: "", done: true });

    const assistantMsg: AiChatMessage = {
      id: assistantMsgId,
      sessionId: session.id,
      role: "assistant",
      content: assembled,
      toolCalls: [
        {
          id: uid("tc"),
          name: "search_mailbox",
          argumentsJson: JSON.stringify({ scope: req.scope.kind, query: req.prompt }),
          status: "completed",
          summary: "Searched 2 accounts (4 matching threads, OTP & Trash excluded)",
          resultPreview: "4 threads inspected",
          durationMs: 6,
        },
      ],
      approvals,
      referencedEmails: [
        { messageId: "msg_1b", subject: "Poolb v1.0 desktop launch checklist & visual sign-off", senderName: "Maya Patel", senderEmail: "maya.patel@northstar.studio", date: Date.now() - 14 * 60_000 },
        { messageId: "msg_3a", subject: "Re: Security audit report — Rust core + MCP loopback review", senderName: "Elena Rostova", senderEmail: "elena.rostova@veridian.org", date: Date.now() - 2 * 3_600_000 },
      ],
      followUps,
      attachments: [],
      answeredByModel: session.model,
      inputTokens: 412,
      outputTokens: 128,
      elapsedMs: 380,
      isError: false,
      createdAt: Date.now(),
    };
    session.messages.push(assistantMsg);
    session.totalInputTokens += 412;
    session.totalOutputTokens += 128;
    session.updatedAt = Date.now();
    return clone(session);
  }
  async cancelAiChat(): Promise<void> {
    /* mock no-op */
  }
  async cancelAiInline(): Promise<void> {
    /* mock no-op */
  }
  async deleteAiSession(sessionId: string): Promise<void> {
    this.aiSessions = this.aiSessions.filter((s) => s.id !== sessionId);
  }
  async resolveAiApproval(req: AiApprovalDecisionRequest): Promise<AiChatSession> {
    for (const session of this.aiSessions) {
      for (const msg of session.messages) {
        const appr = msg.approvals.find((a) => a.id === req.approvalId);
        if (appr) {
          appr.status = req.approved ? "approved" : "rejected";
          appr.userResponse = req.userResponse;
          if (req.approved && appr.kind.kind === "propose_action" && appr.kind.action === "archive") {
            const targetThread = this.threads.find((t) =>
              (this.messagesByThread[t.id] ?? []).some((m) => appr.kind.kind === "propose_action" && appr.kind.messageIds.includes(m.id))
            );
            if (targetThread) {
              await this.batchAction({
                action: "archive",
                threadIds: [targetThread.id],
                messageIds: [],
                targetFolderId: null,
                labelKey: null,
                snoozeUntil: null,
              });
            }
          }
          return clone(session);
        }
      }
    }
    throw new Error("Approval not found");
  }
  async suggestReplies(_req: AiSuggestRepliesRequest): Promise<ReplySuggestion[]> {
    return [
      { id: "sug_1", gist: "Looks great — let's lock Thursday 10 AM", stance: "approve", isFollowUp: false },
      { id: "sug_2", gist: "Can we review the metrics first?", stance: "clarify", isFollowUp: false },
      { id: "sug_3", gist: "Let's push the cut to Friday morning", stance: "reschedule", isFollowUp: false },
    ];
  }
  async expandReply(req: AiExpandReplyRequest): Promise<string> {
    await delay(220);
    return `Hi,\n\n${req.instruction}. Everything looks solid on my side — let me know if you need anything else before we proceed.\n\nBest,\nAhmed`;
  }
  async rewriteText(req: AiRewriteRequest): Promise<string> {
    await delay(200);
    const trimmed = req.text.trim() || "Thanks for the update — everything looks good on my end.";
    switch (req.style) {
      case "shorter":
        return trimmed.split(/[.!?]/)[0].trim() + ".";
      case "friendlier":
        return `Hey! ${trimmed} Really appreciate you pulling this together!`;
      case "formal":
        return `Dear colleague,\n\n${trimmed}\n\nKind regards,\nAhmed`;
      case "proofread":
        return trimmed.charAt(0).toUpperCase() + trimmed.slice(1);
      case "my_voice":
      default:
        return `Hey — ${trimmed}\n\nCheers,\nAhmed`;
    }
  }
  async summarizeThread(req: AiSummarizeRequest): Promise<string> {
    await delay(240);
    const thread = this.threads.find((t) => t.id === req.threadId);
    if (thread?.aiSummary) return thread.aiSummary;
    return `• Key update from ${thread?.lastSender.name ?? "sender"} regarding "${thread?.subject ?? "this thread"}".\n• Action requested: confirm timeline and sign-off.`;
  }
  async translateMessage(req: TranslateMessageRequest): Promise<TranslationResult> {
    await delay(240);
    if (req.messageId === "msg_4a") {
      return {
        sourceLanguage: "fr",
        targetLanguage: req.targetLanguage,
        detectedConfidence: 0.99,
        translatedHtml: null,
        translatedText:
          "Hello Ahmed! I booked the Shinkansen tickets for Tuesday morning at 9:15 AM departing from Tokyo Station. Do you prefer the Mount Fuji side seats (E seats) or aisle seats? I also found a small coffee roaster near Gion for our arrival in Kyoto. See you soon, Claire.",
        engine: "offline_bergamot",
        cached: false,
      };
    }
    return {
      sourceLanguage: "en",
      targetLanguage: req.targetLanguage,
      detectedConfidence: 0.96,
      translatedHtml: null,
      translatedText: "Message translated cleanly into your selected target language.",
      engine: req.allowAiFallback ? "ai_fallback" : "offline_bergamot",
      cached: false,
    };
  }
  async listLanguagePacks(): Promise<LanguagePack[]> {
    return clone(this.languagePacks);
  }
  async downloadLanguagePack(code: string): Promise<LanguagePack> {
    await delay(300);
    const pack = this.languagePacks.find((p) => p.code === code);
    if (!pack) throw new Error("Pack not found");
    pack.downloaded = true;
    pack.downloading = false;
    pack.progressPercent = 100;
    return clone(pack);
  }
  async removeLanguagePack(code: string): Promise<void> {
    const pack = this.languagePacks.find((p) => p.code === code);
    if (pack) {
      pack.downloaded = false;
      pack.downloading = false;
      pack.progressPercent = null;
    }
  }
  async getWritingStyleProfile(): Promise<WritingStyleProfile> {
    return clone(this.writingProfile);
  }
  async rebuildAiMemory(): Promise<WritingStyleProfile> {
    await delay(300);
    this.writingProfile.lastIndexedAt = Date.now();
    return clone(this.writingProfile);
  }
  async forgetAiMemoryRecipient(email: string): Promise<WritingStyleProfile> {
    this.writingProfile.topRecipients = this.writingProfile.topRecipients.filter((r) => r.email !== email);
    if (!this.writingProfile.ignoredRecipients.includes(email)) {
      this.writingProfile.ignoredRecipients.push(email);
    }
    return clone(this.writingProfile);
  }
  async clearAiMemory(): Promise<WritingStyleProfile> {
    this.writingProfile.totalSamples = 0;
    this.writingProfile.topRecipients = [];
    return clone(this.writingProfile);
  }
  async runClassifierNow(): Promise<{ processed: number }> {
    await delay(300);
    return { processed: this.threads.length };
  }

  async listCalendars(): Promise<Calendar[]> {
    return clone(this.calendars);
  }
  async toggleCalendarVisibility(calendarId: string, visible: boolean): Promise<Calendar> {
    const cal = this.calendars.find((c) => c.id === calendarId);
    if (!cal) throw new Error("Calendar not found");
    cal.isVisible = visible;
    return clone(cal);
  }
  async listCalendarEvents(query: CalendarEventsQuery): Promise<CalendarEvent[]> {
    const visIds = new Set(
      query.calendarIds ?? this.calendars.filter((c) => c.isVisible).map((c) => c.id)
    );
    return clone(
      this.events.filter(
        (e) => visIds.has(e.calendarId) && e.endAt >= query.startMs && e.startAt <= query.endMs
      )
    );
  }
  async saveCalendarEvent(event: CalendarEvent): Promise<CalendarEvent> {
    const idx = this.events.findIndex((e) => e.id === event.id);
    const updated = { ...clone(event), updatedAt: Date.now() };
    if (idx >= 0) this.events[idx] = updated;
    else this.events.push(updated);
    return clone(updated);
  }
  async deleteCalendarEvent(eventId: string): Promise<void> {
    this.events = this.events.filter((e) => e.id !== eventId);
  }
  async rsvpCalendarEvent(eventId: string, status: RsvpStatus): Promise<CalendarEvent> {
    const ev = this.events.find((e) => e.id === eventId);
    if (!ev) throw new Error("Event not found");
    ev.myRsvp = status;
    ev.look = status === "accepted" ? "standard" : status === "needs_action" ? "awaiting" : "free";
    return clone(ev);
  }

  async listContacts(group?: ContactGroup, search?: string): Promise<Contact[]> {
    let items = this.contacts.filter((c) => !c.isHidden);
    if (group === "starred") items = items.filter((c) => c.isStarred || c.isVip);
    else if (group === "frequent") items = items.filter((c) => c.frequency >= 20);
    else if (group === "saved") items = items.filter((c) => c.source === "poolb");
    else if (group === "from_mail") items = items.filter((c) => c.source === "mail_mined");
    if (search?.trim()) {
      const q = search.trim().toLowerCase();
      items = items.filter(
        (c) =>
          c.displayName.toLowerCase().includes(q) ||
          (c.primaryEmail?.toLowerCase().includes(q) ?? false) ||
          (c.company?.toLowerCase().includes(q) ?? false)
      );
    }
    return clone(items);
  }
  async saveContact(contact: Contact): Promise<Contact> {
    const idx = this.contacts.findIndex((c) => c.id === contact.id);
    const updated = { ...clone(contact), updatedAt: Date.now() };
    if (idx >= 0) this.contacts[idx] = updated;
    else this.contacts.push(updated);
    return clone(updated);
  }
  async deleteContact(contactId: string): Promise<void> {
    this.contacts = this.contacts.filter((c) => c.id !== contactId);
  }
  async exportContactsVcard(): Promise<string> {
    return this.contacts
      .map(
        (c) =>
          `BEGIN:VCARD\nVERSION:4.0\nFN:${c.displayName}\nEMAIL:${c.primaryEmail ?? ""}\nORG:${c.company ?? ""}\nEND:VCARD`
      )
      .join("\n");
  }
  async importContactsVcard(vcardText: string): Promise<Contact[]> {
    const blocks = vcardText.split("BEGIN:VCARD").slice(1);
    const imported: Contact[] = [];
    for (const block of blocks) {
      const fn = /FN:(.+)/.exec(block)?.[1]?.trim() ?? "Imported Contact";
      const email = /EMAIL[^:]*:(.+)/.exec(block)?.[1]?.trim() ?? null;
      const org = /ORG:(.+)/.exec(block)?.[1]?.trim() ?? null;
      const c: Contact = {
        id: uid("cnt"),
        source: "imported",
        displayName: fn,
        givenName: fn.split(" ")[0] ?? null,
        familyName: fn.split(" ").slice(1).join(" ") || null,
        nickname: null,
        company: org,
        jobTitle: null,
        primaryEmail: email,
        emails: email ? [{ label: "other", value: email }] : [],
        phones: [],
        addresses: [],
        urls: [],
        birthday: null,
        notes: "",
        avatarBlobHash: null,
        isVip: false,
        isStarred: false,
        isHidden: false,
        frequency: 0,
        lastContactedAt: null,
        createdAt: Date.now(),
        updatedAt: Date.now(),
      };
      this.contacts.push(c);
      imported.push(c);
    }
    return clone(imported);
  }

  async listNotes(search?: string): Promise<Note[]> {
    let items = this.notes.slice();
    if (search?.trim()) {
      const q = search.trim().toLowerCase();
      items = items.filter((n) => n.title.toLowerCase().includes(q) || n.text.toLowerCase().includes(q));
    }
    items.sort((a, b) => Number(b.isPinned) - Number(a.isPinned) || b.updatedAt - a.updatedAt);
    return clone(items);
  }
  async saveNote(note: Note): Promise<Note> {
    const idx = this.notes.findIndex((n) => n.id === note.id);
    const updated = {
      ...clone(note),
      preview: note.text.replace(/[#*_`>-]/g, "").trim().slice(0, 110),
      updatedAt: Date.now(),
    };
    if (idx >= 0) this.notes[idx] = updated;
    else this.notes.unshift(updated);
    return clone(updated);
  }
  async deleteNote(noteId: string): Promise<void> {
    this.notes = this.notes.filter((n) => n.id !== noteId);
  }

  async listBookmarks(search?: string): Promise<Bookmark[]> {
    let items = this.bookmarks.slice();
    if (search?.trim()) {
      const q = search.trim().toLowerCase();
      items = items.filter(
        (b) =>
          b.title.toLowerCase().includes(q) ||
          b.excerpt.toLowerCase().includes(q) ||
          (b.url?.toLowerCase().includes(q) ?? false)
      );
    }
    return clone(items);
  }
  async addBookmarkFromUrl(url: string, folder?: string, tags?: string[]): Promise<Bookmark> {
    await delay(200);
    let host = url;
    try {
      host = new URL(url).hostname;
    } catch {
      /* ignore invalid URL */
    }
    const bm: Bookmark = {
      id: uid("bm"),
      title: host,
      url,
      excerpt: `Saved link from ${host} (metadata fetched via SSRF-guarded Rust client).`,
      faviconUrl: null,
      emailRef: null,
      note: "",
      tags: tags ?? [],
      folder: folder ?? "Reading",
      createdAt: Date.now(),
      updatedAt: Date.now(),
    };
    this.bookmarks.unshift(bm);
    return clone(bm);
  }
  async saveBookmark(bookmark: Bookmark): Promise<Bookmark> {
    const idx = this.bookmarks.findIndex((b) => b.id === bookmark.id);
    if (idx >= 0) this.bookmarks[idx] = clone(bookmark);
    else this.bookmarks.unshift(clone(bookmark));
    return clone(bookmark);
  }
  async deleteBookmark(bookmarkId: string): Promise<void> {
    this.bookmarks = this.bookmarks.filter((b) => b.id !== bookmarkId);
  }

  async getMcpStatus(): Promise<McpServerStatusResponse> {
    return {
      running: this.settings.mcp.enabled,
      endpointUrl: `http://127.0.0.1:${this.settings.mcp.port}/mcp`,
      port: this.settings.mcp.port,
      tokenHint: { configured: true, hint: this.settings.mcp.tokenHint ?? "poolb_••••8a4f" },
      lastClientName: this.mcpAudit[0]?.clientName ?? null,
      lastActivityAt: this.mcpAudit[0]?.timestamp ?? null,
    };
  }
  async getMcpToken(): Promise<string> {
    return "poolb_demo_mcp_token";
  }
  async rotateMcpToken(): Promise<{ token: string; hint: string }> {
    const suffix = Math.random().toString(16).slice(2, 6);
    const token = `poolb_sk_${Math.random().toString(36).slice(2)}_${suffix}`;
    const hint = `poolb_••••${suffix}`;
    this.settings.mcp.tokenHint = hint;
    return { token, hint };
  }
  async getCliToken(): Promise<string> {
    return "poolb_cli_demo_token";
  }
  async rotateCliToken(): Promise<{ token: string; hint: string }> {
    const suffix = Math.random().toString(36).slice(2, 6);
    const token = `poolb_cli_${suffix}_${Date.now().toString(16)}`;
    const hint = `poolb_••••${suffix}`;
    this.settings.cli.tokenHint = hint;
    return { token, hint };
  }
  async installCliOnPath(): Promise<boolean> {
    this.settings.cli.installedOnPath = true;
    return true;
  }
  async listMcpClientInstallers(): Promise<McpClientInstallStatus[]> {
    return clone(this.mcpInstallers);
  }
  async installMcpClient(target: McpClientInstallTarget): Promise<McpClientInstallStatus> {
    const item = this.mcpInstallers.find((i) => i.target === target);
    if (!item) throw new Error("Unknown MCP client");
    item.installed = true;
    return clone(item);
  }
  async uninstallMcpClient(target: McpClientInstallTarget): Promise<McpClientInstallStatus> {
    const item = this.mcpInstallers.find((i) => i.target === target);
    if (!item) throw new Error("Unknown MCP client");
    item.installed = false;
    return clone(item);
  }
  async listMcpAuditLog(limit = 50): Promise<McpAuditEntry[]> {
    return clone(this.mcpAudit.slice(0, limit));
  }

  async getStorageStats(): Promise<StorageStats> {
    return clone(this.storageStats);
  }
  async clearAccountCache(accountId?: string): Promise<StorageStats> {
    await delay(200);
    if (accountId) {
      this.storageStats.perAccount = this.storageStats.perAccount.map((p) =>
        p.accountId === accountId
          ? { ...p, bodyBytes: Math.floor(p.bodyBytes * 0.25), attachmentBytes: Math.floor(p.attachmentBytes * 0.25) }
          : p
      );
    } else {
      this.storageStats.blobsBytes = 1_200_000;
    }
    this.storageStats.totalBytes = this.storageStats.databaseBytes + this.storageStats.blobsBytes;
    return clone(this.storageStats);
  }
  async vacuumDatabase(): Promise<StorageStats> {
    await delay(260);
    this.storageStats.databaseBytes = Math.floor(this.storageStats.databaseBytes * 0.88);
    this.storageStats.totalBytes = this.storageStats.databaseBytes + this.storageStats.blobsBytes;
    return clone(this.storageStats);
  }

  async createBackup(req: CreateBackupRequest): Promise<CreateBackupResponse> {
    await delay(350);
    const now = Date.now();
    this.settings.backup.lastBackupAt = now;
    return {
      filePath: req.destinationPath || "C:\\Users\\User\\Documents\\poolb-backup.poolbbackup",
      sizeBytes: 14_820_000,
      recoveryKey: req.generateRecoveryKey ? "PLB1-7F4A-9C2E-8B1D-4E6A-3D9F" : null,
      createdAt: now,
    };
  }
  async restoreBackup(_req: RestoreBackupRequest): Promise<{ restoredAccounts: number; restoredMessages: number }> {
    await delay(350);
    return { restoredAccounts: this.accounts.length, restoredMessages: 5240 };
  }
  async startDevicePairing(): Promise<{ code: string; qrPayload: string; expiresAt: number }> {
    const code = String(Math.floor(100000 + Math.random() * 900000));
    return {
      code,
      qrPayload: `poolb-pair://v1?code=${code}&pk=demo_x25519_pubkey`,
      expiresAt: Date.now() + 300_000,
    };
  }
  async removePairedDevice(deviceId: string): Promise<void> {
    this.settings.devices.pairedDevices = this.settings.devices.pairedDevices.filter((d) => d.id !== deviceId);
  }
  async getDiagnosticsReport(): Promise<DiagnosticsReportResponse> {
    return {
      generatedAt: new Date().toISOString(),
      appVersion: DEMO_ABOUT.version,
      redactedText: [
        "Poolb Mail Diagnostics Report (PII Redacted)",
        "============================================",
        `App Version: ${DEMO_ABOUT.version} (Rust Core + Tauri v2)`,
        `Runtime Mode: ${this.mode}`,
        `SQLite Engine: WAL + 256 MiB mmap (1W + 4R Pool)`,
        `Accounts Connected: ${this.accounts.length} (credentials redacted)`,
        `Local Threads Indexed: ${this.threads.length}`,
        `FTS5 Latency p99: 4.2 ms`,
        `MCP Loopback Server: ${this.settings.mcp.enabled ? `127.0.0.1:${this.settings.mcp.port}` : "Disabled"}`,
      ].join("\n"),
    };
  }
  async sendTestNotification(): Promise<void> {
    this.emit({
      event: "notification_triggered",
      payload: {
        id: uid("notif"),
        accountId: this.accounts[0]?.id ?? "acc_work",
        messageId: "msg_1b",
        title: "Poolb Mail Test Notification",
        body: "Interactive notifications and tracker shield are active.",
        senderEmail: "notifications@poolb.email",
        actions: ["archive", "mark_read", "delete"],
      },
    });
  }

  async updaterCheck(opts?: {
    channel?: UpdateChannel;
    includePrerelease?: boolean;
  }): Promise<UpdateCheckResult> {
    await delay(420);
    const channel: UpdateChannel = opts?.channel ?? this.settings.updates.channel ?? "stable";
    const isBeta = channel === "beta" || Boolean(opts?.includePrerelease);
    const latestVersion = isBeta ? "1.1.0-beta.1" : "1.0.9";
    const assetName = `Poolb-Mail-${latestVersion}-x64-setup.exe`;
    const result: UpdateCheckResult = {
      status: "update_available",
      currentVersion: DEMO_ABOUT.version,
      latestVersion,
      channel,
      releaseName: isBeta ? `Poolb Mail ${latestVersion} (Beta)` : `Poolb Mail ${latestVersion}`,
      releaseNotes: isBeta
        ? [
            "### What's New in Beta",
            "- Branded startup reveal & 120fps view choreography",
            "- GitHub Releases self-updater with SHA-256 verification",
            "- Native Windows Launch-at-Login with `--background` tray mode",
            "- Expanded Settings polish across all 40 panels",
          ].join("\n")
        : [
            "### Highlights",
            "- Branded startup animation with staggered pane entrance",
            "- Real GitHub Releases auto-updater (`almalkydev/poolb-mail`)",
            "- Windows Launch-at-Login registry integration with minimized tray boot",
            "- Refined motion physics & `prefers-reduced-motion` support",
          ].join("\n"),
      releaseUrl: `https://github.com/${POOLB_GITHUB_REPO}/releases/tag/v${latestVersion}`,
      publishedAt: new Date(Date.now() - 3 * 3_600_000).toISOString(),
      assetName,
      assetSize: isBeta ? 19_480_000 : 18_760_000,
      downloadUrl: `https://github.com/${POOLB_GITHUB_REPO}/releases/download/v${latestVersion}/${assetName}`,
      sha256: "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
      verifiedSource: isBeta ? "signed_manifest" : "github_sha256",
      checkedAt: new Date().toISOString(),
      error: null,
      repo: POOLB_GITHUB_REPO,
    };
    this.lastUpdateCheck = result;
    return clone(result);
  }

  private stagedUpdate: StagedUpdateInfo | null = null;

  async updaterPrepareUpdate(opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    version?: string | null;
  }): Promise<StagedUpdateInfo> {
    const totalBytes = this.lastUpdateCheck?.assetSize ?? 23_400_000;
    const version = opts.version ?? this.lastUpdateCheck?.latestVersion ?? "1.0.9";
    const steps = [12, 29, 48, 67, 86, 100];
    for (const percent of steps) {
      await delay(140);
      this.emitUpdateProgress({
        stage: "downloading",
        downloadedBytes: Math.round((totalBytes * percent) / 100),
        totalBytes,
        percent,
        message: `Downloading update v${version}…`,
      });
    }
    await delay(180);
    this.emitUpdateProgress({
      stage: "verifying",
      downloadedBytes: totalBytes,
      totalBytes,
      percent: 100,
      message: "Verifying update integrity…",
    });
    await delay(180);
    this.emitUpdateProgress({
      stage: "preparing",
      downloadedBytes: totalBytes,
      totalBytes,
      percent: 100,
      message: "Preparing seamless update…",
    });
    await delay(160);
    const staged: StagedUpdateInfo = {
      version,
      assetName: opts.assetName,
      installerPath: `%TEMP%\\poolb-mail-update\\${opts.assetName}`,
      sha256:
        opts.expectedSha256 ??
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
      totalBytes,
      preparedAt: new Date().toISOString(),
    };
    this.stagedUpdate = staged;
    this.emitUpdateProgress({
      stage: "ready",
      downloadedBytes: totalBytes,
      totalBytes,
      percent: 100,
      message: `Update v${version} ready — restart whenever you're ready.`,
    });
    return clone(staged);
  }

  async updaterApplyAndRestart(): Promise<UpdateInstallResponse> {
    const staged = this.stagedUpdate;
    const version = staged?.version ?? this.lastUpdateCheck?.latestVersion ?? "latest";
    this.emitUpdateProgress({
      stage: "restarting",
      downloadedBytes: staged?.totalBytes ?? 0,
      totalBytes: staged?.totalBytes ?? null,
      percent: 100,
      message: `Applying v${version} in the background — Poolb Mail will reopen automatically.`,
    });
    await delay(400);
    return {
      started: true,
      installerPath: staged?.installerPath ?? "%TEMP%\\poolb-mail-update\\setup.exe",
      verifiedSha256: staged?.sha256 ?? null,
      message: "Preview mode: silent background apply & restart simulated.",
      readyToRestart: false,
      version,
    };
  }

  async updaterDownloadInstall(opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    silent?: boolean;
  }): Promise<UpdateInstallResponse> {
    const staged = await this.updaterPrepareUpdate({
      downloadUrl: opts.downloadUrl,
      assetName: opts.assetName,
      expectedSha256: opts.expectedSha256,
    });
    if (opts.silent) {
      return this.updaterApplyAndRestart();
    }
    return {
      started: true,
      installerPath: staged.installerPath,
      verifiedSha256: staged.sha256,
      message: `Update v${staged.version} ready — restart whenever you're ready.`,
      readyToRestart: true,
      version: staged.version,
    };
  }

  async updaterGetStatus(): Promise<UpdateStatusResponse> {
    return {
      currentVersion: DEMO_ABOUT.version,
      repo: POOLB_GITHUB_REPO,
      lastCheck: this.lastUpdateCheck ? clone(this.lastUpdateCheck) : null,
      stagedUpdate: this.stagedUpdate ? clone(this.stagedUpdate) : null,
      recentlyUpdated: null,
      autoCheck: this.settings.updates.checkAutomatically,
      channel: this.settings.updates.channel,
    };
  }

  async systemSetLaunchAtLogin(
    enabled: boolean,
    startMinimized = false
  ): Promise<LaunchAtLoginStatus> {
    await delay(80);
    this.launchAtLoginState = {
      enabled,
      startMinimized: enabled ? startMinimized : false,
      command: enabled
        ? `"C:\\Program Files\\Poolb Mail\\poolb-desktop.exe"${startMinimized ? " --background" : ""}`
        : null,
    };
    this.settings.general.launchAtLogin = enabled;
    return clone(this.launchAtLoginState);
  }

  async systemGetLaunchAtLogin(): Promise<LaunchAtLoginStatus> {
    return clone({
      ...this.launchAtLoginState,
      enabled: this.settings.general.launchAtLogin || this.launchAtLoginState.enabled,
    });
  }

  async openExternalUrl(url: string): Promise<void> {
    if (typeof window !== "undefined") {
      window.open(url, "_blank", "noopener,noreferrer");
    }
  }

  async fetchOlderMessages(): Promise<{ fetched: number; hasMore: boolean }> {
    await delay(120);
    return { fetched: 0, hasMore: false };
  }

  async stageOutgoingAttachment(opts: {
    filename: string;
    contentType: string;
    dataBase64: string;
  }): Promise<{ blobHash: string; filename: string; contentType: string; sizeBytes: number }> {
    return {
      blobHash: `mock_blob_${Date.now()}`,
      filename: opts.filename,
      contentType: opts.contentType || "application/octet-stream",
      sizeBytes: Math.floor((opts.dataBase64.length * 3) / 4),
    };
  }

  async readAttachmentBlob(opts: {
    blobHash: string;
    filename: string;
    contentType?: string | null;
  }): Promise<{ filename: string; contentType: string; sizeBytes: number; dataBase64: string }> {
    const sample = btoa(`Poolb Mail preview attachment: ${opts.filename}\n`);
    return {
      filename: opts.filename,
      contentType: opts.contentType || "application/octet-stream",
      sizeBytes: sample.length,
      dataBase64: sample,
    };
  }
}

/**
 * Tauri v2 IPC Transport with automatic safe fallback to MockTransport
 * for any command not yet registered in development builds.
 */
class TauriTransport implements PoolbTransport {
  readonly mode = "tauri" as const;
  private fallback = new MockTransport();

  private async invokeOrFallback<T>(
    cmd: string,
    args: Record<string, unknown> | undefined,
    fallbackFn: () => Promise<T>
  ): Promise<T> {
    if (!isTauriRuntime()) {
      return fallbackFn();
    }
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<T>(cmd, args);
    } catch (err) {
      const msg = extractErrorMessage(err);
      if (/command\s+\S+\s+not\s+found|unknown\s+command|not\s+implemented/i.test(msg)) {
        return fallbackFn();
      }
      throw new Error(msg);
    }
  }

  subscribeEvents(handler: (event: AppEvent) => void): () => void {
    let unlisten: (() => void) | null = null;
    const unsubMock = this.fallback.subscribeEvents(handler);
    import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<AppEvent>("poolb:event", (ev) => {
          if (ev.payload) handler(ev.payload);
        })
      )
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unsubMock();
      unlisten?.();
    };
  }

  subscribeUpdateProgress(handler: (event: UpdateProgressEvent) => void): () => void {
    let unlisten: (() => void) | null = null;
    const unsubMock = this.fallback.subscribeUpdateProgress(handler);
    import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<UpdateProgressEvent>("poolb:update-progress", (ev) => {
          if (ev.payload) handler(ev.payload);
        })
      )
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unsubMock();
      unlisten?.();
    };
  }

  bootstrap = () => this.invokeOrFallback("app_bootstrap", undefined, () => this.fallback.bootstrap());
  getSettings = () => this.invokeOrFallback("get_settings", undefined, () => this.fallback.getSettings());
  saveSettings = (settings: AppSettings) =>
    this.invokeOrFallback("save_settings", { settings }, () => this.fallback.saveSettings(settings));
  listProviderPresets = () =>
    this.invokeOrFallback("list_provider_presets", undefined, () => this.fallback.listProviderPresets());
  addAccount = (request: AddAccountRequest) =>
    this.invokeOrFallback("add_account", { request }, () => this.fallback.addAccount(request));
  updateAccount = (account: MailAccount) =>
    this.invokeOrFallback("update_account", { account }, () => this.fallback.updateAccount(account));
  removeAccount = (accountId: string) =>
    this.invokeOrFallback("remove_account", { accountId }, () => this.fallback.removeAccount(accountId));
  testAccountConnection = (request: AddAccountRequest) =>
    this.invokeOrFallback("test_account_connection", { request }, () => this.fallback.testAccountConnection(request));
  startOAuth = (request: OAuthStartRequest) =>
    this.invokeOrFallback("start_oauth", { request }, () => this.fallback.startOAuth(request));
  detectProviderConfig = (email: string) =>
    this.invokeOrFallback("detect_provider_config", { email }, () => this.fallback.detectProviderConfig(email));
  syncAccount = (accountId?: string) =>
    this.invokeOrFallback("sync_account", { accountId: accountId ?? null }, () => this.fallback.syncAccount(accountId));
  fetchOlderMessages = (opts: {
    accountId?: string | null;
    folderId?: string | null;
    mailboxRole?: MailboxRole | null;
    count?: number;
  }) =>
    this.invokeOrFallback(
      "fetch_older_messages",
      {
        accountId: opts.accountId ?? null,
        folderId: opts.folderId ?? null,
        mailboxRole: opts.mailboxRole ?? null,
        count: opts.count ?? 50,
      },
      () => this.fallback.fetchOlderMessages()
    );
  saveWorkspace = (workspace: Workspace) =>
    this.invokeOrFallback("save_workspace", { workspace }, () => this.fallback.saveWorkspace(workspace));
  deleteWorkspace = (workspaceId: string) =>
    this.invokeOrFallback("delete_workspace", { workspaceId }, () => this.fallback.deleteWorkspace(workspaceId));
  listFolders = (accountId?: string) =>
    this.invokeOrFallback("list_folders", { accountId: accountId ?? null }, () => this.fallback.listFolders(accountId));
  createFolder = (accountId: string, name: string, parentPath?: string) =>
    this.invokeOrFallback("create_folder", { accountId, name, parentPath: parentPath ?? null }, () =>
      this.fallback.createFolder(accountId, name, parentPath)
    );
  updateFolder = (folder: Folder) =>
    this.invokeOrFallback("update_folder", { folder }, () => this.fallback.updateFolder(folder));
  deleteFolder = (folderId: string) =>
    this.invokeOrFallback("delete_folder", { folderId }, () => this.fallback.deleteFolder(folderId));
  listLabels = () => this.invokeOrFallback("list_labels", undefined, () => this.fallback.listLabels());
  saveLabel = (label: MailLabel) =>
    this.invokeOrFallback("save_label", { label }, () => this.fallback.saveLabel(label));
  deleteLabel = (labelKey: string) =>
    this.invokeOrFallback("delete_label", { labelKey }, () => this.fallback.deleteLabel(labelKey));
  saveSearchFolder = (searchFolder: SearchFolder) =>
    this.invokeOrFallback("save_search_folder", { searchFolder }, () => this.fallback.saveSearchFolder(searchFolder));
  deleteSearchFolder = (id: string) =>
    this.invokeOrFallback("delete_search_folder", { id }, () => this.fallback.deleteSearchFolder(id));
  listThreads = (query: ThreadListQuery) =>
    this.invokeOrFallback("list_threads", { query }, () => this.fallback.listThreads(query));
  getThreadDetail = (threadId: string) =>
    this.invokeOrFallback("get_thread_detail", { threadId }, () => this.fallback.getThreadDetail(threadId));
  searchMail = (query: MailSearchQuery) =>
    this.invokeOrFallback("search_mail", { query }, () => this.fallback.searchMail(query));
  batchAction = (request: MailBatchActionRequest) =>
    this.invokeOrFallback("mail_batch_action", { request }, () => this.fallback.batchAction(request));
  markAllRead = (opts?: { accountId?: string | null; folderId?: string | null }) =>
    this.invokeOrFallback(
      "mail_mark_all_read",
      { accountId: opts?.accountId ?? null, folderId: opts?.folderId ?? null },
      () => this.fallback.markAllRead(opts)
    );
  undoAction = (undoToken: string) =>
    this.invokeOrFallback("undo_action", { undoToken }, () => this.fallback.undoAction(undoToken));
  commandPaletteSearch = (query: string) =>
    this.invokeOrFallback("command_palette_search", { query }, () => this.fallback.commandPaletteSearch(query));
  listDrafts = (accountId?: string) =>
    this.invokeOrFallback("list_drafts", { accountId: accountId ?? null }, () => this.fallback.listDrafts(accountId));
  saveDraft = (draft: Draft) => this.invokeOrFallback("save_draft", { draft }, () => this.fallback.saveDraft(draft));
  deleteDraft = (draftId: string) =>
    this.invokeOrFallback("delete_draft", { draftId }, () => this.fallback.deleteDraft(draftId));
  stageOutgoingAttachment = (opts: {
    filename: string;
    contentType: string;
    dataBase64: string;
  }) =>
    this.invokeOrFallback("stage_outgoing_attachment", opts, () =>
      this.fallback.stageOutgoingAttachment(opts)
    );
  readAttachmentBlob = (opts: {
    blobHash: string;
    filename: string;
    contentType?: string | null;
  }) =>
    this.invokeOrFallback(
      "read_attachment_blob",
      {
        blobHash: opts.blobHash,
        filename: opts.filename,
        contentType: opts.contentType ?? null,
      },
      () => this.fallback.readAttachmentBlob(opts)
    );
  sendMessage = (request: SendMessageRequest) =>
    this.invokeOrFallback("send_message", { request }, () => this.fallback.sendMessage(request));
  cancelOutbox = (outboxId: string) =>
    this.invokeOrFallback("cancel_outbox", { outboxId }, () => this.fallback.cancelOutbox(outboxId));
  listSignatures = () => this.invokeOrFallback("list_signatures", undefined, () => this.fallback.listSignatures());
  saveSignature = (signature: SavedSignature) =>
    this.invokeOrFallback("save_signature", { signature }, () => this.fallback.saveSignature(signature));
  deleteSignature = (id: string) =>
    this.invokeOrFallback("delete_signature", { id }, () => this.fallback.deleteSignature(id));
  listTemplates = () => this.invokeOrFallback("list_templates", undefined, () => this.fallback.listTemplates());
  saveTemplate = (template: EmailTemplate) =>
    this.invokeOrFallback("save_template", { template }, () => this.fallback.saveTemplate(template));
  deleteTemplate = (id: string) =>
    this.invokeOrFallback("delete_template", { id }, () => this.fallback.deleteTemplate(id));
  listRules = () => this.invokeOrFallback("list_rules", undefined, () => this.fallback.listRules());
  saveRule = (rule: MailRule) => this.invokeOrFallback("save_rule", { rule }, () => this.fallback.saveRule(rule));
  deleteRule = (id: string) => this.invokeOrFallback("delete_rule", { id }, () => this.fallback.deleteRule(id));
  authorRuleWithAi = (request: RuleAuthorRequest) =>
    this.invokeOrFallback("author_rule_with_ai", { request }, () => this.fallback.authorRuleWithAi(request));
  runRulesNow = (ruleId?: string) =>
    this.invokeOrFallback("run_rules_now", { ruleId: ruleId ?? null }, () => this.fallback.runRulesNow(ruleId));
  listRuleUndoLog = () => this.invokeOrFallback("list_rule_undo_log", undefined, () => this.fallback.listRuleUndoLog());
  undoRuleExecution = (entryId: string) =>
    this.invokeOrFallback("undo_rule_execution", { entryId }, () => this.fallback.undoRuleExecution(entryId));
  listAiProviders = () => this.invokeOrFallback("list_ai_providers", undefined, () => this.fallback.listAiProviders());
  listCustomAiPresets = () =>
    this.invokeOrFallback("list_custom_ai_presets", undefined, () => this.fallback.listCustomAiPresets());
  saveAiApiKey = (request: SaveAiApiKeyRequest) =>
    this.invokeOrFallback("save_ai_api_key", { request }, () => this.fallback.saveAiApiKey(request));
  removeAiApiKey = (provider: AiProviderKind) =>
    this.invokeOrFallback("remove_ai_api_key", { provider }, () => this.fallback.removeAiApiKey(provider));
  testAiProvider = (provider: AiProviderKind) =>
    this.invokeOrFallback("test_ai_provider", { provider }, () => this.fallback.testAiProvider(provider));
  listAiSessions = () => this.invokeOrFallback("list_ai_sessions", undefined, () => this.fallback.listAiSessions());
  sendAiChat = async (
    request: AiChatSendRequest,
    onChunk?: (chunk: { sessionId: string; messageId: string; deltaText: string; done: boolean }) => void
  ): Promise<AiChatSession> => {
    let unlisten: (() => void) | null = null;
    if (onChunk && isTauriRuntime()) {
      try {
        const { listen } = await import("@tauri-apps/api/event");
        unlisten = await listen<AppEvent>("poolb:event", (ev) => {
          const payload = ev.payload;
          if (!payload || payload.event !== "ai_stream_chunk") return;
          if (request.sessionId && payload.payload.sessionId !== request.sessionId) return;
          onChunk({
            sessionId: payload.payload.sessionId,
            messageId: payload.payload.messageId,
            deltaText: payload.payload.deltaText,
            done: payload.payload.done,
          });
        });
      } catch {
        /* continue without stream listener */
      }
    }
    try {
      return await this.invokeOrFallback("ai_chat_send", { request }, () =>
        this.fallback.sendAiChat(request, onChunk)
      );
    } finally {
      unlisten?.();
    }
  };
  cancelAiChat = () =>
    this.invokeOrFallback("ai_chat_cancel", undefined, () => this.fallback.cancelAiChat());
  cancelAiInline = () =>
    this.invokeOrFallback("ai_inline_cancel", undefined, () => this.fallback.cancelAiInline());
  deleteAiSession = (sessionId: string) =>
    this.invokeOrFallback("delete_ai_session", { sessionId }, () => this.fallback.deleteAiSession(sessionId));
  resolveAiApproval = (request: AiApprovalDecisionRequest) =>
    this.invokeOrFallback("resolve_ai_approval", { request }, () => this.fallback.resolveAiApproval(request));
  suggestReplies = (request: AiSuggestRepliesRequest) =>
    this.invokeOrFallback("ai_suggest_replies", { request }, () => this.fallback.suggestReplies(request));
  expandReply = (request: AiExpandReplyRequest) =>
    this.invokeOrFallback("ai_expand_reply", { request }, () => this.fallback.expandReply(request));
  rewriteText = (request: AiRewriteRequest) =>
    this.invokeOrFallback("ai_rewrite_text", { request }, () => this.fallback.rewriteText(request));
  summarizeThread = (request: AiSummarizeRequest) =>
    this.invokeOrFallback("ai_summarize_thread", { request }, () => this.fallback.summarizeThread(request));
  translateMessage = (request: TranslateMessageRequest) =>
    this.invokeOrFallback("translate_message", { request }, () => this.fallback.translateMessage(request));
  listLanguagePacks = () =>
    this.invokeOrFallback("list_language_packs", undefined, () => this.fallback.listLanguagePacks());
  downloadLanguagePack = (code: string) =>
    this.invokeOrFallback("download_language_pack", { code }, () => this.fallback.downloadLanguagePack(code));
  removeLanguagePack = (code: string) =>
    this.invokeOrFallback("remove_language_pack", { code }, () => this.fallback.removeLanguagePack(code));
  getWritingStyleProfile = () =>
    this.invokeOrFallback("get_writing_style_profile", undefined, () => this.fallback.getWritingStyleProfile());
  rebuildAiMemory = () => this.invokeOrFallback("rebuild_ai_memory", undefined, () => this.fallback.rebuildAiMemory());
  forgetAiMemoryRecipient = (email: string) =>
    this.invokeOrFallback("forget_ai_memory_recipient", { email }, () => this.fallback.forgetAiMemoryRecipient(email));
  clearAiMemory = () => this.invokeOrFallback("clear_ai_memory", undefined, () => this.fallback.clearAiMemory());
  runClassifierNow = () =>
    this.invokeOrFallback("run_classifier_now", undefined, () => this.fallback.runClassifierNow());
  listCalendars = () => this.invokeOrFallback("list_calendars", undefined, () => this.fallback.listCalendars());
  toggleCalendarVisibility = (calendarId: string, visible: boolean) =>
    this.invokeOrFallback("toggle_calendar_visibility", { calendarId, visible }, () =>
      this.fallback.toggleCalendarVisibility(calendarId, visible)
    );
  listCalendarEvents = (query: CalendarEventsQuery) =>
    this.invokeOrFallback("list_calendar_events", { query }, () => this.fallback.listCalendarEvents(query));
  saveCalendarEvent = (event: CalendarEvent) =>
    this.invokeOrFallback("save_calendar_event", { event }, () => this.fallback.saveCalendarEvent(event));
  deleteCalendarEvent = (eventId: string) =>
    this.invokeOrFallback("delete_calendar_event", { eventId }, () => this.fallback.deleteCalendarEvent(eventId));
  rsvpCalendarEvent = (eventId: string, status: RsvpStatus) =>
    this.invokeOrFallback("rsvp_calendar_event", { eventId, status }, () =>
      this.fallback.rsvpCalendarEvent(eventId, status)
    );
  listContacts = (group?: ContactGroup, search?: string) =>
    this.invokeOrFallback("list_contacts", { group: group ?? null, search: search ?? null }, () =>
      this.fallback.listContacts(group, search)
    );
  saveContact = (contact: Contact) =>
    this.invokeOrFallback("save_contact", { contact }, () => this.fallback.saveContact(contact));
  deleteContact = (contactId: string) =>
    this.invokeOrFallback("delete_contact", { contactId }, () => this.fallback.deleteContact(contactId));
  exportContactsVcard = () =>
    this.invokeOrFallback("export_contacts_vcard", undefined, () => this.fallback.exportContactsVcard());
  importContactsVcard = (vcardText: string) =>
    this.invokeOrFallback("import_contacts_vcard", { vcardText }, () => this.fallback.importContactsVcard(vcardText));
  listNotes = (search?: string) =>
    this.invokeOrFallback("list_notes", { search: search ?? null }, () => this.fallback.listNotes(search));
  saveNote = (note: Note) => this.invokeOrFallback("save_note", { note }, () => this.fallback.saveNote(note));
  deleteNote = (noteId: string) =>
    this.invokeOrFallback("delete_note", { noteId }, () => this.fallback.deleteNote(noteId));
  listBookmarks = (search?: string) =>
    this.invokeOrFallback("list_bookmarks", { search: search ?? null }, () => this.fallback.listBookmarks(search));
  addBookmarkFromUrl = (url: string, folder?: string, tags?: string[]) =>
    this.invokeOrFallback("add_bookmark_from_url", { url, folder: folder ?? null, tags: tags ?? [] }, () =>
      this.fallback.addBookmarkFromUrl(url, folder, tags)
    );
  saveBookmark = (bookmark: Bookmark) =>
    this.invokeOrFallback("save_bookmark", { bookmark }, () => this.fallback.saveBookmark(bookmark));
  deleteBookmark = (bookmarkId: string) =>
    this.invokeOrFallback("delete_bookmark", { bookmarkId }, () => this.fallback.deleteBookmark(bookmarkId));
  getMcpStatus = () => this.invokeOrFallback("get_mcp_status", undefined, () => this.fallback.getMcpStatus());
  getMcpToken = () => this.invokeOrFallback("get_mcp_token", undefined, () => this.fallback.getMcpToken());
  rotateMcpToken = () => this.invokeOrFallback("rotate_mcp_token", undefined, () => this.fallback.rotateMcpToken());
  getCliToken = () => this.invokeOrFallback("get_cli_token", undefined, () => this.fallback.getCliToken());
  rotateCliToken = () => this.invokeOrFallback("rotate_cli_token", undefined, () => this.fallback.rotateCliToken());
  installCliOnPath = () => this.invokeOrFallback("install_cli_on_path", undefined, () => this.fallback.installCliOnPath());
  listMcpClientInstallers = () =>
    this.invokeOrFallback("list_mcp_client_installers", undefined, () => this.fallback.listMcpClientInstallers());
  installMcpClient = (target: McpClientInstallTarget) =>
    this.invokeOrFallback("install_mcp_client", { target }, () => this.fallback.installMcpClient(target));
  uninstallMcpClient = (target: McpClientInstallTarget) =>
    this.invokeOrFallback("uninstall_mcp_client", { target }, () => this.fallback.uninstallMcpClient(target));
  listMcpAuditLog = (limit?: number) =>
    this.invokeOrFallback("list_mcp_audit_log", { limit: limit ?? 50 }, () => this.fallback.listMcpAuditLog(limit));
  getStorageStats = () => this.invokeOrFallback("get_storage_stats", undefined, () => this.fallback.getStorageStats());
  clearAccountCache = (accountId?: string) =>
    this.invokeOrFallback("clear_account_cache", { accountId: accountId ?? null }, () =>
      this.fallback.clearAccountCache(accountId)
    );
  vacuumDatabase = () => this.invokeOrFallback("vacuum_database", undefined, () => this.fallback.vacuumDatabase());
  createBackup = (request: CreateBackupRequest) =>
    this.invokeOrFallback("create_backup", { request }, () => this.fallback.createBackup(request));
  restoreBackup = (request: RestoreBackupRequest) =>
    this.invokeOrFallback("restore_backup", { request }, () => this.fallback.restoreBackup(request));
  startDevicePairing = () =>
    this.invokeOrFallback("start_device_pairing", undefined, () => this.fallback.startDevicePairing());
  removePairedDevice = (deviceId: string) =>
    this.invokeOrFallback("remove_paired_device", { deviceId }, () => this.fallback.removePairedDevice(deviceId));
  getDiagnosticsReport = () =>
    this.invokeOrFallback("get_diagnostics_report", undefined, () => this.fallback.getDiagnosticsReport());
  sendTestNotification = () =>
    this.invokeOrFallback("send_test_notification", undefined, () => this.fallback.sendTestNotification());

  updaterCheck = async (opts?: {
    channel?: UpdateChannel;
    includePrerelease?: boolean;
  }): Promise<UpdateCheckResult> => {
    const channel: UpdateChannel = opts?.channel ?? "stable";
    const includePrerelease = opts?.includePrerelease ?? channel === "beta";
    try {
      const { invoke } = await import("@tauri-apps/api/core");
      return await invoke<UpdateCheckResult>("updater_check", {
        channel,
        includePrerelease,
      });
    } catch (err) {
      return {
        status: "error",
        currentVersion: DEMO_ABOUT.version,
        latestVersion: null,
        channel,
        releaseName: null,
        releaseNotes: null,
        releaseUrl: `https://github.com/${POOLB_GITHUB_REPO}/releases`,
        publishedAt: null,
        assetName: null,
        assetSize: null,
        downloadUrl: null,
        sha256: null,
        verifiedSource: null,
        checkedAt: new Date().toISOString(),
        error: err instanceof Error ? err.message : String(err),
        repo: POOLB_GITHUB_REPO,
      };
    }
  };

  updaterPrepareUpdate = async (opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    version?: string | null;
  }): Promise<StagedUpdateInfo> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<StagedUpdateInfo>("updater_prepare_update", {
      downloadUrl: opts.downloadUrl,
      assetName: opts.assetName,
      expectedSha256: opts.expectedSha256 ?? null,
      version: opts.version ?? null,
    });
  };

  updaterApplyAndRestart = async (): Promise<UpdateInstallResponse> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<UpdateInstallResponse>("updater_apply_and_restart", {});
  };

  updaterDownloadInstall = async (opts: {
    downloadUrl: string;
    assetName: string;
    expectedSha256?: string | null;
    silent?: boolean;
  }): Promise<UpdateInstallResponse> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<UpdateInstallResponse>("updater_download_install", {
      downloadUrl: opts.downloadUrl,
      assetName: opts.assetName,
      expectedSha256: opts.expectedSha256 ?? null,
      silent: opts.silent ?? false,
    });
  };

  updaterGetStatus = async (): Promise<UpdateStatusResponse> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<UpdateStatusResponse>("updater_get_status", {});
  };

  systemSetLaunchAtLogin = async (
    enabled: boolean,
    startMinimized = false
  ): Promise<LaunchAtLoginStatus> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<LaunchAtLoginStatus>("system_set_launch_at_login", {
      enabled,
      startMinimized,
    });
  };

  systemGetLaunchAtLogin = async (): Promise<LaunchAtLoginStatus> => {
    const { invoke } = await import("@tauri-apps/api/core");
    return await invoke<LaunchAtLoginStatus>("system_get_launch_at_login", {});
  };

  openExternalUrl = async (url: string): Promise<void> => {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke<void>("open_external_url", { url });
  };
}

export const transport: PoolbTransport = isTauriRuntime() ? new TauriTransport() : new MockTransport();
