import React, { useEffect, useRef, useState } from "react";
import { Command, CornerDownLeft, Mail, Search, Settings, Sparkles } from "lucide-react";
import type { CommandPaletteItem } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { transport } from "../lib/transport";

export const SearchPalette: React.FC = () => {
  const open = useAppStore((s) => s.modals.searchPaletteOpen);
  const setSearchPaletteOpen = useAppStore((s) => s.setSearchPaletteOpen);
  const openCompose = useAppStore((s) => s.openCompose);
  const openSettings = useAppStore((s) => s.openSettings);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const setRightPaneMode = useAppStore((s) => s.setRightPaneMode);
  const openThread = useAppStore((s) => s.openThread);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);

  const [query, setQuery] = useState("");
  const [items, setItems] = useState<CommandPaletteItem[]>([]);
  const [activeIndex, setActiveIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (!open) return;
    setQuery("");
    setActiveIndex(0);
    window.setTimeout(() => inputRef.current?.focus(), 10);
  }, [open]);

  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    transport
      .commandPaletteSearch(query)
      .then((res) => {
        if (!cancelled) {
          setItems(res);
          setActiveIndex(0);
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [open, query]);

  if (!open) return null;

  const execute = (item: CommandPaletteItem) => {
    setSearchPaletteOpen(false);
    if (item.id === "cmd:compose") openCompose();
    else if (item.id === "cmd:ask_ai") {
      setActiveView("mail");
      setRightPaneMode("ai");
    } else if (item.id === "cmd:settings") openSettings();
    else if (item.id === "cmd:add_account") openAddAccount();
    else if (item.id === "cmd:tour") setOnboardingOpen(true);
    else if (item.id === "cmd:view:calendar") setActiveView("calendar");
    else if (item.id === "cmd:view:contacts") setActiveView("contacts");
    else if (item.id === "cmd:view:notes") setActiveView("notes");
    else if (item.id === "cmd:view:bookmarks") setActiveView("bookmarks");
    else if (item.id.startsWith("thread:")) {
      setActiveView("mail");
      void openThread(item.id.slice(7));
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-start justify-center pt-[14vh] px-4"
      style={{ backgroundColor: "var(--scrim-modal)" }}
      onClick={() => setSearchPaletteOpen(false)}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Command and Search Palette"
        onClick={(e) => e.stopPropagation()}
        style={{
          backgroundColor: "var(--surface-palette)",
          boxShadow: "var(--shadow-modal)",
        }}
        className="animate-modal-in w-full max-w-[600px] overflow-hidden rounded-[14px] border border-[var(--border-strong)]"
      >
        <div className="flex h-[48px] items-center gap-3 border-b border-[var(--border-separator)] px-4">
          <Search size={16} className="text-[var(--text-secondary)] shrink-0" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "ArrowDown") {
                e.preventDefault();
                setActiveIndex((i) => Math.min(items.length - 1, i + 1));
              } else if (e.key === "ArrowUp") {
                e.preventDefault();
                setActiveIndex((i) => Math.max(0, i - 1));
              } else if (e.key === "Enter" && items[activeIndex]) {
                e.preventDefault();
                execute(items[activeIndex]);
              } else if (e.key === "Escape") {
                e.preventDefault();
                setSearchPaletteOpen(false);
              }
            }}
            placeholder="Search mail, commands, views, or settings…"
            className="w-full bg-transparent text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
          />
          <kbd className="rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold text-[var(--text-secondary)]">
            ESC
          </kbd>
        </div>

        <div className="max-h-[360px] overflow-y-auto p-1.5">
          {items.length === 0 ? (
            <div className="py-10 text-center text-[13px] text-[var(--text-secondary)]">
              No matching commands or messages.
            </div>
          ) : (
            items.map((item, idx) => {
              const active = idx === activeIndex;
              return (
                <button
                  key={item.id}
                  type="button"
                  onMouseEnter={() => setActiveIndex(idx)}
                  onClick={() => execute(item)}
                  className={cn(
                    "flex w-full items-center justify-between gap-3 rounded-[9px] px-3 py-2 text-left transition-colors",
                    active ? "bg-[var(--fill-selected)]" : "hover:bg-[var(--fill-hover)]"
                  )}
                >
                  <div className="flex items-center gap-2.5 min-w-0">
                    <span className="inline-flex h-[26px] w-[26px] shrink-0 items-center justify-center rounded-[7px] bg-[var(--fill-pill)] text-[var(--text-secondary)]">
                      {item.kind === "thread" ? (
                        <Mail size={13} />
                      ) : item.id.includes("ai") ? (
                        <Sparkles size={13} className="text-[var(--palette-purple)]" />
                      ) : item.id.includes("settings") ? (
                        <Settings size={13} />
                      ) : (
                        <Command size={13} />
                      )}
                    </span>
                    <div className="min-w-0">
                      <div className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                        {item.title}
                      </div>
                      {item.subtitle && (
                        <div className="truncate text-[11.5px] text-[var(--text-secondary)]">
                          {item.subtitle}
                        </div>
                      )}
                    </div>
                  </div>
                  {item.shortcut ? (
                    <kbd className="shrink-0 rounded-[5px] bg-[var(--fill-pill)] px-1.5 py-0.5 text-[10.5px] font-semibold text-[var(--text-secondary)]">
                      {item.shortcut}
                    </kbd>
                  ) : (
                    active && <CornerDownLeft size={13} className="shrink-0 text-[var(--text-tertiary)]" />
                  )}
                </button>
              );
            })
          )}
        </div>
      </div>
    </div>
  );
};
