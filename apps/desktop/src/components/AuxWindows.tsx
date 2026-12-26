import React, { useCallback, useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Archive,
  ArrowUpRight,
  Check,
  CheckCheck,
  Clock,
  Copy,
  Mail,
  MailOpen,
  Send,
  Sparkles,
  SquarePen,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { formatRelativeTime } from "../lib/format";
import { isTauriRuntime } from "../lib/transport";
import { PoolbLogo, PoolbWordmark, SparkleIcon } from "./BrandMark";

async function invokeTauriSafe(cmd: string, args?: Record<string, unknown>) {
  if (!isTauriRuntime()) return;
  try {
    const { invoke } = await import("@tauri-apps/api/core");
    await invoke(cmd, args);
  } catch {
    /* ignore outside Tauri */
  }
}

/** Live Undo / Action Toast Snackbar Stack with countdown timer. */
export const UndoToastStack: React.FC = () => {
  const undoToasts = useAppStore((s) => s.undoToasts);
  const triggerUndo = useAppStore((s) => s.triggerUndo);
  const dismissToast = useAppStore((s) => s.dismissToast);
  const [now, setNow] = useState(Date.now());

  useEffect(() => {
    if (undoToasts.length === 0) return;
    const id = window.setInterval(() => {
      const current = Date.now();
      setNow(current);
      for (const t of undoToasts) {
        if (current >= t.expiresAt) {
          dismissToast(t.id);
        }
      }
    }, 250);
    return () => window.clearInterval(id);
  }, [undoToasts, dismissToast]);

  if (undoToasts.length === 0) return null;

  return (
    <div className="pointer-events-none fixed bottom-5 left-1/2 z-50 flex -translate-x-1/2 flex-col gap-2">
      {undoToasts.map((toast) => {
        const remainingSec = Math.max(0, Math.ceil((toast.expiresAt - now) / 1000));
        return (
          <div
            key={toast.id}
            style={{
              backgroundColor: "var(--surface-popover)",
              boxShadow: "var(--shadow-popover)",
            }}
            className="animate-toast-in pointer-events-auto flex items-center gap-3 rounded-full border border-[var(--border-strong)] px-4 py-2 text-[12.5px] text-[var(--text-primary)]"
          >
            <span>{toast.label}</span>
            {toast.undoToken && (
              <button
                type="button"
                onClick={() => void triggerUndo(toast.id)}
                className="inline-flex items-center gap-1 rounded-full bg-[var(--accent)] px-2.5 py-0.5 text-[11.5px] font-semibold text-white hover:opacity-90"
              >
                <Undo2 size={11} />
                <span>Undo ({remainingSec}s)</span>
              </button>
            )}
            <button
              type="button"
              onClick={() => dismissToast(toast.id)}
              className="text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <X size={13} />
            </button>
          </div>
        );
      })}
    </div>
  );
};

/** Auxiliary Route `?window=notch`: Top-center truly transparent floating Notch HUD for Windows. */
export const NotchHud: React.FC = () => {
  const unreadInboxThreads = useAppStore((s) => s.unreadInboxThreads);
  const threads = useAppStore((s) => s.threads);
  const notchState = useAppStore((s) => s.notchState);
  const runBatchAction = useAppStore((s) => s.runBatchAction);
  const setNotchExpanded = useAppStore((s) => s.setNotchExpanded);

  const [expanded, setExpanded] = useState(false);
  const [inputFocused, setInputFocused] = useState(false);
  const [aiQuery, setAiQuery] = useState("");
  const [copiedOtp, setCopiedOtp] = useState(false);

  const cardRef = useRef<HTMLDivElement | null>(null);
  const collapseTimerRef = useRef<number | null>(null);
  const lastSentSizeRef = useRef<{ w: number; h: number }>({ w: 0, h: 0 });

  const unread = unreadInboxThreads.length > 0 ? unreadInboxThreads : threads.filter((t) => !t.isRead);
  const top = unread[0];
  const activeEvent = notchState.activeEvent;

  // Auto-expand briefly when a live Notch event / preview arrives
  useEffect(() => {
    if (!activeEvent) return;
    setExpanded(true);
    const timer = window.setTimeout(() => {
      if (!inputFocused) {
        setExpanded(false);
        setNotchExpanded(false);
      }
    }, 6500);
    return () => window.clearTimeout(timer);
  }, [activeEvent?.id]);

  // Dynamically size the native Windows WebView2 window tightly around the pill or expanded card
  // so there is ZERO black background, ZERO click-blocking dead area, and ZERO bottom clipping.
  const syncWindowSize = useCallback(() => {
    const el = cardRef.current;
    const targetW = expanded
      ? 392
      : unread.length > 0
        ? 188
        : 152;
    const measuredH = el ? Math.ceil(el.getBoundingClientRect().height) : 0;
    const targetH = expanded
      ? Math.max(176, measuredH + 26)
      : Math.max(50, measuredH + 16);

    if (
      Math.abs(lastSentSizeRef.current.w - targetW) >= 2 ||
      Math.abs(lastSentSizeRef.current.h - targetH) >= 2
    ) {
      lastSentSizeRef.current = { w: targetW, h: targetH };
      void invokeTauriSafe("resize_notch_hud", { width: targetW, height: targetH });
    }
  }, [expanded, unread.length]);

  useLayoutEffect(() => {
    syncWindowSize();
    const raf = window.requestAnimationFrame(syncWindowSize);
    return () => window.cancelAnimationFrame(raf);
  }, [syncWindowSize, expanded, Boolean(top), Boolean(activeEvent), activeEvent?.id, activeEvent?.otpCode]);

  const clearCollapseTimer = () => {
    if (collapseTimerRef.current !== null) {
      window.clearTimeout(collapseTimerRef.current);
      collapseTimerRef.current = null;
    }
  };

  const handleMouseEnter = () => {
    clearCollapseTimer();
    setExpanded(true);
  };

  const handleMouseLeave = () => {
    clearCollapseTimer();
    if (inputFocused) return;
    collapseTimerRef.current = window.setTimeout(() => {
      setExpanded(false);
    }, 220);
  };

  const handleAiSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    const q = aiQuery.trim();
    if (!q) return;
    setAiQuery("");
    setInputFocused(false);
    setExpanded(false);
    void invokeTauriSafe("notch_open_main", { aiPrompt: q });
  };

  const handleCopyOtp = (code: string) => {
    void navigator.clipboard?.writeText(code);
    setCopiedOtp(true);
    window.setTimeout(() => setCopiedOtp(false), 1800);
  };

  return (
    <div className="flex h-screen w-screen items-start justify-center bg-transparent pt-1.5 select-none">
      <div
        ref={cardRef}
        onMouseEnter={handleMouseEnter}
        onMouseLeave={handleMouseLeave}
        onClick={() => {
          if (!expanded) {
            clearCollapseTimer();
            setExpanded(true);
          }
        }}
        style={{
          backgroundColor: "rgba(18, 18, 22, 0.94)",
          boxShadow: "0 8px 24px rgba(0,0,0,0.52), 0 0 0 1px rgba(255,255,255,0.13)",
          transition: "width 220ms var(--ease-spring-smooth), border-radius 220ms var(--ease-spring-smooth)",
        }}
        className={
          expanded
            ? "w-[366px] rounded-[20px] p-3.5 text-white"
            : "inline-flex h-[34px] items-center gap-2 rounded-full px-3.5 text-white cursor-pointer"
        }
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2 min-w-0">
            <PoolbLogo size={19} variant="app-icon" />
            {unread.length > 0 ? (
              <span className="inline-flex items-center gap-1.5 text-[12px] font-semibold whitespace-nowrap">
                <span>{unread.length > 99 ? "99+" : unread.length} unread</span>
                <span className="h-1.5 w-1.5 rounded-full bg-[#FF453A]" />
              </span>
            ) : (
              <PoolbWordmark size={13.5} color="#FFFFFF" />
            )}
          </div>
          {expanded && (
            <div className="flex items-center gap-1">
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  void invokeTauriSafe("notch_open_main");
                }}
                title="Open Poolb Mail"
                className="inline-flex h-[22px] items-center gap-1 rounded-full bg-white/10 px-2 text-[10.5px] font-medium text-white/80 hover:bg-white/20 hover:text-white transition-colors"
              >
                <span>Open</span>
                <ArrowUpRight size={11} />
              </button>
              <button
                type="button"
                onClick={(e) => {
                  e.stopPropagation();
                  setExpanded(false);
                  void invokeTauriSafe("hide_notch_hud");
                }}
                title="Hide Notch HUD"
                className="inline-flex h-[22px] w-[22px] items-center justify-center rounded-full bg-white/8 text-white/60 hover:bg-white/20 hover:text-white transition-colors"
              >
                <X size={11.5} />
              </button>
            </div>
          )}
        </div>

        {expanded && (
          <div className="mt-2.5 space-y-2.5">
            {activeEvent ? (
              <div className="rounded-[12px] bg-white/[0.07] p-2.5 border border-white/[0.08]">
                <div className="flex items-center justify-between gap-2 text-[12px] font-semibold">
                  <span className="truncate">{activeEvent.title}</span>
                  <span className="shrink-0 rounded-full bg-[#3E62FF]/25 px-1.5 py-0.5 text-[9.5px] font-semibold text-[#8EA6FF]">
                    Live
                  </span>
                </div>
                <div className="mt-0.5 truncate text-[11.5px] text-white/75">
                  {activeEvent.subtitle}
                </div>
                <div className="mt-2 flex flex-wrap items-center gap-1.5">
                  {activeEvent.otpCode && (
                    <button
                      type="button"
                      onClick={() => handleCopyOtp(activeEvent.otpCode!)}
                      className="inline-flex items-center gap-1 rounded-full bg-[#3E62FF] px-2.5 py-1 text-[11px] font-semibold text-white hover:opacity-90"
                    >
                      {copiedOtp ? <Check size={11} /> : <Copy size={11} />}
                      <span>{copiedOtp ? "Copied" : `Copy ${activeEvent.otpCode}`}</span>
                    </button>
                  )}
                  <button
                    type="button"
                    onClick={() => {
                      useAppStore.setState((s) => ({
                        notchState: { ...s.notchState, activeEvent: null },
                      }));
                    }}
                    className="inline-flex items-center gap-1 rounded-full bg-white/12 px-2.5 py-1 text-[11px] font-medium hover:bg-white/20"
                  >
                    <Check size={11} /> Dismiss
                  </button>
                </div>
              </div>
            ) : top ? (
              <div className="rounded-[12px] bg-white/[0.07] p-2.5 border border-white/[0.08]">
                <button
                  type="button"
                  onClick={() =>
                    void invokeTauriSafe("notch_open_main", { threadId: top.id })
                  }
                  className="block w-full text-left group"
                >
                  <div className="flex items-center justify-between gap-2 text-[12px] font-semibold">
                    <span className="truncate group-hover:text-[#8EA6FF] transition-colors">
                      {top.lastSender.name ?? top.lastSender.email}
                    </span>
                    <span className="shrink-0 text-[10.5px] text-white/50 tabular-nums">
                      {formatRelativeTime(top.lastMessageAt)}
                    </span>
                  </div>
                  <div className="mt-0.5 truncate text-[11.5px] text-white/80">
                    {top.subject || "(No subject)"}
                  </div>
                </button>
                <div className="mt-2 flex items-center gap-1.5">
                  <button
                    type="button"
                    onClick={() => void runBatchAction("mark_read", [top.id])}
                    className="inline-flex items-center gap-1 rounded-full bg-white/12 px-2.5 py-1 text-[11px] font-medium hover:bg-white/20"
                  >
                    <MailOpen size={11} /> Read
                  </button>
                  <button
                    type="button"
                    onClick={() => void runBatchAction("archive", [top.id])}
                    className="inline-flex items-center gap-1 rounded-full bg-white/12 px-2.5 py-1 text-[11px] font-medium hover:bg-white/20"
                  >
                    <Archive size={11} /> Archive
                  </button>
                  <button
                    type="button"
                    onClick={() => void runBatchAction("snooze", [top.id])}
                    className="inline-flex items-center gap-1 rounded-full bg-white/12 px-2.5 py-1 text-[11px] font-medium hover:bg-white/20"
                  >
                    <Clock size={11} /> Snooze
                  </button>
                  <button
                    type="button"
                    onClick={() => void runBatchAction("trash", [top.id])}
                    title="Move to Trash"
                    className="ml-auto inline-flex h-[24px] w-[24px] items-center justify-center rounded-full bg-white/10 text-white/65 hover:bg-[#FF453A]/30 hover:text-[#FF7A70]"
                  >
                    <Trash2 size={11} />
                  </button>
                </div>
              </div>
            ) : (
              <div className="py-2 text-center text-[12px] text-white/60">
                All caught up — no unread emails.
              </div>
            )}

            <form
              onSubmit={handleAiSubmit}
              className="flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1.5 focus-within:ring-1 focus-within:ring-[#3E62FF]/70"
            >
              <SparkleIcon size={12} className="shrink-0 text-[#BF5AF2]" />
              <input
                type="text"
                value={aiQuery}
                onFocus={() => {
                  clearCollapseTimer();
                  setInputFocused(true);
                }}
                onBlur={() => {
                  setInputFocused(false);
                }}
                onChange={(e) => setAiQuery(e.target.value)}
                placeholder="Quick Ask AI…"
                className="min-w-0 flex-1 bg-transparent text-[12px] text-white placeholder:text-white/45 focus:outline-none"
              />
              {aiQuery.trim().length > 0 && (
                <button
                  type="submit"
                  title="Ask Poolb AI"
                  className="inline-flex h-[20px] w-[20px] shrink-0 items-center justify-center rounded-full bg-[#3E62FF] text-white hover:opacity-90"
                >
                  <Send size={10} />
                </button>
              )}
            </form>
          </div>
        )}
      </div>
    </div>
  );
};

/** Auxiliary Route `?window=tray`: Compact System Tray / Menu Bar unread popup. */
export const TrayPopup: React.FC = () => {
  const unreadInboxThreads = useAppStore((s) => s.unreadInboxThreads);
  const threads = useAppStore((s) => s.threads);
  const markAllAsRead = useAppStore((s) => s.markAllAsRead);
  const unread = unreadInboxThreads.length > 0 ? unreadInboxThreads : threads.filter((t) => !t.isRead);
  const waiting = unread.filter((t) => t.category === "primary");
  const fyi = unread.filter((t) => t.category !== "primary");

  return (
    <div className="h-screen w-screen bg-transparent p-1.5">
      <div
        className="flex h-full w-full flex-col overflow-hidden rounded-[14px] border border-[var(--border-strong)] p-3 text-[var(--text-primary)]"
        style={{
          backgroundColor: "var(--surface-popover)",
          boxShadow: "0 12px 32px rgba(0,0,0,0.48)",
        }}
      >
      <div className="flex items-center justify-between pb-2.5 border-b border-[var(--border-separator)]">
        <div className="flex items-center gap-2">
          <PoolbLogo size={22} variant="app-icon" />
          <PoolbWordmark size={15} />
          {unread.length > 0 && (
            <span className="rounded-full bg-[var(--palette-red)] px-1.5 text-[10.5px] font-bold text-white">
              {unread.length > 99 ? "99+" : unread.length}
            </span>
          )}
        </div>
        <div className="flex items-center gap-1.5">
          {unread.length > 0 && (
            <button
              type="button"
              onClick={() => void markAllAsRead()}
              title="Mark all as read"
              className="inline-flex items-center gap-1 rounded-full bg-[var(--accent)] px-2.5 py-1 text-[11px] font-semibold text-white hover:opacity-90"
            >
              <CheckCheck size={12} /> Mark all read
            </button>
          )}
          <button
            type="button"
            onClick={() => void invokeTauriSafe("notch_open_main")}
            className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
          >
            <SquarePen size={12} /> Open
          </button>
        </div>
      </div>

      <div className="mt-2.5 flex-1 space-y-3 overflow-y-auto">
        {waiting.length > 0 && (
          <div>
            <div className="mb-1 px-1 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
              Waiting on you
            </div>
            <div className="space-y-1">
              {waiting.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => void invokeTauriSafe("notch_open_main", { threadId: t.id })}
                  className="flex w-full flex-col rounded-[9px] p-2 text-left hover:bg-[var(--fill-hover)]"
                >
                  <div className="flex items-center justify-between gap-2 text-[12.5px] font-semibold">
                    <span className="truncate">{t.lastSender.name ?? t.lastSender.email}</span>
                    <span className="text-[10.5px] text-[var(--text-tertiary)]">
                      {formatRelativeTime(t.lastMessageAt)}
                    </span>
                  </div>
                  <span className="truncate text-[12px] text-[var(--text-secondary)]">{t.subject}</span>
                </button>
              ))}
            </div>
          </div>
        )}

        {fyi.length > 0 && (
          <div>
            <div className="mb-1 px-1 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
              Just FYI
            </div>
            <div className="space-y-1">
              {fyi.map((t) => (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => void invokeTauriSafe("notch_open_main", { threadId: t.id })}
                  className="flex w-full flex-col rounded-[9px] p-2 text-left hover:bg-[var(--fill-hover)]"
                >
                  <span className="truncate text-[12px] font-medium">{t.subject}</span>
                  <span className="truncate text-[11px] text-[var(--text-secondary)]">
                    {t.lastSender.name ?? t.lastSender.email}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}

        {unread.length === 0 && (
          <div className="py-12 text-center text-[12.5px] text-[var(--text-secondary)]">
            <Mail size={28} className="mx-auto mb-2 opacity-30" />
            <p>All caught up!</p>
          </div>
        )}
      </div>

      <div className="mt-2 flex items-center justify-between border-t border-[var(--border-separator)] pt-2 text-[11.5px] text-[var(--text-secondary)]">
        <span className="inline-flex items-center gap-1">
          <Sparkles size={12} className="text-[var(--palette-purple)]" /> Ready
        </span>
        <span>↑/↓ navigate · Enter open</span>
      </div>
      </div>
    </div>
  );
};
