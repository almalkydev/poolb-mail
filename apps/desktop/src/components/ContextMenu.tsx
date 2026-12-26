import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  CheckCheck,
  Clipboard,
  Copy,
  RefreshCw,
  Scissors,
  Search,
  Settings,
  SquarePen,
  TextSelect,
} from "lucide-react";
import { cn } from "../lib/cn";

export type ContextMenuItem =
  | {
      kind?: "item";
      id: string;
      label: string;
      icon?: React.ReactNode;
      shortcut?: string;
      danger?: boolean;
      disabled?: boolean;
      onSelect: () => void;
    }
  | {
      kind: "separator";
      id: string;
    }
  | {
      kind: "header";
      id: string;
      label: string;
    };

interface ContextMenuState {
  x: number;
  y: number;
  items: ContextMenuItem[];
}

type Listener = (state: ContextMenuState | null) => void;
const listeners = new Set<Listener>();
let currentState: ContextMenuState | null = null;

function publish(next: ContextMenuState | null) {
  currentState = next;
  listeners.forEach((fn) => fn(next));
}

/** Opens the universal Poolb context menu at a mouse event's viewport position. */
export function openContextMenu(
  e: React.MouseEvent | MouseEvent,
  items: ContextMenuItem[]
) {
  e.preventDefault();
  e.stopPropagation();
  if (items.length === 0) {
    publish(null);
    return;
  }
  publish({ x: e.clientX, y: e.clientY, items });
}

/** Opens the universal Poolb context menu at explicit viewport coordinates (e.g. from an iframe). */
export function openContextMenuAt(x: number, y: number, items: ContextMenuItem[]) {
  if (items.length === 0) {
    publish(null);
    return;
  }
  publish({ x, y, items });
}

/** Closes any open context menu immediately. */
export function closeContextMenu() {
  if (currentState !== null) {
    publish(null);
  }
}

/**
 * Global fallback context menu handler mounted on `document` in `App.tsx`.
 * Guarantees Edge/WebView2's native browser menu ("Back / Refresh / Save as / Print / More tools")
 * NEVER appears anywhere in Poolb Mail.
 */
export function handleGlobalFallbackContextMenu(
  e: MouseEvent,
  appActions: {
    compose: () => void;
    markAllRead: () => void;
    syncNow: () => void;
    openSearch: () => void;
    openSettings: () => void;
  }
) {
  if (e.defaultPrevented) return;
  e.preventDefault();

  const target = e.target as HTMLElement | null;
  const editable =
    target instanceof HTMLInputElement ||
    target instanceof HTMLTextAreaElement ||
    Boolean(target?.isContentEditable);

  const selectedText = window.getSelection()?.toString() ?? "";

  if (editable && target) {
    const isInput =
      target instanceof HTMLInputElement || target instanceof HTMLTextAreaElement;
    const hasSelection = isInput
      ? (target.selectionStart ?? 0) !== (target.selectionEnd ?? 0)
      : selectedText.length > 0;
    const items: ContextMenuItem[] = [
      {
        id: "edit-cut",
        label: "Cut",
        icon: <Scissors size={13.5} />,
        shortcut: "Ctrl+X",
        disabled: !hasSelection,
        onSelect: () => {
          target.focus();
          document.execCommand("cut");
        },
      },
      {
        id: "edit-copy",
        label: "Copy",
        icon: <Copy size={13.5} />,
        shortcut: "Ctrl+C",
        disabled: !hasSelection,
        onSelect: () => {
          if (isInput && target.selectionStart != null && target.selectionEnd != null) {
            const text = target.value.slice(target.selectionStart, target.selectionEnd);
            void navigator.clipboard?.writeText(text);
          } else if (selectedText) {
            void navigator.clipboard?.writeText(selectedText);
          }
        },
      },
      {
        id: "edit-paste",
        label: "Paste",
        icon: <Clipboard size={13.5} />,
        shortcut: "Ctrl+V",
        onSelect: () => {
          void navigator.clipboard
            ?.readText()
            .then((clip) => {
              if (!clip) return;
              target.focus();
              if (isInput) {
                const start = target.selectionStart ?? target.value.length;
                const end = target.selectionEnd ?? start;
                const nativeSetter = Object.getOwnPropertyDescriptor(
                  target instanceof HTMLTextAreaElement
                    ? HTMLTextAreaElement.prototype
                    : HTMLInputElement.prototype,
                  "value"
                )?.set;
                const next =
                  target.value.slice(0, start) + clip + target.value.slice(end);
                nativeSetter?.call(target, next);
                target.setSelectionRange(start + clip.length, start + clip.length);
                target.dispatchEvent(new Event("input", { bubbles: true }));
              } else {
                document.execCommand("insertText", false, clip);
              }
            })
            .catch(() => {
              target.focus();
              document.execCommand("paste");
            });
        },
      },
      { kind: "separator", id: "sep-edit" },
      {
        id: "edit-select-all",
        label: "Select All",
        icon: <TextSelect size={13.5} />,
        shortcut: "Ctrl+A",
        onSelect: () => {
          target.focus();
          if (isInput) target.select();
          else document.execCommand("selectAll");
        },
      },
    ];
    openContextMenuAt(e.clientX, e.clientY, items);
    return;
  }

  const items: ContextMenuItem[] = [];
  if (selectedText.trim().length > 0) {
    items.push(
      {
        id: "copy-sel",
        label: "Copy",
        icon: <Copy size={13.5} />,
        shortcut: "Ctrl+C",
        onSelect: () => {
          void navigator.clipboard?.writeText(selectedText);
        },
      },
      { kind: "separator", id: "sep-sel" }
    );
  }

  items.push(
    {
      id: "app-compose",
      label: "New Email",
      icon: <SquarePen size={13.5} />,
      shortcut: "Ctrl+N",
      onSelect: appActions.compose,
    },
    {
      id: "app-mark-all-read",
      label: "Mark All as Read",
      icon: <CheckCheck size={13.5} />,
      onSelect: appActions.markAllRead,
    },
    {
      id: "app-sync",
      label: "Sync Mail Now",
      icon: <RefreshCw size={13.5} />,
      onSelect: appActions.syncNow,
    },
    { kind: "separator", id: "sep-app" },
    {
      id: "app-search",
      label: "Search Poolb",
      icon: <Search size={13.5} />,
      shortcut: "Ctrl+K",
      onSelect: appActions.openSearch,
    },
    {
      id: "app-settings",
      label: "Settings",
      icon: <Settings size={13.5} />,
      shortcut: "Ctrl+,",
      onSelect: appActions.openSettings,
    }
  );

  openContextMenuAt(e.clientX, e.clientY, items);
}

/** Root portal-like renderer for the active universal Poolb Context Menu. */
export const GlobalContextMenu: React.FC = () => {
  const [menu, setMenu] = useState<ContextMenuState | null>(currentState);
  const [pos, setPos] = useState<{ left: number; top: number }>({ left: 0, top: 0 });
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    listeners.add(setMenu);
    return () => {
      listeners.delete(setMenu);
    };
  }, []);

  useLayoutEffect(() => {
    if (!menu) return;
    const el = menuRef.current;
    const vw = window.innerWidth;
    const vh = window.innerHeight;
    const rect = el?.getBoundingClientRect();
    const w = rect?.width ?? 216;
    const h = rect?.height ?? 240;
    const pad = 8;

    const left = Math.max(pad, Math.min(menu.x, vw - w - pad));
    const top = Math.max(pad, Math.min(menu.y, vh - h - pad));
    setPos({ left, top });
  }, [menu]);

  useEffect(() => {
    if (!menu) return;
    const onMouseDown = (e: MouseEvent) => {
      if (menuRef.current && !menuRef.current.contains(e.target as Node)) {
        closeContextMenu();
      }
    };
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        closeContextMenu();
      }
    };
    const onScrollOrBlur = () => closeContextMenu();

    window.addEventListener("mousedown", onMouseDown, true);
    window.addEventListener("keydown", onKeyDown, true);
    window.addEventListener("blur", onScrollOrBlur);
    window.addEventListener("resize", onScrollOrBlur);
    return () => {
      window.removeEventListener("mousedown", onMouseDown, true);
      window.removeEventListener("keydown", onKeyDown, true);
      window.removeEventListener("blur", onScrollOrBlur);
      window.removeEventListener("resize", onScrollOrBlur);
    };
  }, [menu]);

  if (!menu) return null;

  return (
    <div
      ref={menuRef}
      role="menu"
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      style={{
        left: pos.left,
        top: pos.top,
        backgroundColor: "var(--surface-popover)",
        boxShadow: "var(--shadow-popover)",
      }}
      className="animate-popover-in fixed z-[200] min-w-[208px] max-w-[260px] rounded-[12px] border border-[var(--border-strong)] p-1 select-none"
    >
      {menu.items.map((item) => {
        if (item.kind === "separator") {
          return (
            <div
              key={item.id}
              className="my-1 h-[1px] bg-[var(--border-separator)]"
            />
          );
        }
        if (item.kind === "header") {
          return (
            <div
              key={item.id}
              className="px-2.5 py-1 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] truncate"
            >
              {item.label}
            </div>
          );
        }
        return (
          <button
            key={item.id}
            type="button"
            role="menuitem"
            disabled={item.disabled}
            onClick={() => {
              if (item.disabled) return;
              closeContextMenu();
              item.onSelect();
            }}
            className={cn(
              "flex w-full items-center justify-between gap-3 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] font-medium transition-colors",
              item.disabled
                ? "opacity-40 cursor-default text-[var(--text-tertiary)]"
                : item.danger
                  ? "text-[#FF453A] hover:bg-[#FF453A]/15"
                  : "text-[var(--text-primary)] hover:bg-[var(--fill-hover)]"
            )}
          >
            <span className="flex min-w-0 items-center gap-2 truncate">
              {item.icon && (
                <span
                  className={cn(
                    "shrink-0",
                    item.danger ? "text-[#FF453A]" : "text-[var(--text-secondary)]"
                  )}
                >
                  {item.icon}
                </span>
              )}
              <span className="truncate">{item.label}</span>
            </span>
            {item.shortcut && (
              <span className="shrink-0 text-[10.5px] text-[var(--text-tertiary)] font-normal">
                {item.shortcut}
              </span>
            )}
          </button>
        );
      })}
    </div>
  );
};
