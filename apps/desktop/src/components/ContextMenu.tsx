import React, { useEffect, useLayoutEffect, useRef, useState } from "react";
import {
  Clipboard,
  Copy,
  Scissors,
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

export interface ContextMenuOptions {
  /**
   * "auto" anchors to compact buttons/pills/tabs (`width <= 360 && height <= 82`)
   * and falls back to cursor coordinates for large cards/bodies.
   */
  anchor?: "auto" | "element" | "cursor";
  placement?: "auto" | "bottom-start" | "bottom-end" | "right-start" | "left-start";
}

interface AnchorRect {
  left: number;
  top: number;
  right: number;
  bottom: number;
  width: number;
  height: number;
}

interface ContextMenuState {
  id: number;
  x: number;
  y: number;
  anchorRect?: AnchorRect;
  placement: "auto" | "bottom-start" | "bottom-end" | "right-start" | "left-start";
  items: ContextMenuItem[];
}

type Listener = (state: ContextMenuState | null) => void;
const listeners = new Set<Listener>();
let currentState: ContextMenuState | null = null;
let activeAnchorEl: HTMLElement | null = null;
let menuSeq = 0;

function clearActiveAnchor() {
  if (activeAnchorEl) {
    activeAnchorEl.removeAttribute("data-context-active");
    activeAnchorEl = null;
  }
}

function publish(next: ContextMenuState | null, anchorEl?: HTMLElement | null) {
  clearActiveAnchor();
  if (next && anchorEl && anchorEl.isConnected) {
    activeAnchorEl = anchorEl;
    activeAnchorEl.setAttribute("data-context-active", "true");
  }
  currentState = next;
  listeners.forEach((fn) => fn(next));
}

/**
 * Opens the universal Poolb context menu.
 * Automatically aligns cleanly to clicked buttons, pills, tabs, and rail icons
 * instead of floating at arbitrary cursor coordinates, while keeping cursor-quadrant
 * positioning for large cards and email bodies.
 */
export function openContextMenu(
  e: React.MouseEvent | MouseEvent,
  items: ContextMenuItem[],
  options?: ContextMenuOptions
) {
  e.preventDefault();
  e.stopPropagation();
  if (items.length === 0) {
    publish(null);
    return;
  }

  const anchorMode = options?.anchor ?? "auto";
  const placement = options?.placement ?? "auto";
  const currentEl = (e.currentTarget as HTMLElement | null) ?? null;

  let anchorRect: AnchorRect | undefined;
  let highlightEl: HTMLElement | null = null;

  if (anchorMode !== "cursor" && currentEl && typeof currentEl.getBoundingClientRect === "function") {
    const r = currentEl.getBoundingClientRect();
    const isCompactButton =
      r.width > 0 &&
      r.height > 0 &&
      r.width <= 360 &&
      r.height <= 82;

    if (anchorMode === "element" || isCompactButton) {
      anchorRect = {
        left: r.left,
        top: r.top,
        right: r.right,
        bottom: r.bottom,
        width: r.width,
        height: r.height,
      };
      highlightEl = currentEl;
    }
  }

  publish(
    {
      id: ++menuSeq,
      x: e.clientX,
      y: e.clientY,
      anchorRect,
      placement,
      items,
    },
    highlightEl
  );
}

/** Opens the universal Poolb context menu at explicit viewport coordinates (e.g. from an iframe). */
export function openContextMenuAt(x: number, y: number, items: ContextMenuItem[]) {
  if (items.length === 0) {
    publish(null);
    return;
  }
  publish({ id: ++menuSeq, x, y, placement: "auto", items });
}

/** Closes any open context menu immediately. */
export function closeContextMenu() {
  if (currentState !== null || activeAnchorEl !== null) {
    publish(null);
  }
}

/**
 * Global fallback context menu handler mounted on `document` in `App.tsx`.
 * - ALWAYS prevents Edge/WebView2's native browser menu ("Back / Refresh / Save as / Print").
 * - Opens a clean Poolb menu ONLY on editable text inputs or when text is actively selected.
 * - Stays quiet on random empty background areas so right-click menus only appear on real items.
 */
export function handleGlobalFallbackContextMenu(e: MouseEvent) {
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

  if (selectedText.trim().length > 0) {
    openContextMenuAt(e.clientX, e.clientY, [
      {
        id: "copy-sel",
        label: "Copy",
        icon: <Copy size={13.5} />,
        shortcut: "Ctrl+C",
        onSelect: () => {
          void navigator.clipboard?.writeText(selectedText);
        },
      },
    ]);
    return;
  }

  // Empty/non-actionable background: suppress browser menu quietly without popping up a random menu.
  closeContextMenu();
}

/** Root portal-like renderer for the active universal Poolb Context Menu. */
export const GlobalContextMenu: React.FC = () => {
  const [menu, setMenu] = useState<ContextMenuState | null>(currentState);
  const [pos, setPos] = useState<{
    left: number;
    top: number;
    origin: string;
    menuId: number;
  }>({ left: -9999, top: -9999, origin: "top left", menuId: -1 });
  const menuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    listeners.add(setMenu);
    return () => {
      listeners.delete(setMenu);
      clearActiveAnchor();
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
    const gap = 6;

    let left = menu.x;
    let top = menu.y;
    let origin = "top left";

    if (menu.anchorRect) {
      const a = menu.anchorRect;
      const effectivePlacement =
        menu.placement !== "auto"
          ? menu.placement
          : a.left < 96 && a.width <= 76
            ? "right-start"
            : a.right > vw - Math.max(w + pad, 240)
              ? "bottom-end"
              : "bottom-start";

      if (effectivePlacement === "right-start") {
        if (a.right + gap + w <= vw - pad) {
          left = a.right + gap;
          origin = "top left";
        } else {
          left = Math.max(pad, a.left - w - gap);
          origin = "top right";
        }
        if (a.top + h <= vh - pad) {
          top = a.top;
        } else {
          top = Math.max(pad, Math.min(vh - h - pad, a.bottom - h));
          origin = origin.replace("top", "bottom");
        }
      } else if (effectivePlacement === "left-start") {
        if (a.left - gap - w >= pad) {
          left = a.left - gap - w;
          origin = "top right";
        } else {
          left = Math.min(vw - w - pad, a.right + gap);
          origin = "top left";
        }
        top = Math.max(pad, Math.min(vh - h - pad, a.top));
      } else {
        // bottom-start or bottom-end: neatly aligned to button edge, flipping above if near bottom
        const alignRight =
          effectivePlacement === "bottom-end" || a.left + w > vw - pad;
        left = alignRight
          ? Math.max(pad, Math.min(vw - w - pad, a.right - w))
          : Math.max(pad, Math.min(vw - w - pad, a.left));

        const fitsBelow = a.bottom + gap + h <= vh - pad;
        const fitsAbove = a.top - gap - h >= pad;
        if (fitsBelow || !fitsAbove) {
          top = Math.max(pad, Math.min(vh - h - pad, a.bottom + gap));
          origin = alignRight ? "top right" : "top left";
        } else {
          top = Math.max(pad, a.top - gap - h);
          origin = alignRight ? "bottom right" : "bottom left";
        }
      }
    } else {
      // Large cards / reader body / text selection: crisp cursor-quadrant flipping
      const flipLeft = menu.x + w > vw - pad && menu.x - w >= pad;
      const flipUp = menu.y + h > vh - pad && menu.y - h >= pad;
      left = flipLeft
        ? Math.max(pad, menu.x - w)
        : Math.max(pad, Math.min(menu.x, vw - w - pad));
      top = flipUp
        ? Math.max(pad, menu.y - h)
        : Math.max(pad, Math.min(menu.y, vh - h - pad));
      origin = `${flipUp ? "bottom" : "top"} ${flipLeft ? "right" : "left"}`;
    }

    setPos({ left, top, origin, menuId: menu.id });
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

  const ready = pos.menuId === menu.id;

  return (
    <div
      key={menu.id}
      ref={menuRef}
      role="menu"
      onContextMenu={(e) => {
        e.preventDefault();
        e.stopPropagation();
      }}
      style={{
        left: pos.left,
        top: pos.top,
        transformOrigin: pos.origin,
        visibility: ready ? "visible" : "hidden",
        backgroundColor: "var(--surface-popover)",
        boxShadow: "var(--shadow-popover)",
      }}
      className={cn(
        "fixed z-[200] min-w-[208px] max-w-[260px] rounded-[12px] border border-[var(--border-strong)] p-1 select-none",
        ready && "animate-context-in"
      )}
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
