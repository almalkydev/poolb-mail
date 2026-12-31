import React, { useMemo, useRef, useState } from "react";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  Archive,
  Bell,
  Check,
  CheckCheck,
  Clock,
  Inbox,
  ListFilter,
  Mail,
  MailOpen,
  Megaphone,
  OctagonAlert,
  Paperclip,
  Search,
  SquarePen,
  Star,
  Trash2,
  User,
  Users,
  X,
} from "lucide-react";
import { openContextMenu } from "./ContextMenu";
import type { InboxTabKind, MailBatchActionKind, SwipeAction, Thread } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import {
  AVATAR_PALETTE,
  formatDateBucket,
  formatRelativeTime,
  getInitials,
  getThreadEffectiveLabelKeys,
  hashColor,
  LABEL_COLOR_HEX,
} from "../lib/format";

type VirtualRowItem =
  | { kind: "header"; id: string; label: string }
  | { kind: "thread"; id: string; thread: Thread };

const INBOX_TABS: Array<{
  kind: InboxTabKind;
  label: string;
  color: string;
  icon: React.ComponentType<{ size?: number; strokeWidth?: number; className?: string }>;
}> = [
  { kind: "primary", label: "Primary", color: "#0A84FF", icon: User },
  { kind: "updates", label: "Updates", color: "#BF5AF2", icon: Bell },
  { kind: "promotions", label: "Promotions", color: "#FF375F", icon: Megaphone },
  { kind: "social", label: "Social", color: "#30D158", icon: Users },
];

const SWIPE_META: Record<
  SwipeAction,
  { label: string; color: string; action: MailBatchActionKind | null; icon: React.ComponentType<{ size?: number }> }
> = {
  none: { label: "", color: "#555", action: null, icon: Archive },
  archive: { label: "Archive", color: "#30D158", action: "archive", icon: Archive },
  delete: { label: "Delete", color: "#FF453A", action: "trash", icon: Trash2 },
  toggle_read: { label: "Read", color: "#0A84FF", action: "mark_read", icon: MailOpen },
  star: { label: "Star", color: "#FFD60A", action: "star", icon: Star },
  snooze: { label: "Snooze", color: "#FF9F0A", action: "snooze", icon: Clock },
  move: { label: "Move", color: "#5E5CE6", action: "archive", icon: Archive },
  junk: { label: "Junk", color: "#FF453A", action: "mark_junk", icon: Trash2 },
  reply: { label: "Reply", color: "#40CBE0", action: null, icon: Mail },
};

interface MessageListProps {
  width?: number;
  wideMode?: boolean;
}

export const MessageList: React.FC<MessageListProps> = ({ width, wideMode = false }) => {
  const settings = useAppStore((s) => s.settings);
  const threads = useAppStore((s) => s.threads);
  const threadsNextCursor = useAppStore((s) => s.threadsNextCursor);
  const loadingMoreThreads = useAppStore((s) => s.loadingMoreThreads);
  const loadMoreThreads = useAppStore((s) => s.loadMoreThreads);
  const drafts = useAppStore((s) => s.drafts);
  const loadingThreads = useAppStore((s) => s.loadingThreads);
  const accounts = useAppStore((s) => s.accounts);
  const workspaces = useAppStore((s) => s.workspaces);
  const folders = useAppStore((s) => s.folders);
  const labels = useAppStore((s) => s.labels);

  const activeWorkspaceId = useAppStore((s) => s.activeWorkspaceId);
  const activeAccountId = useAppStore((s) => s.activeAccountId);
  const activeMailboxRole = useAppStore((s) => s.activeMailboxRole);
  const activeFolderId = useAppStore((s) => s.activeFolderId);
  const activeLabelKey = useAppStore((s) => s.activeLabelKey);
  const inboxTab = useAppStore((s) => s.inboxTab);
  const inboxTabUnreadCounts = useAppStore((s) => s.inboxTabUnreadCounts);
  const filters = useAppStore((s) => s.filters);
  const activeThreadId = useAppStore((s) => s.activeThreadId);
  const selectedThreadIds = useAppStore((s) => s.selectedThreadIds);

  const setInboxTab = useAppStore((s) => s.setInboxTab);
  const setFilters = useAppStore((s) => s.setFilters);
  const toggleThreadSelection = useAppStore((s) => s.toggleThreadSelection);
  const runBatchAction = useAppStore((s) => s.runBatchAction);
  const markAllAsRead = useAppStore((s) => s.markAllAsRead);
  const openCompose = useAppStore((s) => s.openCompose);
  const deleteDraft = useAppStore((s) => s.deleteDraft);
  const pushToast = useAppStore((s) => s.pushToast);
  const alerts = useAppStore((s) => s.alerts);

  const scrollRef = useRef<HTMLDivElement>(null);
  const [swipedId, setSwipedId] = useState<string | null>(null);
  const [swipeOffset, setSwipeOffset] = useState<number>(0);
  const settleTimerRef = useRef<number | null>(null);

  const isDraftsView =
    activeMailboxRole === "drafts" && !activeFolderId && !activeLabelKey;

  const visibleDrafts = useMemo(() => {
    if (!isDraftsView) return [];
    const ws = activeWorkspaceId
      ? workspaces.find((w) => w.id === activeWorkspaceId)
      : null;
    const q = filters.searchQuery.trim().toLowerCase();
    return drafts
      .filter((d) => {
        if (activeAccountId && d.accountId !== activeAccountId) return false;
        if (ws && ws.accountIds.length > 0 && !ws.accountIds.includes(d.accountId)) {
          return false;
        }
        if (q) {
          const hay = [
            d.subject,
            d.plainBody,
            ...d.to.map((r) => `${r.name ?? ""} ${r.email}`),
            ...d.cc.map((r) => `${r.name ?? ""} ${r.email}`),
          ]
            .join(" ")
            .toLowerCase();
          if (!hay.includes(q)) return false;
        }
        return true;
      })
      .sort((a, b) => b.updatedAt - a.updatedAt);
  }, [isDraftsView, drafts, activeAccountId, activeWorkspaceId, workspaces, filters.searchQuery]);

  const showInboxTabs =
    settings.appearance.inboxTabsEnabled &&
    activeMailboxRole === "inbox" &&
    !activeFolderId &&
    !activeLabelKey;

  const heading = useMemo(() => {
    if (activeLabelKey) {
      return labels.find((l) => l.key === activeLabelKey)?.name ?? "Label";
    }
    if (activeFolderId) {
      return folders.find((f) => f.id === activeFolderId)?.name ?? "Folder";
    }
    const map: Record<string, string> = {
      inbox: "Inbox",
      drafts: "Drafts",
      sent: "Sent",
      archive: "Archive",
      junk: "Junk",
      trash: "Trash",
      flagged: "Starred",
      snoozed: "Snoozed",
      scheduled: "Scheduled",
      important: "Important",
      waiting_for_reply: "Waiting for Reply",
      all: "All Mail",
    };
    return map[activeMailboxRole] ?? "Inbox";
  }, [activeFolderId, activeLabelKey, activeMailboxRole, folders, labels]);

  // Build flat virtualized list with sticky date buckets
  const rows = useMemo<VirtualRowItem[]>(() => {
    const out: VirtualRowItem[] = [];
    let lastBucket = "";
    const now = Date.now();
    for (const thread of threads) {
      const bucket = formatDateBucket(thread.lastMessageAt, now);
      if (bucket !== lastBucket) {
        out.push({ kind: "header", id: `hdr_${bucket}`, label: bucket });
        lastBucket = bucket;
      }
      out.push({ kind: "thread", id: thread.id, thread });
    }
    return out;
  }, [threads]);

  const density = settings.appearance.density;
  const baseRowHeight = wideMode
    ? density === "compact"
      ? 40
      : density === "roomy"
        ? 52
        : 44
    : density === "compact"
      ? 72
      : density === "roomy"
        ? 108
        : 92;

  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => scrollRef.current,
    estimateSize: (idx) => {
      const item = rows[idx];
      if (!item || item.kind === "header") return 26;
      const hasLabels =
        !wideMode &&
        density !== "compact" &&
        settings.labelsPrefs.showInMessageList &&
        getThreadEffectiveLabelKeys(item.thread).length > 0;
      return baseRowHeight + (hasLabels ? 24 : 0);
    },
    overscan: 8,
  });

  const unreadCount = threads.filter((t) => !t.isRead).length;
  const totalUnreadAll =
    accounts.reduce((sum, a) => sum + a.unreadCount, 0) +
    alerts.filter((a) => !a.read).length;
  const hasAnyUnread = unreadCount > 0 || totalUnreadAll > 0;
  const accountsById = useMemo(
    () => Object.fromEntries(accounts.map((a) => [a.id, a])),
    [accounts]
  );
  const labelsByKey = useMemo(
    () => Object.fromEntries(labels.map((l) => [l.key, l])),
    [labels]
  );

  const handleHorizontalWheel = (thread: Thread, e: React.WheelEvent<HTMLDivElement>) => {
    if (Math.abs(e.deltaX) < Math.abs(e.deltaY) || Math.abs(e.deltaX) < 4) return;
    e.preventDefault();
    const rowWidth = e.currentTarget.clientWidth || 320;
    const nextOffset = Math.max(
      -rowWidth * 0.65,
      Math.min(rowWidth * 0.65, (swipedId === thread.id ? swipeOffset : 0) - e.deltaX)
    );
    setSwipedId(thread.id);
    setSwipeOffset(nextOffset);

    if (settleTimerRef.current) window.clearTimeout(settleTimerRef.current);
    settleTimerRef.current = window.setTimeout(() => {
      if (Math.abs(nextOffset) > rowWidth * 0.5) {
        // Full-swipe threshold (>50%): trigger outer swipe action
        const swAction =
          nextOffset < 0
            ? settings.swipeAndHover.swipeLeftFull
            : settings.swipeAndHover.swipeRightFull;
        const meta = SWIPE_META[swAction];
        if (meta.action) {
          const act: MailBatchActionKind =
            swAction === "toggle_read" ? (thread.isRead ? "mark_unread" : "mark_read") : meta.action;
          void runBatchAction(act, [thread.id]);
        }
        setSwipedId(null);
        setSwipeOffset(0);
      } else if (Math.abs(nextOffset) > 64) {
        // Snap open to reveal 2x 72px cards (144px)
        setSwipeOffset(nextOffset < 0 ? -144 : 144);
      } else {
        setSwipedId(null);
        setSwipeOffset(0);
      }
    }, 180);
  };

  const executeHoverOrSwipe = (thread: Thread, action: SwipeAction, e?: React.MouseEvent) => {
    e?.stopPropagation();
    const meta = SWIPE_META[action];
    if (!meta.action) return;
    const batchAct: MailBatchActionKind =
      action === "toggle_read" ? (thread.isRead ? "mark_unread" : "mark_read") : meta.action;
    void runBatchAction(batchAct, [thread.id]);
    setSwipedId(null);
    setSwipeOffset(0);
  };

  return (
    <section
      aria-label="Message List"
      style={{
        width: wideMode ? undefined : width,
        backgroundColor: "var(--surface-list)",
      }}
      className={cn(
        "poolb-pane flex h-full flex-col overflow-hidden rounded-[10px] border border-[var(--border-edge)]",
        wideMode ? "flex-1 min-w-0" : "shrink-0"
      )}
    >
      {/* Header (64px): Folder Title + Count + Filter Pill Capsule */}
      <div className="flex h-[62px] shrink-0 items-center justify-between px-3.5 pt-2 pb-1">
        <div className="min-w-0">
          <h1 className="font-display text-[17px] font-bold leading-tight text-[var(--text-primary)] truncate">
            {heading}
          </h1>
          <p className="text-[11.5px] text-[var(--text-secondary)] tabular-nums">
            {isDraftsView
              ? (() => {
                  const total = visibleDrafts.length + threads.length;
                  return total === 0 ? "0 drafts" : `${total} ${total === 1 ? "draft" : "drafts"}`;
                })()
              : threads.length === 0
                ? "0 messages"
                : `${threads.length} ${threads.length === 1 ? "message" : "messages"}${unreadCount > 0 ? ` · ${unreadCount} unread` : ""}`}
          </p>
        </div>

        {/* Floating Filter Pill Group + Mark All Read button */}
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            data-testid="mark-all-read-button"
            onClick={() => void markAllAsRead()}
            disabled={!hasAnyUnread}
            title={
              hasAnyUnread
                ? "Mark all as read & clear notifications"
                : "All caught up — no unread notifications"
            }
            aria-label="Mark all as read"
            className={cn(
              "press-scale inline-flex h-[32px] w-[32px] items-center justify-center rounded-full transition-colors",
              hasAnyUnread
                ? "bg-[var(--fill-pill)] text-[var(--accent)] hover:bg-[var(--accent)] hover:text-white"
                : "bg-[var(--fill-pill)] text-[var(--text-tertiary)] opacity-50 cursor-default"
            )}
          >
            <CheckCheck size={15} strokeWidth={1.9} />
          </button>

          <div className="flex items-center gap-0.5 rounded-full bg-[var(--fill-pill)] p-[2px]">
            <button
              type="button"
              onClick={() => setFilters({ unreadOnly: !filters.unreadOnly })}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: "hdr-flt", label: "Inbox Filters" },
                  {
                    id: "flt-unread",
                    label: filters.unreadOnly ? "Show All Messages" : "Only Unread Messages",
                    icon: <ListFilter size={13.5} />,
                    onSelect: () => setFilters({ unreadOnly: !filters.unreadOnly }),
                  },
                  {
                    id: "flt-clear",
                    label: "Clear All Filters",
                    icon: <X size={13.5} />,
                    disabled: !filters.unreadOnly && !filters.withAttachments && !filters.starredOnly && !filters.searchQuery,
                    onSelect: () =>
                      setFilters({
                        unreadOnly: false,
                        withAttachments: false,
                        starredOnly: false,
                        searchQuery: "",
                      }),
                  },
                ])
              }
              title="Filter Unread"
              className={cn(
                "inline-flex h-[30px] w-[30px] items-center justify-center rounded-full transition-colors",
                filters.unreadOnly
                  ? "bg-[var(--accent)] text-white"
                  : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              )}
            >
              <ListFilter size={14} strokeWidth={1.8} />
            </button>
            <button
              type="button"
              onClick={() => setFilters({ withAttachments: !filters.withAttachments })}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: "hdr-att", label: "Attachments Filter" },
                  {
                    id: "flt-att",
                    label: filters.withAttachments ? "Show Messages Without Attachments" : "Only With Attachments",
                    icon: <Paperclip size={13.5} />,
                    onSelect: () => setFilters({ withAttachments: !filters.withAttachments }),
                  },
                ])
              }
              title="Filter Has Attachments"
              className={cn(
                "inline-flex h-[30px] w-[30px] items-center justify-center rounded-full transition-colors",
                filters.withAttachments
                  ? "bg-[var(--accent)] text-white"
                  : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              )}
            >
              <Paperclip size={14} strokeWidth={1.8} />
            </button>
            <button
              type="button"
              onClick={() => setFilters({ starredOnly: !filters.starredOnly })}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: "hdr-star", label: "Starred Filter" },
                  {
                    id: "flt-star",
                    label: filters.starredOnly ? "Show Unstarred Too" : "Only Starred Messages",
                    icon: <Star size={13.5} />,
                    onSelect: () => setFilters({ starredOnly: !filters.starredOnly }),
                  },
                ])
              }
              title="Filter Starred"
              className={cn(
                "inline-flex h-[30px] w-[30px] items-center justify-center rounded-full transition-colors",
                filters.starredOnly
                  ? "bg-[var(--palette-yellow)] text-[#0A0A0A]"
                  : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              )}
            >
              <Star size={14} strokeWidth={1.8} />
            </button>
          </div>
        </div>
      </div>

      {/* Inbox Category Pill Tabs (overflow-visible + pt-2 ensures unread ping badges are never clipped) */}
      {showInboxTabs && (
        <div className="flex shrink-0 items-center gap-1.5 px-3 pt-2 pb-2 overflow-visible">
          {settings.appearance.inboxTabsShowAllTab && (
            <button
              type="button"
              onClick={() => setInboxTab("all")}
              onContextMenu={(e) =>
                openContextMenu(e, [
                  { kind: "header", id: "hdr-tab-all", label: "All Mail Tab" },
                  {
                    id: "tab-all-open",
                    label: "View All Categories",
                    icon: <Inbox size={13.5} />,
                    onSelect: () => setInboxTab("all"),
                  },
                  {
                    id: "tab-all-mark-read",
                    label: "Mark All as Read",
                    icon: <CheckCheck size={13.5} />,
                    onSelect: () => void markAllAsRead(),
                  },
                ])
              }
              className={cn(
                "inline-flex h-[30px] items-center justify-center gap-1 rounded-[15px] px-2.5 text-[12px] font-semibold transition-all shrink-0",
                inboxTab === "all"
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)]"
              )}
            >
              All
            </button>
          )}
          {INBOX_TABS.map((tab) => {
            const Icon = tab.icon;
            const active = inboxTab === tab.kind;
            const tabUnread =
              tab.kind === "primary" ||
              tab.kind === "updates" ||
              tab.kind === "promotions" ||
              tab.kind === "social"
                ? inboxTabUnreadCounts[tab.kind]
                : 0;
            return (
              <button
                key={tab.kind}
                type="button"
                onClick={() => setInboxTab(tab.kind)}
                onContextMenu={(e) =>
                  openContextMenu(e, [
                    { kind: "header", id: `hdr-tab-${tab.kind}`, label: `${tab.label} Tab` },
                    {
                      id: `tab-open-${tab.kind}`,
                      label: `Open ${tab.label}`,
                      icon: <Icon size={13.5} />,
                      onSelect: () => setInboxTab(tab.kind),
                    },
                    {
                      id: `tab-unread-${tab.kind}`,
                      label: `Show Unread in ${tab.label}`,
                      icon: <ListFilter size={13.5} />,
                      onSelect: () => {
                        setInboxTab(tab.kind);
                        setFilters({ unreadOnly: true });
                      },
                    },
                    { kind: "separator", id: `sep-tab-${tab.kind}` },
                    {
                      id: `tab-cfg-${tab.kind}`,
                      label: "Customize Inbox Tabs…",
                      icon: <Inbox size={13.5} />,
                      onSelect: () => useAppStore.getState().openSettings("inbox_tabs"),
                    },
                  ])
                }
                title={tabUnread > 0 ? `${tab.label} · ${tabUnread} unread` : tab.label}
                aria-label={tabUnread > 0 ? `${tab.label} (${tabUnread} unread)` : tab.label}
                style={
                  active && tab.kind !== "primary"
                    ? { backgroundColor: tab.color, color: "#FFFFFF" }
                    : undefined
                }
                className={cn(
                  "relative inline-flex h-[30px] items-center justify-center gap-1.5 rounded-[15px] text-[12.5px] font-semibold transition-all duration-200",
                  active
                    ? tab.kind === "primary"
                      ? "inbox-tab-primary-active flex-1 min-w-0 px-3"
                      : "flex-1 min-w-0 px-3"
                    : cn(
                        "shrink-0 bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]",
                        settings.appearance.inboxTabsShowAllTab ? "w-[34px]" : "w-[36px]"
                      )
                )}
              >
                <Icon size={14} strokeWidth={1.9} className="shrink-0" />
                {active && <span className="truncate">{tab.label}</span>}
                {tabUnread > 0 && active && (
                  <span className="inline-flex h-[17px] min-w-[17px] shrink-0 items-center justify-center rounded-full bg-black/25 px-1 text-[10px] font-bold leading-none tabular-nums text-white">
                    {tabUnread > 99 ? "99+" : tabUnread}
                  </span>
                )}
                {tabUnread > 0 && !active && (
                  <span
                    className="pointer-events-none absolute -right-1 -top-1.5 z-10 inline-flex h-[16px] min-w-[16px] items-center justify-center rounded-full bg-[#FF453A] px-1 text-[10px] font-bold leading-none text-white tabular-nums ring-2"
                    style={{
                      boxShadow: "0 1px 4px rgba(255,69,58,0.45)",
                      ["--tw-ring-color" as string]: "var(--surface-list)",
                    }}
                  >
                    {tabUnread > 99 ? "99+" : tabUnread}
                  </span>
                )}
              </button>
            );
          })}
        </div>
      )}

      {/* Search Input Capsule */}
      <div className="px-3 pb-2.5 shrink-0">
        <div className="relative flex h-[32px] items-center rounded-[16px] bg-[var(--fill-pill)] px-3 focus-within:ring-1 focus-within:ring-[var(--accent)]/60">
          <Search size={13.5} className="mr-2 shrink-0 text-[var(--text-tertiary)]" />
          <input
            type="text"
            value={filters.searchQuery}
            onChange={(e) => setFilters({ searchQuery: e.target.value })}
            placeholder={`Search ${heading}`}
            className="w-full bg-transparent text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
          />
          {filters.searchQuery && (
            <button
              type="button"
              onClick={() => setFilters({ searchQuery: "" })}
              className="ml-1 rounded-full p-0.5 text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <X size={12} />
            </button>
          )}
        </div>
      </div>

      {/* Local Saved Drafts Section (shown when viewing Drafts mailbox) */}
      {isDraftsView && visibleDrafts.length > 0 && (
        <div
          className={cn(
            "px-2 pb-2 space-y-1",
            threads.length === 0 ? "flex-1 overflow-y-auto" : "shrink-0 max-h-[55%] overflow-y-auto border-b border-[var(--border-separator)] mb-1"
          )}
        >
          {visibleDrafts.map((draft) => {
            const acc = accountsById[draft.accountId];
            const accColor = acc ? AVATAR_PALETTE[acc.colorIndex % AVATAR_PALETTE.length] : "#3E62FF";
            const recipientsLabel =
              draft.to.length > 0
                ? draft.to.map((r) => r.name || r.email).join(", ")
                : "(No recipient)";
            const snippet = draft.plainBody.trim().replace(/\s+/g, " ");
            return (
              <div
                key={draft.id}
                role="button"
                tabIndex={0}
                onContextMenu={(e) =>
                  openContextMenu(e, [
                    { kind: "header", id: "hdr-draft", label: draft.subject.trim() || "Draft" },
                    {
                      id: "draft-edit",
                      label: "Edit Draft",
                      icon: <SquarePen size={13.5} />,
                      onSelect: () =>
                        openCompose({
                          draftId: draft.id,
                          accountId: draft.accountId,
                          to: draft.to,
                          cc: draft.cc,
                          bcc: draft.bcc,
                          subject: draft.subject,
                          body: draft.plainBody,
                          inReplyTo: draft.inReplyTo,
                          references: draft.references,
                          attachments: draft.attachments,
                          signatureId: draft.signatureId,
                          replyToMessageId: draft.replyToMessageId ?? undefined,
                          replyMode: draft.replyMode ?? undefined,
                        }),
                    },
                    { kind: "separator", id: "sep-draft" },
                    {
                      id: "draft-delete",
                      label: "Delete Draft",
                      icon: <Trash2 size={13.5} />,
                      danger: true,
                      onSelect: () =>
                        void deleteDraft(draft.id).then(() => {
                          pushToast({
                            label: "Draft deleted",
                            kind: "delete",
                            undoToken: null,
                            expiresAt: Date.now() + 2500,
                          });
                        }),
                    },
                  ])
                }
                onClick={() =>
                  openCompose({
                    draftId: draft.id,
                    accountId: draft.accountId,
                    to: draft.to,
                    cc: draft.cc,
                    bcc: draft.bcc,
                    subject: draft.subject,
                    body: draft.plainBody,
                    inReplyTo: draft.inReplyTo,
                    references: draft.references,
                    attachments: draft.attachments,
                    signatureId: draft.signatureId,
                    replyToMessageId: draft.replyToMessageId ?? undefined,
                    replyMode: draft.replyMode ?? undefined,
                  })
                }
                onKeyDown={(e) => {
                  if (e.key === "Enter" || e.key === " ") {
                    e.preventDefault();
                    openCompose({
                      draftId: draft.id,
                      accountId: draft.accountId,
                      to: draft.to,
                      cc: draft.cc,
                      bcc: draft.bcc,
                      subject: draft.subject,
                      body: draft.plainBody,
                      inReplyTo: draft.inReplyTo,
                      references: draft.references,
                      attachments: draft.attachments,
                      signatureId: draft.signatureId,
                      replyToMessageId: draft.replyToMessageId ?? undefined,
                      replyMode: draft.replyMode ?? undefined,
                    });
                  }
                }}
                className="group relative flex cursor-pointer flex-col gap-1 rounded-[10px] border border-transparent bg-[var(--surface-settings-card)]/65 px-3 py-2.5 text-left transition-colors hover:border-[var(--border-separator)] hover:bg-[var(--fill-hover)]"
              >
                <div className="flex items-center justify-between gap-2">
                  <div className="flex min-w-0 items-center gap-1.5">
                    <span
                      className="h-2 w-2 shrink-0 rounded-full"
                      style={{ backgroundColor: accColor }}
                    />
                    <span className="shrink-0 rounded-[5px] bg-[var(--palette-red)]/15 px-1.5 py-0.5 text-[10px] font-semibold text-[var(--palette-red)]">
                      Draft
                    </span>
                    <span className="truncate text-[12.5px] font-semibold text-[var(--text-primary)]">
                      {recipientsLabel}
                    </span>
                  </div>
                  <div className="flex items-center gap-1 shrink-0">
                    <span className="text-[11px] text-[var(--text-tertiary)] tabular-nums">
                      {formatRelativeTime(draft.updatedAt)}
                    </span>
                    <button
                      type="button"
                      title="Delete draft"
                      aria-label="Delete draft"
                      onClick={(e) => {
                        e.stopPropagation();
                        void deleteDraft(draft.id).then(() => {
                          pushToast({
                            label: "Draft deleted",
                            kind: "delete",
                            undoToken: null,
                            expiresAt: Date.now() + 2500,
                          });
                        });
                      }}
                      className="inline-flex h-[22px] w-[22px] items-center justify-center rounded-full text-[var(--text-tertiary)] opacity-0 transition-all group-hover:opacity-100 hover:bg-[var(--palette-red)]/15 hover:text-[var(--palette-red)]"
                    >
                      <Trash2 size={12.5} />
                    </button>
                  </div>
                </div>
                <div className="truncate text-[12.5px] font-medium text-[var(--text-primary)]/90">
                  {draft.subject.trim() || "(No subject)"}
                </div>
                {snippet && (
                  <p className="line-clamp-2 text-[11.5px] leading-snug text-[var(--text-secondary)]">
                    {snippet}
                  </p>
                )}
              </div>
            );
          })}
        </div>
      )}

      {/* Virtualized Thread List or Empty State */}
      {loadingThreads && threads.length === 0 && visibleDrafts.length === 0 ? (
        <div className="flex-1 space-y-3 p-3">
          {[0, 1, 2, 3, 4].map((i) => (
            <div key={i} className="space-y-2 rounded-[10px] p-2">
              <div className="shimmer-line h-3.5 w-2/3 rounded" style={{ animationDelay: `${i * 120}ms` }} />
              <div className="shimmer-line h-3 w-full rounded" style={{ animationDelay: `${i * 120 + 60}ms` }} />
            </div>
          ))}
        </div>
      ) : threads.length === 0 && visibleDrafts.length === 0 ? (
        <div className="flex flex-1 flex-col items-center justify-center px-6 text-center select-none">
          <Inbox size={40} strokeWidth={1.4} className="mb-3 text-[var(--text-primary)] opacity-25" />
          <p className="text-[15px] font-semibold text-[var(--text-primary)]">
            {isDraftsView
              ? "No Drafts"
              : showInboxTabs
                ? `Nothing in ${INBOX_TABS.find((t) => t.kind === inboxTab)?.label ?? "Inbox"}`
                : "No Messages"}
          </p>
          <p className="mt-1 text-[12.5px] text-[var(--text-secondary)]">
            {isDraftsView
              ? "Drafts you start or close before sending appear here."
              : showInboxTabs
                ? `No ${INBOX_TABS.find((t) => t.kind === inboxTab)?.label ?? ""} mail in ${heading} right now.`
                : `${heading} is empty.`}
          </p>
          {isDraftsView && (
            <button
              type="button"
              onClick={() => openCompose()}
              style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
              className="press-scale mt-4 inline-flex h-[32px] items-center gap-1.5 rounded-full px-4 text-[12.5px] font-semibold hover:opacity-90"
            >
              <SquarePen size={13.5} />
              <span>New Draft</span>
            </button>
          )}
        </div>
      ) : threads.length === 0 ? null : (
        <div ref={scrollRef} className="flex-1 overflow-y-auto px-1.5 pb-2">
          <div
            style={{
              height: `${virtualizer.getTotalSize()}px`,
              width: "100%",
              position: "relative",
            }}
          >
            {virtualizer.getVirtualItems().map((vRow) => {
              const item = rows[vRow.index];
              if (!item) return null;

              if (item.kind === "header") {
                return (
                  <div
                    key={item.id}
                    style={{
                      position: "absolute",
                      top: 0,
                      left: 0,
                      width: "100%",
                      height: `${vRow.size}px`,
                      transform: `translateY(${vRow.start}px)`,
                    }}
                    className="flex items-center px-3 text-[11px] font-semibold tracking-wide text-[var(--text-secondary)] select-none"
                  >
                    {item.label}
                  </div>
                );
              }

              const thread = item.thread;
              const isSelected = selectedThreadIds.includes(thread.id) || activeThreadId === thread.id;
              const isMultiSelected = selectedThreadIds.includes(thread.id) && selectedThreadIds.length > 1;
              const acc = accountsById[thread.accountId];
              const accColor = acc ? AVATAR_PALETTE[acc.colorIndex % AVATAR_PALETTE.length] : "#0A84FF";
              const senderName = thread.lastSender.name || thread.lastSender.email;
              const avatarColor = hashColor(thread.lastSender.email);
              const offset = swipedId === thread.id ? swipeOffset : 0;

              return (
                <div
                  key={thread.id}
                  style={{
                    position: "absolute",
                    top: 0,
                    left: 0,
                    width: "100%",
                    height: `${vRow.size}px`,
                    transform: `translateY(${vRow.start}px)`,
                  }}
                  className="poolb-row px-0.5 py-[2px]"
                  onWheel={(e) => handleHorizontalWheel(thread, e)}
                >
                  <div className="relative h-full w-full overflow-hidden rounded-[9px]">
                    {/* Swipe Action Cards Behind Row */}
                    {offset !== 0 && (
                      <div className="absolute inset-0 flex items-center justify-between">
                        <div className="flex h-full">
                          {[settings.swipeAndHover.swipeRightFull, settings.swipeAndHover.swipeRightSecond]
                            .filter((a) => a !== "none")
                            .map((act, idx) => {
                              const m = SWIPE_META[act];
                              const Icon = m.icon;
                              return (
                                <button
                                  key={`r_${idx}`}
                                  type="button"
                                  onClick={(e) => executeHoverOrSwipe(thread, act, e)}
                                  style={{ backgroundColor: m.color }}
                                  className="flex h-full w-[72px] flex-col items-center justify-center gap-0.5 text-[10.5px] font-semibold text-white"
                                >
                                  <Icon size={15} />
                                  <span>{m.label}</span>
                                </button>
                              );
                            })}
                        </div>
                        <div className="flex h-full">
                          {[settings.swipeAndHover.swipeLeftSecond, settings.swipeAndHover.swipeLeftFull]
                            .filter((a) => a !== "none")
                            .map((act, idx) => {
                              const m = SWIPE_META[act];
                              const Icon = m.icon;
                              return (
                                <button
                                  key={`l_${idx}`}
                                  type="button"
                                  onClick={(e) => executeHoverOrSwipe(thread, act, e)}
                                  style={{ backgroundColor: m.color }}
                                  className="flex h-full w-[72px] flex-col items-center justify-center gap-0.5 text-[10.5px] font-semibold text-white"
                                >
                                  <Icon size={15} />
                                  <span>{m.label}</span>
                                </button>
                              );
                            })}
                        </div>
                      </div>
                    )}

                    {/* Main Foreground Row Card */}
                    <div
                      role="button"
                      tabIndex={0}
                      onContextMenu={(e) => {
                        const targets =
                          selectedThreadIds.length > 1 && selectedThreadIds.includes(thread.id)
                            ? selectedThreadIds
                            : [thread.id];
                        const multi = targets.length > 1;
                        const tomorrow8am = (() => {
                          const d = new Date();
                          d.setDate(d.getDate() + 1);
                          d.setHours(8, 0, 0, 0);
                          return d.getTime();
                        })();
                        openContextMenu(e, [
                          {
                            kind: "header",
                            id: "hdr-thread",
                            label: multi
                              ? `${targets.length} Conversations`
                              : thread.subject || senderName,
                          },
                          ...(!multi
                            ? [
                                {
                                  id: "th-open",
                                  label: "Open Conversation",
                                  icon: <MailOpen size={13.5} />,
                                  onSelect: () => toggleThreadSelection(thread.id, false, false),
                                },
                              ]
                            : []),
                          {
                            id: "th-read",
                            label: thread.isRead ? "Mark as Unread" : "Mark as Read",
                            icon: thread.isRead ? <Mail size={13.5} /> : <MailOpen size={13.5} />,
                            onSelect: () =>
                              void runBatchAction(
                                thread.isRead ? "mark_unread" : "mark_read",
                                targets
                              ),
                          },
                          {
                            id: "th-star",
                            label: thread.isStarred ? "Remove Star" : "Star",
                            icon: <Star size={13.5} />,
                            onSelect: () =>
                              void runBatchAction(
                                thread.isStarred ? "unstar" : "star",
                                targets
                              ),
                          },
                          { kind: "separator", id: "sep-th-1" },
                          {
                            id: "th-archive",
                            label: "Archive",
                            icon: <Archive size={13.5} />,
                            shortcut: "E",
                            onSelect: () => void runBatchAction("archive", targets),
                          },
                          {
                            id: "th-snooze",
                            label: "Snooze Until Tomorrow",
                            icon: <Clock size={13.5} />,
                            onSelect: () =>
                              void runBatchAction("snooze", targets, {
                                snoozeUntil: tomorrow8am,
                              }),
                          },
                          {
                            id: "th-junk",
                            label: "Mark as Junk",
                            icon: <OctagonAlert size={13.5} />,
                            onSelect: () => void runBatchAction("mark_junk", targets),
                          },
                          { kind: "separator", id: "sep-th-2" },
                          {
                            id: "th-delete",
                            label: multi ? `Delete ${targets.length} Conversations` : "Delete",
                            icon: <Trash2 size={13.5} />,
                            danger: true,
                            onSelect: () => void runBatchAction("trash", targets),
                          },
                        ]);
                      }}
                      onClick={(e) =>
                        toggleThreadSelection(thread.id, e.ctrlKey || e.metaKey, e.shiftKey)
                      }
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          toggleThreadSelection(thread.id, false, false);
                        }
                      }}
                      style={{
                        transform: `translateX(${offset}px)`,
                        transition: swipedId === thread.id ? "none" : "transform 180ms var(--ease-quad-out)",
                        backgroundColor: isSelected
                          ? "var(--fill-selected)"
                          : !thread.isRead && settings.reading.unreadRowTint
                            ? "rgba(var(--accent-rgb), var(--unread-tint-alpha))"
                            : "var(--surface-list)",
                      }}
                      className={cn(
                        "group relative flex h-full w-full cursor-pointer items-center rounded-[9px] px-2.5 text-left transition-colors",
                        !isSelected && "hover:bg-[var(--fill-hover)]"
                      )}
                    >
                      {/* Optional Account Color Stripe */}
                      {settings.appearance.listShowAccountColors && (
                        <span
                          className="absolute bottom-2 left-0.5 top-2 w-[3px] rounded-full opacity-80"
                          style={{ backgroundColor: accColor }}
                        />
                      )}

                      {wideMode ? (
                        /* Single-Line Wide / Spark Row */
                        <div className="flex w-full items-center gap-2.5 pl-1.5 min-w-0">
                          <span
                            onClick={(e) => {
                              e.stopPropagation();
                              toggleThreadSelection(thread.id, true, false);
                            }}
                            className={cn(
                              "inline-flex h-[18px] w-[18px] shrink-0 items-center justify-center rounded-full border text-[10px] transition-colors",
                              isMultiSelected
                                ? "border-[var(--accent)] bg-[var(--accent)] text-white"
                                : !thread.isRead
                                  ? "border-transparent bg-[var(--accent)]"
                                  : "border-[var(--border-strong)] opacity-40 group-hover:opacity-100"
                            )}
                          >
                            {isMultiSelected && <Check size={11} />}
                          </span>
                          <span
                            className={cn(
                              "w-[165px] shrink-0 truncate text-[13px]",
                              !thread.isRead ? "font-semibold text-[var(--text-primary)]" : "font-medium text-[var(--text-primary)]/85"
                            )}
                          >
                            {senderName}
                          </span>
                          <button
                            type="button"
                            onClick={(e) => {
                              e.stopPropagation();
                              void runBatchAction(thread.isStarred ? "unstar" : "star", [thread.id]);
                            }}
                            className="shrink-0 text-[var(--text-tertiary)] hover:text-[var(--palette-yellow)]"
                          >
                            <Star
                              size={13}
                              fill={thread.isStarred ? "#FFD60A" : "none"}
                              color={thread.isStarred ? "#FFD60A" : "currentColor"}
                            />
                          </button>
                          <div className="flex flex-1 items-baseline gap-1.5 min-w-0">
                            <span
                              className={cn(
                                "truncate text-[12.5px]",
                                !thread.isRead ? "font-semibold text-[var(--text-primary)]" : "text-[var(--text-primary)]/90"
                              )}
                            >
                              {thread.subject}
                            </span>
                            <span className="truncate text-[12px] text-[var(--text-secondary)]">
                              — {thread.snippet}
                            </span>
                          </div>
                          {thread.hasAttachments && (
                            <Paperclip size={12} className="shrink-0 text-[var(--text-secondary)]" />
                          )}
                          <span className="shrink-0 text-[11px] tabular-nums text-[var(--text-secondary)]">
                            {formatRelativeTime(thread.lastMessageAt)}
                          </span>
                        </div>
                      ) : (
                        /* Card Row Layout (Panels Mode) */
                        <div className="flex w-full items-start gap-2.5 pl-1.5 min-w-0">
                          {/* Unread dot + Avatar / Checkbox */}
                          <div className="relative mt-0.5 shrink-0">
                            {!thread.isRead && (
                              <span className="absolute -left-2 top-1/2 h-[7px] w-[7px] -translate-y-1/2 rounded-full bg-[var(--accent)]" />
                            )}
                            {settings.reading.showSenderIcons && (
                              <button
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  toggleThreadSelection(thread.id, true, false);
                                }}
                                style={{
                                  background: isMultiSelected
                                    ? "var(--accent)"
                                    : `linear-gradient(180deg, ${avatarColor} 0%, ${avatarColor}cc 100%)`,
                                }}
                                className={cn(
                                  "flex items-center justify-center rounded-full text-[11px] font-bold text-white shadow-xs transition-transform",
                                  density === "roomy" ? "h-[32px] w-[32px]" : "h-[28px] w-[28px]"
                                )}
                              >
                                {isMultiSelected ? <Check size={14} /> : getInitials(senderName)}
                              </button>
                            )}
                          </div>

                          {/* 3-line Content */}
                          <div className="min-w-0 flex-1">
                            <div className="flex items-center justify-between gap-1.5">
                              <div className="flex items-center gap-1.5 min-w-0">
                                <span
                                  className={cn(
                                    "truncate text-[13px] leading-tight",
                                    !thread.isRead
                                      ? "font-semibold text-[var(--text-primary)]"
                                      : "font-medium text-[var(--text-primary)]/90"
                                  )}
                                >
                                  {senderName}
                                </span>
                                {thread.messageCount > 1 && (
                                  <span className="rounded-full bg-[var(--fill-pill)] px-1.5 text-[10px] font-semibold tabular-nums text-[var(--text-secondary)]">
                                    {thread.messageCount}
                                  </span>
                                )}
                              </div>

                              <div className="flex items-center gap-1 shrink-0">
                                {thread.hasAttachments && (
                                  <Paperclip size={11} className="text-[var(--text-tertiary)]" />
                                )}
                                {thread.isStarred && (
                                  <Star size={11} fill="#FFD60A" color="#FFD60A" />
                                )}
                                <span className="text-[11px] tabular-nums text-[var(--text-secondary)]">
                                  {formatRelativeTime(thread.lastMessageAt)}
                                </span>
                              </div>
                            </div>

                            <div className="mt-0.5 flex items-center gap-1.5 min-w-0">
                              <p
                                className={cn(
                                  "truncate text-[12.5px] leading-snug",
                                  !thread.isRead
                                    ? "font-medium text-[var(--text-primary)]"
                                    : "text-[var(--text-primary)]/85"
                                )}
                              >
                                {thread.subject}
                              </p>
                            </div>

                            {settings.reading.previewLines > 0 && (
                              <p
                                className={cn(
                                  "mt-0.5 text-[11.5px] leading-snug text-[var(--text-secondary)]",
                                  settings.reading.previewLines === 1 ? "truncate" : "line-clamp-2"
                                )}
                              >
                                {thread.snippet}
                              </p>
                            )}

                            {/* Inline Label Pills */}
                            {settings.labelsPrefs.showInMessageList &&
                              getThreadEffectiveLabelKeys(thread).length > 0 &&
                              density !== "compact" && (
                              <div className="mt-1 flex flex-wrap gap-1">
                                {getThreadEffectiveLabelKeys(thread).slice(0, 2).map((lk) => {
                                  const lbl = labelsByKey[lk];
                                  if (!lbl) return null;
                                  const hex = LABEL_COLOR_HEX[lbl.color] ?? "#2973EB";
                                  return (
                                    <span
                                      key={lk}
                                      style={{ backgroundColor: `${hex}28`, color: hex }}
                                      className="rounded-full px-1.5 py-[1px] text-[10px] font-semibold leading-tight"
                                    >
                                      {lbl.name}
                                    </span>
                                  );
                                })}
                              </div>
                            )}
                          </div>
                        </div>
                      )}

                      {/* Hover Quick Actions Bar (up to 3 configurable circular buttons) */}
                      {settings.swipeAndHover.showHoverButtons && offset === 0 && (
                        <div
                          className="pointer-events-none absolute right-2 top-1/2 flex -translate-y-1/2 items-center gap-1 rounded-full px-1.5 py-1 opacity-0 shadow-md transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100"
                          style={{ backgroundColor: "var(--surface-popover)" }}
                        >
                          {settings.swipeAndHover.hoverActions
                            .filter((a) => a !== "none")
                            .map((act, i) => {
                              const m = SWIPE_META[act];
                              const Icon = m.icon;
                              return (
                                <button
                                  key={`${act}_${i}`}
                                  type="button"
                                  title={m.label}
                                  onClick={(e) => executeHoverOrSwipe(thread, act, e)}
                                  className="inline-flex h-[24px] w-[24px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-selected)] hover:text-[var(--text-primary)] transition-colors"
                                >
                                  <Icon size={13} />
                                </button>
                              );
                            })}
                        </div>
                      )}
                    </div>
                  </div>
                </div>
              );
            })}
          </div>
          {(threadsNextCursor ||
            (!filters.searchQuery.trim() &&
              !activeLabelKey &&
              folders.some(
                (f) =>
                  (activeFolderId ? f.id === activeFolderId : f.role === activeMailboxRole) &&
                  (!activeAccountId || f.accountId === activeAccountId) &&
                  f.totalCount > threads.length
              ))) && (
            <div className="flex justify-center py-2.5">
              <button
                type="button"
                disabled={loadingMoreThreads}
                onClick={() => void loadMoreThreads()}
                className="inline-flex h-[30px] items-center gap-1.5 rounded-full border border-[var(--border-separator)] px-3.5 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] disabled:opacity-50 transition-colors"
              >
                {loadingMoreThreads ? "Loading older messages…" : "Load older messages"}
              </button>
            </div>
          )}
        </div>
      )}
    </section>
  );
};
