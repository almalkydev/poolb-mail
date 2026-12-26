import React, { useCallback, useEffect, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { POOLB_BRAND, PoolbMonogram, PoolbWordmark } from "./BrandMark";

type SplashState = "entering" | "exiting" | "done";

interface StartupSplashProps {
  initialized: boolean;
  onRevealStart?: () => void;
  onComplete?: () => void;
}

const MIN_SPLASH_MS = 520;
const MAX_SPLASH_WAIT_MS = 1400;
const EXIT_DURATION_MS = 220;
const REDUCED_TOTAL_MS = 80;

/**
 * Minimalist, hardware-friendly startup reveal built around the Poolb P/B Monogram.
 *
 * - Strictly compositor-only animations (transform & opacity) — zero per-frame blur/drop-shadow
 *   filters, zero 3D preserve-3d traps, and zero pointermove React re-render storms so it runs
 *   at locked 60/120fps even on low-power Windows laptops and integrated GPUs.
 * - Standalone P/B Monogram enters cleanly, supports hover lift and click Monochrome <-> Electric Blue.
 */
export const StartupSplash: React.FC<StartupSplashProps> = ({
  initialized,
  onRevealStart,
  onComplete,
}) => {
  const [phase, setPhase] = useState<SplashState>("entering");
  const [minElapsed, setMinElapsed] = useState(false);
  const [forceReady, setForceReady] = useState(false);
  const [reducedMotion, setReducedMotion] = useState(false);

  const [electricMode, setElectricMode] = useState(false);
  const [hovered, setHovered] = useState(false);
  const [popped, setPopped] = useState(false);
  const [interacted, setInteracted] = useState(false);
  const [pulseKey, setPulseKey] = useState(0);

  const exitingRef = useRef(false);
  const doneTimerRef = useRef<number | null>(null);
  const popTimerRef = useRef<number | null>(null);

  const revealStartedRef = useRef(onRevealStart);
  const completedRef = useRef(onComplete);
  revealStartedRef.current = onRevealStart;
  completedRef.current = onComplete;

  useEffect(() => {
    const mq = window.matchMedia?.("(prefers-reduced-motion: reduce)");
    const isReduced = Boolean(mq?.matches);
    setReducedMotion(isReduced);

    if (isReduced) {
      const t = window.setTimeout(() => setMinElapsed(true), 20);
      return () => window.clearTimeout(t);
    }

    const minTimer = window.setTimeout(() => setMinElapsed(true), MIN_SPLASH_MS);
    const maxTimer = window.setTimeout(() => setForceReady(true), MAX_SPLASH_WAIT_MS);
    return () => {
      window.clearTimeout(minTimer);
      window.clearTimeout(maxTimer);
    };
  }, []);

  const beginExit = useCallback(
    (skipFast = false) => {
      if (exitingRef.current) return;
      exitingRef.current = true;
      setPhase("exiting");
      revealStartedRef.current?.();

      const waitMs = reducedMotion ? REDUCED_TOTAL_MS : skipFast ? 140 : EXIT_DURATION_MS;
      doneTimerRef.current = window.setTimeout(() => {
        setPhase("done");
        completedRef.current?.();
      }, waitMs);
    },
    [reducedMotion]
  );

  useEffect(() => {
    if (hovered || interacted) return;
    if ((initialized && minElapsed) || forceReady) {
      beginExit(false);
    }
  }, [initialized, minElapsed, forceReady, hovered, interacted, beginExit]);

  useEffect(() => {
    if (phase === "done") return;
    const onKey = (e: KeyboardEvent) => {
      if (e.key === "Escape" || e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        beginExit(true);
      }
    };
    window.addEventListener("keydown", onKey);
    return () => window.removeEventListener("keydown", onKey);
  }, [phase, beginExit]);

  useEffect(() => {
    return () => {
      if (doneTimerRef.current !== null) window.clearTimeout(doneTimerRef.current);
      if (popTimerRef.current !== null) window.clearTimeout(popTimerRef.current);
    };
  }, []);

  const handleLogoClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    setInteracted(true);
    setElectricMode((v) => !v);
    setPulseKey((k) => k + 1);
    setPopped(true);
    if (popTimerRef.current !== null) window.clearTimeout(popTimerRef.current);
    popTimerRef.current = window.setTimeout(() => setPopped(false), 260);
  };

  if (phase === "done") return null;

  const isReady = initialized || forceReady;
  const markColor = electricMode ? POOLB_BRAND.electricBlue : "var(--text-primary)";
  const flapLift = popped ? 10 : hovered ? 4.5 : 0;
  const splitPx = popped ? 2.5 : hovered ? 1.2 : 0;

  return (
    <div
      data-testid="startup-splash"
      data-state={phase}
      role="status"
      aria-live="polite"
      aria-label="Starting poolb"
      onClick={() => beginExit(true)}
      className={[
        "startup-splash fixed inset-0 z-[100] flex flex-col items-center justify-center overflow-hidden select-none",
        phase === "exiting"
          ? "startup-splash-exiting pointer-events-none"
          : "cursor-pointer",
      ].join(" ")}
      style={{
        backgroundColor: "var(--surface-frame)",
        contain: "strict",
      }}
    >
      {/* Static lightweight ambient radial depth — zero per-frame blur or infinite glow animations */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0"
        style={{
          background: electricMode
            ? "radial-gradient(ellipse 56% 48% at 50% 47%, rgba(62, 98, 255, 0.16) 0%, rgba(62, 98, 255, 0.04) 44%, transparent 72%)"
            : "radial-gradient(ellipse 56% 48% at 50% 47%, rgba(62, 98, 255, 0.09) 0%, rgba(62, 98, 255, 0.02) 44%, transparent 72%)",
        }}
      />

      {/* Standalone P/B Monogram + understated wordmark */}
      <div className="relative z-10 flex flex-col items-center">
        <div className="relative flex items-center justify-center">
          {/* Soft circular pulse ring on interactive click */}
          {pulseKey > 0 && !reducedMotion && (
            <span
              key={pulseKey}
              aria-hidden="true"
              className="poolb-ripple-ring pointer-events-none absolute h-[108px] w-[108px] rounded-full"
              style={{
                border: `1.5px solid ${electricMode ? "#6FA8FF" : POOLB_BRAND.electricBlue}`,
              }}
            />
          )}

          <button
            type="button"
            data-testid="startup-interactive-logo"
            aria-label="Interactive poolb emblem"
            onClick={handleLogoClick}
            onMouseEnter={() => setHovered(true)}
            onMouseLeave={() => setHovered(false)}
            className="startup-splash-emblem relative flex cursor-pointer items-center justify-center p-4 outline-none focus-visible:ring-2 focus-visible:ring-[#3E62FF] rounded-full"
            style={{
              background: "transparent",
              border: "none",
              transform: reducedMotion
                ? undefined
                : `scale(${popped ? 1.06 : hovered ? 1.03 : 1})`,
              transition: "transform 180ms var(--ease-quad-out)",
            }}
          >
            <PoolbMonogram
              size={84}
              color={markColor}
              animated={!reducedMotion}
              flapLift={reducedMotion ? 0 : flapLift}
              splitPx={reducedMotion ? 0 : splitPx}
            />
          </button>
        </div>

        <div
          className="startup-splash-wordmark mt-3"
          style={{ transition: "color 200ms ease" }}
        >
          <PoolbWordmark size={26} color={markColor} />
        </div>

        {interacted && isReady && (
          <button
            type="button"
            onClick={(e) => {
              e.stopPropagation();
              beginExit(true);
            }}
            style={{
              backgroundColor: "var(--compose-bg)",
              color: "var(--compose-ink)",
            }}
            className="animate-modal-in press-scale mt-6 inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-[12.5px] font-semibold shadow-sm"
          >
            <span>Enter poolb</span>
            <ArrowRight size={13} />
          </button>
        )}
      </div>
    </div>
  );
};
