import React, { Suspense, lazy, useEffect, useRef, useState } from "react";
import { Mail } from "lucide-react";
import { useAppStore, type ActiveView } from "./stores/useAppStore";
import { isTauriRuntime, transport } from "./lib/transport";
import { cn } from "./lib/cn";
import { eventToCombo, isEditableTarget, resolveBindings } from "./lib/shortcuts";
import { TitleBar } from "./components/TitleBar";
import { ActivityRail } from "./components/ActivityRail";
import { MailboxSidebar } from "./components/MailboxSidebar";
import { MessageList } from "./components/MessageList";
import { MinimalHome } from "./components/MinimalHome";
import { ReaderPane } from "./components/ReaderPane";
import { AiChatView } from "./components/AiChatView";
import { NotchHud, TrayPopup, UndoToastStack } from "./components/AuxWindows";
import { SparkleIcon } from "./components/BrandMark";
import { StartupSplash } from "./components/StartupSplash";
import { UpdateBanner } from "./components/UpdateBanner";
import { GlobalContextMenu, handleGlobalFallbackContextMenu } from "./components/ContextMenu";
import { CalendarPage } from "./views/CalendarPage";
import { ContactsPage } from "./views/ContactsPage";
import { NotesPage } from "./views/NotesPage";
import { BookmarksPage } from "./views/BookmarksPage";

// Lazy-load on-demand modals & Settings window; primary nav tabs are statically bundled
// and pre-warmed so switching Mail <-> Calendar <-> Contacts <-> Notes <-> Bookmarks is instant.
const AccountSheet = lazy(() =>
  import("./components/AccountSheet").then((m) => ({ default: m.AccountSheet }))
);
const ComposeModal = lazy(() =>
  import("./components/ComposeModal").then((m) => ({ default: m.ComposeModal }))
);
const SearchPalette = lazy(() =>
  import("./components/SearchPalette").then((m) => ({ default: m.SearchPalette }))
);
const OnboardingTour = lazy(() =>
  import("./components/OnboardingTour").then((m) => ({ default: m.OnboardingTour }))
);
const SettingsWindow = lazy(() =>
  import("./settings/SettingsWindow").then((m) => ({ default: m.SettingsWindow }))
);

function getWindowRoute(): "main" | "notch" | "tray" | "settings" {
  if (typeof window === "undefined") return "main";
  const w = new URLSearchParams(window.location.search).get("window");
  if (w === "notch" || w === "tray" || w === "settings") return w;
  return "main";
}

export const App: React.FC = () => {
  const windowRoute = getWindowRoute();

  const initialized = useAppStore((s) => s.initialized);
  const bootstrap = useAppStore((s) => s.bootstrap);
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const workspaces = useAppStore((s) => s.workspaces);
  const activeView = useAppStore((s) => s.activeView);
  const activeMailboxRole = useAppStore((s) => s.activeMailboxRole);
  const activeThreadId = useAppStore((s) => s.activeThreadId);
  const selectedThreadIds = useAppStore((s) => s.selectedThreadIds);
  const rightPaneMode = useAppStore((s) => s.rightPaneMode);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const modals = useAppStore((s) => s.modals);

  const openThread = useAppStore((s) => s.openThread);
  const setRightPaneMode = useAppStore((s) => s.setRightPaneMode);
  const closeSettings = useAppStore((s) => s.closeSettings);
  const updateSettings = useAppStore((s) => s.updateSettings);

  const [sidebarWidth, setSidebarWidth] = useState(240);
  const [listWidth, setListWidth] = useState(340);
  const [draggingHandle, setDraggingHandle] = useState<"sidebar" | "list" | null>(null);
  const [splashPhase, setSplashPhase] = useState<"entering" | "exiting" | "done">(() =>
    windowRoute === "main" ? "entering" : "done"
  );
  const [splashKey, setSplashKey] = useState(0);
  // Keep-alive set of visited primary views so switching Mail <-> Calendar <-> Notes <-> Contacts
  // <-> Bookmarks happens in <5ms with zero unmount/remount stutter and preserved scroll state.
  const [mountedViews, setMountedViews] = useState<Set<ActiveView>>(() => new Set(["mail"]));
  const chordRef = useRef<{ key: string; at: number } | null>(null);
  const autoCheckScheduledRef = useRef(false);

  useEffect(() => {
    setMountedViews((prev) => {
      if (prev.has(activeView)) return prev;
      const next = new Set(prev);
      next.add(activeView);
      return next;
    });
  }, [activeView]);

  // Stagger-mount hidden secondary views right after cold init (while splash finishes)
  // so even the very first switch to Calendar, Contacts, Notes, or Bookmarks is 0ms instant.
  useEffect(() => {
    if (windowRoute !== "main" || !initialized) return;
    const views: ActiveView[] = ["calendar", "notes", "contacts", "bookmarks"];
    const timers = views.map((view, idx) =>
      window.setTimeout(() => {
        setMountedViews((prev) => {
          if (prev.has(view)) return prev;
          const next = new Set(prev);
          next.add(view);
          return next;
        });
      }, 60 + idx * 70)
    );
    return () => {
      timers.forEach((t) => window.clearTimeout(t));
    };
  }, [windowRoute, initialized]);

  useEffect(() => {
    if (windowRoute !== "main") return;
    const onReplay = () => {
      closeSettings();
      setSplashKey((k) => k + 1);
      setSplashPhase("entering");
    };
    window.addEventListener("poolb:replay-splash", onReplay);
    return () => window.removeEventListener("poolb:replay-splash", onReplay);
  }, [windowRoute, closeSettings]);

  useEffect(() => {
    void bootstrap();
  }, [bootstrap]);

  // Listen for handoffs from the floating Windows Notch HUD / Tray Popup (open email or Quick Ask AI)
  useEffect(() => {
    if (windowRoute !== "main" || !isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<{ threadId?: string | null; aiPrompt?: string | null }>(
          "poolb://notch-handoff",
          (ev) => {
            const st = useAppStore.getState();
            const { threadId, aiPrompt } = ev.payload ?? {};
            if (aiPrompt && aiPrompt.trim()) {
              st.setActiveView("mail");
              st.setRightPaneMode("ai");
              void st.sendAiPrompt(aiPrompt.trim());
            } else if (threadId) {
              const found = st.unreadInboxThreads.find((t) => t.id === threadId);
              if (found) {
                void st.jumpToUnreadThread(found);
              } else {
                st.setActiveView("mail");
                void st.openThread(threadId);
              }
            }
          }
        )
      )
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, [windowRoute]);

  // Listen for desktop UI commands from tray menu or local CLI IPC (e.g. `poolb/compose`)
  useEffect(() => {
    if (windowRoute !== "main" || !isTauriRuntime()) return;
    let unlisten: (() => void) | null = null;
    void import("@tauri-apps/api/event")
      .then(({ listen }) =>
        listen<{ command?: string; params?: { to?: string; subject?: string; body?: string } }>(
          "poolb:ui-command",
          (ev) => {
            const st = useAppStore.getState();
            if (ev.payload?.command === "compose") {
              st.setActiveView("mail");
              const p = ev.payload.params;
              st.openCompose({
                to: p?.to
                  ? p.to
                      .split(/[,;]/)
                      .map((s) => s.trim())
                      .filter((s) => s.includes("@"))
                      .map((email) => ({ email, name: null }))
                  : undefined,
                subject: p?.subject ?? undefined,
                body: p?.body ?? undefined,
              });
            }
          }
        )
      )
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  }, [windowRoute]);

  // Global universal Poolb context menu: completely suppresses Edge WebView2's browser menu
  // ("Back / Refresh / Save as / Print / More tools") and opens clean Poolb menus ONLY on
  // real actionable items, text selections, or editable inputs.
  useEffect(() => {
    const onGlobalContextMenu = (e: MouseEvent) => {
      handleGlobalFallbackContextMenu(e);
    };
    document.addEventListener("contextmenu", onGlobalContextMenu);
    return () => document.removeEventListener("contextmenu", onGlobalContextMenu);
  }, []);

  // Globally route every external link (<a href="https://...">, mailto:) and window.open("https://...")
  // in Tauri WebView2 to the user's real default browser so every external popup/link works reliably.
  useEffect(() => {
    if (!isTauriRuntime()) return;

    const onDocumentClick = (e: MouseEvent) => {
      if (e.defaultPrevented) return;
      const target = e.target as HTMLElement | null;
      const anchor = target?.closest?.("a[href]") as HTMLAnchorElement | null;
      if (!anchor) return;
      const href = anchor.getAttribute("href")?.trim();
      if (!href) return;
      if (/^(https?:\/\/|mailto:)/i.test(href)) {
        e.preventDefault();
        e.stopPropagation();
        void transport.openExternalUrl(href);
      }
    };

    const nativeOpen = window.open.bind(window);
    window.open = ((url?: string | URL, target?: string, features?: string) => {
      const str = typeof url === "string" ? url : url instanceof URL ? url.toString() : "";
      if (/^(https?:\/\/|mailto:)/i.test(str)) {
        void transport.openExternalUrl(str);
        return null;
      }
      return nativeOpen(url, target, features);
    }) as typeof window.open;

    document.addEventListener("click", onDocumentClick, true);
    return () => {
      document.removeEventListener("click", onDocumentClick, true);
      window.open = nativeOpen;
    };
  }, []);

  // Silent non-blocking GitHub Releases update check ~4s after cold start + every 4 hours.
  // When "Download updates automatically" is on, stages & verifies completely behind the app
  // and prompts the user to restart whenever they're ready (never opens a setup wizard).
  useEffect(() => {
    if (windowRoute !== "main" || !initialized || autoCheckScheduledRef.current) return;
    if (!settings.updates.checkAutomatically) return;
    autoCheckScheduledRef.current = true;

    const runBackgroundCheck = () => {
      const state = useAppStore.getState();
      if (!state.settings.updates.checkAutomatically) return;
      if (state.updateState.installing || state.updateState.restarting) return;
      void state
        .checkForUpdates({
          channel: state.settings.updates.channel,
          includePrerelease: state.settings.updates.channel === "beta",
          silent: true,
        })
        .then((res) => {
          const latest = useAppStore.getState();
          if (
            res.status === "update_available" &&
            latest.settings.updates.downloadAndInstallAutomatically &&
            res.downloadUrl &&
            res.assetName &&
            latest.updateState.stagedUpdate?.version !== res.latestVersion
          ) {
            void latest.prepareUpdate({ background: true });
          }
        });
    };

    const timer = window.setTimeout(runBackgroundCheck, 4000);
    const interval = window.setInterval(runBackgroundCheck, 4 * 60 * 60 * 1000);

    return () => {
      window.clearTimeout(timer);
      window.clearInterval(interval);
    };
  }, [windowRoute, initialized, settings.updates.checkAutomatically]);

  useEffect(() => {
    if (initialized) {
      setSidebarWidth(settings.appearance.sidebarWidth || 240);
      setListWidth(settings.appearance.listWidth || 340);
    }
  }, [initialized, settings.appearance.sidebarWidth, settings.appearance.listWidth]);

  // Global KeyboardShortcutManager supporting all 4 presets + reserved shortcuts
  useEffect(() => {
    if (windowRoute !== "main") return;

    const onKeyDown = (e: KeyboardEvent) => {
      const state = useAppStore.getState();
      const combo = eventToCombo(e);
      const editable = isEditableTarget(e.target);

      // Reserved always-available shortcuts
      if (combo === "Ctrl+,") {
        e.preventDefault();
        state.openSettings();
        return;
      }
      if (combo === "Ctrl+K" || (!editable && combo === "/")) {
        const bindings = resolveBindings(state.settings.shortcuts.preset, state.settings.shortcuts.customBindings);
        if (combo === "Ctrl+K" || bindings.search_palette === "/") {
          e.preventDefault();
          state.setSearchPaletteOpen(!state.modals.searchPaletteOpen);
          return;
        }
      }
      if (combo === "Escape") {
        if (state.modals.searchPaletteOpen) state.setSearchPaletteOpen(false);
        else if (state.modals.settingsOpen) state.closeSettings();
        else if (state.modals.addAccountOpen) state.closeAddAccount();
        else if (state.modals.composeOpen) return;
        else if (state.modals.onboardingOpen) {
          void state.updateSettings((s) => ({
            ...s,
            general: { ...s.general, welcomeTourCompleted: true },
          }));
          state.setOnboardingOpen(false);
        }
        else if (state.modals.alertsOpen) state.setAlertsOpen(false);
        else if (state.modals.helpOpen) state.setHelpOpen(false);
        else if (state.selectedThreadIds.length > 1) state.clearSelection();
        else if (state.settings.appearance.layout !== "panels" && state.activeThreadId) {
          void state.openThread(null);
        }
        return;
      }

      // Zoom controls (Ctrl+=/-/0 & Ctrl+Shift+=/-/0)
      if ((e.ctrlKey || e.metaKey) && (e.key === "=" || e.key === "+" || e.key === "-" || e.key === "0")) {
        e.preventDefault();
        const isEmail = e.shiftKey || e.altKey;
        void state.updateSettings((s) => {
          if (isEmail) {
            const cur = s.appearance.emailScale;
            const next = e.key === "0" ? 1 : e.key === "-" ? Math.max(0.8, cur - 0.1) : Math.min(2.0, cur + 0.1);
            return { ...s, appearance: { ...s.appearance, emailScale: Number(next.toFixed(2)) } };
          }
          const cur = s.appearance.zoom;
          const next = e.key === "0" ? 1 : e.key === "-" ? Math.max(0.8, cur - 0.1) : Math.min(1.6, cur + 0.1);
          return { ...s, appearance: { ...s.appearance, zoom: Number(next.toFixed(2)) } };
        });
        return;
      }

      // Account switch Ctrl+1..9
      if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && /^[1-9]$/.test(e.key)) {
        const idx = Number(e.key) - 1;
        if (state.accounts[idx]) {
          e.preventDefault();
          state.setActiveAccount(state.accounts[idx].id);
          return;
        }
      }

      // Workspace switch Alt+0..9
      if (e.altKey && !e.ctrlKey && /^[0-9]$/.test(e.key)) {
        e.preventDefault();
        if (e.key === "0") state.setActiveWorkspace(null);
        else {
          const ws = state.workspaces[Number(e.key) - 1];
          if (ws) state.setActiveWorkspace(ws.id);
        }
        return;
      }

      if (editable) return;

      // Undo Ctrl+Z
      if (combo === "Ctrl+Z") {
        e.preventDefault();
        void state.triggerUndo();
        return;
      }

      // Any open modal blocks single-key mail shortcuts
      if (
        state.modals.composeOpen ||
        state.modals.addAccountOpen ||
        state.modals.settingsOpen ||
        state.modals.searchPaletteOpen
      ) {
        return;
      }

      const bindings = resolveBindings(
        state.settings.shortcuts.preset,
        state.settings.shortcuts.customBindings
      );

      // 2-key chord support (G I, G T, G D)
      const now = Date.now();
      if (chordRef.current && now - chordRef.current.at < 900) {
        const seq = `${chordRef.current.key} ${e.key.toUpperCase()}`;
        chordRef.current = null;
        if (seq === bindings.go_to_inbox) {
          e.preventDefault();
          state.selectMailbox("inbox");
          return;
        }
        if (seq === bindings.go_to_sent) {
          e.preventDefault();
          state.selectMailbox("sent");
          return;
        }
        if (seq === bindings.go_to_drafts) {
          e.preventDefault();
          state.selectMailbox("drafts");
          return;
        }
      }
      if (!e.ctrlKey && !e.metaKey && !e.altKey && e.key.toUpperCase() === "G") {
        chordRef.current = { key: "G", at: now };
        return;
      }

      const matches = (target: string) => target.toUpperCase() === combo.toUpperCase() || target === e.key;

      if (matches(bindings.new_message)) {
        e.preventDefault();
        state.openCompose();
      } else if (matches(bindings.toggle_ask_ai)) {
        e.preventDefault();
        state.setActiveView("mail");
        state.setRightPaneMode(state.rightPaneMode === "ai" ? "reader" : "ai");
      } else if (matches(bindings.refresh_sync) || e.key === "F5") {
        e.preventDefault();
        void state.syncNow();
      } else if (state.activeView === "mail") {
        if (matches(bindings.next_message) || e.key === "ArrowDown") {
          e.preventDefault();
          state.selectNextThread(1);
        } else if (matches(bindings.previous_message) || e.key === "ArrowUp") {
          e.preventDefault();
          state.selectNextThread(-1);
        } else if (matches(bindings.archive)) {
          e.preventDefault();
          void state.runBatchAction("archive");
        } else if (matches(bindings.delete)) {
          e.preventDefault();
          void state.runBatchAction("trash");
        } else if (matches(bindings.toggle_read) && state.activeThread) {
          e.preventDefault();
          void state.runBatchAction(state.activeThread.isRead ? "mark_unread" : "mark_read");
        } else if (matches(bindings.toggle_star) && state.activeThread) {
          e.preventDefault();
          void state.runBatchAction(state.activeThread.isStarred ? "unstar" : "star");
        } else if (matches(bindings.snooze)) {
          e.preventDefault();
          void state.runBatchAction("snooze");
        } else if (matches(bindings.mark_junk)) {
          e.preventDefault();
          void state.runBatchAction("mark_junk");
        } else if (matches(bindings.reply) && state.activeThread && state.messages.length > 0) {
          e.preventDefault();
          const last = state.messages[state.messages.length - 1];
          const accEmail = state.accounts
            .find((a) => a.id === state.activeThread?.accountId)
            ?.email?.toLowerCase();
          const to =
            last.replyTo && last.replyTo.length > 0
              ? last.replyTo
              : accEmail && last.from.email.toLowerCase() === accEmail && last.to.length > 0
                ? last.to
                : [last.from];
          const refs = [...last.references, ...(last.rfcMessageId ? [last.rfcMessageId] : [])];
          const subj = state.activeThread.subject.toLowerCase().startsWith("re:")
            ? state.activeThread.subject
            : `Re: ${state.activeThread.subject}`;
          state.openCompose({
            accountId: state.activeThread.accountId,
            to,
            subject: subj,
            inReplyTo: last.rfcMessageId,
            references: refs,
            replyToMessageId: last.id,
            replyMode: "reply",
          });
        } else if (matches(bindings.reply_all) && state.activeThread && state.messages.length > 0) {
          e.preventDefault();
          const last = state.messages[state.messages.length - 1];
          const accEmail = (
            state.accounts.find((a) => a.id === state.activeThread?.accountId)?.email ?? ""
          ).toLowerCase();
          const seen = new Set<string>();
          const primary =
            last.replyTo && last.replyTo.length > 0
              ? last.replyTo
              : accEmail && last.from.email.toLowerCase() === accEmail && last.to.length > 0
                ? last.to
                : [last.from];
          const to = primary.filter((r) => {
            const k = r.email.toLowerCase();
            if (!k || seen.has(k)) return false;
            seen.add(k);
            return true;
          });
          const cc = [...last.to, ...last.cc].filter((r) => {
            const k = r.email.toLowerCase();
            if (!k || k === accEmail || seen.has(k)) return false;
            seen.add(k);
            return true;
          });
          const refs = [...last.references, ...(last.rfcMessageId ? [last.rfcMessageId] : [])];
          const subj = state.activeThread.subject.toLowerCase().startsWith("re:")
            ? state.activeThread.subject
            : `Re: ${state.activeThread.subject}`;
          state.openCompose({
            accountId: state.activeThread.accountId,
            to,
            cc,
            subject: subj,
            inReplyTo: last.rfcMessageId,
            references: refs,
            replyToMessageId: last.id,
            replyMode: "reply_all",
          });
        } else if (matches(bindings.forward) && state.activeThread && state.messages.length > 0) {
          e.preventDefault();
          const last = state.messages[state.messages.length - 1];
          const subj = state.activeThread.subject.toLowerCase().startsWith("fwd:")
            ? state.activeThread.subject
            : `Fwd: ${state.activeThread.subject}`;
          state.openCompose({
            accountId: state.activeThread.accountId,
            subject: subj,
            body: last.plainText ?? last.snippet,
            replyMode: "forward",
          });
        }
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [windowRoute, accounts, workspaces]);

  // Drag resize handlers for Sidebar & MessageList
  const startResize = (which: "sidebar" | "list", startX: number) => {
    setDraggingHandle(which);
    const initial = which === "sidebar" ? sidebarWidth : listWidth;
    const onMove = (ev: MouseEvent) => {
      const delta = ev.clientX - startX;
      if (which === "sidebar") {
        setSidebarWidth(Math.max(200, Math.min(360, initial + delta)));
      } else {
        setListWidth(Math.max(260, Math.min(600, initial + delta)));
      }
    };
    const onUp = () => {
      setDraggingHandle(null);
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  };

  // Auxiliary Window Routes
  if (windowRoute === "notch") return <NotchHud />;
  if (windowRoute === "tray") return <TrayPopup />;
  if (windowRoute === "settings") {
    return (
      <div className="h-screen w-screen overflow-hidden">
        <Suspense fallback={null}>
          <SettingsWindow standalone />
        </Suspense>
      </div>
    );
  }

  const layout = settings.appearance.layout;
  const showMultiSelect = selectedThreadIds.length > 1;
  const showReaderInPanels = rightPaneMode === "reader" && (activeThreadId !== null || showMultiSelect);
  // Keep cold-start rendering compositor-light: skip multi-pane simultaneous transform animations
  // so integrated laptop GPUs never drop frames while the startup splash fades out.
  const paneAnimClass = undefined;
  const paneDelay = (_ms: number): React.CSSProperties | undefined => undefined;

  return (
    <div
      className="flex h-screen w-screen flex-col overflow-hidden"
      style={{
        backgroundColor: "var(--surface-frame)",
        zoom: settings.appearance.zoom,
      }}
    >
      <div className={cn("relative z-20 w-full shrink-0", paneAnimClass)} style={paneDelay(0)}>
        <TitleBar />
      </div>

      <div className="flex min-h-0 flex-1 overflow-hidden pr-[6px] pb-[6px]">
        <div className={cn("flex shrink-0", paneAnimClass)} style={paneDelay(50)}>
          <ActivityRail />
        </div>

        {/* Keep-Alive View Router: instant 0ms transitions without Suspense blank flashes */}
        {(activeView === "calendar" || mountedViews.has("calendar")) && (
          <div
            className={cn(
              "min-w-0 flex-1 overflow-hidden rounded-[10px]",
              activeView === "calendar" ? "animate-view-in flex" : "hidden"
            )}
          >
            <CalendarPage />
          </div>
        )}

        {(activeView === "contacts" || mountedViews.has("contacts")) && (
          <div
            className={cn(
              "min-w-0 flex-1 overflow-hidden rounded-[10px]",
              activeView === "contacts" ? "animate-view-in flex" : "hidden"
            )}
          >
            <ContactsPage />
          </div>
        )}

        {(activeView === "notes" || mountedViews.has("notes")) && (
          <div
            className={cn(
              "min-w-0 flex-1 overflow-hidden rounded-[10px]",
              activeView === "notes" ? "animate-view-in flex" : "hidden"
            )}
          >
            <NotesPage />
          </div>
        )}

        {(activeView === "bookmarks" || mountedViews.has("bookmarks")) && (
          <div
            className={cn(
              "min-w-0 flex-1 overflow-hidden rounded-[10px]",
              activeView === "bookmarks" ? "animate-view-in flex" : "hidden"
            )}
          >
            <BookmarksPage />
          </div>
        )}

        {/* Mail Workspace supporting all 4 Layout Modes (always kept alive) */}
        <main
          className={cn(
            "min-w-0 flex-1 overflow-hidden",
            activeView === "mail" ? "animate-view-in flex" : "hidden"
          )}
        >
            {!sidebarCollapsed && (
              <>
                <div className={cn("flex h-full shrink-0", paneAnimClass)} style={paneDelay(100)}>
                  <MailboxSidebar width={sidebarWidth} />
                </div>
                <div
                  className="resize-handle"
                  data-dragging={draggingHandle === "sidebar"}
                  onMouseDown={(e) => startResize("sidebar", e.clientX)}
                  onDoubleClick={() => {
                    setSidebarWidth(240);
                    void updateSettings((s) => ({
                      ...s,
                      appearance: { ...s.appearance, sidebarWidth: 240 },
                    }));
                  }}
                />
              </>
            )}

            <div key={layout} className="animate-layout-in flex min-w-0 flex-1 overflow-hidden">
              {layout === "panels" && (
                <>
                  <div className={cn("flex h-full shrink-0", paneAnimClass)} style={paneDelay(150)}>
                    <MessageList width={listWidth} />
                  </div>
                  <div
                    className="resize-handle"
                    data-dragging={draggingHandle === "list"}
                    onMouseDown={(e) => startResize("list", e.clientX)}
                    onDoubleClick={() => {
                      setListWidth(340);
                      void updateSettings((s) => ({
                        ...s,
                        appearance: { ...s.appearance, listWidth: 340 },
                      }));
                    }}
                  />
                  <div className={cn("flex min-w-0 flex-1 overflow-hidden", paneAnimClass)} style={paneDelay(200)}>
                    {showReaderInPanels ? <ReaderPane /> : <AiChatView />}
                  </div>
                </>
              )}

              {layout === "wide" && (
                <div className="flex min-w-0 flex-1 gap-1.5 overflow-hidden">
                  {activeThreadId || showMultiSelect ? (
                    <ReaderPane onBack={() => void openThread(null)} />
                  ) : (
                    <MessageList wideMode />
                  )}
                  {settings.ai.enabled && settings.appearance.wideShowAskAi && (
                    <div className="w-[380px] shrink-0 flex overflow-hidden">
                      <AiChatView compact />
                    </div>
                  )}
                </div>
              )}

              {layout === "spark" && (
                <div className="flex min-w-0 flex-1 flex-col gap-1.5 overflow-hidden">
                  <div className="flex items-center justify-center py-0.5">
                    <div className="inline-flex rounded-full bg-[var(--fill-pill)] p-0.5">
                      <button
                        type="button"
                        onClick={() => setRightPaneMode("reader")}
                        className={cn(
                          "press-scale inline-flex h-[26px] items-center gap-1.5 rounded-full px-3.5 text-[12px] font-semibold transition-colors",
                          rightPaneMode !== "ai"
                            ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                            : "text-[var(--text-secondary)]"
                        )}
                      >
                        <Mail size={12.5} /> Mail
                      </button>
                      {settings.ai.enabled && (
                        <button
                          type="button"
                          onClick={() => setRightPaneMode("ai")}
                          className={cn(
                            "press-scale inline-flex h-[26px] items-center gap-1.5 rounded-full px-3.5 text-[12px] font-semibold transition-colors",
                            rightPaneMode === "ai"
                              ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                              : "text-[var(--text-secondary)]"
                          )}
                        >
                          <SparkleIcon size={12} /> Ask AI
                        </button>
                      )}
                    </div>
                  </div>
                  {rightPaneMode === "ai" ? (
                    <AiChatView />
                  ) : activeThreadId || showMultiSelect ? (
                    <ReaderPane onBack={() => void openThread(null)} />
                  ) : (
                    <MessageList wideMode />
                  )}
                </div>
              )}

              {layout === "minimal" && (
                <div className="flex min-w-0 flex-1 overflow-hidden">
                  {rightPaneMode === "ai" ? (
                    <AiChatView />
                  ) : activeThreadId || showMultiSelect ? (
                    <ReaderPane onBack={() => void openThread(null)} />
                  ) : activeMailboxRole === "inbox" ? (
                    <MinimalHome />
                  ) : (
                    <MessageList wideMode />
                  )}
                </div>
              )}
            </div>
          </main>
      </div>

      {/* Modals & Floating Overlays (lazy-loaded on demand) */}
      <UpdateBanner />
      <Suspense fallback={null}>
        {modals.addAccountOpen && <AccountSheet />}
        {modals.composeOpen && <ComposeModal />}
        {modals.searchPaletteOpen && <SearchPalette />}
        {modals.onboardingOpen && <OnboardingTour />}
      </Suspense>
      <UndoToastStack />
      <GlobalContextMenu />

      {modals.settingsOpen && (
        <div
          className="fixed inset-0 z-50 flex items-center justify-center p-6"
          style={{ backgroundColor: "var(--scrim-modal)" }}
          onClick={closeSettings}
        >
          <div
            onClick={(e) => e.stopPropagation()}
            className="animate-modal-in h-[min(680px,88vh)] w-[min(900px,92vw)] overflow-hidden rounded-[16px]"
            style={{ boxShadow: "var(--shadow-modal)" }}
          >
            <Suspense fallback={null}>
              <SettingsWindow
                onClose={closeSettings}
                initialSection={modals.settingsInitialSection}
              />
            </Suspense>
          </div>
        </div>
      )}

      {splashPhase !== "done" && (
        <StartupSplash
          key={splashKey}
          initialized={initialized}
          onRevealStart={() => setSplashPhase("exiting")}
          onComplete={() => setSplashPhase("done")}
        />
      )}
    </div>
  );
};

export default App;
