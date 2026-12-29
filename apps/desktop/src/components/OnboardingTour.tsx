import React, { useEffect, useState } from "react";
import {
  AlertCircle,
  ArrowLeft,
  ArrowRight,
  Bell,
  Check,
  CheckCircle2,
  ExternalLink,
  Eye,
  EyeOff,
  FolderArchive,
  KeyRound,
  Keyboard,
  Laptop,
  Layout,
  Loader2,
  Mail,
  Monitor,
  Moon,
  Power,
  QrCode,
  ShieldCheck,
  SlidersHorizontal,
  Sparkles,
  Sun,
  Terminal,
  Upload,
} from "lucide-react";
import type {
  AiProviderKind,
  ColorTheme,
  ListDensity,
  MailLayoutStyle,
  MailProvider,
  ShortcutPreset,
} from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { transport } from "../lib/transport";
import { cn } from "../lib/cn";
import { PoolbLockup, PoolbMonogram, PoolbWordmark, ProviderBadge } from "./BrandMark";

type OnboardingStepId =
  | "welcome"
  | "restore"
  | "accounts"
  | "layout"
  | "tabs"
  | "shortcuts"
  | "ai"
  | "features";

const MAIN_FLOW: OnboardingStepId[] = [
  "welcome",
  "accounts",
  "layout",
  "tabs",
  "shortcuts",
  "ai",
  "features",
];

const STEP_LABELS: Record<Exclude<OnboardingStepId, "restore">, string> = {
  welcome: "Welcome",
  accounts: "Accounts",
  layout: "Layout",
  tabs: "Inbox Tabs",
  shortcuts: "Shortcuts",
  ai: "AI",
  features: "Finish",
};

const PROVIDERS: Array<{ id: MailProvider; name: string; tag: string }> = [
  { id: "gmail", name: "Gmail", tag: "App Password · OAuth" },
  { id: "outlook", name: "Outlook", tag: "Microsoft Graph" },
  { id: "i_cloud", name: "iCloud", tag: "Apple ID" },
  { id: "yahoo", name: "Yahoo", tag: "App Password" },
  { id: "fastmail", name: "Fastmail", tag: "IMAP · Aliases" },
  { id: "aol", name: "AOL", tag: "App Password" },
  { id: "zoho", name: "Zoho", tag: "Auto Region" },
  { id: "resend", name: "Resend", tag: "API Key · SMTP" },
  { id: "other", name: "Other", tag: "IMAP / SMTP" },
];

const LAYOUTS: Array<{ id: MailLayoutStyle; title: string; desc: string }> = [
  { id: "panels", title: "Panels", desc: "Classic 3-pane sidebar, list & reader" },
  { id: "wide", title: "Wide List", desc: "Single-line high-density rows + AI column" },
  { id: "spark", title: "Spark", desc: "Day-grouped stream with Mail / AI toggle" },
  { id: "minimal", title: "Minimal", desc: "Calm morning brief with triage groups" },
];

const SHORTCUTS: Array<{
  id: ShortcutPreset;
  label: string;
  desc: string;
  keys: Array<{ action: string; combo: string[] }>;
}> = [
  {
    id: "poolb",
    label: "Poolb Default",
    desc: "Fast single-key triage with standard Ctrl+ shortcuts",
    keys: [
      { action: "Compose", combo: ["Ctrl", "N"] },
      { action: "Archive", combo: ["E"] },
      { action: "Reply", combo: ["R"] },
      { action: "Snooze", combo: ["H"] },
      { action: "Search", combo: ["Ctrl", "K"] },
    ],
  },
  {
    id: "apple_mail",
    label: "Apple Mail",
    desc: "Familiar modifier-first shortcuts",
    keys: [
      { action: "Compose", combo: ["Ctrl", "N"] },
      { action: "Archive", combo: ["Ctrl", "Shift", "E"] },
      { action: "Reply", combo: ["Ctrl", "R"] },
      { action: "Snooze", combo: ["H"] },
      { action: "Search", combo: ["Ctrl", "Alt", "F"] },
    ],
  },
  {
    id: "gmail",
    label: "Gmail",
    desc: "Classic webmail muscle memory",
    keys: [
      { action: "Compose", combo: ["C"] },
      { action: "Archive", combo: ["E"] },
      { action: "Reply", combo: ["R"] },
      { action: "Snooze", combo: ["B"] },
      { action: "Search", combo: ["/"] },
    ],
  },
  {
    id: "superhuman",
    label: "Superhuman",
    desc: "Keyboard-first speed triage",
    keys: [
      { action: "Compose", combo: ["C"] },
      { action: "Archive", combo: ["E"] },
      { action: "Reply", combo: ["R"] },
      { action: "Snooze", combo: ["H"] },
      { action: "Search", combo: ["/"] },
    ],
  },
];

const DEMO_NOTIFICATIONS = [
  {
    initials: "MP",
    color: "#0A84FF",
    sender: "Maya Patel",
    subject: "Design polish sign-off ready",
    snippet: "All contrast checks passed — good to lock the release?",
    time: "now",
  },
  {
    initials: "LO",
    color: "#BF5AF2",
    sender: "Liam Okafor",
    subject: "Architecture Sync · 2:00 PM",
    snippet: "Calendar invite updated with the new conference link.",
    time: "4m",
  },
  {
    initials: "ER",
    color: "#30D158",
    sender: "Elena Rostova",
    subject: "Security audit complete",
    snippet: "32 XSS and SSRF test vectors verified with zero findings.",
    time: "12m",
  },
];

/** Schematic miniature preview matching each of the 4 mail layouts */
const LayoutWireframe: React.FC<{ id: MailLayoutStyle; active: boolean }> = ({ id, active }) => {
  const bar = active ? "bg-[var(--accent)]/60" : "bg-[var(--text-tertiary)]/55";
  const line = "bg-[var(--text-tertiary)]/30";
  const panel = "bg-[var(--surface-list)] border border-[var(--border-separator)]";

  return (
    <div className="mb-3 flex h-[86px] w-full gap-1.5 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-frame)] p-2">
      {/* Rail */}
      <div className="flex w-2.5 flex-col items-center gap-1 pt-0.5">
        <span className={cn("h-2 w-2 rounded-[3px]", bar)} />
        <span className={cn("h-1.5 w-1.5 rounded-[2px]", line)} />
        <span className={cn("h-1.5 w-1.5 rounded-[2px]", line)} />
      </div>
      {/* Sidebar */}
      <div className="flex w-9 flex-col gap-1 rounded-[5px] bg-[var(--surface-sidebar)] p-1.5">
        <span className={cn("h-2 w-full rounded-full", bar)} />
        <span className={cn("h-1.5 w-4/5 rounded-full", line)} />
        <span className={cn("h-1.5 w-3/5 rounded-full", line)} />
        <span className={cn("h-1.5 w-4/5 rounded-full", line)} />
      </div>
      {id === "panels" && (
        <>
          <div className={cn("flex w-16 flex-col gap-1 rounded-[5px] p-1.5", panel)}>
            <span className={cn("h-3 w-full rounded-[3px]", active ? "bg-[var(--accent)]/25" : line)} />
            <span className={cn("h-3 w-full rounded-[3px]", line)} />
            <span className={cn("h-3 w-full rounded-[3px]", line)} />
          </div>
          <div className={cn("flex flex-1 flex-col gap-1.5 rounded-[5px] p-2", panel)}>
            <span className={cn("h-2 w-2/3 rounded-full", bar)} />
            <span className={cn("h-1.5 w-full rounded-full", line)} />
            <span className={cn("h-1.5 w-5/6 rounded-full", line)} />
            <span className={cn("h-1.5 w-3/4 rounded-full", line)} />
          </div>
        </>
      )}
      {id === "wide" && (
        <>
          <div className={cn("flex flex-1 flex-col gap-1.5 rounded-[5px] p-1.5", panel)}>
            {[0, 1, 2, 3].map((row) => (
              <div key={row} className="flex items-center gap-1.5">
                <span className={cn("h-2 w-7 rounded-full", row === 0 ? bar : line)} />
                <span className={cn("h-1.5 flex-1 rounded-full", line)} />
              </div>
            ))}
          </div>
          <div className="flex w-12 flex-col justify-between rounded-[5px] border border-[var(--border-separator)] bg-[var(--surface-assistant)] p-1.5">
            <span className={cn("h-1.5 w-6 rounded-full", bar)} />
            <span className={cn("h-3 w-full rounded-[3px]", line)} />
          </div>
        </>
      )}
      {id === "spark" && (
        <div className={cn("flex flex-1 flex-col gap-1.5 rounded-[5px] p-1.5", panel)}>
          <div className="mx-auto flex gap-1">
            <span className={cn("h-2 w-7 rounded-full", bar)} />
            <span className={cn("h-2 w-7 rounded-full", line)} />
          </div>
          <span className={cn("h-1.5 w-8 rounded-full", line)} />
          <span className={cn("h-2.5 w-full rounded-[3px]", active ? "bg-[var(--accent)]/20" : line)} />
          <span className={cn("h-2.5 w-full rounded-[3px]", line)} />
        </div>
      )}
      {id === "minimal" && (
        <div className={cn("flex flex-1 flex-col items-center justify-center gap-1.5 rounded-[5px] px-4 py-2", panel)}>
          <span className={cn("h-2.5 w-20 rounded-full", bar)} />
          <div className="grid w-full grid-cols-2 gap-1">
            <span className={cn("h-5 rounded-[4px]", line)} />
            <span className={cn("h-5 rounded-[4px]", line)} />
          </div>
          <span className={cn("h-2.5 w-full rounded-[3px]", line)} />
        </div>
      )}
    </div>
  );
};

/** Interactive spring-physics 3-card notification stack (expands on hover) */
const NotificationStackPreview: React.FC = () => {
  const [expanded, setExpanded] = useState(false);

  return (
    <div
      onMouseEnter={() => setExpanded(true)}
      onMouseLeave={() => setExpanded(false)}
      onClick={() => setExpanded((v) => !v)}
      className="relative mx-auto w-full max-w-[380px] cursor-pointer select-none transition-all duration-300"
      style={{ height: expanded ? 248 : 114 }}
      title="Hover or click to expand notification stack"
    >
      {DEMO_NOTIFICATIONS.map((item, idx) => {
        const translateY = expanded ? idx * 82 : idx * 12;
        const scale = expanded ? 1 : 1 - idx * 0.045;
        const opacity = expanded ? 1 : 1 - idx * 0.18;
        return (
          <div
            key={item.sender}
            className="absolute left-0 right-0 flex items-center gap-3 rounded-[14px] border border-[var(--border-strong)] px-3.5 py-3 shadow-lg"
            style={{
              backgroundColor: "var(--surface-sheet)",
              zIndex: DEMO_NOTIFICATIONS.length - idx,
              transform: `translateY(${translateY}px) scale(${scale})`,
              opacity,
              transition:
                "transform 440ms var(--ease-spring-smooth), opacity 280ms var(--ease-quad-out)",
            }}
          >
            <div
              className="flex h-[34px] w-[34px] shrink-0 items-center justify-center rounded-full text-[11.5px] font-bold text-white"
              style={{ backgroundColor: item.color }}
            >
              {item.initials}
            </div>
            <div className="min-w-0 flex-1">
              <div className="flex items-center justify-between gap-2">
                <span className="truncate text-[12.5px] font-semibold text-[var(--text-primary)]">
                  {item.sender}
                </span>
                <span className="shrink-0 text-[10.5px] text-[var(--text-tertiary)]">
                  {item.time}
                </span>
              </div>
              <div className="truncate text-[12px] font-medium text-[var(--text-primary)]/90">
                {item.subject}
              </div>
              <div className="truncate text-[11px] text-[var(--text-secondary)]">
                {item.snippet}
              </div>
            </div>
          </div>
        );
      })}
    </div>
  );
};

export const OnboardingTour: React.FC = () => {
  const open = useAppStore((s) => s.modals.onboardingOpen);
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const aiProviders = useAppStore((s) => s.aiProviders);
  const setOnboardingOpen = useAppStore((s) => s.setOnboardingOpen);
  const updateSettings = useAppStore((s) => s.updateSettings);
  const openAddAccount = useAppStore((s) => s.openAddAccount);
  const pushToast = useAppStore((s) => s.pushToast);

  const [step, setStep] = useState<OnboardingStepId>("welcome");
  const [exitingIris, setExitingIris] = useState(false);

  // Restore / Link device state
  const [pairingCode, setPairingCode] = useState<string | null>(null);
  const [pairingBusy, setPairingBusy] = useState(false);
  const [backupPath, setBackupPath] = useState("");
  const [backupPassword, setBackupPassword] = useState("");
  const [restoreStatus, setRestoreStatus] = useState<{
    kind: "ok" | "err";
    text: string;
  } | null>(null);
  const [restoreBusy, setRestoreBusy] = useState(false);

  // AI step state
  const [aiTab, setAiTab] = useState<"gemini" | "cli" | "apikey">("gemini");
  const [selectedApiProvider, setSelectedApiProvider] = useState<AiProviderKind>("open_ai");
  const [apiKeyInput, setApiKeyInput] = useState("");
  const [showKey, setShowKey] = useState(false);
  const [aiBusy, setAiBusy] = useState(false);
  const [aiMsg, setAiMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);

  // Launch at login state
  const [launchAtLogin, setLaunchAtLogin] = useState(settings.general.launchAtLogin);

  useEffect(() => {
    setLaunchAtLogin(settings.general.launchAtLogin);
  }, [settings.general.launchAtLogin]);

  if (!open) return null;

  const mainIdx = MAIN_FLOW.indexOf(step);

  const finish = async (withIris = true) => {
    await updateSettings((s) => ({
      ...s,
      general: { ...s.general, welcomeTourCompleted: true },
    }));
    if (withIris) {
      setExitingIris(true);
      window.setTimeout(() => {
        setOnboardingOpen(false);
        setExitingIris(false);
        setStep("welcome");
      }, 650);
    } else {
      setOnboardingOpen(false);
      setStep("welcome");
    }
  };

  const goNext = () => {
    if (step === "restore") {
      setStep("accounts");
      return;
    }
    const idx = MAIN_FLOW.indexOf(step);
    if (idx >= 0 && idx < MAIN_FLOW.length - 1) {
      setStep(MAIN_FLOW[idx + 1]);
    } else {
      void finish(true);
    }
  };

  const goBack = () => {
    if (step === "restore") {
      setStep("welcome");
      return;
    }
    const idx = MAIN_FLOW.indexOf(step);
    if (idx > 0) {
      setStep(MAIN_FLOW[idx - 1]);
    }
  };

  const handleStartPairing = async () => {
    setPairingBusy(true);
    try {
      const res = await transport.startDevicePairing();
      setPairingCode(res.code);
    } catch (err) {
      pushToast({
        label: err instanceof Error ? err.message : "Could not start device pairing",
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
    } finally {
      setPairingBusy(false);
    }
  };

  const handleRestoreBackup = async () => {
    if (!backupPath.trim() || !backupPassword) {
      setRestoreStatus({
        kind: "err",
        text: "Enter the path to your .poolbbackup or .bloopbackup file and its password.",
      });
      return;
    }
    setRestoreBusy(true);
    setRestoreStatus(null);
    try {
      const trimmedPath = backupPath.trim();
      const res = await transport.restoreBackup({
        sourcePath: trimmedPath,
        passphraseOrRecoveryKey: backupPassword,
        format: trimmedPath.toLowerCase().endsWith(".bloopbackup") ? "legacy_pbkdf2" : "poolb1",
      });
      setRestoreStatus({
        kind: "ok",
        text: `Restored ${res.restoredAccounts} account(s) and ${res.restoredMessages} messages.`,
      });
      await useAppStore.getState().bootstrap();
    } catch (err) {
      setRestoreStatus({
        kind: "err",
        text: err instanceof Error ? err.message : "Could not decrypt or restore backup.",
      });
    } finally {
      setRestoreBusy(false);
    }
  };

  const handleSaveAiKey = async (provider: AiProviderKind) => {
    const key = apiKeyInput.trim();
    if (!key) {
      setAiMsg({ kind: "err", text: "Paste your API key to connect." });
      return;
    }
    setAiBusy(true);
    setAiMsg(null);
    try {
      const res = await transport.saveAiApiKey({
        provider,
        apiKey: key,
        customBaseUrl: null,
        customName: null,
        validateLive: true,
      });
      const latestProviders = await transport.listAiProviders();
      useAppStore.setState({ aiProviders: latestProviders });
      await updateSettings((s) => ({
        ...s,
        ai: { ...s.ai, enabled: true, activeProvider: provider },
      }));
      setApiKeyInput("");
      setAiMsg({
        kind: "ok",
        text: `${res.displayName} connected and saved securely in Windows Credential Manager.`,
      });
    } catch (err) {
      setAiMsg({
        kind: "err",
        text: err instanceof Error ? err.message : "Could not validate API key.",
      });
    } finally {
      setAiBusy(false);
    }
  };

  const handleSelectCliProvider = async (provider: AiProviderKind, label: string) => {
    await updateSettings((s) => ({
      ...s,
      ai: { ...s.ai, enabled: true, activeProvider: provider },
    }));
    setAiMsg({ kind: "ok", text: `Using ${label} as your active AI provider.` });
  };

  const handleToggleLaunchAtLogin = async () => {
    const next = !launchAtLogin;
    setLaunchAtLogin(next);
    try {
      await transport.systemSetLaunchAtLogin(next, false);
      await updateSettings((s) => ({
        ...s,
        general: { ...s.general, launchAtLogin: next },
      }));
    } catch {
      /* fallback keeps setting in store */
    }
  };

  const cliProviders = aiProviders.filter((p) => !p.usesApiKey);
  const configuredAi = aiProviders.find(
    (p) => p.status === "ready" || p.keyHint.configured
  );

  const disabledDefaultTabs = settings.appearance.inboxTabsDisabledDefaults;
  const toggleDefaultTab = (tabId: "updates" | "promotions" | "social") => {
    const has = disabledDefaultTabs.includes(tabId);
    const next = has
      ? disabledDefaultTabs.filter((t) => t !== tabId)
      : [...disabledDefaultTabs, tabId];
    void updateSettings((s) => ({
      ...s,
      appearance: { ...s.appearance, inboxTabsDisabledDefaults: next },
    }));
  };

  return (
    <div
      data-testid="onboarding-wizard"
      className={cn(
        "fixed inset-0 z-50 flex flex-col overflow-hidden select-none",
        exitingIris && "animate-iris-exit pointer-events-none"
      )}
      style={{ backgroundColor: "var(--surface-frame)" }}
    >
      {/* Subtle Electric Blue velvet atmosphere matching StartupSplash */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-0"
        style={{
          background:
            "radial-gradient(ellipse 68% 48% at 50% 0%, rgba(62, 98, 255, 0.13) 0%, rgba(62, 98, 255, 0.03) 48%, transparent 78%)",
        }}
      />

      {/* Top Navigation Chrome */}
      <header className="relative z-10 flex h-[60px] shrink-0 items-center justify-between px-7">
        <PoolbLockup layout="horizontal" markSize={18} />

        {/* Stepper pills */}
        {step !== "restore" && (
          <nav aria-label="Setup steps" className="hidden items-center gap-1.5 md:flex">
            {MAIN_FLOW.map((id, idx) => {
              const active = id === step;
              const done = idx < mainIdx;
              return (
                <button
                  key={id}
                  type="button"
                  onClick={() => setStep(id)}
                  className={cn(
                    "inline-flex items-center gap-1.5 rounded-full px-2.5 py-1 text-[11.5px] font-medium transition-colors",
                    active
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                      : done
                        ? "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        : "text-[var(--text-tertiary)] hover:text-[var(--text-secondary)]"
                  )}
                >
                  <span
                    className={cn(
                      "inline-flex h-4 w-4 items-center justify-center rounded-full text-[10px] font-bold",
                      active
                        ? "bg-[#3E62FF] text-white"
                        : done
                          ? "bg-[var(--palette-green)]/20 text-[var(--palette-green)]"
                          : "bg-[var(--fill-pill)] text-[var(--text-tertiary)]"
                    )}
                  >
                    {done ? <Check size={10} strokeWidth={3} /> : idx + 1}
                  </span>
                  <span>{STEP_LABELS[id as Exclude<OnboardingStepId, "restore">]}</span>
                </button>
              );
            })}
          </nav>
        )}

        <button
          type="button"
          onClick={() => void finish(false)}
          className="rounded-full px-3 py-1.5 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          Skip Setup
        </button>
      </header>

      {/* Main Step Viewport */}
      <main className="relative z-10 flex flex-1 items-center justify-center overflow-y-auto px-6 py-4">
        <div
          key={step}
          className="animate-reveal w-full max-w-[720px]"
        >
          {/* STEP 0: WELCOME */}
          {step === "welcome" && (
            <div className="flex flex-col items-center text-center">
              <div className="mb-5 flex flex-col items-center gap-2.5">
                <PoolbMonogram size={76} animated />
                <PoolbWordmark size={22} />
              </div>

              <h1 className="font-editorial text-[36px] leading-tight text-[var(--text-primary)]">
                Welcome to Poolb Mail
              </h1>
              <p className="mt-3 max-w-[490px] text-[14.5px] leading-relaxed text-[var(--text-secondary)]">
                Native email built on a pure Rust core. Direct provider connections, instant
                local SQLite search, and bring-your-own AI — with zero cloud proxy between you
                and your inbox.
              </p>

              <div className="mt-7 grid w-full max-w-[600px] grid-cols-3 gap-3 text-left">
                {[
                  {
                    icon: ShieldCheck,
                    color: "#40CBE0",
                    title: "Local & Private",
                    text: "Credentials stay in Windows Credential Manager",
                  },
                  {
                    icon: Layout,
                    color: "#3E62FF",
                    title: "Your Workflow",
                    text: "4 layouts, split tabs, and 4 shortcut presets",
                  },
                  {
                    icon: Sparkles,
                    color: "#BF5AF2",
                    title: "Optional AI",
                    text: "Free Gemini, local CLI plans, or your own key",
                  },
                ].map((card) => (
                  <div
                    key={card.title}
                    className="rounded-[14px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-4"
                  >
                    <card.icon size={18} style={{ color: card.color }} />
                    <div className="mt-2.5 text-[13.5px] font-semibold text-[var(--text-primary)]">
                      {card.title}
                    </div>
                    <div className="mt-1 text-[12px] leading-snug text-[var(--text-secondary)]">
                      {card.text}
                    </div>
                  </div>
                ))}
              </div>

              <div className="mt-8 flex flex-col items-center gap-3">
                <button
                  type="button"
                  onClick={() => setStep("accounts")}
                  style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                  className="press-scale inline-flex h-[44px] items-center gap-2 rounded-full px-8 text-[14px] font-semibold shadow-sm"
                >
                  <span>Get Started</span>
                  <ArrowRight size={15} />
                </button>
                <button
                  type="button"
                  onClick={() => setStep("restore")}
                  className="inline-flex items-center gap-1.5 text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
                >
                  <Upload size={13} />
                  <span>Already use Poolb or Bloop? Restore backup or link a device</span>
                </button>
              </div>
            </div>
          )}

          {/* OPTIONAL BRANCH: RESTORE / LINK DEVICE */}
          {step === "restore" && (
            <div>
              <div className="text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Bring your existing setup
                </h2>
                <p className="mt-1.5 text-[13.5px] text-[var(--text-secondary)]">
                  Sync securely over your local Wi-Fi or restore an encrypted{" "}
                  <code className="rounded bg-[var(--fill-pill)] px-1.5 py-0.5 text-[12px]">
                    .poolbbackup
                  </code>{" "}
                  /{" "}
                  <code className="rounded bg-[var(--fill-pill)] px-1.5 py-0.5 text-[12px]">
                    .bloopbackup
                  </code>{" "}
                  archive.
                </p>
              </div>

              <div className="mt-6 grid gap-4 md:grid-cols-2">
                {/* Link Device Card */}
                <div className="flex flex-col justify-between rounded-[16px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-5">
                  <div>
                    <div className="inline-flex h-[36px] w-[36px] items-center justify-center rounded-[10px] bg-[#40CBE0]/15 text-[#40CBE0]">
                      <QrCode size={18} />
                    </div>
                    <h3 className="mt-3 text-[15px] font-semibold text-[var(--text-primary)]">
                      Link Another Device
                    </h3>
                    <p className="mt-1 text-[12.5px] leading-relaxed text-[var(--text-secondary)]">
                      Pair directly over LAN using X25519 + ChaCha20-Poly1305 end-to-end
                      encryption. No cloud server involved.
                    </p>
                    {pairingCode && (
                      <div className="mt-4 rounded-[10px] border border-[var(--border-strong)] bg-[var(--surface-list)] p-3 text-center">
                        <div className="text-[11px] uppercase tracking-wider text-[var(--text-secondary)]">
                          6-Digit Verification Code
                        </div>
                        <div className="mt-1 font-mono text-[24px] font-bold tracking-[0.22em] text-[var(--text-primary)]">
                          {pairingCode}
                        </div>
                      </div>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={pairingBusy}
                    onClick={() => void handleStartPairing()}
                    className="press-scale mt-4 inline-flex h-[36px] w-full items-center justify-center gap-2 rounded-full bg-[var(--fill-pill)] text-[12.5px] font-semibold text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]"
                  >
                    {pairingBusy ? <Loader2 size={14} className="animate-spin" /> : <Laptop size={14} />}
                    <span>{pairingCode ? "Generate New Code" : "Generate Pairing Code"}</span>
                  </button>
                </div>

                {/* Restore Backup Card */}
                <div className="flex flex-col justify-between rounded-[16px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-5">
                  <div>
                    <div className="inline-flex h-[36px] w-[36px] items-center justify-center rounded-[10px] bg-[#FF9F0A]/15 text-[#FF9F0A]">
                      <FolderArchive size={18} />
                    </div>
                    <h3 className="mt-3 text-[15px] font-semibold text-[var(--text-primary)]">
                      Restore from Backup File
                    </h3>
                    <p className="mt-1 text-[12.5px] leading-relaxed text-[var(--text-secondary)]">
                      Imports accounts, settings, signatures, templates, and rules from a backup
                      file.
                    </p>
                    <div className="mt-3.5 space-y-2">
                      <input
                        type="text"
                        value={backupPath}
                        onChange={(e) => setBackupPath(e.target.value)}
                        placeholder="C:\Users\you\Backups\mail.poolbbackup"
                        className="h-[34px] w-full rounded-[8px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                      />
                      <input
                        type="password"
                        value={backupPassword}
                        onChange={(e) => setBackupPassword(e.target.value)}
                        placeholder="Backup password or recovery key"
                        className="h-[34px] w-full rounded-[8px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                      />
                    </div>
                    {restoreStatus && (
                      <div
                        className={cn(
                          "mt-2.5 flex items-start gap-1.5 rounded-[8px] px-2.5 py-2 text-[11.5px]",
                          restoreStatus.kind === "ok"
                            ? "bg-[var(--palette-green)]/12 text-[var(--palette-green)]"
                            : "bg-[var(--palette-red)]/12 text-[var(--text-error)]"
                        )}
                      >
                        {restoreStatus.kind === "ok" ? (
                          <CheckCircle2 size={14} className="mt-0.5 shrink-0" />
                        ) : (
                          <AlertCircle size={14} className="mt-0.5 shrink-0" />
                        )}
                        <span>{restoreStatus.text}</span>
                      </div>
                    )}
                  </div>
                  <button
                    type="button"
                    disabled={restoreBusy}
                    onClick={() => void handleRestoreBackup()}
                    style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                    className="press-scale mt-4 inline-flex h-[36px] w-full items-center justify-center gap-2 rounded-full text-[12.5px] font-semibold"
                  >
                    {restoreBusy && <Loader2 size={14} className="animate-spin" />}
                    <span>Restore Backup</span>
                  </button>
                </div>
              </div>
            </div>
          )}

          {/* STEP 1: CONNECT ACCOUNTS */}
          {step === "accounts" && (
            <div>
              <div className="text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Connect your email
                </h2>
                <p className="mt-1.5 text-[13.5px] text-[var(--text-secondary)]">
                  Pick a provider to sign in directly. You can add as many accounts as you like.
                </p>
              </div>

              {/* Connected Accounts Strip */}
              {accounts.length > 0 && (
                <div className="mt-5 flex flex-wrap items-center justify-center gap-2">
                  {accounts.map((acc) => (
                    <div
                      key={acc.id}
                      className="inline-flex items-center gap-2 rounded-full border border-[var(--palette-green)]/30 bg-[var(--palette-green)]/10 px-3 py-1.5 text-[12px]"
                    >
                      <ProviderBadge provider={acc.provider} size={15} />
                      <span className="font-medium text-[var(--text-primary)]">{acc.email}</span>
                      <CheckCircle2 size={14} className="text-[var(--palette-green)]" />
                    </div>
                  ))}
                </div>
              )}

              {/* 4x2 Provider Picker Grid */}
              <div className="mt-5 grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                {PROVIDERS.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => openAddAccount({ provider: p.id })}
                    className="press-scale group flex flex-col items-center justify-center rounded-[14px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] px-3 py-4 text-center transition-all hover:border-[var(--border-strong)] hover:bg-[var(--fill-hover)]"
                  >
                    <ProviderBadge provider={p.id} size={36} />
                    <span className="mt-2.5 text-[13px] font-semibold text-[var(--text-primary)]">
                      {p.name}
                    </span>
                    <span className="mt-0.5 text-[10.5px] text-[var(--text-secondary)]">
                      {p.tag}
                    </span>
                  </button>
                ))}
              </div>

              <p className="mt-4 text-center text-[11.5px] text-[var(--text-tertiary)]">
                Passwords and OAuth tokens are encrypted locally in Windows Credential Manager —
                Poolb never proxies your mail through external servers.
              </p>
            </div>
          )}

          {/* STEP 2: LAYOUT & THEME */}
          {step === "layout" && (
            <div>
              <div className="flex flex-col items-center text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Choose your layout & theme
                </h2>
                <p className="mt-1 text-[13.5px] text-[var(--text-secondary)]">
                  Changes preview live and can be switched anytime in Settings.
                </p>

                {/* Live Theme & Density Controls */}
                <div className="mt-4 flex flex-wrap items-center justify-center gap-3">
                  <div className="inline-flex items-center rounded-full border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-1">
                    {(
                      [
                        { id: "dark", label: "Dark", icon: Moon },
                        { id: "light", label: "Light", icon: Sun },
                        { id: "auto", label: "Auto", icon: Monitor },
                      ] as Array<{ id: ColorTheme; label: string; icon: typeof Moon }>
                    ).map((t) => {
                      const active = settings.appearance.theme === t.id;
                      return (
                        <button
                          key={t.id}
                          type="button"
                          onClick={() =>
                            void updateSettings((s) => ({
                              ...s,
                              appearance: { ...s.appearance, theme: t.id },
                            }))
                          }
                          className={cn(
                            "inline-flex items-center gap-1.5 rounded-full px-3 py-1 text-[12px] font-medium transition-colors",
                            active
                              ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                          )}
                        >
                          <t.icon size={12.5} />
                          <span>{t.label}</span>
                        </button>
                      );
                    })}
                  </div>

                  <div className="inline-flex items-center rounded-full border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-1">
                    {(["compact", "standard", "roomy"] as ListDensity[]).map((d) => {
                      const active = settings.appearance.density === d;
                      return (
                        <button
                          key={d}
                          type="button"
                          onClick={() =>
                            void updateSettings((s) => ({
                              ...s,
                              appearance: { ...s.appearance, density: d },
                            }))
                          }
                          className={cn(
                            "rounded-full px-3 py-1 text-[12px] font-medium capitalize transition-colors",
                            active
                              ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                              : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                          )}
                        >
                          {d}
                        </button>
                      );
                    })}
                  </div>
                </div>
              </div>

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
                        "press-scale rounded-[14px] border p-3.5 text-left transition-all",
                        active
                          ? "border-[var(--accent)] bg-[var(--accent)]/10"
                          : "border-[var(--border-separator)] bg-[var(--surface-sidebar)] hover:bg-[var(--fill-hover)]"
                      )}
                    >
                      <LayoutWireframe id={l.id} active={active} />
                      <div className="flex items-center justify-between">
                        <span className="text-[14px] font-semibold text-[var(--text-primary)]">
                          {l.title}
                        </span>
                        {active && <Check size={15} className="text-[var(--accent)]" />}
                      </div>
                      <p className="mt-0.5 text-[12px] text-[var(--text-secondary)]">{l.desc}</p>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* STEP 3: INBOX TABS */}
          {step === "tabs" && (
            <div>
              <div className="text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Organize your inbox
                </h2>
                <p className="mt-1.5 text-[13.5px] text-[var(--text-secondary)]">
                  Keep human conversations front and center, or view everything in one timeline.
                </p>
              </div>

              <div className="mt-6 grid gap-3.5 sm:grid-cols-2">
                <button
                  type="button"
                  onClick={() =>
                    void updateSettings((s) => ({
                      ...s,
                      appearance: { ...s.appearance, inboxTabsEnabled: true },
                    }))
                  }
                  className={cn(
                    "press-scale rounded-[16px] border p-5 text-left transition-all",
                    settings.appearance.inboxTabsEnabled
                      ? "border-[var(--accent)] bg-[var(--accent)]/10"
                      : "border-[var(--border-separator)] bg-[var(--surface-sidebar)] hover:bg-[var(--fill-hover)]"
                  )}
                >
                  <div className="flex items-center justify-between">
                    <span className="text-[15px] font-semibold text-[var(--text-primary)]">
                      Split into Tabs
                    </span>
                    {settings.appearance.inboxTabsEnabled && (
                      <Check size={16} className="text-[var(--accent)]" />
                    )}
                  </div>
                  <p className="mt-1 text-[12.5px] text-[var(--text-secondary)]">
                    Automatically separates Primary people from Updates, Promotions, and Social.
                  </p>
                  <div className="mt-4 flex flex-wrap gap-1.5">
                    <span className="rounded-full bg-[#0A84FF] px-3 py-1 text-[11.5px] font-semibold text-white">
                      Primary
                    </span>
                    <span className="rounded-full bg-[#BF5AF2]/20 px-2.5 py-1 text-[11.5px] font-medium text-[#BF5AF2]">
                      Updates
                    </span>
                    <span className="rounded-full bg-[#FF375F]/20 px-2.5 py-1 text-[11.5px] font-medium text-[#FF375F]">
                      Promotions
                    </span>
                    <span className="rounded-full bg-[#30D158]/20 px-2.5 py-1 text-[11.5px] font-medium text-[#30D158]">
                      Social
                    </span>
                  </div>
                </button>

                <button
                  type="button"
                  onClick={() =>
                    void updateSettings((s) => ({
                      ...s,
                      appearance: { ...s.appearance, inboxTabsEnabled: false },
                    }))
                  }
                  className={cn(
                    "press-scale rounded-[16px] border p-5 text-left transition-all",
                    !settings.appearance.inboxTabsEnabled
                      ? "border-[var(--accent)] bg-[var(--accent)]/10"
                      : "border-[var(--border-separator)] bg-[var(--surface-sidebar)] hover:bg-[var(--fill-hover)]"
                  )}
                >
                  <div className="flex items-center justify-between">
                    <span className="text-[15px] font-semibold text-[var(--text-primary)]">
                      One Unified Inbox
                    </span>
                    {!settings.appearance.inboxTabsEnabled && (
                      <Check size={16} className="text-[var(--accent)]" />
                    )}
                  </div>
                  <p className="mt-1 text-[12.5px] text-[var(--text-secondary)]">
                    Every incoming message in one chronological feed without category filtering.
                  </p>
                  <div className="mt-4 space-y-1.5">
                    <div className="h-3 w-full rounded-full bg-[var(--fill-pill)]" />
                    <div className="h-3 w-4/5 rounded-full bg-[var(--fill-pill)]" />
                  </div>
                </button>
              </div>

              {settings.appearance.inboxTabsEnabled && (
                <div className="mt-4 rounded-[14px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-4">
                  <div className="flex items-center justify-between text-[12px] font-semibold text-[var(--text-secondary)]">
                    <span className="inline-flex items-center gap-1.5">
                      <SlidersHorizontal size={13} /> Active category tabs
                    </span>
                    <label className="inline-flex cursor-pointer items-center gap-2 font-normal">
                      <input
                        type="checkbox"
                        checked={settings.appearance.inboxTabsShowAllTab}
                        onChange={(e) =>
                          void updateSettings((s) => ({
                            ...s,
                            appearance: {
                              ...s.appearance,
                              inboxTabsShowAllTab: e.target.checked,
                            },
                          }))
                        }
                        className="accent-[#3E62FF]"
                      />
                      <span>Show "All" tab first</span>
                    </label>
                  </div>
                  <div className="mt-3 flex flex-wrap gap-2">
                    <span className="inline-flex items-center gap-1.5 rounded-full bg-[#0A84FF]/15 px-3 py-1 text-[12px] font-semibold text-[#0A84FF]">
                      <Check size={12} /> Primary (always on)
                    </span>
                    {(
                      [
                        { id: "updates", label: "Updates", color: "#BF5AF2" },
                        { id: "promotions", label: "Promotions", color: "#FF375F" },
                        { id: "social", label: "Social", color: "#30D158" },
                      ] as const
                    ).map((tab) => {
                      const enabled = !disabledDefaultTabs.includes(tab.id);
                      return (
                        <button
                          key={tab.id}
                          type="button"
                          onClick={() => toggleDefaultTab(tab.id)}
                          className={cn(
                            "inline-flex items-center gap-1.5 rounded-full border px-3 py-1 text-[12px] font-medium transition-colors",
                            enabled
                              ? "border-transparent text-white"
                              : "border-[var(--border-separator)] bg-transparent text-[var(--text-tertiary)]"
                          )}
                          style={enabled ? { backgroundColor: `${tab.color}28`, color: tab.color } : undefined}
                        >
                          {enabled && <Check size={12} />}
                          <span>{tab.label}</span>
                        </button>
                      );
                    })}
                  </div>
                </div>
              )}
            </div>
          )}

          {/* STEP 4: KEYBOARD SHORTCUTS */}
          {step === "shortcuts" && (
            <div>
              <div className="text-center">
                <div className="mx-auto mb-2 inline-flex h-[36px] w-[36px] items-center justify-center rounded-[10px] bg-[var(--fill-pill)] text-[var(--text-primary)]">
                  <Keyboard size={18} />
                </div>
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Keyboard shortcuts
                </h2>
                <p className="mt-1 text-[13.5px] text-[var(--text-secondary)]">
                  Pick the muscle memory you already know. Every binding is customizable later.
                </p>
              </div>

              <div className="mt-5 space-y-2.5">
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
                        "press-scale flex w-full flex-col gap-2.5 rounded-[14px] border px-4 py-3.5 text-left transition-all sm:flex-row sm:items-center sm:justify-between",
                        active
                          ? "border-[var(--accent)] bg-[var(--accent)]/10"
                          : "border-[var(--border-separator)] bg-[var(--surface-sidebar)] hover:bg-[var(--fill-hover)]"
                      )}
                    >
                      <div>
                        <div className="flex items-center gap-2">
                          <span className="text-[14px] font-semibold text-[var(--text-primary)]">
                            {sc.label}
                          </span>
                          {active && <Check size={15} className="text-[var(--accent)]" />}
                        </div>
                        <div className="text-[12px] text-[var(--text-secondary)]">{sc.desc}</div>
                      </div>
                      <div className="flex flex-wrap items-center gap-2">
                        {sc.keys.map((k) => (
                          <div
                            key={k.action}
                            className="inline-flex items-center gap-1 text-[11px] text-[var(--text-secondary)]"
                          >
                            <span>{k.action}</span>
                            <span className="inline-flex items-center gap-0.5">
                              {k.combo.map((keycap) => (
                                <kbd
                                  key={keycap}
                                  className="rounded-[5px] border border-[var(--border-strong)] bg-[var(--surface-list)] px-1.5 py-0.5 font-mono text-[10.5px] font-semibold text-[var(--text-primary)]"
                                >
                                  {keycap}
                                </kbd>
                              ))}
                            </span>
                          </div>
                        ))}
                      </div>
                    </button>
                  );
                })}
              </div>
            </div>
          )}

          {/* STEP 5: AI SETUP */}
          {step === "ai" && (
            <div>
              <div className="text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Set up AI (optional)
                </h2>
                <p className="mt-1 text-[13.5px] text-[var(--text-secondary)]">
                  Summarize threads, draft replies in your writing style, or ask questions across
                  your inbox.
                </p>
              </div>

              {configuredAi && (
                <div className="mx-auto mt-4 flex max-w-[540px] items-center justify-center gap-2 rounded-full border border-[var(--palette-green)]/30 bg-[var(--palette-green)]/10 px-4 py-1.5 text-[12px] text-[var(--palette-green)]">
                  <CheckCircle2 size={14} />
                  <span>
                    Active provider ready: <strong>{configuredAi.displayName}</strong>
                  </span>
                </div>
              )}

              {/* 3-Tab Mode Selector */}
              <div className="mx-auto mt-5 grid max-w-[560px] grid-cols-3 gap-1 rounded-[12px] bg-[var(--surface-sidebar)] p-1 border border-[var(--border-separator)]">
                {[
                  { id: "gemini" as const, label: "Free Gemini", icon: Sparkles },
                  { id: "cli" as const, label: "Local CLI Plans", icon: Terminal },
                  { id: "apikey" as const, label: "Own API Key", icon: KeyRound },
                ].map((t) => (
                  <button
                    key={t.id}
                    type="button"
                    onClick={() => {
                      setAiTab(t.id);
                      setAiMsg(null);
                    }}
                    className={cn(
                      "inline-flex h-[34px] items-center justify-center gap-1.5 rounded-[9px] text-[12px] font-semibold transition-colors",
                      aiTab === t.id
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    <t.icon size={13} />
                    <span>{t.label}</span>
                  </button>
                ))}
              </div>

              <div className="mx-auto mt-4 max-w-[560px] rounded-[16px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-5">
                {aiTab === "gemini" && (
                  <div className="space-y-3.5">
                    <p className="text-[12.5px] leading-relaxed text-[var(--text-secondary)]">
                      Google gives a free Gemini API key — no credit card required. It stays
                      encrypted in Windows Credential Manager on your PC.
                    </p>
                    <a
                      href="https://aistudio.google.com/apikey"
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex items-center gap-1.5 rounded-full bg-[#3E62FF]/15 px-3.5 py-1.5 text-[12px] font-semibold text-[#6FA8FF] hover:bg-[#3E62FF]/25 transition-colors"
                    >
                      <span>1. Open Google AI Studio to get a free key</span>
                      <ExternalLink size={12} />
                    </a>
                    <div>
                      <label className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                        2. Paste your Gemini API key
                      </label>
                      <div className="flex gap-2">
                        <div className="relative flex-1">
                          <input
                            type={showKey ? "text" : "password"}
                            value={apiKeyInput}
                            onChange={(e) => setApiKeyInput(e.target.value)}
                            placeholder="AIza…"
                            className="h-[38px] w-full rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] pl-3 pr-9 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                          />
                          <button
                            type="button"
                            onClick={() => setShowKey((v) => !v)}
                            aria-label="Toggle key visibility"
                            className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
                          >
                            {showKey ? <EyeOff size={14} /> : <Eye size={14} />}
                          </button>
                        </div>
                        <button
                          type="button"
                          disabled={aiBusy}
                          onClick={() => void handleSaveAiKey("gemini")}
                          style={{
                            backgroundColor: "var(--compose-bg)",
                            color: "var(--compose-ink)",
                          }}
                          className="press-scale inline-flex h-[38px] items-center gap-1.5 rounded-[10px] px-4 text-[12.5px] font-semibold"
                        >
                          {aiBusy && <Loader2 size={13} className="animate-spin" />}
                          <span>Connect</span>
                        </button>
                      </div>
                    </div>
                  </div>
                )}

                {aiTab === "cli" && (
                  <div className="space-y-2">
                    <p className="mb-2 text-[12px] text-[var(--text-secondary)]">
                      Use an AI CLI plan already signed in on this PC — zero extra API billing.
                    </p>
                    {cliProviders.length === 0 ? (
                      <div className="rounded-[10px] bg-[var(--surface-list)] p-3 text-[12px] text-[var(--text-secondary)]">
                        No local CLI agents detected yet. You can connect Claude Code, Codex, or
                        Antigravity anytime in Settings → AI Providers.
                      </div>
                    ) : (
                      cliProviders.map((p) => {
                        const isActive =
                          settings.ai.enabled && settings.ai.activeProvider === p.provider;
                        const installed = p.status === "ready";
                        return (
                          <div
                            key={p.provider}
                            className="flex items-center justify-between rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-list)] px-3.5 py-2.5"
                          >
                            <div>
                              <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                                {p.displayName}
                              </div>
                              <div className="text-[11px] text-[var(--text-secondary)]">
                                {installed ? "Detected on this PC" : "Not installed on PATH"}
                              </div>
                            </div>
                            <button
                              type="button"
                              onClick={() => void handleSelectCliProvider(p.provider, p.displayName)}
                              className={cn(
                                "rounded-full px-3.5 py-1 text-[11.5px] font-semibold transition-colors",
                                isActive
                                  ? "bg-[var(--palette-green)]/15 text-[var(--palette-green)]"
                                  : "bg-[var(--fill-pill)] text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]"
                              )}
                            >
                              {isActive ? "Active" : "Use"}
                            </button>
                          </div>
                        );
                      })
                    )}
                  </div>
                )}

                {aiTab === "apikey" && (
                  <div className="space-y-3">
                    <div className="grid grid-cols-4 gap-1.5">
                      {(
                        [
                          { id: "open_ai", label: "OpenAI" },
                          { id: "anthropic", label: "Claude" },
                          { id: "gemini", label: "Gemini" },
                          { id: "grok", label: "Grok" },
                        ] as Array<{ id: AiProviderKind; label: string }>
                      ).map((prov) => (
                        <button
                          key={prov.id}
                          type="button"
                          onClick={() => setSelectedApiProvider(prov.id)}
                          className={cn(
                            "h-[34px] rounded-[9px] border text-[12px] font-semibold transition-colors",
                            selectedApiProvider === prov.id
                              ? "border-[var(--accent)] bg-[var(--accent)]/15 text-[var(--text-primary)]"
                              : "border-[var(--border-separator)] bg-[var(--surface-list)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                          )}
                        >
                          {prov.label}
                        </button>
                      ))}
                    </div>
                    <div className="flex gap-2">
                      <input
                        type={showKey ? "text" : "password"}
                        value={apiKeyInput}
                        onChange={(e) => setApiKeyInput(e.target.value)}
                        placeholder="Paste API key (sk-…, AIza…, xai-…)"
                        className="h-[38px] flex-1 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                      />
                      <button
                        type="button"
                        disabled={aiBusy}
                        onClick={() => void handleSaveAiKey(selectedApiProvider)}
                        style={{
                          backgroundColor: "var(--compose-bg)",
                          color: "var(--compose-ink)",
                        }}
                        className="press-scale inline-flex h-[38px] items-center gap-1.5 rounded-[10px] px-4 text-[12.5px] font-semibold"
                      >
                        {aiBusy && <Loader2 size={13} className="animate-spin" />}
                        <span>Connect</span>
                      </button>
                    </div>
                    <p className="text-[11px] text-[var(--text-tertiary)]">
                      Want Ollama, LM Studio, OpenRouter, or Groq? Configure custom OpenAI-compatible
                      endpoints anytime in Settings → AI Providers.
                    </p>
                  </div>
                )}

                {aiMsg && (
                  <div
                    className={cn(
                      "mt-3 flex items-start gap-2 rounded-[9px] px-3 py-2 text-[12px]",
                      aiMsg.kind === "ok"
                        ? "bg-[var(--palette-green)]/12 text-[var(--palette-green)]"
                        : "bg-[var(--palette-red)]/12 text-[var(--text-error)]"
                    )}
                  >
                    {aiMsg.kind === "ok" ? (
                      <CheckCircle2 size={14} className="mt-0.5 shrink-0" />
                    ) : (
                      <AlertCircle size={14} className="mt-0.5 shrink-0" />
                    )}
                    <span>{aiMsg.text}</span>
                  </div>
                )}
              </div>

              <div className="mt-3 text-center">
                <button
                  type="button"
                  onClick={() => {
                    void updateSettings((s) => ({
                      ...s,
                      ai: { ...s.ai, enabled: false },
                    }));
                    goNext();
                  }}
                  className="text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
                >
                  Keep AI turned off for now →
                </button>
              </div>
            </div>
          )}

          {/* STEP 6: FEATURES & NOTIFICATIONS */}
          {step === "features" && (
            <div>
              <div className="text-center">
                <h2 className="font-display text-[26px] font-bold text-[var(--text-primary)]">
                  Ready for liftoff
                </h2>
                <p className="mt-1 text-[13.5px] text-[var(--text-secondary)]">
                  Hover the notification stack to preview quiet alerts, and confirm your privacy
                  defaults.
                </p>
              </div>

              <div className="mt-5 grid items-center gap-5 md:grid-cols-2">
                {/* Interactive Spring Notification Stack */}
                <div className="flex flex-col items-center">
                  <NotificationStackPreview />
                  <span className="mt-2 text-[11px] text-[var(--text-tertiary)]">
                    Hover or click stack to fan out
                  </span>
                </div>

                {/* Essential Toggles */}
                <div className="space-y-2.5">
                  <div className="flex items-center justify-between gap-3 rounded-[13px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] px-4 py-3">
                    <div className="flex items-center gap-2.5">
                      <Bell size={16} className="text-[#FF453A]" />
                      <div>
                        <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                          New mail alerts
                        </div>
                        <div className="text-[11.5px] text-[var(--text-secondary)]">
                          Interactive quick-action notifications
                        </div>
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <button
                        type="button"
                        onClick={() => void transport.sendTestNotification()}
                        className="rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      >
                        Test
                      </button>
                      <input
                        type="checkbox"
                        checked={settings.notifications.enabled}
                        onChange={(e) =>
                          void updateSettings((s) => ({
                            ...s,
                            notifications: { ...s.notifications, enabled: e.target.checked },
                          }))
                        }
                        className="h-4 w-4 accent-[#3E62FF]"
                      />
                    </div>
                  </div>

                  <div className="flex items-center justify-between gap-3 rounded-[13px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] px-4 py-3">
                    <div className="flex items-center gap-2.5">
                      <ShieldCheck size={16} className="text-[#40CBE0]" />
                      <div>
                        <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                          Tracker Shield
                        </div>
                        <div className="text-[11.5px] text-[var(--text-secondary)]">
                          Block tracking pixels & strip URL trackers
                        </div>
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={settings.security.blockTrackingPixels}
                      onChange={(e) =>
                        void updateSettings((s) => ({
                          ...s,
                          security: {
                            ...s.security,
                            blockTrackingPixels: e.target.checked,
                            stripUrlTrackingParams: e.target.checked,
                          },
                        }))
                      }
                      className="h-4 w-4 accent-[#3E62FF]"
                    />
                  </div>

                  <div className="flex items-center justify-between gap-3 rounded-[13px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] px-4 py-3">
                    <div className="flex items-center gap-2.5">
                      <Power size={16} className="text-[#30D158]" />
                      <div>
                        <div className="text-[13px] font-semibold text-[var(--text-primary)]">
                          Launch at login
                        </div>
                        <div className="text-[11.5px] text-[var(--text-secondary)]">
                          Start Poolb automatically with Windows
                        </div>
                      </div>
                    </div>
                    <input
                      type="checkbox"
                      checked={launchAtLogin}
                      onChange={() => void handleToggleLaunchAtLogin()}
                      className="h-4 w-4 accent-[#3E62FF]"
                    />
                  </div>

                  <div className="flex items-center gap-2 rounded-[11px] bg-[var(--surface-list)] px-3.5 py-2.5 text-[11.5px] text-[var(--text-secondary)]">
                    <Mail size={14} className="shrink-0 text-[#3E62FF]" />
                    <span>
                      {accounts.length > 0
                        ? `${accounts.length} account${accounts.length === 1 ? "" : "s"} connected · ${settings.appearance.layout} layout`
                        : `You can add your first email account anytime from the left sidebar (+).`}
                    </span>
                  </div>
                </div>
              </div>
            </div>
          )}
        </div>
      </main>

      {/* Bottom Footer Controls */}
      {step !== "welcome" && (
        <footer className="relative z-10 flex h-[72px] shrink-0 items-center justify-between border-t border-[var(--border-separator)] px-7">
          <button
            type="button"
            onClick={goBack}
            className="inline-flex h-[38px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[13px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            <ArrowLeft size={14} />
            <span>Back</span>
          </button>

          {/* Compact progress dots for narrow windows */}
          {step !== "restore" && (
            <div className="flex items-center gap-1.5 md:hidden">
              {MAIN_FLOW.map((id) => (
                <span
                  key={id}
                  className={cn(
                    "h-1.5 rounded-full transition-all",
                    step === id ? "w-5 bg-[#3E62FF]" : "w-1.5 bg-[var(--fill-pill-hover)]"
                  )}
                />
              ))}
            </div>
          )}

          <div className="flex items-center gap-2.5">
            {step === "accounts" && accounts.length === 0 && (
              <button
                type="button"
                onClick={goNext}
                className="rounded-full px-4 py-2 text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                Skip for now
              </button>
            )}

            {step === "features" ? (
              <button
                type="button"
                onClick={() => void finish(true)}
                style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                className="press-scale inline-flex h-[40px] items-center gap-2 rounded-full px-6 text-[13.5px] font-semibold shadow-sm"
              >
                <span>Open Inbox</span>
                <ArrowRight size={15} />
              </button>
            ) : (
              <button
                type="button"
                onClick={goNext}
                style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                className="press-scale inline-flex h-[40px] items-center gap-2 rounded-full px-6 text-[13.5px] font-semibold"
              >
                <span>{step === "restore" ? "Continue to Accounts" : "Continue"}</span>
                <ArrowRight size={15} />
              </button>
            )}
          </div>
        </footer>
      )}
    </div>
  );
};
