import React from "react";
import { Calendar, Clock, Mail, Sparkles } from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { formatRelativeTime, getGreeting } from "../lib/format";

export const MinimalHome: React.FC = () => {
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const threads = useAppStore((s) => s.threads);
  const calendarEvents = useAppStore((s) => s.calendarEvents);
  const openThread = useAppStore((s) => s.openThread);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const setRightPaneMode = useAppStore((s) => s.setRightPaneMode);

  const firstName = accounts[0]?.displayName?.split(" ")[0] ?? "there";
  const unreadCount = threads.filter((t) => !t.isRead).length;
  const waitingThreads = threads.filter((t) => t.labelKeys.includes("followup"));
  const todayStart = new Date();
  todayStart.setHours(0, 0, 0, 0);
  const todayEnd = todayStart.getTime() + 86_400_000;
  const todayMeetings = calendarEvents.filter(
    (e) => e.startAt >= todayStart.getTime() && e.startAt < todayEnd
  );

  // Group threads by triageGroup
  const groups = threads.reduce<Record<string, typeof threads>>((acc, t) => {
    const g = t.triageGroup ?? "primary";
    (acc[g] ||= []).push(t);
    return acc;
  }, {});

  return (
    <div
      className="flex-1 overflow-y-auto rounded-[10px] border border-[var(--border-edge)]"
      style={{ backgroundColor: "var(--surface-list)" }}
    >
      <div className="mx-auto max-w-[760px] px-10 py-11">
        {settings.appearance.minimalShowGreeting && (
          <div className="mb-8 flex items-end justify-between">
            <div>
              <h1 className="font-editorial text-[32px] leading-tight text-[var(--text-primary)]">
                {getGreeting()}, {firstName}
              </h1>
              <p className="mt-1 text-[13.5px] text-[var(--text-secondary)]">
                {unreadCount} unread {unreadCount === 1 ? "message" : "messages"} across {accounts.length} accounts today.
              </p>
            </div>
            <button
              type="button"
              onClick={() => setRightPaneMode("ai")}
              className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-3.5 py-1.5 text-[12.5px] font-medium text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)] transition-colors"
            >
              <Sparkles size={14} className="text-[var(--palette-purple)]" />
              <span>Brief me</span>
            </button>
          </div>
        )}

        {settings.appearance.minimalShowDontForget && (todayMeetings.length > 0 || waitingThreads.length > 0) && (
          <div
            className="mb-7 rounded-[14px] border border-[var(--border-separator)] p-4"
            style={{ backgroundColor: "var(--surface-settings-card)" }}
          >
            <div className="mb-3 text-[12px] font-semibold uppercase tracking-wider text-[var(--text-secondary)]">
              Don't forget
            </div>
            <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
              {todayMeetings.slice(0, 2).map((ev) => (
                <button
                  key={ev.id}
                  type="button"
                  onClick={() => setActiveView("calendar")}
                  className="flex items-start gap-2.5 rounded-[10px] p-2.5 text-left hover:bg-[var(--fill-hover)] transition-colors"
                >
                  <Calendar size={16} className="mt-0.5 shrink-0 text-[var(--palette-blue)]" />
                  <div className="min-w-0">
                    <div className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                      {ev.title}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-secondary)]">
                      {new Date(ev.startAt).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })}
                      {ev.location ? ` · ${ev.location}` : ""}
                    </div>
                  </div>
                </button>
              ))}
              {waitingThreads.slice(0, 2).map((t) => (
                <button
                  key={t.id}
                  type="button"
                  onClick={() => void openThread(t.id)}
                  className="flex items-start gap-2.5 rounded-[10px] p-2.5 text-left hover:bg-[var(--fill-hover)] transition-colors"
                >
                  <Clock size={16} className="mt-0.5 shrink-0 text-[var(--palette-orange)]" />
                  <div className="min-w-0">
                    <div className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                      {t.subject}
                    </div>
                    <div className="text-[11.5px] text-[var(--text-secondary)]">
                      Waiting on {t.lastSender.name ?? t.lastSender.email}
                    </div>
                  </div>
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Categorized Triage Sections */}
        <div className="space-y-6">
          {Object.entries(groups).map(([groupKey, items]) => (
            <div key={groupKey}>
              <div className="mb-2 flex items-center gap-2">
                <span className="rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11.5px] font-semibold capitalize text-[var(--text-secondary)]">
                  {groupKey}
                </span>
                <span className="text-[11.5px] text-[var(--text-tertiary)]">{items.length}</span>
              </div>
              <div className="divide-y divide-[var(--border-separator)] rounded-[12px] border border-[var(--border-separator)] overflow-hidden">
                {items.map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => void openThread(t.id)}
                    className="flex w-full items-center justify-between gap-3 px-4 py-3 text-left hover:bg-[var(--fill-hover)] transition-colors"
                  >
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center gap-2">
                        {!t.isRead && <span className="h-2 w-2 rounded-full bg-[var(--accent)]" />}
                        <span className="text-[13px] font-semibold text-[var(--text-primary)] truncate">
                          {t.lastSender.name ?? t.lastSender.email}
                        </span>
                        <span className="text-[12.5px] text-[var(--text-secondary)] truncate">
                          {t.subject}
                        </span>
                      </div>
                      <p className="mt-0.5 truncate text-[12px] text-[var(--text-secondary)]">
                        {t.snippet}
                      </p>
                    </div>
                    <span className="shrink-0 text-[11.5px] tabular-nums text-[var(--text-tertiary)]">
                      {formatRelativeTime(t.lastMessageAt)}
                    </span>
                  </button>
                ))}
              </div>
            </div>
          ))}

          {threads.length === 0 && (
            <div className="py-16 text-center text-[var(--text-secondary)]">
              <Mail size={36} className="mx-auto mb-2 opacity-25" />
              <p className="text-[14px] font-medium">Inbox zero. Enjoy the calm.</p>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
