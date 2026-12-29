import React from "react";
import type { MailProvider } from "../lib/bindings";
import { cn } from "../lib/cn";

/** Official Poolb Brand Identity System Electric Blue (#3E62FF) & Obsidian (#0B0B0C). */
export const POOLB_BRAND = {
  electricBlue: "#3E62FF",
  electricBlueHover: "#2E52F0",
  obsidian: "#0B0B0C",
  alabaster: "#F6F6F4",
  mintStatus: "#5CE6A0",
} as const;

/**
 * Exact 3-piece vector geometry of the Poolb P/B Monogram Symbol (`viewBox="0 0 112 92"`):
 *  - `flap`: Top inverted envelope flap triangle
 *  - `letterP`: Lower-left P silhouette (stem + curved counter against the left diagonal)
 *  - `letterB`: Envelope body & twin-lobe B right silhouette
 *
 * Keeping the three solid pieces separate requires zero SVG masks, scales cleanly from 12px to
 * billboard size, and enables independent GPU-composited animations on startup and hover.
 */
export const POOLB_MONOGRAM_PATHS = {
  flap: "M 14.5 6 H 86.8 C 91.6 6 95.6 7.4 98.4 9.8 L 58.6 43.0 C 57.1 44.3 54.9 44.3 53.4 43.0 L 14.5 6 Z",
  letterP:
    "M 6 12.6 L 38.6 40.4 C 39.6 41.3 40.1 42.6 40.1 44.1 C 40.1 51.9 34.1 57.6 25.4 57.6 H 19.6 V 86 H 11.4 C 8.4 86 6 83.6 6 80.6 V 12.6 Z",
  letterB:
    "M 28.4 86 V 66.2 C 37.9 65.5 45.4 57.4 46.5 46.5 L 53.3 52.3 C 54.9 53.7 57.1 53.7 58.7 52.3 L 101.4 16.0 C 104.2 19.2 105.8 23.6 105.8 28.8 C 105.8 36.9 101.6 43.3 94.8 46.8 C 102.0 50.2 106.8 57.0 106.8 65.8 C 106.8 77.2 98.8 86 85.4 86 H 28.4 Z",
} as const;

export interface PoolbMonogramProps {
  size?: number;
  color?: string;
  className?: string;
  animated?: boolean;
  /** Offset in px applied to the envelope flap (e.g. interactive hover/click pop). */
  flapLift?: number;
  /** Subtle horizontal separation in px for interactive P/B breathing. */
  splitPx?: number;
}

/** Standalone Poolb P/B Monogram Symbol (exact brand identity vector). */
export const PoolbMonogram: React.FC<PoolbMonogramProps> = ({
  size = 24,
  color = "currentColor",
  className,
  animated = false,
  flapLift = 0,
  splitPx = 0,
}) => {
  const height = Math.round((size * 92) / 112);
  return (
    <svg
      width={size}
      height={height}
      viewBox="0 0 112 92"
      fill="none"
      xmlns="http://www.w3.org/2000/svg"
      className={cn("overflow-visible select-none shrink-0", animated && "poolb-pb-animated", className)}
      aria-label="Poolb"
    >
      <path
        d={POOLB_MONOGRAM_PATHS.letterP}
        fill={color}
        className={animated ? "poolb-pb-p" : undefined}
        style={
          splitPx
            ? {
                transform: `translate(${-splitPx}px, ${splitPx * 0.35}px)`,
                transition: "transform 260ms var(--ease-back-out)",
              }
            : { transition: "transform 260ms var(--ease-spring-smooth)" }
        }
      />
      <path
        d={POOLB_MONOGRAM_PATHS.letterB}
        fill={color}
        className={animated ? "poolb-pb-b" : undefined}
        style={
          splitPx
            ? {
                transform: `translate(${splitPx}px, ${splitPx * 0.35}px)`,
                transition: "transform 260ms var(--ease-back-out)",
              }
            : { transition: "transform 260ms var(--ease-spring-smooth)" }
        }
      />
      <path
        d={POOLB_MONOGRAM_PATHS.flap}
        fill={color}
        className={animated ? "poolb-pb-flap" : undefined}
        style={
          flapLift
            ? {
                transform: `translateY(${-flapLift}px)`,
                transition: "transform 280ms var(--ease-back-out)",
              }
            : { transition: "transform 280ms var(--ease-spring-smooth)" }
        }
      />
    </svg>
  );
};

/** Standalone lowercase geometric `poolb` wordmark matching the Brand Identity System. */
export const PoolbWordmark: React.FC<{
  size?: number;
  color?: string;
  className?: string;
}> = ({ size = 18, color = "currentColor", className }) => (
  <span
    className={cn(
      "font-display inline-block font-bold leading-none tracking-[-0.045em] select-none",
      className
    )}
    style={{ fontSize: size, color }}
  >
    poolb
  </span>
);

export type PoolbLogoVariant = "app-icon" | "electric" | "monochrome-light" | "symbol";

/**
 * Poolb App Icon & Badge mark (replaces all legacy placeholder logos).
 * Default `"app-icon"` renders the white P/B Monogram inside a matte obsidian squircle,
 * matching the "App Icon" application in the Poolb Brand Identity System.
 */
export const PoolbLogo: React.FC<{
  size?: number;
  variant?: PoolbLogoVariant;
  className?: string;
  animated?: boolean;
  flapLift?: number;
  splitPx?: number;
}> = ({
  size = 24,
  variant = "app-icon",
  className,
  animated = false,
  flapLift = 0,
  splitPx = 0,
}) => {
  if (variant === "symbol") {
    return (
      <PoolbMonogram
        size={size}
        className={className}
        animated={animated}
        flapLift={flapLift}
        splitPx={splitPx}
      />
    );
  }

  const isElectric = variant === "electric";
  const isLight = variant === "monochrome-light";
  const bg = isElectric
    ? POOLB_BRAND.electricBlue
    : isLight
      ? "#FFFFFF"
      : POOLB_BRAND.obsidian;
  const fg = isLight ? POOLB_BRAND.obsidian : "#FFFFFF";
  const border = isElectric
    ? "rgba(255,255,255,0.22)"
    : isLight
      ? "rgba(11,11,12,0.12)"
      : "rgba(255,255,255,0.14)";
  const radius = Math.max(4, Math.round(size * 0.24));
  const glyphSize = Math.round(size * 0.64);

  return (
    <span
      className={cn(
        "inline-flex shrink-0 items-center justify-center select-none",
        animated && "poolb-logo-bg",
        className
      )}
      style={{
        width: size,
        height: size,
        borderRadius: radius,
        backgroundColor: bg,
        boxShadow: `inset 0 0 0 1px ${border}`,
      }}
      aria-label="Poolb Mail"
    >
      <PoolbMonogram
        size={glyphSize}
        color={fg}
        animated={animated}
        flapLift={flapLift}
        splitPx={splitPx}
      />
    </span>
  );
};

/** Official Poolb Horizontal & Compact Stacked Brand Lockups. */
export const PoolbLockup: React.FC<{
  layout?: "horizontal" | "stacked";
  colorway?: "auto" | "white" | "black" | "electric";
  markSize?: number;
  className?: string;
  animated?: boolean;
}> = ({
  layout = "horizontal",
  colorway = "auto",
  markSize = 22,
  className,
  animated = false,
}) => {
  const color =
    colorway === "electric"
      ? POOLB_BRAND.electricBlue
      : colorway === "white"
        ? "#FFFFFF"
        : colorway === "black"
          ? POOLB_BRAND.obsidian
          : "var(--text-primary)";

  if (layout === "stacked") {
    return (
      <div className={cn("inline-flex flex-col items-center gap-1.5 select-none", className)}>
        <PoolbMonogram size={markSize} color={color} animated={animated} />
        <PoolbWordmark size={Math.max(12, Math.round(markSize * 0.44))} color={color} />
      </div>
    );
  }

  return (
    <div className={cn("inline-flex items-center gap-2 select-none", className)}>
      <PoolbMonogram size={markSize} color={color} animated={animated} />
      <PoolbWordmark size={Math.max(13, Math.round(markSize * 0.86))} color={color} />
    </div>
  );
};

/** Crisp 4-point AI sparkle SVG matching Poolb Mail's Ask AI design language. */
export const SparkleIcon: React.FC<{ size?: number; className?: string }> = ({
  size = 16,
  className,
}) => (
  <svg
    width={size}
    height={size}
    viewBox="0 0 24 24"
    fill="currentColor"
    className={className}
    aria-hidden="true"
  >
    <path d="M12 2C12.7 7.1 16.9 11.3 22 12C16.9 12.7 12.7 16.9 12 22C11.3 16.9 7.1 12.7 2 12C7.1 11.3 11.3 7.1 12 2Z" />
  </svg>
);

/** Clean vector provider badge for Activity Rail mini-badges (14px) and AccountSheet cards (40px). */
export const ProviderBadge: React.FC<{
  provider: MailProvider;
  size?: number;
  className?: string;
}> = ({ provider, size = 40, className }) => {
  const radius = size <= 18 ? 4 : 9;
  const fontSize = Math.round(size * 0.42);

  switch (provider) {
    case "gmail":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius }}
          className={cn(
            "inline-flex items-center justify-center bg-white text-[#EA4335] font-bold shadow-sm select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.65} height={size * 0.65} viewBox="0 0 24 24" fill="none">
            <path d="M3 7.5V18C3 18.83 3.67 19.5 4.5 19.5H6.5V11.4L12 15.5L17.5 11.4V19.5H19.5C20.33 19.5 21 18.83 21 18V7.5L12 14L3 7.5Z" fill="#EA4335" />
            <path d="M3 7.5L6.5 11.4V19.5H4.5C3.67 19.5 3 18.83 3 18V7.5Z" fill="#4285F4" />
            <path d="M21 7.5L17.5 11.4V19.5H19.5C20.33 19.5 21 18.83 21 18V7.5Z" fill="#34A853" />
            <path d="M17.5 11.4L21 7.5C21 6.12 19.46 5.3 18.35 6.12L12 10.8L5.65 6.12C4.54 5.3 3 6.12 3 7.5L12 14L17.5 11.4Z" fill="#FBBC05" opacity="0.3" />
          </svg>
        </div>
      );
    case "outlook":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius }}
          className={cn(
            "inline-flex items-center justify-center bg-white shadow-sm select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.66} height={size * 0.66} viewBox="0 0 24 24" fill="none">
            <rect x="3" y="5" width="18" height="14" rx="2.5" fill="#0078D4" />
            <path d="M3 8.5L12 14L21 8.5" stroke="#50E6FF" strokeWidth="2" strokeLinecap="round" />
            <rect x="4" y="9" width="8.5" height="8.5" rx="1.8" fill="#0364B8" />
            <circle cx="8.25" cy="13.25" r="2.2" stroke="white" strokeWidth="1.5" />
          </svg>
        </div>
      );
    case "i_cloud":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius }}
          className={cn(
            "inline-flex items-center justify-center bg-white shadow-sm select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.68} height={size * 0.68} viewBox="0 0 24 24" fill="none">
            <path
              d="M7.5 18H17.2C19.3 18 21 16.3 21 14.2C21 12.2 19.5 10.6 17.6 10.4C16.9 7.6 14.4 5.5 11.4 5.5C8.2 5.5 5.6 7.8 5.2 10.8C3.9 11.3 3 12.6 3 14.1C3 16.3 4.8 18 7.5 18Z"
              fill="url(#icloud_g)"
            />
            <defs>
              <linearGradient id="icloud_g" x1="12" y1="5" x2="12" y2="18" gradientUnits="userSpaceOnUse">
                <stop stopColor="#64D2FF" />
                <stop offset="1" stopColor="#0A84FF" />
              </linearGradient>
            </defs>
          </svg>
        </div>
      );
    case "yahoo":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius, fontSize }}
          className={cn(
            "inline-flex items-center justify-center bg-[#6001D2] text-white font-extrabold tracking-tight select-none shrink-0",
            className
          )}
        >
          y!
        </div>
      );
    case "aol":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius, fontSize: Math.round(size * 0.32) }}
          className={cn(
            "inline-flex items-center justify-center bg-[#FFCC00] text-[#111111] font-black tracking-tight select-none shrink-0",
            className
          )}
        >
          AOL
        </div>
      );
    case "fastmail":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius }}
          className={cn(
            "inline-flex items-center justify-center bg-[#1D54C8] text-white font-bold select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.62} height={size * 0.62} viewBox="0 0 24 24" fill="none">
            <rect x="3" y="6" width="18" height="12" rx="2" fill="#FFFFFF" />
            <path d="M3 7L12 13L21 7" stroke="#F59E0B" strokeWidth="2.4" strokeLinecap="round" />
          </svg>
        </div>
      );
    case "zoho":
      return (
        <div
          style={{ width: size, height: size, borderRadius: radius }}
          className={cn(
            "inline-flex items-center justify-center bg-white shadow-sm select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.65} height={size * 0.65} viewBox="0 0 24 24" fill="none">
            <rect x="3" y="6" width="18" height="12" rx="2.5" stroke="#2973EB" strokeWidth="2" />
            <path d="M4 7.5L12 13L20 7.5" stroke="#F59E0B" strokeWidth="2" strokeLinecap="round" />
          </svg>
        </div>
      );
    case "resend":
      return (
        <div
          style={{
            width: size,
            height: size,
            borderRadius: radius,
            boxShadow: "inset 0 0 0 1px rgba(255,255,255,0.16)",
          }}
          className={cn(
            "inline-flex items-center justify-center bg-[#09090B] text-white shadow-sm select-none shrink-0",
            className
          )}
        >
          <svg width={size * 0.62} height={size * 0.62} viewBox="0 0 24 24" fill="none">
            <path
              d="M6.5 19V5H13.4C16.3 5 18.2 6.6 18.2 9.2C18.2 11.2 17.0 12.6 15.0 13.1L18.5 19H15.2L12.1 13.6H9.4V19H6.5ZM9.4 11.1H13.1C14.5 11.1 15.3 10.4 15.3 9.25C15.3 8.1 14.5 7.45 13.1 7.45H9.4V11.1Z"
              fill="currentColor"
            />
          </svg>
        </div>
      );
    case "other":
    default:
      return (
        <div
          style={{
            width: size,
            height: size,
            borderRadius: radius,
            fontSize: Math.round(size * 0.5),
            background: "linear-gradient(180deg, #FCFCFC 0%, #DBDBDB 100%)",
          }}
          className={cn(
            "inline-flex items-center justify-center text-[#454F61] font-bold shadow-sm select-none shrink-0",
            className
          )}
        >
          @
        </div>
      );
  }
};
