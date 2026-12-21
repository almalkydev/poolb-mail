import React, { useEffect, useRef, useState } from "react";
import {
  AppWindow,
  Archive,
  AtSign,
  Bell,
  BookOpen,
  Brain,
  Calendar,
  Check,
  ChevronDown,
  ChevronRight,
  Columns3,
  Copy,
  Cpu,
  Eye,
  EyeOff,
  FileText,
  Filter,
  Folder,
  GitBranch,
  HardDrive,
  Info,
  Keyboard,
  Languages,
  Layers,
  LayoutPanelLeft,
  MessageSquareReply,
  MonitorSmartphone,
  MoveHorizontal,
  Palette,
  PanelLeft,
  PanelTop,
  PenLine,
  Plug,
  QrCode,
  RefreshCw,
  RotateCcw,
  Settings,
  ShieldCheck,
  Signature,
  Sparkles,
  Stethoscope,
  Tag,
  Terminal,
  Type,
  WandSparkles,
  X,
} from "lucide-react";
import type { PaletteColor } from "../lib/bindings";
import { PALETTE_HEX } from "./types";

// ---------------------------------------------------------------------------
// Color Math & WCAG Contrast Helpers
// ---------------------------------------------------------------------------

function parseHex(hex: string): [number, number, number] {
  const clean = hex.replace("#", "").trim();
  const full =
    clean.length === 3
      ? clean
          .split("")
          .map((c) => c + c)
          .join("")
      : clean.padEnd(6, "0").slice(0, 6);
  const num = parseInt(full, 16);
  if (Number.isNaN(num)) return [128, 128, 128];
  return [(num >> 16) & 255, (num >> 8) & 255, num & 255];
}

function toHex(r: number, g: number, b: number): string {
  const clamp = (v: number) => Math.max(0, Math.min(255, Math.round(v)));
  return (
    "#" +
    [clamp(r), clamp(g), clamp(b)]
      .map((v) => v.toString(16).padStart(2, "0"))
      .join("")
      .toUpperCase()
  );
}

export function mixHex(baseHex: string, targetHex: string, weight: number): string {
  const [r1, g1, b1] = parseHex(baseHex);
  const [r2, g2, b2] = parseHex(targetHex);
  const w = Math.max(0, Math.min(1, weight));
  return toHex(r1 + (r2 - r1) * w, g1 + (g2 - g1) * w, b1 + (b2 - b1) * w);
}

export function relativeLuminance(hex: string): number {
  const [r, g, b] = parseHex(hex).map((channel) => {
    const s = channel / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

export function contrastRatio(hexA: string, hexB: string): number {
  const l1 = relativeLuminance(hexA);
  const l2 = relativeLuminance(hexB);
  const lighter = Math.max(l1, l2);
  const darker = Math.min(l1, l2);
  return (lighter + 0.05) / (darker + 0.05);
}

export function isHardToRead(textHex: string, bgHex: string): boolean {
  return contrastRatio(textHex, bgHex) < 4.5;
}

export function makeReadableInk(bgHex: string, preferredInk?: string): string {
  if (preferredInk && !isHardToRead(preferredInk, bgHex)) {
    return preferredInk;
  }
  const whiteRatio = contrastRatio("#FFFFFF", bgHex);
  const blackRatio = contrastRatio("#111111", bgHex);
  const target = whiteRatio >= blackRatio ? "#FFFFFF" : "#111111";
  if (!preferredInk) return target;
  // Gradually shift preferredInk toward highest-contrast pole until WCAG AA >= 4.7
  for (let step = 1; step <= 20; step += 1) {
    const candidate = mixHex(preferredInk, target, step / 20);
    if (contrastRatio(candidate, bgHex) >= 4.7) {
      return candidate;
    }
  }
  return target;
}

export function evaluatePassphraseStrength(passphrase: string): {
  score: 0 | 1 | 2 | 3 | 4;
  label: string;
  color: string;
} {
  if (!passphrase) return { score: 0, label: "Enter passphrase", color: "#8E8E93" };
  let pts = 0;
  if (passphrase.length >= 8) pts += 1;
  if (passphrase.length >= 14) pts += 1;
  if (/[a-z]/.test(passphrase) && /[A-Z]/.test(passphrase)) pts += 1;
  if (/\d/.test(passphrase)) pts += 1;
  if (/[^a-zA-Z0-9]/.test(passphrase)) pts += 1;

  if (passphrase.length < 8) {
    return { score: 1, label: "Too short (min 8 chars)", color: "#FF453A" };
  }
  if (pts <= 2) return { score: 2, label: "Fair", color: "#FF9F0A" };
  if (pts === 3) return { score: 3, label: "Good", color: "#0A84FF" };
  return { score: 4, label: "Strong (Argon2id ready)", color: "#30D158" };
}

// ---------------------------------------------------------------------------
// Section Icon Resolver (Lucide)
// ---------------------------------------------------------------------------

export function renderSectionGlyph(iconName: string, size: number): React.ReactNode {
  const props = { size, strokeWidth: 2, color: "#FFFFFF" };
  switch (iconName) {
    case "settings":
      return <Settings {...props} />;
    case "at-sign":
      return <AtSign {...props} />;
    case "layers":
      return <Layers {...props} />;
    case "calendar":
      return <Calendar {...props} />;
    case "bell":
      return <Bell {...props} />;
    case "panel-top":
      return <PanelTop {...props} />;
    case "app-window":
      return <AppWindow {...props} />;
    case "shield-check":
      return <ShieldCheck {...props} />;
    case "sparkles":
      return <Sparkles {...props} />;
    case "message-square-reply":
      return <MessageSquareReply {...props} />;
    case "cpu":
      return <Cpu {...props} />;
    case "brain":
      return <Brain {...props} />;
    case "filter":
      return <Filter {...props} />;
    case "plug":
      return <Plug {...props} />;
    case "terminal":
      return <Terminal {...props} />;
    case "wand-sparkles":
      return <WandSparkles {...props} />;
    case "layout-panel-left":
      return <LayoutPanelLeft {...props} />;
    case "panel-left":
      return <PanelLeft {...props} />;
    case "columns-3":
      return <Columns3 {...props} />;
    case "palette":
      return <Palette {...props} />;
    case "type":
      return <Type {...props} />;
    case "sparkles-icon":
      return <Sparkles {...props} />;
    case "book-open":
      return <BookOpen {...props} />;
    case "pen-line":
      return <PenLine {...props} />;
    case "signature":
      return <Signature {...props} />;
    case "file-text":
      return <FileText {...props} />;
    case "languages":
      return <Languages {...props} />;
    case "git-branch":
      return <GitBranch {...props} />;
    case "tag":
      return <Tag {...props} />;
    case "folder":
      return <Folder {...props} />;
    case "move-horizontal":
      return <MoveHorizontal {...props} />;
    case "keyboard":
      return <Keyboard {...props} />;
    case "hard-drive":
      return <HardDrive {...props} />;
    case "archive":
      return <Archive {...props} />;
    case "rotate-ccw":
      return <RotateCcw {...props} />;
    case "monitor-smartphone":
      return <MonitorSmartphone {...props} />;
    case "qr-code":
      return <QrCode {...props} />;
    case "refresh-cw":
      return <RefreshCw {...props} />;
    case "info":
      return <Info {...props} />;
    case "stethoscope":
      return <Stethoscope {...props} />;
    default:
      return <Settings {...props} />;
  }
}

// ---------------------------------------------------------------------------
// Apple-System Gradient Squircle Icon (20px sidebar / 24px row / 64px header)
// ---------------------------------------------------------------------------

export interface SquircleIconProps {
  tint: PaletteColor | string;
  size?: "sidebar" | "row" | "header" | "sm";
  icon?: React.ReactNode;
  iconName?: string;
}

export const SquircleIcon: React.FC<SquircleIconProps> = ({
  tint,
  size = "row",
  icon,
  iconName,
}) => {
  const hex =
    tint in PALETTE_HEX ? PALETTE_HEX[tint as PaletteColor] : tint.startsWith("#") ? tint : "#8E8E93";

  const dims =
    size === "header"
      ? { box: 64, radius: 15, glyph: 32 }
      : size === "sidebar"
      ? { box: 20, radius: 5, glyph: 12 }
      : size === "sm"
      ? { box: 18, radius: 4.5, glyph: 11 }
      : { box: 24, radius: 6, glyph: 14 };

  const background =
    size === "header"
      ? `linear-gradient(180deg, ${mixHex(hex, "#FFFFFF", 0.22)} 0%, ${mixHex(hex, "#000000", 0.12)} 100%)`
      : `linear-gradient(180deg, ${mixHex(hex, "#FFFFFF", 0.15)} 0%, ${hex} 100%)`;

  const boxShadow =
    size === "header"
      ? "inset 0 1px 0 rgba(255,255,255,0.45), inset 0 -1px 0 rgba(255,255,255,0.06), 0 8px 22px rgba(0,0,0,0.34)"
      : "inset 0 0.75px 0 rgba(255,255,255,0.28), 0 1px 2px rgba(0,0,0,0.22)";

  return (
    <div
      style={{
        width: dims.box,
        height: dims.box,
        minWidth: dims.box,
        borderRadius: dims.radius,
        background,
        boxShadow,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        flexShrink: 0,
      }}
    >
      {icon ?? (iconName ? renderSectionGlyph(iconName, dims.glyph) : null)}
    </div>
  );
};

// ---------------------------------------------------------------------------
// Page Hero Header (64x64 squircle + 28px bold Inter Display title + subtitle)
// ---------------------------------------------------------------------------

export interface SettingsHeaderProps {
  tint: PaletteColor | string;
  iconName?: string;
  icon?: React.ReactNode;
  title: string;
  subtitle: string;
  visible?: boolean;
}

export const SettingsHeader: React.FC<SettingsHeaderProps> = ({
  tint,
  iconName,
  icon,
  title,
  subtitle,
  visible = true,
}) => {
  if (!visible) return null;
  return (
    <div
      style={{
        display: "flex",
        flexDirection: "column",
        alignItems: "center",
        textAlign: "center",
        paddingTop: 4,
        paddingBottom: 8,
        gap: 12,
      }}
    >
      <SquircleIcon tint={tint} size="header" iconName={iconName} icon={icon} />
      <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 6 }}>
        <h1
          style={{
            margin: 0,
            fontSize: 28,
            fontWeight: 700,
            lineHeight: 1.15,
            letterSpacing: "-0.02em",
            fontFamily: 'var(--font-display, "Inter Display", "Inter", sans-serif)',
            color: "var(--text-primary, #FFFFFF)",
          }}
        >
          {title}
        </h1>
        <p
          style={{
            margin: 0,
            fontSize: 13.5,
            lineHeight: 1.45,
            maxWidth: 460,
            color: "var(--text-secondary, rgba(255,255,255,0.55))",
          }}
        >
          {subtitle}
        </p>
      </div>
    </div>
  );
};

// ---------------------------------------------------------------------------
// Grouped Settings Card & Section Wrapper
// ---------------------------------------------------------------------------

export interface SettingsGroupProps {
  title?: string;
  footnote?: React.ReactNode;
  footnoteError?: boolean;
  headerRight?: React.ReactNode;
  children: React.ReactNode;
}

export const SettingsGroup: React.FC<SettingsGroupProps> = ({
  title,
  footnote,
  footnoteError = false,
  headerRight,
  children,
}) => (
  <section style={{ display: "flex", flexDirection: "column", gap: 6 }}>
    {(title || headerRight) && (
      <div
        style={{
          display: "flex",
          alignItems: "center",
          justifyContent: "space-between",
          padding: "0 10px",
          minHeight: 18,
        }}
      >
        {title ? (
          <h2
            style={{
              margin: 0,
              fontSize: 12.5,
              fontWeight: 600,
              color: "var(--text-secondary, rgba(255,255,255,0.55))",
            }}
          >
            {title}
          </h2>
        ) : (
          <span />
        )}
        {headerRight}
      </div>
    )}
    <SettingsCard>{children}</SettingsCard>
    {footnote && (
      <div
        style={{
          padding: "2px 10px 0",
          fontSize: 11.5,
          lineHeight: 1.4,
          color: footnoteError
            ? "var(--text-error, #FF9E94)"
            : "var(--text-secondary, rgba(255,255,255,0.5))",
        }}
      >
        {footnote}
      </div>
    )}
  </section>
);

export const SettingsCard: React.FC<{
  children: React.ReactNode;
  padding?: string;
}> = ({ children, padding }) => {
  const validChildren = React.Children.toArray(children).filter(Boolean);
  return (
    <div
      style={{
        borderRadius: 12,
        background: "var(--surface-settings-card, rgba(255,255,255,0.055))",
        border: "1px solid var(--border-separator, rgba(255,255,255,0.07))",
        overflow: "hidden",
        padding: padding ?? undefined,
      }}
    >
      {padding
        ? children
        : validChildren.map((child, idx) => (
            <React.Fragment key={idx}>
              {idx > 0 && (
                <div
                  style={{
                    height: 1,
                    marginLeft: 14,
                    marginRight: 14,
                    background: "var(--border-separator, rgba(255,255,255,0.07))",
                  }}
                />
              )}
              {child}
            </React.Fragment>
          ))}
    </div>
  );
};

// ---------------------------------------------------------------------------
// Settings Row (optional 24x24 squircle, title, description, right control)
// ---------------------------------------------------------------------------

export interface SettingsRowProps {
  iconTint?: PaletteColor | string;
  icon?: React.ReactNode;
  iconName?: string;
  title: React.ReactNode;
  description?: React.ReactNode;
  right?: React.ReactNode;
  onClick?: () => void;
  chevron?: boolean;
  alignTop?: boolean;
}

export const SettingsRow: React.FC<SettingsRowProps> = ({
  iconTint,
  icon,
  iconName,
  title,
  description,
  right,
  onClick,
  chevron = false,
  alignTop = false,
}) => {
  const [hovered, setHovered] = useState(false);
  const interactive = Boolean(onClick);

  return (
    <div
      role={interactive ? "button" : undefined}
      tabIndex={interactive ? 0 : undefined}
      onClick={onClick}
      onKeyDown={
        interactive
          ? (e) => {
              if (e.key === "Enter" || e.key === " ") {
                e.preventDefault();
                onClick?.();
              }
            }
          : undefined
      }
      onMouseEnter={() => interactive && setHovered(true)}
      onMouseLeave={() => interactive && setHovered(false)}
      style={{
        display: "flex",
        alignItems: alignTop ? "flex-start" : "center",
        justifyContent: "space-between",
        gap: 12,
        minHeight: 48,
        padding: "11px 14px",
        cursor: interactive ? "pointer" : "default",
        background: hovered ? "var(--fill-hover, rgba(255,255,255,0.045))" : "transparent",
        transition: "background 120ms ease",
      }}
    >
      <div
        style={{
          display: "flex",
          alignItems: alignTop ? "flex-start" : "center",
          gap: 12,
          minWidth: 0,
          flex: 1,
        }}
      >
        {(iconTint || icon || iconName) && (
          <div style={{ paddingTop: alignTop ? 2 : 0 }}>
            <SquircleIcon
              tint={iconTint ?? "gray"}
              size="row"
              icon={icon}
              iconName={iconName}
            />
          </div>
        )}
        <div style={{ display: "flex", flexDirection: "column", gap: 2, minWidth: 0, flex: 1 }}>
          <div
            style={{
              fontSize: 13.5,
              fontWeight: 500,
              lineHeight: 1.35,
              color: "var(--text-primary, #FFFFFF)",
            }}
          >
            {title}
          </div>
          {description && (
            <div
              style={{
                fontSize: 11.5,
                lineHeight: 1.4,
                color: "var(--text-secondary, rgba(255,255,255,0.55))",
              }}
            >
              {description}
            </div>
          )}
        </div>
      </div>

      {(right || chevron) && (
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: 8,
            flexShrink: 0,
          }}
        >
          {right}
          {chevron && (
            <ChevronRight
              size={15}
              style={{ color: "var(--text-tertiary, rgba(255,255,255,0.32))" }}
            />
          )}
        </div>
      )}
    </div>
  );
};

// ---------------------------------------------------------------------------
// Poolb Smooth Toggle Switch (40x22 pill, 18x18 knob)
// ---------------------------------------------------------------------------

export interface SettingsToggleProps {
  checked: boolean;
  onChange: (next: boolean) => void;
  disabled?: boolean;
  ariaLabel?: string;
}

export const SettingsToggle: React.FC<SettingsToggleProps> = ({
  checked,
  onChange,
  disabled = false,
  ariaLabel,
}) => (
  <button
    type="button"
    role="switch"
    aria-checked={checked}
    aria-label={ariaLabel}
    disabled={disabled}
    onClick={(e) => {
      e.stopPropagation();
      if (!disabled) onChange(!checked);
    }}
    style={{
      position: "relative",
      width: 40,
      height: 22,
      borderRadius: 11,
      border: "none",
      padding: 0,
      cursor: disabled ? "not-allowed" : "pointer",
      opacity: disabled ? 0.4 : 1,
      background: checked
        ? "var(--accent, #0A84FF)"
        : "rgba(142, 142, 147, 0.34)",
      transition: "background 160ms ease, opacity 160ms ease",
      flexShrink: 0,
    }}
  >
    <span
      style={{
        position: "absolute",
        top: 2,
        left: 2,
        width: 18,
        height: 18,
        borderRadius: 9,
        background: "#FFFFFF",
        boxShadow: "0 1px 3px rgba(0,0,0,0.35)",
        transform: checked ? "translateX(18px)" : "translateX(0px)",
        transition: "transform 200ms cubic-bezier(0.34, 1.28, 0.64, 1)",
      }}
    />
  </button>
);

// ---------------------------------------------------------------------------
// Styled Pill Dropdown Select
// ---------------------------------------------------------------------------

export interface SelectOption<T extends string = string> {
  value: T;
  label: string;
}

export interface SettingsSelectProps<T extends string = string> {
  value: T;
  options: Array<SelectOption<T>>;
  onChange: (value: T) => void;
  width?: number | string;
  disabled?: boolean;
  ariaLabel?: string;
}

export function SettingsSelect<T extends string = string>({
  value,
  options,
  onChange,
  width = 168,
  disabled = false,
  ariaLabel,
}: SettingsSelectProps<T>) {
  return (
    <div style={{ position: "relative", width, flexShrink: 0 }}>
      <select
        aria-label={ariaLabel}
        value={value}
        disabled={disabled}
        onChange={(e) => onChange(e.target.value as T)}
        style={{
          width: "100%",
          height: 30,
          padding: "0 28px 0 11px",
          borderRadius: 8,
          border: "1px solid var(--border-separator, rgba(255,255,255,0.1))",
          background: "var(--fill-pill, rgba(255,255,255,0.08))",
          color: "var(--text-primary, #FFFFFF)",
          fontSize: 12.5,
          fontWeight: 500,
          appearance: "none",
          WebkitAppearance: "none",
          cursor: disabled ? "not-allowed" : "pointer",
          outline: "none",
          opacity: disabled ? 0.45 : 1,
        }}
      >
        {options.map((opt) => (
          <option
            key={opt.value}
            value={opt.value}
            style={{
              background: "var(--surface-popover, #262628)",
              color: "var(--text-primary, #FFFFFF)",
            }}
          >
            {opt.label}
          </option>
        ))}
      </select>
      <ChevronDown
        size={13}
        style={{
          position: "absolute",
          right: 9,
          top: "50%",
          transform: "translateY(-50%)",
          pointerEvents: "none",
          color: "var(--text-secondary, rgba(255,255,255,0.6))",
        }}
      />
    </div>
  );
}

// ---------------------------------------------------------------------------
// Buttons (Subtle, Accent Filled, Destructive, CopyButton)
// ---------------------------------------------------------------------------

export interface SettingsButtonProps
  extends React.ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: "subtle" | "accent" | "destructive" | "ghost";
  size?: "sm" | "md";
}

export const SettingsButton: React.FC<SettingsButtonProps> = ({
  variant = "subtle",
  size = "md",
  disabled,
  style,
  className,
  children,
  ...rest
}) => {
  const [hovered, setHovered] = useState(false);

  const bg =
    variant === "accent"
      ? "var(--accent, #0A84FF)"
      : variant === "destructive"
      ? hovered
        ? "var(--destructive-hover, #F03E3E)"
        : "var(--destructive-fill, #E53E3E)"
      : variant === "ghost"
      ? hovered
        ? "var(--fill-hover, rgba(255,255,255,0.07))"
        : "transparent"
      : hovered
      ? "var(--fill-pill-hover, rgba(255,255,255,0.14))"
      : "var(--fill-pill, rgba(255,255,255,0.09))";

  const color =
    variant === "accent" || variant === "destructive"
      ? "#FFFFFF"
      : "var(--text-primary, #FFFFFF)";

  return (
    <button
      type="button"
      disabled={disabled}
      className={["press-scale", className].filter(Boolean).join(" ")}
      onMouseEnter={() => setHovered(true)}
      onMouseLeave={() => setHovered(false)}
      {...rest}
      style={{
        display: "inline-flex",
        alignItems: "center",
        justifyContent: "center",
        gap: 6,
        height: size === "sm" ? 26 : 30,
        padding: size === "sm" ? "0 10px" : "0 13px",
        borderRadius: 8,
        border:
          variant === "subtle"
            ? "1px solid var(--border-separator, rgba(255,255,255,0.09))"
            : "none",
        background: bg,
        color,
        fontSize: size === "sm" ? 12 : 12.5,
        fontWeight: 500,
        cursor: disabled ? "not-allowed" : "pointer",
        opacity: disabled ? 0.4 : hovered && variant === "accent" ? 0.9 : 1,
        transition: "background 120ms ease, opacity 120ms ease, transform 80ms ease",
        whiteSpace: "nowrap",
        flexShrink: 0,
        ...style,
      }}
    >
      {children}
    </button>
  );
};

export const CopyButton: React.FC<{
  text?: string;
  onGetText?: () => Promise<string> | string;
  label?: string;
  size?: "sm" | "md";
}> = ({ text, onGetText, label = "Copy", size = "sm" }) => {
  const [status, setStatus] = useState<"idle" | "copied" | "error">("idle");
  const timerRef = useRef<number | null>(null);

  useEffect(() => {
    return () => {
      if (timerRef.current) window.clearTimeout(timerRef.current);
    };
  }, []);

  const handleCopy = async () => {
    const val = onGetText ? await onGetText() : text ?? "";
    let ok = false;
    try {
      await navigator.clipboard.writeText(val);
      ok = true;
    } catch {
      try {
        const ta = document.createElement("textarea");
        ta.value = val;
        ta.setAttribute("readonly", "");
        ta.style.position = "fixed";
        ta.style.opacity = "0";
        document.body.appendChild(ta);
        ta.select();
        ok = document.execCommand("copy");
        document.body.removeChild(ta);
      } catch {
        ok = false;
      }
    }
    setStatus(ok ? "copied" : "error");
    if (timerRef.current) window.clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => setStatus("idle"), 2000);
  };

  return (
    <SettingsButton variant="subtle" size={size} onClick={handleCopy}>
      {status === "copied" ? <Check size={13} color="#30D158" /> : <Copy size={13} />}
      <span>{status === "copied" ? "Copied" : status === "error" ? "Copy failed" : label}</span>
    </SettingsButton>
  );
};

// ---------------------------------------------------------------------------
// Text Inputs, Password Input, TextArea & Range Slider
// ---------------------------------------------------------------------------

export const SettingsInput: React.FC<
  React.InputHTMLAttributes<HTMLInputElement> & { width?: number | string }
> = ({ width = "100%", style, ...rest }) => (
  <input
    {...rest}
    style={{
      width,
      height: 32,
      padding: "0 10px",
      borderRadius: 8,
      border: "1px solid var(--border-separator, rgba(255,255,255,0.1))",
      background: "var(--surface-input, rgba(0,0,0,0.22))",
      color: "var(--text-primary, #FFFFFF)",
      fontSize: 12.5,
      outline: "none",
      boxSizing: "border-box",
      ...style,
    }}
  />
);

export const SettingsPasswordInput: React.FC<{
  value: string;
  onChange: (value: string) => void;
  onKeyDown?: React.KeyboardEventHandler<HTMLInputElement>;
  placeholder?: string;
  width?: number | string;
  ariaLabel?: string;
}> = ({ value, onChange, onKeyDown, placeholder, width = "100%", ariaLabel }) => {
  const [shown, setShown] = useState(false);
  return (
    <div style={{ position: "relative", width, display: "flex", alignItems: "center" }}>
      <SettingsInput
        type={shown ? "text" : "password"}
        aria-label={ariaLabel}
        autoComplete="off"
        value={value}
        placeholder={placeholder}
        onKeyDown={onKeyDown}
        onChange={(e) => onChange(e.target.value.replace(/[\r\n]/g, ""))}
        style={{ paddingRight: 32 }}
      />
      <button
        type="button"
        aria-label={shown ? "Hide value" : "Show value"}
        onClick={() => setShown((s) => !s)}
        style={{
          position: "absolute",
          right: 6,
          background: "transparent",
          border: "none",
          color: "var(--text-secondary, rgba(255,255,255,0.55))",
          cursor: "pointer",
          padding: 4,
          display: "flex",
        }}
      >
        {shown ? <EyeOff size={14} /> : <Eye size={14} />}
      </button>
    </div>
  );
};

export const SettingsTextArea: React.FC<
  React.TextareaHTMLAttributes<HTMLTextAreaElement>
> = ({ style, ...rest }) => (
  <textarea
    {...rest}
    style={{
      width: "100%",
      padding: "9px 11px",
      borderRadius: 8,
      border: "1px solid var(--border-separator, rgba(255,255,255,0.1))",
      background: "var(--surface-input, rgba(0,0,0,0.22))",
      color: "var(--text-primary, #FFFFFF)",
      fontSize: 12.5,
      lineHeight: 1.45,
      outline: "none",
      resize: "vertical",
      boxSizing: "border-box",
      ...style,
    }}
  />
);

export const SettingsSlider: React.FC<{
  value: number;
  min: number;
  max: number;
  step: number;
  onChange: (val: number) => void;
  formatValue?: (val: number) => string;
  width?: number;
}> = ({ value, min, max, step, onChange, formatValue, width = 148 }) => (
  <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
    <input
      type="range"
      min={min}
      max={max}
      step={step}
      value={value}
      onChange={(e) => onChange(parseFloat(e.target.value))}
      style={{
        width,
        accentColor: "var(--accent, #0A84FF)",
        cursor: "pointer",
      }}
    />
    <span
      style={{
        minWidth: 44,
        textAlign: "right",
        fontSize: 12,
        fontWeight: 600,
        fontVariantNumeric: "tabular-nums",
        color: "var(--text-secondary, rgba(255,255,255,0.7))",
      }}
    >
      {formatValue ? formatValue(value) : `${Math.round(value * 100)}%`}
    </span>
  </div>
);

// ---------------------------------------------------------------------------
// Status Pill Badge
// ---------------------------------------------------------------------------

export const StatusBadge: React.FC<{
  tone: "green" | "blue" | "orange" | "red" | "gray" | "purple";
  children: React.ReactNode;
}> = ({ tone, children }) => {
  const hex = PALETTE_HEX[tone];
  return (
    <span
      style={{
        display: "inline-flex",
        alignItems: "center",
        gap: 5,
        padding: "2px 8px",
        borderRadius: 999,
        fontSize: 11,
        fontWeight: 600,
        color: `color-mix(in srgb, ${hex} 65%, var(--text-primary, #FFFFFF))`,
        background: `${hex}22`,
        border: `1px solid ${hex}44`,
        whiteSpace: "nowrap",
      }}
    >
      <span
        style={{
          width: 6,
          height: 6,
          borderRadius: "50%",
          background: hex,
        }}
      />
      {children}
    </span>
  );
};

// ---------------------------------------------------------------------------
// Inline Confirmation / Sub-Sheet Modal
// ---------------------------------------------------------------------------

export const SettingsModal: React.FC<{
  open: boolean;
  title: string;
  subtitle?: string;
  width?: number;
  onClose: () => void;
  children: React.ReactNode;
  footer?: React.ReactNode;
}> = ({ open, title, subtitle, width = 460, onClose, children, footer }) => {
  useEffect(() => {
    if (!open) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        onClose();
      }
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [open, onClose]);

  if (!open) return null;
  return (
    <div
      onClick={onClose}
      style={{
        position: "fixed",
        inset: 0,
        zIndex: 1200,
        background: "var(--scrim-modal, rgba(0,0,0,0.58))",
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        padding: 20,
      }}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={title}
        className="animate-modal-in"
        onClick={(e) => e.stopPropagation()}
        style={{
          width,
          maxWidth: "94vw",
          maxHeight: "86vh",
          display: "flex",
          flexDirection: "column",
          borderRadius: 14,
          background: "var(--surface-sheet, #1E1E1E)",
          border: "1px solid var(--border-strong, rgba(255,255,255,0.12))",
          boxShadow: "var(--shadow-modal, 0 20px 50px rgba(0,0,0,0.55))",
          overflow: "hidden",
        }}
      >
        <div
          style={{
            display: "flex",
            alignItems: "flex-start",
            justifyContent: "space-between",
            padding: "16px 18px 12px",
            borderBottom: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
          }}
        >
          <div>
            <div style={{ fontSize: 16, fontWeight: 700, color: "var(--text-primary, #FFF)" }}>
              {title}
            </div>
            {subtitle && (
              <div
                style={{
                  fontSize: 12,
                  color: "var(--text-secondary, rgba(255,255,255,0.55))",
                  marginTop: 2,
                }}
              >
                {subtitle}
              </div>
            )}
          </div>
          <button
            type="button"
            aria-label="Close modal"
            className="press-scale"
            onClick={onClose}
            style={{
              width: 26,
              height: 26,
              borderRadius: 13,
              border: "none",
              background: "var(--fill-pill, rgba(255,255,255,0.08))",
              color: "var(--text-secondary, rgba(255,255,255,0.7))",
              display: "flex",
              alignItems: "center",
              justifyContent: "center",
              cursor: "pointer",
            }}
          >
            <X size={14} />
          </button>
        </div>
        <div style={{ padding: 18, overflowY: "auto", flex: 1 }}>{children}</div>
        {footer && (
          <div
            style={{
              display: "flex",
              justifyContent: "flex-end",
              gap: 8,
              padding: "12px 18px",
              borderTop: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
            }}
          >
            {footer}
          </div>
        )}
      </div>
    </div>
  );
};
