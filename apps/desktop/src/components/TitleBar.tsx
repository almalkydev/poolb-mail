import React, { useState } from "react";
import {
  Bell,
  Bookmark,
  Calendar,
  CheckCheck,
  CheckCircle2,
  HelpCircle,
  Inbox,
  Loader2,
  Minus,
  PanelLeft,
  RefreshCw,
  RotateCw,
  Settings,
  Square,
  StickyNote,
  Users,
  X,
} from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { formatRelativeTime, formatSyncAgo } from "../lib/format";
import { isTauriRuntime } from "../lib/transport";
import { PoolbLockup } from "./BrandMark";
import { openContextMenu } from "./ContextMenu";

export const TitleBar: React.FC = () => {
  const settings = useAppStore((s) => s.settings);
  const workspaces = useAppStore((s) => s.workspaces);
  const accounts = useAppStore((s) => s.accounts);
  const activeWorkspaceId = useAppStore((s) => s.activeWorkspaceId);
  const activeView = useAppStore((s) => s.activeView);
  const syncStatus = useAppStore((s) => s.syncStatus);
  const lastSyncAt = useAppStore((s) => s.lastSyncAt);
  const alerts = useAppStore((s) => s.alerts);
  const unreadInboxThreads = useAppStore((s) => s.unreadInboxThreads);
  const alertsOpen = useAppStore((s) => s.modals.alertsOpen);
  const helpOpen = useAppStore((s) => s.modals.helpOpen);
  const updateState = useAppStore((s) => s.updateState);
  const applyUpdateAndRestart = useAppStore((s) => s.applyUpdateAndRestart);
  const showUpdateBanner = useAppStore((s) => s.showUpdateBanner);

  const setActiveWorkspace = useAppStore((s) => s.setActiveWorkspace);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const syncNow = useAppStore((s) => s.syncNow);
  const openSettings = useAppStore((s) => s.openSettings);
  const setAlertsOpen = useAppStore((s) => s.setAlertsOpen);
  const setHelpOpen = useAppStore((s) => s.setHelpOpen);
  const markAlertsRead = useAppStore((s) => s.markAlertsRead);
  const markAllAsRead = useAppStore((s) => s.markAllAsRead);
  const jumpToUnreadThread = useAppStore((s) => s.jumpToUnreadThread);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);

  const [pausedAlerts, setPausedAlerts] = useState(false);

  const unseenAlerts = alerts.filter((a) => !a.read).length;
  const totalUnread = accounts.reduce((acc, a) => acc + a.unreadCount, 0);
  const showRail = settings.appearance.showAccountBar;

  const handleWindowAction = async (action: "minimize" | "maximize" | "close") => {
    if (!isTauriRuntime()) return;
    try {
      const { getCurrentWindow } = await import("@tauri-apps/api/window");
      const win = getCurrentWindow();
      if (action === "minimize") await win.minimize();
      else if (action === "maximize") await win.toggleMaximize();
      else await win.close();
    } catch {
      /* ignore outside Tauri */
    }
  };

  return (
    <header
      className="titlebar-drag relative flex h-[38px] w-full shrink-0 items-center justify-between px-2.5 select-none"
      style={{ backgroundColor: "var(--surface-frame)" }}
    >
      {/* Left zone: Brand Lockup + Sidebar toggle + Sync status chip + migrated rail icons if hidden */}
      <div className="titlebar-no-drag flex items-center gap-1.5 min-w-0">
        <button
          type="button"
          onClick={() => {
            setActiveView("mail");
            setActiveWorkspace(null);
          }}
          onContextMenu={(e) =>
            openContextMenu(e, [
              { kind: "header", id: "hdr-brand", label: "Poolb Mail" },
              {
                id: "brand-home",
                label: "All Accounts Inbox",
                icon: <Inbox size={13.5} />,
                onSelect: () => {
                  setActiveView("mail");
                  setActiveWorkspace(null);
                },
              },
              {
                id: "brand-sync",
                label: "Sync All Accounts",
                icon: <RefreshCw size={13.5} />,
                onSelect: () => void syncNow(),
              },
              { kind: "separator", id: "sep-brand" },
              {
                id: "brand-settings",
                label: "Settings",
                icon: <Settings size={13.5} />,
                shortcut: "Ctrl+,",
                onSelect: () => openSettings(),
              },
            ])
          }
          title="poolb — Back to All Accounts"
          className="press-scale inline-flex h-[28px] items-center rounded-[7px] px-1.5 text-[var(--text-primary)] hover:bg-[var(--fill-hover)] transition-colors"
        >
          <PoolbLockup layout="horizontal" markSize={16} />
        </button>

        <div
          className="mx-0.5 h-[14px] w-[1px] shrink-0"
          style={{ backgroundColor: "var(--border-separator)" }}
          aria-hidden="true"
        />

        <button
          type="button"
          onClick={toggleSidebar}
          onContextMenu={(e) =>
            openContextMenu(e, [
              { kind: "header", id: "hdr-sidebar-btn", label: "Sidebar" },
              {
                id: "sb-toggle",
                label: "Toggle Sidebar",
                icon: <PanelLeft size={13.5} />,
                onSelect: toggleSidebar,
              },
              {
                id: "sb-layout",
                label: "Layout Settings…",
                icon: <Settings size={13.5} />,
                onSelect: () => openSettings("layout"),
              },
            ])
          }
          title="Toggle Sidebar"
          className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-[7px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          <PanelLeft size={15} strokeWidth={1.75} />
        </button>

        {!showRail && (
          <div className="flex items-center gap-0.5 mr-1">
            {(
              [
                { id: "mail", icon: Inbox, label: "Inbox" },
                { id: "calendar", icon: Calendar, label: "Calendar" },
                { id: "contacts", icon: Users, label: "Contacts" },
                { id: "notes", icon: StickyNote, label: "Notes" },
                { id: "bookmarks", icon: Bookmark, label: "Bookmarks" },
              ] as const
            ).map((item) => (
              <button
                key={item.id}
                type="button"
                onClick={() => setActiveView(item.id)}
                title={item.label}
                className={cn(
                  "inline-flex h-[26px] w-[28px] items-center justify-center rounded-[6px] transition-colors",
                  activeView === item.id
                    ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                )}
              >
                <item.icon size={14} strokeWidth={1.75} />
              </button>
            ))}
            <button
              type="button"
              onClick={() => openSettings()}
              title="Settings (Ctrl+,)"
              className="inline-flex h-[26px] w-[28px] items-center justify-center rounded-[6px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
            >
              <Settings size={14} strokeWidth={1.75} />
            </button>
          </div>
        )}

        <button
          type="button"
          onClick={() => void syncNow()}
          onContextMenu={(e) =>
            openContextMenu(e, [
              { kind: "header", id: "hdr-sync", label: "Mail Sync" },
              {
                id: "sync-now",
                label: "Sync All Accounts Now",
                icon: <RefreshCw size={13.5} />,
                onSelect: () => void syncNow(),
              },
              {
                id: "sync-settings",
                label: "Account & Sync Settings…",
                icon: <Settings size={13.5} />,
                onSelect: () => openSettings("accounts"),
              },
            ])
          }
          title="Sync all accounts (Ctrl+Shift+N)"
          className="inline-flex items-center gap-1.5 rounded-full px-2 py-1 text-[11.5px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          {syncStatus === "syncing" ? (
            <RefreshCw size={12} className="animate-spin text-[var(--accent)]" />
          ) : (
            <CheckCircle2 size={12} className="text-[var(--text-secondary)] opacity-75" />
          )}
          <span className="truncate">
            {syncStatus === "syncing" ? "Syncing…" : formatSyncAgo(lastSyncAt)}
          </span>
        </button>
      </div>

      {/* Center zone: Workspace Tabs */}
      <div className="titlebar-no-drag flex items-center gap-1 rounded-full px-1 py-0.5">
        <button
          type="button"
          onClick={() => setActiveWorkspace(null)}
          onContextMenu={(e) =>
            openContextMenu(e, [
              { kind: "header", id: "hdr-all-acc", label: "All Accounts" },
              {
                id: "ws-all-open",
                label: "Show All Accounts",
                icon: <Inbox size={13.5} />,
                onSelect: () => setActiveWorkspace(null),
              },
              {
                id: "ws-all-read",
                label: "Mark All as Read",
                icon: <CheckCheck size={13.5} />,
                disabled: totalUnread === 0,
                onSelect: () => void markAllAsRead(),
              },
              {
                id: "ws-manage",
                label: "Manage Workspaces…",
                icon: <Settings size={13.5} />,
                onSelect: () => openSettings("workspaces"),
              },
            ])
          }
          className={cn(
            "inline-flex h-[26px] items-center gap-1.5 rounded-full px-3 text-[12px] font-medium transition-all duration-200",
            activeWorkspaceId === null
              ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
              : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
          )}
        >
          <span>All Accounts</span>
          {settings.workspaces.allAccountsShowUnread && totalUnread > 0 && (
            <span className="rounded-full bg-[var(--fill-pill)] px-1.5 py-0.2 text-[10.5px] font-semibold leading-none tabular-nums text-[var(--text-secondary)]">
              {totalUnread > 999 ? "999+" : totalUnread}
            </span>
          )}
        </button>

        {workspaces.map((ws) => {
          const unread = accounts
            .filter((a) => ws.accountIds.includes(a.id))
            .reduce((sum, a) => sum + a.unreadCount, 0);
          const active = activeWorkspaceId === ws.id;
          return (
            <button
              key={ws.id}
              type="button"
              onClick={() => setActiveWorkspace(ws.id)}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: `hdr-ws-${ws.id}`, label: ws.name },
                  {
                    id: `ws-open-${ws.id}`,
                    label: `Switch to ${ws.name}`,
                    icon: <Inbox size={13.5} />,
                    onSelect: () => setActiveWorkspace(ws.id),
                  },
                  {
                    id: `ws-cfg-${ws.id}`,
                    label: "Manage Workspaces…",
                    icon: <Settings size={13.5} />,
                    onSelect: () => openSettings("workspaces"),
                  },
                ])
              }
              className={cn(
                "inline-flex h-[26px] items-center gap-1.5 rounded-full px-2.5 text-[12px] font-medium transition-all duration-200",
                active
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              )}
            >
              <span className="text-[12px] leading-none">{ws.icon}</span>
              <span>{ws.name}</span>
              {ws.showUnreadCount && unread > 0 && (
                <span className="rounded-full bg-[var(--fill-pill)] px-1.5 text-[10.5px] font-semibold leading-none tabular-nums text-[var(--text-secondary)]">
                  {unread > 999 ? "999+" : unread}
                </span>
              )}
            </button>
          );
        })}
      </div>

      {/* Right zone: Seamless Update Pill (when ready/downloading in background), Alerts Bell, Help (?), Window Controls */}
      <div className="titlebar-no-drag flex items-center gap-1">
        {updateState.stagedUpdate && !updateState.restarting && (
          <button
            type="button"
            onClick={() => void applyUpdateAndRestart()}
            onContextMenu={(e) =>
              openContextMenu(e, [
                {
                  kind: "header",
                  id: "hdr-upd-pill",
                  label: `Update v${updateState.stagedUpdate?.version ?? ""} Ready`,
                },
                {
                  id: "upd-pill-restart",
                  label: "Restart to Update Now",
                  icon: <RotateCw size={13.5} />,
                  onSelect: () => void applyUpdateAndRestart(),
                },
                {
                  id: "upd-pill-details",
                  label: "View Release Notes…",
                  icon: <Settings size={13.5} />,
                  onSelect: () => openSettings("software_update"),
                },
              ])
            }
            title={`Poolb Mail v${updateState.stagedUpdate.version} is verified and ready — click to restart & update silently`}
            className="press-scale mr-1 inline-flex h-[24px] items-center gap-1.5 rounded-full px-2.5 text-[11px] font-semibold transition-opacity hover:opacity-90"
            style={{
              backgroundColor: "rgba(48,209,88,0.16)",
              color: "var(--palette-green)",
              border: "1px solid rgba(48,209,88,0.28)",
            }}
          >
            <RotateCw size={11} />
            <span>Restart to update</span>
          </button>
        )}

        {!updateState.stagedUpdate && updateState.installing && updateState.bannerDismissed && (
          <button
            type="button"
            onClick={showUpdateBanner}
            title="Update downloading in background — click to view progress"
            className="press-scale mr-1 inline-flex h-[24px] items-center gap-1.5 rounded-full px-2.5 text-[11px] font-medium tabular-nums transition-colors hover:bg-[var(--fill-hover)]"
            style={{
              backgroundColor: "rgba(var(--accent-rgb),0.14)",
              color: "var(--accent)",
            }}
          >
            <Loader2 size={11} className="animate-spin" />
            <span>
              {updateState.progress?.stage === "verifying"
                ? "Verifying…"
                : updateState.progress?.stage === "preparing"
                  ? "Preparing…"
                  : `Updating ${Math.round(updateState.progress?.percent ?? 0)}%`}
            </span>
          </button>
        )}

        {/* Alerts Bell */}
        <div className="relative">
          <button
            type="button"
            onClick={() => {
              const next = !alertsOpen;
              setAlertsOpen(next);
              setHelpOpen(false);
              if (next) markAlertsRead();
            }}
            onContextMenu={(e) =>
              openContextMenu(e, [
                { kind: "header", id: "hdr-bell", label: "Notifications" },
                {
                  id: "bell-open",
                  label: alertsOpen ? "Hide Notifications" : "View Notifications",
                  icon: <Bell size={13.5} />,
                  onSelect: () => {
                    setAlertsOpen(!alertsOpen);
                    setHelpOpen(false);
                  },
                },
                {
                  id: "bell-mark-read",
                  label: "Mark All as Read",
                  icon: <CheckCheck size={13.5} />,
                  disabled: totalUnread === 0 && alerts.length === 0,
                  onSelect: () => void markAllAsRead(),
                },
                {
                  id: "bell-settings",
                  label: "Notification Settings…",
                  icon: <Settings size={13.5} />,
                  onSelect: () => openSettings("notifications"),
                },
              ])
            }
            title="Notifications & Alerts"
            className={cn(
              "relative inline-flex h-[28px] w-[28px] items-center justify-center rounded-[7px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors",
              alertsOpen && "bg-[var(--fill-selected)] text-[var(--text-primary)]"
            )}
          >
            <Bell size={14} strokeWidth={1.75} />
            {(unseenAlerts > 0 || totalUnread > 0) && (
              <span className="absolute right-1.5 top-1.5 h-1.5 w-1.5 rounded-full bg-[var(--palette-red)]" />
            )}
          </button>

          {alertsOpen && (
            <div
              className="animate-modal-in absolute right-0 top-[34px] z-50 w-[336px] rounded-[14px] p-3"
              style={{
                backgroundColor: "var(--surface-popover)",
                boxShadow: "var(--shadow-popover)",
              }}
            >
              <div className="flex items-center justify-between gap-2 pb-2 border-b border-[var(--border-separator)]">
                <div className="flex items-center gap-1.5">
                  <span className="text-[13px] font-semibold">Notifications</span>
                  {totalUnread > 0 && (
                    <span className="rounded-full bg-[var(--fill-pill)] px-1.5 py-0.2 text-[10.5px] font-semibold tabular-nums text-[var(--text-secondary)]">
                      {totalUnread}
                    </span>
                  )}
                </div>
                <div className="flex items-center gap-1.5">
                  {(totalUnread > 0 || alerts.length > 0) && (
                    <button
                      type="button"
                      data-testid="alerts-mark-all-read"
                      onClick={() => {
                        void markAllAsRead();
                        setAlertsOpen(false);
                      }}
                      className="press-scale inline-flex items-center gap-1 rounded-full bg-[var(--accent)] px-2.5 py-0.5 text-[11px] font-semibold text-white hover:opacity-90"
                    >
                      <CheckCheck size={11.5} />
                      <span>Mark all read</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => setPausedAlerts((v) => !v)}
                    className="rounded-full bg-[var(--fill-pill)] px-2 py-0.5 text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  >
                    {pausedAlerts ? "Resume" : "Pause 1h"}
                  </button>
                </div>
              </div>
              {unreadInboxThreads.length > 0 ? (
                <div className="mt-2 max-h-[300px] space-y-1 overflow-y-auto">
                  {unreadInboxThreads.slice(0, 12).map((t) => {
                    const tabBadge =
                      t.category === "updates" || t.category === "receipts"
                        ? { label: "Updates", color: "#BF5AF2" }
                        : t.category === "promotions" || t.category === "newsletters"
                          ? { label: "Promotions", color: "#FF375F" }
                          : t.category === "social"
                            ? { label: "Social", color: "#30D158" }
                            : { label: "Primary", color: "#0A84FF" };
                    return (
                      <button
                        key={t.id}
                        type="button"
                        onClick={() => {
                          setAlertsOpen(false);
                          void jumpToUnreadThread(t);
                        }}
                        className="flex w-full flex-col gap-0.5 rounded-[10px] p-2 text-left hover:bg-[var(--fill-hover)] transition-colors"
                      >
                        <div className="flex items-center justify-between gap-2">
                          <div className="flex min-w-0 items-center gap-1.5">
                            <span className="h-2 w-2 shrink-0 rounded-full bg-[#3E62FF]" />
                            <span className="truncate text-[12.5px] font-semibold text-[var(--text-primary)]">
                              {t.lastSender.name || t.lastSender.email}
                            </span>
                          </div>
                          <span className="shrink-0 text-[10.5px] text-[var(--text-tertiary)] tabular-nums">
                            {formatRelativeTime(t.lastMessageAt)}
                          </span>
                        </div>
                        <div className="flex items-center justify-between gap-2 pl-3.5">
                          <span className="truncate text-[11.5px] text-[var(--text-secondary)]">
                            {t.subject || "(No subject)"}
                          </span>
                          <span
                            className="shrink-0 rounded-full px-1.5 py-0.5 text-[9.5px] font-semibold"
                            style={{
                              backgroundColor: `${tabBadge.color}22`,
                              color: tabBadge.color,
                            }}
                          >
                            {tabBadge.label}
                          </span>
                        </div>
                      </button>
                    );
                  })}
                </div>
              ) : alerts.length === 0 ? (
                <div className="py-7 text-center text-[12px] text-[var(--text-secondary)]">
                  {totalUnread > 0
                    ? `You have ${totalUnread} unread ${totalUnread === 1 ? "message" : "messages"} across your accounts.`
                    : "No notifications. You're all caught up."}
                </div>
              ) : (
                <div className="mt-2 max-h-[260px] space-y-1.5 overflow-y-auto">
                  {alerts.map((a) => (
                    <div
                      key={a.id}
                      className="rounded-[9px] p-2 hover:bg-[var(--fill-hover)] transition-colors"
                    >
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[12.5px] font-medium truncate">{a.title}</span>
                        <span className="text-[10.5px] text-[var(--text-tertiary)] shrink-0">
                          {formatRelativeTime(a.createdAt)}
                        </span>
                      </div>
                      <p className="mt-0.5 text-[11.5px] text-[var(--text-secondary)] line-clamp-2">
                        {a.body}
                      </p>
                    </div>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>

        {/* Help Button */}
        <div className="relative">
          <button
            type="button"
            onClick={() => {
              setHelpOpen(!helpOpen);
              setAlertsOpen(false);
            }}
            title="Help & Shortcuts"
            className={cn(
              "inline-flex h-[28px] w-[28px] items-center justify-center rounded-[7px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors",
              helpOpen && "bg-[var(--fill-selected)] text-[var(--text-primary)]"
            )}
          >
            <HelpCircle size={14} strokeWidth={1.75} />
          </button>

          {helpOpen && (
            <div
              className="animate-modal-in absolute right-0 top-[34px] z-50 w-[300px] rounded-[14px] p-4"
              style={{
                backgroundColor: "var(--surface-popover)",
                boxShadow: "var(--shadow-popover)",
              }}
            >
              <p className="font-editorial text-[17px] leading-snug text-[var(--text-primary)]">
                Fast, calm, local-first mail built on Rust.
              </p>
              <div className="mt-3 space-y-1.5 text-[12px] text-[var(--text-secondary)] border-t border-[var(--border-separator)] pt-2.5">
                <div className="flex justify-between">
                  <span>Command Palette</span>
                  <kbd className="rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold">Ctrl+K</kbd>
                </div>
                <div className="flex justify-between">
                  <span>Compose Message</span>
                  <kbd className="rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold">Ctrl+N</kbd>
                </div>
                <div className="flex justify-between">
                  <span>Toggle Ask AI</span>
                  <kbd className="rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold">Ctrl+J</kbd>
                </div>
                <div className="flex justify-between">
                  <span>Settings</span>
                  <kbd className="rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold">Ctrl+,</kbd>
                </div>
              </div>
              <div className="mt-3 flex gap-2">
                <button
                  type="button"
                  onClick={() => {
                    setHelpOpen(false);
                    setOnboardingOpen(true);
                  }}
                  className="flex-1 rounded-full bg-[var(--fill-pill)] py-1.5 text-[12px] font-medium hover:bg-[var(--fill-pill-hover)] transition-colors"
                >
                  Welcome Tour
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setHelpOpen(false);
                    openSettings("shortcuts");
                  }}
                  className="flex-1 rounded-full bg-[var(--fill-pill)] py-1.5 text-[12px] font-medium hover:bg-[var(--fill-pill-hover)] transition-colors"
                >
                  All Shortcuts
                </button>
              </div>
            </div>
          )}
        </div>

        {/* Native Windows Caption Controls */}
        <div className="ml-1 flex items-center">
          <button
            type="button"
            onClick={() => void handleWindowAction("minimize")}
            aria-label="Minimize"
            className="inline-flex h-[32px] w-[38px] items-center justify-center rounded-[6px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            <Minus size={13} />
          </button>
          <button
            type="button"
            onClick={() => void handleWindowAction("maximize")}
            aria-label="Maximize"
            className="inline-flex h-[32px] w-[38px] items-center justify-center rounded-[6px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            <Square size={11} />
          </button>
          <button
            type="button"
            onClick={() => void handleWindowAction("close")}
            aria-label="Close"
            className="inline-flex h-[32px] w-[38px] items-center justify-center rounded-[6px] text-[var(--text-secondary)] hover:bg-[#E81123] hover:text-white transition-colors"
          >
            <X size={14} />
          </button>
        </div>
      </div>
    </header>
  );
};
