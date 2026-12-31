import React, { useEffect, useState } from "react";
import {
  CheckCircle2,
  ChevronDown,
  ChevronLeft,
  Eye,
  EyeOff,
  ExternalLink,
  Info,
  KeyRound,
  Loader2,
  Lock,
  Mail,
  Sparkles,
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
  "resend",
  "other",
];

type LoginMethod = "app_password" | "oauth" | "api_key";

const PROVIDER_GUIDES: Record<
  MailProvider,
  {
    appPasswordUrl?: string;
    appPasswordLabel?: string;
    appPasswordHint: string;
    oauthSetupUrl?: string;
    oauthHint?: string;
    defaultMethod: LoginMethod;
    supportsOAuth: boolean;
  }
> = {
  gmail: {
    appPasswordUrl: "https://myaccount.google.com/apppasswords",
    appPasswordLabel: "Open Google App Passwords",
    appPasswordHint:
      "Fastest setup (30s): create a 16-character Google App Password (spaces are stripped automatically).",
    oauthSetupUrl: "https://console.cloud.google.com/apis/credentials",
    oauthHint:
      "Sign in directly in your browser using a Google Desktop OAuth Client ID (or set POOLB_OAUTH_GOOGLE_CLIENT_ID).",
    defaultMethod: "app_password",
    supportsOAuth: true,
  },
  outlook: {
    appPasswordUrl: "https://account.live.com/proofs/manage/additional",
    appPasswordLabel: "Open Microsoft Security",
    appPasswordHint:
      "If your Outlook / Microsoft 365 account has IMAP + App Passwords enabled, paste your app password below.",
    oauthSetupUrl: "https://portal.azure.com/#view/Microsoft_AAD_RegisteredApps/ApplicationsListBlade",
    oauthHint:
      "Sign in directly on Microsoft's page via Microsoft Graph (OAuth2 PKCE). Paste your Azure Public Client ID (redirect http://127.0.0.1).",
    defaultMethod: "oauth",
    supportsOAuth: true,
  },
  i_cloud: {
    appPasswordUrl: "https://account.apple.com/account/manage",
    appPasswordLabel: "Open Apple Account",
    appPasswordHint:
      "Go to Sign-In & Security -> App-Specific Passwords, generate one for poolb, and paste it (hyphens preserved).",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
  yahoo: {
    appPasswordUrl: "https://login.yahoo.com/account/security",
    appPasswordLabel: "Open Yahoo Security",
    appPasswordHint:
      "Under Account Security, click Generate app password and paste the 16-letter code below.",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
  aol: {
    appPasswordUrl: "https://login.aol.com/account/security",
    appPasswordLabel: "Open AOL Security",
    appPasswordHint:
      "Open Account Security -> Generate app password and paste the code below.",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
  fastmail: {
    appPasswordUrl: "https://app.fastmail.com/settings/security/apps",
    appPasswordLabel: "Open Fastmail App Passwords",
    appPasswordHint:
      "Create a New App Password with IMAP + SMTP access. Poolb also supports JMAP alias discovery.",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
  zoho: {
    appPasswordUrl: "https://accounts.zoho.com/home#security/security_pwd",
    appPasswordLabel: "Open Zoho App Passwords",
    appPasswordHint:
      "Enable IMAP in Zoho Mail settings, generate an App-Specific Password, and poolb auto-detects your regional datacenter (US/EU/IN/AU).",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
  resend: {
    appPasswordUrl: "https://resend.com/api-keys",
    appPasswordLabel: "Open Resend API Keys",
    appPasswordHint:
      "Connect with your Resend API key (starts with re_). Sends directly via smtp.resend.com:465 (TLS, username 'resend'); full-access keys also sync your Received & Sent emails via api.resend.com.",
    defaultMethod: "api_key",
    supportsOAuth: false,
  },
  other: {
    appPasswordHint:
      "Enter your email first — poolb automatically checks MX records and common providers (GMX, Web.de, Migadu, Mailbox.org, Proton Bridge, and more).",
    defaultMethod: "app_password",
    supportsOAuth: false,
  },
};

export const AccountSheet: React.FC = () => {
  const open = useAppStore((s) => s.modals.addAccountOpen);
  const init = useAppStore((s) => s.modals.addAccountInit);
  const accounts = useAppStore((s) => s.accounts);
  const closeAddAccount = useAppStore((s) => s.closeAddAccount);
  const refreshAccounts = useAppStore((s) => s.refreshAccounts);
  const pushToast = useAppStore((s) => s.pushToast);

  const [presets, setPresets] = useState<ProviderPreset[]>([]);
  const [selected, setSelected] = useState<MailProvider | null>(null);
  const [method, setMethod] = useState<LoginMethod>("app_password");
  const [email, setEmail] = useState("");
  const [displayName, setDisplayName] = useState("");
  const [password, setPassword] = useState("");
  const [oauthClientId, setOauthClientId] = useState("");
  const [oauthTenantId, setOauthTenantId] = useState("");
  const [showPassword, setShowPassword] = useState(false);
  const [imapHost, setImapHost] = useState("");
  const [imapPort, setImapPort] = useState(993);
  const [smtpHost, setSmtpHost] = useState("");
  const [smtpPort, setSmtpPort] = useState(465);
  const [showServerFields, setShowServerFields] = useState(false);
  const [detectedNote, setDetectedNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [waitingOAuth, setWaitingOAuth] = useState(false);
  const [statusMsg, setStatusMsg] = useState<{ kind: "ok" | "err" | "info"; text: string } | null>(
    null
  );
  const [shake, setShake] = useState(false);

  const initialAccountCountRef = React.useRef(accounts.length);

  useEffect(() => {
    if (!open) return;
    initialAccountCountRef.current = accounts.length;
    setStatusMsg(null);
    setWaitingOAuth(false);
    setDetectedNote(null);
    setPassword("");
    setOauthClientId("");
    setOauthTenantId("");

    transport
      .listProviderPresets()
      .then((list) => {
        setPresets(list);
        if (init?.provider) {
          const p = list.find((x) => x.provider === init.provider);
          setSelected(init.provider);
          setMethod(PROVIDER_GUIDES[init.provider].defaultMethod);
          setEmail(init.email ?? "");
          setDisplayName(init.displayName ?? "");
          if (p) {
            setImapHost(p.imapHost);
            setImapPort(p.imapPort);
            setSmtpHost(p.smtpHost);
            setSmtpPort(p.smtpPort);
          }
          setShowServerFields(init.provider === "other");
        } else {
          setSelected(null);
          setEmail("");
          setDisplayName("");
        }
      })
      .catch(() => {});
  }, [open, init, accounts.length]);

  // Auto-close sheet when OAuth finishes in background and adds/updates the account
  useEffect(() => {
    if (!waitingOAuth) return;
    if (accounts.length > initialAccountCountRef.current) {
      setWaitingOAuth(false);
      setBusy(false);
      pushToast({
        label: `Signed in${email ? ` as ${email.trim()}` : ""}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
      closeAddAccount();
    }
  }, [accounts.length, waitingOAuth, email, pushToast, closeAddAccount]);

  if (!open) return null;

  const activePreset = presets.find((p) => p.provider === selected) ?? null;
  const guide = selected ? PROVIDER_GUIDES[selected] : null;
  const isReauth = Boolean(init?.reauth);

  const handleSelectProvider = (provider: MailProvider) => {
    setSelected(provider);
    setMethod(PROVIDER_GUIDES[provider].defaultMethod);
    setStatusMsg(null);
    setDetectedNote(null);
    setWaitingOAuth(false);
    const p = presets.find((x) => x.provider === provider);
    if (p) {
      setImapHost(p.imapHost);
      setImapPort(p.imapPort);
      setSmtpHost(p.smtpHost);
      setSmtpPort(p.smtpPort);
      setShowServerFields(provider === "other");
    }
  };

  const handleEmailBlur = async () => {
    const trimmed = email.trim();
    if (!trimmed.includes("@") || !selected) return;
    if (selected !== "other" && selected !== "zoho") return;
    try {
      const detected = await transport.detectProviderConfig(trimmed);
      if (detected.imapHost) {
        setImapHost(detected.imapHost);
        setImapPort(detected.imapPort);
        setSmtpHost(detected.smtpHost);
        setSmtpPort(detected.smtpPort);
        setDetectedNote(
          `Auto-detected ${detected.imapHost}:${detected.imapPort}${detected.detectedViaMx ? " via MX" : ""}`
        );
      }
    } catch {
      /* optional auto-detect */
    }
  };

  const triggerError = (text: string) => {
    setStatusMsg({ kind: "err", text });
    setShake(true);
    window.setTimeout(() => setShake(false), 400);
  };

  const handleOAuthLaunch = async () => {
    if (!selected) return;
    setBusy(true);
    setStatusMsg({
      kind: "info",
      text: `Opening ${activePreset?.displayName ?? selected} sign-in in your browser…`,
    });
    try {
      await transport.startOAuth({
        provider: selected,
        loginHint: email.trim().includes("@") ? email.trim() : null,
        clientIdOverride: oauthClientId.trim() || null,
        tenantIdOverride: oauthTenantId.trim() || null,
      });
      setWaitingOAuth(true);
      setStatusMsg({
        kind: "ok",
        text: "Browser opened! Complete sign-in there — poolb will connect automatically.",
      });
      // Poll account list gently in case event fires while browser has focus
      const poll = window.setInterval(() => {
        void refreshAccounts();
      }, 2200);
      window.setTimeout(() => window.clearInterval(poll), 120_000);
    } catch (err) {
      setWaitingOAuth(false);
      const raw = err instanceof Error ? err.message : "Could not launch OAuth2 sign-in.";
      if (raw.toLowerCase().includes("not configured")) {
        triggerError(
          `Enter your ${activePreset?.displayName ?? selected} OAuth Client ID below (or switch to the App Password tab for instant sign-in).`
        );
      } else {
        triggerError(raw);
      }
    } finally {
      setBusy(false);
    }
  };

  const handleSubmit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!selected) return;

    if (method === "oauth") {
      await handleOAuthLaunch();
      return;
    }

    if (!email.trim().includes("@")) {
      triggerError(
        selected === "resend"
          ? "Please enter your verified Resend From email address (e.g. hello@yourdomain.com or onboarding@resend.dev)."
          : "Please enter a valid email address."
      );
      return;
    }
    if (!password.trim()) {
      triggerError(
        selected === "resend"
          ? "Please paste your Resend API key (starts with re_)."
          : "Please paste your app password."
      );
      return;
    }

    const isResend = selected === "resend";
    const resolvedImapTls =
      imapPort === 143
        ? ("start_tls" as const)
        : imapPort === 993
          ? ("implicit_tls" as const)
          : (activePreset?.imapTls ?? ("implicit_tls" as const));
    const resolvedSmtpPort = smtpPort || (isResend ? 465 : (activePreset?.smtpPort ?? 465));
    const resolvedSmtpTls =
      resolvedSmtpPort === 587 || resolvedSmtpPort === 2587
        ? ("start_tls" as const)
        : resolvedSmtpPort === 465
          ? ("implicit_tls" as const)
          : (activePreset?.smtpTls ?? ("start_tls" as const));

    setBusy(true);
    setStatusMsg({
      kind: "info",
      text: isResend
        ? "Verifying Resend API key & smtp.resend.com connection…"
        : "Verifying IMAP & SMTP connection…",
    });
    try {
      const req = {
        provider: selected,
        authMode: isResend ? ("api_key" as const) : ("app_password" as const),
        email: email.trim(),
        displayName: displayName.trim() || null,
        accountName: activePreset?.displayName ?? null,
        username: isResend ? "resend" : email.trim(),
        password: password.replace(/[\r\n]/g, "").trim(),
        imapHost: isResend ? "" : imapHost.trim() || null,
        imapPort,
        imapTls: resolvedImapTls,
        smtpHost: smtpHost.trim() || (isResend ? "smtp.resend.com" : null),
        smtpPort: resolvedSmtpPort,
        smtpTls: resolvedSmtpTls,
        oauthClientIdOverride: null,
        oauthTenantIdOverride: null,
      };
      const test = await transport.testAccountConnection(req);
      if (!test.imapOk || !test.smtpOk) {
        triggerError(
          test.error ??
            (isResend
              ? "Could not verify your Resend API key."
              : "Could not verify IMAP/SMTP connection.")
        );
        return;
      }
      await transport.addAccount(req);
      await refreshAccounts();
      pushToast({
        label: isReauth ? `Reconnected ${email.trim()}` : `Added ${email.trim()}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
      closeAddAccount();
    } catch (err) {
      triggerError(err instanceof Error ? err.message : "Failed to connect account.");
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      className="fixed inset-0 z-[60] flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--scrim-modal)" }}
      onClick={closeAddAccount}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={isReauth ? "Reconnect Account" : "Add Account"}
        onClick={(e) => e.stopPropagation()}
        style={{
          backgroundColor: "var(--surface-sheet)",
          boxShadow: "var(--shadow-modal)",
        }}
        className={cn(
          "animate-modal-in relative w-full max-w-[470px] rounded-[16px] p-6",
          shake && "animate-shake"
        )}
      >
        <button
          type="button"
          onClick={closeAddAccount}
          aria-label="Close"
          className="absolute right-4 top-4 inline-flex h-[28px] w-[28px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)] transition-colors"
        >
          <X size={14} />
        </button>

        {!selected ? (
          <div>
            <h2 className="font-display text-[20px] font-bold text-[var(--text-primary)]">
              Add Account
            </h2>
            <p className="mt-0.5 text-[13px] text-[var(--text-secondary)]">
              Choose your email provider — direct encrypted sign-in, zero cloud proxy.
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
              Sign in with an app password, a Resend API key, or OAuth2 PKCE in your browser for
              Gmail and Outlook. All credentials stay encrypted in Windows Credential Manager on
              this PC.
            </p>
          </div>
        ) : (
          <form onSubmit={handleSubmit} className="space-y-4">
            <button
              type="button"
              onClick={() => {
                setSelected(null);
                setStatusMsg(null);
                setWaitingOAuth(false);
              }}
              className="inline-flex items-center gap-1 text-[12.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <ChevronLeft size={14} /> Providers
            </button>

            <div className="flex items-center gap-3">
              <ProviderBadge provider={selected} size={44} />
              <div>
                <h2 className="font-display text-[19px] font-bold text-[var(--text-primary)]">
                  {isReauth
                    ? `Reconnect ${activePreset?.displayName ?? selected}`
                    : `Sign in to ${activePreset?.displayName ?? selected}`}
                </h2>
                <p className="text-[12px] text-[var(--text-secondary)]">
                  Direct encrypted connection · stored in Windows Credential Manager
                </p>
              </div>
            </div>

            {/* Clean 2-tab switcher for providers supporting both App Password & Browser OAuth2 */}
            {guide?.supportsOAuth && (
              <div className="grid grid-cols-2 gap-1 rounded-[10px] bg-[var(--surface-input)] p-1">
                <button
                  type="button"
                  onClick={() => {
                    setMethod("app_password");
                    setStatusMsg(null);
                    setWaitingOAuth(false);
                  }}
                  className={cn(
                    "inline-flex h-[32px] items-center justify-center gap-1.5 rounded-[7px] text-[12px] font-semibold transition-all",
                    method === "app_password"
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)] shadow-sm"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  )}
                >
                  <KeyRound size={12.5} />
                  <span>App Password</span>
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setMethod("oauth");
                    setStatusMsg(null);
                  }}
                  className={cn(
                    "inline-flex h-[32px] items-center justify-center gap-1.5 rounded-[7px] text-[12px] font-semibold transition-all",
                    method === "oauth"
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)] shadow-sm"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  )}
                >
                  <Sparkles size={12.5} />
                  <span>Browser OAuth2</span>
                </button>
              </div>
            )}

            {/* Actionable 1-click help card */}
            {guide && (
              <div className="flex items-start gap-2.5 rounded-[10px] bg-[var(--accent)]/10 p-3 text-[12px] text-[var(--text-secondary)]">
                <Info size={15} className="mt-0.5 shrink-0 text-[var(--accent)]" />
                <div className="space-y-1.5">
                  <p className="leading-relaxed">
                    {method === "oauth" ? guide.oauthHint : guide.appPasswordHint}
                  </p>
                  {(method === "app_password" || method === "api_key") && guide.appPasswordUrl && (
                    <a
                      href={guide.appPasswordUrl}
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex items-center gap-1 font-semibold text-[var(--accent)] hover:underline"
                    >
                      <span>{guide.appPasswordLabel ?? "Open security page"}</span>
                      <ExternalLink size={11} />
                    </a>
                  )}
                  {method === "oauth" && guide.oauthSetupUrl && (
                    <a
                      href={guide.oauthSetupUrl}
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex items-center gap-1 font-semibold text-[var(--accent)] hover:underline"
                    >
                      <span>
                        {selected === "outlook"
                          ? "Open Azure App Registrations"
                          : "Open Google Cloud Credentials"}
                      </span>
                      <ExternalLink size={11} />
                    </a>
                  )}
                </div>
              </div>
            )}

            <div className="space-y-2.5">
              <label className="block">
                <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                  {selected === "resend"
                    ? "Verified From email address"
                    : `Email address ${method === "oauth" ? "(optional hint)" : ""}`}
                </span>
                <div className="flex h-[38px] items-center gap-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 focus-within:border-[var(--accent)]">
                  <Mail size={14} className="text-[var(--text-tertiary)] shrink-0" />
                  <input
                    type="email"
                    required={method !== "oauth"}
                    value={email}
                    onChange={(e) => setEmail(e.target.value)}
                    onBlur={() => void handleEmailBlur()}
                    placeholder={
                      selected === "resend"
                        ? "you@yourdomain.com (or onboarding@resend.dev)"
                        : `you@${selected === "gmail" ? "gmail.com" : selected === "outlook" ? "outlook.com" : "example.com"}`
                    }
                    className="w-full bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                  />
                </div>
              </label>

              {detectedNote && (
                <div className="inline-flex items-center gap-1.5 rounded-full bg-[var(--palette-green)]/12 px-2.5 py-0.5 text-[11px] font-medium text-[var(--palette-green)]">
                  <CheckCircle2 size={11} />
                  <span>{detectedNote}</span>
                </div>
              )}

              {method === "oauth" ? (
                <div className="space-y-2.5">
                  <label className="block">
                    <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                      OAuth Client ID (optional if env var is set)
                    </span>
                    <input
                      type="text"
                      value={oauthClientId}
                      onChange={(e) => setOauthClientId(e.target.value)}
                      placeholder={
                        selected === "outlook"
                          ? "xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx"
                          : "1234567890-xxxx.apps.googleusercontent.com"
                      }
                      className="h-[38px] w-full rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 font-mono text-[12px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                    />
                  </label>
                  {selected === "outlook" && (
                    <label className="block">
                      <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                        Tenant ID (leave blank for personal + work `common`)
                      </span>
                      <input
                        type="text"
                        value={oauthTenantId}
                        onChange={(e) => setOauthTenantId(e.target.value)}
                        placeholder="common"
                        className="h-[36px] w-full rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                      />
                    </label>
                  )}
                </div>
              ) : (
                <>
                  <label className="block">
                    <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                      Your Name (optional)
                    </span>
                    <input
                      type="text"
                      value={displayName}
                      onChange={(e) => setDisplayName(e.target.value)}
                      placeholder="Ahmed"
                      className="h-[38px] w-full rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[var(--accent)] focus:outline-none"
                    />
                  </label>

                  <label className="block">
                    <span className="mb-1 block text-[11.5px] font-medium text-[var(--text-secondary)]">
                      {selected === "resend" ? "Resend API Key" : "App Password"}
                    </span>
                    <div className="flex h-[38px] items-center gap-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-input)] px-3 focus-within:border-[var(--accent)]">
                      {selected === "resend" ? (
                        <KeyRound size={14} className="text-[var(--text-tertiary)] shrink-0" />
                      ) : (
                        <Lock size={14} className="text-[var(--text-tertiary)] shrink-0" />
                      )}
                      <input
                        type={showPassword ? "text" : "password"}
                        value={password}
                        onChange={(e) => setPassword(e.target.value.replace(/[\r\n]/g, ""))}
                        placeholder={
                          selected === "resend"
                            ? "re_123456789_..."
                            : selected === "i_cloud"
                              ? "xxxx-xxxx-xxxx-xxxx"
                              : "Paste 16-char app password"
                        }
                        autoComplete="off"
                        className={cn(
                          "w-full bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none",
                          selected === "resend" && "font-mono text-[12px]"
                        )}
                      />
                      <button
                        type="button"
                        aria-label={showPassword ? "Hide key" : "Show key"}
                        onClick={() => setShowPassword((v) => !v)}
                        className="text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      >
                        {showPassword ? <EyeOff size={14} /> : <Eye size={14} />}
                      </button>
                    </div>
                  </label>

                  <button
                    type="button"
                    onClick={() => setShowServerFields((v) => !v)}
                    className="flex items-center gap-1 text-[12px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  >
                    <ChevronDown
                      size={13}
                      className={cn("transition-transform", showServerFields && "rotate-180")}
                    />
                    <span>
                      {selected === "resend"
                        ? "Resend SMTP & API server settings"
                        : "IMAP & SMTP server settings"}
                    </span>
                  </button>

                  {showServerFields && selected === "resend" && (
                    <div className="space-y-2 rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-settings-card)] p-3 text-[12px]">
                      <div className="grid grid-cols-3 gap-2">
                        <input
                          type="text"
                          value={smtpHost}
                          onChange={(e) => setSmtpHost(e.target.value)}
                          placeholder="smtp.resend.com"
                          className="col-span-2 h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 font-mono text-[11.5px] focus:outline-none"
                        />
                        <input
                          type="number"
                          value={smtpPort}
                          onChange={(e) => setSmtpPort(Number(e.target.value))}
                          className="h-[32px] rounded-[7px] bg-[var(--surface-input)] px-2.5 font-mono text-[11.5px] focus:outline-none"
                        />
                      </div>
                      <div className="flex flex-wrap items-center justify-between gap-2 text-[11px] text-[var(--text-secondary)]">
                        <span>
                          SMTP user: <code className="text-[var(--text-primary)]">resend</code> ·
                          Ports: 465 (TLS), 587 (STARTTLS), 2465, 2587
                        </span>
                        <span>REST Sync: api.resend.com</span>
                      </div>
                    </div>
                  )}

                  {showServerFields && selected !== "resend" && (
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
                </>
              )}
            </div>

            {statusMsg && (
              <div
                className={cn(
                  "flex items-start gap-2 rounded-[10px] px-3 py-2 text-[12px] leading-relaxed",
                  statusMsg.kind === "err"
                    ? "bg-[var(--palette-red)]/15 text-[var(--text-error)]"
                    : statusMsg.kind === "ok"
                      ? "bg-[var(--palette-green)]/15 text-[var(--palette-green)]"
                      : "bg-[var(--accent)]/12 text-[var(--text-primary)]"
                )}
              >
                {statusMsg.kind === "ok" && <CheckCircle2 size={14} className="mt-0.5 shrink-0" />}
                {statusMsg.kind === "info" && <Loader2 size={14} className="mt-0.5 shrink-0 animate-spin" />}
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
              {(busy || waitingOAuth) && <Loader2 size={15} className="animate-spin" />}
              <span>
                {waitingOAuth
                  ? "Waiting for browser sign-in…"
                  : method === "oauth"
                    ? `Sign In with ${activePreset?.displayName ?? selected}`
                    : isReauth
                      ? "Verify & Reconnect"
                      : "Verify & Add Account"}
              </span>
            </button>
          </form>
        )}
      </div>
    </div>
  );
};
