import React, { useState } from "react";
import { ArrowRight, Check, Keyboard, Layout, ShieldCheck, Sparkles, X } from "lucide-react";
import type { MailLayoutStyle, ShortcutPreset } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { PoolbLockup, PoolbLogo } from "./BrandMark";

const LAYOUTS: Array<{ id: MailLayoutStyle; title: string; desc: string }> = [
  { id: "panels", title: "Panels", desc: "Classic 3-pane inbox, message list & reader" },
  { id: "wide", title: "Wide List", desc: "Single-line high-density list + optional Ask AI column" },
  { id: "spark", title: "Spark", desc: "Day-grouped wide stream with quick Mail / AI toggle" },
  { id: "minimal", title: "Minimal", desc: "Calm morning brief with Don't Forget & triage groups" },
];

const SHORTCUTS: Array<{ id: ShortcutPreset; label: string; sample: string }> = [
  { id: "poolb", label: "Poolb Default", sample: "E archive · R reply · Ctrl+K search" },
  { id: "apple_mail", label: "Apple Mail", sample: "Ctrl+R reply · Ctrl+Shift+E archive" },
  { id: "gmail", label: "Gmail", sample: "C compose · E archive · / search" },
  { id: "superhuman", label: "Superhuman", sample: "C compose · H snooze · / search" },
];

export const OnboardingTour: React.FC = () => {
  const open = useAppStore((s) => s.modals.onboardingOpen);
  const settings = useAppStore((s) => s.settings);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const openAddAccount = useAppStore((s) => s.openAddAccount);

  const [step, setStep] = useState(0);

  if (!open) return null;

  const finish = async () => {
    await updateSettings((s) => ({
      ...s,
      general: { ...s.general, welcomeTourCompleted: true },
    }));
    setOnboardingOpen(false);
    setStep(0);
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-6"
      style={{ backgroundColor: "rgba(0,0,0,0.72)" }}
    >
      <div
        style={{ backgroundColor: "var(--surface-sheet)", boxShadow: "var(--shadow-modal)" }}
        className="animate-inbox-reveal relative w-full max-w-[640px] overflow-hidden rounded-[20px] border border-[var(--border-strong)] p-8"
      >
        <button
          type="button"
          onClick={() => void finish()}
          className="absolute right-5 top-5 inline-flex h-[30px] w-[30px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
        >
          <X size={15} />
        </button>

        {step === 0 && (
          <div className="animate-reveal py-4 text-center">
            <div className="mx-auto mb-5 flex flex-col items-center gap-3">
              <PoolbLogo size={64} variant="app-icon" animated />
              <PoolbLockup layout="horizontal" markSize={18} />
            </div>
            <h1 className="font-editorial text-[32px] text-[var(--text-primary)]">
              Welcome to poolb
            </h1>
            <p className="mx-auto mt-3 max-w-[440px] text-[14px] leading-relaxed text-[var(--text-secondary)]">
              Built on a pure Rust core with local SQLite FTS5 search, zero-proxy privacy,
              hardware-composited 120fps motion, and bring-your-own AI.
            </p>
            <div className="mt-6 grid grid-cols-3 gap-3 text-left">
              {[
                { icon: ShieldCheck, color: "#40CBE0", title: "Local Privacy", text: "Direct IMAP/OAuth2 + Tracker Shield" },
                { icon: Layout, color: "#0A84FF", title: "4 Layouts", text: "Panels, Wide, Spark, and Minimal" },
                { icon: Sparkles, color: "#BF5AF2", title: "Built-in AI", text: "Local memory + approval-gated tools" },
              ].map((f) => (
                <div
                  key={f.title}
                  className="rounded-[12px] border border-[var(--border-separator)] bg-[var(--surface-settings-card)] p-3"
                >
                  <f.icon size={17} style={{ color: f.color }} />
                  <div className="mt-2 text-[13px] font-semibold">{f.title}</div>
                  <div className="mt-0.5 text-[11.5px] text-[var(--text-secondary)]">{f.text}</div>
                </div>
              ))}
            </div>
          </div>
        )}

        {step === 1 && (
          <div className="animate-reveal">
            <h2 className="font-display text-[22px] font-bold">Choose your layout</h2>
            <p className="mt-1 text-[13px] text-[var(--text-secondary)]">
              Switch anytime in Settings → Layout.
            </p>
            <div className="mt-5 grid grid-cols-2 gap-3">
              {LAYOUTS.map((l) => {
                const active = settings.appearance.layout === l.id;
                return (
                  <button
                    key={l.id}
                    type="button"
                    onClick={() =>
                      void updateSettings((s) => ({
                        ...s,
                        appearance: { ...s.appearance, layout: l.id },
                      }))
                    }
                    className={cn(
                      "rounded-[14px] border p-4 text-left transition-all",
                      active
                        ? "border-[var(--accent)] bg-[var(--accent)]/12"
                        : "border-[var(--border-separator)] bg-[var(--surface-settings-card)] hover:bg-[var(--fill-hover)]"
                    )}
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-[14px] font-semibold">{l.title}</span>
                      {active && <Check size={15} className="text-[var(--accent)]" />}
                    </div>
                    <p className="mt-1 text-[12px] text-[var(--text-secondary)]">{l.desc}</p>
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {step === 2 && (
          <div className="animate-reveal">
            <div className="flex items-center gap-2">
              <Keyboard size={18} className="text-[var(--accent)]" />
              <h2 className="font-display text-[22px] font-bold">Keyboard Shortcuts</h2>
            </div>
            <p className="mt-1 text-[13px] text-[var(--text-secondary)]">
              Pick the muscle memory you already know.
            </p>
            <div className="mt-5 space-y-2">
              {SHORTCUTS.map((sc) => {
                const active = settings.shortcuts.preset === sc.id;
                return (
                  <button
                    key={sc.id}
                    type="button"
                    onClick={() =>
                      void updateSettings((s) => ({
                        ...s,
                        shortcuts: { ...s.shortcuts, preset: sc.id },
                      }))
                    }
                    className={cn(
                      "flex w-full items-center justify-between rounded-[12px] border px-4 py-3 text-left transition-all",
                      active
                        ? "border-[var(--accent)] bg-[var(--accent)]/12"
                        : "border-[var(--border-separator)] bg-[var(--surface-settings-card)] hover:bg-[var(--fill-hover)]"
                    )}
                  >
                    <div>
                      <div className="text-[13.5px] font-semibold">{sc.label}</div>
                      <div className="text-[12px] text-[var(--text-secondary)]">{sc.sample}</div>
                    </div>
                    {active && <Check size={16} className="text-[var(--accent)]" />}
                  </button>
                );
              })}
            </div>
          </div>
        )}

        {/* Footer Controls */}
        <div className="mt-7 flex items-center justify-between border-t border-[var(--border-separator)] pt-4">
          <div className="flex items-center gap-1.5">
            {[0, 1, 2].map((i) => (
              <span
                key={i}
                className={cn(
                  "h-1.5 rounded-full transition-all",
                  step === i ? "w-5 bg-[var(--accent)]" : "w-1.5 bg-[var(--fill-pill-hover)]"
                )}
              />
            ))}
          </div>
          <div className="flex items-center gap-2">
            {step === 0 && (
              <button
                type="button"
                onClick={() => {
                  void finish();
                  openAddAccount();
                }}
                className="rounded-full bg-[var(--fill-pill)] px-4 py-2 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
              >
                Add Account Now
              </button>
            )}
            {step < 2 ? (
              <button
                type="button"
                onClick={() => setStep((s) => s + 1)}
                style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                className="inline-flex items-center gap-1.5 rounded-full px-5 py-2 text-[13px] font-semibold"
              >
                <span>Continue</span>
                <ArrowRight size={14} />
              </button>
            ) : (
              <button
                type="button"
                onClick={() => void finish()}
                style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                className="inline-flex items-center gap-1.5 rounded-full px-5 py-2 text-[13px] font-semibold"
              >
                <span>Open Inbox</span>
                <ArrowRight size={14} />
              </button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
};
