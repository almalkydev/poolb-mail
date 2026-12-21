import type { ShortcutAction, ShortcutPreset } from "./bindings";

export const SHORTCUT_PRESET_DEFAULTS: Record<ShortcutPreset, Record<ShortcutAction, string>> = {
  poolb: {
    new_message: "Ctrl+N",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "Delete",
    toggle_read: "U",
    toggle_star: "S",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "Ctrl+K",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  apple_mail: {
    new_message: "Ctrl+N",
    reply: "Ctrl+R",
    reply_all: "Ctrl+Shift+R",
    forward: "Ctrl+Shift+F",
    send: "Ctrl+Shift+D",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "Ctrl+Shift+E",
    delete: "Delete",
    toggle_read: "Ctrl+Shift+U",
    toggle_star: "Ctrl+Shift+L",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "Ctrl+Shift+J",
    next_message: "ArrowDown",
    previous_message: "ArrowUp",
    go_to_inbox: "Ctrl+1",
    go_to_sent: "Ctrl+2",
    go_to_drafts: "Ctrl+3",
    search_palette: "Ctrl+Alt+F",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  gmail: {
    new_message: "C",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "#",
    toggle_read: "Shift+U",
    toggle_star: "S",
    snooze: "B",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "/",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
  superhuman: {
    new_message: "C",
    reply: "R",
    reply_all: "A",
    forward: "F",
    send: "Ctrl+Enter",
    attach_files: "Ctrl+Shift+A",
    write_with_ai: "Ctrl+Shift+J",
    archive: "E",
    delete: "#",
    toggle_read: "U",
    toggle_star: "S",
    snooze: "H",
    move_to_folder: "V",
    labels: "L",
    mark_junk: "!",
    next_message: "J",
    previous_message: "K",
    go_to_inbox: "G I",
    go_to_sent: "G T",
    go_to_drafts: "G D",
    search_palette: "/",
    find_in_message: "Ctrl+F",
    toggle_ask_ai: "Ctrl+J",
    refresh_sync: "Ctrl+Shift+N",
  },
};

export function resolveBindings(
  preset: ShortcutPreset,
  custom: Partial<Record<ShortcutAction, string>>
): Record<ShortcutAction, string> {
  return { ...SHORTCUT_PRESET_DEFAULTS[preset], ...custom };
}

export function eventToCombo(e: KeyboardEvent): string {
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey && e.key.length > 1) parts.push("Shift");
  else if (e.shiftKey && (e.ctrlKey || e.altKey || e.metaKey)) parts.push("Shift");

  const k = e.key.length === 1 ? e.key.toUpperCase() : e.key;
  parts.push(k);
  return parts.join("+");
}

export function isEditableTarget(el: EventTarget | null): boolean {
  if (!(el instanceof HTMLElement)) return false;
  const tag = el.tagName;
  return tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT" || el.isContentEditable;
}
