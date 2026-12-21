import React from "react";
import type {
  CalendarEvent,
  CalendarEventLook,
  Contact,
  ContactAddress,
  LabeledValue,
  RecurrenceFrequency,
  RecurrenceRule,
} from "../lib/bindings";
import { AVATAR_PALETTE, parseHexRgb } from "../lib/format";

// ============================================================================
// Calendar Color Palette & HSB Normalization (spec-ui.md §1.6)
// ============================================================================

export const CALENDAR_PALETTE = [
  "#0A84FF",
  "#BF5AF2",
  "#30D158",
  "#FF9F0A",
  "#40CBE0",
  "#FF375F",
  "#FFD60A",
  "#AC8E68",
] as const;

export const NOTE_TAG_COLORS: Record<string, { hex: string; label: string }> = {
  work: { hex: "#0A84FF", label: "Work" },
  personal: { hex: "#30D158", label: "Personal" },
  ideas: { hex: "#BF5AF2", label: "Ideas" },
  meeting: { hex: "#FF9F0A", label: "Meeting" },
  todo: { hex: "#FF375F", label: "To-Do" },
  reference: { hex: "#40CBE0", label: "Reference" },
  urgent: { hex: "#FF453A", label: "Urgent" },
  draft: { hex: "#AC8E68", label: "Draft" },
};

export function getTagColor(tag: string): string {
  const key = tag.trim().toLowerCase();
  if (NOTE_TAG_COLORS[key]) return NOTE_TAG_COLORS[key].hex;
  let h = 2166136261;
  for (let i = 0; i < key.length; i += 1) {
    h ^= key.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return AVATAR_PALETTE[Math.abs(h) % AVATAR_PALETTE.length];
}

/**
 * Normalize an arbitrary calendar hex color using the exact HSB curve from spec-ui.md §1.6:
 * sat = max(sat, 0.55) * 0.92 when sat > 0.12; brightness = clamp(v, 0.68, 0.95).
 */
export function normalizeCalendarColor(hex: string): string {
  const rgb = parseHexRgb(hex);
  if (!rgb) return CALENDAR_PALETTE[0];
  const r = rgb[0] / 255;
  const g = rgb[1] / 255;
  const b = rgb[2] / 255;
  const max = Math.max(r, g, b);
  const min = Math.min(r, g, b);
  const d = max - min;

  let h = 0;
  if (d !== 0) {
    if (max === r) h = ((g - b) / d + (g < b ? 6 : 0)) / 6;
    else if (max === g) h = ((b - r) / d + 2) / 6;
    else h = ((r - g) / d + 4) / 6;
  }

  let s = max === 0 ? 0 : d / max;
  let v = max;

  if (s > 0.12) {
    s = Math.min(1, Math.max(s, 0.55) * 0.92);
  }
  v = Math.min(0.95, Math.max(0.68, v));

  const i = Math.floor(h * 6);
  const f = h * 6 - i;
  const p = v * (1 - s);
  const q = v * (1 - f * s);
  const t = v * (1 - (1 - f) * s);

  let nr = 0;
  let ng = 0;
  let nb = 0;
  switch (i % 6) {
    case 0: nr = v; ng = t; nb = p; break;
    case 1: nr = q; ng = v; nb = p; break;
    case 2: nr = p; ng = v; nb = t; break;
    case 3: nr = p; ng = q; nb = v; break;
    case 4: nr = t; ng = p; nb = v; break;
    default: nr = v; ng = p; nb = q; break;
  }

  const toHex = (n: number) =>
    Math.round(Math.min(255, Math.max(0, n * 255)))
      .toString(16)
      .padStart(2, "0");
  return `#${toHex(nr)}${toHex(ng)}${toHex(nb)}`;
}

export function hexToRgba(hex: string, alpha: number): string {
  const rgb = parseHexRgb(hex);
  if (!rgb) return `rgba(10, 132, 255, ${alpha})`;
  return `rgba(${rgb[0]}, ${rgb[1]}, ${rgb[2]}, ${alpha})`;
}

export function makeAvatarGradient(seed: string): { background: string; baseHex: string } {
  let h = 2166136261;
  for (let i = 0; i < seed.length; i += 1) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  const baseHex = AVATAR_PALETTE[Math.abs(h) % AVATAR_PALETTE.length];
  const rgb = parseHexRgb(baseHex) ?? [10, 132, 255];
  const top = `rgb(${Math.min(255, rgb[0] + 28)}, ${Math.min(255, rgb[1] + 28)}, ${Math.min(255, rgb[2] + 28)})`;
  const bottom = `rgb(${Math.max(0, rgb[0] - 24)}, ${Math.max(0, rgb[1] - 24)}, ${Math.max(0, rgb[2] - 24)})`;
  return {
    baseHex,
    background: `linear-gradient(180deg, ${top} 0%, ${bottom} 100%)`,
  };
}

// ============================================================================
// Calendar Date, Timezone & Overlap Layout Helpers
// ============================================================================

export const MS_PER_MIN = 60_000;
export const MS_PER_HOUR = 3_600_000;
export const MS_PER_DAY = 86_400_000;

export function startOfDay(date: Date): Date {
  return new Date(date.getFullYear(), date.getMonth(), date.getDate(), 0, 0, 0, 0);
}

export function addDays(date: Date, days: number): Date {
  const d = new Date(date);
  d.setDate(d.getDate() + days);
  return d;
}

export function addMonths(date: Date, months: number): Date {
  const d = new Date(date);
  const targetMonth = d.getMonth() + months;
  d.setDate(1);
  d.setMonth(targetMonth);
  return d;
}

export function isSameDay(a: Date, b: Date): boolean {
  return (
    a.getFullYear() === b.getFullYear() &&
    a.getMonth() === b.getMonth() &&
    a.getDate() === b.getDate()
  );
}

/** Returns Sunday-based start of week (or Monday-based when mondayStart = true). */
export function startOfWeek(date: Date, mondayStart = false): Date {
  const d = startOfDay(date);
  const day = d.getDay();
  const offset = mondayStart ? (day === 0 ? -6 : 1 - day) : -day;
  return addDays(d, offset);
}

export function getIsoWeekNumber(date: Date): number {
  const target = new Date(Date.UTC(date.getFullYear(), date.getMonth(), date.getDate()));
  const dayNum = target.getUTCDay() || 7;
  target.setUTCDate(target.getUTCDate() + 4 - dayNum);
  const yearStart = new Date(Date.UTC(target.getUTCFullYear(), 0, 1));
  return Math.ceil(((target.getTime() - yearStart.getTime()) / MS_PER_DAY + 1) / 7);
}

export function buildMonthGrid(year: number, month: number, mondayStart = false): Date[] {
  const firstOfMonth = new Date(year, month, 1);
  const gridStart = startOfWeek(firstOfMonth, mondayStart);
  const days: Date[] = [];
  for (let i = 0; i < 42; i += 1) {
    days.push(addDays(gridStart, i));
  }
  return days;
}

export function formatHourLabel(hour24: number, ianaZone?: string): string {
  if (ianaZone) {
    try {
      const now = new Date();
      const ref = new Date(now.getFullYear(), now.getMonth(), now.getDate(), hour24, 0, 0);
      const parts = new Intl.DateTimeFormat("en-US", {
        hour: "numeric",
        hour12: true,
        timeZone: ianaZone,
      }).formatToParts(ref);
      const hr = parts.find((p) => p.type === "hour")?.value ?? "";
      const period = parts.find((p) => p.type === "dayPeriod")?.value?.toLowerCase() ?? "";
      return `${hr}${period}`;
    } catch {
      // Fall back to local formatting if timezone identifier is invalid.
    }
  }
  if (hour24 === 0) return "12 AM";
  if (hour24 < 12) return `${hour24} AM`;
  if (hour24 === 12) return "12 PM";
  return `${hour24 - 12} PM`;
}

export function formatTimeRange(startMs: number, endMs: number, allDay: boolean): string {
  if (allDay) return "All day";
  const fmt = (ms: number) =>
    new Date(ms).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
  return `${fmt(startMs)} – ${fmt(endMs)}`;
}

export function toLocalDateInput(ms: number): string {
  const d = new Date(ms);
  const yyyy = d.getFullYear();
  const mm = String(d.getMonth() + 1).padStart(2, "0");
  const dd = String(d.getDate()).padStart(2, "0");
  return `${yyyy}-${mm}-${dd}`;
}

export function toLocalTimeInput(ms: number): string {
  const d = new Date(ms);
  const hh = String(d.getHours()).padStart(2, "0");
  const mm = String(d.getMinutes()).padStart(2, "0");
  return `${hh}:${mm}`;
}

export function combineDateAndTime(dateStr: string, timeStr: string): number {
  const [y, m, d] = dateStr.split("-").map(Number);
  const [hh, mm] = timeStr.split(":").map(Number);
  if (!Number.isFinite(y) || !Number.isFinite(m) || !Number.isFinite(d)) {
    return Date.now();
  }
  return new Date(y, m - 1, d, Number.isFinite(hh) ? hh : 9, Number.isFinite(mm) ? mm : 0, 0, 0).getTime();
}

export function formatRecurrenceSummary(rule: RecurrenceRule | null): string | null {
  if (!rule) return null;
  const unitMap: Record<RecurrenceFrequency, string> = {
    daily: "day",
    weekly: "week",
    monthly: "month",
    yearly: "year",
  };
  const freqLabel =
    rule.interval <= 1
      ? rule.frequency.charAt(0).toUpperCase() + rule.frequency.slice(1)
      : `Every ${rule.interval} ${unitMap[rule.frequency]}s`;
  if (rule.count) return `${freqLabel}, ${rule.count} times`;
  if (rule.until) {
    return `${freqLabel} until ${new Date(rule.until).toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" })}`;
  }
  return freqLabel;
}

export interface PositionedDayEvent {
  event: CalendarEvent;
  topMin: number;
  durationMin: number;
  col: number;
  colCount: number;
}

/**
 * Compute side-by-side column slots for overlapping timed events within a single day.
 */
export function layoutDayEvents(events: CalendarEvent[], day: Date): PositionedDayEvent[] {
  const dayStart = startOfDay(day).getTime();
  const dayEnd = dayStart + MS_PER_DAY;

  const clipped = events
    .filter((e) => !e.allDay && e.endAt > dayStart && e.startAt < dayEnd)
    .map((event) => {
      const clampedStart = Math.max(event.startAt, dayStart);
      const clampedEnd = Math.min(event.endAt, dayEnd);
      const topMin = (clampedStart - dayStart) / MS_PER_MIN;
      const durationMin = Math.max(20, (clampedEnd - clampedStart) / MS_PER_MIN);
      return { event, topMin, durationMin, endMin: topMin + durationMin };
    })
    .sort((a, b) => a.topMin - b.topMin || b.durationMin - a.durationMin);

  const result: PositionedDayEvent[] = [];
  let cluster: typeof clipped = [];
  let clusterEnd = -1;

  const flushCluster = () => {
    if (cluster.length === 0) return;
    const colEnds: number[] = [];
    const assignments: Array<{ item: (typeof clipped)[number]; col: number }> = [];

    for (const item of cluster) {
      let col = colEnds.findIndex((end) => end <= item.topMin);
      if (col === -1) {
        col = colEnds.length;
        colEnds.push(item.endMin);
      } else {
        colEnds[col] = item.endMin;
      }
      assignments.push({ item, col });
    }
    const colCount = Math.max(1, colEnds.length);
    for (const { item, col } of assignments) {
      result.push({
        event: item.event,
        topMin: item.topMin,
        durationMin: item.durationMin,
        col,
        colCount,
      });
    }
    cluster = [];
    clusterEnd = -1;
  };

  for (const item of clipped) {
    if (cluster.length > 0 && item.topMin >= clusterEnd) {
      flushCluster();
    }
    cluster.push(item);
    clusterEnd = Math.max(clusterEnd, item.endMin);
  }
  flushCluster();
  return result;
}

// ============================================================================
// Natural-Language Calendar AI Parser (Interactive Approval Card Engine)
// ============================================================================

export interface ParsedCalendarProposal {
  action: "create" | "summary" | "free_slots";
  title?: string;
  startAt?: number;
  endAt?: number;
  allDay?: boolean;
  location?: string | null;
  attendees?: string[];
  look?: CalendarEventLook;
  summaryText: string;
}

const WEEKDAY_NAMES = [
  "sunday",
  "monday",
  "tuesday",
  "wednesday",
  "thursday",
  "friday",
  "saturday",
];
const WEEKDAY_SHORT = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

export function parseCalendarAssistantPrompt(
  prompt: string,
  events: CalendarEvent[],
  anchorDate: Date
): ParsedCalendarProposal {
  const raw = prompt.trim();
  const lower = raw.toLowerCase();
  const now = new Date();

  // 1. Schedule summary query
  if (
    /\b(what'?s on|my schedule|agenda|today'?s meetings|upcoming|busy)\b/i.test(lower) &&
    !/\b(schedule|book|create|add|set up|block|meet)\b/i.test(lower)
  ) {
    const targetDay = lower.includes("tomorrow")
      ? addDays(startOfDay(now), 1)
      : startOfDay(now);
    const dayStart = targetDay.getTime();
    const dayEnd = dayStart + MS_PER_DAY;
    const dayEvents = events
      .filter((e) => !e.isCancelled && e.endAt > dayStart && e.startAt < dayEnd)
      .sort((a, b) => a.startAt - b.startAt);
    const label = lower.includes("tomorrow") ? "tomorrow" : "today";
    if (dayEvents.length === 0) {
      return {
        action: "summary",
        summaryText: `Your calendar is completely clear ${label}. Would you like me to block focus time?`,
      };
    }
    const lines = dayEvents.map(
      (e) =>
        `• **${e.title}** — ${formatTimeRange(e.startAt, e.endAt, e.allDay)}${e.location ? ` (${e.location})` : ""}`
    );
    return {
      action: "summary",
      summaryText: `You have ${dayEvents.length} event${dayEvents.length === 1 ? "" : "s"} ${label}:\n${lines.join("\n")}`,
    };
  }

  // 2. Free slots finder
  if (/\b(free|open|available)\s*(time|slot|slots|window|hours)?\b/i.test(lower)) {
    const targetDay = lower.includes("tomorrow")
      ? addDays(startOfDay(now), 1)
      : lower.includes("today")
        ? startOfDay(now)
        : startOfDay(anchorDate);
    const dayStart = targetDay.getTime();
    const workStart = dayStart + 9 * MS_PER_HOUR;
    const workEnd = dayStart + 18 * MS_PER_HOUR;

    const busy = events
      .filter(
        (e) =>
          !e.isCancelled &&
          !e.allDay &&
          e.look !== "free" &&
          e.myRsvp !== "declined" &&
          e.endAt > workStart &&
          e.startAt < workEnd
      )
      .sort((a, b) => a.startAt - b.startAt);

    const gaps: Array<{ start: number; end: number }> = [];
    let cursor = workStart;
    for (const ev of busy) {
      if (ev.startAt > cursor + 29 * MS_PER_MIN) {
        gaps.push({ start: cursor, end: ev.startAt });
      }
      cursor = Math.max(cursor, ev.endAt);
    }
    if (workEnd > cursor + 29 * MS_PER_MIN) {
      gaps.push({ start: cursor, end: workEnd });
    }

    const dayLabel = targetDay.toLocaleDateString([], {
      weekday: "long",
      month: "short",
      day: "numeric",
    });
    if (gaps.length === 0) {
      return {
        action: "free_slots",
        summaryText: `${dayLabel} is fully booked between 9:00 AM and 6:00 PM.`,
      };
    }
    const gapLines = gaps.map(
      (g) => `• ${formatTimeRange(g.start, g.end, false)} (${Math.round((g.end - g.start) / MS_PER_MIN)} min)`
    );
    return {
      action: "free_slots",
      summaryText: `Open windows on **${dayLabel}** (9 AM – 6 PM):\n${gapLines.join("\n")}`,
    };
  }

  // 3. Natural language event scheduling / creation
  let targetDay = startOfDay(now);
  if (lower.includes("tomorrow")) {
    targetDay = addDays(startOfDay(now), 1);
  } else if (lower.includes("today")) {
    targetDay = startOfDay(now);
  } else {
    for (let i = 0; i < 7; i += 1) {
      const rx = new RegExp(`\\b(next\\s+)?(${WEEKDAY_NAMES[i]}|${WEEKDAY_SHORT[i]})\\b`, "i");
      const m = lower.match(rx);
      if (m) {
        const curDow = now.getDay();
        let diff = (i - curDow + 7) % 7;
        if (diff === 0 || m[1]) diff = diff === 0 ? 7 : diff;
        targetDay = addDays(startOfDay(now), diff);
        break;
      }
    }
  }

  // Parse time like "at 1pm", "2:30 pm", "14:00", "morning", "afternoon"
  let startHour = 10;
  let startMin = 0;
  const timeMatch = lower.match(/\b(?:at\s+)?(\d{1,2})(?::(\d{2}))?\s*(am|pm)\b/i);
  const time24Match = lower.match(/\b(?:at\s+)(\d{1,2}):(\d{2})\b/);
  if (timeMatch) {
    let hr = parseInt(timeMatch[1], 10);
    const min = timeMatch[2] ? parseInt(timeMatch[2], 10) : 0;
    const mer = timeMatch[3].toLowerCase();
    if (mer === "pm" && hr < 12) hr += 12;
    if (mer === "am" && hr === 12) hr = 0;
    startHour = hr;
    startMin = min;
  } else if (time24Match) {
    startHour = Math.min(23, parseInt(time24Match[1], 10));
    startMin = Math.min(59, parseInt(time24Match[2], 10));
  } else if (lower.includes("morning")) {
    startHour = 9;
  } else if (lower.includes("lunch") || lower.includes("noon")) {
    startHour = 12;
  } else if (lower.includes("afternoon")) {
    startHour = 14;
  } else if (lower.includes("evening")) {
    startHour = 18;
  }

  // Parse duration like "2h", "90 min", "30m", "1.5 hours"
  let durationMin = 60;
  const durHrMatch = lower.match(/\b(\d+(?:\.\d+)?)\s*(?:h|hr|hrs|hour|hours)\b/i);
  const durMinMatch = lower.match(/\b(\d+)\s*(?:m|min|mins|minute|minutes)\b/i);
  if (durHrMatch) {
    durationMin = Math.max(15, Math.round(parseFloat(durHrMatch[1]) * 60));
  } else if (durMinMatch) {
    durationMin = Math.max(15, parseInt(durMinMatch[1], 10));
  } else if (lower.includes("coffee") || lower.includes("sync") || lower.includes("standup")) {
    durationMin = 30;
  }

  // Extract location ("at <Place>" when not followed by digits, or "in <Place>")
  let location: string | null = null;
  const locMatch = raw.match(/\b(?:in|@)\s+([A-Z][A-Za-z0-9 '&-]{2,32})/);
  if (locMatch) location = locMatch[1].trim();

  // Extract attendee names / emails ("with Alex", "with maya@poolb.dev")
  const attendees: string[] = [];
  const emailMatches = raw.match(/[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}/gi);
  if (emailMatches) {
    for (const em of emailMatches) attendees.push(em.toLowerCase());
  }
  const withMatch = raw.match(/\bwith\s+([A-Z][a-z]+(?:\s+[A-Z][a-z]+)?)/);
  if (withMatch && attendees.length === 0) {
    const slug = withMatch[1].toLowerCase().replace(/\s+/g, ".");
    attendees.push(`${slug}@example.com`);
  }

  // Clean up event title
  let title = raw
    .replace(/^(?:please\s+)?(?:schedule|create|add|book|set up|block|plan)\s+(?:a\s+|an\s+)?/i, "")
    .replace(/\b(?:next\s+)?(?:today|tomorrow|sunday|monday|tuesday|wednesday|thursday|friday|saturday|sun|mon|tue|wed|thu|fri|sat)\b/gi, "")
    .replace(/\b(?:at\s+)?\d{1,2}(?::\d{2})?\s*(?:am|pm)\b/gi, "")
    .replace(/\b(?:for\s+)?\d+(?:\.\d+)?\s*(?:h|hr|hrs|hour|hours|m|min|mins|minute|minutes)\b/gi, "")
    .replace(/\b(?:in the\s+)?(?:morning|afternoon|evening)\b/gi, "")
    .replace(/\s{2,}/g, " ")
    .replace(/^[\s,.-]+|[\s,.-]+$/g, "");

  if (!title) title = "Focus Block";
  title = title.charAt(0).toUpperCase() + title.slice(1);

  const startAt = new Date(
    targetDay.getFullYear(),
    targetDay.getMonth(),
    targetDay.getDate(),
    startHour,
    startMin,
    0,
    0
  ).getTime();
  const endAt = startAt + durationMin * MS_PER_MIN;
  const look: CalendarEventLook = lower.includes("free") || lower.includes("optional")
    ? "free"
    : "standard";

  const dateFmt = new Date(startAt).toLocaleDateString([], {
    weekday: "short",
    month: "short",
    day: "numeric",
  });

  return {
    action: "create",
    title,
    startAt,
    endAt,
    allDay: false,
    location,
    attendees,
    look,
    summaryText: `Ready to schedule **${title}** on ${dateFmt}, ${formatTimeRange(startAt, endAt, false)}. Review and confirm below.`,
  };
}

// ============================================================================
// Contacts: Upcoming 14-Day Birthdays + RFC 6350 vCard Import/Export
// ============================================================================

export interface UpcomingBirthdayItem {
  contact: Contact;
  daysUntil: number;
  isToday: boolean;
  label: string;
  monthDay: string;
}

export function getUpcomingBirthdays(
  contacts: Contact[],
  windowDays = 14,
  now = new Date()
): UpcomingBirthdayItem[] {
  const today = startOfDay(now);
  const items: UpcomingBirthdayItem[] = [];

  for (const contact of contacts) {
    if (!contact.birthday || contact.isHidden) continue;
    const match = contact.birthday.trim().match(/^(?:(\d{4})|--)-(\d{2})-(\d{2})$/);
    if (!match) continue;
    const month = parseInt(match[2], 10) - 1;
    const day = parseInt(match[3], 10);
    if (month < 0 || month > 11 || day < 1 || day > 31) continue;

    let candidate = new Date(today.getFullYear(), month, day);
    if (candidate.getTime() < today.getTime()) {
      candidate = new Date(today.getFullYear() + 1, month, day);
    }
    const diffDays = Math.round((candidate.getTime() - today.getTime()) / MS_PER_DAY);
    if (diffDays >= 0 && diffDays <= windowDays) {
      const monthDay = candidate.toLocaleDateString([], { month: "short", day: "numeric" });
      items.push({
        contact,
        daysUntil: diffDays,
        isToday: diffDays === 0,
        label: diffDays === 0 ? "Today!" : diffDays === 1 ? "Tomorrow" : `In ${diffDays} days`,
        monthDay,
      });
    }
  }

  return items.sort(
    (a, b) => a.daysUntil - b.daysUntil || a.contact.displayName.localeCompare(b.contact.displayName)
  );
}

function escapeVcard(val: string): string {
  return val.replace(/\\/g, "\\\\").replace(/\n/g, "\\n").replace(/;/g, "\\;").replace(/,/g, "\\,");
}

function unescapeVcard(val: string): string {
  return val.replace(/\\n/gi, "\n").replace(/\\;/g, ";").replace(/\\,/g, ",").replace(/\\\\/g, "\\");
}

export function exportContactsToVcard(contacts: Contact[]): string {
  return contacts
    .map((c) => {
      const lines: string[] = [
        "BEGIN:VCARD",
        "VERSION:4.0",
        `FN:${escapeVcard(c.displayName || c.primaryEmail || "Unnamed")}`,
        `N:${escapeVcard(c.familyName ?? "")};${escapeVcard(c.givenName ?? "")};;;`,
      ];
      if (c.nickname) lines.push(`NICKNAME:${escapeVcard(c.nickname)}`);
      if (c.company) lines.push(`ORG:${escapeVcard(c.company)}`);
      if (c.jobTitle) lines.push(`TITLE:${escapeVcard(c.jobTitle)}`);
      for (const em of c.emails) {
        if (!em.value.trim()) continue;
        lines.push(`EMAIL;TYPE=${em.label || "other"}:${em.value.trim()}`);
      }
      for (const ph of c.phones) {
        if (!ph.value.trim()) continue;
        lines.push(`TEL;TYPE=${ph.label || "cell"}:${ph.value.trim()}`);
      }
      for (const adr of c.addresses) {
        lines.push(
          `ADR;TYPE=${adr.label || "work"}:;;${escapeVcard(adr.street)};${escapeVcard(adr.city)};${escapeVcard(adr.region)};${escapeVcard(adr.postalCode)};${escapeVcard(adr.country)}`
        );
      }
      for (const url of c.urls) {
        if (!url.value.trim()) continue;
        lines.push(`URL;TYPE=${url.label || "website"}:${url.value.trim()}`);
      }
      if (c.birthday) lines.push(`BDAY:${c.birthday}`);
      if (c.notes.trim()) lines.push(`NOTE:${escapeVcard(c.notes.trim())}`);
      lines.push("END:VCARD");
      return lines.join("\r\n");
    })
    .join("\r\n");
}

export function parseVcardText(vcfText: string): Contact[] {
  const unfolded = vcfText.replace(/\r\n[ \t]/g, "").replace(/\n[ \t]/g, "");
  const blocks = unfolded.split(/END:VCARD/i).filter((b) => /BEGIN:VCARD/i.test(b));
  const now = Date.now();
  const imported: Contact[] = [];

  for (let idx = 0; idx < blocks.length; idx += 1) {
    const lines = blocks[idx].split(/\r?\n/).map((l) => l.trim()).filter(Boolean);
    let displayName = "";
    let givenName: string | null = null;
    let familyName: string | null = null;
    let nickname: string | null = null;
    let company: string | null = null;
    let jobTitle: string | null = null;
    let birthday: string | null = null;
    let notes = "";
    const emails: LabeledValue[] = [];
    const phones: LabeledValue[] = [];
    const urls: LabeledValue[] = [];
    const addresses: ContactAddress[] = [];

    for (const line of lines) {
      const colonIdx = line.indexOf(":");
      if (colonIdx === -1) continue;
      const head = line.slice(0, colonIdx);
      const val = line.slice(colonIdx + 1).trim();
      const [propRaw, ...params] = head.split(";");
      const prop = propRaw.toUpperCase();
      const typeParam =
        params
          .find((p) => p.toUpperCase().startsWith("TYPE="))
          ?.slice(5)
          .toLowerCase() ?? "other";

      switch (prop) {
        case "FN":
          displayName = unescapeVcard(val);
          break;
        case "N": {
          const parts = val.split(";").map(unescapeVcard);
          if (parts[0]) familyName = parts[0];
          if (parts[1]) givenName = parts[1];
          break;
        }
        case "NICKNAME":
          nickname = unescapeVcard(val);
          break;
        case "ORG":
          company = unescapeVcard(val.split(";")[0] ?? val);
          break;
        case "TITLE":
          jobTitle = unescapeVcard(val);
          break;
        case "EMAIL":
          if (val) emails.push({ label: typeParam || "work", value: val });
          break;
        case "TEL":
          if (val) phones.push({ label: typeParam || "mobile", value: val });
          break;
        case "URL":
          if (val) urls.push({ label: typeParam || "website", value: val });
          break;
        case "ADR": {
          const parts = val.split(";").map(unescapeVcard);
          addresses.push({
            label: typeParam || "work",
            street: parts[2] ?? "",
            city: parts[3] ?? "",
            region: parts[4] ?? "",
            postalCode: parts[5] ?? "",
            country: parts[6] ?? "",
          });
          break;
        }
        case "BDAY": {
          const clean = val.replace(/[^0-9-]/g, "");
          if (/^\d{8}$/.test(clean)) {
            birthday = `${clean.slice(0, 4)}-${clean.slice(4, 6)}-${clean.slice(6, 8)}`;
          } else if (/^(?:\d{4}|--)-\d{2}-\d{2}$/.test(clean)) {
            birthday = clean;
          }
          break;
        }
        case "NOTE":
          notes = unescapeVcard(val);
          break;
        default:
          break;
      }
    }

    const resolvedName =
      displayName ||
      [givenName, familyName].filter(Boolean).join(" ") ||
      emails[0]?.value ||
      "";
    if (!resolvedName && emails.length === 0) continue;

    imported.push({
      id: `contact_imp_${now}_${idx}`,
      source: "imported",
      displayName: resolvedName,
      givenName,
      familyName,
      nickname,
      company,
      jobTitle,
      primaryEmail: emails[0]?.value ?? null,
      emails,
      phones,
      addresses,
      urls,
      birthday,
      notes,
      avatarBlobHash: null,
      isVip: false,
      isStarred: false,
      isHidden: false,
      frequency: 0,
      lastContactedAt: null,
      createdAt: now,
      updatedAt: now,
    });
  }
  return imported;
}

// ============================================================================
// SSRF-Safe URL Validation & Domain Extraction (Bookmarks)
// ============================================================================

const PRIVATE_HOST_PATTERNS = [
  /^localhost$/i,
  /^.*\.localhost$/i,
  /^127\./,
  /^10\./,
  /^192\.168\./,
  /^169\.254\./,
  /^172\.(1[6-9]|2\d|3[0-1])\./,
  /^0\./,
  /^\[?::1\]?$/,
  /^\[?fe80:/i,
  /^\[?fc/i,
  /^\[?fd/i,
];

export function validateSafeExternalUrl(rawInput: string): {
  ok: true;
  url: string;
  hostname: string;
  prettyTitle: string;
} | {
  ok: false;
  error: string;
} {
  const trimmed = rawInput.trim();
  if (!trimmed) {
    return { ok: false, error: "Enter a URL to bookmark." };
  }
  const withScheme = /^https?:\/\//i.test(trimmed) ? trimmed : `https://${trimmed}`;
  let parsed: URL;
  try {
    parsed = new URL(withScheme);
  } catch {
    return { ok: false, error: "Invalid URL format." };
  }
  if (parsed.protocol !== "https:" && parsed.protocol !== "http:") {
    return { ok: false, error: "Only http:// and https:// URLs are allowed." };
  }
  if (parsed.username || parsed.password) {
    return { ok: false, error: "URLs containing embedded credentials are blocked." };
  }
  const host = parsed.hostname.toLowerCase();
  if (!host.includes(".") || PRIVATE_HOST_PATTERNS.some((rx) => rx.test(host))) {
    return { ok: false, error: "Local, loopback, and private network addresses are blocked for security." };
  }

  const cleanHost = host.replace(/^www\./, "");
  const pathSegments = parsed.pathname.split("/").filter(Boolean);
  const lastSeg = pathSegments[pathSegments.length - 1];
  const slugTitle = lastSeg
    ? decodeURIComponent(lastSeg)
        .replace(/\.[a-z0-9]{1,5}$/i, "")
        .replace(/[-_]+/g, " ")
        .replace(/\b\w/g, (c) => c.toUpperCase())
    : cleanHost;

  return {
    ok: true,
    url: parsed.toString(),
    hostname: cleanHost,
    prettyTitle: slugTitle.length > 2 ? `${slugTitle} — ${cleanHost}` : cleanHost,
  };
}

export function extractHostname(url: string | null): string {
  if (!url) return "";
  try {
    return new URL(url).hostname.replace(/^www\./, "");
  } catch {
    return url;
  }
}

export function safeOpenExternalUrl(url: string | null): boolean {
  if (!url) return false;
  try {
    const parsed = new URL(url);
    if (parsed.protocol !== "https:" && parsed.protocol !== "http:") return false;
    window.open(parsed.toString(), "_blank", "noopener,noreferrer");
    return true;
  } catch {
    return false;
  }
}

// ============================================================================
// Safe React Markdown Renderer (Zero dangerouslySetInnerHTML!)
// ============================================================================

function renderInlineMarkdown(text: string, keyPrefix: string): React.ReactNode[] {
  const nodes: React.ReactNode[] = [];
  const tokenRx =
    /(\*\*[^*]+\*\*|__[^_]+__|`[^`]+`|\*[^*]+\*|_[^_]+_|~~[^~]+~~|\[[^\]]+\]\((https?:\/\/[^\s)]+)\))/g;
  let lastIndex = 0;
  let match: RegExpExecArray | null;
  let idx = 0;

  while ((match = tokenRx.exec(text)) !== null) {
    if (match.index > lastIndex) {
      nodes.push(text.slice(lastIndex, match.index));
    }
    const token = match[0];
    const key = `${keyPrefix}-${idx++}`;
    if ((token.startsWith("**") && token.endsWith("**")) || (token.startsWith("__") && token.endsWith("__"))) {
      nodes.push(
        React.createElement(
          "strong",
          { key, className: "font-semibold text-[var(--text-primary)]" },
          token.slice(2, -2)
        )
      );
    } else if (token.startsWith("`") && token.endsWith("`")) {
      nodes.push(
        React.createElement(
          "code",
          {
            key,
            className:
              "px-1.5 py-0.5 rounded-[5px] bg-[var(--fill-pill)] font-mono text-[12px] text-[var(--palette-cyan)]",
          },
          token.slice(1, -1)
        )
      );
    } else if (token.startsWith("~~") && token.endsWith("~~")) {
      nodes.push(
        React.createElement(
          "del",
          { key, className: "opacity-60 line-through" },
          token.slice(2, -2)
        )
      );
    } else if ((token.startsWith("*") && token.endsWith("*")) || (token.startsWith("_") && token.endsWith("_"))) {
      nodes.push(React.createElement("em", { key, className: "italic" }, token.slice(1, -1)));
    } else if (token.startsWith("[")) {
      const linkMatch = token.match(/^\[([^\]]+)\]\((https?:\/\/[^\s)]+)\)$/);
      if (linkMatch) {
        nodes.push(
          React.createElement(
            "a",
            {
              key,
              href: linkMatch[2],
              target: "_blank",
              rel: "noopener noreferrer",
              className: "text-[var(--accent)] underline underline-offset-2 hover:opacity-80",
            },
            linkMatch[1]
          )
        );
      } else {
        nodes.push(token);
      }
    }
    lastIndex = match.index + token.length;
  }

  if (lastIndex < text.length) {
    nodes.push(text.slice(lastIndex));
  }
  return nodes;
}

export function renderSafeMarkdown(
  markdown: string,
  onToggleCheckbox?: (lineIndex: number) => void
): React.ReactNode {
  const lines = markdown.split(/\r?\n/);
  const blocks: React.ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];

    // Fenced code block
    if (line.trim().startsWith("```")) {
      const codeLines: string[] = [];
      const startIdx = i;
      i += 1;
      while (i < lines.length && !lines[i].trim().startsWith("```")) {
        codeLines.push(lines[i]);
        i += 1;
      }
      i += 1;
      blocks.push(
        React.createElement(
          "pre",
          {
            key: `code-${startIdx}`,
            className:
              "my-3 p-3 rounded-[10px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] overflow-x-auto font-mono text-[12px] leading-relaxed text-[var(--text-primary)]",
          },
          React.createElement("code", null, codeLines.join("\n"))
        )
      );
      continue;
    }

    // Empty line
    if (!line.trim()) {
      i += 1;
      continue;
    }

    // Horizontal rule
    if (/^(-{3,}|\*{3,}|_{3,})$/.test(line.trim())) {
      blocks.push(
        React.createElement("hr", {
          key: `hr-${i}`,
          className: "my-4 border-0 border-t border-[var(--border-separator)]",
        })
      );
      i += 1;
      continue;
    }

    // Headings
    const headingMatch = line.match(/^(#{1,3})\s+(.+)$/);
    if (headingMatch) {
      const level = headingMatch[1].length;
      const cls =
        level === 1
          ? "text-[20px] font-bold font-display mt-5 mb-2 text-[var(--text-primary)]"
          : level === 2
            ? "text-[16px] font-semibold font-display mt-4 mb-1.5 text-[var(--text-primary)]"
            : "text-[14px] font-semibold mt-3 mb-1 text-[var(--text-primary)]";
      blocks.push(
        React.createElement(
          `h${level}`,
          { key: `h-${i}`, className: cls },
          renderInlineMarkdown(headingMatch[2], `h-${i}`)
        )
      );
      i += 1;
      continue;
    }

    // Blockquote
    if (line.startsWith("> ")) {
      const quoteLines: string[] = [];
      const startIdx = i;
      while (i < lines.length && lines[i].startsWith("> ")) {
        quoteLines.push(lines[i].slice(2));
        i += 1;
      }
      blocks.push(
        React.createElement(
          "blockquote",
          {
            key: `q-${startIdx}`,
            className:
              "my-3 pl-3.5 border-l-2 border-[var(--accent)] text-[var(--text-secondary)] italic text-[13.5px] leading-relaxed",
          },
          renderInlineMarkdown(quoteLines.join(" "), `q-${startIdx}`)
        )
      );
      continue;
    }

    // Checklist or unordered list
    if (/^\s*[-*]\s+/.test(line)) {
      const listItems: React.ReactNode[] = [];
      const startIdx = i;
      while (i < lines.length && /^\s*[-*]\s+/.test(lines[i])) {
        const lineIdx = i;
        const taskMatch = lines[i].match(/^\s*[-*]\s+\[([ xX])\]\s+(.*)$/);
        if (taskMatch) {
          const checked = taskMatch[1].toLowerCase() === "x";
          listItems.push(
            React.createElement(
              "li",
              { key: `li-${lineIdx}`, className: "flex items-start gap-2 my-1 list-none" },
              React.createElement("input", {
                type: "checkbox",
                checked,
                onChange: () => onToggleCheckbox?.(lineIdx),
                className:
                  "mt-1 h-3.5 w-3.5 rounded-[4px] accent-[var(--accent)] cursor-pointer shrink-0",
              }),
              React.createElement(
                "span",
                { className: checked ? "line-through text-[var(--text-secondary)]" : "" },
                renderInlineMarkdown(taskMatch[2], `task-${lineIdx}`)
              )
            )
          );
        } else {
          const content = lines[i].replace(/^\s*[-*]\s+/, "");
          listItems.push(
            React.createElement(
              "li",
              { key: `li-${lineIdx}`, className: "my-1 ml-4 list-disc" },
              renderInlineMarkdown(content, `ul-${lineIdx}`)
            )
          );
        }
        i += 1;
      }
      blocks.push(
        React.createElement(
          "ul",
          { key: `ul-${startIdx}`, className: "my-2 text-[13.5px] leading-relaxed text-[var(--text-primary)]" },
          listItems
        )
      );
      continue;
    }

    // Ordered list
    if (/^\s*\d+\.\s+/.test(line)) {
      const listItems: React.ReactNode[] = [];
      const startIdx = i;
      while (i < lines.length && /^\s*\d+\.\s+/.test(lines[i])) {
        const content = lines[i].replace(/^\s*\d+\.\s+/, "");
        listItems.push(
          React.createElement(
            "li",
            { key: `oli-${i}`, className: "my-1 ml-5 list-decimal" },
            renderInlineMarkdown(content, `ol-${i}`)
          )
        );
        i += 1;
      }
      blocks.push(
        React.createElement(
          "ol",
          { key: `ol-${startIdx}`, className: "my-2 text-[13.5px] leading-relaxed text-[var(--text-primary)]" },
          listItems
        )
      );
      continue;
    }

    // Regular paragraph
    blocks.push(
      React.createElement(
        "p",
        { key: `p-${i}`, className: "my-2 text-[13.5px] leading-[1.6] text-[var(--text-primary)]" },
        renderInlineMarkdown(line, `p-${i}`)
      )
    );
    i += 1;
  }

  return blocks;
}

export function extractNotePreview(text: string): string {
  return text
    .replace(/^#{1,6}\s+/gm, "")
    .replace(/[*_`~>-]/g, "")
    .replace(/\[([ xX])\]\s*/g, "")
    .replace(/\s+/g, " ")
    .trim()
    .slice(0, 140);
}
