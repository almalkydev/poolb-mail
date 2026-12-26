import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Calendar as CalendarIcon,
  Check,
  ChevronDown,
  ChevronLeft,
  ChevronRight,
  Clock,
} from "lucide-react";
import { cn } from "../lib/cn";

export interface PoolbSelectOption<T extends string = string> {
  value: T;
  label: string;
  dotColor?: string;
}

export interface PoolbSelectProps<T extends string = string> {
  value: T;
  options: Array<PoolbSelectOption<T>>;
  onChange: (value: T) => void;
  placeholder?: string;
  width?: number | string;
  disabled?: boolean;
  ariaLabel?: string;
  className?: string;
}

/**
 * Universal Poolb custom dropdown menu matching the app's obsidian/alabaster glass language.
 * Replaces mismatched native OS/Edge `<select>` popups across Calendar and Settings.
 */
export function PoolbSelect<T extends string = string>({
  value,
  options,
  onChange,
  placeholder = "Select…",
  width,
  disabled = false,
  ariaLabel,
  className,
}: PoolbSelectProps<T>) {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const active = options.find((o) => o.value === value) ?? null;

  return (
    <div
      ref={rootRef}
      style={width !== undefined ? { width, flexShrink: 0 } : undefined}
      className={cn("relative", className)}
    >
      <button
        type="button"
        aria-label={ariaLabel}
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={disabled}
        onClick={() => !disabled && setOpen((v) => !v)}
        className={cn(
          "flex h-[32px] w-full items-center justify-between gap-2 rounded-[9px] border px-2.5 text-left text-[12.5px] font-medium transition-colors outline-none",
          open
            ? "border-[var(--accent)] bg-[var(--fill-selected)] text-[var(--text-primary)]"
            : "border-[var(--border-separator)] bg-[var(--fill-pill)] text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]",
          disabled && "cursor-not-allowed opacity-45"
        )}
      >
        <span className="flex min-w-0 items-center gap-2 truncate">
          {active?.dotColor && (
            <span
              className="h-2.5 w-2.5 shrink-0 rounded-full"
              style={{ backgroundColor: active.dotColor }}
            />
          )}
          <span className={cn("truncate", !active && "text-[var(--text-tertiary)]")}>
            {active?.label ?? placeholder}
          </span>
        </span>
        <ChevronDown
          size={13}
          className={cn(
            "shrink-0 text-[var(--text-secondary)] transition-transform duration-150",
            open && "rotate-180"
          )}
        />
      </button>

      {open && (
        <div
          role="listbox"
          style={{
            backgroundColor: "var(--surface-popover)",
            boxShadow: "var(--shadow-popover)",
          }}
          className="animate-popover-in absolute left-0 right-0 top-full z-[80] mt-1.5 max-h-[240px] min-w-[160px] overflow-y-auto rounded-[12px] border border-[var(--border-strong)] p-1"
        >
          {options.length === 0 ? (
            <div className="px-2.5 py-2 text-[12px] text-[var(--text-tertiary)]">
              No options available
            </div>
          ) : (
            options.map((opt) => {
              const selected = opt.value === value;
              return (
                <button
                  key={opt.value}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  onClick={() => {
                    onChange(opt.value);
                    setOpen(false);
                  }}
                  className={cn(
                    "flex w-full items-center justify-between gap-2 rounded-[8px] px-2.5 py-1.5 text-left text-[12.5px] transition-colors",
                    selected
                      ? "bg-[#3E62FF]/18 font-semibold text-[var(--text-primary)]"
                      : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                  )}
                >
                  <span className="flex min-w-0 items-center gap-2 truncate">
                    {opt.dotColor && (
                      <span
                        className="h-2.5 w-2.5 shrink-0 rounded-full"
                        style={{ backgroundColor: opt.dotColor }}
                      />
                    )}
                    <span className="truncate">{opt.label}</span>
                  </span>
                  {selected && <Check size={13} className="shrink-0 text-[#3E62FF]" />}
                </button>
              );
            })
          )}
        </div>
      )}
    </div>
  );
}

// ============================================================================
// Universal Poolb Custom Date Picker (YYYY-MM-DD)
// ============================================================================

const WEEKDAYS_SHORT = ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"];

function parseYmd(ymd: string): Date {
  const m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(ymd.trim());
  if (m) {
    return new Date(Number(m[1]), Number(m[2]) - 1, Number(m[3]), 12, 0, 0, 0);
  }
  return new Date();
}

function formatYmd(d: Date): string {
  const y = d.getFullYear();
  const m = String(d.getMonth() + 1).padStart(2, "0");
  const day = String(d.getDate()).padStart(2, "0");
  return `${y}-${m}-${day}`;
}

export interface PoolbDatePickerProps {
  value: string;
  onChange: (ymd: string) => void;
  ariaLabel?: string;
  className?: string;
}

export const PoolbDatePicker: React.FC<PoolbDatePickerProps> = ({
  value,
  onChange,
  ariaLabel,
  className,
}) => {
  const [open, setOpen] = useState(false);
  const selected = useMemo(() => parseYmd(value), [value]);
  const [viewMonth, setViewMonth] = useState<Date>(
    () => new Date(selected.getFullYear(), selected.getMonth(), 1)
  );
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    setViewMonth(new Date(selected.getFullYear(), selected.getMonth(), 1));
  }, [value]);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  const cells = useMemo(() => {
    const year = viewMonth.getFullYear();
    const month = viewMonth.getMonth();
    const firstDow = new Date(year, month, 1).getDay();
    const start = new Date(year, month, 1 - firstDow, 12, 0, 0, 0);
    return Array.from({ length: 42 }, (_, i) => {
      const d = new Date(start);
      d.setDate(start.getDate() + i);
      return d;
    });
  }, [viewMonth]);

  const todayYmd = formatYmd(new Date());
  const displayLabel = selected.toLocaleDateString([], {
    month: "short",
    day: "numeric",
    year: "numeric",
  });

  return (
    <div ref={rootRef} className={cn("relative", className)}>
      <button
        type="button"
        aria-label={ariaLabel}
        onClick={() => setOpen((v) => !v)}
        className={cn(
          "flex h-[30px] w-full items-center justify-between gap-1.5 rounded-[8px] border px-2.5 text-[12px] font-medium transition-colors whitespace-nowrap",
          open
            ? "border-[var(--accent)] bg-[var(--fill-selected)] text-[var(--text-primary)]"
            : "border-[var(--border-separator)] bg-[var(--surface-list)] text-[var(--text-primary)] hover:bg-[var(--fill-hover)]"
        )}
      >
        <span className="truncate tabular-nums">{displayLabel}</span>
        <CalendarIcon size={12.5} className="shrink-0 text-[var(--text-secondary)]" />
      </button>

      {open && (
        <div
          style={{
            backgroundColor: "var(--surface-popover)",
            boxShadow: "var(--shadow-popover)",
          }}
          className="animate-popover-in absolute left-0 top-full z-[90] mt-1.5 w-[248px] rounded-[14px] border border-[var(--border-strong)] p-3"
        >
          <div className="mb-2.5 flex items-center justify-between">
            <span className="text-[12.5px] font-semibold text-[var(--text-primary)]">
              {viewMonth.toLocaleDateString([], { month: "long", year: "numeric" })}
            </span>
            <div className="flex items-center gap-0.5">
              <button
                type="button"
                aria-label="Previous month"
                onClick={() =>
                  setViewMonth(new Date(viewMonth.getFullYear(), viewMonth.getMonth() - 1, 1))
                }
                className="inline-flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              >
                <ChevronLeft size={13} />
              </button>
              <button
                type="button"
                aria-label="Next month"
                onClick={() =>
                  setViewMonth(new Date(viewMonth.getFullYear(), viewMonth.getMonth() + 1, 1))
                }
                className="inline-flex h-6 w-6 items-center justify-center rounded-[7px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
              >
                <ChevronRight size={13} />
              </button>
            </div>
          </div>

          <div className="mb-1 grid grid-cols-7 text-center text-[10.5px] font-semibold text-[var(--text-tertiary)]">
            {WEEKDAYS_SHORT.map((d) => (
              <div key={d} className="py-0.5">
                {d}
              </div>
            ))}
          </div>

          <div className="grid grid-cols-7 gap-0.5 text-center">
            {cells.map((day) => {
              const ymd = formatYmd(day);
              const inMonth = day.getMonth() === viewMonth.getMonth();
              const isSelected = ymd === value;
              const isToday = ymd === todayYmd;
              return (
                <button
                  key={ymd}
                  type="button"
                  onClick={() => {
                    onChange(ymd);
                    setOpen(false);
                  }}
                  className={cn(
                    "mx-auto flex h-7 w-7 items-center justify-center rounded-full text-[11.5px] tabular-nums transition-colors",
                    isSelected
                      ? "bg-[#3E62FF] font-semibold text-white"
                      : isToday
                        ? "border border-[#3E62FF]/65 font-semibold text-[#6FA8FF] hover:bg-[var(--fill-hover)]"
                        : inMonth
                          ? "text-[var(--text-primary)] hover:bg-[var(--fill-hover)]"
                          : "text-[var(--text-tertiary)]/55 hover:bg-[var(--fill-hover)]"
                  )}
                >
                  {day.getDate()}
                </button>
              );
            })}
          </div>

          <div className="mt-2.5 flex items-center justify-between border-t border-[var(--border-separator)] pt-2">
            <button
              type="button"
              onClick={() => {
                onChange(todayYmd);
                setOpen(false);
              }}
              className="rounded-[7px] px-2 py-0.5 text-[11.5px] font-semibold text-[#6FA8FF] hover:bg-[#3E62FF]/15 transition-colors"
            >
              Today
            </button>
            <button
              type="button"
              onClick={() => setOpen(false)}
              className="rounded-[7px] px-2 py-0.5 text-[11.5px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              Done
            </button>
          </div>
        </div>
      )}
    </div>
  );
};

// ============================================================================
// Universal Poolb Custom Time Picker (HH:MM 24h value, crisp 12h display)
// ============================================================================

const TIME_SLOTS: Array<{ value: string; label: string }> = Array.from({ length: 48 }, (_, idx) => {
  const totalMins = idx * 30;
  const h = Math.floor(totalMins / 60);
  const m = totalMins % 60;
  const value = `${String(h).padStart(2, "0")}:${String(m).padStart(2, "0")}`;
  const period = h < 12 ? "AM" : "PM";
  const h12 = h % 12 === 0 ? 12 : h % 12;
  const label = `${h12}:${String(m).padStart(2, "0")} ${period}`;
  return { value, label };
});

function formatTime12h(hhmm: string): string {
  const m = /^(\d{1,2}):(\d{2})$/.exec(hhmm.trim());
  if (!m) return hhmm || "9:00 AM";
  const h = Math.min(23, Math.max(0, Number(m[1])));
  const min = Math.min(59, Math.max(0, Number(m[2])));
  const period = h < 12 ? "AM" : "PM";
  const h12 = h % 12 === 0 ? 12 : h % 12;
  return `${h12}:${String(min).padStart(2, "0")} ${period}`;
}

export interface PoolbTimePickerProps {
  value: string;
  onChange: (hhmm: string) => void;
  ariaLabel?: string;
  className?: string;
}

export const PoolbTimePicker: React.FC<PoolbTimePickerProps> = ({
  value,
  onChange,
  ariaLabel,
  className,
}) => {
  const [open, setOpen] = useState(false);
  const rootRef = useRef<HTMLDivElement | null>(null);
  const listRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (e: MouseEvent) => {
      if (rootRef.current && !rootRef.current.contains(e.target as Node)) {
        setOpen(false);
      }
    };
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape") setOpen(false);
    };
    window.addEventListener("mousedown", onDown);
    window.addEventListener("keydown", onKey);
    requestAnimationFrame(() => {
      const activeEl = listRef.current?.querySelector('[data-active="true"]') as HTMLElement | null;
      activeEl?.scrollIntoView({ block: "center" });
    });
    return () => {
      window.removeEventListener("mousedown", onDown);
      window.removeEventListener("keydown", onKey);
    };
  }, [open]);

  return (
    <div ref={rootRef} className={cn("relative", className)}>
      <button
        type="button"
        aria-label={ariaLabel}
        onClick={() => setOpen((v) => !v)}
        className={cn(
          "flex h-[30px] w-full items-center justify-between gap-1.5 rounded-[8px] border px-2 text-[12px] font-medium transition-colors whitespace-nowrap",
          open
            ? "border-[var(--accent)] bg-[var(--fill-selected)] text-[var(--text-primary)]"
            : "border-[var(--border-separator)] bg-[var(--surface-list)] text-[var(--text-primary)] hover:bg-[var(--fill-hover)]"
        )}
      >
        <span className="tabular-nums">{formatTime12h(value)}</span>
        <Clock size={12} className="shrink-0 text-[var(--text-secondary)]" />
      </button>

      {open && (
        <div
          ref={listRef}
          style={{
            backgroundColor: "var(--surface-popover)",
            boxShadow: "var(--shadow-popover)",
          }}
          className="animate-popover-in absolute right-0 top-full z-[90] mt-1.5 max-h-[220px] w-[124px] overflow-y-auto rounded-[12px] border border-[var(--border-strong)] p-1"
        >
          {TIME_SLOTS.map((slot) => {
            const active = slot.value === value;
            return (
              <button
                key={slot.value}
                type="button"
                data-active={active ? "true" : undefined}
                onClick={() => {
                  onChange(slot.value);
                  setOpen(false);
                }}
                className={cn(
                  "flex w-full items-center justify-between rounded-[7px] px-2.5 py-1.5 text-[12px] tabular-nums transition-colors",
                  active
                    ? "bg-[#3E62FF]/18 font-semibold text-[var(--text-primary)]"
                    : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                )}
              >
                <span>{slot.label}</span>
                {active && <Check size={12} className="text-[#3E62FF]" />}
              </button>
            );
          })}
        </div>
      )}
    </div>
  );
};
