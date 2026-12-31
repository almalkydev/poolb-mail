import { create } from "zustand";
import type {
  AboutInfo,
  AiApprovalDecisionRequest,
  AiApprovalRequest,
  AiChatScope,
  AiChatSession,
  AiProviderInfoResponse,
  AiProviderKind,
  AiToolCall,
  AppEvent,
  AppSettings,
  Bookmark,
  Calendar,
  CalendarEvent,
  Contact,
  Draft,
  DraftAttachment,
  EmailAddress,
  Folder,
  InboxTabKind,
  MailAccount,
  MailBatchActionKind,
  MailCategory,
  MailLabel,
  MailProvider,
  MailboxRole,
  Message,
  NotchAction,
  Note,
  ReplyMode,
  SearchFolder,
  SendMessageRequest,
  SyncStatus,
  Thread,
  UndoToastKind,
  Workspace,
} from "../lib/bindings";
import { createDefaultSettings, DEMO_ABOUT } from "../lib/demoData";
import {
  POOLB_GITHUB_REPO,
  extractErrorMessage,
  transport,
  type LaunchAtLoginStatus,
  type RecentlyUpdatedInfo,
  type StagedUpdateInfo,
  type UpdateChannel,
  type UpdateCheckResult,
  type UpdateInstallResponse,
  type UpdateProgressEvent,
} from "../lib/transport";

export type ActiveView = "mail" | "calendar" | "contacts" | "notes" | "bookmarks";

export type RightPaneMode = "reader" | "ai";

export interface UndoToastItem {
  id: string;
  label: string;
  kind: UndoToastKind;
  undoToken: string | null;
  expiresAt: number;
  createdAt: number;
}

export interface AlertItem {
  id: string;
  accountId: string;
  messageId: string;
  title: string;
  body: string;
  senderEmail: string;
  createdAt: number;
  read: boolean;
}

export interface NotchState {
  expanded: boolean;
  activeEvent: {
    id: string;
    title: string;
    subtitle: string;
    otpCode: string | null;
    messageId: string | null;
    actions: NotchAction[];
  } | null;
}

export interface ComposeDraftInit {
  accountId?: string;
  to?: EmailAddress[];
  cc?: EmailAddress[];
  bcc?: EmailAddress[];
  subject?: string;
  body?: string;
  inReplyTo?: string | null;
  references?: string[];
  attachments?: DraftAttachment[];
  replyToMessageId?: string;
  replyMode?: ReplyMode;
  draftId?: string;
  signatureId?: string | null;
}

export interface AddAccountInit {
  provider?: MailProvider;
  email?: string;
  displayName?: string;
  reauth?: boolean;
}

export interface AppModalsState {
  addAccountOpen: boolean;
  addAccountInit: AddAccountInit | null;
  composeOpen: boolean;
  composeInit: ComposeDraftInit | null;
  searchPaletteOpen: boolean;
  settingsOpen: boolean;
  settingsInitialSection: string | null;
  onboardingOpen: boolean;
  alertsOpen: boolean;
  helpOpen: boolean;
}

export interface MailFilterState {
  unreadOnly: boolean;
  withAttachments: boolean;
  starredOnly: boolean;
  searchQuery: string;
}

export interface UpdateUiState {
  checking: boolean;
  installing: boolean;
  restarting: boolean;
  progress: UpdateProgressEvent | null;
  lastCheck: UpdateCheckResult | null;
  stagedUpdate: StagedUpdateInfo | null;
  recentlyUpdated: RecentlyUpdatedInfo | null;
  bannerDismissed: boolean;
  currentVersion: string;
  repo: string;
}

export interface AppState {
  // Bootstrap & Core Data
  initialized: boolean;
  loadingThreads: boolean;
  about: AboutInfo;
  settings: AppSettings;
  accounts: MailAccount[];
  workspaces: Workspace[];
  folders: Folder[];
  labels: MailLabel[];
  searchFolders: SearchFolder[];

  // Navigation & Layout
  activeView: ActiveView;
  activeWorkspaceId: string | null;
  activeAccountId: string | null;
  activeMailboxRole: MailboxRole;
  activeFolderId: string | null;
  activeLabelKey: string | null;
  inboxTab: InboxTabKind;
  rightPaneMode: RightPaneMode;
  sidebarCollapsed: boolean;
  filters: MailFilterState;

  // Threads & Messages
  threads: Thread[];
  threadsById: Record<string, Thread>;
  threadsNextCursor: string | null;
  loadingMoreThreads: boolean;
  unreadInboxThreads: Thread[];
  inboxTabUnreadCounts: Record<"primary" | "updates" | "promotions" | "social", number>;
  selectedThreadIds: string[];
  activeThreadId: string | null;
  activeThread: Thread | null;
  messages: Message[];
  drafts: Draft[];

  // AI
  aiProviders: AiProviderInfoResponse[];
  aiSessions: AiChatSession[];
  activeAiSessionId: string | null;
  aiStreamingText: string;
  aiStreaming: boolean;
  aiPendingUserPrompt: string | null;
  aiLiveToolCalls: AiToolCall[];
  aiPendingApprovals: AiApprovalRequest[];
  aiLastError: string | null;

  // Secondary Views Data
  calendars: Calendar[];
  calendarEvents: CalendarEvent[];
  contacts: Contact[];
  notes: Note[];
  bookmarks: Bookmark[];

  // Chrome, Modals, Toasts, Sync, Notch
  modals: AppModalsState;
  undoToasts: UndoToastItem[];
  alerts: AlertItem[];
  syncStatus: SyncStatus;
  lastSyncAt: number | null;
  notchState: NotchState;
  updateState: UpdateUiState;

  // Actions — Bootstrap & Settings
  bootstrap: () => Promise<void>;
  updateSettings: (updater: (prev: AppSettings) => AppSettings) => Promise<void>;
  setSettings: (settings: AppSettings) => Promise<void>;
  applyDocumentTheme: () => void;

  // Actions — Navigation
  setActiveView: (view: ActiveView) => void;
  setActiveWorkspace: (workspaceId: string | null) => void;
  setActiveAccount: (accountId: string | null) => void;
  selectMailbox: (role: MailboxRole, accountId?: string | null) => void;
  selectFolder: (folderId: string) => void;
  selectLabel: (labelKey: string) => void;
  setInboxTab: (tab: InboxTabKind) => void;
  setRightPaneMode: (mode: RightPaneMode) => void;
  toggleSidebar: () => void;
  setFilters: (patch: Partial<MailFilterState>) => void;

  // Actions — Threads & Messages
  refreshThreads: () => Promise<void>;
  loadMoreThreads: () => Promise<void>;
  openThread: (threadId: string | null) => Promise<void>;
  jumpToUnreadThread: (thread: Thread) => Promise<void>;
  toggleThreadSelection: (threadId: string, multi?: boolean, range?: boolean) => void;
  clearSelection: () => void;
  selectNextThread: (delta: 1 | -1) => void;
  runBatchAction: (
    action: MailBatchActionKind,
    threadIds?: string[],
    opts?: { targetFolderId?: string | null; labelKey?: string | null; snoozeUntil?: number | null; toastLabel?: string }
  ) => Promise<void>;
  markAllAsRead: (opts?: { accountId?: string | null; folderId?: string | null }) => Promise<void>;
  refreshDrafts: () => Promise<void>;
  saveDraft: (draft: Draft) => Promise<Draft>;
  deleteDraft: (draftId: string) => Promise<void>;
  sendMail: (req: SendMessageRequest) => Promise<void>;
  triggerUndo: (toastId?: string) => Promise<void>;
  dismissToast: (toastId: string) => void;
  pushToast: (toast: Omit<UndoToastItem, "id" | "createdAt">) => void;

  // Actions — Accounts & Workspaces
  refreshAccounts: () => Promise<void>;
  syncNow: (accountId?: string) => Promise<void>;
  saveWorkspace: (ws: Workspace) => Promise<void>;
  deleteWorkspace: (wsId: string) => Promise<void>;
  saveLabel: (label: MailLabel) => Promise<void>;
  deleteLabel: (labelKey: string) => Promise<void>;

  // Actions — AI
  refreshAi: () => Promise<void>;
  sendAiPrompt: (prompt: string, scope?: AiChatScope, openMessageId?: string | null) => Promise<void>;
  cancelAiPrompt: () => Promise<void>;
  newAiSession: () => void;
  selectAiSession: (sessionId: string) => void;
  resolveAiApproval: (req: AiApprovalDecisionRequest) => Promise<void>;

  // Actions — Secondary Views
  refreshCalendar: (startMs?: number, endMs?: number) => Promise<void>;
  saveCalendarEvent: (ev: CalendarEvent) => Promise<void>;
  deleteCalendarEvent: (eventId: string) => Promise<void>;
  toggleCalendarVisibility: (calendarId: string, visible: boolean) => Promise<void>;
  refreshContacts: (search?: string) => Promise<void>;
  saveContact: (c: Contact) => Promise<void>;
  deleteContact: (id: string) => Promise<void>;
  refreshNotes: (search?: string) => Promise<void>;
  saveNote: (n: Note) => Promise<void>;
  deleteNote: (id: string) => Promise<void>;
  refreshBookmarks: (search?: string) => Promise<void>;
  addBookmarkUrl: (url: string, folder?: string, tags?: string[]) => Promise<void>;
  saveBookmark: (bm: Bookmark) => Promise<void>;
  deleteBookmark: (id: string) => Promise<void>;

  // Actions — Modals & Chrome
  openAddAccount: (init?: AddAccountInit) => void;
  closeAddAccount: () => void;
  openCompose: (init?: ComposeDraftInit) => void;
  closeCompose: () => void;
  setSearchPaletteOpen: (open: boolean) => void;
  openSettings: (section?: string) => void;
  closeSettings: () => void;
  setOnboardingOpen: (open: boolean) => void;
  setAlertsOpen: (open: boolean) => void;
  setHelpOpen: (open: boolean) => void;
  markAlertsRead: () => void;
  clearAlerts: () => void;
  setNotchExpanded: (expanded: boolean) => void;
  handleBackendEvent: (ev: AppEvent) => void;

  // Actions — Auto-Update & Launch at Login
  checkForUpdates: (opts?: {
    channel?: UpdateChannel;
    includePrerelease?: boolean;
    silent?: boolean;
  }) => Promise<UpdateCheckResult>;
  prepareUpdate: (opts?: { background?: boolean }) => Promise<StagedUpdateInfo | null>;
  applyUpdateAndRestart: () => Promise<UpdateInstallResponse | null>;
  downloadAndInstallUpdate: (silent?: boolean) => Promise<UpdateInstallResponse | null>;
  showUpdateBanner: () => void;
  dismissUpdateBanner: () => void;
  getLaunchAtLogin: () => Promise<LaunchAtLoginStatus>;
  setLaunchAtLogin: (enabled: boolean, startMinimized?: boolean) => Promise<LaunchAtLoginStatus>;
}

function categoryToInboxTab(cat: MailCategory): "primary" | "updates" | "promotions" | "social" {
  if (cat === "updates" || cat === "receipts") return "updates";
  if (cat === "promotions" || cat === "newsletters") return "promotions";
  if (cat === "social") return "social";
  return "primary";
}

function computeTabUnreadCounts(
  unreadThreads: Thread[]
): Record<"primary" | "updates" | "promotions" | "social", number> {
  const counts = { primary: 0, updates: 0, promotions: 0, social: 0 };
  for (const t of unreadThreads) {
    counts[categoryToInboxTab(t.category)] += Math.max(1, t.unreadCount || 1);
  }
  return counts;
}

const TAB_TO_CATEGORIES: Record<InboxTabKind, MailCategory[] | null> = {
  all: null,
  primary: ["primary", "security", "waiting_for_reply"],
  updates: ["updates", "receipts"],
  promotions: ["promotions", "newsletters"],
  social: ["social"],
  newsletters: ["newsletters"],
  receipts: ["receipts"],
  security: ["security"],
  waiting_for_reply: ["waiting_for_reply"],
  custom: null,
};

function applySettingsToDom(settings: AppSettings) {
  if (typeof document === "undefined") return;
  const root = document.documentElement;
  const theme =
    settings.appearance.theme === "system"
      ? window.matchMedia("(prefers-color-scheme: dark)").matches
        ? "dark"
        : "light"
      : settings.appearance.theme;
  root.setAttribute("data-theme", theme);
  root.setAttribute("data-accent", settings.appearance.accent);
  root.setAttribute("data-font", settings.appearance.font);

  const palette = theme === "dark" ? settings.appearance.surfacesDark : settings.appearance.surfacesLight;
  root.style.setProperty("--surface-frame", palette.frame);
  root.style.setProperty("--surface-sidebar", palette.sidebar);
  root.style.setProperty("--surface-list", palette.list);
  root.style.setProperty("--surface-reader", palette.reader);
  root.style.setProperty("--surface-assistant", palette.assistant);
  root.style.setProperty("--app-zoom", String(settings.appearance.zoom));
  root.style.setProperty("--text-scale", String(settings.appearance.textScale));
  root.style.setProperty("--email-scale", String(settings.appearance.emailScale));

  if (settings.appearance.accent === "custom" && settings.appearance.customAccentHex) {
    root.style.setProperty("--accent", settings.appearance.customAccentHex);
    root.style.setProperty("--accent-settings", settings.appearance.customAccentHex);
    root.style.setProperty("--compose-bg", settings.appearance.customAccentHex);
  } else {
    root.style.removeProperty("--accent");
    root.style.removeProperty("--accent-settings");
    root.style.removeProperty("--compose-bg");
  }
}

let eventsSubscribed = false;
let aiChatRequestCounter = 0;
let refreshThreadsSeq = 0;

export const useAppStore = create<AppState>((set, get) => ({
  initialized: false,
  loadingThreads: false,
  about: DEMO_ABOUT,
  settings: createDefaultSettings(),
  accounts: [],
  workspaces: [],
  folders: [],
  labels: [],
  searchFolders: [],

  activeView: "mail",
  activeWorkspaceId: null,
  activeAccountId: null,
  activeMailboxRole: "inbox",
  activeFolderId: null,
  activeLabelKey: null,
  inboxTab: "primary",
  rightPaneMode: "ai",
  sidebarCollapsed: false,
  filters: {
    unreadOnly: false,
    withAttachments: false,
    starredOnly: false,
    searchQuery: "",
  },

  threads: [],
  threadsById: {},
  threadsNextCursor: null,
  loadingMoreThreads: false,
  unreadInboxThreads: [],
  inboxTabUnreadCounts: { primary: 0, updates: 0, promotions: 0, social: 0 },
  selectedThreadIds: [],
  activeThreadId: null,
  activeThread: null,
  messages: [],
  drafts: [],

  aiProviders: [],
  aiSessions: [],
  activeAiSessionId: null,
  aiStreamingText: "",
  aiStreaming: false,
  aiPendingUserPrompt: null,
  aiLiveToolCalls: [],
  aiPendingApprovals: [],
  aiLastError: null,

  calendars: [],
  calendarEvents: [],
  contacts: [],
  notes: [],
  bookmarks: [],

  modals: {
    addAccountOpen: false,
    addAccountInit: null,
    composeOpen: false,
    composeInit: null,
    searchPaletteOpen: false,
    settingsOpen: false,
    settingsInitialSection: null,
    onboardingOpen: false,
    alertsOpen: false,
    helpOpen: false,
  },
  undoToasts: [],
  alerts: [],
  syncStatus: "idle",
  lastSyncAt: Date.now() - 60_000,
  notchState: {
    expanded: false,
    activeEvent: null,
  },
  updateState: {
    checking: false,
    installing: false,
    restarting: false,
    progress: null,
    lastCheck: null,
    stagedUpdate: null,
    recentlyUpdated: null,
    bannerDismissed: false,
    currentVersion: DEMO_ABOUT.version,
    repo: POOLB_GITHUB_REPO,
  },

  applyDocumentTheme: () => {
    applySettingsToDom(get().settings);
  },

  bootstrap: async () => {
    const snap = await transport.bootstrap();
    applySettingsToDom(snap.settings);

    const now = Date.now();
    const isMainWindow =
      typeof window === "undefined" || !new URLSearchParams(window.location.search).get("window");
    const forceOnboarding =
      typeof window !== "undefined" &&
      new URLSearchParams(window.location.search).get("onboarding") === "1";
    const shouldOpenOnboarding =
      isMainWindow && (forceOnboarding || !snap.settings.general.welcomeTourCompleted);

    // Phase 1 (Critical Path): mark initialized immediately with core mail metadata so cold start
    // and startup reveal finish in milliseconds without waiting on CLI probes or secondary tabs.
    set({
      initialized: true,
      about: snap.about,
      settings: snap.settings,
      accounts: snap.accounts,
      workspaces: snap.workspaces,
      folders: snap.folders,
      labels: snap.labels,
      searchFolders: snap.searchFolders,
      lastSyncAt: snap.accounts[0]?.syncState.lastSyncAt ?? now,
      modals: {
        ...get().modals,
        onboardingOpen: shouldOpenOnboarding || get().modals.onboardingOpen,
      },
      updateState: {
        ...get().updateState,
        currentVersion: snap.about.version,
      },
    });

    if (!eventsSubscribed) {
      eventsSubscribed = true;
      transport.subscribeEvents((ev) => get().handleBackendEvent(ev));
      transport.subscribeUpdateProgress((progress) => {
        set((st) => {
          const wasReady = st.updateState.progress?.stage === "ready";
          const isNowReady = progress.stage === "ready";
          return {
            updateState: {
              ...st.updateState,
              progress,
              installing:
                progress.stage === "downloading" ||
                progress.stage === "verifying" ||
                progress.stage === "preparing" ||
                progress.stage === "launching",
              restarting: progress.stage === "restarting",
              bannerDismissed:
                !wasReady && isNowReady ? false : st.updateState.bannerDismissed,
            },
          };
        });
      });
    }

    // Phase 2A (Immediate Local SQLite Hydration): load Drafts, Calendar, Contacts, Notes, and
    // Bookmarks right away in parallel with inbox threads so every secondary tab is pre-populated
    // on fresh start without waiting for slow AI CLI PATH probes.
    const hydrateLocalViews = () => {
      void Promise.allSettled([
        transport.listDrafts(),
        transport.listCalendars(),
        transport.listContacts(),
        transport.listNotes(),
        transport.listBookmarks(),
        transport.listCalendarEvents({
          startMs: now - 30 * 86_400_000,
          endMs: now + 60 * 86_400_000,
          calendarIds: null,
        }),
      ]).then((results) => {
        const [dRes, cRes, coRes, nRes, bRes, evRes] = results;
        set((st) => ({
          drafts: dRes.status === "fulfilled" ? dRes.value : st.drafts,
          calendars: cRes.status === "fulfilled" ? cRes.value : st.calendars,
          contacts: coRes.status === "fulfilled" ? coRes.value : st.contacts,
          notes: nRes.status === "fulfilled" ? nRes.value : st.notes,
          bookmarks: bRes.status === "fulfilled" ? bRes.value : st.bookmarks,
          calendarEvents: evRes.status === "fulfilled" ? evRes.value : st.calendarEvents,
        }));
      });
    };

    // Phase 2B (Deferred Background Probes): AI CLI PATH checks, chat sessions, and updater status
    // run independently so they never block Mail or secondary tabs.
    const hydrateBackgroundServices = () => {
      void Promise.allSettled([
        transport.listAiProviders(),
        transport.listAiSessions(),
        transport.updaterGetStatus(),
      ]).then((results) => {
        const [pRes, sRes, upRes] = results;
        const upStatus = upRes.status === "fulfilled" ? upRes.value : null;
        set((st) => {
          const staged = upStatus?.stagedUpdate ?? st.updateState.stagedUpdate;
          const restoredProgress: UpdateProgressEvent | null =
            staged && !st.updateState.progress
              ? {
                  stage: "ready",
                  downloadedBytes: staged.totalBytes,
                  totalBytes: staged.totalBytes,
                  percent: 100,
                  message: `Update v${staged.version} ready — restart whenever you're ready.`,
                }
              : st.updateState.progress;
          const recentlyUpdated = upStatus?.recentlyUpdated ?? null;
          const nextUndoToasts =
            recentlyUpdated &&
            !st.updateState.recentlyUpdated &&
            !st.undoToasts.some((t) => t.id === `updated-${recentlyUpdated.toVersion}`)
              ? [
                  ...st.undoToasts,
                  {
                    id: `updated-${recentlyUpdated.toVersion}`,
                    label: `Updated to Poolb Mail v${recentlyUpdated.toVersion}`,
                    kind: "rule" as UndoToastKind,
                    undoToken: null,
                    createdAt: Date.now(),
                    expiresAt: Date.now() + 7000,
                  },
                ]
              : st.undoToasts;
          return {
            aiProviders: pRes.status === "fulfilled" ? pRes.value : st.aiProviders,
            aiSessions: sRes.status === "fulfilled" ? sRes.value : st.aiSessions,
            undoToasts: nextUndoToasts,
            updateState: upStatus
              ? {
                  ...st.updateState,
                  currentVersion: upStatus.currentVersion || st.updateState.currentVersion,
                  repo: upStatus.repo || st.updateState.repo,
                  lastCheck: upStatus.lastCheck ?? st.updateState.lastCheck,
                  stagedUpdate: staged,
                  recentlyUpdated: recentlyUpdated ?? st.updateState.recentlyUpdated,
                  progress: restoredProgress,
                }
              : st.updateState,
          };
        });
      });
    };

    if (typeof window !== "undefined") {
      window.setTimeout(hydrateLocalViews, 30);
      window.setTimeout(hydrateBackgroundServices, 300);
    } else {
      hydrateLocalViews();
      hydrateBackgroundServices();
    }

    // Load inbox threads immediately so the first visible screen is populated right away.
    await get().refreshThreads();
  },

  updateSettings: async (updater) => {
    const next = updater(get().settings);
    set({ settings: next });
    applySettingsToDom(next);
    await transport.saveSettings(next);
  },

  setSettings: async (settings) => {
    set({ settings });
    applySettingsToDom(settings);
    await transport.saveSettings(settings);
  },

  setActiveView: (view) => set({ activeView: view }),

  setActiveWorkspace: (workspaceId) => {
    set({
      activeWorkspaceId: workspaceId,
      activeAccountId: null,
      activeView: "mail",
    });
    void get().refreshThreads();
  },

  setActiveAccount: (accountId) => {
    set({
      activeAccountId: accountId,
      activeFolderId: null,
      activeLabelKey: null,
      activeView: "mail",
    });
    void get().refreshThreads();
  },

  selectMailbox: (role, accountId) => {
    set((s) => ({
      activeView: "mail",
      activeMailboxRole: role,
      activeFolderId: null,
      activeLabelKey: null,
      activeAccountId: accountId !== undefined ? accountId : s.activeAccountId,
      selectedThreadIds: [],
    }));
    if (role === "drafts") {
      void get().refreshDrafts();
    }
    void get().refreshThreads();
  },

  selectFolder: (folderId) => {
    const folder = get().folders.find((f) => f.id === folderId);
    set({
      activeView: "mail",
      activeFolderId: folderId,
      activeLabelKey: null,
      activeMailboxRole: folder?.role ?? "other",
      selectedThreadIds: [],
    });
    void get().refreshThreads();
  },

  selectLabel: (labelKey) => {
    set({
      activeView: "mail",
      activeLabelKey: labelKey,
      activeFolderId: null,
      activeMailboxRole: "all",
      selectedThreadIds: [],
    });
    void get().refreshThreads();
  },

  setInboxTab: (tab) => {
    set({ inboxTab: tab, selectedThreadIds: [] });
    void get().refreshThreads();
  },

  setRightPaneMode: (mode) => set({ rightPaneMode: mode }),
  toggleSidebar: () => set((s) => ({ sidebarCollapsed: !s.sidebarCollapsed })),

  setFilters: (patch) => {
    set((s) => ({ filters: { ...s.filters, ...patch } }));
    void get().refreshThreads();
  },

  refreshThreads: async () => {
    const reqSeq = ++refreshThreadsSeq;
    const s = get();
    set({ loadingThreads: true });
    try {
      let accountIds: string[] | null = null;
      if (s.activeAccountId) {
        accountIds = [s.activeAccountId];
      } else if (s.activeWorkspaceId) {
        const ws = s.workspaces.find((w) => w.id === s.activeWorkspaceId);
        if (ws && ws.accountIds.length > 0) accountIds = ws.accountIds;
      }

      const unreadPromise = transport.listThreads({
        accountIds,
        folderId: null,
        mailboxRole: "inbox",
        category: null,
        categories: null,
        labelKey: null,
        triageGroup: null,
        unreadOnly: true,
        starredOnly: false,
        withAttachments: false,
        cursor: null,
        limit: 50,
      });

      let res;
      if (s.filters.searchQuery.trim()) {
        res = await transport.searchMail({
          rawQuery: s.filters.searchQuery,
          accountIds,
          includeTrash: false,
          includeJunk: false,
          unreadOnly: s.filters.unreadOnly,
          starredOnly: s.filters.starredOnly,
          withAttachments: s.filters.withAttachments,
          from: null,
          to: null,
          subject: null,
          category: null,
          labelKey: s.activeLabelKey,
          afterTs: null,
          beforeTs: null,
          cursor: null,
          limit: 100,
        });
      } else {
        const useInboxTabs =
          s.settings.appearance.inboxTabsEnabled &&
          s.activeMailboxRole === "inbox" &&
          !s.activeFolderId &&
          !s.activeLabelKey;

        res = await transport.listThreads({
          accountIds,
          folderId: s.activeFolderId,
          mailboxRole: s.activeFolderId || s.activeLabelKey ? null : s.activeMailboxRole,
          category: null,
          categories: useInboxTabs ? TAB_TO_CATEGORIES[s.inboxTab] : null,
          labelKey: s.activeLabelKey,
          triageGroup: null,
          unreadOnly: s.filters.unreadOnly,
          starredOnly: s.filters.starredOnly,
          withAttachments: s.filters.withAttachments,
          cursor: null,
          limit: 200,
        });
      }

      const unreadRes = await unreadPromise.catch(() => null);
      // Discard stale out-of-order responses so rapid account/tab switching never flickers old mail.
      if (reqSeq !== refreshThreadsSeq) return;
      const unreadInboxThreads = unreadRes ? unreadRes.items : get().unreadInboxThreads;
      const byId: Record<string, Thread> = {};
      for (const t of res.items) byId[t.id] = t;
      set({
        threads: res.items,
        threadsById: byId,
        threadsNextCursor: res.nextCursor ?? null,
        unreadInboxThreads,
        inboxTabUnreadCounts: computeTabUnreadCounts(unreadInboxThreads),
        loadingThreads: false,
      });
    } catch {
      if (reqSeq === refreshThreadsSeq) {
        set({ loadingThreads: false });
      }
    }
  },

  loadMoreThreads: async () => {
    const s = get();
    if (s.loadingMoreThreads) return;
    set({ loadingMoreThreads: true });
    try {
      // If local SQLite reached the end, pull the next 50 older messages straight from the server!
      if (!s.threadsNextCursor) {
        const fetchedRes = await transport.fetchOlderMessages({
          accountId: s.activeAccountId,
          folderId: s.activeFolderId,
          mailboxRole: s.activeFolderId ? null : s.activeMailboxRole,
          count: 50,
        });
        set({ loadingMoreThreads: false });
        if (fetchedRes.fetched > 0) {
          await get().refreshThreads();
        } else {
          get().pushToast({
            label: "You've reached the oldest messages in this folder.",
            kind: "move",
            undoToken: null,
            expiresAt: Date.now() + 2800,
          });
        }
        return;
      }

      let accountIds: string[] | null = null;
      if (s.activeAccountId) {
        accountIds = [s.activeAccountId];
      } else if (s.activeWorkspaceId) {
        const ws = s.workspaces.find((w) => w.id === s.activeWorkspaceId);
        if (ws && ws.accountIds.length > 0) accountIds = ws.accountIds;
      }
      const q = s.filters.searchQuery.trim();
      let res;
      if (q) {
        res = await transport.searchMail({
          rawQuery: q,
          accountIds,
          includeTrash: s.activeMailboxRole === "trash",
          includeJunk: s.activeMailboxRole === "junk",
          unreadOnly: s.filters.unreadOnly,
          starredOnly: s.filters.starredOnly,
          withAttachments: s.filters.withAttachments,
          from: null,
          to: null,
          subject: null,
          category: null,
          labelKey: s.activeLabelKey,
          afterTs: null,
          beforeTs: null,
          cursor: s.threadsNextCursor,
          limit: 100,
        });
      } else {
        const useInboxTabs =
          s.settings.appearance.inboxTabsEnabled &&
          s.activeMailboxRole === "inbox" &&
          !s.activeFolderId &&
          !s.activeLabelKey;
        res = await transport.listThreads({
          accountIds,
          folderId: s.activeFolderId,
          mailboxRole: s.activeFolderId || s.activeLabelKey ? null : s.activeMailboxRole,
          category: null,
          categories: useInboxTabs ? TAB_TO_CATEGORIES[s.inboxTab] : null,
          labelKey: s.activeLabelKey,
          triageGroup: null,
          unreadOnly: s.filters.unreadOnly,
          starredOnly: s.filters.starredOnly,
          withAttachments: s.filters.withAttachments,
          cursor: s.threadsNextCursor,
          limit: 200,
        });
      }
      set((cur) => {
        const merged = [...cur.threads];
        const byId = { ...cur.threadsById };
        for (const t of res.items) {
          if (!byId[t.id]) {
            merged.push(t);
          }
          byId[t.id] = t;
        }
        return {
          threads: merged,
          threadsById: byId,
          threadsNextCursor: res.nextCursor ?? null,
          loadingMoreThreads: false,
        };
      });
    } catch {
      set({ loadingMoreThreads: false });
    }
  },

  jumpToUnreadThread: async (thread) => {
    const targetTab = categoryToInboxTab(thread.category);
    set({
      activeView: "mail",
      activeMailboxRole: "inbox",
      activeFolderId: null,
      activeLabelKey: null,
      inboxTab: targetTab,
      selectedThreadIds: [thread.id],
      rightPaneMode: "reader",
    });
    await get().refreshThreads();
    await get().openThread(thread.id);
  },

  openThread: async (threadId) => {
    if (!threadId) {
      set({ activeThreadId: null, activeThread: null, messages: [] });
      return;
    }
    set({ activeThreadId: threadId, rightPaneMode: "reader" });
    try {
      const detail = await transport.getThreadDetail(threadId);
      set({
        activeThreadId: threadId,
        activeThread: detail.thread,
        messages: detail.messages,
        selectedThreadIds: [threadId],
      });
      if (!detail.thread.isRead && get().settings.reading.markAsReadDelay === "immediately") {
        await transport.batchAction({
          action: "mark_read",
          threadIds: [threadId],
          messageIds: [],
          targetFolderId: null,
          labelKey: null,
          snoozeUntil: null,
        });
        set((s) => {
          const prevUnread = Math.max(1, detail.thread.unreadCount || 1);
          const updated = s.threads.map((t) =>
            t.id === threadId ? { ...t, isRead: true, unreadCount: 0 } : t
          );
          const byId = { ...s.threadsById };
          if (byId[threadId]) byId[threadId] = { ...byId[threadId], isRead: true, unreadCount: 0 };
          const nextUnreadList = s.unreadInboxThreads.filter((t) => t.id !== threadId);
          return {
            threads: updated,
            threadsById: byId,
            unreadInboxThreads: nextUnreadList,
            inboxTabUnreadCounts: computeTabUnreadCounts(nextUnreadList),
            accounts: s.accounts.map((a) =>
              a.id === detail.thread.accountId
                ? { ...a, unreadCount: Math.max(0, a.unreadCount - prevUnread) }
                : a
            ),
            folders: s.folders.map((f) =>
              f.id === detail.thread.folderId
                ? { ...f, unreadCount: Math.max(0, f.unreadCount - prevUnread) }
                : f
            ),
            activeThread: s.activeThread ? { ...s.activeThread, isRead: true, unreadCount: 0 } : null,
          };
        });
      }
    } catch {
      /* ignore missing thread */
    }
  },

  toggleThreadSelection: (threadId, multi = false, range = false) => {
    const s = get();
    if (range && s.activeThreadId) {
      const idxA = s.threads.findIndex((t) => t.id === s.activeThreadId);
      const idxB = s.threads.findIndex((t) => t.id === threadId);
      if (idxA >= 0 && idxB >= 0) {
        const [start, end] = idxA < idxB ? [idxA, idxB] : [idxB, idxA];
        set({ selectedThreadIds: s.threads.slice(start, end + 1).map((t) => t.id) });
        return;
      }
    }
    if (multi) {
      const exists = s.selectedThreadIds.includes(threadId);
      const next = exists
        ? s.selectedThreadIds.filter((id) => id !== threadId)
        : [...s.selectedThreadIds, threadId];
      set({ selectedThreadIds: next });
    } else {
      void get().openThread(threadId);
    }
  },

  clearSelection: () => set({ selectedThreadIds: [], activeThreadId: null, activeThread: null, messages: [] }),

  selectNextThread: (delta) => {
    const { threads, activeThreadId } = get();
    if (threads.length === 0) return;
    const idx = activeThreadId ? threads.findIndex((t) => t.id === activeThreadId) : -1;
    const nextIdx = Math.max(0, Math.min(threads.length - 1, idx + delta));
    void get().openThread(threads[nextIdx].id);
  },

  runBatchAction: async (action, threadIds, opts) => {
    const s = get();
    const targetIds =
      threadIds && threadIds.length > 0
        ? threadIds
        : s.selectedThreadIds.length > 0
          ? s.selectedThreadIds
          : s.activeThreadId
            ? [s.activeThreadId]
            : [];
    if (targetIds.length === 0) return;

    const res = await transport.batchAction({
      action,
      threadIds: targetIds,
      messageIds: [],
      targetFolderId: opts?.targetFolderId ?? null,
      labelKey: opts?.labelKey ?? null,
      snoozeUntil: opts?.snoozeUntil ?? null,
    });

    const removable = action === "archive" || action === "trash" || action === "delete_permanently" || action === "mark_junk" || action === "snooze";
    if (removable && s.activeThreadId && targetIds.includes(s.activeThreadId)) {
      const idx = s.threads.findIndex((t) => t.id === s.activeThreadId);
      const remaining = s.threads.filter((t) => !targetIds.includes(t.id));
      const next =
        s.settings.reading.afterRemovingMessage === "back_to_list"
          ? null
          : remaining[Math.min(idx, remaining.length - 1)]?.id ?? null;
      await get().refreshThreads();
      await get().openThread(next);
    } else {
      await get().refreshThreads();
      if (s.activeThreadId && targetIds.includes(s.activeThreadId)) {
        await get().openThread(s.activeThreadId);
      }
    }

    const labelMap: Partial<Record<MailBatchActionKind, string>> = {
      archive: `Archived ${targetIds.length > 1 ? `${targetIds.length} conversations` : "conversation"}`,
      trash: `Moved ${targetIds.length > 1 ? `${targetIds.length} conversations` : "conversation"} to Trash`,
      delete_permanently: `Deleted ${targetIds.length} permanently`,
      mark_junk: "Marked as Junk",
      mark_read: "Marked as Read",
      mark_unread: "Marked as Unread",
      star: "Starred",
      unstar: "Removed Star",
      snooze: "Snoozed conversation",
      move: "Moved conversation",
      add_label: "Label applied",
      remove_label: "Label removed",
    };

    const toastKind: UndoToastKind =
      action === "archive"
        ? "archive"
        : action === "trash" || action === "delete_permanently"
          ? "delete"
          : action === "snooze"
            ? "snooze"
            : action === "add_label" || action === "remove_label"
              ? "label"
              : "move";

    if (res.undoToken) {
      get().pushToast({
        label: opts?.toastLabel ?? labelMap[action] ?? "Action completed",
        kind: toastKind,
        undoToken: res.undoToken,
        expiresAt: res.undoExpiresAt ?? Date.now() + s.settings.general.undoTimeLimitSecs * 1000,
      });
    }
  },

  refreshDrafts: async () => {
    const drafts = await transport.listDrafts();
    drafts.sort((a, b) => b.updatedAt - a.updatedAt);
    set({ drafts });
  },

  saveDraft: async (draft) => {
    const saved = await transport.saveDraft(draft);
    set((s) => {
      const next = [saved, ...s.drafts.filter((d) => d.id !== saved.id)].sort(
        (a, b) => b.updatedAt - a.updatedAt
      );
      return { drafts: next };
    });
    return saved;
  },

  deleteDraft: async (draftId) => {
    await transport.deleteDraft(draftId);
    set((s) => ({ drafts: s.drafts.filter((d) => d.id !== draftId) }));
  },

  sendMail: async (req) => {
    const res = await transport.sendMessage(req);
    get().pushToast({
      label: req.scheduledAt ? "Message scheduled" : res.undoAvailable ? "Sending message…" : "Message sent",
      kind: "send",
      undoToken: res.undoAvailable ? `outbox:${res.outboxEntry.id}` : null,
      expiresAt: res.outboxEntry.undoUntil ?? Date.now() + 5000,
    });
    const drafts = await transport.listDrafts();
    drafts.sort((a, b) => b.updatedAt - a.updatedAt);
    set({ drafts });
    await get().refreshThreads();
  },

  pushToast: (toast) => {
    const id = `toast_${Date.now()}_${Math.random().toString(36).slice(2, 6)}`;
    const item: UndoToastItem = { ...toast, id, createdAt: Date.now() };
    set((s) => ({ undoToasts: [...s.undoToasts.slice(-3), item] }));
  },

  dismissToast: (toastId) =>
    set((s) => ({ undoToasts: s.undoToasts.filter((t) => t.id !== toastId) })),

  triggerUndo: async (toastId) => {
    const s = get();
    const target = toastId ? s.undoToasts.find((t) => t.id === toastId) : s.undoToasts[s.undoToasts.length - 1];
    if (!target) return;
    set((st) => ({ undoToasts: st.undoToasts.filter((t) => t.id !== target.id) }));
    try {
      if (target.undoToken?.startsWith("outbox:")) {
        const restoredDraft = await transport.cancelOutbox(target.undoToken.slice(7));
        await get().refreshDrafts();
        if (restoredDraft) {
          get().openCompose({
            draftId: restoredDraft.id,
            accountId: restoredDraft.accountId,
            to: restoredDraft.to,
            cc: restoredDraft.cc,
            bcc: restoredDraft.bcc,
            subject: restoredDraft.subject,
            body: restoredDraft.plainBody,
            inReplyTo: restoredDraft.inReplyTo,
            references: restoredDraft.references,
            attachments: restoredDraft.attachments,
            replyToMessageId: restoredDraft.replyToMessageId ?? undefined,
            replyMode: restoredDraft.replyMode ?? undefined,
            signatureId: restoredDraft.signatureId,
          });
        }
        get().pushToast({
          label: "Send cancelled — draft restored",
          kind: "send",
          undoToken: null,
          expiresAt: Date.now() + 3000,
        });
      } else if (target.undoToken) {
        await transport.undoAction(target.undoToken);
      }
      await get().refreshThreads();
    } catch (err) {
      get().pushToast({
        label: `Could not undo: ${extractErrorMessage(err)}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
    }
  },

  refreshAccounts: async () => {
    const snap = await transport.bootstrap();
    set({
      accounts: snap.accounts,
      workspaces: snap.workspaces,
      folders: snap.folders,
      labels: snap.labels,
    });
  },

  syncNow: async (accountId) => {
    set({ syncStatus: "syncing" });
    await transport.syncAccount(accountId);
    await get().refreshThreads();
    set({ syncStatus: "idle", lastSyncAt: Date.now() });
  },

  saveWorkspace: async (ws) => {
    const saved = await transport.saveWorkspace(ws);
    set((s) => {
      const exists = s.workspaces.some((w) => w.id === saved.id);
      return {
        workspaces: exists ? s.workspaces.map((w) => (w.id === saved.id ? saved : w)) : [...s.workspaces, saved],
      };
    });
  },

  deleteWorkspace: async (wsId) => {
    await transport.deleteWorkspace(wsId);
    set((s) => ({
      workspaces: s.workspaces.filter((w) => w.id !== wsId),
      activeWorkspaceId: s.activeWorkspaceId === wsId ? null : s.activeWorkspaceId,
    }));
  },

  saveLabel: async (label) => {
    const saved = await transport.saveLabel(label);
    set((s) => {
      const exists = s.labels.some((l) => l.key === saved.key);
      return {
        labels: exists ? s.labels.map((l) => (l.key === saved.key ? saved : l)) : [...s.labels, saved],
      };
    });
  },

  deleteLabel: async (labelKey) => {
    await transport.deleteLabel(labelKey);
    set((s) => ({
      labels: s.labels.filter((l) => l.key !== labelKey),
      activeLabelKey: s.activeLabelKey === labelKey ? null : s.activeLabelKey,
    }));
  },

  refreshAi: async () => {
    const [aiProviders, aiSessions] = await Promise.all([
      transport.listAiProviders(),
      transport.listAiSessions(),
    ]);
    set({ aiProviders, aiSessions });
  },

  sendAiPrompt: async (prompt, scope, openMessageId) => {
    const s = get();
    aiChatRequestCounter += 1;
    const reqId = aiChatRequestCounter;
    set({
      aiStreaming: true,
      aiStreamingText: "",
      aiPendingUserPrompt: prompt,
      aiLiveToolCalls: [],
      aiPendingApprovals: [],
      aiLastError: null,
    });
    try {
      const updated = await transport.sendAiChat(
        {
          sessionId: s.activeAiSessionId,
          prompt,
          scope: scope ?? { kind: "all_accounts" },
          openMessageId: openMessageId ?? s.messages[s.messages.length - 1]?.id ?? null,
          attachments: [],
          providerOverride: null,
          modelOverride: null,
        },
        transport.mode === "mock"
          ? (chunk) => {
              if (reqId !== aiChatRequestCounter) return;
              set((st) => ({
                aiStreamingText: chunk.done ? "" : st.aiStreamingText + chunk.deltaText,
              }));
            }
          : undefined
      );
      if (reqId !== aiChatRequestCounter) return;
      set((st) => {
        const exists = st.aiSessions.some((x) => x.id === updated.id);
        return {
          aiSessions: exists
            ? st.aiSessions.map((x) => (x.id === updated.id ? updated : x))
            : [updated, ...st.aiSessions],
          activeAiSessionId: updated.id,
          aiStreaming: false,
          aiStreamingText: "",
          aiPendingUserPrompt: null,
          aiLiveToolCalls: [],
          aiPendingApprovals: [],
        };
      });
    } catch (err) {
      if (reqId !== aiChatRequestCounter) return;
      const msg = extractErrorMessage(err);
      const isCancelled = msg.toLowerCase().includes("cancel");
      if (!isCancelled) {
        get().pushToast({
          label: msg,
          kind: "move",
          undoToken: null,
          expiresAt: Date.now() + 6500,
        });
      }
      set({
        aiStreaming: false,
        aiStreamingText: "",
        aiPendingUserPrompt: null,
        aiLiveToolCalls: [],
        aiPendingApprovals: [],
        aiLastError: isCancelled ? null : msg,
      });
    }
  },

  cancelAiPrompt: async () => {
    aiChatRequestCounter += 1;
    set({
      aiStreaming: false,
      aiStreamingText: "",
      aiPendingUserPrompt: null,
      aiLiveToolCalls: [],
      aiPendingApprovals: [],
      aiLastError: null,
    });
    try {
      await transport.cancelAiChat();
    } catch {
      /* ignore cancel race */
    }
  },

  newAiSession: () =>
    set({
      activeAiSessionId: null,
      aiStreamingText: "",
      aiPendingUserPrompt: null,
      aiLiveToolCalls: [],
      aiPendingApprovals: [],
      aiLastError: null,
    }),
  selectAiSession: (sessionId) => set({ activeAiSessionId: sessionId }),

  resolveAiApproval: async (req) => {
    set((st) => ({
      aiPendingApprovals: st.aiPendingApprovals.filter((a) => a.id !== req.approvalId),
    }));
    const updated = await transport.resolveAiApproval(req);
    set((st) => {
      const exists = st.aiSessions.some((x) => x.id === updated.id);
      return {
        aiSessions: exists
          ? st.aiSessions.map((x) => (x.id === updated.id ? updated : x))
          : [updated, ...st.aiSessions],
      };
    });
    await Promise.all([get().refreshThreads(), get().refreshDrafts()]);
  },

  refreshCalendar: async (startMs, endMs) => {
    const now = Date.now();
    const [calendars, calendarEvents] = await Promise.all([
      transport.listCalendars(),
      transport.listCalendarEvents({
        startMs: startMs ?? now - 30 * 86_400_000,
        endMs: endMs ?? now + 60 * 86_400_000,
        calendarIds: null,
      }),
    ]);
    set({ calendars, calendarEvents });
  },

  saveCalendarEvent: async (ev) => {
    const saved = await transport.saveCalendarEvent(ev);
    set((s) => {
      const exists = s.calendarEvents.some((e) => e.id === saved.id);
      return {
        calendarEvents: exists
          ? s.calendarEvents.map((e) => (e.id === saved.id ? saved : e))
          : [...s.calendarEvents, saved],
      };
    });
  },

  deleteCalendarEvent: async (eventId) => {
    await transport.deleteCalendarEvent(eventId);
    set((s) => ({ calendarEvents: s.calendarEvents.filter((e) => e.id !== eventId) }));
  },

  toggleCalendarVisibility: async (calendarId, visible) => {
    const updated = await transport.toggleCalendarVisibility(calendarId, visible);
    set((s) => ({
      calendars: s.calendars.map((c) => (c.id === updated.id ? updated : c)),
    }));
    await get().refreshCalendar();
  },

  refreshContacts: async (search) => {
    const contacts = await transport.listContacts(undefined, search);
    set({ contacts });
  },

  saveContact: async (c) => {
    const saved = await transport.saveContact(c);
    set((s) => {
      const exists = s.contacts.some((x) => x.id === saved.id);
      return { contacts: exists ? s.contacts.map((x) => (x.id === saved.id ? saved : x)) : [...s.contacts, saved] };
    });
  },

  deleteContact: async (id) => {
    await transport.deleteContact(id);
    set((s) => ({ contacts: s.contacts.filter((c) => c.id !== id) }));
  },

  refreshNotes: async (search) => {
    const notes = await transport.listNotes(search);
    set({ notes });
  },

  saveNote: async (n) => {
    const saved = await transport.saveNote(n);
    set((s) => {
      const exists = s.notes.some((x) => x.id === saved.id);
      return { notes: exists ? s.notes.map((x) => (x.id === saved.id ? saved : x)) : [saved, ...s.notes] };
    });
  },

  deleteNote: async (id) => {
    await transport.deleteNote(id);
    set((s) => ({ notes: s.notes.filter((n) => n.id !== id) }));
  },

  refreshBookmarks: async (search) => {
    const bookmarks = await transport.listBookmarks(search);
    set({ bookmarks });
  },

  addBookmarkUrl: async (url, folder, tags) => {
    const created = await transport.addBookmarkFromUrl(url, folder, tags);
    set((s) => ({ bookmarks: [created, ...s.bookmarks] }));
  },

  saveBookmark: async (bm) => {
    const saved = await transport.saveBookmark(bm);
    set((s) => {
      const exists = s.bookmarks.some((x) => x.id === saved.id);
      return { bookmarks: exists ? s.bookmarks.map((x) => (x.id === saved.id ? saved : x)) : [saved, ...s.bookmarks] };
    });
  },

  deleteBookmark: async (id) => {
    await transport.deleteBookmark(id);
    set((s) => ({ bookmarks: s.bookmarks.filter((b) => b.id !== id) }));
  },

  openAddAccount: (init) =>
    set((s) => ({
      modals: { ...s.modals, addAccountOpen: true, addAccountInit: init ?? null },
    })),
  closeAddAccount: () =>
    set((s) => ({
      modals: { ...s.modals, addAccountOpen: false, addAccountInit: null },
    })),
  openCompose: (init) =>
    set((s) => ({ modals: { ...s.modals, composeOpen: true, composeInit: init ?? null } })),
  closeCompose: () =>
    set((s) => ({ modals: { ...s.modals, composeOpen: false, composeInit: null } })),
  setSearchPaletteOpen: (open) =>
    set((s) => ({ modals: { ...s.modals, searchPaletteOpen: open } })),
  openSettings: (section) =>
    set((s) => ({
      modals: { ...s.modals, settingsOpen: true, settingsInitialSection: section ?? null },
    })),
  closeSettings: () =>
    set((s) => ({ modals: { ...s.modals, settingsOpen: false, settingsInitialSection: null } })),
  setOnboardingOpen: (open) =>
    set((s) => ({ modals: { ...s.modals, onboardingOpen: open } })),
  setAlertsOpen: (open) => set((s) => ({ modals: { ...s.modals, alertsOpen: open } })),
  setHelpOpen: (open) => set((s) => ({ modals: { ...s.modals, helpOpen: open } })),
  markAlertsRead: () =>
    set((s) => ({ alerts: s.alerts.map((a) => ({ ...a, read: true })) })),
  clearAlerts: () => set({ alerts: [] }),
  markAllAsRead: async (opts) => {
    const scopeAccountId = opts?.accountId ?? null;
    const scopeFolderId = opts?.folderId ?? null;

    // Optimistically clear all unread counts, message flags, and alerts so badges vanish immediately.
    set((s) => {
      const nextThreads = s.threads.map((t) => {
        if (scopeAccountId && t.accountId !== scopeAccountId) return t;
        if (scopeFolderId && t.folderId !== scopeFolderId) return t;
        return t.isRead && t.unreadCount === 0 ? t : { ...t, isRead: true, unreadCount: 0 };
      });
      const nextFolders = s.folders.map((f) => {
        if (scopeAccountId && f.accountId !== scopeAccountId) return f;
        if (scopeFolderId && f.id !== scopeFolderId) return f;
        return f.unreadCount === 0 ? f : { ...f, unreadCount: 0 };
      });
      const nextAccounts = s.accounts.map((acc) => {
        if (scopeAccountId && acc.id !== scopeAccountId) return acc;
        if (!scopeFolderId) {
          return acc.unreadCount === 0 ? acc : { ...acc, unreadCount: 0 };
        }
        const inbox = nextFolders.find((f) => f.accountId === acc.id && f.role === "inbox");
        return inbox ? { ...acc, unreadCount: inbox.unreadCount } : acc;
      });
      return {
        threads: nextThreads,
        threadsById: Object.fromEntries(nextThreads.map((t) => [t.id, t])),
        unreadInboxThreads: scopeAccountId || scopeFolderId
          ? s.unreadInboxThreads.filter(
              (t) =>
                (scopeAccountId && t.accountId !== scopeAccountId) ||
                (scopeFolderId && t.folderId !== scopeFolderId)
            )
          : [],
        inboxTabUnreadCounts:
          scopeAccountId || scopeFolderId
            ? computeTabUnreadCounts(
                s.unreadInboxThreads.filter(
                  (t) =>
                    (scopeAccountId && t.accountId !== scopeAccountId) ||
                    (scopeFolderId && t.folderId !== scopeFolderId)
                )
              )
            : { primary: 0, updates: 0, promotions: 0, social: 0 },
        messages: s.messages.map((m) => (m.isRead ? m : { ...m, isRead: true })),
        folders: nextFolders,
        accounts: nextAccounts,
        alerts: [],
      };
    });

    try {
      await transport.markAllRead({ accountId: scopeAccountId, folderId: scopeFolderId });
      await get().refreshAccounts();
      await get().refreshThreads();
      get().pushToast({
        label: "All notifications cleared — marked as read",
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 3000,
      });
    } catch (err) {
      get().pushToast({
        label: `Could not mark all as read: ${extractErrorMessage(err)}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4500,
      });
    }
  },
  setNotchExpanded: (expanded) =>
    set((s) => ({ notchState: { ...s.notchState, expanded } })),

  handleBackendEvent: (ev) => {
    switch (ev.event) {
      case "settings_changed":
        set({ settings: ev.payload.settings });
        applySettingsToDom(ev.payload.settings);
        break;
      case "account_sync_status": {
        set((s) => {
          const nextAccounts = s.accounts.map((a) =>
            a.id === ev.payload.accountId ? { ...a, syncState: ev.payload.state } : a
          );
          const anySyncing = nextAccounts.some((a) => a.syncState.status === "syncing");
          const anyAuthErr = nextAccounts.some((a) => a.syncState.status === "auth_error");
          const nextOverall: SyncStatus = anySyncing
            ? "syncing"
            : anyAuthErr
              ? "auth_error"
              : ev.payload.state.status;
          return {
            accounts: nextAccounts,
            syncStatus: nextOverall,
            lastSyncAt: ev.payload.state.lastSyncAt ?? s.lastSyncAt,
          };
        });
        if (ev.payload.state.status === "idle") {
          void transport.listFolders().then((folders) => {
            set((s) => ({
              folders,
              accounts: s.accounts.map((acc) => {
                const inbox = folders.find(
                  (f) => f.accountId === acc.id && f.role === "inbox"
                );
                return inbox ? { ...acc, unreadCount: inbox.unreadCount } : acc;
              }),
            }));
          });
          void get().refreshThreads();
        }
        break;
      }
      case "outbox_updated": {
        const entry = ev.payload.entry;
        const outboxToken = `outbox:${entry.id}`;
        if (entry.status === "sent") {
          set((s) => ({
            undoToasts: s.undoToasts.filter((t) => t.undoToken !== outboxToken),
          }));
          get().pushToast({
            label: `Sent "${entry.subject || "(No Subject)"}"`,
            kind: "send",
            undoToken: null,
            expiresAt: Date.now() + 3500,
          });
          void get().refreshDrafts();
          void get().refreshThreads();
        } else if (entry.status === "failed" || entry.status === "maybe_sent") {
          set((s) => ({
            undoToasts: s.undoToasts.filter((t) => t.undoToken !== outboxToken),
            alerts: [
              {
                id: `outbox_err_${entry.id}_${Date.now()}`,
                accountId: entry.accountId,
                messageId: entry.id,
                title:
                  entry.status === "maybe_sent"
                    ? `Delivery uncertain: ${entry.subject || "(No Subject)"}`
                    : `Failed to send: ${entry.subject || "(No Subject)"}`,
                body: entry.failureReason ?? "Check your account SMTP/API settings and try again.",
                senderEmail: entry.to[0]?.email ?? "",
                createdAt: Date.now(),
                read: false,
              },
              ...s.alerts,
            ].slice(0, 50),
          }));
          get().pushToast({
            label:
              entry.status === "maybe_sent"
                ? `Delivery uncertain: ${entry.failureReason ?? "Check Sent before retrying"}`
                : `Send failed: ${entry.failureReason ?? "Check your account settings"}`,
            kind: "send",
            undoToken: null,
            expiresAt: Date.now() + 7500,
          });
          void get().refreshDrafts();
        }
        break;
      }
      case "folders_changed":
        void transport.listFolders().then((folders) => {
          set((s) => ({
            folders,
            accounts: s.accounts.map((acc) => {
              const inbox = folders.find(
                (f) => f.accountId === acc.id && f.role === "inbox"
              );
              return inbox ? { ...acc, unreadCount: inbox.unreadCount } : acc;
            }),
          }));
        });
        break;
      case "threads_delta":
        void get().refreshThreads();
        break;
      case "notification_triggered":
        set((s) => ({
          alerts: [
            {
              id: ev.payload.id,
              accountId: ev.payload.accountId,
              messageId: ev.payload.messageId,
              title: ev.payload.title,
              body: ev.payload.body,
              senderEmail: ev.payload.senderEmail,
              createdAt: Date.now(),
              read: false,
            },
            ...s.alerts,
          ].slice(0, 50),
        }));
        break;
      case "notch_event":
        set({
          notchState: { expanded: true, activeEvent: ev.payload },
        });
        break;
      case "ai_tool_call_updated":
        set((s) => {
          const tc = ev.payload.toolCall;
          const exists = s.aiLiveToolCalls.some((x) => x.id === tc.id);
          return {
            aiLiveToolCalls: exists
              ? s.aiLiveToolCalls.map((x) => (x.id === tc.id ? tc : x))
              : [...s.aiLiveToolCalls, tc],
          };
        });
        break;
      case "ai_approval_requested":
        set((s) => {
          const appr = ev.payload.request;
          if (s.aiPendingApprovals.some((a) => a.id === appr.id)) return s;
          return {
            aiPendingApprovals: [...s.aiPendingApprovals, appr],
          };
        });
        break;
      case "ai_stream_chunk":
        set((s) => {
          if (ev.payload.done) return { aiStreamingText: "" };
          // Ignore late coalesced chunks arriving after sendAiPrompt has already completed or been cancelled.
          if (!s.aiStreaming) return s;
          if (s.activeAiSessionId && s.activeAiSessionId !== ev.payload.sessionId) return s;
          return {
            activeAiSessionId: s.activeAiSessionId ?? ev.payload.sessionId,
            aiStreamingText: s.aiStreamingText + ev.payload.deltaText,
          };
        });
        break;
      case "undo_toast":
        get().pushToast({
          label: ev.payload.label,
          kind: ev.payload.kind,
          undoToken: ev.payload.id,
          expiresAt: ev.payload.expiresAt,
        });
        break;
      default:
        break;
    }
  },

  checkForUpdates: async (opts) => {
    const channel: UpdateChannel = opts?.channel ?? get().settings.updates.channel ?? "stable";
    const includePrerelease = opts?.includePrerelease ?? channel === "beta";
    set((s) => ({
      updateState: {
        ...s.updateState,
        checking: true,
        progress:
          s.updateState.installing ||
          s.updateState.restarting ||
          s.updateState.stagedUpdate
            ? s.updateState.progress
            : null,
      },
    }));
    try {
      const result = await transport.updaterCheck({ channel, includePrerelease });
      const currentStaged = get().updateState.stagedUpdate;
      const keepStaged =
        currentStaged &&
        result.status === "update_available" &&
        result.latestVersion === currentStaged.version
          ? currentStaged
          : null;
      const prevLatest = get().updateState.lastCheck?.latestVersion;
      const shouldShowBanner =
        result.status === "update_available" &&
        (!opts?.silent || !get().updateState.bannerDismissed || result.latestVersion !== prevLatest);
      set((s) => ({
        updateState: {
          ...s.updateState,
          checking: false,
          lastCheck: result,
          stagedUpdate: keepStaged,
          progress: keepStaged
            ? {
                stage: "ready",
                downloadedBytes: keepStaged.totalBytes,
                totalBytes: keepStaged.totalBytes,
                percent: 100,
                message: `Update v${keepStaged.version} ready — restart whenever you're ready.`,
              }
            : s.updateState.installing
              ? s.updateState.progress
              : null,
          currentVersion: result.currentVersion || s.updateState.currentVersion,
          repo: result.repo || s.updateState.repo,
          bannerDismissed: shouldShowBanner ? false : s.updateState.bannerDismissed,
        },
        settings: {
          ...s.settings,
          updates: {
            ...s.settings.updates,
            lastCheckedAt: Date.now(),
          },
        },
      }));
      return result;
    } catch (err) {
      const fallbackErr: UpdateCheckResult = {
        status: "error",
        currentVersion: get().updateState.currentVersion,
        latestVersion: null,
        channel,
        releaseName: null,
        releaseNotes: null,
        releaseUrl: `https://github.com/${get().updateState.repo}/releases`,
        publishedAt: null,
        assetName: null,
        assetSize: null,
        downloadUrl: null,
        sha256: null,
        verifiedSource: null,
        checkedAt: new Date().toISOString(),
        error: extractErrorMessage(err),
        repo: get().updateState.repo,
      };
      set((s) => ({
        updateState: {
          ...s.updateState,
          checking: false,
          lastCheck: fallbackErr,
        },
      }));
      return fallbackErr;
    }
  },

  prepareUpdate: async (opts) => {
    const st = get().updateState;
    const check = st.lastCheck;
    if (!check || check.status !== "update_available" || !check.downloadUrl || !check.assetName) {
      return null;
    }
    if (st.installing || st.restarting) {
      return st.stagedUpdate;
    }
    if (st.stagedUpdate && check.latestVersion && st.stagedUpdate.version === check.latestVersion) {
      return st.stagedUpdate;
    }
    set((s) => ({
      updateState: {
        ...s.updateState,
        installing: true,
        bannerDismissed: opts?.background ? s.updateState.bannerDismissed : false,
        progress: {
          stage: "downloading",
          downloadedBytes: 0,
          totalBytes: check.assetSize,
          percent: 0,
          message: `Downloading update v${check.latestVersion ?? "latest"}…`,
        },
      },
    }));
    try {
      const staged = await transport.updaterPrepareUpdate({
        downloadUrl: check.downloadUrl,
        assetName: check.assetName,
        expectedSha256: check.sha256,
        version: check.latestVersion,
      });
      set((s) => ({
        updateState: {
          ...s.updateState,
          installing: false,
          stagedUpdate: staged,
          bannerDismissed: false,
          progress: {
            stage: "ready",
            downloadedBytes: staged.totalBytes,
            totalBytes: staged.totalBytes,
            percent: 100,
            message: `Update v${staged.version} ready — restart whenever you're ready.`,
          },
        },
      }));
      return staged;
    } catch (err) {
      const message = extractErrorMessage(err);
      set((s) => ({
        updateState: {
          ...s.updateState,
          installing: false,
          progress: {
            stage: "error",
            downloadedBytes: 0,
            totalBytes: check.assetSize,
            percent: 0,
            message,
          },
        },
      }));
      return null;
    }
  },

  applyUpdateAndRestart: async () => {
    const st = get().updateState;
    if (st.restarting) return null;
    const targetVersion = st.stagedUpdate?.version ?? st.lastCheck?.latestVersion ?? "latest";
    set((s) => ({
      updateState: {
        ...s.updateState,
        restarting: true,
        installing: false,
        bannerDismissed: false,
        progress: {
          stage: "restarting",
          downloadedBytes: s.updateState.stagedUpdate?.totalBytes ?? 0,
          totalBytes: s.updateState.stagedUpdate?.totalBytes ?? null,
          percent: 100,
          message: `Applying v${targetVersion} in the background — Poolb Mail will reopen automatically.`,
        },
      },
    }));
    try {
      const res = await transport.updaterApplyAndRestart();
      return res;
    } catch (err) {
      const message = extractErrorMessage(err);
      set((s) => ({
        updateState: {
          ...s.updateState,
          restarting: false,
          stagedUpdate: message.includes("download") ? null : s.updateState.stagedUpdate,
          progress: {
            stage: "error",
            downloadedBytes: 0,
            totalBytes: s.updateState.stagedUpdate?.totalBytes ?? null,
            percent: 0,
            message,
          },
        },
      }));
      return null;
    }
  },

  downloadAndInstallUpdate: async (applyImmediately = false) => {
    const staged = await get().prepareUpdate({ background: false });
    if (!staged) return null;
    if (applyImmediately) {
      return get().applyUpdateAndRestart();
    }
    return {
      started: true,
      installerPath: staged.installerPath,
      verifiedSha256: staged.sha256,
      message: `Update v${staged.version} ready — restart whenever you're ready.`,
      readyToRestart: true,
      version: staged.version,
    };
  },

  showUpdateBanner: () =>
    set((s) => ({
      updateState: {
        ...s.updateState,
        bannerDismissed: false,
      },
    })),

  dismissUpdateBanner: () =>
    set((s) => ({
      updateState: {
        ...s.updateState,
        bannerDismissed: true,
      },
    })),

  getLaunchAtLogin: async () => {
    try {
      return await transport.systemGetLaunchAtLogin();
    } catch {
      return {
        enabled: get().settings.general.launchAtLogin,
        startMinimized: false,
        command: null,
      };
    }
  },

  setLaunchAtLogin: async (enabled, startMinimized = false) => {
    const status = await transport.systemSetLaunchAtLogin(enabled, startMinimized);
    set((s) => ({
      settings: {
        ...s.settings,
        general: {
          ...s.settings.general,
          launchAtLogin: status.enabled,
        },
      },
    }));
    return status;
  },
}));
