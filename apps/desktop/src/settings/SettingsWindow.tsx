import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ChevronLeft, ChevronRight, Info, Minus, Square, X } from "lucide-react";
import type {
  AppSettings,
  DiagnosticsReportResponse,
  EmailTemplate,
  LanguagePack,
  MailRule,
  McpAuditEntry,
  McpClientInstallStatus,
  McpServerStatusResponse,
  RuleUndoEntry,
  SavedSignature,
  StorageStats,
  WritingStyleProfile,
} from "../lib/bindings";
import { isTauriRuntime, transport } from "../lib/transport";
import { useAppStore } from "../stores/useAppStore";
import {
  AccountsPanel,
  CalendarSettingsPanel,
  GeneralPanel,
  MenuBarPanel,
  NotchActionsPanel,
  NotificationsPanel,
  SecurityPanel,
  WorkspacesPanel,
} from "./panels/Group1Core";
import {
  AiHubPanel,
  AiMemoryPanel,
  AiProvidersPanel,
  AskAiPanel,
  AutoSuggestPanel,
  CommandLinePanel,
  EmailClassifierPanel,
  McpPanel,
} from "./panels/Group2Intelligence";
import {
  AppIconPanel,
  AppearancePanel,
  ComposingPanel,
  FontPanel,
  InboxTabsPanel,
  LayoutPanel,
  ReadingPanel,
  SidebarSettingsPanel,
  SignaturesPanel,
  TemplatesPanel,
  TranslationPanel,
} from "./panels/Group3Interface";
import {
  FoldersPanel,
  KeyboardShortcutsPanel,
  LabelsPanel,
  RulesPanel,
  SwipeHoverPanel,
} from "./panels/Group4Organization";
import {
  AboutPanel,
  BackupPanel,
  DevicesPanel,
  DiagnosticsPanel,
  LinkDevicePanel,
  RestorePanel,
  SoftwareUpdatePanel,
  StoragePanel,
} from "./panels/Group5DataSystem";
import { SECTION_BY_ID, SETTINGS_SECTIONS } from "./registry";
import { SettingsProvider } from "./SettingsContext";
import { SettingsSidebar } from "./SettingsSidebar";
import type {
  SettingsContextValue,
  SettingsNavEntry,
  SettingsSectionId,
} from "./types";

export interface SettingsWindowProps {
  onClose?: () => void;
  initialSection?: string | null;
  standalone?: boolean;
}

function normalizeSectionId(raw?: string | null): SettingsSectionId {
  if (!raw) return "general";
  if (raw in SECTION_BY_ID) return raw as SettingsSectionId;
  const lower = raw.toLowerCase();
  const matched = SETTINGS_SECTIONS.find(
    (s) => s.id === lower || s.title.toLowerCase() === lower
  );
  return matched ? matched.id : "general";
}

export const SettingsWindow: React.FC<SettingsWindowProps> = ({
  onClose,
  initialSection,
  standalone = false,
}) => {
  const settings = useAppStore((s) => s.settings);
  const storeUpdateSettings = useAppStore((s) => s.updateSettings);
  const accounts = useAppStore((s) => s.accounts);
  const workspaces = useAppStore((s) => s.workspaces);
  const folders = useAppStore((s) => s.folders);
  const labels = useAppStore((s) => s.labels);
  const searchFolders = useAppStore((s) => s.searchFolders);
  const calendars = useAppStore((s) => s.calendars);
  const aiProviders = useAppStore((s) => s.aiProviders);
  const about = useAppStore((s) => s.about);
  const updateState = useAppStore((s) => s.updateState);
  const checkForUpdates = useAppStore((s) => s.checkForUpdates);
  const prepareUpdate = useAppStore((s) => s.prepareUpdate);
  const applyUpdateAndRestart = useAppStore((s) => s.applyUpdateAndRestart);
  const downloadAndInstallUpdate = useAppStore((s) => s.downloadAndInstallUpdate);
  const getLaunchAtLogin = useAppStore((s) => s.getLaunchAtLogin);
  const setLaunchAtLogin = useAppStore((s) => s.setLaunchAtLogin);
  const syncNow = useAppStore((s) => s.syncNow);

  const refreshAccounts = useAppStore((s) => s.refreshAccounts);
  const refreshAi = useAppStore((s) => s.refreshAi);
  const storeSaveWorkspace = useAppStore((s) => s.saveWorkspace);
  const storeDeleteWorkspace = useAppStore((s) => s.deleteWorkspace);
  const storeSaveLabel = useAppStore((s) => s.saveLabel);
  const storeDeleteLabel = useAppStore((s) => s.deleteLabel);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const openCompose = useAppStore((s) => s.openCompose);
  const closeSettingsStore = useAppStore((s) => s.closeSettings);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);

  // Atomic history stack for Back (<) / Forward (>) navigation
  const [navState, setNavState] = useState<{ history: SettingsNavEntry[]; idx: number }>(() => ({
    history: [{ section: normalizeSectionId(initialSection) }],
    idx: 0,
  }));
  const [searchQuery, setSearchQuery] = useState("");
  const [scrolledPastHeader, setScrolledPastHeader] = useState(false);
  const scrollRef = useRef<HTMLDivElement | null>(null);

  // Inline toast inside Settings window
  const [toast, setToast] = useState<{
    message: string;
    tone: "info" | "success" | "warning" | "error";
  } | null>(null);
  const toastTimer = useRef<number | null>(null);

  // Auxiliary settings data loaded from transport
  const [signatures, setSignatures] = useState<SavedSignature[]>([]);
  const [templates, setTemplates] = useState<EmailTemplate[]>([]);
  const [rules, setRules] = useState<MailRule[]>([]);
  const [ruleUndoLog, setRuleUndoLog] = useState<RuleUndoEntry[]>([]);
  const [writingProfile, setWritingProfile] = useState<WritingStyleProfile>({
    totalSamples: 0,
    globalGreeting: null,
    globalSignOff: null,
    skipsGreeting: false,
    medianWordCount: 0,
    topRecipients: [],
    ignoredRecipients: [],
    lastIndexedAt: null,
  });
  const [classifierProgress, setClassifierProgress] = useState({
    running: false,
    processed: 0,
    total: 0,
  });
  const [mcpStatus, setMcpStatus] = useState<McpServerStatusResponse>({
    running: false,
    endpointUrl: `http://127.0.0.1:${settings.mcp.port}/mcp`,
    port: settings.mcp.port,
    tokenHint: { configured: false, hint: null },
    lastClientName: null,
    lastActivityAt: null,
  });
  const [mcpClients, setMcpClients] = useState<McpClientInstallStatus[]>([]);
  const [mcpAuditLog, setMcpAuditLog] = useState<McpAuditEntry[]>([]);
  const [mcpPlainToken, setMcpPlainToken] = useState("");
  const [cliPlainToken, setCliPlainToken] = useState("");
  const [languagePacks, setLanguagePacks] = useState<LanguagePack[]>([]);
  const [storageStats, setStorageStats] = useState<StorageStats>({
    databaseBytes: 0,
    blobsBytes: 0,
    totalBytes: 0,
    totalMessages: 0,
    perAccount: [],
  });
  const [diagnostics, setDiagnostics] = useState<DiagnosticsReportResponse>({
    generatedAt: new Date().toISOString(),
    redactedText: "Loading redacted diagnostics…",
    appVersion: about.version,
  });

  // Clear toast timeout on unmount
  useEffect(() => {
    return () => {
      if (toastTimer.current) window.clearTimeout(toastTimer.current);
    };
  }, []);

  // Sync initialSection changes if opened to a specific section
  useEffect(() => {
    if (!initialSection) return;
    const sec = normalizeSectionId(initialSection);
    setNavState({ history: [{ section: sec }], idx: 0 });
  }, [initialSection]);

  // Fetch all auxiliary Settings state from transport on mount (fault-tolerant)
  useEffect(() => {
    let cancelled = false;
    void (async () => {
      const results = await Promise.allSettled([
        transport.listSignatures(),
        transport.listTemplates(),
        transport.listRules(),
        transport.listRuleUndoLog(),
        transport.getWritingStyleProfile(),
        transport.getMcpStatus(),
        transport.listMcpClientInstallers(),
        transport.listMcpAuditLog(50),
        transport.listLanguagePacks(),
        transport.getStorageStats(),
        transport.getDiagnosticsReport(),
      ]);
      if (cancelled) return;
      const [
        sigs,
        tpls,
        rls,
        undoLog,
        profile,
        mStatus,
        mClients,
        mAudit,
        packs,
        stats,
        diag,
      ] = results;
      if (sigs.status === "fulfilled") setSignatures(sigs.value);
      if (tpls.status === "fulfilled") setTemplates(tpls.value);
      if (rls.status === "fulfilled") setRules(rls.value);
      if (undoLog.status === "fulfilled") setRuleUndoLog(undoLog.value);
      if (profile.status === "fulfilled") setWritingProfile(profile.value);
      if (mStatus.status === "fulfilled") setMcpStatus(mStatus.value);
      if (mClients.status === "fulfilled") setMcpClients(mClients.value);
      if (mAudit.status === "fulfilled") setMcpAuditLog(mAudit.value);
      if (packs.status === "fulfilled") setLanguagePacks(packs.value);
      if (stats.status === "fulfilled") setStorageStats(stats.value);
      if (diag.status === "fulfilled") setDiagnostics(diag.value);
    })();
    return () => {
      cancelled = true;
    };
  }, []);

  useEffect(() => {
    const t = window.setTimeout(() => {
      transport
        .getMcpStatus()
        .then((s) => setMcpStatus(s))
        .catch(() => {});
    }, 200);
    return () => window.clearTimeout(t);
  }, [settings.mcp.enabled, settings.mcp.port]);

  // Live MCP audit log + last-activity updates while Settings is open
  useEffect(() => {
    const unsub = transport.subscribeEvents((ev) => {
      if (ev.event === "mcp_audit_logged") {
        const entry = ev.payload.entry;
        setMcpAuditLog((prev) => [entry, ...prev.filter((e) => e.id !== entry.id)].slice(0, 50));
        setMcpStatus((prev) => ({
          ...prev,
          lastClientName: entry.clientName,
          lastActivityAt: entry.timestamp,
        }));
      }
    });
    return () => unsub();
  }, []);

  const currentEntry = navState.history[navState.idx] ?? { section: "general" as SettingsSectionId };
  const activeSection = currentEntry.section;
  const activeAccountId = currentEntry.accountId ?? null;
  const canGoBack = navState.idx > 0;
  const canGoForward = navState.idx < navState.history.length - 1;

  const navigate = useCallback((section: SettingsSectionId, accountId?: string) => {
    setNavState((prev) => {
      const cur = prev.history[prev.idx];
      if (cur && cur.section === section && (cur.accountId ?? null) === (accountId ?? null)) {
        return prev;
      }
      const trimmed = prev.history.slice(0, prev.idx + 1);
      return {
        history: [...trimmed, { section, accountId }],
        idx: trimmed.length,
      };
    });
    if (scrollRef.current) {
      scrollRef.current.scrollTop = 0;
    }
    setScrolledPastHeader(false);
  }, []);

  const goBack = useCallback(() => {
    setNavState((prev) => ({ ...prev, idx: Math.max(0, prev.idx - 1) }));
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
    setScrolledPastHeader(false);
  }, []);

  const goForward = useCallback(() => {
    setNavState((prev) => ({
      ...prev,
      idx: Math.min(prev.history.length - 1, prev.idx + 1),
    }));
    if (scrollRef.current) scrollRef.current.scrollTop = 0;
    setScrolledPastHeader(false);
  }, []);

  const handleClose = useCallback(() => {
    if (onClose) onClose();
    else if (standalone && isTauriRuntime()) {
      void import("@tauri-apps/api/window")
        .then(({ getCurrentWindow }) => getCurrentWindow().close())
        .catch(() => closeSettingsStore());
    } else closeSettingsStore();
  }, [onClose, closeSettingsStore, standalone]);

  const handleStandaloneMinimize = useCallback(() => {
    if (!isTauriRuntime()) return;
    void import("@tauri-apps/api/window")
      .then(({ getCurrentWindow }) => getCurrentWindow().minimize())
      .catch(() => {});
  }, []);

  const handleStandaloneMaximize = useCallback(() => {
    if (!isTauriRuntime()) return;
    void import("@tauri-apps/api/window")
      .then(({ getCurrentWindow }) => getCurrentWindow().toggleMaximize())
      .catch(() => {});
  }, []);

  // Alt+Left / Alt+Right / Esc keyboard navigation
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.defaultPrevented) return;
      if (e.altKey && e.key === "ArrowLeft") {
        e.preventDefault();
        goBack();
      } else if (e.altKey && e.key === "ArrowRight") {
        e.preventDefault();
        goForward();
      } else if (e.key === "Escape" && !standalone) {
        // Don't close if typing in an input
        const tag = (e.target as HTMLElement | null)?.tagName;
        if (tag !== "INPUT" && tag !== "TEXTAREA" && tag !== "SELECT") {
          handleClose();
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [goBack, goForward, handleClose, standalone]);

  const showToast = useCallback(
    (message: string, tone: "info" | "success" | "warning" | "error" = "info") => {
      setToast({ message, tone });
      if (toastTimer.current) window.clearTimeout(toastTimer.current);
      toastTimer.current = window.setTimeout(() => setToast(null), 2800);
    },
    []
  );

  const updateSettings = useCallback(
    (updater: (prev: AppSettings) => AppSettings) => {
      void storeUpdateSettings(updater).catch((err) => {
        showToast(
          err instanceof Error ? `Failed to save settings: ${err.message}` : "Failed to save settings",
          "error"
        );
      });
    },
    [storeUpdateSettings, showToast]
  );

  const patchSettings = useCallback(
    <K extends keyof AppSettings>(key: K, patch: Partial<AppSettings[K]>) => {
      void storeUpdateSettings((prev) => ({
        ...prev,
        [key]: {
          ...(prev[key] as Record<string, unknown>),
          ...(patch as Record<string, unknown>),
        } as AppSettings[K],
      }))
        .then(() => {
          if (key === "mcp") {
            void transport
              .getMcpStatus()
              .then((s) => setMcpStatus(s))
              .catch(() => {});
          }
        })
        .catch((err) => {
          if (key === "mcp") {
            void transport
              .getMcpStatus()
              .then((s) => setMcpStatus(s))
              .catch(() => {});
          }
          showToast(
            err instanceof Error ? `Failed to save settings: ${err.message}` : "Failed to save settings",
            "error"
          );
        });
    },
    [storeUpdateSettings, showToast]
  );

  const ctxValue: SettingsContextValue = useMemo(
    () => ({
      settings,
      updateSettings,
      patchSettings,
      activeSection,
      activeAccountId,
      navigate,
      openAddAccount: () => {
        if (!standalone) handleClose();
        openAddAccount();
      },
      openWelcomeTour: () => {
        if (!standalone) handleClose();
        setOnboardingOpen(true);
      },
      openComposeWithText: (subject, body) => {
        if (!standalone) handleClose();
        openCompose({ subject, body });
      },
      closeSettings: handleClose,
      showToast,

      accounts,
      updateAccount: (accountId, patch) => {
        const existing = accounts.find((a) => a.id === accountId);
        if (!existing) return;
        void transport
          .updateAccount({ ...existing, ...patch })
          .then(() => refreshAccounts())
          .catch((err) =>
            showToast(
              err instanceof Error ? `Failed to update account: ${err.message}` : "Failed to update account",
              "error"
            )
          );
      },
      removeAccount: (accountId) => {
        void transport
          .removeAccount(accountId)
          .then(() => refreshAccounts())
          .catch((err) =>
            showToast(
              err instanceof Error ? `Failed to remove account: ${err.message}` : "Failed to remove account",
              "error"
            )
          );
      },
      syncAccount: async (accountId) => {
        await syncNow(accountId);
      },
      testAccountConnection: async (accountId, override) => {
        const acc = accounts.find((a) => a.id === accountId);
        if (!acc) return { ok: false, detail: "Account not found" };
        const res = await transport.testAccountConnection({
          provider: acc.provider,
          authMode: acc.authMode,
          email: acc.email,
          displayName: acc.displayName,
          accountName: acc.accountName,
          username: override?.username ?? acc.username,
          password: override?.password ?? null,
          imapHost: override?.imapHost ?? acc.imapHost,
          imapPort: override?.imapPort ?? acc.imapPort,
          imapTls: override?.imapTls ?? acc.imapTls,
          smtpHost: override?.smtpHost ?? acc.smtpHost,
          smtpPort: override?.smtpPort ?? acc.smtpPort,
          smtpTls: override?.smtpTls ?? acc.smtpTls,
          oauthClientIdOverride: acc.oauthClientIdOverride,
          oauthTenantIdOverride: acc.oauthTenantIdOverride,
        });
        return {
          ok: res.imapOk && res.smtpOk,
          detail:
            res.error ??
            `IMAP ${res.imapOk ? "OK" : "Failed"} · SMTP ${res.smtpOk ? "OK" : "Failed"}${
              res.graphFallback ? " · Graph API" : ""
            }`,
        };
      },

      workspaces,
      saveWorkspace: (ws) => {
        void storeSaveWorkspace(ws);
      },
      deleteWorkspace: (wsId) => {
        void storeDeleteWorkspace(wsId);
      },
      reorderWorkspace: (wsId, direction) => {
        const idx = workspaces.findIndex((w) => w.id === wsId);
        const target = direction === "up" ? idx - 1 : idx + 1;
        if (idx < 0 || target < 0 || target >= workspaces.length) return;
        const a = workspaces[idx];
        const b = workspaces[target];
        void storeSaveWorkspace({ ...a, sortOrder: b.sortOrder });
        void storeSaveWorkspace({ ...b, sortOrder: a.sortOrder });
      },

      calendars,
      labels,
      saveLabel: (lbl) => {
        void storeSaveLabel(lbl);
      },
      deleteLabel: (key) => {
        void storeDeleteLabel(key);
      },

      folders,
      updateFolder: (folderId, patch) => {
        const existing = folders.find((f) => f.id === folderId);
        if (!existing) return;
        void transport.updateFolder({ ...existing, ...patch }).then(() => refreshAccounts());
      },
      createFolder: (accountId, name) => {
        void transport.createFolder(accountId, name).then(() => refreshAccounts());
      },
      deleteFolder: (folderId) => {
        void transport.deleteFolder(folderId).then(() => refreshAccounts());
      },

      searchFolders,
      saveSearchFolder: (sf) => {
        void transport.saveSearchFolder(sf).then(() => refreshAccounts());
      },
      deleteSearchFolder: (id) => {
        void transport.deleteSearchFolder(id).then(() => refreshAccounts());
      },

      signatures,
      saveSignature: (sig) => {
        setSignatures((prev) =>
          prev.some((s) => s.id === sig.id)
            ? prev.map((s) => (s.id === sig.id ? sig : s))
            : [...prev, sig]
        );
        void transport.saveSignature(sig);
      },
      deleteSignature: (id) => {
        setSignatures((prev) => prev.filter((s) => s.id !== id));
        void transport.deleteSignature(id);
      },

      templates,
      saveTemplate: (tpl) => {
        setTemplates((prev) =>
          prev.some((t) => t.id === tpl.id)
            ? prev.map((t) => (t.id === tpl.id ? tpl : t))
            : [...prev, tpl]
        );
        void transport.saveTemplate(tpl);
      },
      deleteTemplate: (id) => {
        setTemplates((prev) => prev.filter((t) => t.id !== id));
        void transport.deleteTemplate(id);
      },

      rules,
      saveRule: (rule) => {
        setRules((prev) =>
          prev.some((r) => r.id === rule.id)
            ? prev.map((r) => (r.id === rule.id ? rule : r))
            : [...prev, rule]
        );
        void transport.saveRule(rule);
      },
      deleteRule: (id) => {
        setRules((prev) => prev.filter((r) => r.id !== id));
        void transport.deleteRule(id);
      },
      reorderRule: (id, direction) => {
        setRules((prev) => {
          const idx = prev.findIndex((r) => r.id === id);
          const target = direction === "up" ? idx - 1 : idx + 1;
          if (idx < 0 || target < 0 || target >= prev.length) return prev;
          const next = [...prev];
          [next[idx], next[target]] = [next[target], next[idx]];
          const normalized = next.map((r, i) => ({ ...r, sortOrder: i }));
          void transport.saveRule(normalized[idx]);
          void transport.saveRule(normalized[target]);
          return normalized;
        });
      },
      runRuleNow: async (ruleId) => {
        const res = await transport.runRulesNow(ruleId);
        const log = await transport.listRuleUndoLog();
        setRuleUndoLog(log);
        return res;
      },
      authorRuleWithAi: async (prompt, existingRule) => {
        return transport.authorRuleWithAi({ prompt, existingRule });
      },
      ruleUndoLog,
      undoRuleExecution: (entryId) => {
        setRuleUndoLog((prev) =>
          prev.map((e) => (e.id === entryId ? { ...e, undone: true } : e))
        );
        void transport.undoRuleExecution(entryId);
      },

      aiProviders,
      saveAiApiKey: async (provider, apiKey, customBaseUrl = null, customName = null) => {
        try {
          await transport.saveAiApiKey({
            provider,
            apiKey,
            customBaseUrl,
            customName,
            validateLive: true,
          });
          await refreshAi();
          return { ok: true };
        } catch (err) {
          return { ok: false, error: err instanceof Error ? err.message : "Validation failed" };
        }
      },
      removeAiApiKey: (provider) => {
        void transport.removeAiApiKey(provider).then(() => refreshAi());
      },
      testAiProvider: async (provider) => {
        const res = await transport.testAiProvider(provider);
        await refreshAi();
        return {
          ok: res.status === "ready",
          detail:
            res.error ??
            (res.status === "ready"
              ? `${res.displayName} connected (${res.activeModel || "default"})`
              : `${res.displayName}: ${res.status}`),
        };
      },

      writingProfile,
      rebuildAiMemory: async () => {
        const profile = await transport.rebuildAiMemory();
        setWritingProfile(profile);
      },
      forgetAllAiMemory: () => {
        patchSettings("aiMemory", { enabled: false, ignoredRecipients: [] });
        void transport.clearAiMemory().then(setWritingProfile);
      },
      forgetRecipientMemory: (email) => {
        if (!settings.aiMemory.ignoredRecipients.includes(email)) {
          patchSettings("aiMemory", {
            ignoredRecipients: [...settings.aiMemory.ignoredRecipients, email],
          });
        }
        void transport.forgetAiMemoryRecipient(email).then(setWritingProfile);
      },
      allowRecipientMemory: (email) => {
        patchSettings("aiMemory", {
          ignoredRecipients: settings.aiMemory.ignoredRecipients.filter((e) => e !== email),
        });
      },

      classifierProgress,
      startClassifyInbox: () => {
        setClassifierProgress({ running: true, processed: 0, total: 0 });
        void transport
          .runClassifierNow()
          .then((res) => {
            setClassifierProgress({ running: false, processed: res.processed, total: res.processed });
            showToast(`Classified ${res.processed} inbox threads`, "success");
          })
          .catch((err) => {
            setClassifierProgress({ running: false, processed: 0, total: 0 });
            showToast(
              err instanceof Error ? `Classification failed: ${err.message}` : "Classification failed",
              "error"
            );
          });
      },
      stopClassifyInbox: () => {
        setClassifierProgress((p) => ({ ...p, running: false }));
      },

      mcpStatus,
      mcpClients,
      mcpAuditLog,
      rotateMcpToken: async () => {
        const res = await transport.rotateMcpToken();
        setMcpPlainToken(res.token);
        patchSettings("mcp", { tokenHint: res.hint });
        setMcpStatus((prev) => ({
          ...prev,
          tokenHint: { configured: true, hint: res.hint },
        }));
        return res.token;
      },
      copyMcpToken: async () => {
        const tok = await transport.getMcpToken();
        setMcpPlainToken(tok);
        void transport
          .getMcpStatus()
          .then((s) => setMcpStatus(s))
          .catch(() => {});
        return tok;
      },
      toggleMcpClientInstall: async (target, install) => {
        const updated = install
          ? await transport.installMcpClient(target)
          : await transport.uninstallMcpClient(target);
        setMcpClients((prev) => prev.map((c) => (c.target === target ? updated : c)));
      },

      cliTokenPreview: settings.cli.tokenHint ?? "Not generated",
      rotateCliToken: async () => {
        const res = await transport.rotateCliToken();
        setCliPlainToken(res.token);
        patchSettings("cli", { tokenHint: res.hint });
        return res.token;
      },
      copyCliToken: async () => {
        const tok = await transport.getCliToken();
        setCliPlainToken(tok);
        return tok;
      },
      installCliPath: async () => {
        const ok = await transport.installCliOnPath();
        if (ok) patchSettings("cli", { installedOnPath: true });
        return ok;
      },

      languagePacks,
      downloadLanguagePack: (code) => {
        setLanguagePacks((prev) =>
          prev.map((p) =>
            p.code === code ? { ...p, downloading: true, progressPercent: 45 } : p
          )
        );
        void transport
          .downloadLanguagePack(code)
          .then((updated) => {
            setLanguagePacks((prev) => prev.map((p) => (p.code === code ? updated : p)));
            showToast(`Installed ${updated.name} language pack`, "success");
          })
          .catch((err) => {
            setLanguagePacks((prev) =>
              prev.map((p) =>
                p.code === code
                  ? { ...p, downloading: false, progressPercent: null }
                  : p
              )
            );
            showToast(
              err instanceof Error ? err.message : "Could not install language pack",
              "warning"
            );
          });
      },
      removeLanguagePack: (code) => {
        void transport
          .removeLanguagePack(code)
          .then(() => {
            setLanguagePacks((prev) =>
              prev.map((p) =>
                p.code === code
                  ? { ...p, downloaded: false, downloading: false, progressPercent: null }
                  : p
              )
            );
            showToast("Removed language pack", "info");
          })
          .catch(() => {
            showToast("Could not remove language pack", "warning");
          });
      },

      storageStats,
      clearAccountCache: async (accountId) => {
        const next = await transport.clearAccountCache(accountId);
        setStorageStats(next);
      },
      vacuumDatabase: async () => {
        const next = await transport.vacuumDatabase();
        setStorageStats(next);
      },
      createBackup: async (opts) => {
        return transport.createBackup(opts);
      },
      restoreBackup: async (opts) => {
        try {
          const res = await transport.restoreBackup(opts);
          patchSettings("restore", {
            lastRestoreAt: Date.now(),
            undoBackupPath: "Before Last Restore.poolbbackup",
          });
          return {
            ok: true,
            message: `Restored ${res.restoredAccounts} accounts and ${res.restoredMessages} messages`,
          };
        } catch (err) {
          return {
            ok: false,
            message: err instanceof Error ? err.message : "Restore failed",
          };
        }
      },

      diagnostics,
      refreshDiagnostics: async () => {
        const rep = await transport.getDiagnosticsReport();
        setDiagnostics(rep);
      },
      about,

      updateState,
      checkForUpdates,
      prepareUpdate,
      applyUpdateAndRestart,
      downloadAndInstallUpdate,
      getLaunchAtLogin,
      setLaunchAtLogin,
      sendTestNotification: async () => {
        await transport.sendTestNotification();
      },
      startDevicePairing: async () => transport.startDevicePairing(),
      removePairedDevice: async (deviceId) => {
        await transport.removePairedDevice(deviceId);
      },
    }),
    [
      settings,
      updateSettings,
      patchSettings,
      activeSection,
      activeAccountId,
      navigate,
      standalone,
      handleClose,
      openAddAccount,
      setOnboardingOpen,
      openCompose,
      showToast,
      accounts,
      refreshAccounts,
      syncNow,
      workspaces,
      storeSaveWorkspace,
      storeDeleteWorkspace,
      calendars,
      labels,
      storeSaveLabel,
      storeDeleteLabel,
      folders,
      searchFolders,
      signatures,
      templates,
      rules,
      ruleUndoLog,
      aiProviders,
      refreshAi,
      writingProfile,
      classifierProgress,
      mcpStatus,
      mcpClients,
      mcpAuditLog,
      mcpPlainToken,
      cliPlainToken,
      languagePacks,
      storageStats,
      diagnostics,
      about,
      updateState,
      checkForUpdates,
      prepareUpdate,
      applyUpdateAndRestart,
      downloadAndInstallUpdate,
      getLaunchAtLogin,
      setLaunchAtLogin,
    ]
  );

  const renderActivePanel = () => {
    switch (activeSection) {
      case "general":
        return <GeneralPanel />;
      case "accounts":
        return <AccountsPanel />;
      case "workspaces":
        return <WorkspacesPanel />;
      case "calendar":
        return <CalendarSettingsPanel />;
      case "notifications":
        return <NotificationsPanel />;
      case "notch_actions":
        return <NotchActionsPanel />;
      case "menu_bar":
        return <MenuBarPanel />;
      case "security":
        return <SecurityPanel />;
      case "ai":
        return <AiHubPanel />;
      case "auto_suggest":
        return <AutoSuggestPanel />;
      case "ai_providers":
        return <AiProvidersPanel />;
      case "ai_memory":
        return <AiMemoryPanel />;
      case "email_classifier":
        return <EmailClassifierPanel />;
      case "mcp":
        return <McpPanel />;
      case "command_line":
        return <CommandLinePanel />;
      case "ask_ai":
        return <AskAiPanel />;
      case "layout":
        return <LayoutPanel />;
      case "sidebar":
        return <SidebarSettingsPanel />;
      case "inbox_tabs":
        return <InboxTabsPanel />;
      case "appearance":
        return <AppearancePanel />;
      case "font":
        return <FontPanel />;
      case "app_icon":
        return <AppIconPanel />;
      case "reading":
        return <ReadingPanel />;
      case "composing":
        return <ComposingPanel />;
      case "signatures":
        return <SignaturesPanel />;
      case "templates":
        return <TemplatesPanel />;
      case "translation":
        return <TranslationPanel />;
      case "rules":
        return <RulesPanel />;
      case "labels":
        return <LabelsPanel />;
      case "folders":
        return <FoldersPanel />;
      case "swipe_hover":
        return <SwipeHoverPanel />;
      case "shortcuts":
        return <KeyboardShortcutsPanel />;
      case "storage":
        return <StoragePanel />;
      case "backup":
        return <BackupPanel />;
      case "restore":
        return <RestorePanel />;
      case "devices":
        return <DevicesPanel />;
      case "link_device":
        return <LinkDevicePanel />;
      case "software_update":
        return <SoftwareUpdatePanel />;
      case "about":
        return <AboutPanel />;
      case "diagnostics":
        return <DiagnosticsPanel />;
      default:
        return <GeneralPanel />;
    }
  };

  const activeMeta = SECTION_BY_ID[activeSection];
  const activeAccount = activeAccountId
    ? accounts.find((a) => a.id === activeAccountId)
    : null;
  const stickyTitle = activeAccount
    ? activeAccount.accountName || activeAccount.email
    : activeMeta.title;

  const content = (
    <SettingsProvider value={ctxValue}>
      <div
        role="dialog"
        aria-label="Poolb Mail Settings"
        style={{
          width: standalone ? "100vw" : "min(920px, 94vw)",
          height: standalone ? "100vh" : "min(680px, 90vh)",
          display: "flex",
          background: "var(--surface-settings-bg, #1C1C1E)",
          color: "var(--text-primary, #FFFFFF)",
          borderRadius: standalone ? 0 : 12,
          border: standalone ? "none" : "1px solid var(--border-strong, rgba(255,255,255,0.1))",
          boxShadow: standalone ? "none" : "var(--shadow-modal, 0 24px 64px rgba(0,0,0,0.62))",
          overflow: "hidden",
          position: "relative",
          fontFamily: 'var(--font-sans, "Inter", "Segoe UI Variable Text", sans-serif)',
        }}
      >
        {/* Left Floating Inset Sidebar (#262628) */}
        <SettingsSidebar searchQuery={searchQuery} onSearchChange={setSearchQuery} />

        {/* Right Content Pane (#1C1C1E) */}
        <div style={{ flex: 1, minWidth: 0, display: "flex", flexDirection: "column" }}>
          {/* Top Chrome Bar: Back/Forward capsule + Sticky Title + Info i + Window/Close Controls */}
          <header
            style={{
              height: 50,
              padding: "0 14px 0 18px",
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              flexShrink: 0,
              userSelect: "none",
            }}
          >
            {/* Back / Forward Navigation Pill */}
            <div
              style={{
                display: "inline-flex",
                alignItems: "center",
                borderRadius: 15,
                background: "var(--fill-pill, rgba(255,255,255,0.07))",
                border: "1px solid var(--border-separator, rgba(255,255,255,0.05))",
                padding: 2,
              }}
            >
              <button
                type="button"
                aria-label="Back (Alt+Left)"
                disabled={!canGoBack}
                onClick={goBack}
                style={{
                  width: 26,
                  height: 24,
                  borderRadius: 12,
                  border: "none",
                  background: "transparent",
                  color: "var(--text-primary)",
                  opacity: canGoBack ? 0.85 : 0.28,
                  cursor: canGoBack ? "pointer" : "default",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                }}
              >
                <ChevronLeft size={14} />
              </button>
              <button
                type="button"
                aria-label="Forward (Alt+Right)"
                disabled={!canGoForward}
                onClick={goForward}
                style={{
                  width: 26,
                  height: 24,
                  borderRadius: 12,
                  border: "none",
                  background: "transparent",
                  color: "var(--text-primary)",
                  opacity: canGoForward ? 0.85 : 0.28,
                  cursor: canGoForward ? "pointer" : "default",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                }}
              >
                <ChevronRight size={14} />
              </button>
            </div>

            {/* Sticky Section Title (fades in when scrolled past hero) */}
            <div
              style={{
                fontSize: 13.5,
                fontWeight: 600,
                opacity: scrolledPastHeader || !settings.appearance.showsSettingsHeader ? 1 : 0,
                transform:
                  scrolledPastHeader || !settings.appearance.showsSettingsHeader
                    ? "translateY(0)"
                    : "translateY(4px)",
                transition: "opacity 160ms ease, transform 160ms ease",
                pointerEvents: "none",
              }}
            >
              {stickyTitle}
            </div>

            {/* Right: Info (i) toggle + Window Controls / Close */}
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <button
                type="button"
                className="press-scale"
                title={
                  settings.appearance.showsSettingsHeader
                    ? "Hide section header"
                    : "Show section header"
                }
                aria-label="Toggle section header info"
                onClick={() =>
                  patchSettings("appearance", {
                    showsSettingsHeader: !settings.appearance.showsSettingsHeader,
                  })
                }
                style={{
                  width: 22,
                  height: 22,
                  borderRadius: "50%",
                  border: "none",
                  background: settings.appearance.showsSettingsHeader
                    ? "var(--text-primary, rgba(255,255,255,0.62))"
                    : "var(--fill-pill, rgba(255,255,255,0.16))",
                  color: settings.appearance.showsSettingsHeader
                    ? "var(--surface-settings-bg, #1C1C1E)"
                    : "var(--text-primary, #FFFFFF)",
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                  cursor: "pointer",
                  padding: 0,
                  opacity: settings.appearance.showsSettingsHeader ? 0.78 : 0.9,
                  transition: "background 140ms ease, opacity 140ms ease, transform 90ms ease",
                }}
              >
                <Info size={13} strokeWidth={2.5} />
              </button>

              {standalone ? (
                <div style={{ display: "flex", alignItems: "center", gap: 2, marginLeft: 6 }}>
                  <button
                    type="button"
                    aria-label="Minimize"
                    onClick={handleStandaloneMinimize}
                    style={{
                      width: 28,
                      height: 26,
                      borderRadius: 6,
                      border: "none",
                      background: "transparent",
                      color: "var(--text-secondary)",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                      cursor: "pointer",
                    }}
                  >
                    <Minus size={13} />
                  </button>
                  <button
                    type="button"
                    aria-label="Maximize"
                    onClick={handleStandaloneMaximize}
                    style={{
                      width: 28,
                      height: 26,
                      borderRadius: 6,
                      border: "none",
                      background: "transparent",
                      color: "var(--text-secondary)",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                      cursor: "pointer",
                    }}
                  >
                    <Square size={11} />
                  </button>
                  <button
                    type="button"
                    aria-label="Close settings"
                    onClick={handleClose}
                    style={{
                      width: 28,
                      height: 26,
                      borderRadius: 6,
                      border: "none",
                      background: "transparent",
                      color: "var(--text-secondary)",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                      cursor: "pointer",
                    }}
                  >
                    <X size={14} />
                  </button>
                </div>
              ) : (
                <button
                  type="button"
                  aria-label="Close settings"
                  className="press-scale"
                  onClick={handleClose}
                  style={{
                    width: 26,
                    height: 26,
                    borderRadius: 7,
                    border: "none",
                    background: "var(--fill-pill, rgba(255,255,255,0.07))",
                    color: "var(--text-secondary)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "center",
                    cursor: "pointer",
                    marginLeft: 4,
                  }}
                >
                  <X size={14} />
                </button>
              )}
            </div>
          </header>

          {/* Scrollable Settings Page Body */}
          <main
            ref={scrollRef}
            onScroll={(e) => {
              const top = e.currentTarget.scrollTop;
              setScrolledPastHeader(top > 130);
            }}
            style={{
              flex: 1,
              overflowY: "auto",
              padding: "4px 28px 36px",
            }}
          >
            <div
              key={`${activeSection}:${activeAccountId ?? ""}`}
              className="animate-settings-panel"
              style={{
                maxWidth: 620,
                margin: "0 auto",
                display: "flex",
                flexDirection: "column",
                gap: 16,
              }}
            >
              {renderActivePanel()}
            </div>
          </main>
        </div>

        {/* Inline Toast Notification */}
        {toast && (
          <div
            role="status"
            className="animate-toast-in"
            style={{
              position: "absolute",
              bottom: 18,
              right: 22,
              padding: "8px 14px",
              borderRadius: 10,
              fontSize: 12.5,
              fontWeight: 500,
              background: "var(--surface-popover, #2A2A2E)",
              color: "var(--text-primary, #FFFFFF)",
              border: `1px solid ${
                toast.tone === "error"
                  ? "var(--palette-red, #FF453A)"
                  : toast.tone === "warning"
                  ? "var(--palette-orange, #FF9F0A)"
                  : toast.tone === "success"
                  ? "var(--palette-green, #30D158)"
                  : "var(--border-strong, rgba(255,255,255,0.14))"
              }`,
              boxShadow: "var(--shadow-popover, 0 10px 28px rgba(0,0,0,0.45))",
              zIndex: 50,
            }}
          >
            {toast.message}
          </div>
        )}
      </div>
    </SettingsProvider>
  );

  if (standalone) {
    return content;
  }

  return (
    <div
      onClick={handleClose}
      style={{
        position: "fixed",
        inset: 0,
        zIndex: 1000,
        background: "rgba(0,0,0,0.55)",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        padding: 16,
      }}
    >
      <div onClick={(e) => e.stopPropagation()}>{content}</div>
    </div>
  );
};

export default SettingsWindow;
