import React, { useCallback, useEffect, useRef, useState } from "react";
import { ArrowRight } from "lucide-react";
import { POOLB_BRAND, PoolbLogo, type PoolbLogoVariant } from "./BrandMark";

type SplashState = "entering" | "exiting" | "done";

interface StartupSplashProps {
  initialized: boolean;
  onRevealStart?: () => void;
  onComplete?: () => void;
}

const MIN_SPLASH_MS = 1080;
const MAX_SPLASH_WAIT_MS = 2600;
const EXIT_DURATION_MS = 340;
const REDUCED_TOTAL_MS = 100;

const WORDMARK_LETTERS = ["p", "o", "o", "l", "b"] as const;

const COLORWAYS: Array<{
  variant: PoolbLogoVariant;
  label: string;
  aura: string;
  ring: string;
  wordmark: string;
}> = [
  {
    variant: "app-icon",
    label: "Obsidian",
    aura: "radial-gradient(circle, rgba(62,98,255,0.22) 0%, rgba(62,98,255,0.06) 44%, transparent 72%)",
    ring: POOLB_BRAND.electricBlue,
    wordmark: "var(--text-primary)",
  },
  {
    variant: "electric",
    label: "Electric Blue",
    aura: "radial-gradient(circle, rgba(62,98,255,0.34) 0%, rgba(100,210,255,0.10) 46%, transparent 74%)",
    ring: "#64D2FF",
    wordmark: POOLB_BRAND.electricBlue,
  },
  {
    variant: "monochrome-light",
    label: "Monochrome",
    aura: "radial-gradient(circle, rgba(255,255,255,0.16) 0%, rgba(62,98,255,0.06) 44%, transparent 72%)",
    ring: "var(--text-primary)",
    wordmark: "var(--text-primary)",
  },
];

/**
 * Interactive branded Poolb startup splash.
 *
 * Features the official 3-piece Poolb P/B Monogram Symbol with:
 *  - Choreographed GPU-composited entrance (P stem, B lobes, envelope flap drop, letter stagger)
 *  - Live 3D magnetic cursor tilt + pointer-tracked specular sheen
 *  - Hover envelope-flap lift & P/B breathing separation
 *  - Clickable interactive pop with Electric Blue ripple burst & official colorway cycling
 *  - Smart auto-exit that pauses while actively interacting with the emblem (never traps users)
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

  // Interactive emblem state
  const [colorwayIdx, setColorwayIdx] = useState(0);
  const [hovered, setHovered] = useState(false);
  const [popped, setPopped] = useState(false);
  const [interacted, setInteracted] = useState(false);
  const [rippleKey, setRippleKey] = useState(0);
  const [tilt, setTilt] = useState({ rx: 0, ry: 0, gx: 50, gy: 50 });

  const exitingRef = useRef(false);
  const doneTimerRef = useRef<number | null>(null);
  const popTimerRef = useRef<number | null>(null);
  const emblemRef = useRef<HTMLButtonElement | null>(null);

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

  // Auto-exit once hydrated unless the user is actively hovering or exploring the logo
  useEffect(() => {
    if (hovered || interacted) return;
    if ((initialized && minElapsed) || forceReady) {
      beginExit(false);
    }
  }, [initialized, minElapsed, forceReady, hovered, interacted, beginExit]);

  // Keyboard shortcuts (Escape / Enter / Space) exit immediately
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
    const rect = emblemRef.current?.getBoundingClientRect();
    if (!rect) return;
    const cx = rect.left + rect.width / 2;
    const cy = rect.top + rect.height / 2;
    const nx = Math.max(-1, Math.min(1, (e.clientX - cx) / 220));
    const ny = Math.max(-1, Math.min(1, (e.clientY - cy) / 220));
    setTilt({
      rx: -ny * 15,
      ry: nx * 15,
      gx: 50 + nx * 32,
      gy: 50 + ny * 32,
    });
  };

  const handlePointerLeave = () => {
    setTilt({ rx: 0, ry: 0, gx: 50, gy: 50 });
  };

  const handleEmblemClick = (e: React.MouseEvent<HTMLButtonElement>) => {
    e.stopPropagation();
    setInteracted(true);
    setColorwayIdx((idx) => (idx + 1) % COLORWAYS.length);
    setRippleKey((k) => k + 1);
    setPopped(true);
    if (popTimerRef.current !== null) window.clearTimeout(popTimerRef.current);
    popTimerRef.current = window.setTimeout(() => setPopped(false), 380);
  };

  if (phase === "done") return null;

  const isReady = initialized || forceReady;
  const progressScale = isReady ? 1 : 0.72;
  const colorway = COLORWAYS[colorwayIdx];
  const flapLift = popped ? 11 : hovered ? 5.5 : 0;
  const splitPx = popped ? 3.2 : hovered ? 1.6 : 0;

  return (
    <div
      data-testid="startup-splash"
      data-state={phase}
      role="status"
      aria-live="polite"
      aria-label="Starting Poolb Mail"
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
      {/* Subtle Swiss geometric grid texture matching the Poolb Brand Identity System */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0 opacity-[0.06]"
        style={{
          backgroundImage:
            "linear-gradient(to right, var(--text-primary) 1px, transparent 1px), linear-gradient(to bottom, var(--text-primary) 1px, transparent 1px)",
          backgroundSize: "56px 56px",
          maskImage: "radial-gradient(circle at 50% 48%, black 18%, transparent 72%)",
          WebkitMaskImage: "radial-gradient(circle at 50% 48%, black 18%, transparent 72%)",
        }}
      />

      {/* Pointer-responsive Electric Blue atmospheric aura */}
      <div
        aria-hidden="true"
        className="startup-splash-aura pointer-events-none absolute h-[440px] w-[440px] rounded-full"
        style={{
          background: colorway.aura,
          transform: reducedMotion
            ? undefined
            : `translate(${(tilt.gx - 50) * 1.1}px, ${(tilt.gy - 50) * 1.1}px)`,
          transition: "background 320ms ease, transform 240ms var(--ease-quad-out)",
        }}
      />

      {/* Centered Interactive Emblem + Staggered Wordmark + Progress */}
      <div className="relative z-10 flex flex-col items-center">
        <div
          className="relative flex items-center justify-center"
          style={{ perspective: "760px" }}
        >
          {/* Expanding Electric Blue ripple ring on emblem click */}
          {rippleKey > 0 && !reducedMotion && (
            <span
              key={rippleKey}
              aria-hidden="true"
              className="poolb-ripple-ring pointer-events-none absolute h-[108px] w-[108px] rounded-[28px]"
              style={{ border: `2px solid ${colorway.ring}` }}
            />
          )}

          {/* Interactive 3D-tilting Poolb P/B Monogram Button */}
          <button
            ref={emblemRef}
            type="button"
            data-testid="startup-interactive-logo"
            aria-label={`Interactive Poolb logo (${colorway.label} colorway — click to cycle)`}
            onClick={handleEmblemClick}
            onMouseEnter={() => setHovered(true)}
            onMouseLeave={() => setHovered(false)}
            className="startup-splash-emblem group relative flex h-[108px] w-[108px] cursor-pointer items-center justify-center rounded-[28px] outline-none focus-visible:ring-2 focus-visible:ring-[#3E62FF]"
            style={{
              border: "1px solid var(--border-strong)",
              background:
                "linear-gradient(180deg, rgba(255,255,255,0.06) 0%, rgba(255,255,255,0.015) 100%)",
              boxShadow: hovered
                ? "0 20px 52px rgba(62, 98, 255, 0.24), inset 0 1px 0 rgba(255,255,255,0.16)"
                : "0 14px 36px rgba(0, 0, 0, 0.36), inset 0 1px 0 rgba(255,255,255,0.09)",
              transform: reducedMotion
                ? undefined
                : `rotateX(${tilt.rx}deg) rotateY(${tilt.ry}deg) scale(${popped ? 1.07 : hovered ? 1.03 : 1})`,
              transition:
                "transform 200ms var(--ease-spring-smooth), box-shadow 240ms ease",
              transformStyle: "preserve-3d",
            }}
          >
            {/* Dynamic cursor specular highlight */}
            {!reducedMotion && (
              <span
                aria-hidden="true"
                className="pointer-events-none absolute inset-0 rounded-[27px] transition-opacity duration-200"
                style={{
                  opacity: hovered ? 0.85 : 0.3,
                  background: `radial-gradient(circle at ${tilt.gx}% ${tilt.gy}%, rgba(255,255,255,0.16) 0%, transparent 62%)`,
                }}
              />
            )}

            <PoolbLogo
              size={80}
              variant={colorway.variant}
              animated={!reducedMotion}
              flapLift={reducedMotion ? 0 : flapLift}
              splitPx={reducedMotion ? 0 : splitPx}
            />
          </button>
        </div>

        {/* Lowercase geometric `poolb` wordmark with staggered letter entrance */}
        <h1
          className="startup-splash-wordmark font-display mt-5 flex items-baseline text-[28px] font-bold leading-none tracking-[-0.045em]"
          style={{ color: colorway.wordmark, transition: "color 240ms ease" }}
          aria-label="poolb"
        >
          {WORDMARK_LETTERS.map((ch, idx) => (
            <span
              key={idx}
              className={!reducedMotion ? "poolb-letter-in inline-block" : "inline-block"}
              style={
                !reducedMotion
                  ? { animationDelay: `${210 + idx * 42}ms` }
                  : undefined
              }
            >
              {ch}
            </span>
          ))}
        </h1>

        <p
          className="startup-splash-status mt-2 text-[12.5px] font-medium tracking-[-0.005em] transition-opacity duration-200"
          style={{ color: "var(--text-secondary)" }}
        >
          {interacted
            ? `${colorway.label} · Click logo to switch colorway`
            : isReady
              ? "Fast, local-first mail · Ready"
              : "Loading accounts & local store..."}
        </p>

        {/* Hairline GPU-composited progress meter */}
        <div
          className="startup-splash-track mt-4 h-[2px] w-[184px] overflow-hidden rounded-full"
          style={{ backgroundColor: "var(--border-strong)" }}
          aria-hidden="true"
        >
          <div
            className="h-full w-full origin-left rounded-full"
            style={{
              background: `linear-gradient(90deg, ${POOLB_BRAND.electricBlue} 0%, #64D2FF 100%)`,
              transform: `scaleX(${progressScale})`,
              transition: reducedMotion
                ? "transform 80ms linear"
                : isReady
                  ? "transform 240ms var(--spring-ease)"
                  : "transform 820ms var(--ease-intro)",
            }}
          />
        </div>

        {/* Explicit Continue button when user stays to play with the logo */}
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
            className="animate-modal-in press-scale mt-5 inline-flex items-center gap-1.5 rounded-full px-4 py-1.5 text-[12.5px] font-semibold shadow-sm"
          >
            <span>Enter poolb</span>
            <ArrowRight size={13} />
          </button>
        )}
      </div>

      {/* Quiet interactive hint */}
      <span
        className="startup-splash-hint absolute bottom-6 text-[11px] font-medium tracking-[0.01em]"
        style={{ color: "var(--text-tertiary)" }}
      >
        {interacted
          ? "Press Space or click anywhere outside to continue"
          : "Click logo to interact · Click anywhere to skip"}
      </span>
    </div>
  );
};
