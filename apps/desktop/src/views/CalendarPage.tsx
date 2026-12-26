import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Calendar as CalendarIcon,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Clock,
  Copy,
  Globe,
  Link2,
  MapPin,
  PanelLeft,
  Pencil,
  Plus,
  Repeat,
  Search,
  Send,
  SlidersHorizontal,
  Sparkles,
  Trash2,
  Users,
  Video,
  X,
} from "lucide-react";
import type {
  Attendee,
  Calendar,
  CalendarEvent,
  CalendarEventLook,
  CalendarViewMode,
  ExtraTimeZone,
  RecurrenceFrequency,
  RsvpStatus,
} from "../lib/bindings";
import { cn } from "../lib/cn";
import { extractErrorMessage, transport } from "../lib/transport";
import { PoolbDatePicker, PoolbSelect, PoolbTimePicker } from "../components/PoolbInputs";
import { openContextMenu, type ContextMenuItem } from "../components/ContextMenu";
import { useAppStore } from "../stores/useAppStore";
import {
  addDays,
  addMonths,
  buildMonthGrid,
  combineDateAndTime,
  formatHourLabel,
  formatRecurrenceSummary,
  formatTimeRange,
  getIsoWeekNumber,
  hexToRgba,
  isSameDay,
  layoutDayEvents,
  MS_PER_DAY,
  MS_PER_HOUR,
  MS_PER_MIN,
  normalizeCalendarColor,
  parseCalendarAssistantPrompt,
  safeOpenExternalUrl,
  startOfDay,
  startOfWeek,
  toLocalDateInput,
  toLocalTimeInput,
  type ParsedCalendarProposal,
} from "./viewsUtils";

const HOURS = Array.from({ length: 24 }, (_, i) => i);
const WEEKDAY_LABELS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const WEEKDAY_SINGLE = ["S", "M", "T", "W", "T", "F", "S"];
const HOUR_HEIGHT = 48;

const EXTRA_TZ_PRESETS: Array<{ ianaZone: string; label: string }> = [
  { ianaZone: "UTC", label: "UTC" },
  { ianaZone: "America/Los_Angeles", label: "PT" },
  { ianaZone: "America/New_York", label: "ET" },
  { ianaZone: "Europe/London", label: "LON" },
  { ianaZone: "Europe/Paris", label: "CET" },
  { ianaZone: "Asia/Tokyo", label: "JST" },
  { ianaZone: "Australia/Sydney", label: "SYD" },
];

const AI_QUICK_PROMPTS = [
  "Schedule lunch with Alex tomorrow at 1pm",
  "Block 2h deep work Friday morning",
  "What's on my schedule today?",
  "Find free slots tomorrow",
];

interface AiAssistantEntry {
  id: string;
  role: "user" | "assistant";
  text: string;
  proposal?: ParsedCalendarProposal;
  applied?: boolean;
  dismissed?: boolean;
}

interface EditorDraft {
  id: string | null;
  title: string;
  calendarId: string;
  startDate: string;
  startTime: string;
  endDate: string;
  endTime: string;
  allDay: boolean;
  look: CalendarEventLook;
  location: string;
  meetingUrl: string;
  attendeesText: string;
  description: string;
  recurrenceFreq: RecurrenceFrequency | "none";
  recurrenceInterval: number;
  reminderMinutes: number | null;
}

function makeEditorDraftFromEvent(ev: CalendarEvent): EditorDraft {
  return {
    id: ev.id,
    title: ev.title,
    calendarId: ev.calendarId,
    startDate: toLocalDateInput(ev.startAt),
    startTime: toLocalTimeInput(ev.startAt),
    endDate: toLocalDateInput(ev.allDay ? Math.max(ev.startAt, ev.endAt - MS_PER_DAY) : ev.endAt),
    endTime: toLocalTimeInput(ev.endAt),
    allDay: ev.allDay,
    look: ev.look,
    location: ev.location ?? "",
    meetingUrl: ev.meetingUrl ?? "",
    attendeesText: ev.attendees.map((a) => a.email).join(", "),
    description: ev.description ?? "",
    recurrenceFreq: ev.recurrence?.frequency ?? "none",
    recurrenceInterval: ev.recurrence?.interval ?? 1,
    reminderMinutes: ev.reminderMinutes,
  };
}

function makeNewEditorDraft(defaultCalendarId: string, startMs: number, allDay = false): EditorDraft {
  const endMs = allDay ? startMs : startMs + MS_PER_HOUR;
  return {
    id: null,
    title: "",
    calendarId: defaultCalendarId,
    startDate: toLocalDateInput(startMs),
    startTime: toLocalTimeInput(startMs),
    endDate: toLocalDateInput(endMs),
    endTime: toLocalTimeInput(endMs),
    allDay,
    look: "standard",
    location: "",
    meetingUrl: "",
    attendeesText: "",
    description: "",
    recurrenceFreq: "none",
    recurrenceInterval: 1,
    reminderMinutes: 15,
  };
}

function getEventLookStyles(look: CalendarEventLook, rawColor: string, isDeclined: boolean) {
  const color = normalizeCalendarColor(rawColor);
  if (look === "awaiting") {
    return {
      color,
      containerStyle: {
        backgroundColor: hexToRgba(color, 0.08),
        border: `1px dashed ${hexToRgba(color, 0.72)}`,
        borderLeft: `3px dashed ${color}`,
        opacity: isDeclined ? 0.5 : 1,
      } as React.CSSProperties,
      dotStyle: {
        border: `1.5px solid ${color}`,
        backgroundColor: "transparent",
      } as React.CSSProperties,
    };
  }
  if (look === "free") {
    const stripe = hexToRgba(color, 0.25);
    return {
      color,
      containerStyle: {
        backgroundColor: hexToRgba(color, 0.1),
        backgroundImage: `repeating-linear-gradient(45deg, transparent 0px, transparent 5px, ${stripe} 5px, ${stripe} 6.5px)`,
        border: `1px solid ${hexToRgba(color, 0.32)}`,
        borderLeft: `3px solid ${hexToRgba(color, 0.85)}`,
        opacity: isDeclined ? 0.5 : 1,
      } as React.CSSProperties,
      dotStyle: {
        border: `1.5px solid ${color}`,
        backgroundColor: hexToRgba(color, 0.25),
      } as React.CSSProperties,
    };
  }
  return {
    color,
    containerStyle: {
      backgroundColor: hexToRgba(color, 0.18),
      border: `1px solid ${hexToRgba(color, 0.28)}`,
      borderLeft: `3px solid ${color}`,
      opacity: isDeclined ? 0.5 : 1,
    } as React.CSSProperties,
    dotStyle: {
      backgroundColor: color,
    } as React.CSSProperties,
  };
}

export const CalendarPage: React.FC = () => {
  const calendars = useAppStore((s) => s.calendars);
  const calendarEvents = useAppStore((s) => s.calendarEvents);
  const activeView = useAppStore((s) => s.activeView);
  const settings = useAppStore((s) => s.settings);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const saveCalendarEvent = useAppStore((s) => s.saveCalendarEvent);
  const deleteCalendarEvent = useAppStore((s) => s.deleteCalendarEvent);
  const toggleCalendarVisibility = useAppStore((s) => s.toggleCalendarVisibility);
  const refreshCalendar = useAppStore((s) => s.refreshCalendar);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const pushToast = useAppStore((s) => s.pushToast);

  const calSettings = settings.calendar;
  const viewMode: CalendarViewMode = calSettings.defaultView;
  const customDayCount = Math.min(9, Math.max(2, calSettings.customDayCount || 4));
  const showWeekends = calSettings.showWeekends;
  const showDeclined = calSettings.showDeclined;
  const showWeekNumbers = calSettings.showWeekNumbers;
  const extraTimeZones = calSettings.extraTimeZones;

  const [anchorDate, setAnchorDate] = useState<Date>(() => startOfDay(new Date()));
  const [miniMonthDate, setMiniMonthDate] = useState<Date>(() => {
    const n = new Date();
    return new Date(n.getFullYear(), n.getMonth(), 1);
  });
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [inspectorTab, setInspectorTab] = useState<"ai" | "manual">("manual");
  const [inspectorWidth, setInspectorWidth] = useState(348);
  const [resizingInspector, setResizingInspector] = useState(false);
  const [searchOpen, setSearchOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [viewOptionsOpen, setViewOptionsOpen] = useState(false);
  const [selectedEventId, setSelectedEventId] = useState<string | null>(null);
  const [editorDraft, setEditorDraft] = useState<EditorDraft | null>(null);
  const [collapsedSources, setCollapsedSources] = useState<Record<string, boolean>>({});
  const [nowTick, setNowTick] = useState(() => Date.now());
  const [navAnimKey, setNavAnimKey] = useState(0);

  // AI Assistant state
  const [aiInput, setAiInput] = useState("");
  const [aiMessages, setAiMessages] = useState<AiAssistantEntry[]>([
    {
      id: "ai_welcome",
      role: "assistant",
      text: "Ask me to schedule meetings, block focus time, summarize your agenda, or find open windows.",
    },
  ]);

  const timeGridScrollRef = useRef<HTMLDivElement | null>(null);
  const viewOptionsRef = useRef<HTMLDivElement | null>(null);

  // Ensure calendars & events are always hydrated when opening Calendar view
  useEffect(() => {
    if (calendars.length === 0) {
      void refreshCalendar();
    }
  }, [calendars.length, refreshCalendar]);

  // Update live current-time line every 60 seconds only while Calendar is visible (keep-alive friendly)
  useEffect(() => {
    if (activeView !== "calendar") return;
    setNowTick(Date.now());
    const id = window.setInterval(() => setNowTick(Date.now()), 60_000);
    return () => window.clearInterval(id);
  }, [activeView]);

  // Auto-scroll day/week grid to 7:30 AM on initial mount / mode switch
  useEffect(() => {
    if (
      (viewMode === "day" || viewMode === "week" || viewMode === "custom_days") &&
      timeGridScrollRef.current
    ) {
      timeGridScrollRef.current.scrollTop = 7.5 * HOUR_HEIGHT;
    }
  }, [viewMode]);

  // Close view options popover on outside click
  useEffect(() => {
    if (!viewOptionsOpen) return;
    const onDown = (e: MouseEvent) => {
      if (viewOptionsRef.current && !viewOptionsRef.current.contains(e.target as Node)) {
        setViewOptionsOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [viewOptionsOpen]);

  // Resizable inspector drag handler
  useEffect(() => {
    if (!resizingInspector) return;
    const onMove = (e: MouseEvent) => {
      const next = Math.min(540, Math.max(260, window.innerWidth - e.clientX - 8));
      setInspectorWidth(next);
    };
    const onUp = () => setResizingInspector(false);
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [resizingInspector]);

  const calendarById = useMemo(() => {
    const map: Record<string, Calendar> = {};
    for (const c of calendars) map[c.id] = c;
    return map;
  }, [calendars]);

  const defaultCalendarId = useMemo(() => {
    return (
      calendars.find((c) => c.isPrimary && !c.isReadOnly)?.id ??
      calendars.find((c) => !c.isReadOnly)?.id ??
      calendars[0]?.id ??
      "cal_personal"
    );
  }, [calendars]);

  const visibleCalendarIds = useMemo(
    () => new Set(calendars.filter((c) => c.isVisible).map((c) => c.id)),
    [calendars]
  );

  const visibleEvents = useMemo(() => {
    return calendarEvents.filter((ev) => {
      if (calendars.length > 0 && !visibleCalendarIds.has(ev.calendarId)) return false;
      if (!showDeclined && (ev.myRsvp === "declined" || ev.isCancelled)) return false;
      return true;
    });
  }, [calendarEvents, calendars.length, visibleCalendarIds, showDeclined]);

  const selectedEvent = useMemo(
    () => calendarEvents.find((e) => e.id === selectedEventId) ?? null,
    [calendarEvents, selectedEventId]
  );

  const setViewMode = useCallback(
    (mode: CalendarViewMode, dayCount?: number) => {
      setNavAnimKey((k) => k + 1);
      void updateSettings((prev) => ({
        ...prev,
        calendar: {
          ...prev.calendar,
          defaultView: mode,
          customDayCount: dayCount ?? prev.calendar.customDayCount,
        },
      }));
    },
    [updateSettings]
  );

  const navigatePeriod = useCallback(
    (delta: -1 | 1) => {
      setNavAnimKey((k) => k + 1);
      setAnchorDate((prev) => {
        let next: Date;
        if (viewMode === "day") next = addDays(prev, delta);
        else if (viewMode === "custom_days") next = addDays(prev, delta * customDayCount);
        else if (viewMode === "week") next = addDays(prev, delta * 7);
        else if (viewMode === "month") next = addMonths(prev, delta);
        else next = new Date(prev.getFullYear() + delta, prev.getMonth(), 1);
        setMiniMonthDate(new Date(next.getFullYear(), next.getMonth(), 1));
        return next;
      });
    },
    [viewMode, customDayCount]
  );

  const jumpToToday = useCallback(() => {
    const t = startOfDay(new Date());
    setAnchorDate(t);
    setMiniMonthDate(new Date(t.getFullYear(), t.getMonth(), 1));
    setNavAnimKey((k) => k + 1);
  }, []);

  const openNewEventEditor = useCallback(
    (startMs?: number, allDay = false) => {
      const now = new Date();
      const defaultHour = isSameDay(anchorDate, now)
        ? Math.min(22, Math.max(8, now.getHours() + 1))
        : 10;
      const base =
        startMs ??
        new Date(
          anchorDate.getFullYear(),
          anchorDate.getMonth(),
          anchorDate.getDate(),
          defaultHour,
          0,
          0,
          0
        ).getTime();
      setSelectedEventId(null);
      setSearchOpen(false);
      setInspectorTab("manual");
      setEditorDraft(makeNewEditorDraft(defaultCalendarId, base, allDay));
    },
    [anchorDate, defaultCalendarId]
  );

  const handleSelectEvent = useCallback((ev: CalendarEvent) => {
    setSelectedEventId(ev.id);
    setEditorDraft(null);
    setSearchOpen(false);
    setInspectorTab("manual");
  }, []);

  const handleDuplicateSelected = useCallback(async () => {
    if (!selectedEvent) return;
    const now = Date.now();
    const copy: CalendarEvent = {
      ...selectedEvent,
      id: `ev_${now}_${Math.random().toString(36).slice(2, 6)}`,
      title: `${selectedEvent.title} (Copy)`,
      startAt: selectedEvent.startAt + MS_PER_HOUR,
      endAt: selectedEvent.endAt + MS_PER_HOUR,
      createdAt: now,
      updatedAt: now,
    };
    await saveCalendarEvent(copy);
    setSelectedEventId(copy.id);
    pushToast({
      label: `Duplicated "${selectedEvent.title}"`,
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2600,
    });
  }, [selectedEvent, saveCalendarEvent, pushToast]);

  const handleDeleteEvent = useCallback(
    async (ev: CalendarEvent) => {
      await deleteCalendarEvent(ev.id);
      if (selectedEventId === ev.id) setSelectedEventId(null);
      if (editorDraft?.id === ev.id) setEditorDraft(null);
      pushToast({
        label: `Deleted "${ev.title}"`,
        kind: "delete",
        undoToken: null,
        expiresAt: Date.now() + 2600,
      });
    },
    [deleteCalendarEvent, selectedEventId, editorDraft, pushToast]
  );

  const openEventContextMenu = useCallback(
    (e: React.MouseEvent, ev: CalendarEvent) => {
      const items: ContextMenuItem[] = [
        { kind: "header", id: "hdr-ev", label: ev.title || "Event" },
        {
          id: "ev-edit",
          label: "Edit Event",
          icon: <Pencil size={13.5} />,
          onSelect: () => {
            setSelectedEventId(ev.id);
            setInspectorTab("manual");
            setEditorDraft(makeEditorDraftFromEvent(ev));
          },
        },
        {
          id: "ev-dup",
          label: "Duplicate Event",
          icon: <Copy size={13.5} />,
          onSelect: () => {
            const now = Date.now();
            const copy: CalendarEvent = {
              ...ev,
              id: `ev_${now}_${Math.random().toString(36).slice(2, 6)}`,
              title: `${ev.title} (Copy)`,
              startAt: ev.startAt + MS_PER_HOUR,
              endAt: ev.endAt + MS_PER_HOUR,
              createdAt: now,
              updatedAt: now,
            };
            void saveCalendarEvent(copy).then(() => {
              setSelectedEventId(copy.id);
              pushToast({
                label: `Duplicated "${ev.title}"`,
                kind: "move",
                undoToken: null,
                expiresAt: Date.now() + 2400,
              });
            });
          },
        },
      ];
      if (ev.meetingUrl) {
        items.push({
          id: "ev-copy-link",
          label: "Copy Meeting Link",
          icon: <Link2 size={13.5} />,
          onSelect: () => {
            void navigator.clipboard?.writeText(ev.meetingUrl!);
            pushToast({
              label: "Copied meeting link",
              kind: "move",
              undoToken: null,
              expiresAt: Date.now() + 2000,
            });
          },
        });
      }
      items.push(
        { kind: "separator", id: "sep-ev-del" },
        {
          id: "ev-delete",
          label: "Delete Event",
          icon: <Trash2 size={13.5} />,
          danger: true,
          onSelect: () => void handleDeleteEvent(ev),
        }
      );
      openContextMenu(e, items);
    },
    [saveCalendarEvent, pushToast, handleDeleteEvent]
  );

  const handleRsvp = useCallback(
    async (ev: CalendarEvent, status: RsvpStatus) => {
      try {
        await transport.rsvpCalendarEvent(ev.id, status);
        await refreshCalendar();
      } catch {
        const nextLook: CalendarEventLook =
          status === "needs_action" ? "awaiting" : ev.look === "awaiting" ? "standard" : ev.look;
        await saveCalendarEvent({
          ...ev,
          myRsvp: status,
          look: nextLook,
          attendees: ev.attendees.map((a) => (a.isSelf ? { ...a, status } : a)),
          updatedAt: Date.now(),
        });
      }
      pushToast({
        label: `RSVP updated: ${status === "accepted" ? "Accepted" : status === "tentative" ? "Maybe" : "Declined"}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 2400,
      });
    },
    [refreshCalendar, saveCalendarEvent, pushToast]
  );

  // Keyboard shortcuts (spec-ui.md §3.4)
  useEffect(() => {
    const onKeyDown = (e: KeyboardEvent) => {
      const target = e.target as HTMLElement | null;
      const inInput =
        target != null &&
        (target.tagName === "INPUT" ||
          target.tagName === "TEXTAREA" ||
          target.tagName === "SELECT" ||
          target.isContentEditable);

      if (e.key === "Escape") {
        if (viewOptionsOpen) {
          setViewOptionsOpen(false);
          return;
        }
        if (editorDraft) {
          setEditorDraft(null);
          return;
        }
        if (searchOpen) {
          setSearchOpen(false);
          return;
        }
        if (selectedEventId) {
          setSelectedEventId(null);
        }
        return;
      }

      if (e.ctrlKey && e.shiftKey && e.key.toLowerCase() === "e") {
        e.preventDefault();
        void updateSettings((prev) => ({
          ...prev,
          calendar: { ...prev.calendar, showWeekends: !prev.calendar.showWeekends },
        }));
        return;
      }

      if (e.ctrlKey && !e.altKey) {
        const lower = e.key.toLowerCase();
        if (e.key === "ArrowLeft") {
          e.preventDefault();
          navigatePeriod(-1);
          return;
        }
        if (e.key === "ArrowRight") {
          e.preventDefault();
          navigatePeriod(1);
          return;
        }
        if (lower === "n") {
          e.preventDefault();
          openNewEventEditor();
          return;
        }
        if (lower === "t") {
          e.preventDefault();
          jumpToToday();
          return;
        }
        if (lower === "d" && selectedEvent && !inInput) {
          e.preventDefault();
          void handleDuplicateSelected();
          return;
        }
      }

      if (inInput || e.ctrlKey || e.metaKey || e.altKey) return;

      const lower = e.key.toLowerCase();
      if (lower === "d" || e.key === "1") {
        e.preventDefault();
        setViewMode("day");
      } else if (lower === "w" || e.key === "0") {
        e.preventDefault();
        setViewMode("week");
      } else if (lower === "m") {
        e.preventDefault();
        setViewMode("month");
      } else if (lower === "y") {
        e.preventDefault();
        setViewMode("year");
      } else if (/^[2-9]$/.test(e.key)) {
        e.preventDefault();
        setViewMode("custom_days", parseInt(e.key, 10));
      } else if (lower === "t") {
        e.preventDefault();
        jumpToToday();
      } else if ((e.key === "Delete" || e.key === "Backspace") && selectedEvent) {
        e.preventDefault();
        void handleDeleteEvent(selectedEvent);
      }
    };

    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [
    viewOptionsOpen,
    editorDraft,
    searchOpen,
    selectedEventId,
    selectedEvent,
    updateSettings,
    navigatePeriod,
    openNewEventEditor,
    jumpToToday,
    setViewMode,
    handleDuplicateSelected,
    handleDeleteEvent,
  ]);

  // Active visible days for Day / Week / Custom-Days grid
  const visibleGridDays = useMemo(() => {
    if (viewMode === "day") return [anchorDate];
    if (viewMode === "custom_days") {
      return Array.from({ length: customDayCount }, (_, i) => addDays(anchorDate, i));
    }
    const start = startOfWeek(anchorDate, false);
    const all = Array.from({ length: 7 }, (_, i) => addDays(start, i));
    return showWeekends ? all : all.filter((d) => d.getDay() !== 0 && d.getDay() !== 6);
  }, [viewMode, anchorDate, customDayCount, showWeekends]);

  const periodTitle = useMemo(() => {
    if (viewMode === "day") {
      return anchorDate.toLocaleDateString([], {
        weekday: "long",
        month: "long",
        day: "numeric",
        year: "numeric",
      });
    }
    if (viewMode === "week" || viewMode === "custom_days") {
      const first = visibleGridDays[0];
      const last = visibleGridDays[visibleGridDays.length - 1];
      if (!first || !last) return "";
      if (first.getMonth() === last.getMonth()) {
        return `${first.toLocaleDateString([], { month: "long" })} ${first.getDate()} – ${last.getDate()}, ${first.getFullYear()}`;
      }
      return `${first.toLocaleDateString([], { month: "short", day: "numeric" })} – ${last.toLocaleDateString([], { month: "short", day: "numeric", year: "numeric" })}`;
    }
    if (viewMode === "month") {
      return anchorDate.toLocaleDateString([], { month: "long", year: "numeric" });
    }
    return String(anchorDate.getFullYear());
  }, [viewMode, anchorDate, visibleGridDays]);

  const calendarsBySource = useMemo(() => {
    const groups: Array<{ key: string; label: string; items: Calendar[] }> = [
      { key: "google", label: "Google Calendar", items: [] },
      { key: "outlook", label: "Microsoft Outlook", items: [] },
      { key: "local", label: "Local Calendars", items: [] },
    ];
    for (const cal of calendars) {
      const target =
        groups.find((g) => g.key === cal.source) ?? groups[groups.length - 1];
      target.items.push(cal);
    }
    return groups.filter((g) => g.items.length > 0);
  }, [calendars]);

  const handleSaveEditor = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editorDraft) return;
    const title = editorDraft.title.trim() || "Untitled Event";
    const startAt = editorDraft.allDay
      ? combineDateAndTime(editorDraft.startDate, "00:00")
      : combineDateAndTime(editorDraft.startDate, editorDraft.startTime);
    const rawEnd = editorDraft.allDay
      ? combineDateAndTime(editorDraft.endDate, "00:00") + MS_PER_DAY
      : combineDateAndTime(editorDraft.endDate, editorDraft.endTime);
    const endAt = Math.max(rawEnd, startAt + (editorDraft.allDay ? MS_PER_DAY : 15 * MS_PER_MIN));

    const existing = editorDraft.id
      ? calendarEvents.find((ev) => ev.id === editorDraft.id) ?? null
      : null;

    const parsedAttendees: Attendee[] = editorDraft.attendeesText
      .split(/[,;\n]+/)
      .map((s) => s.trim())
      .filter((s) => s.includes("@"))
      .map((email) => {
        const prev = existing?.attendees.find(
          (a) => a.email.toLowerCase() === email.toLowerCase()
        );
        return (
          prev ?? {
            email,
            name: null,
            status: "needs_action",
            isOrganizer: false,
            isOptional: false,
            isSelf: false,
          }
        );
      });

    const cal = calendarById[editorDraft.calendarId];
    const now = Date.now();
    const savedEvent: CalendarEvent = {
      id: existing?.id ?? `ev_${now}_${Math.random().toString(36).slice(2, 6)}`,
      calendarId: editorDraft.calendarId,
      accountId: cal?.accountId ?? existing?.accountId ?? null,
      source: cal?.source ?? existing?.source ?? "local",
      remoteId: existing?.remoteId ?? null,
      remoteEtag: existing?.remoteEtag ?? null,
      icalUid: existing?.icalUid ?? null,
      title,
      description: editorDraft.description.trim() || null,
      location: editorDraft.location.trim() || null,
      meetingUrl: editorDraft.meetingUrl.trim() || null,
      startAt,
      endAt,
      allDay: editorDraft.allDay,
      timeZone: existing?.timeZone ?? null,
      recurrence:
        editorDraft.recurrenceFreq === "none"
          ? null
          : {
              rawRrule: `FREQ=${editorDraft.recurrenceFreq.toUpperCase()};INTERVAL=${editorDraft.recurrenceInterval}`,
              frequency: editorDraft.recurrenceFreq,
              interval: Math.max(1, editorDraft.recurrenceInterval),
              count: existing?.recurrence?.count ?? null,
              until: existing?.recurrence?.until ?? null,
              byDay: existing?.recurrence?.byDay ?? [],
              byMonthDay: existing?.recurrence?.byMonthDay ?? [],
            },
      recurrenceMasterId: existing?.recurrenceMasterId ?? null,
      attendees: parsedAttendees,
      organizer: existing?.organizer ?? null,
      myRsvp: existing?.myRsvp ?? "accepted",
      look: editorDraft.look,
      isCancelled: existing?.isCancelled ?? false,
      reminderMinutes: editorDraft.reminderMinutes,
      linkedMessageId: existing?.linkedMessageId ?? null,
      colorOverride: existing?.colorOverride ?? null,
      canEdit: true,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };

    try {
      await saveCalendarEvent(savedEvent);
      if (calendars.length === 0) {
        await refreshCalendar();
      }
      setSelectedEventId(savedEvent.id);
      setEditorDraft(null);
      pushToast({
        label: existing ? `Updated "${title}"` : `Created "${title}"`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 2600,
      });
    } catch (err) {
      pushToast({
        label: `Could not save event: ${extractErrorMessage(err)}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4500,
      });
    }
  };

  const handleSendAiPrompt = (promptOverride?: string) => {
    const text = (promptOverride ?? aiInput).trim();
    if (!text) return;
    setAiInput("");
    const proposal = parseCalendarAssistantPrompt(text, visibleEvents, anchorDate);
    const now = Date.now();
    setAiMessages((prev) => [
      ...prev,
      { id: `u_${now}`, role: "user", text },
      {
        id: `a_${now + 1}`,
        role: "assistant",
        text: proposal.summaryText,
        proposal: proposal.action === "create" ? proposal : undefined,
      },
    ]);
  };

  const handleApproveAiProposal = async (entryId: string, proposal: ParsedCalendarProposal) => {
    if (!proposal.startAt || !proposal.endAt || !proposal.title) return;
    const now = Date.now();
    const cal = calendarById[defaultCalendarId];
    const created: CalendarEvent = {
      id: `ev_ai_${now}`,
      calendarId: defaultCalendarId,
      accountId: cal?.accountId ?? null,
      source: cal?.source ?? "local",
      remoteId: null,
      remoteEtag: null,
      icalUid: null,
      title: proposal.title,
      description: "Scheduled via Poolb AI Calendar Assistant.",
      location: proposal.location ?? null,
      meetingUrl: null,
      startAt: proposal.startAt,
      endAt: proposal.endAt,
      allDay: proposal.allDay ?? false,
      timeZone: null,
      recurrence: null,
      recurrenceMasterId: null,
      attendees: (proposal.attendees ?? []).map((email) => ({
        email,
        name: null,
        status: "needs_action",
        isOrganizer: false,
        isOptional: false,
        isSelf: false,
      })),
      organizer: null,
      myRsvp: "accepted",
      look: proposal.look ?? "standard",
      isCancelled: false,
      reminderMinutes: calSettings.eventReminderMinutes ?? 15,
      linkedMessageId: null,
      colorOverride: null,
      canEdit: true,
      createdAt: now,
      updatedAt: now,
    };

    await saveCalendarEvent(created);
    setAiMessages((prev) =>
      prev.map((m) => (m.id === entryId ? { ...m, applied: true } : m))
    );
    const targetDay = startOfDay(new Date(created.startAt));
    setAnchorDate(targetDay);
    setMiniMonthDate(new Date(targetDay.getFullYear(), targetDay.getMonth(), 1));
    setSelectedEventId(created.id);
    pushToast({
      label: `Scheduled "${created.title}"`,
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2600,
    });
  };

  // Search results for Calendar Search Events
  const searchResults = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    if (!q) return calendarEvents.slice().sort((a, b) => a.startAt - b.startAt).slice(0, 20);
    return calendarEvents
      .filter(
        (ev) =>
          ev.title.toLowerCase().includes(q) ||
          (ev.location?.toLowerCase().includes(q) ?? false) ||
          (ev.description?.toLowerCase().includes(q) ?? false) ||
          ev.attendees.some(
            (a) =>
              a.email.toLowerCase().includes(q) ||
              (a.name?.toLowerCase().includes(q) ?? false)
          )
      )
      .sort((a, b) => a.startAt - b.startAt);
  }, [calendarEvents, searchQuery]);

  // MiniMonth grid days
  const miniMonthDays = useMemo(
    () => buildMonthGrid(miniMonthDate.getFullYear(), miniMonthDate.getMonth(), false),
    [miniMonthDate]
  );

  // Precompute event counts by YYYY-MM-DD for MiniMonth dots & Year heatmap
  const eventCountByDate = useMemo(() => {
    const map = new Map<string, number>();
    for (const ev of visibleEvents) {
      const start = startOfDay(new Date(ev.startAt));
      const end = startOfDay(new Date(Math.max(ev.startAt, ev.endAt - 1)));
      let cursor = start;
      let guard = 0;
      while (cursor.getTime() <= end.getTime() && guard < 31) {
        const key = toLocalDateInput(cursor.getTime());
        map.set(key, (map.get(key) ?? 0) + 1);
        cursor = addDays(cursor, 1);
        guard += 1;
      }
    }
    return map;
  }, [visibleEvents]);

  const todayDate = useMemo(() => startOfDay(new Date(nowTick)), [nowTick]);
  const nowMinutesOfDay = useMemo(() => {
    const d = new Date(nowTick);
    return d.getHours() * 60 + d.getMinutes();
  }, [nowTick]);

  // All-day events spanning visibleGridDays
  const allDayEventsForGrid = useMemo(() => {
    if (visibleGridDays.length === 0) return [];
    const rangeStart = startOfDay(visibleGridDays[0]).getTime();
    const rangeEnd = startOfDay(visibleGridDays[visibleGridDays.length - 1]).getTime() + MS_PER_DAY;
    return visibleEvents.filter(
      (ev) => ev.allDay && ev.endAt > rangeStart && ev.startAt < rangeEnd
    );
  }, [visibleEvents, visibleGridDays]);

  const handleToggleExtraTz = (preset: { ianaZone: string; label: string }) => {
    const exists = extraTimeZones.find((t) => t.ianaZone === preset.ianaZone);
    void updateSettings((prev) => ({
      ...prev,
      calendar: {
        ...prev.calendar,
        extraTimeZones: exists
          ? prev.calendar.extraTimeZones.filter((t) => t.ianaZone !== preset.ianaZone)
          : [
              ...prev.calendar.extraTimeZones,
              {
                id: `tz_${preset.label.toLowerCase()}`,
                ianaZone: preset.ianaZone,
                label: preset.label,
                sortOrder: prev.calendar.extraTimeZones.length,
              } satisfies ExtraTimeZone,
            ],
      },
    }));
  };

  return (
    <div className="flex h-full w-full gap-2 p-2 pt-2 pr-1 pb-1 overflow-hidden bg-[var(--surface-frame)] text-[var(--text-primary)] select-none">
      {/* =================================================================== */}
      {/* LEFT PANE: CalendarSidebar (264px, spring collapsible)              */}
      {/* =================================================================== */}
      <aside
        aria-label="Calendar Sidebar"
        style={{
          width: sidebarOpen ? 264 : 0,
          opacity: sidebarOpen ? 1 : 0,
          transform: sidebarOpen ? "translateX(0)" : "translateX(-40px)",
          transition:
            "width 300ms var(--ease-spring-smooth), opacity 220ms var(--ease-quad-out), transform 300ms var(--ease-spring-smooth)",
        }}
        className={cn(
          "shrink-0 h-full overflow-hidden rounded-[8px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] flex flex-col poolb-pane",
          !sidebarOpen && "border-transparent pointer-events-none"
        )}
      >
        <div className="w-[264px] h-full flex flex-col overflow-hidden">
          {/* Interactive MiniMonth Date Picker */}
          <div className="p-3.5 pb-3">
            <div className="flex items-center justify-between mb-2.5">
              <span className="text-[13px] font-semibold text-[var(--text-primary)] tracking-[-0.01em]">
                {miniMonthDate.toLocaleDateString([], { month: "long", year: "numeric" })}
              </span>
              <div className="flex items-center gap-0.5">
                <button
                  type="button"
                  onClick={() => setMiniMonthDate((d) => addMonths(d, -1))}
                  className="h-6 w-6 rounded-[6px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
                  title="Previous month"
                >
                  <ChevronLeft className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => setMiniMonthDate((d) => addMonths(d, 1))}
                  className="h-6 w-6 rounded-[6px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
                  title="Next month"
                >
                  <ChevronRight className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>

            <div className="grid grid-cols-7 text-center mb-1">
              {WEEKDAY_SINGLE.map((lbl, idx) => (
                <span
                  key={idx}
                  className="text-[10.5px] font-semibold text-[var(--text-tertiary)] py-0.5"
                >
                  {lbl}
                </span>
              ))}
            </div>

            {/* 6 Week Rows with Active Week Banding */}
            <div className="flex flex-col gap-0.5">
              {Array.from({ length: 6 }, (_, rowIdx) => {
                const rowDays = miniMonthDays.slice(rowIdx * 7, rowIdx * 7 + 7);
                const isSelectedWeek =
                  (viewMode === "week" || viewMode === "day") &&
                  rowDays.some((d) => isSameDay(d, anchorDate));
                return (
                  <div
                    key={rowIdx}
                    className={cn(
                      "grid grid-cols-7 items-center rounded-[7px] py-0.5 transition-colors",
                      isSelectedWeek && "bg-[var(--fill-pill)]"
                    )}
                  >
                    {rowDays.map((day) => {
                      const inMonth = day.getMonth() === miniMonthDate.getMonth();
                      const isToday = isSameDay(day, todayDate);
                      const isSelected = isSameDay(day, anchorDate);
                      const hasEvents = (eventCountByDate.get(toLocalDateInput(day.getTime())) ?? 0) > 0;
                      return (
                        <button
                          key={day.toISOString()}
                          type="button"
                          onClick={() => {
                            setAnchorDate(startOfDay(day));
                            setMiniMonthDate(new Date(day.getFullYear(), day.getMonth(), 1));
                            setNavAnimKey((k) => k + 1);
                          }}
                          className={cn(
                            "relative h-7 w-7 mx-auto rounded-full text-[11.5px] font-medium flex flex-col items-center justify-center transition-colors",
                            isToday
                              ? "bg-[var(--accent)] text-white font-semibold"
                              : isSelected
                                ? "bg-[var(--fill-selected)] text-[var(--text-primary)] font-semibold"
                                : inMonth
                                  ? "text-[var(--text-primary)] hover:bg-[var(--fill-hover)]"
                                  : "text-[var(--text-tertiary)] hover:bg-[var(--fill-hover)]"
                          )}
                        >
                          <span>{day.getDate()}</span>
                          {hasEvents && !isToday && (
                            <span className="absolute bottom-0.5 w-1 h-1 rounded-full bg-[var(--accent)] opacity-80" />
                          )}
                        </button>
                      );
                    })}
                  </div>
                );
              })}
            </div>
          </div>

          <div className="h-[1px] bg-[var(--border-separator)] mx-3" />

          {/* Per-Account / Source Calendar Source List */}
          <div className="flex-1 overflow-y-auto px-2.5 py-3 space-y-3">
            {calendarsBySource.map((group) => {
              const collapsed = Boolean(collapsedSources[group.key]);
              return (
                <div key={group.key}>
                  <button
                    type="button"
                    onClick={() =>
                      setCollapsedSources((prev) => ({
                        ...prev,
                        [group.key]: !prev[group.key],
                      }))
                    }
                    className="w-full flex items-center gap-1.5 px-1.5 py-1 text-[11.5px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] rounded-[6px] transition-colors"
                  >
                    <ChevronRight
                      className="w-3.5 h-3.5 chevron-rotate"
                      data-open={!collapsed}
                    />
                    <span className="truncate">{group.label}</span>
                  </button>

                  {!collapsed && (
                    <div className="mt-1 space-y-0.5">
                      {group.items.map((cal) => {
                        const normColor = normalizeCalendarColor(cal.colorHex);
                        return (
                          <button
                            key={cal.id}
                            type="button"
                            onClick={() => void toggleCalendarVisibility(cal.id, !cal.isVisible)}
                            className="w-full flex items-center gap-2.5 px-2 py-1.5 rounded-[9px] hover:bg-[var(--fill-hover)] transition-colors text-left"
                          >
                            {/* Exact 15x15 r=4 colored checkbox per spec-ui.md §2.9.1 */}
                            <span
                              style={{
                                width: 15,
                                height: 15,
                                borderRadius: 4,
                                backgroundColor: cal.isVisible ? normColor : "transparent",
                                border: `1.5px solid ${normColor}`,
                              }}
                              className="shrink-0 inline-flex items-center justify-center transition-colors"
                            >
                              {cal.isVisible && (
                                <Check className="w-2.5 h-2.5 text-white stroke-[3]" />
                              )}
                            </span>
                            <span className="flex-1 truncate text-[12.5px] font-medium text-[var(--text-primary)]">
                              {cal.name}
                            </span>
                            {cal.isPrimary && (
                              <span className="px-1.5 py-0.5 rounded-[5px] text-[10px] font-semibold bg-[var(--fill-pill)] text-[var(--text-secondary)]">
                                Default
                              </span>
                            )}
                          </button>
                        );
                      })}
                    </div>
                  )}
                </div>
              );
            })}
          </div>

          {/* Sidebar Footer: + Add Account */}
          <div className="p-2.5 border-t border-[var(--border-separator)]">
            <button
              type="button"
              onClick={() => openAddAccount()}
              className="w-full h-8 px-2.5 rounded-[9px] flex items-center gap-2 text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] hover:bg-[var(--fill-hover)] transition-colors"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>Add Account</span>
            </button>
          </div>
        </div>
      </aside>

      {/* =================================================================== */}
      {/* CENTER PANE: CalendarPanel (Toolbar + Day/Week/Month/Year Views)    */}
      {/* =================================================================== */}
      <section className="flex-1 min-w-[440px] h-full rounded-[8px] bg-[var(--surface-list)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        {/* Top Toolbar */}
        <header className="px-4 pt-2.5 pb-3 border-b border-[var(--border-separator)] flex items-center justify-between gap-2 flex-wrap">
          <div className="flex items-center gap-2 min-w-0">
            <button
              type="button"
              onClick={() => setSidebarOpen((o) => !o)}
              className={cn(
                "h-8 w-8 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors",
                sidebarOpen && "bg-[var(--fill-pill)] text-[var(--text-primary)]"
              )}
              title="Toggle Calendar Sidebar"
            >
              <PanelLeft className="w-4 h-4" />
            </button>

            <button
              type="button"
              onClick={jumpToToday}
              className="h-7 px-3 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[12px] font-semibold text-[var(--text-primary)] transition-colors"
              title="Jump to Today (T)"
            >
              Today
            </button>

            <div className="flex items-center rounded-full bg-[var(--fill-pill)] p-0.5">
              <button
                type="button"
                onClick={() => navigatePeriod(-1)}
                className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                title="Previous (Ctrl+Left)"
              >
                <ChevronLeft className="w-3.5 h-3.5" />
              </button>
              <button
                type="button"
                onClick={() => navigatePeriod(1)}
                className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                title="Next (Ctrl+Right)"
              >
                <ChevronRight className="w-3.5 h-3.5" />
              </button>
            </div>

            <h1 className="ml-1 text-[16px] font-bold font-display truncate tracking-[-0.01em]">
              {periodTitle}
            </h1>
          </div>

          <div className="flex items-center gap-2">
            {/* Segmented Day | Week | Month | Year Switcher */}
            <div className="flex items-center rounded-[8px] bg-[var(--fill-pill)] p-0.5 text-[12px] font-medium">
              {(
                [
                  { id: "day", label: "Day", hint: "D" },
                  { id: "week", label: "Week", hint: "W" },
                  { id: "month", label: "Month", hint: "M" },
                  { id: "year", label: "Year", hint: "Y" },
                ] as const
              ).map((tab) => {
                const active = viewMode === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => setViewMode(tab.id)}
                    title={`${tab.label} view (${tab.hint})`}
                    className={cn(
                      "px-2.5 h-7 rounded-[6px] transition-colors",
                      active
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)] font-semibold"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    {tab.label}
                  </button>
                );
              })}
              {viewMode === "custom_days" && (
                <span className="px-2.5 h-7 rounded-[6px] inline-flex items-center bg-[var(--accent)] text-white font-semibold">
                  {customDayCount}d
                </span>
              )}
            </div>

            {/* View Options Popover */}
            <div className="relative" ref={viewOptionsRef}>
              <button
                type="button"
                onClick={() => setViewOptionsOpen((v) => !v)}
                className={cn(
                  "h-8 w-8 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors",
                  viewOptionsOpen && "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                )}
                title="View Options"
              >
                <SlidersHorizontal className="w-4 h-4" />
              </button>

              {viewOptionsOpen && (
                <div
                  style={{ boxShadow: "var(--shadow-popover)" }}
                  className="absolute right-0 mt-1.5 w-[256px] rounded-[12px] bg-[var(--surface-popover)] border border-[var(--border-separator)] p-2 z-30 animate-modal-in"
                >
                  <div className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Display
                  </div>
                  <button
                    type="button"
                    onClick={() =>
                      void updateSettings((p) => ({
                        ...p,
                        calendar: { ...p.calendar, showWeekends: !p.calendar.showWeekends },
                      }))
                    }
                    className="w-full flex items-center justify-between px-2 py-1.5 rounded-[7px] text-[12.5px] hover:bg-[var(--fill-hover)]"
                  >
                    <span>Show Weekends</span>
                    <span className="flex items-center gap-2 text-[11px] text-[var(--text-tertiary)]">
                      <span>Ctrl+Shift+E</span>
                      {showWeekends && <Check className="w-3.5 h-3.5 text-[var(--accent)]" />}
                    </span>
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void updateSettings((p) => ({
                        ...p,
                        calendar: { ...p.calendar, showDeclined: !p.calendar.showDeclined },
                      }))
                    }
                    className="w-full flex items-center justify-between px-2 py-1.5 rounded-[7px] text-[12.5px] hover:bg-[var(--fill-hover)]"
                  >
                    <span>Show Declined Events</span>
                    {showDeclined && <Check className="w-3.5 h-3.5 text-[var(--accent)]" />}
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      void updateSettings((p) => ({
                        ...p,
                        calendar: { ...p.calendar, showWeekNumbers: !p.calendar.showWeekNumbers },
                      }))
                    }
                    className="w-full flex items-center justify-between px-2 py-1.5 rounded-[7px] text-[12.5px] hover:bg-[var(--fill-hover)]"
                  >
                    <span>Show Week Numbers</span>
                    {showWeekNumbers && <Check className="w-3.5 h-3.5 text-[var(--accent)]" />}
                  </button>

                  <div className="my-1.5 h-[1px] bg-[var(--border-separator)]" />
                  <div className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Multi-Day Grid (Keys 2–9)
                  </div>
                  <div className="grid grid-cols-4 gap-1 px-1.5 py-1">
                    {[2, 3, 4, 5, 6, 7, 8, 9].map((n) => (
                      <button
                        key={n}
                        type="button"
                        onClick={() => {
                          setViewMode("custom_days", n);
                          setViewOptionsOpen(false);
                        }}
                        className={cn(
                          "h-7 rounded-[6px] text-[12px] font-medium transition-colors",
                          viewMode === "custom_days" && customDayCount === n
                            ? "bg-[var(--accent)] text-white"
                            : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        )}
                      >
                        {n}d
                      </button>
                    ))}
                  </div>

                  <div className="my-1.5 h-[1px] bg-[var(--border-separator)]" />
                  <div className="px-2 py-1 text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                    <Globe className="w-3 h-3" />
                    <span>Extra Time Zones</span>
                  </div>
                  <div className="flex flex-wrap gap-1 px-1.5 py-1">
                    {EXTRA_TZ_PRESETS.map((tz) => {
                      const active = extraTimeZones.some((t) => t.ianaZone === tz.ianaZone);
                      return (
                        <button
                          key={tz.ianaZone}
                          type="button"
                          onClick={() => handleToggleExtraTz(tz)}
                          className={cn(
                            "px-2 h-6 rounded-full text-[11px] font-semibold transition-colors",
                            active
                              ? "bg-[var(--palette-cyan)]/20 text-[var(--palette-cyan)] border border-[var(--palette-cyan)]/50"
                              : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                          )}
                        >
                          {tz.label}
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>

            {/* + New Event CTA Pill */}
            <button
              type="button"
              onClick={() => openNewEventEditor()}
              className="h-8 px-3 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold inline-flex items-center gap-1.5 hover:opacity-90 transition-opacity"
              title="New Event (Ctrl+N)"
            >
              <Plus className="w-3.5 h-3.5 stroke-[2.5]" />
              <span>New Event</span>
            </button>
          </div>
        </header>

        {/* Main Calendar Body */}
        <div
          key={navAnimKey}
          className="flex-1 min-h-0 flex flex-col overflow-hidden"
          style={{ animation: "poolb-modal-in 240ms var(--ease-spring-smooth) both" }}
        >
          {/* ============================================================= */}
          {/* VIEW 1: Day / Week / Custom-Days Time Grid                    */}
          {/* ============================================================= */}
          {(viewMode === "day" || viewMode === "week" || viewMode === "custom_days") && (
            <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
              {/* Day Column Header Strip (60px height) */}
              <div className="flex shrink-0 border-b border-[var(--border-separator)] bg-[var(--surface-list)]">
                {/* Extra Timezones Header Columns (54px each) */}
                {extraTimeZones.map((tz) => (
                  <div
                    key={tz.id}
                    style={{ width: 54 }}
                    className="shrink-0 h-[60px] border-r border-[var(--border-separator)] flex flex-col items-center justify-end pb-2 text-[10.5px] font-semibold text-[var(--palette-cyan)]"
                    title={tz.ianaZone}
                  >
                    {tz.label}
                  </div>
                ))}

                {/* Primary Timezone Gutter Header (62px) */}
                <div
                  style={{ width: 62 }}
                  className="shrink-0 h-[60px] border-r border-[var(--border-separator)] flex flex-col items-center justify-end pb-2 text-[10.5px] font-semibold text-[var(--text-tertiary)]"
                >
                  {showWeekNumbers && visibleGridDays[0]
                    ? `W${getIsoWeekNumber(visibleGridDays[0])}`
                    : "Local"}
                </div>

                {/* Visible Day Columns */}
                <div
                  className="flex-1 grid"
                  style={{
                    gridTemplateColumns: `repeat(${visibleGridDays.length}, minmax(0, 1fr))`,
                  }}
                >
                  {visibleGridDays.map((day) => {
                    const isToday = isSameDay(day, todayDate);
                    return (
                      <button
                        key={day.toISOString()}
                        type="button"
                        onClick={() => setAnchorDate(startOfDay(day))}
                        className="h-[60px] border-r last:border-r-0 border-[var(--border-separator)] flex flex-col items-center justify-center gap-1 hover:bg-[var(--fill-hover)] transition-colors"
                      >
                        <span
                          className={cn(
                            "text-[11px] font-semibold uppercase tracking-wider",
                            isToday ? "text-[var(--accent)]" : "text-[var(--text-secondary)]"
                          )}
                        >
                          {WEEKDAY_LABELS[day.getDay()]}
                        </span>
                        <span
                          className={cn(
                            "h-7 min-w-7 px-1.5 rounded-full text-[14px] font-bold inline-flex items-center justify-center",
                            isToday
                              ? "bg-[var(--accent)] text-white"
                              : "text-[var(--text-primary)]"
                          )}
                        >
                          {day.getDate()}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </div>

              {/* All-Day Events Strip */}
              {allDayEventsForGrid.length > 0 && (
                <div className="flex shrink-0 border-b border-[var(--border-separator)] bg-[var(--surface-sidebar)]/40">
                  {extraTimeZones.map((tz) => (
                    <div
                      key={tz.id}
                      style={{ width: 54 }}
                      className="shrink-0 border-r border-[var(--border-separator)]"
                    />
                  ))}
                  <div
                    style={{ width: 62 }}
                    className="shrink-0 border-r border-[var(--border-separator)] px-1.5 py-1.5 text-[10px] font-semibold text-[var(--text-tertiary)] text-right"
                  >
                    all-day
                  </div>
                  <div
                    className="flex-1 grid py-1 px-1 gap-1"
                    style={{
                      gridTemplateColumns: `repeat(${visibleGridDays.length}, minmax(0, 1fr))`,
                    }}
                  >
                    {visibleGridDays.map((day) => {
                      const dayStart = startOfDay(day).getTime();
                      const dayEnd = dayStart + MS_PER_DAY;
                      const matching = allDayEventsForGrid.filter(
                        (e) => e.startAt < dayEnd && e.endAt > dayStart
                      );
                      return (
                        <div key={day.toISOString()} className="flex flex-col gap-1 min-w-0">
                          {matching.slice(0, 6).map((ev) => {
                            const calColor =
                              ev.colorOverride ?? calendarById[ev.calendarId]?.colorHex ?? "#0A84FF";
                            const look = getEventLookStyles(
                              ev.look,
                              calColor,
                              ev.myRsvp === "declined" || ev.isCancelled
                            );
                            const isSelected = selectedEventId === ev.id;
                            return (
                              <button
                                key={ev.id}
                                type="button"
                                onClick={() => handleSelectEvent(ev)}
                                onContextMenu={(e) => openEventContextMenu(e, ev)}
                                style={look.containerStyle}
                                className={cn(
                                  "h-[20px] px-1.5 rounded-[5px] text-[11px] font-semibold flex items-center gap-1.5 truncate text-left transition-all",
                                  isSelected && "ring-1.5 ring-[var(--text-primary)]"
                                )}
                              >
                                <span
                                  style={look.dotStyle}
                                  className="w-[7px] h-[7px] rounded-full shrink-0"
                                />
                                <span
                                  className={cn(
                                    "truncate",
                                    (ev.myRsvp === "declined" || ev.isCancelled) && "line-through"
                                  )}
                                >
                                  {ev.title}
                                </span>
                              </button>
                            );
                          })}
                          {matching.length > 6 && (
                            <span className="text-[10px] text-[var(--text-tertiary)] px-1">
                              +{matching.length - 6} more
                            </span>
                          )}
                        </div>
                      );
                    })}
                  </div>
                </div>
              )}

              {/* Scrollable 24-Hour Time Grid */}
              <div ref={timeGridScrollRef} className="flex-1 min-h-0 overflow-y-auto relative">
                <div className="flex" style={{ height: 24 * HOUR_HEIGHT }}>
                  {/* Extra Timezone Columns (54px each) */}
                  {extraTimeZones.map((tz) => (
                    <div
                      key={tz.id}
                      style={{ width: 54 }}
                      className="shrink-0 relative border-r border-[var(--border-separator)] bg-[var(--surface-sidebar)]/25"
                    >
                      {HOURS.map((hr) => (
                        <div
                          key={hr}
                          style={{ top: hr * HOUR_HEIGHT, height: HOUR_HEIGHT }}
                          className="absolute inset-x-0 pr-1.5 text-right text-[10px] font-medium text-[var(--text-tertiary)] -translate-y-2 tabular-nums"
                        >
                          {hr > 0 ? formatHourLabel(hr, tz.ianaZone) : ""}
                        </div>
                      ))}
                    </div>
                  ))}

                  {/* Primary Local Hour Gutter (62px) */}
                  <div
                    style={{ width: 62 }}
                    className="shrink-0 relative border-r border-[var(--border-separator)]"
                  >
                    {HOURS.map((hr) => (
                      <div
                        key={hr}
                        style={{ top: hr * HOUR_HEIGHT, height: HOUR_HEIGHT }}
                        className="absolute inset-x-0 pr-2 text-right text-[10.5px] font-medium text-[var(--text-secondary)] -translate-y-2 tabular-nums"
                      >
                        {hr > 0 ? formatHourLabel(hr) : ""}
                      </div>
                    ))}
                  </div>

                  {/* Day Columns Grid */}
                  <div
                    className="flex-1 grid relative"
                    style={{
                      gridTemplateColumns: `repeat(${visibleGridDays.length}, minmax(0, 1fr))`,
                    }}
                  >
                    {visibleGridDays.map((day) => {
                      const isToday = isSameDay(day, todayDate);
                      const positioned = layoutDayEvents(visibleEvents, day);

                      return (
                        <div
                          key={day.toISOString()}
                          className="relative border-r last:border-r-0 border-[var(--border-separator)]"
                          onClick={(e) => {
                            if (e.target !== e.currentTarget) return;
                            const rect = e.currentTarget.getBoundingClientRect();
                            const y = Math.max(0, e.clientY - rect.top);
                            const rawMin = (y / HOUR_HEIGHT) * 60;
                            const snappedMin = Math.floor(rawMin / 15) * 15;
                            const startMs =
                              startOfDay(day).getTime() + snappedMin * MS_PER_MIN;
                            openNewEventEditor(startMs, false);
                          }}
                        >
                          {/* Hour & Half-Hour Hairlines */}
                          {HOURS.map((hr) => (
                            <div
                              key={hr}
                              style={{ top: hr * HOUR_HEIGHT, height: HOUR_HEIGHT }}
                              className="pointer-events-none absolute inset-x-0 border-t border-[var(--border-separator)]"
                            >
                              <div
                                style={{ top: HOUR_HEIGHT / 2 }}
                                className="absolute inset-x-0 border-t border-dashed border-[var(--border-separator)] opacity-45"
                              />
                            </div>
                          ))}

                          {/* Live Red Current-Time Indicator */}
                          {isToday && (
                            <div
                              style={{ top: (nowMinutesOfDay / 60) * HOUR_HEIGHT }}
                              className="pointer-events-none absolute inset-x-0 z-20 flex items-center"
                            >
                              <span className="w-2 h-2 -ml-1 rounded-full bg-[#FF453A] shrink-0" />
                              <div className="flex-1 h-[1.5px] bg-[#FF453A]" />
                            </div>
                          )}

                          {/* Positioned Timed Event Blocks */}
                          {positioned.map(({ event, topMin, durationMin, col, colCount }) => {
                            const calColor =
                              event.colorOverride ??
                              calendarById[event.calendarId]?.colorHex ??
                              "#0A84FF";
                            const isDeclined =
                              event.myRsvp === "declined" || event.isCancelled;
                            const look = getEventLookStyles(event.look, calColor, isDeclined);
                            const isSelected = selectedEventId === event.id;
                            const topPx = (topMin / 60) * HOUR_HEIGHT;
                            const heightPx = Math.max(22, (durationMin / 60) * HOUR_HEIGHT - 2);
                            const widthPct = 100 / colCount;
                            const leftPct = col * widthPct;

                            return (
                              <button
                                key={event.id}
                                type="button"
                                onClick={(e) => {
                                  e.stopPropagation();
                                  handleSelectEvent(event);
                                }}
                                onContextMenu={(e) => openEventContextMenu(e, event)}
                                style={{
                                  ...look.containerStyle,
                                  top: topPx + 1,
                                  height: heightPx,
                                  left: `calc(${leftPct}% + 2px)`,
                                  width: `calc(${widthPct}% - 4px)`,
                                }}
                                className={cn(
                                  "absolute z-10 rounded-[7px] px-2 py-1 text-left overflow-hidden flex flex-col gap-0.5 transition-shadow",
                                  isSelected && "ring-2 ring-[var(--text-primary)] z-20"
                                )}
                              >
                                <div className="flex items-center gap-1.5 min-w-0">
                                  <span
                                    style={look.dotStyle}
                                    className="w-[7px] h-[7px] rounded-full shrink-0"
                                  />
                                  <span
                                    className={cn(
                                      "text-[11.5px] font-semibold text-[var(--text-primary)] truncate leading-tight",
                                      isDeclined && "line-through"
                                    )}
                                  >
                                    {event.title}
                                  </span>
                                </div>
                                {heightPx >= 36 && (
                                  <span className="text-[10.5px] text-[var(--text-secondary)] truncate pl-3 tabular-nums">
                                    {formatTimeRange(event.startAt, event.endAt, false)}
                                    {event.location ? ` · ${event.location}` : ""}
                                  </span>
                                )}
                              </button>
                            );
                          })}
                        </div>
                      );
                    })}
                  </div>
                </div>
              </div>
            </div>
          )}

          {/* ============================================================= */}
          {/* VIEW 2: Month Grid View                                       */}
          {/* ============================================================= */}
          {viewMode === "month" && (
            <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
              <div className="flex border-b border-[var(--border-separator)] shrink-0">
                {showWeekNumbers && (
                  <div className="w-8 shrink-0 py-2 text-center text-[10.5px] font-semibold text-[var(--text-tertiary)] border-r border-[var(--border-separator)]">
                    Wk
                  </div>
                )}
                <div
                  className="flex-1 grid"
                  style={{
                    gridTemplateColumns: `repeat(${showWeekends ? 7 : 5}, minmax(0, 1fr))`,
                  }}
                >
                  {WEEKDAY_LABELS.filter((_, idx) => showWeekends || (idx !== 0 && idx !== 6)).map(
                    (lbl) => (
                      <div
                        key={lbl}
                        className="py-2 text-center text-[11px] font-semibold uppercase tracking-wider text-[var(--text-secondary)] border-r last:border-r-0 border-[var(--border-separator)]"
                      >
                        {lbl}
                      </div>
                    )
                  )}
                </div>
              </div>

              <div className="flex-1 min-h-0 grid grid-rows-6">
                {Array.from({ length: 6 }, (_, rowIdx) => {
                  const grid = buildMonthGrid(anchorDate.getFullYear(), anchorDate.getMonth(), false);
                  const rowDays = grid
                    .slice(rowIdx * 7, rowIdx * 7 + 7)
                    .filter((d) => showWeekends || (d.getDay() !== 0 && d.getDay() !== 6));

                  return (
                    <div
                      key={rowIdx}
                      className="flex border-b last:border-b-0 border-[var(--border-separator)] min-h-0"
                    >
                      {showWeekNumbers && rowDays[0] && (
                        <div className="w-8 shrink-0 pt-2 text-center text-[10.5px] font-medium text-[var(--text-tertiary)] border-r border-[var(--border-separator)] tabular-nums">
                          {getIsoWeekNumber(rowDays[0])}
                        </div>
                      )}
                      <div
                        className="flex-1 grid min-h-0"
                        style={{
                          gridTemplateColumns: `repeat(${rowDays.length}, minmax(0, 1fr))`,
                        }}
                      >
                        {rowDays.map((day) => {
                          const inMonth = day.getMonth() === anchorDate.getMonth();
                          const isToday = isSameDay(day, todayDate);
                          const dayStart = startOfDay(day).getTime();
                          const dayEnd = dayStart + MS_PER_DAY;
                          const dayEvents = visibleEvents
                            .filter((e) => e.startAt < dayEnd && e.endAt > dayStart)
                            .sort((a, b) => Number(b.allDay) - Number(a.allDay) || a.startAt - b.startAt);

                          return (
                            <div
                              key={day.toISOString()}
                              onClick={() => openNewEventEditor(dayStart + 10 * MS_PER_HOUR, false)}
                              className={cn(
                                "p-1.5 border-r last:border-r-0 border-[var(--border-separator)] flex flex-col gap-1 overflow-hidden cursor-pointer hover:bg-[var(--fill-hover)]/60 transition-colors",
                                !inMonth && "opacity-45"
                              )}
                            >
                              <div className="flex items-center justify-between">
                                <button
                                  type="button"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    setAnchorDate(startOfDay(day));
                                    setViewMode("day");
                                  }}
                                  className={cn(
                                    "h-6 min-w-6 px-1.5 rounded-full text-[11.5px] font-semibold inline-flex items-center justify-center",
                                    isToday
                                      ? "bg-[var(--accent)] text-white"
                                      : "text-[var(--text-primary)] hover:bg-[var(--fill-selected)]"
                                  )}
                                >
                                  {day.getDate()}
                                </button>
                              </div>

                              <div className="flex flex-col gap-0.5 min-h-0 overflow-hidden">
                                {dayEvents.slice(0, 3).map((ev) => {
                                  const calColor =
                                    ev.colorOverride ??
                                    calendarById[ev.calendarId]?.colorHex ??
                                    "#0A84FF";
                                  const isDeclined =
                                    ev.myRsvp === "declined" || ev.isCancelled;
                                  const look = getEventLookStyles(ev.look, calColor, isDeclined);
                                  return (
                                    <button
                                      key={ev.id}
                                      type="button"
                                      onClick={(e) => {
                                        e.stopPropagation();
                                        handleSelectEvent(ev);
                                      }}
                                      onContextMenu={(e) => openEventContextMenu(e, ev)}
                                      style={look.containerStyle}
                                      className="h-[19px] px-1.5 rounded-[4px] flex items-center gap-1 text-[10.5px] font-medium truncate text-left"
                                    >
                                      <span
                                        style={look.dotStyle}
                                        className="w-[6px] h-[6px] rounded-full shrink-0"
                                      />
                                      <span
                                        className={cn(
                                          "truncate",
                                          isDeclined && "line-through"
                                        )}
                                      >
                                        {ev.title}
                                      </span>
                                    </button>
                                  );
                                })}
                                {dayEvents.length > 3 && (
                                  <button
                                    type="button"
                                    onClick={(e) => {
                                      e.stopPropagation();
                                      setAnchorDate(startOfDay(day));
                                      setViewMode("day");
                                    }}
                                    className="text-[10px] font-semibold text-[var(--text-secondary)] hover:text-[var(--text-primary)] text-left px-1"
                                  >
                                    +{dayEvents.length - 3} more
                                  </button>
                                )}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}

          {/* ============================================================= */}
          {/* VIEW 3: Year 12-Month Heatmap Grid                            */}
          {/* ============================================================= */}
          {viewMode === "year" && (
            <div className="flex-1 min-h-0 overflow-y-auto p-4">
              <div className="grid grid-cols-3 xl:grid-cols-4 gap-4">
                {Array.from({ length: 12 }, (_, monthIdx) => {
                  const monthDate = new Date(anchorDate.getFullYear(), monthIdx, 1);
                  const days = buildMonthGrid(anchorDate.getFullYear(), monthIdx, false);
                  return (
                    <div
                      key={monthIdx}
                      className="rounded-[10px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] p-3"
                    >
                      <button
                        type="button"
                        onClick={() => {
                          setAnchorDate(monthDate);
                          setMiniMonthDate(monthDate);
                          setViewMode("month");
                        }}
                        className="text-[13px] font-semibold text-[var(--text-primary)] hover:text-[var(--accent)] mb-2 block"
                      >
                        {monthDate.toLocaleDateString([], { month: "long" })}
                      </button>

                      <div className="grid grid-cols-7 gap-0.5 text-center mb-1">
                        {WEEKDAY_SINGLE.map((w, i) => (
                          <span key={i} className="text-[9.5px] font-semibold text-[var(--text-tertiary)]">
                            {w}
                          </span>
                        ))}
                      </div>

                      <div className="grid grid-cols-7 gap-0.5">
                        {days.map((d) => {
                          const inMonth = d.getMonth() === monthIdx;
                          const isToday = isSameDay(d, todayDate);
                          const count = inMonth
                            ? eventCountByDate.get(toLocalDateInput(d.getTime())) ?? 0
                            : 0;
                          const heatBg =
                            count >= 4
                              ? "rgba(10, 132, 255, 0.72)"
                              : count === 3
                                ? "rgba(10, 132, 255, 0.52)"
                                : count === 2
                                  ? "rgba(10, 132, 255, 0.34)"
                                  : count === 1
                                    ? "rgba(10, 132, 255, 0.18)"
                                    : undefined;

                          return (
                            <button
                              key={d.toISOString()}
                              type="button"
                              disabled={!inMonth}
                              title={
                                inMonth
                                  ? `${d.toLocaleDateString([], { month: "short", day: "numeric" })}: ${count} event${count === 1 ? "" : "s"}`
                                  : undefined
                              }
                              onClick={() => {
                                setAnchorDate(startOfDay(d));
                                setMiniMonthDate(new Date(d.getFullYear(), d.getMonth(), 1));
                                setViewMode("day");
                              }}
                              style={heatBg && !isToday ? { backgroundColor: heatBg } : undefined}
                              className={cn(
                                "h-6 w-full rounded-[5px] text-[10.5px] font-medium flex items-center justify-center transition-colors",
                                !inMonth && "opacity-0 pointer-events-none",
                                isToday
                                  ? "bg-[var(--accent)] text-white font-bold"
                                  : count > 0
                                    ? "text-[var(--text-primary)] font-semibold"
                                    : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)]"
                              )}
                            >
                              {d.getDate()}
                            </button>
                          );
                        })}
                      </div>
                    </div>
                  );
                })}
              </div>
            </div>
          )}
        </div>
      </section>

      {/* =================================================================== */}
      {/* RESIZE HANDLE                                                       */}
      {/* =================================================================== */}
      <div
        role="separator"
        aria-orientation="vertical"
        data-dragging={resizingInspector}
        onMouseDown={() => setResizingInspector(true)}
        onDoubleClick={() => setInspectorWidth(324)}
        className="resize-handle"
        title="Drag to resize inspector (double-click to reset)"
      />

      {/* =================================================================== */}
      {/* RIGHT PANE: CalendarInspector (AI | Manual + Search Events)         */}
      {/* =================================================================== */}
      <aside
        style={{ width: inspectorWidth }}
        className="shrink-0 h-full rounded-[8px] bg-[var(--surface-assistant)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane"
      >
        {/* Inspector Top Header: Segmented AI | Manual Pill + Search Circle */}
        <div className="px-3 py-2.5 border-b border-[var(--border-separator)] flex items-center justify-between gap-2 shrink-0">
          <div className="flex-1 flex items-center rounded-full bg-[var(--fill-pill)] p-0.5">
            <button
              type="button"
              onClick={() => {
                setSearchOpen(false);
                setInspectorTab("ai");
              }}
              className={cn(
                "flex-1 h-7 rounded-full text-[12px] font-semibold inline-flex items-center justify-center gap-1.5 transition-colors",
                !searchOpen && inspectorTab === "ai"
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              )}
            >
              <Sparkles className="w-3.5 h-3.5 text-[var(--palette-purple)]" />
              <span>AI</span>
            </button>
            <button
              type="button"
              onClick={() => {
                setSearchOpen(false);
                setInspectorTab("manual");
              }}
              className={cn(
                "flex-1 h-7 rounded-full text-[12px] font-semibold inline-flex items-center justify-center gap-1.5 transition-colors",
                !searchOpen && inspectorTab === "manual"
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              )}
            >
              <CalendarIcon className="w-3.5 h-3.5" />
              <span>Manual</span>
            </button>
          </div>

          <button
            type="button"
            onClick={() => setSearchOpen((o) => !o)}
            className={cn(
              "h-8 w-8 rounded-full inline-flex items-center justify-center transition-colors shrink-0",
              searchOpen
                ? "bg-[var(--accent)] text-white"
                : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            )}
            title="Search Calendar Events"
          >
            <Search className="w-3.5 h-3.5" />
          </button>
        </div>

        {/* INSPECTOR MODE A: Search Events */}
        {searchOpen ? (
          <div className="flex-1 min-h-0 flex flex-col p-3 gap-2.5 overflow-hidden">
            <div className="relative">
              <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
              <input
                type="text"
                autoFocus
                value={searchQuery}
                onChange={(e) => setSearchQuery(e.target.value)}
                placeholder="Search events, places, guests…"
                className="w-full h-8 pl-8 pr-7 rounded-full bg-[var(--fill-pill)] text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
              />
              {searchQuery && (
                <button
                  type="button"
                  onClick={() => setSearchQuery("")}
                  className="absolute right-2 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
                >
                  <X className="w-3.5 h-3.5" />
                </button>
              )}
            </div>

            <div className="flex-1 overflow-y-auto space-y-1.5">
              {searchResults.length === 0 ? (
                <div className="py-12 text-center text-[12.5px] text-[var(--text-secondary)]">
                  No matching events found.
                </div>
              ) : (
                searchResults.map((ev) => {
                  const col = normalizeCalendarColor(
                    ev.colorOverride ?? calendarById[ev.calendarId]?.colorHex ?? "#0A84FF"
                  );
                  return (
                    <button
                      key={ev.id}
                      type="button"
                      onClick={() => {
                        const d = startOfDay(new Date(ev.startAt));
                        setAnchorDate(d);
                        setMiniMonthDate(new Date(d.getFullYear(), d.getMonth(), 1));
                        handleSelectEvent(ev);
                      }}
                      className="w-full p-2.5 rounded-[10px] bg-[var(--fill-hover)]/60 hover:bg-[var(--fill-hover)] text-left flex items-start gap-2.5 transition-colors"
                    >
                      <span
                        style={{ backgroundColor: col }}
                        className="w-2 h-2 rounded-full mt-1.5 shrink-0"
                      />
                      <div className="min-w-0 flex-1">
                        <div className="text-[12.5px] font-semibold truncate">{ev.title}</div>
                        <div className="text-[11px] text-[var(--text-secondary)]">
                          {new Date(ev.startAt).toLocaleDateString([], {
                            weekday: "short",
                            month: "short",
                            day: "numeric",
                          })}{" "}
                          · {formatTimeRange(ev.startAt, ev.endAt, ev.allDay)}
                        </div>
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>
        ) : inspectorTab === "ai" ? (
          /* INSPECTOR MODE B: Interactive AI Calendar Assistant */
          <div className="flex-1 min-h-0 flex flex-col overflow-hidden">
            <div className="flex-1 overflow-y-auto p-3.5 space-y-3 select-text">
              <div className="flex flex-wrap gap-1.5">
                {AI_QUICK_PROMPTS.map((chip) => (
                  <button
                    key={chip}
                    type="button"
                    onClick={() => handleSendAiPrompt(chip)}
                    className="px-2.5 py-1 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors text-left"
                  >
                    {chip}
                  </button>
                ))}
              </div>

              {aiMessages.map((msg) => (
                <div
                  key={msg.id}
                  className={cn(
                    "flex flex-col gap-1.5",
                    msg.role === "user" ? "items-end" : "items-start"
                  )}
                >
                  <div
                    className={cn(
                      "max-w-[92%] rounded-[12px] px-3 py-2 text-[12.5px] leading-relaxed whitespace-pre-line",
                      msg.role === "user"
                        ? "bg-[var(--accent)] text-white"
                        : "bg-[var(--fill-pill)] text-[var(--text-primary)]"
                    )}
                  >
                    {msg.text.replace(/\*\*/g, "")}
                  </div>

                  {/* Interactive Event Approval Card */}
                  {msg.proposal && msg.proposal.startAt && msg.proposal.endAt && (
                    <div className="w-full rounded-[12px] border border-[var(--border-separator)] bg-[var(--surface-list)] p-3 space-y-2">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[12.5px] font-semibold text-[var(--text-primary)] truncate">
                          {msg.proposal.title}
                        </span>
                        <span className="px-1.5 py-0.5 rounded-[5px] text-[10px] font-semibold bg-[var(--palette-purple)]/20 text-[var(--palette-purple)]">
                          Draft Event
                        </span>
                      </div>
                      <div className="text-[11.5px] text-[var(--text-secondary)] space-y-1">
                        <div className="flex items-center gap-1.5">
                          <Clock className="w-3.5 h-3.5 shrink-0" />
                          <span>
                            {new Date(msg.proposal.startAt).toLocaleDateString([], {
                              weekday: "short",
                              month: "short",
                              day: "numeric",
                            })}{" "}
                            · {formatTimeRange(msg.proposal.startAt, msg.proposal.endAt, false)}
                          </span>
                        </div>
                        {msg.proposal.location && (
                          <div className="flex items-center gap-1.5">
                            <MapPin className="w-3.5 h-3.5 shrink-0" />
                            <span>{msg.proposal.location}</span>
                          </div>
                        )}
                        {msg.proposal.attendees && msg.proposal.attendees.length > 0 && (
                          <div className="flex items-center gap-1.5">
                            <Users className="w-3.5 h-3.5 shrink-0" />
                            <span className="truncate">{msg.proposal.attendees.join(", ")}</span>
                          </div>
                        )}
                      </div>

                      {msg.applied ? (
                        <div className="flex items-center gap-1.5 text-[11.5px] font-semibold text-[var(--palette-green)] pt-1">
                          <Check className="w-3.5 h-3.5" />
                          <span>Added to Calendar</span>
                        </div>
                      ) : msg.dismissed ? (
                        <div className="text-[11px] text-[var(--text-tertiary)] pt-1">Dismissed</div>
                      ) : (
                        <div className="flex items-center gap-2 pt-1">
                          <button
                            type="button"
                            onClick={() => void handleApproveAiProposal(msg.id, msg.proposal!)}
                            className="flex-1 h-7 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[11.5px] font-semibold hover:opacity-90 transition-opacity"
                          >
                            Approve &amp; Add
                          </button>
                          <button
                            type="button"
                            onClick={() =>
                              setAiMessages((prev) =>
                                prev.map((m) => (m.id === msg.id ? { ...m, dismissed: true } : m))
                              )
                            }
                            className="h-7 px-3 rounded-full bg-[var(--fill-pill)] text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                          >
                            Dismiss
                          </button>
                        </div>
                      )}
                    </div>
                  )}
                </div>
              ))}
            </div>

            <form
              onSubmit={(e) => {
                e.preventDefault();
                handleSendAiPrompt();
              }}
              className="p-3 border-t border-[var(--border-separator)]"
            >
              <div className="flex items-center gap-1.5 rounded-[14px] bg-[var(--fill-pill)] px-3 py-1.5 border border-[var(--border-separator)] focus-within:border-[var(--accent)]">
                <input
                  type="text"
                  value={aiInput}
                  onChange={(e) => setAiInput(e.target.value)}
                  placeholder="Schedule lunch with Alex Tue 1pm…"
                  className="flex-1 bg-transparent text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                />
                <button
                  type="submit"
                  disabled={!aiInput.trim()}
                  className="h-7 w-7 rounded-full bg-[var(--accent)] text-white inline-flex items-center justify-center disabled:opacity-35 transition-opacity"
                >
                  <Send className="w-3.5 h-3.5" />
                </button>
              </div>
            </form>
          </div>
        ) : editorDraft ? (
          /* INSPECTOR MODE C: Inline Event Editor */
          <form
            onSubmit={handleSaveEditor}
            className="flex-1 min-h-0 flex flex-col overflow-hidden"
          >
            <div className="px-3.5 py-2.5 border-b border-[var(--border-separator)] flex items-center justify-between">
              <span className="text-[13px] font-semibold">
                {editorDraft.id ? "Edit Event" : "New Event"}
              </span>
              <button
                type="button"
                onClick={() => setEditorDraft(null)}
                className="h-6 w-6 rounded-[6px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)]"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-3.5 space-y-3 text-[12.5px]">
              <input
                type="text"
                autoFocus
                required
                value={editorDraft.title}
                onChange={(e) => setEditorDraft({ ...editorDraft, title: e.target.value })}
                placeholder="Event title"
                className="w-full h-9 px-3 rounded-[9px] bg-[var(--fill-pill)] text-[13.5px] font-semibold text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
              />

              {/* All-day switch */}
              <label className="flex items-center justify-between px-1 cursor-pointer">
                <span className="text-[var(--text-secondary)] font-medium">All-day event</span>
                <input
                  type="checkbox"
                  checked={editorDraft.allDay}
                  onChange={(e) => setEditorDraft({ ...editorDraft, allDay: e.target.checked })}
                  className="h-4 w-4 accent-[var(--accent)] rounded"
                />
              </label>

              {/* Start / End Date & Time (Universal Poolb Pickers) */}
              <div className="space-y-2 rounded-[12px] border border-[var(--border-separator)] bg-[var(--fill-pill)]/50 p-2.5">
                <div className="flex items-center gap-2">
                  <span className="w-11 shrink-0 text-[11.5px] font-medium text-[var(--text-secondary)]">
                    Starts
                  </span>
                  <PoolbDatePicker
                    ariaLabel="Start date"
                    value={editorDraft.startDate}
                    onChange={(nextStartDate) => {
                      const nextStartMs = combineDateAndTime(nextStartDate, editorDraft.startTime);
                      const curEndMs = combineDateAndTime(editorDraft.endDate, editorDraft.endTime);
                      const needsEndBump = nextStartMs >= curEndMs;
                      const bumpedEnd = new Date(nextStartMs + MS_PER_HOUR);
                      setEditorDraft({
                        ...editorDraft,
                        startDate: nextStartDate,
                        endDate: needsEndBump ? toLocalDateInput(bumpedEnd.getTime()) : editorDraft.endDate,
                        endTime: needsEndBump && !editorDraft.allDay ? toLocalTimeInput(bumpedEnd.getTime()) : editorDraft.endTime,
                      });
                    }}
                    className="min-w-0 flex-1"
                  />
                  {!editorDraft.allDay && (
                    <PoolbTimePicker
                      ariaLabel="Start time"
                      value={editorDraft.startTime}
                      onChange={(nextStartTime) => {
                        const nextStartMs = combineDateAndTime(editorDraft.startDate, nextStartTime);
                        const curEndMs = combineDateAndTime(editorDraft.endDate, editorDraft.endTime);
                        const needsEndBump = nextStartMs >= curEndMs;
                        const bumpedEnd = new Date(nextStartMs + MS_PER_HOUR);
                        setEditorDraft({
                          ...editorDraft,
                          startTime: nextStartTime,
                          endDate: needsEndBump ? toLocalDateInput(bumpedEnd.getTime()) : editorDraft.endDate,
                          endTime: needsEndBump ? toLocalTimeInput(bumpedEnd.getTime()) : editorDraft.endTime,
                        });
                      }}
                      className="w-[104px] shrink-0"
                    />
                  )}
                </div>
                <div className="flex items-center gap-2">
                  <span className="w-11 shrink-0 text-[11.5px] font-medium text-[var(--text-secondary)]">
                    Ends
                  </span>
                  <PoolbDatePicker
                    ariaLabel="End date"
                    value={editorDraft.endDate}
                    onChange={(nextEndDate) =>
                      setEditorDraft({ ...editorDraft, endDate: nextEndDate })
                    }
                    className="min-w-0 flex-1"
                  />
                  {!editorDraft.allDay && (
                    <PoolbTimePicker
                      ariaLabel="End time"
                      value={editorDraft.endTime}
                      onChange={(nextEndTime) =>
                        setEditorDraft({ ...editorDraft, endTime: nextEndTime })
                      }
                      className="w-[104px] shrink-0"
                    />
                  )}
                </div>
              </div>

              {/* Calendar Picker */}
              <div className="space-y-1">
                <label className="text-[11px] font-semibold text-[var(--text-secondary)]">
                  Calendar
                </label>
                <PoolbSelect
                  ariaLabel="Calendar"
                  value={editorDraft.calendarId}
                  options={
                    calendars.length > 0
                      ? calendars.map((c) => ({
                          value: c.id,
                          label: c.name,
                          dotColor: normalizeCalendarColor(c.colorHex),
                        }))
                      : [{ value: "cal_personal", label: "Personal", dotColor: "#3E62FF" }]
                  }
                  onChange={(calendarId) => setEditorDraft({ ...editorDraft, calendarId })}
                />
              </div>

              {/* Availability / Visual Look & Recurrence */}
              <div className="grid grid-cols-2 gap-2">
                <div className="space-y-1">
                  <label className="text-[11px] font-semibold text-[var(--text-secondary)]">
                    Show As
                  </label>
                  <PoolbSelect<CalendarEventLook>
                    ariaLabel="Show As"
                    value={editorDraft.look}
                    options={[
                      { value: "standard", label: "Busy" },
                      { value: "awaiting", label: "Tentative" },
                      { value: "free", label: "Free" },
                    ]}
                    onChange={(look) => setEditorDraft({ ...editorDraft, look })}
                  />
                </div>

                <div className="space-y-1">
                  <label className="text-[11px] font-semibold text-[var(--text-secondary)]">
                    Repeat
                  </label>
                  <PoolbSelect<RecurrenceFrequency | "none">
                    ariaLabel="Repeat"
                    value={editorDraft.recurrenceFreq}
                    options={[
                      { value: "none", label: "Never" },
                      { value: "daily", label: "Daily" },
                      { value: "weekly", label: "Weekly" },
                      { value: "monthly", label: "Monthly" },
                      { value: "yearly", label: "Yearly" },
                    ]}
                    onChange={(recurrenceFreq) =>
                      setEditorDraft({ ...editorDraft, recurrenceFreq })
                    }
                  />
                </div>
              </div>

              {/* Location & Meeting Link */}
              <div className="space-y-2">
                <input
                  type="text"
                  value={editorDraft.location}
                  onChange={(e) => setEditorDraft({ ...editorDraft, location: e.target.value })}
                  placeholder="Location or room"
                  className="w-full h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] text-[12.5px] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
                <input
                  type="url"
                  value={editorDraft.meetingUrl}
                  onChange={(e) => setEditorDraft({ ...editorDraft, meetingUrl: e.target.value })}
                  placeholder="Meeting URL (https://…)"
                  className="w-full h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] text-[12.5px] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
                <input
                  type="text"
                  value={editorDraft.attendeesText}
                  onChange={(e) =>
                    setEditorDraft({ ...editorDraft, attendeesText: e.target.value })
                  }
                  placeholder="Attendees (comma-separated emails)"
                  className="w-full h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] text-[12.5px] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
                <textarea
                  rows={4}
                  value={editorDraft.description}
                  onChange={(e) => setEditorDraft({ ...editorDraft, description: e.target.value })}
                  placeholder="Notes or agenda…"
                  className="w-full p-2.5 rounded-[8px] bg-[var(--fill-pill)] text-[12.5px] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)] resize-none"
                />
              </div>
            </div>

            <div className="p-3 border-t border-[var(--border-separator)] flex items-center gap-2">
              <button
                type="submit"
                className="flex-1 h-8 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold hover:opacity-90 transition-opacity"
              >
                {editorDraft.id ? "Save Changes" : "Create Event"}
              </button>
              <button
                type="button"
                onClick={() => setEditorDraft(null)}
                className="h-8 px-3.5 rounded-full bg-[var(--fill-pill)] text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : selectedEvent ? (
          /* INSPECTOR MODE D: Selected Event Details + RSVP + Join */
          <div className="flex-1 min-h-0 flex flex-col overflow-hidden select-text">
            {(() => {
              const cal = calendarById[selectedEvent.calendarId];
              const color = normalizeCalendarColor(
                selectedEvent.colorOverride ?? cal?.colorHex ?? "#0A84FF"
              );
              const recLabel = formatRecurrenceSummary(selectedEvent.recurrence);
              return (
                <>
                  <div className="flex-1 overflow-y-auto p-4 space-y-4">
                    {/* Colored Accent Header */}
                    <div className="flex items-start gap-2.5">
                      <span
                        style={{ backgroundColor: color }}
                        className="w-1.5 self-stretch rounded-full shrink-0"
                      />
                      <div className="min-w-0 flex-1">
                        <h2
                          className={cn(
                            "text-[16px] font-bold font-display leading-snug",
                            (selectedEvent.myRsvp === "declined" || selectedEvent.isCancelled) &&
                              "line-through opacity-60"
                          )}
                        >
                          {selectedEvent.title}
                        </h2>
                        <div className="mt-1 flex items-center gap-2 text-[11.5px] text-[var(--text-secondary)]">
                          <span>{cal?.name ?? "Calendar"}</span>
                          <span>·</span>
                          <span className="capitalize">{selectedEvent.look}</span>
                        </div>
                      </div>
                    </div>

                    {/* Date & Time */}
                    <div className="rounded-[10px] bg-[var(--fill-pill)]/60 p-3 space-y-2 text-[12.5px]">
                      <div className="flex items-start gap-2.5">
                        <Clock className="w-4 h-4 text-[var(--text-secondary)] mt-0.5 shrink-0" />
                        <div>
                          <div className="font-medium">
                            {new Date(selectedEvent.startAt).toLocaleDateString([], {
                              weekday: "long",
                              month: "long",
                              day: "numeric",
                              year: "numeric",
                            })}
                          </div>
                          <div className="text-[var(--text-secondary)]">
                            {formatTimeRange(
                              selectedEvent.startAt,
                              selectedEvent.endAt,
                              selectedEvent.allDay
                            )}
                          </div>
                        </div>
                      </div>

                      {recLabel && (
                        <div className="flex items-center gap-2.5 text-[var(--text-secondary)]">
                          <Repeat className="w-4 h-4 shrink-0" />
                          <span>{recLabel}</span>
                        </div>
                      )}

                      {selectedEvent.location && (
                        <div className="flex items-center gap-2.5 text-[var(--text-secondary)]">
                          <MapPin className="w-4 h-4 shrink-0" />
                          <span>{selectedEvent.location}</span>
                        </div>
                      )}
                    </div>

                    {/* Join Meeting Button */}
                    {selectedEvent.meetingUrl && (
                      <button
                        type="button"
                        onClick={() => safeOpenExternalUrl(selectedEvent.meetingUrl)}
                        className="w-full h-9 rounded-full bg-[var(--accent)] text-white text-[12.5px] font-semibold inline-flex items-center justify-center gap-2 hover:opacity-90 transition-opacity"
                      >
                        <Video className="w-4 h-4" />
                        <span>Join Meeting</span>
                      </button>
                    )}

                    {/* RSVP Action Bar */}
                    <div className="space-y-1.5">
                      <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                        Your Response
                      </div>
                      <div className="grid grid-cols-3 gap-1.5">
                        {(
                          [
                            { id: "accepted", label: "Accept", activeClass: "bg-[var(--palette-green)]/20 text-[var(--palette-green)] border-[var(--palette-green)]/50" },
                            { id: "tentative", label: "Maybe", activeClass: "bg-[var(--palette-orange)]/20 text-[var(--palette-orange)] border-[var(--palette-orange)]/50" },
                            { id: "declined", label: "Decline", activeClass: "bg-[var(--palette-red)]/20 text-[var(--palette-red)] border-[var(--palette-red)]/50" },
                          ] as const
                        ).map((opt) => {
                          const active = selectedEvent.myRsvp === opt.id;
                          return (
                            <button
                              key={opt.id}
                              type="button"
                              onClick={() => void handleRsvp(selectedEvent, opt.id)}
                              className={cn(
                                "h-8 rounded-[8px] text-[12px] font-semibold border transition-colors",
                                active
                                  ? opt.activeClass
                                  : "bg-[var(--fill-pill)] border-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                              )}
                            >
                              {opt.label}
                            </button>
                          );
                        })}
                      </div>
                    </div>

                    {/* Attendees */}
                    {selectedEvent.attendees.length > 0 && (
                      <div className="space-y-1.5">
                        <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1.5">
                          <Users className="w-3.5 h-3.5" />
                          <span>Guests ({selectedEvent.attendees.length})</span>
                        </div>
                        <div className="space-y-1">
                          {selectedEvent.attendees.map((att) => (
                            <div
                              key={att.email}
                              className="flex items-center justify-between gap-2 px-2.5 py-1.5 rounded-[8px] bg-[var(--fill-pill)]/50 text-[12px]"
                            >
                              <div className="min-w-0">
                                <div className="font-medium truncate">
                                  {att.name || att.email}
                                  {att.isOrganizer && (
                                    <span className="ml-1.5 text-[10px] text-[var(--text-tertiary)]">
                                      Organizer
                                    </span>
                                  )}
                                </div>
                                {att.name && (
                                  <div className="text-[11px] text-[var(--text-secondary)] truncate">
                                    {att.email}
                                  </div>
                                )}
                              </div>
                              <span
                                className={cn(
                                  "text-[10.5px] font-semibold capitalize shrink-0",
                                  att.status === "accepted" && "text-[var(--palette-green)]",
                                  att.status === "tentative" && "text-[var(--palette-orange)]",
                                  att.status === "declined" && "text-[var(--palette-red)]",
                                  att.status === "needs_action" && "text-[var(--text-tertiary)]"
                                )}
                              >
                                {att.status === "needs_action" ? "Awaiting" : att.status}
                              </span>
                            </div>
                          ))}
                        </div>
                      </div>
                    )}

                    {/* Description / Notes */}
                    {selectedEvent.description && (
                      <div className="space-y-1">
                        <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                          Notes
                        </div>
                        <p className="text-[12.5px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap">
                          {selectedEvent.description}
                        </p>
                      </div>
                    )}
                  </div>

                  {/* Action Footer */}
                  <div className="p-3 border-t border-[var(--border-separator)] flex items-center gap-1.5">
                    {selectedEvent.canEdit && (
                      <button
                        type="button"
                        onClick={() => setEditorDraft(makeEditorDraftFromEvent(selectedEvent))}
                        className="flex-1 h-8 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[12px] font-semibold inline-flex items-center justify-center gap-1.5"
                      >
                        <Pencil className="w-3.5 h-3.5" />
                        <span>Edit</span>
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => void handleDuplicateSelected()}
                      className="h-8 w-8 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      title="Duplicate Event (Ctrl+D)"
                    >
                      <Copy className="w-3.5 h-3.5" />
                    </button>
                    {selectedEvent.meetingUrl && (
                      <button
                        type="button"
                        onClick={() => {
                          void navigator.clipboard?.writeText(selectedEvent.meetingUrl ?? "");
                          pushToast({
                            label: "Copied meeting link",
                            kind: "move",
                            undoToken: null,
                            expiresAt: Date.now() + 2000,
                          });
                        }}
                        className="h-8 w-8 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] inline-flex items-center justify-center text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        title="Copy meeting link"
                      >
                        <Link2 className="w-3.5 h-3.5" />
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() => void handleDeleteEvent(selectedEvent)}
                      className="h-8 w-8 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--destructive-fill)] text-[var(--text-secondary)] hover:text-white inline-flex items-center justify-center transition-colors"
                      title="Delete Event (Delete)"
                    >
                      <Trash2 className="w-3.5 h-3.5" />
                    </button>
                  </div>
                </>
              );
            })()}
          </div>
        ) : (
          /* INSPECTOR MODE E: Empty Manual State */
          <div className="flex-1 flex flex-col items-center justify-center p-6 text-center gap-3">
            <div className="w-12 h-12 rounded-full bg-[var(--fill-pill)] flex items-center justify-center text-[var(--text-tertiary)]">
              <CalendarIcon className="w-6 h-6" />
            </div>
            <div className="space-y-1">
              <p className="text-[14px] font-semibold text-[var(--text-primary)]">
                No Event Selected
              </p>
              <p className="text-[12px] text-[var(--text-secondary)] max-w-[210px]">
                Click any event to inspect or RSVP, click a 15-minute slot to schedule, or switch to
                AI to create events in plain English.
              </p>
            </div>
            <button
              type="button"
              onClick={() => openNewEventEditor()}
              className="mt-1 h-8 px-4 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold inline-flex items-center gap-1.5 hover:opacity-90"
            >
              <Plus className="w-3.5 h-3.5" />
              <span>New Event</span>
            </button>
          </div>
        )}
      </aside>
    </div>
  );
};

export default CalendarPage;
