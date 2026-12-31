import React, { useState } from "react";
import {
  AlertTriangle,
  Archive,
  Bell,
  CheckCheck,
  ChevronRight,
  Clock,
  FileText,
  Folder as FolderIcon,
  FolderOpen,
  Inbox,
  Megaphone,
  Newspaper,
  OctagonAlert,
  Paperclip,
  Plus,
  Receipt,
  RefreshCw,
  Send,
  Settings,
  Shield,
  SquarePen,
  Star,
  Tag,
  Timer,
  Trash2,
  Users,
} from "lucide-react";
import { openContextMenu } from "./ContextMenu";
import type { MailboxRole } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { AVATAR_PALETTE, formatSyncAgo, getInitials, LABEL_COLOR_HEX } from "../lib/format";
import { ProviderBadge, SparkleIcon } from "./BrandMark";

const LABEL_ICON_MAP: Record<string, React.ComponentType<{ size?: number; strokeWidth?: number }>> = {
  clock: Clock,
  receipt: Receipt,
  megaphone: Megaphone,
  shield: Shield,
  users: Users,
  bell: Bell,
  newspaper: Newspaper,
  tag: Tag,
};

const MAILBOX_META: Record<
  MailboxRole,
  { label: string; icon: React.ComponentType<{ size?: number; strokeWidth?: number; className?: string }> }
> = {
  inbox: { label: "Inbox", icon: Inbox },
  important: { label: "Important", icon: Star },
  flagged: { label: "Starred", icon: Star },
  waiting_for_reply: { label: "Waiting for Reply", icon: Clock },
  snoozed: { label: "Snoozed", icon: Timer },
  scheduled: { label: "Scheduled", icon: Clock },
  drafts: { label: "Drafts", icon: FileText },
  sent: { label: "Sent", icon: Send },
  archive: { label: "Archive", icon: Archive },
  all: { label: "All Mail", icon: Inbox },
  junk: { label: "Junk", icon: OctagonAlert },
  trash: { label: "Trash", icon: Trash2 },
  other: { label: "Folder", icon: FolderIcon },
};

interface MailboxSidebarProps {
  width: number;
}

export const MailboxSidebar: React.FC<MailboxSidebarProps> = ({ width }) => {
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const folders = useAppStore((s) => s.folders);
  const labels = useAppStore((s) => s.labels);
  const searchFolders = useAppStore((s) => s.searchFolders);
  const drafts = useAppStore((s) => s.drafts);

  const activeAccountId = useAppStore((s) => s.activeAccountId);
  const activeMailboxRole = useAppStore((s) => s.activeMailboxRole);
  const activeFolderId = useAppStore((s) => s.activeFolderId);
  const activeLabelKey = useAppStore((s) => s.activeLabelKey);
  const rightPaneMode = useAppStore((s) => s.rightPaneMode);
  const lastSyncAt = useAppStore((s) => s.lastSyncAt);
  const syncStatus = useAppStore((s) => s.syncStatus);

  const selectMailbox = useAppStore((s) => s.selectMailbox);
  const selectFolder = useAppStore((s) => s.selectFolder);
  const selectLabel = useAppStore((s) => s.selectLabel);
  const setRightPaneMode = useAppStore((s) => s.setRightPaneMode);
  const openCompose = useAppStore((s) => s.openCompose);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const openSettings = useAppStore((s) => s.openSettings);
  const setFilters = useAppStore((s) => s.setFilters);
  const syncNow = useAppStore((s) => s.syncNow);

  const [inboxExpanded, setInboxExpanded] = useState(true);
  const [foldersExpanded, setFoldersExpanded] = useState(true);
  const [labelsExpanded, setLabelsExpanded] = useState(true);
  const [moreExpanded, setMoreExpanded] = useState(false);

  const primaryRoles: MailboxRole[] = ["drafts", "sent", "archive", "junk", "trash"];
  const extraRoles: MailboxRole[] = ["flagged", "snoozed", "scheduled", "all"];

  const customFolders = folders.filter(
    (f) => f.role === "other" && f.showInSidebar && (!activeAccountId || f.accountId === activeAccountId)
  );
  const visibleLabels = labels.filter((l) => l.showInSidebar);
  const showCtrlNBadge = width >= 215;

  return (
    <aside
      aria-label="Mailbox Navigation"
      style={{
        width,
        backgroundColor: "var(--surface-sidebar)",
      }}
      className="poolb-pane flex h-full shrink-0 flex-col select-none rounded-l-[10px]"
    >
      {/* Primary Action Row: Crisp White Compose Pill + Circular Ask AI Button */}
      <div className="flex items-center gap-2 px-3 pb-2.5 pt-3">
        <button
          type="button"
          onClick={() => openCompose()}
          onContextMenu={(e) =>
            openContextMenu(e, [
              { kind: "header", id: "hdr-compose-btn", label: "Compose" },
              {
                id: "cmp-new",
                label: "New Email",
                icon: <SquarePen size={13.5} />,
                shortcut: "Ctrl+N",
                onSelect: () => openCompose(),
              },
              {
                id: "cmp-drafts",
                label: "Open Drafts",
                icon: <FileText size={13.5} />,
                onSelect: () => selectMailbox("drafts"),
              },
            ])
          }
          className="flex h-[40px] flex-1 items-center justify-between rounded-[20px] px-3.5 text-[13.5px] font-semibold transition-all active:scale-[0.98] hover:opacity-90"
          style={{
            backgroundColor: "var(--compose-bg)",
            color: "var(--compose-ink)",
          }}
        >
          <span className="flex items-center gap-2 truncate">
            <SquarePen size={16} strokeWidth={2} />
            <span>Compose</span>
          </span>
          {showCtrlNBadge && (
            <span
              className="inline-flex h-[24px] items-center rounded-[12px] px-2 text-[11px] font-semibold tracking-tight"
              style={{
                backgroundColor: "rgba(0,0,0,0.09)",
                color: "var(--compose-ink)",
                opacity: 0.78,
              }}
            >
              Ctrl+N
            </span>
          )}
        </button>

        {settings.ai.enabled && (
          <button
            type="button"
            onClick={() => setRightPaneMode(rightPaneMode === "ai" ? "reader" : "ai")}
            onContextMenu={(e) =>
              openContextMenu(e, [
                { kind: "header", id: "hdr-ai-btn", label: "Ask AI" },
                {
                  id: "ai-toggle",
                  label: rightPaneMode === "ai" ? "Switch to Reader" : "Open Ask AI",
                  icon: <SparkleIcon size={13.5} />,
                  shortcut: "Ctrl+J",
                  onSelect: () => setRightPaneMode(rightPaneMode === "ai" ? "reader" : "ai"),
                },
                {
                  id: "ai-new-chat",
                  label: "New AI Chat",
                  icon: <Plus size={13.5} />,
                  onSelect: () => {
                    setRightPaneMode("ai");
                    useAppStore.getState().newAiSession();
                  },
                },
                {
                  id: "ai-settings",
                  label: "AI Provider Settings…",
                  icon: <Settings size={13.5} />,
                  onSelect: () => openSettings("ai_providers"),
                },
              ])
            }
            title="Ask AI (Ctrl+J)"
            className={cn(
              "inline-flex h-[40px] w-[40px] shrink-0 items-center justify-center rounded-full transition-all active:scale-95",
              rightPaneMode === "ai"
                ? "bg-[var(--fill-selected)] text-[var(--text-primary)] ring-1 ring-[var(--border-strong)]"
                : "bg-[var(--fill-pill)] text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]"
            )}
          >
            <SparkleIcon size={16} />
          </button>
        )}
      </div>

      {/* Scrollable Navigation Tree */}
      <div className="flex-1 overflow-y-auto px-2 pb-2 space-y-3">
        {/* Standard Mailboxes */}
        <div className="space-y-0.5">
          {/* Collapsible Inbox Row */}
          <div className="flex items-center">
            <button
              type="button"
              onClick={() => selectMailbox("inbox", null)}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: "hdr-inbox", label: "Inbox" },
                  {
                    id: "inb-mark-read",
                    label: "Mark All as Read",
                    icon: <CheckCheck size={13.5} />,
                    onSelect: () => void useAppStore.getState().markAllAsRead(),
                  },
                  {
                    id: "inb-sync",
                    label: "Sync All Accounts",
                    icon: <RefreshCw size={13.5} />,
                    onSelect: () => void useAppStore.getState().syncNow(),
                  },
                  { kind: "separator", id: "sep-inb" },
                  {
                    id: "inb-compose",
                    label: "New Email",
                    icon: <SquarePen size={13.5} />,
                    shortcut: "Ctrl+N",
                    onSelect: () => openCompose(),
                  },
                ])
              }
              className={cn(
                "flex h-[32px] flex-1 items-center justify-between rounded-[9px] px-2.5 text-[13px] font-medium transition-colors",
                activeMailboxRole === "inbox" && activeAccountId === null && !activeFolderId && !activeLabelKey
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "text-[var(--text-primary)]/90 hover:bg-[var(--fill-hover)]"
              )}
            >
              <span className="flex items-center gap-2.5 truncate">
                <Inbox size={15} strokeWidth={1.75} className="text-[var(--text-secondary)]" />
                <span>Inbox</span>
              </span>
              <span
                onClick={(e) => {
                  e.stopPropagation();
                  setInboxExpanded((v) => !v);
                }}
                className="inline-flex h-5 w-5 items-center justify-center rounded text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
              >
                <ChevronRight
                  size={13}
                  className="chevron-rotate"
                  data-open={inboxExpanded}
                />
              </span>
            </button>
          </div>

          {/* Per-Account Sub-Rows under Inbox */}
          {inboxExpanded && (
            <div className="space-y-0.5 pl-1.5">
              {accounts.map((acc) => {
                const selected =
                  activeMailboxRole === "inbox" && activeAccountId === acc.id && !activeFolderId && !activeLabelKey;
                const color = AVATAR_PALETTE[acc.colorIndex % AVATAR_PALETTE.length];
                return (
                  <button
                    key={acc.id}
                    type="button"
                    onClick={() => selectMailbox("inbox", acc.id)}
                    onContextMenu={(e) =>
                      openContextMenu(e, [
                        { kind: "header", id: "hdr-acc", label: acc.email },
                        {
                          id: "acc-mark-read",
                          label: "Mark Account as Read",
                          icon: <CheckCheck size={13.5} />,
                          onSelect: () =>
                            void useAppStore.getState().markAllAsRead({ accountId: acc.id }),
                        },
                        {
                          id: "acc-sync",
                          label: "Sync Account Now",
                          icon: <RefreshCw size={13.5} />,
                          onSelect: () => void useAppStore.getState().syncNow(acc.id),
                        },
                        {
                          id: "acc-compose",
                          label: "Compose from Account",
                          icon: <SquarePen size={13.5} />,
                          onSelect: () => openCompose({ accountId: acc.id }),
                        },
                        { kind: "separator", id: "sep-acc" },
                        {
                          id: "acc-settings",
                          label: "Account Settings",
                          icon: <Settings size={13.5} />,
                          onSelect: () => useAppStore.getState().openSettings("accounts"),
                        },
                      ])
                    }
                    className={cn(
                      "flex h-[32px] w-full items-center justify-between rounded-[9px] px-2 text-[12.5px] font-medium transition-colors",
                      selected
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    <span className="flex items-center gap-2 min-w-0">
                      <span className="relative inline-flex shrink-0 items-center justify-center">
                        <span
                          className="inline-flex h-[20px] w-[20px] items-center justify-center rounded-[5.5px] text-[9px] font-bold leading-none text-[#0A0A0A]"
                          style={{ backgroundColor: color }}
                        >
                          {getInitials(acc.displayName || acc.email)}
                        </span>
                        <span
                          className="absolute -bottom-[2px] -right-[2px] inline-flex items-center justify-center rounded-[3px] p-[1px] leading-none"
                          style={{ backgroundColor: "var(--surface-sidebar)" }}
                        >
                          <ProviderBadge provider={acc.provider} size={10} />
                        </span>
                      </span>
                      <span className="truncate">{acc.email}</span>
                    </span>
                    <span className="ml-1.5 flex items-center gap-1 shrink-0">
                      {(acc.syncState.status === "auth_error" ||
                        acc.syncState.status === "error" ||
                        acc.syncState.status === "offline") && (
                        <span
                          title={
                            acc.syncState.lastError ??
                            `Sync issue (${acc.syncState.status}) — right-click to sync or reconnect`
                          }
                          className="text-[var(--palette-orange)]"
                        >
                          <AlertTriangle size={12} />
                        </span>
                      )}
                      {acc.unreadCount > 0 && (
                        <span className="text-[11px] font-semibold tabular-nums text-[var(--text-secondary)]">
                          {acc.unreadCount}
                        </span>
                      )}
                    </span>
                  </button>
                );
              })}

              <button
                type="button"
                onClick={() => openAddAccount()}
                className="flex h-[30px] w-full items-center gap-2 rounded-[9px] px-2.5 text-[12.5px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
              >
                <Plus size={14} strokeWidth={1.8} />
                <span>Add Account</span>
              </button>
            </div>
          )}

          {/* Drafts, Sent, Archive, Junk, Trash */}
          {primaryRoles.map((role) => {
            const meta = MAILBOX_META[role];
            const Icon = meta.icon;
            const selected = activeMailboxRole === role && !activeFolderId && !activeLabelKey;
            const count =
              role === "drafts"
                ? drafts.length
                : folders
                    .filter((f) => f.role === role)
                    .reduce((sum, f) => sum + f.unreadCount, 0);
            return (
              <button
                key={role}
                type="button"
                onClick={() => selectMailbox(role)}
                onContextMenu={(e) =>
                  openContextMenu(
                    e,
                    role === "drafts"
                      ? [
                          { kind: "header", id: "hdr-mb-drafts", label: "Drafts" },
                          {
                            id: "mb-drafts-open",
                            label: "Open Drafts",
                            icon: <FileText size={13.5} />,
                            onSelect: () => selectMailbox("drafts"),
                          },
                          {
                            id: "mb-drafts-new",
                            label: "New Draft",
                            icon: <SquarePen size={13.5} />,
                            onSelect: () => openCompose(),
                          },
                        ]
                      : [
                          { kind: "header", id: `hdr-mb-${role}`, label: meta.label },
                          {
                            id: `mb-open-${role}`,
                            label: `Open ${meta.label}`,
                            icon: <Icon size={13.5} />,
                            onSelect: () => selectMailbox(role),
                          },
                          {
                            id: `mb-read-${role}`,
                            label: "Mark All as Read",
                            icon: <CheckCheck size={13.5} />,
                            onSelect: () => void useAppStore.getState().markAllAsRead(),
                          },
                        ]
                  )
                }
                className={cn(
                  "flex h-[32px] w-full items-center justify-between rounded-[9px] px-2.5 text-[13px] font-medium transition-colors",
                  selected
                    ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                    : "text-[var(--text-primary)]/90 hover:bg-[var(--fill-hover)]"
                )}
              >
                <span className="flex items-center gap-2.5">
                  <Icon size={15} strokeWidth={1.75} className="text-[var(--text-secondary)]" />
                  <span>{meta.label}</span>
                </span>
                {count > 0 && (
                  <span className="text-[11px] font-semibold tabular-nums text-[var(--text-secondary)]">
                    {count}
                  </span>
                )}
              </button>
            );
          })}

          {/* Collapsible More Mailboxes */}
          <button
            type="button"
            onClick={() => setMoreExpanded((v) => !v)}
            className="flex h-[28px] w-full items-center gap-2 rounded-[9px] px-2.5 text-[12px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            <ChevronRight size={12} className="chevron-rotate" data-open={moreExpanded} />
            <span>{moreExpanded ? "Less" : "More"}</span>
          </button>

          {moreExpanded && (
            <div className="space-y-0.5 pl-1">
              {extraRoles.map((role) => {
                const meta = MAILBOX_META[role];
                const Icon = meta.icon;
                const selected = activeMailboxRole === role && !activeFolderId && !activeLabelKey;
                return (
                  <button
                    key={role}
                    type="button"
                    onClick={() => selectMailbox(role)}
                    className={cn(
                      "flex h-[30px] w-full items-center gap-2.5 rounded-[9px] px-2.5 text-[12.5px] font-medium transition-colors",
                      selected
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    <Icon size={14} strokeWidth={1.75} />
                    <span>{meta.label}</span>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Collapsible Folders Section */}
        {settings.foldersPrefs.showInSidebar && (
          <div>
            <div className="group flex items-center justify-between px-2.5 py-1">
              <button
                type="button"
                onClick={() => setFoldersExpanded((v) => !v)}
                className="flex items-center gap-1 text-[11.5px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                <span>Folders</span>
                <ChevronRight
                  size={12}
                  className="chevron-rotate"
                  data-open={foldersExpanded}
                />
              </button>
              <button
                type="button"
                onClick={() => openSettings("folders")}
                title="Manage Folders"
                className="opacity-0 group-hover:opacity-100 rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-opacity"
              >
                <Plus size={13} />
              </button>
            </div>

            {foldersExpanded && (
              <div className="mt-0.5 space-y-0.5">
                {customFolders.map((folder) => {
                  const selected = activeFolderId === folder.id;
                  return (
                    <button
                      key={folder.id}
                      type="button"
                      onClick={() => selectFolder(folder.id)}
                      onContextMenu={(e) =>
                        openContextMenu(e, [
                          { kind: "header", id: "hdr-fld", label: folder.name },
                          {
                            id: "fld-open",
                            label: "Open Folder",
                            icon: <FolderOpen size={13.5} />,
                            onSelect: () => selectFolder(folder.id),
                          },
                          {
                            id: "fld-mark-read",
                            label: "Mark Folder as Read",
                            icon: <CheckCheck size={13.5} />,
                            onSelect: () =>
                              void useAppStore
                                .getState()
                                .markAllAsRead({ accountId: folder.accountId, folderId: folder.id }),
                          },
                        ])
                      }
                      className={cn(
                        "flex h-[31px] w-full items-center justify-between rounded-[9px] px-2.5 text-[12.5px] font-medium transition-colors",
                        selected
                          ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                          : "text-[var(--text-primary)]/85 hover:bg-[var(--fill-hover)]"
                      )}
                    >
                      <span className="flex items-center gap-2.5 truncate">
                        {selected ? (
                          <FolderOpen size={14} className="text-[var(--text-secondary)] shrink-0" />
                        ) : (
                          <FolderIcon size={14} className="text-[var(--text-secondary)] shrink-0" />
                        )}
                        <span className="truncate">{folder.name}</span>
                      </span>
                      {folder.unreadCount > 0 && (
                        <span className="text-[11px] font-semibold tabular-nums text-[var(--text-secondary)]">
                          {folder.unreadCount}
                        </span>
                      )}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* Collapsible Labels Section (All 7 Default Colored Labels + Manage/Add) */}
        {settings.labelsPrefs.showInSidebar && (
          <div>
            <div className="group flex items-center justify-between px-2.5 py-1">
              <button
                type="button"
                onClick={() => setLabelsExpanded((v) => !v)}
                className="flex items-center gap-1 text-[11.5px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                <span>Labels</span>
                <ChevronRight
                  size={12}
                  className="chevron-rotate"
                  data-open={labelsExpanded}
                />
              </button>
              <div className="flex items-center gap-0.5 opacity-60 group-hover:opacity-100 transition-opacity">
                <button
                  type="button"
                  onClick={() => openSettings("labels")}
                  title="Manage Labels"
                  className="rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                >
                  <Settings size={12} />
                </button>
                <button
                  type="button"
                  onClick={() => openSettings("labels")}
                  title="New Label"
                  className="rounded p-0.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                >
                  <Plus size={13} />
                </button>
              </div>
            </div>

            {labelsExpanded && (
              <div className="mt-0.5 space-y-0.5">
                {visibleLabels.map((label) => {
                  const Icon = LABEL_ICON_MAP[label.icon] ?? Tag;
                  const hex = LABEL_COLOR_HEX[label.color] ?? "#2973EB";
                  const selected = activeLabelKey === label.key;
                  return (
                    <button
                      key={label.key}
                      type="button"
                      onClick={() => selectLabel(label.key)}
                      onContextMenu={(e) =>
                        openContextMenu(e, [
                          { kind: "header", id: "hdr-lbl", label: label.name },
                          {
                            id: "lbl-filter",
                            label: `View "${label.name}"`,
                            icon: <Tag size={13.5} />,
                            onSelect: () => selectLabel(label.key),
                          },
                          {
                            id: "lbl-manage",
                            label: "Manage Labels",
                            icon: <Settings size={13.5} />,
                            onSelect: () => openSettings("labels"),
                          },
                        ])
                      }
                      className={cn(
                        "flex h-[31px] w-full items-center gap-2.5 rounded-[9px] px-2.5 text-[12.5px] font-medium transition-colors",
                        selected
                          ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                          : "text-[var(--text-primary)]/90 hover:bg-[var(--fill-hover)]"
                      )}
                    >
                      <span style={{ color: hex }} className="inline-flex shrink-0">
                        <Icon size={15} strokeWidth={1.85} />
                      </span>
                      <span className="truncate">{label.name}</span>
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        )}

        {/* Saved Search Folders */}
        {searchFolders.length > 0 && (
          <div>
            <div className="px-2.5 py-1 text-[11.5px] font-semibold text-[var(--text-secondary)]">
              Smart Folders
            </div>
            <div className="space-y-0.5">
              {searchFolders.map((sf) => (
                <button
                  key={sf.id}
                  type="button"
                  onClick={() => {
                    selectMailbox("all", null);
                    setFilters({
                      unreadOnly: sf.criteria.unreadOnly,
                      starredOnly: sf.criteria.starredOnly,
                      withAttachments: sf.criteria.withAttachments,
                      searchQuery: sf.criteria.text,
                    });
                  }}
                  className="flex h-[30px] w-full items-center gap-2.5 rounded-[9px] px-2.5 text-[12.5px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
                >
                  <Paperclip size={13} />
                  <span className="truncate">{sf.name}</span>
                </button>
              ))}
            </div>
          </div>
        )}
      </div>

      {/* Inline Account Sign-Out / Re-Auth Banner (1-click Retry opens AccountSheet pre-filled) */}
      {(() => {
        const brokenAccount = accounts.find(
          (a) => a.syncState.status === "auth_error" || a.syncState.status === "error"
        );
        if (!brokenAccount) return null;
        const providerLabel =
          brokenAccount.provider === "outlook"
            ? "Microsoft"
            : brokenAccount.provider === "gmail"
              ? "Google"
              : brokenAccount.provider === "i_cloud"
                ? "iCloud"
                : brokenAccount.provider === "resend"
                  ? "Resend"
                  : brokenAccount.accountName || brokenAccount.email;
        const detail =
          brokenAccount.syncState.lastError ||
          `${providerLabel} signed this account out — sign in again to resume sync.`;
        return (
          <div className="mx-2 mb-1.5 flex items-center gap-2 rounded-[9px] border border-[var(--palette-orange)]/25 bg-[var(--palette-orange)]/10 px-2.5 py-2 text-[11.5px]">
            <AlertTriangle size={14} className="shrink-0 text-[var(--palette-orange)]" />
            <span className="min-w-0 flex-1 line-clamp-2 text-[var(--text-secondary)]" title={detail}>
              {detail}
            </span>
            <button
              type="button"
              onClick={() =>
                openAddAccount({
                  provider: brokenAccount.provider,
                  email: brokenAccount.email,
                  displayName: brokenAccount.displayName,
                  reauth: true,
                })
              }
              className="shrink-0 font-semibold text-[var(--accent)] hover:underline"
            >
              Retry
            </button>
          </div>
        );
      })()}

      {/* Bottom Sync Status Bar */}
      <button
        type="button"
        onClick={() => void syncNow()}
        className="flex h-[32px] shrink-0 items-center justify-between border-t border-[var(--border-separator)] px-3.5 text-[11.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
      >
        <span className="truncate">
          {syncStatus === "syncing" ? "Syncing mail…" : formatSyncAgo(lastSyncAt)}
        </span>
      </button>
    </aside>
  );
};
