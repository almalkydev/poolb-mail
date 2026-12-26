import React, { useEffect, useState } from "react";
import { Archive, CheckCheck, Clock, Mail, Sparkles, SquarePen, Undo2, X } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { formatRelativeTime } from "../lib/format";
import { PoolbLogo, PoolbWordmark, SparkleIcon } from "./BrandMark";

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

/** Auxiliary Route `?window=notch`: Top-center translucent Notch Actions HUD. */
export const NotchHud: React.FC = () => {
  const threads = useAppStore((s) => s.threads);
  const runBatchAction = useAppStore((s) => s.runBatchAction);
  const [expanded, setExpanded] = useState(false);
  const [aiQuery, setAiQuery] = useState("");
  const unread = threads.filter((t) => !t.isRead);
  const top = unread[0];

  return (
    <div className="flex h-screen w-screen items-start justify-center bg-transparent pt-2">
      <div
        onMouseEnter={() => setExpanded(true)}
        onMouseLeave={() => setExpanded(false)}
        style={{
          backgroundColor: "rgba(18, 18, 20, 0.92)",
          backdropFilter: "blur(18px)",
          boxShadow: "0 12px 36px rgba(0,0,0,0.55), 0 0 0 1px rgba(255,255,255,0.12)",
          transition: "all 280ms var(--ease-spring-smooth)",
        }}
        className={
          expanded
            ? "w-[360px] rounded-[20px] p-3.5 text-white"
            : "flex h-[34px] items-center gap-2 rounded-full px-3.5 text-white cursor-pointer"
        }
      >
        <div className="flex items-center justify-between gap-2">
          <div className="flex items-center gap-2">
            <PoolbLogo size={20} variant="app-icon" />
            {unread.length > 0 ? (
              <span className="text-[12px] font-semibold">{`${unread.length} unread`}</span>
            ) : (
              <PoolbWordmark size={14} color="#FFFFFF" />
            )}
          </div>
          {expanded && (
            <span className="text-[11px] text-white/50">Notch HUD</span>
          )}
        </div>

        {expanded && (
          <div className="mt-3 space-y-2.5">
            {top ? (
              <div className="rounded-[12px] bg-white/8 p-2.5">
                <div className="flex items-center justify-between text-[12px] font-semibold">
                  <span className="truncate">{top.lastSender.name ?? top.lastSender.email}</span>
                  <span className="text-[10.5px] text-white/50">
                    {formatRelativeTime(top.lastMessageAt)}
                  </span>
                </div>
                <div className="mt-0.5 truncate text-[12px] text-white/80">{top.subject}</div>
                <div className="mt-2 flex items-center gap-1.5">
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
                </div>
              </div>
            ) : (
              <div className="py-3 text-center text-[12px] text-white/55">
                All caught up! Drop files here to compose.
              </div>
            )}

            <div className="flex items-center gap-1.5 rounded-full bg-white/10 px-3 py-1.5">
              <SparkleIcon size={12} className="text-[#BF5AF2]" />
              <input
                type="text"
                value={aiQuery}
                onChange={(e) => setAiQuery(e.target.value)}
                placeholder="Quick Ask AI…"
                className="flex-1 bg-transparent text-[12px] text-white placeholder:text-white/40 focus:outline-none"
              />
            </div>
          </div>
        )}
      </div>
    </div>
  );
};

/** Auxiliary Route `?window=tray`: Compact System Tray / Menu Bar unread popup. */
export const TrayPopup: React.FC = () => {
  const threads = useAppStore((s) => s.threads);
  const openThread = useAppStore((s) => s.openThread);
  const markAllAsRead = useAppStore((s) => s.markAllAsRead);
  const unread = threads.filter((t) => !t.isRead);
  const waiting = unread.filter((t) => t.category === "primary");
  const fyi = unread.filter((t) => t.category !== "primary");

  return (
    <div
      className="flex h-screen w-screen flex-col overflow-hidden p-3 text-[var(--text-primary)]"
      style={{ backgroundColor: "var(--surface-popover)" }}
    >
      <div className="flex items-center justify-between pb-2.5 border-b border-[var(--border-separator)]">
        <div className="flex items-center gap-2">
          <PoolbLogo size={22} variant="app-icon" />
          <PoolbWordmark size={15} />
          {unread.length > 0 && (
            <span className="rounded-full bg-[var(--palette-red)] px-1.5 text-[10.5px] font-bold text-white">
              {unread.length}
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
            onClick={() => window.open("/", "_blank")}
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
                  onClick={() => void openThread(t.id)}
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
                  onClick={() => void openThread(t.id)}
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
  );
};
