import type { LabelColor, MailCategory, Thread } from "./bindings";

export const AVATAR_PALETTE = [
  "#0A84FF",
  "#BF5AF2",
  "#FF375F",
  "#FF9F0A",
  "#40C8E0",
  "#5E5CE6",
  "#30D158",
  "#FF453A",
  "#64D2FF",
  "#AC8E68",
] as const;

export const LABEL_COLOR_HEX: Record<LabelColor, string> = {
  coral: "#E8564A",
  orange: "#ED731A",
  amber: "#D69900",
  green: "#339E4D",
  teal: "#0D999E",
  blue: "#2973EB",
  indigo: "#5B5CE6",
  violet: "#8C52DB",
  rose: "#E33D6B",
  slate: "#7C8594",
};

const CATEGORY_TO_BUILTIN_LABEL: Partial<Record<MailCategory, string>> = {
  updates: "cat:updates",
  receipts: "cat:receipts",
  promotions: "cat:promotions",
  security: "cat:security",
  social: "cat:social",
  newsletters: "cat:newsletters",
  waiting_for_reply: "followup",
};

/** Returns explicit thread labels plus the built-in category label for non-primary emails. */
export function getThreadEffectiveLabelKeys(
  thread: Pick<Thread, "labelKeys" | "category" | "followUpAt">
): string[] {
  const out = [...thread.labelKeys];
  const catLbl = CATEGORY_TO_BUILTIN_LABEL[thread.category];
  if (catLbl && !out.includes(catLbl)) {
    out.push(catLbl);
  }
  if (thread.followUpAt && !out.includes("followup")) {
    out.push("followup");
  }
  return out;
}

export function hashColor(input: string): string {
  let h = 2166136261;
  for (let i = 0; i < input.length; i++) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return AVATAR_PALETTE[Math.abs(h) % AVATAR_PALETTE.length];
}

export function getInitials(nameOrEmail: string): string {
  const clean = nameOrEmail.trim();
  if (!clean) return "?";
  const parts = clean.split(/[\s@._-]+/).filter(Boolean);
  if (parts.length >= 2) {
    return (parts[0][0] + parts[1][0]).toUpperCase();
  }
  return clean.slice(0, 2).toUpperCase();
}

export function formatRelativeTime(timestampMs: number, now = Date.now()): string {
  const diffSec = Math.max(0, Math.floor((now - timestampMs) / 1000));
  if (diffSec < 45) return "just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin < 60) return `${diffMin}m`;
  const diffHr = Math.floor(diffMin / 60);
  const d = new Date(timestampMs);
  const today = new Date(now);
  if (
    d.getFullYear() === today.getFullYear() &&
    d.getMonth() === today.getMonth() &&
    d.getDate() === today.getDate()
  ) {
    return d.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  }
  if (diffHr < 48) return "Yesterday";
  if (diffHr < 24 * 6) {
    return d.toLocaleDateString([], { weekday: "short" });
  }
  if (d.getFullYear() === today.getFullYear()) {
    return d.toLocaleDateString([], { month: "short", day: "numeric" });
  }
  return d.toLocaleDateString([], { month: "short", day: "numeric", year: "2-digit" });
}

export function formatSyncAgo(timestampMs: number | null, now = Date.now()): string {
  if (!timestampMs) return "Not synced yet";
  const diffSec = Math.max(0, Math.floor((now - timestampMs) / 1000));
  if (diffSec < 45) return "Updated just now";
  const diffMin = Math.floor(diffSec / 60);
  if (diffMin === 1) return "Updated 1 minute ago";
  if (diffMin < 60) return `Updated ${diffMin} minutes ago`;
  const diffHr = Math.floor(diffMin / 60);
  if (diffHr === 1) return "Updated 1 hour ago";
  return `Updated ${diffHr} hours ago`;
}

export function formatDateBucket(timestampMs: number, now = Date.now()): string {
  const d = new Date(timestampMs);
  const today = new Date(now);
  const startOfToday = new Date(today.getFullYear(), today.getMonth(), today.getDate()).getTime();
  const startOfYesterday = startOfToday - 86_400_000;
  const startOfWeek = startOfToday - today.getDay() * 86_400_000;
  const startOfLastWeek = startOfWeek - 7 * 86_400_000;

  if (timestampMs >= startOfToday) return "Today";
  if (timestampMs >= startOfYesterday) return "Yesterday";
  if (timestampMs >= startOfWeek) return "This Week";
  if (timestampMs >= startOfLastWeek) return "Last Week";
  if (d.getFullYear() === today.getFullYear() && d.getMonth() === today.getMonth()) {
    return "Earlier This Month";
  }
  return d.toLocaleDateString([], { month: "long", year: "numeric" });
}

export function formatBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function getGreeting(): string {
  const hr = new Date().getHours();
  if (hr < 12) return "Good morning";
  if (hr < 18) return "Good afternoon";
  return "Good evening";
}

/** WCAG 2.1 relative luminance & contrast ratio helpers for Per-Surface Readability audit. */
export function parseHexRgb(hex: string): [number, number, number] | null {
  const clean = hex.replace("#", "").trim();
  if (clean.length === 3) {
    return [
      parseInt(clean[0] + clean[0], 16),
      parseInt(clean[1] + clean[1], 16),
      parseInt(clean[2] + clean[2], 16),
    ];
  }
  if (clean.length === 6) {
    return [
      parseInt(clean.slice(0, 2), 16),
      parseInt(clean.slice(2, 4), 16),
      parseInt(clean.slice(4, 6), 16),
    ];
  }
  return null;
}

export function relativeLuminance(hex: string): number {
  const rgb = parseHexRgb(hex);
  if (!rgb) return 0;
  const [r, g, b] = rgb.map((c) => {
    const s = c / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrastRatio(hex1: string, hex2: string): number {
  const l1 = relativeLuminance(hex1);
  const l2 = relativeLuminance(hex2);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

export function pickReadableTextColor(bgHex: string): string {
  return contrastRatio(bgHex, "#FFFFFF") >= contrastRatio(bgHex, "#0A0A0A")
    ? "#FFFFFF"
    : "#0A0A0A";
}
