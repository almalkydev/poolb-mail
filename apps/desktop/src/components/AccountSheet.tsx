import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  Eye,
  EyeOff,
  ExternalLink,
  Info,
  Loader2,
  Lock,
  Mail,
  X,
} from "lucide-react";
import type { MailProvider, ProviderPreset } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { transport } from "../lib/transport";
import { ProviderBadge } from "./BrandMark";

const PROVIDER_ORDER: MailProvider[] = [
  "gmail",
  "outlook",
  "i_cloud",
  "yahoo",
  "aol",
  "fastmail",
  "zoho",
  "other",
];

export const AccountSheet: React.FC = () => {
  const open = useAppStore((s) => s.modals.addAccountOpen);
  const closeAddAccount = useAppStore((s) => s.closeAddAccount);
  const refreshAccounts = useAppStore((s) => s.refreshAccounts);
  const pushToast = useAppStore((s) => s.pushToast);

  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [selected, setSelected] = useState<MailProvider | null>(null);
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [imapHost, setImapHost] = useState("");
  const [imapPort, setImapPort] = useState(993);
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState(465);
  const [showServerFields, setShowServerFields] = useState(false);
  const [busy, setBusy] = useState(false);
  const [statusMsg, setStatusMsg] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const [shake, setShake] = useState(false);

  useEffect(() => {
    if (!open) return;
    setSelected(null);
    setEmail("");
    setDisplayName("");
    setPassword("");
    setStatusMsg(null);
    transport.listProviderPresets().then(setPresets).catch(() => {});
  }, [open]);

  if (!open) return null;

  const activePreset = presets.find((p) => p.provider === selected) ?? null;
  const isOAuthPreferred = selected === "gmail" || selected === "outlook";

  const handleSelectProvider = (provider: MailProvider) => {
    setSelected(provider);
    setStatusMsg(null);
    const p = presets.find((x) => x.provider === provider);
    if (p) {
      setImapHost(p.imapHost);
      setImapPort(p.imapPort);
      setSmtpHost(p.smtpHost);
      setSmtpPort(p.smtpPort);
      setShowServerFields(provider === "other");
    }
  };

  const triggerError = (text: string) => {
    setStatusMsg({ kind: "err", text });
    setShake(true);
    window.setTimeout(() => setShake(false), 400);
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!selected) return;
    if (!email.trim().includes("@")) {
      triggerError("Please enter a valid email address.");
      return;
    }
    if (!isOAuthPreferred && !password.trim()) {
      triggerError("Please enter your app password.");
      return;
    }

    setBusy(true);
    setStatusMsg(null);
    try {
      const req = {
        provider: selected,
        authMode: isOAuthPreferred ? ("o_auth2_pkce" as const) : ("app_password" as const),
        email: email.trim(),
        displayName: displayName.trim() || null,
        accountName: activePreset?.displayName ?? null,
        username: email.trim(),
        password: password.replace(/[\r\n]/g, "") || null,
        imapHost: imapHost.trim() || null,
        imapPort,
        imapTls: activePreset?.imapTls ?? ("implicit_tls" as const),
        smtpHost: smtpHost.trim() || null,
        smtpPort,
        smtpTls: activePreset?.smtpTls ?? ("start_tls" as const),
        oauthClientIdOverride: null,
        oauthTenantIdOverride: null,
      };
      const test = await transport.testAccountConnection(req);
      if (!test.imapOk || !test.smtpOk) {
        triggerError(test.error ?? "Could not verify IMAP/SMTP connection.");
        return;
      }
      await transport.addAccount(req);
      await refreshAccounts();
      pushToast({
        label: `Added ${email.trim()}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
      closeAddAccount();
    } catch (err) {
      triggerError(err instanceof Error ? err.message : "Failed to add account.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--scrim-modal)" }}
      onClick={closeAddAccount}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Add Account"
        onClick={(e) => e.stopPropagation()}
        style={{
          backgroundColor: "var(--surface-sheet)",
          boxShadow: "var(--shadow-modal)",
        }}
        className={cn(
          "animate-modal-in relative w-full max-w-[460px] rounded-[16px] p-6",
          shake && "animate-shake"
        )}
      >
        {/* Top-Right Close Button (exact Screenshot 2) */}
        <button
          type="button"
          onClick={closeAddAccount}
          aria-label="Close"
          className="absolute right-4 top-4 inline-flex h-[28px] w-[28px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          <X size={14} />
        </button>

        {!selected ? (
          /* Step 1: 3-Column 8-Provider Grid (exact Screenshot 2) */
          <div>
            <h2 className="font-display text-[20px] font-bold text-[var(--text-primary)]">
              Add Account
            </h2>
            <p className="mt-0.5 text-[13px] text-[var(--text-secondary)]">
              Which account is it?
            </p>

            <div className="mt-5 grid grid-cols-3 gap-2.5">
              {PROVIDER_ORDER.map((prov) => {
                const preset = presets.find((p) => p.provider === prov);
                const label =
                  preset?.displayName ??
                  (prov === "i_cloud"
                    ? "iCloud"
                    : prov === "aol"
                      ? "AOL"
                      : prov.charAt(0).toUpperCase() + prov.slice(1));
                return (
                  <button
                    key={prov}
                    type="button"
                    onClick={() => handleSelectProvider(prov)}
                    className="group flex flex-col items-center justify-center gap-2 rounded-[12px] border border-[var(--border-separator)] bg-[var(--fill-hover)] py-4 px-2 transition-all hover:border-[var(--border-strong)] hover:bg-[var(--fill-selected)]/70 active:scale-[0.98]"
                  >
                    <ProviderBadge provider={prov} size={40} />
                    <span className="text-[13px] font-medium text-[var(--text-primary)]">
                      {label}
                    </span>
                  </button>
                );
              })}
            </div>

            <p className="mt-5 text-[11.5px] leading-relaxed text-[var(--text-secondary)]">
              Outlook and Gmail sign in on Microsoft&apos;s and Google&apos;s own pages via OAuth2 PKCE.
              The others sign in with an app password made in your account&apos;s security settings,
              not the password you sign in with; the next page shows where to make one. Passwords
              and sign-ins stay encrypted in Windows Credential Manager on this PC.
            </p>
          </div>
        ) : (
          /* Step 2: Provider Setup Form */
          <form onSubmit={handleSubmit} className="space-y-4">
            <button
              type="button"
              onClick={() => {
                setSelected(null);
                setStatusMsg(null);
              }}
              className="inline-flex items-center gap-1 text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <ChevronLeft size={14} /> Providers
            </button>

            <div className="flex items-center gap-3">
              <ProviderBadge provider={selected} size={44} />
              <div>
                <h2 className="font-display text-[19px] font-bold text-[var(--text-primary)]">
                  Add your {activePreset?.displayName ?? selected} account
                </h2>
                <p className="text-[12px] text-[var(--text-secondary)]">
                  Direct encrypted connection · zero third-party cloud proxy
                </p>
              </div>
            </div>

            {activePreset?.appPasswordHelpUrl && !isOAuthPreferred && (
              <div className="flex items-start gap-2.5 rounded-[10px] bg-[var(--palette-blue)]/10 p-3 text-[12px] text-[var(--text-secondary)]">
                <Info size={15} className="mt-0.5 shrink-0 text-[var(--palette-blue)]" />
                <div>
                  Create an app-specific password in your {activePreset.displayName} security
                  settings.{" "}
                  <a
                    href={activePreset.appPasswordHelpUrl}
                    target="_blank"
                    rel="noreferrer"
                    className="inline-flex items-center gap-0.5 font-semibold text-[var(--palette-blue)] hover:underline"
                  >
                    Open security page <ExternalLink size={11} />
                  </a>
                </div>
              </div>
            )}

            <div className="space-y-2.5">
              <label className="block">
                <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                  Email address
                </span>
                <div className="flex h-[38px] items-center gap-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 focus-within:border-[var(--accent)]">
                  <Mail size={14} className="text-[var(--text-tertiary)] shrink-0" />
                  <input
                    type="email"
                    required
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    placeholder={`you@${selected === "gmail" ? "gmail.com" : selected === "outlook" ? "outlook.com" : "example.com"}`}
                    className="w-full bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                  />
                </div>
              </label>

              <label className="block">
                <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                  Your Name (optional)
                </span>
                <input
                  type="text"
                  value={displayName}
                  onChange={(e) => setDisplayName(e.target.value)}
                  placeholder="Jordan Chen"
                  className="h-[38px] w-full rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                />
              </label>

              {!isOAuthPreferred && (
                <label className="block">
                  <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                    App Password
                  </span>
                  <div className="flex h-[38px] items-center gap-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 focus-within:border-[var(--accent)]">
                    <Lock size={14} className="text-[var(--text-tertiary)] shrink-0" />
                    <input
                      type={showPassword ? "text" : "password"}
                      value={password}
                      onChange={(e) => setPassword(e.target.value.replace(/[\r\n]/g, ""))}
                      placeholder="xxxx-xxxx-xxxx-xxxx"
                      className="w-full bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                    />
                    <button
                      type="button"
                      onClick={() => setShowPassword((v) => !v)}
                      className="text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    >
                      {showPassword ? <EyeOff size={14} /> : <Eye size={14} />}
                    </button>
                  </div>
                </label>
              )}

              {/* Collapsible Server Settings */}
              <button
                type="button"
                onClick={() => setShowServerFields((v) => !v)}
                className="flex items-center gap-1 text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                <ChevronDown
                  size={13}
                  className={cn("transition-transform", showServerFields && "rotate-180")}
                />
                <span>IMAP &amp; SMTP server settings</span>
              </button>

              {showServerFields && (
                <div className="grid grid-cols-3 gap-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-settings-card)] p-3 text-[12px]">
                  <input
                    type="text"
                    value={imapHost}
                    onChange={(e) => setImapHost(e.target.value)}
                    placeholder="imap.example.com"
                    className="col-span-2 h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 focus:outline-none"
                  />
                  <input
                    type="number"
                    value={imapPort}
                    onChange={(e) => setImapPort(Number(e.target.value))}
                    className="h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 focus:outline-none"
                  />
                  <input
                    type="text"
                    value={smtpHost}
                    onChange={(e) => setSmtpHost(e.target.value)}
                    placeholder="smtp.example.com"
                    className="col-span-2 h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 focus:outline-none"
                  />
                  <input
                    type="number"
                    value={smtpPort}
                    onChange={(e) => setSmtpPort(Number(e.target.value))}
                    className="h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 focus:outline-none"
                  />
                </div>
              )}
            </div>

            {statusMsg && (
              <div
                className={cn(
                  "flex items-center gap-2 rounded-[10px] px-3 py-2 text-[12px]",
                  statusMsg.kind === "err"
                    ? "bg-[var(--palette-red)]/15 text-[var(--text-error)]"
                    : "bg-[var(--palette-green)]/15 text-[var(--palette-green)]"
                )}
              >
                {statusMsg.kind === "ok" && <CheckCircle2 size={14} />}
                <span>{statusMsg.text}</span>
              </div>
            )}

            <button
              type="submit"
              disabled={busy}
              style={{
                backgroundColor: "var(--compose-bg)",
                color: "var(--compose-ink)",
              }}
              className="flex h-[42px] w-full items-center justify-center gap-2 rounded-[21px] text-[13.5px] font-semibold transition-opacity hover:opacity-90 disabled:opacity-50"
            >
              {busy && <Loader2 size={15} className="animate-spin" />}
              <span>
                {isOAuthPreferred
                  ? `Sign In with ${activePreset?.displayName ?? selected}`
                  : "Add Account"}
              </span>
            </button>
          </form>
        )}
      </div>
    </div>
  );
};
