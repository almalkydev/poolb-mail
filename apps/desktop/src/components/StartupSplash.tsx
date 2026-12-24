import React, { useCallback, useEffect, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { POOLB_BRAND, PoolbMonogram, PoolbWordmark } from "./BrandMark";

type SplashState = "entering" | "exiting" | "done";

interface StartupSplashProps {
  initialized: boolean;
  onRevealStart?: () => void;
  onComplete?: () => void;
}

const MIN_SPLASH_MS = 1050;
const MAX_SPLASH_WAIT_MS = 2400;
const EXIT_DURATION_MS = 340;
const REDUCED_TOTAL_MS = 100;

/**
 * Minimalist, high-craft startup reveal built exclusively around the Poolb P/B Monogram.
 *
 * - Zero loader bar, zero status text, zero square grids or borders
 * - Velvet dark/light backdrop with a single soft Electric Blue atmospheric vignette
 * - Standalone P/B Monogram enters via 3-piece envelope choreography (P, B, flap fold)
 * - Subtle cursor 3D parallax, hover flap lift, and click color flip (Monochrome <-> Electric Blue)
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
  const [tilt, setTilt] = useState({ rx: 0, ry: 0, ox: 0, oy: 0 });

  const exitingRef = useRef(false);
  const doneTimerRef = useRef<number | null>(null);
  const popTimerRef = useRef<number | null>(null);
  const markRef = useRef<HTMLButtonElement | null>(null);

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

      const waitMs = reducedMotion ? REDUCED_TOTAL_MS : skipFast ? 180 : EXIT_DURATION_MS;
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

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (reducedMotion || phase !== "entering") return;
    const rect = markRef.current?.getBoundingClientRect();
    if (!rect) return;
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const nx = Math.max(-1, Math.min(1, (e.clientX - cx) / 260));
    const ny = Math.max(-1, Math.min(1, (e.clientY - cy) / 260));
    setTilt({
      rx: -ny * 12,
      ry: nx * 12,
      ox: nx * 24,
      oy: ny * 24,
    });
  };

  const handlePointerLeave = () => {
    setTilt({ rx: 0, ry: 0, ox: 0, oy: 0 });
  };

  const handleLogoClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    setInteracted(true);
    setElectricMode((v) => !v);
    setPulseKey((k) => k + 1);
    setPopped(true);
    if (popTimerRef.current !== null) window.clearTimeout(popTimerRef.current);
    popTimerRef.current = window.setTimeout(() => setPopped(false), 360);
  };

  if (phase === "done") return null;

  const isReady = initialized || forceReady;
  const markColor = electricMode ? POOLB_BRAND.electricBlue : "var(--text-primary)";
  const flapLift = popped ? 12 : hovered ? 5.5 : 0;
  const splitPx = popped ? 3.0 : hovered ? 1.5 : 0;

  return (
    <div
      data-testid="startup-splash"
      data-state={phase}
      role="status"
      aria-live="polite"
      aria-label="Starting poolb"
      onPointerMove={handlePointerMove}
      onPointerLeave={handlePointerLeave}
      onClick={() => beginExit(true)}
      className={[
        "startup-splash fixed inset-0 z-[100] flex flex-col items-center justify-center overflow-hidden select-none",
        phase === "exiting"
          ? "startup-splash-exiting pointer-events-none"
          : "cursor-pointer",
      ].join(" ")}
      style={{
        backgroundColor: "var(--surface-frame)",
      }}
    >
      {/* Quiet velvet ambient vignette — pure smooth light depth, zero grid squares */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0"
        style={{
          background:
            "radial-gradient(ellipse 68% 58% at 50% 46%, rgba(62, 98, 255, 0.10) 0%, rgba(62, 98, 255, 0.03) 42%, transparent 74%)",
        }}
      />

      {/* Pointer-following soft ambient bloom directly behind the monogram */}
      <div
        aria-hidden="true"
        className="startup-splash-aura pointer-events-none absolute h-[340px] w-[340px] rounded-full"
        style={{
          background: electricMode
            ? "radial-gradient(circle, rgba(62,98,255,0.28) 0%, rgba(111,168,255,0.08) 46%, transparent 72%)"
            : "radial-gradient(circle, rgba(62,98,255,0.16) 0%, rgba(255,255,255,0.03) 45%, transparent 70%)",
          transform: reducedMotion
            ? undefined
            : `translate(${tilt.ox}px, ${tilt.oy}px)`,
          transition: "background 360ms ease, transform 260ms var(--ease-quad-out)",
        }}
      />

      {/* Standalone P/B Monogram + understated wordmark */}
      <div className="relative z-10 flex flex-col items-center">
        <div
          className="relative flex items-center justify-center"
          style={{ perspective: "780px" }}
        >
          {/* Soft circular pulse ring on interactive click */}
          {pulseKey > 0 && !reducedMotion && (
            <span
              key={pulseKey}
              aria-hidden="true"
              className="poolb-ripple-ring pointer-events-none absolute h-[112px] w-[112px] rounded-full"
              style={{
                border: `1.5px solid ${electricMode ? "#6FA8FF" : POOLB_BRAND.electricBlue}`,
              }}
            />
          )}

          <button
            ref={markRef}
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
                : `rotateX(${tilt.rx}deg) rotateY(${tilt.ry}deg) scale(${popped ? 1.08 : hovered ? 1.04 : 1})`,
              filter: hovered || electricMode
                ? "drop-shadow(0 14px 34px rgba(62, 98, 255, 0.34))"
                : "drop-shadow(0 10px 26px rgba(0, 0, 0, 0.42))",
              transition:
                "transform 220ms var(--ease-spring-smooth), filter 280ms ease",
              transformStyle: "preserve-3d",
            }}
          >
            <PoolbMonogram
              size={88}
              color={markColor}
              animated={!reducedMotion}
              flapLift={reducedMotion ? 0 : flapLift}
              splitPx={reducedMotion ? 0 : splitPx}
            />
          </button>
        </div>

        <div
          className="startup-splash-wordmark mt-3"
          style={{ transition: "color 240ms ease" }}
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
