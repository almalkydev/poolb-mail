import React, { useState } from "react";
import {
  Bookmark,
  Calendar,
  CheckCheck,
  Clock,
  Inbox,
  Plus,
  RefreshCw,
  RotateCw,
  Settings,
  Sparkles,
  SquarePen,
  Star,
  StickyNote,
  Timer,
  Users,
} from "lucide-react";
import { useAppStore, type ActiveView } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { AVATAR_PALETTE, getInitials } from "../lib/format";
import { ProviderBadge } from "./BrandMark";
import { openContextMenu, type ContextMenuItem } from "./ContextMenu";

export const ActivityRail: React.FC = () => {
  const settings = useAppStore((s) => s.settings);
  const about = useAppStore((s) => s.about);
  const updateCurrentVersion = useAppStore((s) => s.updateState.currentVersion);
  const updateAvailable = useAppStore(
    (s) => s.updateState.lastCheck?.status === "update_available"
  );
  const stagedUpdate = useAppStore((s) => s.updateState.stagedUpdate);
  const updateInstalling = useAppStore((s) => s.updateState.installing);
  const updateProgress = useAppStore((s) => s.updateState.progress);
  const applyUpdateAndRestart = useAppStore((s) => s.applyUpdateAndRestart);
  const accounts = useAppStore((s) => s.accounts);
  const activeView = useAppStore((s) => s.activeView);
  const activeAccountId = useAppStore((s) => s.activeAccountId);
  const activeMailboxRole = useAppStore((s) => s.activeMailboxRole);

  const setActiveView = useAppStore((s) => s.setActiveView);
  const setActiveAccount = useAppStore((s) => s.setActiveAccount);
  const selectMailbox = useAppStore((s) => s.selectMailbox);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const openCompose = useAppStore((s) => s.openCompose);
  const openSettings = useAppStore((s) => s.openSettings);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const markAllAsRead = useAppStore((s) => s.markAllAsRead);
  const syncNow = useAppStore((s) => s.syncNow);

  const [draggedAccountId, setDraggedAccountId] = useState<string | null>(null);

  if (!settings.appearance.showAccountBar) {
    return <div className="w-[6px] shrink-0" style={{ backgroundColor: "var(--surface-frame)" }} />;
  }

  const rs = settings.appearance.railShortcuts;
  const totalUnread = accounts.reduce((sum, a) => sum + a.unreadCount, 0);
  const visibleAccounts = accounts.filter(
    (a) => !settings.appearance.hiddenRailAccountIds.includes(a.id)
  );

  const navItems: Array<{
    key: string;
    label: string;
    icon: React.ComponentType<{ size?: number; strokeWidth?: number }>;
    active: boolean;
    badge?: number;
    onClick: () => void;
  }> = [];

  if (rs.inbox) {
    navItems.push({
      key: "inbox",
      label: "All Inboxes",
      icon: Inbox,
      active: activeView === "mail" && activeAccountId === null && activeMailboxRole === "inbox",
      badge: settings.appearance.showRailUnreadBadges && totalUnread > 0 ? totalUnread : undefined,
      onClick: () => {
        setActiveView("mail");
        selectMailbox("inbox", null);
      },
    });
  }
  if (rs.important) {
    navItems.push({
      key: "important",
      label: "Important",
      icon: Star,
      active: activeView === "mail" && activeMailboxRole === "important",
      onClick: () => selectMailbox("important", null),
    });
  }
  if (rs.waiting) {
    navItems.push({
      key: "waiting",
      label: "Waiting for Reply",
      icon: Clock,
      active: activeView === "mail" && activeMailboxRole === "waiting_for_reply",
      onClick: () => selectMailbox("waiting_for_reply", null),
    });
  }
  if (rs.snoozed) {
    navItems.push({
      key: "snoozed",
      label: "Snoozed",
      icon: Timer,
      active: activeView === "mail" && activeMailboxRole === "snoozed",
      onClick: () => selectMailbox("snoozed", null),
    });
  }

  const secondaryViews: Array<{
    key: ActiveView;
    enabled: boolean;
    label: string;
    icon: React.ComponentType<{ size?: number; strokeWidth?: number }>;
  }> = [
    { key: "calendar", enabled: rs.calendar, label: "Calendar", icon: Calendar },
    { key: "contacts", enabled: rs.contacts, label: "Contacts", icon: Users },
    { key: "notes", enabled: rs.notes, label: "Notes", icon: StickyNote },
    { key: "bookmarks", enabled: rs.bookmarks, label: "Bookmarks", icon: Bookmark },
  ];

  for (const sv of secondaryViews) {
    if (!sv.enabled) continue;
    navItems.push({
      key: sv.key,
      label: sv.label,
      icon: sv.icon,
      active: activeView === sv.key,
      onClick: () => setActiveView(sv.key),
    });
  }

  const versionLabel = updateCurrentVersion || about.version;

  return (
    <nav
      aria-label="Activity Rail"
      className="flex w-[64px] shrink-0 flex-col items-center pb-2.5 pt-1 select-none"
      style={{ backgroundColor: "var(--surface-frame)" }}
    >
      {/* Top View Shortcuts */}
      <div className="flex w-full flex-col items-center gap-1.5 pt-1">
        {navItems.map((item) => {
          const Icon = item.icon;
          const buildNavContextItems = (): ContextMenuItem[] => {
            if (item.key === "inbox") {
              return [
                { kind: "header", id: "hdr-rail-inbox", label: "All Inboxes" },
                {
                  id: "rail-open-inbox",
                  label: "Open All Inboxes",
                  icon: <Inbox size={13.5} />,
                  onSelect: item.onClick,
                },
                {
                  id: "rail-mark-all-read",
                  label: "Mark All as Read",
                  icon: <CheckCheck size={13.5} />,
                  disabled: totalUnread === 0,
                  onSelect: () => void markAllAsRead(),
                },
                {
                  id: "rail-sync-all",
                  label: "Sync All Accounts",
                  icon: <RefreshCw size={13.5} />,
                  onSelect: () => void syncNow(),
                },
                { kind: "separator", id: "sep-rail-inb" },
                {
                  id: "rail-compose",
                  label: "New Email",
                  icon: <SquarePen size={13.5} />,
                  shortcut: "Ctrl+N",
                  onSelect: () => openCompose(),
                },
              ];
            }
            return [
              { kind: "header", id: `hdr-rail-${item.key}`, label: item.label },
              {
                id: `rail-open-${item.key}`,
                label: `Open ${item.label}`,
                icon: <Icon size={13.5} />,
                onSelect: item.onClick,
              },
              {
                id: `rail-sidebar-cfg-${item.key}`,
                label: "Customize Rail Shortcuts…",
                icon: <Settings size={13.5} />,
                onSelect: () => openSettings("sidebar"),
              },
            ];
          };
          return (
            <button
              key={item.key}
              type="button"
              onClick={item.onClick}
              onContextMenu={(e) =>
                openContextMenu(e, buildNavContextItems(), {
                  anchor: "element",
                  placement: "right-start",
                })
              }
              title={item.label}
              data-active={item.active}
              className={cn(
                "rail-item press-scale relative flex h-[38px] w-full items-center justify-center transition-colors",
                item.active
                  ? "text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              )}
            >
              <span className="rail-pill" />
              <span
                className={cn(
                  "relative inline-flex h-[36px] w-[36px] items-center justify-center rounded-[9px] transition-[background-color,transform] duration-150",
                  item.active
                    ? "bg-[var(--fill-selected)]"
                    : "hover:bg-[var(--fill-hover)]"
                )}
              >
                <Icon size={18} strokeWidth={1.75} />
                {item.badge !== undefined && (
                  <span
                    className="pointer-events-none absolute -right-1.5 -top-1.5 z-10 inline-flex h-[16px] min-w-[16px] items-center justify-center rounded-full bg-[var(--palette-red)] px-1 text-[10px] font-bold leading-none text-white tabular-nums ring-2"
                    style={{ ["--tw-ring-color" as string]: "var(--surface-frame)" }}
                  >
                    {item.badge > 99 ? "99+" : item.badge}
                  </span>
                )}
              </span>
            </button>
          );
        })}
      </div>

      {/* Hairline Divider */}
      <div
        className="my-2.5 h-[1px] w-[28px] shrink-0"
        style={{ backgroundColor: "var(--border-separator)" }}
      />

      {/* Account Tiles (generous py-2 headroom so top unread badges never clip) */}
      <div className="flex w-full flex-1 flex-col items-center gap-2.5 overflow-y-auto px-1 py-2">
        {visibleAccounts.map((acc) => {
          const active = activeView === "mail" && activeAccountId === acc.id;
          const color = AVATAR_PALETTE[acc.colorIndex % AVATAR_PALETTE.length];
          return (
            <button
              key={acc.id}
              type="button"
              draggable
              onDragStart={() => setDraggedAccountId(acc.id)}
              onDragEnd={() => setDraggedAccountId(null)}
              onClick={() => setActiveAccount(active ? null : acc.id)}
              onContextMenu={(e) =>
                openContextMenu(
                  e,
                  [
                    { kind: "header", id: `hdr-acc-${acc.id}`, label: acc.email },
                    {
                      id: `acc-open-${acc.id}`,
                      label: active ? "Show All Accounts" : `Focus ${acc.accountName || acc.email}`,
                      icon: <Inbox size={13.5} />,
                      onSelect: () => setActiveAccount(active ? null : acc.id),
                    },
                    {
                      id: `acc-mark-read-${acc.id}`,
                      label: "Mark Account as Read",
                      icon: <CheckCheck size={13.5} />,
                      disabled: acc.unreadCount === 0,
                      onSelect: () => void markAllAsRead({ accountId: acc.id }),
                    },
                    {
                      id: `acc-sync-${acc.id}`,
                      label: "Sync Account Now",
                      icon: <RefreshCw size={13.5} />,
                      onSelect: () => void syncNow(acc.id),
                    },
                    { kind: "separator", id: `sep-acc-${acc.id}` },
                    {
                      id: `acc-compose-${acc.id}`,
                      label: "Compose from Account",
                      icon: <SquarePen size={13.5} />,
                      onSelect: () => openCompose({ accountId: acc.id }),
                    },
                    {
                      id: `acc-settings-${acc.id}`,
                      label: "Manage Account…",
                      icon: <Settings size={13.5} />,
                      onSelect: () => openSettings("accounts"),
                    },
                  ],
                  { anchor: "element", placement: "right-start" }
                )
              }
              title={`${acc.accountName} (${acc.email})`}
              data-active={active}
              className={cn(
                "rail-item press-scale relative flex h-[42px] w-full items-center justify-center transition-transform",
                draggedAccountId === acc.id && "opacity-50 scale-95"
              )}
            >
              <span className="rail-pill" />
              <div className="relative inline-flex items-center justify-center">
                <div
                  className="flex h-[38px] w-[38px] items-center justify-center rounded-[10px] text-[12.5px] font-bold tracking-[-0.02em] text-[#0A0A0A] shadow-sm transition-transform duration-150 hover:scale-[1.04]"
                  style={{
                    background: `linear-gradient(180deg, ${color} 0%, ${color}dd 100%)`,
                  }}
                >
                  {getInitials(acc.displayName || acc.email)}
                </div>
                {/* Provider mini-badge with tight cutout ring (inline-flex prevents tall line-box cap) */}
                <span
                  className="absolute -bottom-[3px] -right-[3px] inline-flex items-center justify-center rounded-[5px] p-[1.5px] leading-none"
                  style={{ backgroundColor: "var(--surface-frame)" }}
                >
                  <ProviderBadge provider={acc.provider} size={14} />
                </span>
                {settings.appearance.showRailUnreadBadges && acc.unreadCount > 0 && (
                  <span
                    className="pointer-events-none absolute -right-1.5 -top-1.5 z-10 inline-flex h-[16px] min-w-[16px] items-center justify-center rounded-full bg-[var(--palette-red)] px-1 text-[10px] font-bold leading-none text-white tabular-nums ring-2"
                    style={{ ["--tw-ring-color" as string]: "var(--surface-frame)" }}
                  >
                    {acc.unreadCount > 99 ? "99+" : acc.unreadCount}
                  </span>
                )}
              </div>
            </button>
          );
        })}

        {settings.appearance.showRailAddAccount && (
          <button
            type="button"
            onClick={() => openAddAccount()}
            onContextMenu={(e) =>
              openContextMenu(
                e,
                [
                  { kind: "header", id: "hdr-add-acc", label: "Accounts" },
                  {
                    id: "add-acc-now",
                    label: "Add Email Account…",
                    icon: <Plus size={13.5} />,
                    onSelect: () => openAddAccount(),
                  },
                  {
                    id: "manage-accs",
                    label: "Manage Accounts…",
                    icon: <Settings size={13.5} />,
                    onSelect: () => openSettings("accounts"),
                  },
                ],
                { anchor: "element", placement: "right-start" }
              )
            }
            title="Add Account"
            className="press-scale mt-0.5 inline-flex h-[36px] w-[36px] items-center justify-center rounded-[9px] bg-[var(--fill-hover)] text-[var(--text-secondary)] hover:bg-[var(--fill-selected)] hover:text-[var(--text-primary)] transition-colors"
          >
            <Plus size={17} strokeWidth={1.8} />
          </button>
        )}
      </div>

      {/* Footer: Version Tag + Settings Gear */}
      <div className="mt-2 flex flex-col items-center gap-1.5">
        {settings.appearance.showRailVersion && (
          <button
            type="button"
            onClick={() =>
              stagedUpdate || updateAvailable || updateInstalling
                ? openSettings("software_update")
                : setOnboardingOpen(true)
            }
            onContextMenu={(e) =>
              openContextMenu(
                e,
                [
                  { kind: "header", id: "hdr-ver", label: `Poolb Mail v${versionLabel}` },
                  ...(stagedUpdate
                    ? [
                        {
                          id: "ver-restart-update",
                          label: `Restart to Update (v${stagedUpdate.version})`,
                          icon: <RotateCw size={13.5} />,
                          onSelect: () => void applyUpdateAndRestart(),
                        },
                      ]
                    : []),
                  {
                    id: "ver-updates",
                    label: "Software Update…",
                    icon: <RefreshCw size={13.5} />,
                    onSelect: () => openSettings("software_update"),
                  },
                  {
                    id: "ver-tour",
                    label: "Welcome Tour",
                    icon: <Sparkles size={13.5} />,
                    onSelect: () => setOnboardingOpen(true),
                  },
                  {
                    id: "ver-about",
                    label: "About Poolb Mail",
                    icon: <Settings size={13.5} />,
                    onSelect: () => openSettings("about"),
                  },
                ],
                { anchor: "element", placement: "right-start" }
              )
            }
            title={
              stagedUpdate
                ? `Update v${stagedUpdate.version} ready — click or right-click to restart`
                : updateInstalling
                  ? `Downloading update (${Math.round(updateProgress?.percent ?? 0)}%)…`
                  : updateAvailable
                    ? `Poolb Mail v${versionLabel} — Update available (click to review)`
                    : `Poolb Mail v${versionLabel} — Welcome Tour`
            }
            className="press-scale relative inline-flex items-center gap-1 rounded-[5px] px-1 py-0.5 text-[9.5px] font-medium tabular-nums text-[var(--text-tertiary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-secondary)] transition-colors"
          >
            {(stagedUpdate || updateAvailable || updateInstalling) && (
              <span
                className="animate-sync-pulse h-1.5 w-1.5 rounded-full"
                style={{
                  backgroundColor: stagedUpdate ? "var(--palette-green)" : "var(--accent)",
                }}
                aria-hidden="true"
              />
            )}
            <span>v{versionLabel}</span>
          </button>
        )}
        <button
          type="button"
          onClick={() => openSettings()}
          onContextMenu={(e) =>
            openContextMenu(
              e,
              [
                { kind: "header", id: "hdr-settings", label: "Settings" },
                {
                  id: "set-general",
                  label: "Open Settings",
                  icon: <Settings size={13.5} />,
                  shortcut: "Ctrl+,",
                  onSelect: () => openSettings(),
                },
                {
                  id: "set-updates",
                  label: "Software Update",
                  icon: <RefreshCw size={13.5} />,
                  onSelect: () => openSettings("software_update"),
                },
                {
                  id: "set-accounts",
                  label: "Accounts",
                  icon: <Users size={13.5} />,
                  onSelect: () => openSettings("accounts"),
                },
              ],
              { anchor: "element", placement: "right-start" }
            )
          }
          title="Settings (Ctrl+,)"
          className="press-scale inline-flex h-[36px] w-[36px] items-center justify-center rounded-[9px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          <Settings size={18} strokeWidth={1.75} className="transition-transform duration-300 hover:rotate-45" />
        </button>
      </div>
    </nav>
  );
};
