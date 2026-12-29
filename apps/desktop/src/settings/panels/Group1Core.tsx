import React, { useEffect, useState } from "react";
import {
  AlertTriangle,
  ArrowDown,
  ArrowUp,
  Bell,
  BellOff,
  Check,
  Clock,
  EyeOff,
  Globe,
  KeyRound,
  Lock,
  Mail,
  Plus,
  Power,
  RefreshCw,
  Shield,
  ShieldCheck,
  Sparkles,
  Trash2,
  Undo2,
  Volume2,
} from "lucide-react";
import type {
  AccountAlias,
  AccountNotificationMode,
  CalendarViewMode,
  NotchAction,
  TlsMode,
  TrayBadgeMode,
  TrayIconStyle,
  Workspace,
} from "../../lib/bindings";
import { isTauriRuntime } from "../../lib/transport";
import { useAppStore } from "../../stores/useAppStore";
import { SECTION_BY_ID } from "../registry";
import { useSettingsCtx } from "../SettingsContext";
import {
  SettingsButton,
  SettingsCard,
  SettingsGroup,
  SettingsHeader,
  SettingsInput,
  SettingsModal,
  SettingsPasswordInput,
  SettingsRow,
  SettingsSelect,
  SettingsToggle,
  StatusBadge,
} from "../SettingsControls";
import {
  AVATAR_PALETTE,
  WORKSPACE_EMOJI_CHOICES,
  formatRelativeTime,
  getInitials,
  hashAccountColor,
} from "../types";

// ===========================================================================
// 1. GENERAL
// ===========================================================================

const LANGUAGE_OPTIONS = [
  { value: "en", label: "English" },
  { value: "de", label: "Deutsch" },
  { value: "es", label: "Español" },
  { value: "fr", label: "Français" },
  { value: "it", label: "Italiano" },
  { value: "ja", label: "日本語" },
  { value: "ko", label: "한국어" },
  { value: "pl", label: "Polski" },
  { value: "pt-BR", label: "Português (BR)" },
  { value: "ru", label: "Русский" },
  { value: "zh-Hans", label: "中文 (简体)" },
  { value: "hi", label: "हिन्दी" },
  { value: "hu", label: "Magyar" },
];

export const GeneralPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    openWelcomeTour,
    getLaunchAtLogin,
    setLaunchAtLogin,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.general;
  const [editingLang, setEditingLang] = useState(false);
  const [autostartEnabled, setAutostartEnabled] = useState(settings.general.launchAtLogin);
  const [startMinimized, setStartMinimized] = useState(false);
  const [autostartBusy, setAutostartBusy] = useState(false);

  useEffect(() => {
    let cancelled = false;
    void getLaunchAtLogin().then((status) => {
      if (cancelled) return;
      setAutostartEnabled(status.enabled);
      setStartMinimized(status.startMinimized);
      if (status.enabled !== settings.general.launchAtLogin) {
        patchSettings("general", { launchAtLogin: status.enabled });
      }
    });
    return () => {
      cancelled = true;
    };
    // Sync with OS startup registration once on mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const handleToggleAutostart = async (enabled: boolean) => {
    setAutostartBusy(true);
    try {
      const nextMin = enabled ? startMinimized : false;
      const status = await setLaunchAtLogin(enabled, nextMin);
      setAutostartEnabled(status.enabled);
      setStartMinimized(status.startMinimized);
      patchSettings("general", { launchAtLogin: status.enabled });
      showToast(
        status.enabled
          ? status.startMinimized
            ? "Poolb Mail will launch minimized to tray at Windows sign-in"
            : "Poolb Mail will start automatically at Windows sign-in"
          : "Removed Poolb Mail from Windows startup",
        "success"
      );
    } catch (err) {
      showToast(
        err instanceof Error ? `Failed to update startup setting: ${err.message}` : "Failed to update startup setting",
        "error"
      );
    } finally {
      setAutostartBusy(false);
    }
  };

  const handleToggleStartMinimized = async (nextMin: boolean) => {
    setAutostartBusy(true);
    try {
      const status = await setLaunchAtLogin(true, nextMin);
      setAutostartEnabled(status.enabled);
      setStartMinimized(status.startMinimized);
      showToast(
        status.startMinimized
          ? "Poolb Mail will start minimized to the system tray"
          : "Poolb Mail window will open normally at login",
        "success"
      );
    } catch (err) {
      showToast(
        err instanceof Error ? `Failed to update startup mode: ${err.message}` : "Failed to update startup mode",
        "error"
      );
    } finally {
      setAutostartBusy(false);
    }
  };

  const currentLangLabel =
    LANGUAGE_OPTIONS.find((l) => l.value === settings.general.language)?.label ??
    settings.general.language;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsCard>
        <SettingsRow
          iconTint="green"
          icon={<Power size={14} color="#FFFFFF" strokeWidth={2.2} />}
          title="Launch at login"
          description="Register Poolb Mail in Windows Startup (HKCU Run key) to launch automatically when you sign in."
          right={
            <SettingsToggle
              ariaLabel="Launch at login"
              checked={autostartEnabled}
              disabled={autostartBusy}
              onChange={(next) => void handleToggleAutostart(next)}
            />
          }
        />
        {autostartEnabled && (
          <SettingsRow
            title="Start minimized to tray"
            description="Keep the main window hidden in the Windows system tray on login."
            right={
              <SettingsToggle
                ariaLabel="Start minimized to tray"
                checked={startMinimized}
                disabled={autostartBusy}
                onChange={(next) => void handleToggleStartMinimized(next)}
              />
            }
          />
        )}
      </SettingsCard>

      <SettingsCard>
        <SettingsRow
          iconTint="blue"
          icon={<Globe size={14} color="#FFFFFF" strokeWidth={2} />}
          title="Language"
          description="Uses your Windows display language by default, or pick a specific language for Poolb Mail."
          right={
            editingLang ? (
              <SettingsSelect
                ariaLabel="Display language"
                width={150}
                value={settings.general.language}
                options={LANGUAGE_OPTIONS}
                onChange={(language) => {
                  patchSettings("general", { language });
                  setEditingLang(false);
                  showToast("Language preference saved", "success");
                }}
              />
            ) : (
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <span
                  style={{
                    fontSize: 13,
                    color: "var(--text-secondary)",
                  }}
                >
                  {currentLangLabel}
                </span>
                <SettingsButton onClick={() => setEditingLang(true)}>
                  <Globe size={13} />
                  <span>Change</span>
                </SettingsButton>
              </div>
            )
          }
        />
      </SettingsCard>

      <SettingsCard>
        <SettingsRow
          iconTint="orange"
          icon={<Undo2 size={14} color="#FFFFFF" strokeWidth={2} />}
          title="Undo time limit"
          description="How long Ctrl+Z can bring back what you archived, deleted or moved. Each one comes back in turn, newest first."
          right={
            <SettingsSelect
              ariaLabel="Undo time limit"
              width={142}
              value={String(settings.general.undoTimeLimitSecs)}
              options={[
                { value: "5", label: "5 seconds" },
                { value: "10", label: "10 seconds" },
                { value: "20", label: "20 seconds" },
                { value: "30", label: "30 seconds" },
                { value: "60", label: "1 minute" },
                { value: "300", label: "5 minutes" },
              ]}
              onChange={(v) => {
                const secs = Number(v);
                patchSettings("general", { undoTimeLimitSecs: secs });
                showToast(
                  secs >= 60 ? `Undo limit set to ${secs / 60} min` : `Undo limit set to ${secs}s`,
                  "success"
                );
              }}
            />
          }
        />
      </SettingsCard>

      <SettingsCard>
        <SettingsRow
          iconTint="purple"
          icon={<Sparkles size={14} color="#FFFFFF" strokeWidth={2} />}
          title="Welcome tour"
          description="Go through the introduction again. Your accounts stay as they are."
          right={
            <SettingsButton
              onClick={() => {
                patchSettings("general", { welcomeTourCompleted: false });
                openWelcomeTour();
              }}
            >
              Show Again
            </SettingsButton>
          }
        />
      </SettingsCard>
    </>
  );
};

// ===========================================================================
// 2. ACCOUNTS (+ PER-ACCOUNT DETAIL SUB-VIEW)
// ===========================================================================

export const AccountsPanel: React.FC = () => {
  const {
    settings,
    accounts,
    activeAccountId,
    navigate,
    openAddAccount,
    updateAccount,
    removeAccount,
    syncAccount,
    testAccountConnection,
    signatures,
    calendars,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.accounts;

  const selectedAccount = accounts.find((a) => a.id === activeAccountId) ?? null;

  const [draftAccountName, setDraftAccountName] = useState(selectedAccount?.accountName ?? "");
  const [draftFromName, setDraftFromName] = useState(selectedAccount?.displayName ?? "");
  const [syncingJmap, setSyncingJmap] = useState(false);

  useEffect(() => {
    setDraftAccountName(selectedAccount?.accountName ?? "");
    setDraftFromName(selectedAccount?.displayName ?? "");
    setConnResult(null);
  }, [selectedAccount?.id, selectedAccount?.accountName, selectedAccount?.displayName]);

  const [aliasModalOpen, setAliasModalOpen] = useState(false);
  const [aliasEmail, setAliasEmail] = useState("");
  const [aliasDisplayName, setAliasDisplayName] = useState("");
  const [aliasWildcard, setAliasWildcard] = useState(false);
  const [aliasSmtpHost, setAliasSmtpHost] = useState("");

  const [serverModalOpen, setServerModalOpen] = useState(false);
  const [editImapHost, setEditImapHost] = useState("");
  const [editImapPort, setEditImapPort] = useState("993");
  const [editImapTls, setEditImapTls] = useState<TlsMode>("implicit_tls");
  const [editSmtpHost, setEditSmtpHost] = useState("");
  const [editSmtpPort, setEditSmtpPort] = useState("587");
  const [editSmtpTls, setEditSmtpTls] = useState<TlsMode>("start_tls");
  const [editUsername, setEditUsername] = useState("");
  const [editPassword, setEditPassword] = useState("");

  const [testingConn, setTestingConn] = useState(false);
  const [connResult, setConnResult] = useState<{ ok: boolean; detail: string } | null>(
    null
  );
  const [confirmRemoveOpen, setConfirmRemoveOpen] = useState(false);

  if (selectedAccount) {
    const accColor = hashAccountColor(selectedAccount.email, selectedAccount.colorIndex);
    const accIdx = accounts.findIndex((a) => a.id === selectedAccount.id);
    const accCalendars = calendars.filter(
      (c) => c.accountId === selectedAccount.id || c.source === "local"
    );

    const openServerEditor = () => {
      setEditImapHost(selectedAccount.imapHost);
      setEditImapPort(String(selectedAccount.imapPort));
      setEditImapTls(selectedAccount.imapTls);
      setEditSmtpHost(selectedAccount.smtpHost);
      setEditSmtpPort(String(selectedAccount.smtpPort));
      setEditSmtpTls(selectedAccount.smtpTls);
      setEditUsername(selectedAccount.username);
      setEditPassword("");
      setServerModalOpen(true);
    };

    const handleAddAlias = () => {
      const clean = aliasEmail.trim();
      if (!clean || (!clean.includes("@"))) {
        showToast("Enter a valid email address or @domain wildcard", "warning");
        return;
      }
      if (selectedAccount.aliases.some((a) => a.email.toLowerCase() === clean.toLowerCase())) {
        showToast("That alias already exists on this account", "warning");
        return;
      }
      const next: AccountAlias = {
        id: `alias-${Date.now()}`,
        accountId: selectedAccount.id,
        email: clean,
        displayName: aliasDisplayName.trim() || selectedAccount.displayName,
        customSmtpHost: aliasSmtpHost.trim() || null,
        customSmtpPort: aliasSmtpHost.trim() ? 587 : null,
        customSmtpTls: aliasSmtpHost.trim() ? "start_tls" : null,
        customSmtpUsername: null,
        hasCustomSmtpPassword: false,
        signatureId: null,
        isWildcardDomain: aliasWildcard || clean.startsWith("@"),
        fromFastmailJmap: false,
      };
      updateAccount(selectedAccount.id, {
        aliases: [...selectedAccount.aliases, next],
      });
      setAliasEmail("");
      setAliasDisplayName("");
      setAliasWildcard(false);
      setAliasSmtpHost("");
      setAliasModalOpen(false);
      showToast(`Added alias ${next.email}`, "success");
    };

    const commitIdentity = () => {
      const nextAccName = draftAccountName.trim() || selectedAccount.accountName;
      const nextFromName = draftFromName.trim() || selectedAccount.displayName;
      if (
        nextAccName !== selectedAccount.accountName ||
        nextFromName !== selectedAccount.displayName
      ) {
        updateAccount(selectedAccount.id, {
          accountName: nextAccName,
          displayName: nextFromName,
        });
        showToast("Updated account identity", "success");
      }
    };

    const handleTest = async () => {
      setTestingConn(true);
      setConnResult(null);
      try {
        const res = await testAccountConnection(selectedAccount.id);
        setConnResult(res);
      } finally {
        setTestingConn(false);
      }
    };

    return (
      <>
        <SettingsHeader
          tint={accColor}
          icon={
            <span style={{ fontSize: 24, fontWeight: 700, color: "#FFFFFF" }}>
              {getInitials(selectedAccount.displayName || selectedAccount.email)}
            </span>
          }
          title={selectedAccount.accountName || selectedAccount.displayName || selectedAccount.email}
          subtitle={`${selectedAccount.email} · ${selectedAccount.provider.toUpperCase()} · Last synced ${formatRelativeTime(
            selectedAccount.syncState.lastSyncAt
          )}`}
          visible={settings.appearance.showsSettingsHeader}
        />

        <SettingsGroup title="Identity">
          <SettingsRow
            iconTint="indigo"
            icon={<Mail size={14} color="#FFF" />}
            title="Account Name"
            description="Label shown in the sidebar and account switcher."
            right={
              <SettingsInput
                width={200}
                aria-label="Account Name"
                value={draftAccountName}
                onChange={(e) => setDraftAccountName(e.target.value)}
                onBlur={commitIdentity}
                onKeyDown={(e) => e.key === "Enter" && commitIdentity()}
              />
            }
          />
          <SettingsRow
            iconTint="blue"
            icon={<Mail size={14} color="#FFF" />}
            title="From Name"
            description="Display name recipients see when you send mail."
            right={
              <SettingsInput
                width={200}
                aria-label="From Name"
                value={draftFromName}
                onChange={(e) => setDraftFromName(e.target.value)}
                onBlur={commitIdentity}
                onKeyDown={(e) => e.key === "Enter" && commitIdentity()}
              />
            }
          />
          <SettingsRow
            title="Account Color"
            description="Used for account avatar tiles and message list color bars."
            right={
              <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
                {AVATAR_PALETTE.map((hex, i) => (
                  <button
                    key={hex}
                    type="button"
                    aria-label={`Color ${i + 1}`}
                    onClick={() => {
                      updateAccount(selectedAccount.id, { colorIndex: i });
                      showToast("Updated account color", "success");
                    }}
                    style={{
                      width: 18,
                      height: 18,
                      borderRadius: "50%",
                      background: hex,
                      border: "none",
                      boxShadow:
                        selectedAccount.colorIndex === i
                          ? "0 0 0 2px var(--surface-settings-card-solid, #1C1C1E), 0 0 0 3.5px var(--text-primary, #FFFFFF)"
                          : "none",
                      cursor: "pointer",
                      padding: 0,
                    }}
                  />
                ))}
              </div>
            }
          />
          <SettingsRow
            title="Sync & Account Active"
            description="Pause syncing for this account without removing its local cache."
            right={
              <SettingsToggle
                checked={selectedAccount.enabled}
                onChange={(enabled) => updateAccount(selectedAccount.id, { enabled })}
              />
            }
          />
        </SettingsGroup>

        <SettingsGroup title="Mail, Signatures & Calendar">
          <SettingsRow
            iconTint="red"
            icon={<Bell size={14} color="#FFF" />}
            title="New Mail Alerts"
            right={
              <SettingsSelect<AccountNotificationMode>
                width={156}
                value={selectedAccount.notificationMode}
                options={[
                  { value: "all", label: "All New Mail" },
                  { value: "important", label: "Important Only" },
                  { value: "off", label: "Off" },
                ]}
                onChange={(notificationMode) =>
                  updateAccount(selectedAccount.id, { notificationMode })
                }
              />
            }
          />
          <SettingsRow
            title="Default Signature (New Emails)"
            right={
              <SettingsSelect
                width={176}
                value={selectedAccount.signatureId ?? ""}
                options={[
                  { value: "", label: "None" },
                  ...signatures.map((s) => ({ value: s.id, label: s.name })),
                ]}
                onChange={(v) =>
                  updateAccount(selectedAccount.id, { signatureId: v || null })
                }
              />
            }
          />
          <SettingsRow
            title="Signature for Replies & Forwards"
            right={
              <SettingsSelect
                width={176}
                value={selectedAccount.replySignatureId ?? ""}
                options={[
                  { value: "", label: "None" },
                  ...signatures.map((s) => ({ value: s.id, label: s.name })),
                ]}
                onChange={(v) =>
                  updateAccount(selectedAccount.id, { replySignatureId: v || null })
                }
              />
            }
          />
          <SettingsRow
            iconTint="red"
            iconName="calendar"
            title="Add Calendar Events To"
            right={
              <SettingsSelect
                width={176}
                value={selectedAccount.defaultCalendarId ?? ""}
                options={[
                  { value: "", label: "Local Calendar" },
                  ...accCalendars.map((c) => ({ value: c.id, label: c.name })),
                ]}
                onChange={(v) =>
                  updateAccount(selectedAccount.id, { defaultCalendarId: v || null })
                }
              />
            }
          />
        </SettingsGroup>

        <SettingsGroup
          title="Sending Aliases"
          headerRight={
            <div style={{ display: "flex", gap: 6 }}>
              {selectedAccount.provider === "fastmail" && (
                <SettingsButton
                  size="sm"
                  disabled={syncingJmap}
                  onClick={async () => {
                    setSyncingJmap(true);
                    try {
                      await syncAccount(selectedAccount.id);
                      showToast("Synced Fastmail account & JMAP identities", "success");
                    } catch (err) {
                      showToast(
                        err instanceof Error ? err.message : "Failed to sync Fastmail",
                        "error"
                      );
                    } finally {
                      setSyncingJmap(false);
                    }
                  }}
                >
                  <RefreshCw size={12} />
                  <span>{syncingJmap ? "Syncing…" : "Sync JMAP Aliases"}</span>
                </SettingsButton>
              )}
              <SettingsButton size="sm" onClick={() => setAliasModalOpen(true)}>
                <Plus size={12} />
                <span>Add Alias</span>
              </SettingsButton>
            </div>
          }
          footnote="Supports specific From addresses as well as wildcard @domain aliases."
        >
          {selectedAccount.aliases.length === 0 ? (
            <SettingsRow
              title="No aliases configured"
              description="Add alternate email addresses or custom SMTP identities for this account."
            />
          ) : (
            selectedAccount.aliases.map((al) => (
              <SettingsRow
                key={al.id}
                title={
                  <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <span>{al.email}</span>
                    {al.isWildcardDomain && <StatusBadge tone="purple">Wildcard</StatusBadge>}
                    {al.fromFastmailJmap && <StatusBadge tone="blue">JMAP</StatusBadge>}
                  </span>
                }
                description={
                  al.customSmtpHost
                    ? `${al.displayName} · Custom SMTP ${al.customSmtpHost}`
                    : al.displayName
                }
                right={
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Remove alias ${al.email}`}
                    onClick={() => {
                      updateAccount(selectedAccount.id, {
                        aliases: selectedAccount.aliases.filter((x) => x.id !== al.id),
                      });
                      showToast(`Removed alias ${al.email}`, "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                }
              />
            ))
          )}
        </SettingsGroup>

        <SettingsGroup title="Connection & Authentication">
          <SettingsRow
            iconTint="green"
            icon={<KeyRound size={14} color="#FFF" />}
            title="Sign-In & Server Credentials"
            description={
              selectedAccount.authMode === "o_auth2_pkce"
                ? "Authenticated via OAuth2 PKCE (tokens stored in Windows Credential Manager)."
                : "Authenticated via TLS App Password (stored in Windows Credential Manager)."
            }
            right={
              <div style={{ display: "flex", gap: 6 }}>
                <SettingsButton size="sm" onClick={handleTest} disabled={testingConn}>
                  <RefreshCw size={12} />
                  <span>{testingConn ? "Testing…" : "Test"}</span>
                </SettingsButton>
                <SettingsButton size="sm" onClick={openServerEditor}>
                  {selectedAccount.authMode === "o_auth2_pkce" ? "Re-Auth / Edit" : "Edit"}
                </SettingsButton>
              </div>
            }
          />
          {connResult && (
            <SettingsRow
              title={connResult.ok ? "Connection healthy" : "Connection check failed"}
              description={connResult.detail}
              right={
                <StatusBadge tone={connResult.ok ? "green" : "red"}>
                  {connResult.ok ? "TLS Verified" : "Error"}
                </StatusBadge>
              }
            />
          )}
          <SettingsRow
            title="Incoming Server"
            right={
              <span style={{ fontSize: 12, fontFamily: "var(--font-mono)", opacity: 0.72 }}>
                {selectedAccount.provider === "resend"
                  ? "Resend REST API (api.resend.com)"
                  : selectedAccount.useGraph
                    ? "Microsoft Graph v1.0 (HTTPS)"
                    : `${selectedAccount.imapHost}:${selectedAccount.imapPort} (${selectedAccount.imapTls})`}
              </span>
            }
          />
          <SettingsRow
            title="Outgoing Server (SMTP)"
            right={
              <span style={{ fontSize: 12, fontFamily: "var(--font-mono)", opacity: 0.72 }}>
                {`${selectedAccount.smtpHost}:${selectedAccount.smtpPort} (${selectedAccount.smtpTls})`}
              </span>
            }
          />
          <SettingsRow
            title="Switch To Shortcut"
            right={
              <kbd
                style={{
                  padding: "2px 8px",
                  borderRadius: 5,
                  fontSize: 11.5,
                  background: "var(--fill-pill, rgba(255,255,255,0.08))",
                  color: "var(--text-secondary)",
                }}
              >
                {`Ctrl+${accIdx + 1}`}
              </kbd>
            }
          />
        </SettingsGroup>

        <SettingsCard>
          <SettingsRow
            title="Remove Account"
            description="Disconnects this account and deletes its local cached messages and credentials from this PC."
            right={
              <SettingsButton
                variant="destructive"
                onClick={() => setConfirmRemoveOpen(true)}
              >
                Remove Account
              </SettingsButton>
            }
          />
        </SettingsCard>

        <SettingsModal
          open={aliasModalOpen}
          title="Add Sending Alias"
          subtitle={`Attach an alternate From identity to ${selectedAccount.email}`}
          onClose={() => setAliasModalOpen(false)}
          footer={
            <>
              <SettingsButton onClick={() => setAliasModalOpen(false)}>Cancel</SettingsButton>
              <SettingsButton variant="accent" onClick={handleAddAlias}>
                Add Alias
              </SettingsButton>
            </>
          }
        >
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>
                Alias Email or Wildcard Domain
              </div>
              <SettingsInput
                placeholder="billing@domain.com or @domain.com"
                value={aliasEmail}
                onChange={(e) => setAliasEmail(e.target.value)}
              />
            </div>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>Display Name</div>
              <SettingsInput
                placeholder={selectedAccount.displayName}
                value={aliasDisplayName}
                onChange={(e) => setAliasDisplayName(e.target.value)}
              />
            </div>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>
                Optional Custom SMTP Host
              </div>
              <SettingsInput
                placeholder="Leave blank to use account SMTP"
                value={aliasSmtpHost}
                onChange={(e) => setAliasSmtpHost(e.target.value)}
              />
            </div>
            <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
              <input
                type="checkbox"
                checked={aliasWildcard}
                onChange={(e) => setAliasWildcard(e.target.checked)}
              />
              Wildcard catch-all domain alias (lets you edit local part in Compose)
            </label>
          </div>
        </SettingsModal>

        <SettingsModal
          open={serverModalOpen}
          title="Server & Credentials"
          subtitle="All connections enforce TLS 1.2+ or STARTTLS. Passwords are saved to Windows Credential Manager."
          onClose={() => setServerModalOpen(false)}
          footer={
            <>
              <SettingsButton onClick={() => setServerModalOpen(false)}>Cancel</SettingsButton>
              <SettingsButton
                variant="accent"
                onClick={async () => {
                  const imapPort = Number(editImapPort);
                  const smtpPort = Number(editSmtpPort);
                  if (!Number.isInteger(imapPort) || imapPort < 1 || imapPort > 65535) {
                    showToast("IMAP port must be between 1 and 65535", "warning");
                    return;
                  }
                  if (!Number.isInteger(smtpPort) || smtpPort < 1 || smtpPort > 65535) {
                    showToast("SMTP port must be between 1 and 65535", "warning");
                    return;
                  }
                  const nextImapHost = editImapHost.trim() || selectedAccount.imapHost;
                  const nextSmtpHost = editSmtpHost.trim() || selectedAccount.smtpHost;
                  const nextUsername = editUsername.trim() || selectedAccount.username;
                  updateAccount(selectedAccount.id, {
                    imapHost: nextImapHost,
                    imapPort,
                    imapTls: editImapTls,
                    smtpHost: nextSmtpHost,
                    smtpPort,
                    smtpTls: editSmtpTls,
                    username: nextUsername,
                  });
                  if (editPassword.trim()) {
                    const res = await testAccountConnection(selectedAccount.id, {
                      imapHost: nextImapHost,
                      imapPort,
                      imapTls: editImapTls,
                      smtpHost: nextSmtpHost,
                      smtpPort,
                      smtpTls: editSmtpTls,
                      username: nextUsername,
                      password: editPassword,
                    });
                    setConnResult(res);
                    setEditPassword("");
                    setServerModalOpen(false);
                    showToast(
                      res.ok
                        ? "Server settings saved & new password verified — re-add account to replace stored vault secret"
                        : `Server settings saved, password check failed: ${res.detail}`,
                      res.ok ? "warning" : "error"
                    );
                    return;
                  }
                  setServerModalOpen(false);
                  showToast("Updated server settings", "success");
                }}
              >
                Save Changes
              </SettingsButton>
            </>
          }
        >
          <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
            {selectedAccount.provider !== "resend" && (
              <div style={{ display: "grid", gridTemplateColumns: "1fr 90px 130px", gap: 8 }}>
                <div>
                  <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>IMAP Host</div>
                  <SettingsInput
                    value={editImapHost}
                    onChange={(e) => setEditImapHost(e.target.value)}
                  />
                </div>
                <div>
                  <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>Port</div>
                  <SettingsInput
                    value={editImapPort}
                    onChange={(e) => setEditImapPort(e.target.value)}
                  />
                </div>
                <div>
                  <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>TLS</div>
                  <SettingsSelect<TlsMode>
                    width="100%"
                    value={editImapTls}
                    options={[
                      { value: "implicit_tls", label: "Implicit TLS" },
                      { value: "start_tls", label: "STARTTLS" },
                    ]}
                    onChange={setEditImapTls}
                  />
                </div>
              </div>
            )}
            <div style={{ display: "grid", gridTemplateColumns: "1fr 90px 130px", gap: 8 }}>
              <div>
                <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>SMTP Host</div>
                <SettingsInput
                  value={editSmtpHost}
                  onChange={(e) => setEditSmtpHost(e.target.value)}
                />
              </div>
              <div>
                <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>Port</div>
                <SettingsInput
                  value={editSmtpPort}
                  onChange={(e) => setEditSmtpPort(e.target.value)}
                />
              </div>
              <div>
                <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>TLS</div>
                <SettingsSelect<TlsMode>
                  width="100%"
                  value={editSmtpTls}
                  options={[
                    { value: "implicit_tls", label: "Implicit TLS" },
                    { value: "start_tls", label: "STARTTLS" },
                  ]}
                  onChange={setEditSmtpTls}
                />
              </div>
            </div>
            <div>
              <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>
                {selectedAccount.provider === "resend" ? "SMTP Username (Resend uses 'resend')" : "Username"}
              </div>
              <SettingsInput
                value={editUsername}
                onChange={(e) => setEditUsername(e.target.value)}
              />
            </div>
            <div>
              <div style={{ fontSize: 11.5, marginBottom: 4, opacity: 0.7 }}>
                {selectedAccount.provider === "resend"
                  ? "New Resend API Key (leave blank to keep existing)"
                  : "New App Password (leave blank to keep existing)"}
              </div>
              <SettingsPasswordInput
                value={editPassword}
                onChange={setEditPassword}
                placeholder={selectedAccount.provider === "resend" ? "re_••••••••••••••••" : "••••••••••••••••"}
              />
            </div>
          </div>
        </SettingsModal>

        <SettingsModal
          open={confirmRemoveOpen}
          title={`Remove ${selectedAccount.email}?`}
          subtitle="Your emails on the mail server will not be deleted. Local cache and stored credentials for this account will be cleared."
          onClose={() => setConfirmRemoveOpen(false)}
          footer={
            <>
              <SettingsButton onClick={() => setConfirmRemoveOpen(false)}>Cancel</SettingsButton>
              <SettingsButton
                variant="destructive"
                onClick={() => {
                  removeAccount(selectedAccount.id);
                  setConfirmRemoveOpen(false);
                  navigate("accounts");
                }}
              >
                Remove Account
              </SettingsButton>
            </>
          }
        >
          <div style={{ fontSize: 12.5, color: "var(--text-secondary)", lineHeight: 1.5 }}>
            Any learned AI Memory entries associated with this account will also be removed locally.
          </div>
        </SettingsModal>
      </>
    );
  }

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup
        title={`Connected Accounts (${accounts.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={openAddAccount}>
            <Plus size={13} />
            <span>Add Account</span>
          </SettingsButton>
        }
        footnote="Click any account to configure signatures, aliases, calendar sync, or re-authenticate."
      >
        {accounts.length === 0 ? (
          <SettingsRow
            title="No email accounts yet"
            description="Connect Gmail, Outlook, iCloud, Fastmail, Zoho, Yahoo, AOL, or any IMAP/SMTP server directly."
            right={
              <SettingsButton variant="accent" onClick={openAddAccount}>
                Add Account
              </SettingsButton>
            }
          />
        ) : (
          accounts.map((acc, idx) => {
            const bg = hashAccountColor(acc.email, acc.colorIndex);
            const statusTone =
              acc.syncState.status === "auth_error" || acc.syncState.status === "error"
                ? "red"
                : acc.syncState.status === "syncing"
                ? "blue"
                : acc.syncState.status === "offline"
                ? "orange"
                : "green";
            return (
              <SettingsRow
                key={acc.id}
                onClick={() => navigate("accounts", acc.id)}
                chevron
                icon={
                  <div
                    style={{
                      width: 24,
                      height: 24,
                      borderRadius: 6,
                      background: bg,
                      color: "#FFF",
                      fontSize: 10.5,
                      fontWeight: 700,
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                    }}
                  >
                    {getInitials(acc.displayName || acc.email)}
                  </div>
                }
                iconTint={bg}
                title={acc.accountName || acc.displayName || acc.email}
                description={`${acc.email} · ${acc.provider} · ${acc.aliases.length} alias${
                  acc.aliases.length === 1 ? "" : "es"
                }`}
                right={
                  <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                    <StatusBadge tone={statusTone}>
                      {acc.syncState.status === "auth_error"
                        ? "Auth Error"
                        : acc.syncState.status.charAt(0).toUpperCase() +
                          acc.syncState.status.slice(1)}
                    </StatusBadge>
                    <kbd
                      style={{
                        padding: "2px 6px",
                        borderRadius: 5,
                        fontSize: 11,
                        background: "var(--fill-pill, rgba(255,255,255,0.08))",
                        color: "var(--text-secondary)",
                      }}
                    >
                      {`Ctrl+${idx + 1}`}
                    </kbd>
                  </div>
                }
              />
            );
          })
        )}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 3. WORKSPACES
// ===========================================================================

export const WorkspacesPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    workspaces,
    accounts,
    saveWorkspace,
    deleteWorkspace,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.workspaces;

  const [editing, setEditing] = useState<Workspace | null>(null);
  const sortedWorkspaces = [...workspaces].sort((a, b) => a.sortOrder - b.sortOrder);

  const moveWorkspace = (idx: number, dir: -1 | 1) => {
    const target = idx + dir;
    if (target < 0 || target >= sortedWorkspaces.length) return;
    const reordered = [...sortedWorkspaces];
    [reordered[idx], reordered[target]] = [reordered[target], reordered[idx]];
    reordered.forEach((ws, order) => {
      if (ws.sortOrder !== order) {
        saveWorkspace({ ...ws, sortOrder: order });
      }
    });
  };

  const openNewWorkspace = () => {
    setEditing({
      id: `ws-${Date.now()}`,
      name: "",
      icon: "💼",
      colorHex: AVATAR_PALETTE[workspaces.length % AVATAR_PALETTE.length],
      accountIds: accounts.slice(0, 1).map((a) => a.id),
      focusMode: false,
      showUnreadCount: true,
      sortOrder: workspaces.length,
    });
  };

  const handleSave = () => {
    if (!editing || !editing.name.trim()) return;
    saveWorkspace({ ...editing, name: editing.name.trim() });
    setEditing(null);
    showToast(`Saved workspace "${editing.name.trim()}"`, "success");
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="All Accounts">
        <SettingsRow
          iconTint="blue"
          iconName="layers"
          title="Show unread count on All Accounts tab"
          description="Shortcut Alt+0 switches back to All Accounts at any time."
          right={
            <SettingsToggle
              checked={settings.workspaces.allAccountsShowUnread}
              onChange={(allAccountsShowUnread) =>
                patchSettings("workspaces", { allAccountsShowUnread })
              }
            />
          }
        />
        <SettingsRow
          iconTint="indigo"
          icon={<EyeOff size={14} color="#FFF" />}
          title="Enable Workspace Focus Mode"
          description="Suppress desktop alerts and badges from accounts outside your active workspace."
          right={
            <SettingsToggle
              checked={settings.workspaces.workspaceFocusEnabled}
              onChange={(workspaceFocusEnabled) =>
                patchSettings("workspaces", { workspaceFocusEnabled })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title={`Your Workspaces (${workspaces.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={openNewWorkspace}>
            <Plus size={13} />
            <span>New Workspace</span>
          </SettingsButton>
        }
      >
        {sortedWorkspaces.length === 0 ? (
          <SettingsRow
            title="No workspaces yet"
            description="Create a workspace like Work, Personal, or Side Projects to group accounts cleanly."
            right={
              <SettingsButton onClick={openNewWorkspace}>Create Workspace</SettingsButton>
            }
          />
        ) : (
          sortedWorkspaces.map((ws, idx) => (
            <SettingsRow
              key={ws.id}
              iconTint={ws.colorHex}
              icon={<span style={{ fontSize: 13 }}>{ws.icon}</span>}
              title={
                <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <span>{ws.name}</span>
                  {ws.focusMode && (
                    <StatusBadge tone="purple">
                      <EyeOff size={10} /> Focus
                    </StatusBadge>
                  )}
                </span>
              }
              description={`${ws.accountIds.length} account${
                ws.accountIds.length === 1 ? "" : "s"
              } · Alt+${idx + 1}`}
              right={
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <SettingsToggle
                    ariaLabel={`Show unread count for ${ws.name}`}
                    checked={ws.showUnreadCount}
                    onChange={(showUnreadCount) =>
                      saveWorkspace({ ...ws, showUnreadCount })
                    }
                  />
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    disabled={idx === 0}
                    onClick={() => moveWorkspace(idx, -1)}
                    aria-label="Move workspace up"
                  >
                    <ArrowUp size={13} />
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    disabled={idx === sortedWorkspaces.length - 1}
                    onClick={() => moveWorkspace(idx, 1)}
                    aria-label="Move workspace down"
                  >
                    <ArrowDown size={13} />
                  </SettingsButton>
                  <SettingsButton size="sm" onClick={() => setEditing({ ...ws })}>
                    Edit
                  </SettingsButton>
                </div>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsModal
        open={Boolean(editing)}
        title={
          editing && workspaces.some((w) => w.id === editing.id)
            ? `Edit ${editing.name}`
            : "New Workspace"
        }
        subtitle="Pick an icon, accent color, member accounts, and optional Focus Mode."
        width={480}
        onClose={() => setEditing(null)}
        footer={
          <>
            {editing && workspaces.some((w) => w.id === editing.id) && (
              <SettingsButton
                variant="destructive"
                style={{ marginRight: "auto" }}
                onClick={() => {
                  deleteWorkspace(editing.id);
                  setEditing(null);
                  showToast("Workspace removed", "info");
                }}
              >
                Delete
              </SettingsButton>
            )}
            <SettingsButton onClick={() => setEditing(null)}>Cancel</SettingsButton>
            <SettingsButton
              variant="accent"
              disabled={!editing?.name.trim()}
              onClick={handleSave}
            >
              Save Workspace
            </SettingsButton>
          </>
        }
      >
        {editing && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>Name</div>
              <SettingsInput
                placeholder="e.g. Work, Personal, Studio"
                value={editing.name}
                onChange={(e) => setEditing({ ...editing, name: e.target.value })}
              />
            </div>

            <div>
              <div style={{ fontSize: 12, marginBottom: 6, opacity: 0.75 }}>Icon</div>
              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(10, 1fr)",
                  gap: 4,
                }}
              >
                {WORKSPACE_EMOJI_CHOICES.map((em) => (
                  <button
                    key={em}
                    type="button"
                    onClick={() => setEditing({ ...editing, icon: em })}
                    style={{
                      height: 30,
                      borderRadius: 7,
                      border:
                        editing.icon === em
                          ? `1.5px solid ${editing.colorHex}`
                          : "1px solid transparent",
                      background:
                        editing.icon === em
                          ? `${editing.colorHex}28`
                          : "var(--fill-pill, rgba(255,255,255,0.05))",
                      cursor: "pointer",
                      fontSize: 15,
                    }}
                  >
                    {em}
                  </button>
                ))}
              </div>
            </div>

            <div>
              <div style={{ fontSize: 12, marginBottom: 6, opacity: 0.75 }}>Color Tint</div>
              <div style={{ display: "flex", gap: 8 }}>
                {AVATAR_PALETTE.map((hex) => (
                  <button
                    key={hex}
                    type="button"
                    onClick={() => setEditing({ ...editing, colorHex: hex })}
                    style={{
                      width: 22,
                      height: 22,
                      borderRadius: "50%",
                      background: hex,
                      border: "none",
                      boxShadow:
                        editing.colorHex === hex
                          ? "0 0 0 2px var(--surface-sheet, #1E1E1E), 0 0 0 3.5px var(--text-primary, #FFFFFF)"
                          : "none",
                      cursor: "pointer",
                    }}
                  />
                ))}
              </div>
            </div>

            <div>
              <div style={{ fontSize: 12, marginBottom: 6, opacity: 0.75 }}>
                Included Accounts
              </div>
              <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                {accounts.map((acc) => {
                  const checked = editing.accountIds.includes(acc.id);
                  return (
                    <label
                      key={acc.id}
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: 8,
                        padding: "6px 10px",
                        borderRadius: 8,
                        background: "var(--fill-hover, rgba(255,255,255,0.04))",
                        fontSize: 12.5,
                        cursor: "pointer",
                      }}
                    >
                      <input
                        type="checkbox"
                        checked={checked}
                        onChange={(e) => {
                          const nextIds = e.target.checked
                            ? [...editing.accountIds, acc.id]
                            : editing.accountIds.filter((id) => id !== acc.id);
                          setEditing({ ...editing, accountIds: nextIds });
                        }}
                      />
                      <span>{acc.accountName || acc.email}</span>
                      <span style={{ opacity: 0.55, marginLeft: "auto", fontSize: 11.5 }}>
                        {acc.email}
                      </span>
                    </label>
                  );
                })}
              </div>
            </div>

            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                padding: "8px 10px",
                borderRadius: 8,
                background: "rgba(255,255,255,0.04)",
              }}
            >
              <div>
                <div style={{ fontSize: 13, fontWeight: 500 }}>Focus Mode</div>
                <div style={{ fontSize: 11.5, opacity: 0.6 }}>
                  Hide alerts from accounts outside this workspace when active.
                </div>
              </div>
              <SettingsToggle
                checked={editing.focusMode}
                onChange={(focusMode) => setEditing({ ...editing, focusMode })}
              />
            </div>
          </div>
        )}
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 4. CALENDAR
// ===========================================================================

const COMMON_TIMEZONES = [
  { iana: "UTC", label: "UTC" },
  { iana: "America/New_York", label: "New York (EST/EDT)" },
  { iana: "America/Chicago", label: "Chicago (CST/CDT)" },
  { iana: "America/Denver", label: "Denver (MST/MDT)" },
  { iana: "America/Los_Angeles", label: "San Francisco (PST/PDT)" },
  { iana: "Europe/London", label: "London (GMT/BST)" },
  { iana: "Europe/Berlin", label: "Berlin (CET/CEST)" },
  { iana: "Europe/Paris", label: "Paris (CET/CEST)" },
  { iana: "Asia/Dubai", label: "Dubai (GST)" },
  { iana: "Asia/Kolkata", label: "Bengaluru (IST)" },
  { iana: "Asia/Singapore", label: "Singapore (SGT)" },
  { iana: "Asia/Tokyo", label: "Tokyo (JST)" },
  { iana: "Australia/Sydney", label: "Sydney (AEST/AEDT)" },
];

export const CalendarSettingsPanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.calendar;
  const cal = settings.calendar;
  const [selectedTz, setSelectedTz] = useState(COMMON_TIMEZONES[0].iana);

  const addTz = () => {
    if (cal.extraTimeZones.some((z) => z.ianaZone === selectedTz)) {
      showToast("That time zone is already added", "warning");
      return;
    }
    const found = COMMON_TIMEZONES.find((t) => t.iana === selectedTz);
    const shortLabel = found ? found.label.split(" ")[0] : selectedTz;
    patchSettings("calendar", {
      extraTimeZones: [
        ...cal.extraTimeZones,
        {
          id: `tz-${Date.now()}`,
          ianaZone: selectedTz,
          label: shortLabel,
          sortOrder: cal.extraTimeZones.length,
        },
      ],
    });
    showToast(`Added ${shortLabel} time zone`, "success");
  };

  const moveTz = (index: number, dir: -1 | 1) => {
    const next = [...cal.extraTimeZones];
    const target = index + dir;
    if (target < 0 || target >= next.length) return;
    [next[index], next[target]] = [next[target], next[index]];
    patchSettings("calendar", {
      extraTimeZones: next.map((z, i) => ({ ...z, sortOrder: i })),
    });
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="View & Display">
        <SettingsRow
          iconTint="red"
          iconName="calendar"
          title="Default calendar view"
          right={
            <SettingsSelect<CalendarViewMode>
              width={168}
              value={cal.defaultView}
              options={[
                { value: "day", label: "Day" },
                { value: "week", label: "Week" },
                { value: "month", label: "Month" },
                { value: "year", label: "Year" },
                { value: "custom_days", label: "Custom Multi-Day" },
              ]}
              onChange={(defaultView) => patchSettings("calendar", { defaultView })}
            />
          }
        />
        {cal.defaultView === "custom_days" && (
          <SettingsRow
            title="Custom day count"
            description="Show 2 to 9 consecutive days side by side."
            right={
              <SettingsSelect
                width={120}
                value={String(cal.customDayCount)}
                options={[2, 3, 4, 5, 6, 7, 8, 9].map((n) => ({
                  value: String(n),
                  label: `${n} days`,
                }))}
                onChange={(v) => patchSettings("calendar", { customDayCount: Number(v) })}
              />
            }
          />
        )}
        <SettingsRow
          title="Show weekends"
          description="Toggle Saturday and Sunday columns (shortcut Ctrl+Shift+E in Calendar)."
          right={
            <SettingsToggle
              checked={cal.showWeekends}
              onChange={(showWeekends) => patchSettings("calendar", { showWeekends })}
            />
          }
        />
        <SettingsRow
          title="Show declined events"
          description="Keep declined invitations visible at 50% opacity."
          right={
            <SettingsToggle
              checked={cal.showDeclined}
              onChange={(showDeclined) => patchSettings("calendar", { showDeclined })}
            />
          }
        />
        <SettingsRow
          title="Show week numbers"
          description="Display ISO week numbers in the mini-calendar and Month view."
          right={
            <SettingsToggle
              checked={cal.showWeekNumbers}
              onChange={(showWeekNumbers) => patchSettings("calendar", { showWeekNumbers })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Reminders & Inline Invites">
        <SettingsRow
          iconTint="orange"
          icon={<Clock size={14} color="#FFF" />}
          title="Event reminders"
          description="Notify before upcoming meetings across Google, Outlook, and Local calendars."
          right={
            <SettingsSelect
              width={168}
              value={cal.eventReminderMinutes === null ? "off" : String(cal.eventReminderMinutes)}
              options={[
                { value: "off", label: "Off" },
                { value: "5", label: "5 minutes before" },
                { value: "10", label: "10 minutes before" },
                { value: "15", label: "15 minutes before" },
                { value: "30", label: "30 minutes before" },
                { value: "60", label: "1 hour before" },
              ]}
              onChange={(v) => {
                const mins = v === "off" ? null : Number(v);
                patchSettings("calendar", { eventReminderMinutes: mins });
                patchSettings("notifications", { eventReminderMinutes: mins });
              }}
            />
          }
        />
        <SettingsRow
          iconTint="blue"
          icon={<Check size={14} color="#FFF" />}
          title="Inline .ics Invite Parsing"
          description="Automatically parses RFC 5545 calendar invitations inside incoming emails for 1-click Accept/Maybe/Decline."
          right={<StatusBadge tone="green">Active</StatusBadge>}
        />
      </SettingsGroup>

      <SettingsGroup
        title="Extra Time Zones"
        footnote="Displayed as 54px companion hour columns beside your primary Day and Week timeline."
      >
        {cal.extraTimeZones.map((tz, idx) => (
          <SettingsRow
            key={tz.id}
            iconTint="cyan"
            icon={<Globe size={14} color="#FFF" />}
            title={
              <SettingsInput
                width={160}
                value={tz.label}
                aria-label={`Label for ${tz.ianaZone}`}
                onChange={(e) => {
                  const next = cal.extraTimeZones.map((item) =>
                    item.id === tz.id ? { ...item, label: e.target.value } : item
                  );
                  patchSettings("calendar", { extraTimeZones: next });
                }}
              />
            }
            description={tz.ianaZone}
            right={
              <div style={{ display: "flex", gap: 4 }}>
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Move ${tz.label} up`}
                  disabled={idx === 0}
                  onClick={() => moveTz(idx, -1)}
                >
                  <ArrowUp size={13} />
                </SettingsButton>
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Move ${tz.label} down`}
                  disabled={idx === cal.extraTimeZones.length - 1}
                  onClick={() => moveTz(idx, 1)}
                >
                  <ArrowDown size={13} />
                </SettingsButton>
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Remove ${tz.label}`}
                  onClick={() => {
                    patchSettings("calendar", {
                      extraTimeZones: cal.extraTimeZones.filter((x) => x.id !== tz.id),
                    });
                    showToast(`Removed ${tz.label} time zone`, "info");
                  }}
                >
                  <Trash2 size={13} color="#FF453A" />
                </SettingsButton>
              </div>
            }
          />
        ))}
        <SettingsRow
          title="Add Time Zone"
          right={
            <div style={{ display: "flex", gap: 8 }}>
              <SettingsSelect
                width={200}
                value={selectedTz}
                options={COMMON_TIMEZONES.map((t) => ({
                  value: t.iana,
                  label: t.label,
                }))}
                onChange={setSelectedTz}
              />
              <SettingsButton variant="accent" onClick={addTz}>
                <Plus size={13} />
                <span>Add</span>
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 5. NOTIFICATIONS
// ===========================================================================

export const NotificationsPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    accounts,
    navigate,
    sendTestNotification,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.notifications;
  const notif = settings.notifications;
  const isPaused = Boolean(notif.pausedUntil && notif.pausedUntil > Date.now());
  const [sendingTest, setSendingTest] = useState(false);

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Desktop Alerts">
        <SettingsRow
          iconTint="red"
          icon={<Bell size={14} color="#FFF" />}
          title="New mail alerts"
          description="Show native Windows 11 interactive notifications with inline Quick Reply."
          right={
            <SettingsToggle
              checked={notif.enabled}
              onChange={(enabled) => patchSettings("notifications", { enabled })}
            />
          }
        />
        <SettingsRow
          iconTint="orange"
          icon={<Volume2 size={14} color="#FFF" />}
          title="Notification sound"
          description="Play a subtle system chime when new priority mail arrives."
          right={
            <SettingsToggle
              checked={notif.soundEnabled}
              onChange={(soundEnabled) => patchSettings("notifications", { soundEnabled })}
            />
          }
        />
        <SettingsRow
          iconTint="purple"
          icon={<BellOff size={14} color="#FFF" />}
          title="Pause alerts"
          description={
            isPaused && notif.pausedUntil
              ? `Alerts paused until ${new Date(notif.pausedUntil).toLocaleTimeString([], {
                  hour: "2-digit",
                  minute: "2-digit",
                })}`
              : "Temporarily silence incoming mail notifications."
          }
          right={
            isPaused ? (
              <SettingsButton
                variant="accent"
                onClick={() => {
                  patchSettings("notifications", { pausedUntil: null });
                  showToast("Notifications resumed", "success");
                }}
              >
                Resume
              </SettingsButton>
            ) : (
              <div style={{ display: "flex", gap: 6 }}>
                <SettingsButton
                  size="sm"
                  onClick={() => {
                    patchSettings("notifications", {
                      pausedUntil: Date.now() + 60 * 60 * 1000,
                    });
                    showToast("Notifications paused for 1 hour", "info");
                  }}
                >
                  Pause 1 Hour
                </SettingsButton>
                <SettingsButton
                  size="sm"
                  onClick={() => {
                    const tmr = new Date();
                    tmr.setDate(tmr.getDate() + 1);
                    tmr.setHours(8, 0, 0, 0);
                    patchSettings("notifications", { pausedUntil: tmr.getTime() });
                    showToast("Paused until tomorrow 8:00 AM", "info");
                  }}
                >
                  Until Tomorrow
                </SettingsButton>
              </div>
            )
          }
        />
        <SettingsRow
          title="Collapse burst arrivals"
          description="Combine into one summary toast when more than this many emails arrive together."
          right={
            <SettingsSelect
              width={140}
              value={String(notif.burstCollapseThreshold)}
              options={[
                { value: "2", label: "More than 2" },
                { value: "3", label: "More than 3" },
                { value: "5", label: "More than 5" },
                { value: "10", label: "More than 10" },
              ]}
              onChange={(v) =>
                patchSettings("notifications", { burstCollapseThreshold: Number(v) })
              }
            />
          }
        />
        <SettingsRow
          iconTint="orange"
          icon={<Clock size={14} color="#FFF" />}
          title="Event reminders"
          right={
            <SettingsSelect
              width={168}
              value={notif.eventReminderMinutes === null ? "off" : String(notif.eventReminderMinutes)}
              options={[
                { value: "off", label: "Off" },
                { value: "5", label: "5 minutes before" },
                { value: "10", label: "10 minutes before" },
                { value: "15", label: "15 minutes before" },
                { value: "30", label: "30 minutes before" },
                { value: "60", label: "1 hour before" },
              ]}
              onChange={(v) => {
                const mins = v === "off" ? null : Number(v);
                patchSettings("notifications", { eventReminderMinutes: mins });
                patchSettings("calendar", { eventReminderMinutes: mins });
              }}
            />
          }
        />
        <SettingsRow
          title="Test notification"
          description="Send a sample alert to verify Windows notification delivery."
          right={
            <SettingsButton
              disabled={sendingTest}
              onClick={async () => {
                setSendingTest(true);
                try {
                  await sendTestNotification();
                  showToast("Poolb Mail: Sample notification delivered", "success");
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : "Could not deliver test notification",
                    "error"
                  );
                } finally {
                  setSendingTest(false);
                }
              }}
            >
              {sendingTest ? "Sending…" : "Send Test"}
            </SettingsButton>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Per-Account Alert Rules">
        {accounts.map((acc) => (
          <SettingsRow
            key={acc.id}
            onClick={() => navigate("accounts", acc.id)}
            chevron
            title={acc.accountName || acc.email}
            description={acc.email}
            right={
              <StatusBadge
                tone={
                  acc.notificationMode === "off"
                    ? "gray"
                    : acc.notificationMode === "important"
                    ? "orange"
                    : "green"
                }
              >
                {acc.notificationMode === "all"
                  ? "All Mail"
                  : acc.notificationMode === "important"
                  ? "VIP / Important"
                  : "Off"}
              </StatusBadge>
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 6. NOTCH ACTIONS
// ===========================================================================

const NOTCH_ACTION_OPTIONS: Array<{ value: NotchAction; label: string }> = [
  { value: "archive", label: "Archive" },
  { value: "mark_read", label: "Mark Read" },
  { value: "delete", label: "Delete" },
  { value: "star", label: "Star" },
  { value: "snooze", label: "Snooze" },
  { value: "reply", label: "Quick Reply" },
  { value: "junk", label: "Mark Junk" },
  { value: "none", label: "None" },
];

export const NotchActionsPanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.notch_actions;
  const notch = settings.notchActions;

  const setSlot = (idx: 0 | 1 | 2, action: NotchAction) => {
    const next: [NotchAction, NotchAction, NotchAction] = [...notch.actionSlots];
    next[idx] = action;
    patchSettings("notchActions", { actionSlots: next });
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      {/* Interactive live Notch HUD Preview */}
      <SettingsCard padding="14px">
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            gap: 10,
            padding: "8px 0 4px",
          }}
        >
          <div
            style={{
              width: "100%",
              maxWidth: 420,
              borderRadius: 18,
              background: "#121214",
              border: "1px solid rgba(255,255,255,0.12)",
              boxShadow: "0 12px 30px rgba(0,0,0,0.45)",
              padding: "10px 14px",
              opacity: notch.enabled ? 1 : 0.45,
              transition: "opacity 160ms ease",
            }}
          >
            <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
              <div
                style={{
                  width: 30,
                  height: 30,
                  borderRadius: "50%",
                  background: "linear-gradient(180deg, #40C8E0, #0A84FF)",
                  color: "#FFF",
                  fontSize: 11,
                  fontWeight: 700,
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "center",
                }}
              >
                AR
              </div>
              <div style={{ minWidth: 0, flex: 1 }}>
                <div style={{ fontSize: 12.5, fontWeight: 600, color: "#FFF" }}>
                  Alex Rivera
                </div>
                <div
                  style={{
                    fontSize: 11.5,
                    color: "rgba(255,255,255,0.55)",
                    whiteSpace: "nowrap",
                    overflow: "hidden",
                    textOverflow: "ellipsis",
                  }}
                >
                  Q3 Release Checklist — ready for sign-off?
                </div>
              </div>
            </div>
            <div style={{ display: "flex", gap: 6, marginTop: 10 }}>
              {notch.actionSlots
                .filter((a) => a !== "none")
                .map((slot, i) => (
                  <span
                    key={`${slot}-${i}`}
                    style={{
                      flex: 1,
                      textAlign: "center",
                      padding: "5px 8px",
                      borderRadius: 9,
                      fontSize: 11.5,
                      fontWeight: 600,
                      background: "rgba(255,255,255,0.09)",
                      color: "#FFF",
                    }}
                  >
                    {NOTCH_ACTION_OPTIONS.find((o) => o.value === slot)?.label ?? slot}
                  </span>
                ))}
            </div>
          </div>
          <SettingsButton
            size="sm"
            onClick={() => {
              if (isTauriRuntime()) {
                void import("@tauri-apps/api/core")
                  .then(({ invoke }) =>
                    invoke("preview_notch_hud", {
                      title: "Alex Rivera",
                      subtitle: "Q3 Release Checklist — ready for sign-off?",
                      otpCode: null,
                    })
                  )
                  .catch(() => {});
              } else {
                useAppStore.getState().handleBackendEvent({
                  event: "notch_event",
                  payload: {
                    id: `preview-${Date.now()}`,
                    title: "Alex Rivera",
                    subtitle: "Q3 Release Checklist — ready for sign-off?",
                    otpCode: null,
                    messageId: null,
                    actions: notch.actionSlots.filter((a) => a !== "none"),
                  },
                });
              }
              showToast("Notch HUD preview shown at top of screen", "info");
            }}
          >
            Show Preview
          </SettingsButton>
        </div>
      </SettingsCard>

      <SettingsGroup title="Quick Actions">
        <SettingsRow
          iconTint="indigo"
          iconName="panel-top"
          title="Enable Notch HUD & Quick Actions"
          description="Slide-down top-of-screen notification pill and Windows toast action buttons."
          right={
            <SettingsToggle
              checked={notch.enabled}
              onChange={(enabled) => patchSettings("notchActions", { enabled })}
            />
          }
        />
        <SettingsRow
          title="Buttons that fit the email"
          description="Automatically adapt buttons (for example, Archive on newsletters or Copy Code on OTP emails)."
          right={
            <SettingsToggle
              checked={notch.fitToEmail}
              onChange={(fitToEmail) => patchSettings("notchActions", { fitToEmail })}
            />
          }
        />
        {([0, 1, 2] as const).map((idx) => (
          <SettingsRow
            key={idx}
            title={`Quick Action Button ${idx + 1}`}
            right={
              <SettingsSelect<NotchAction>
                width={156}
                value={notch.actionSlots[idx]}
                options={NOTCH_ACTION_OPTIONS}
                onChange={(v) => setSlot(idx, v)}
              />
            }
          />
        ))}
        <SettingsRow
          title="Restore default buttons"
          right={
            <SettingsButton
              size="sm"
              onClick={() => {
                patchSettings("notchActions", {
                  actionSlots: ["archive", "mark_read", "delete"],
                });
                showToast("Restored default Notch actions", "info");
              }}
            >
              Restore Defaults
            </SettingsButton>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="When to Stay Quiet">
        <SettingsRow
          title="Buttons only on important mail"
          right={
            <SettingsToggle
              checked={notch.importantOnly}
              onChange={(importantOnly) =>
                patchSettings("notchActions", { importantOnly })
              }
            />
          }
        />
        <SettingsRow
          title="In Do Not Disturb / Focus Assist"
          right={
            <SettingsToggle
              checked={notch.quietInDnd}
              onChange={(quietInDnd) => patchSettings("notchActions", { quietInDnd })}
            />
          }
        />
        <SettingsRow
          title="While presenting or projecting"
          right={
            <SettingsToggle
              checked={notch.quietWhilePresenting}
              onChange={(quietWhilePresenting) =>
                patchSettings("notchActions", { quietWhilePresenting })
              }
            />
          }
        />
        <SettingsRow
          title="Over a full-screen app or game"
          right={
            <SettingsToggle
              checked={notch.quietOverFullscreen}
              onChange={(quietOverFullscreen) =>
                patchSettings("notchActions", { quietOverFullscreen })
              }
            />
          }
        />
        <SettingsRow
          title="On a call (microphone or camera active)"
          description="Detects active mic or webcam sessions via Windows CapabilityAccessManager."
          right={
            <SettingsToggle
              checked={notch.quietOnCall}
              onChange={(quietOnCall) => patchSettings("notchActions", { quietOnCall })}
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 7. MENU BAR (SYSTEM TRAY)
// ===========================================================================

export const MenuBarPanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.menu_bar;
  const bar = settings.menuBar;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Windows System Tray">
        <SettingsRow
          iconTint="blue"
          iconName="app-window"
          title="Show in the notification area"
          description="Display the Poolb Mail icon in the Windows system tray."
          right={
            <SettingsToggle
              checked={bar.showInTray}
              onChange={(showInTray) => patchSettings("menuBar", { showInTray })}
            />
          }
        />
        <SettingsRow
          title="Minimize to tray on close"
          description="Keep syncing and receiving notifications when you close the main window."
          right={
            <SettingsToggle
              checked={bar.minimizeToTrayOnClose}
              onChange={(minimizeToTrayOnClose) =>
                patchSettings("menuBar", { minimizeToTrayOnClose })
              }
            />
          }
        />
        <SettingsRow
          title="Tray Icon Style"
          right={
            <SettingsSelect<TrayIconStyle>
              width={185}
              value={bar.iconStyle}
              options={[
                { value: "color_app_icon", label: "Color App Icon" },
                { value: "monochrome_envelope", label: "Monochrome Envelope" },
              ]}
              onChange={(iconStyle) => patchSettings("menuBar", { iconStyle })}
            />
          }
        />
        <SettingsRow
          title="Number on the icon"
          right={
            <SettingsSelect<TrayBadgeMode>
              width={165}
              value={bar.badgeMode}
              options={[
                { value: "all_unread", label: "All Unread" },
                { value: "important_only", label: "Important Only" },
                { value: "off", label: "Off" },
              ]}
              onChange={(badgeMode) => patchSettings("menuBar", { badgeMode })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Quick Unread Popup">
        <SettingsRow
          title="Global Keyboard Shortcut"
          description="Open the tray unread quick-list from any Windows app."
          right={
            <SettingsSelect
              width={165}
              value={bar.globalHotkey ?? "off"}
              options={[
                { value: "Ctrl+Alt+P", label: "Ctrl+Alt+P" },
                { value: "Ctrl+Alt+M", label: "Ctrl+Alt+M" },
                { value: "Ctrl+Alt+Shift+P", label: "Ctrl+Alt+Shift+P" },
                { value: "Ctrl+Alt+Shift+M", label: "Ctrl+Alt+Shift+M" },
                { value: "off", label: "Off" },
              ]}
              onChange={(v) => {
                patchSettings("menuBar", { globalHotkey: v === "off" ? null : v });
                showToast(
                  v === "off" ? "Tray global hotkey disabled" : `Tray hotkey set to ${v}`,
                  "success"
                );
              }}
            />
          }
        />
        <SettingsRow
          title="Emails listed"
          right={
            <SettingsSelect
              width={120}
              value={String(bar.emailsListed)}
              options={[5, 8, 12, 20].map((n) => ({
                value: String(n),
                label: `${n} emails`,
              }))}
              onChange={(v) => patchSettings("menuBar", { emailsListed: Number(v) })}
            />
          }
        />
        <SettingsRow
          title="Waiting on you first"
          description='Group human emails in "Waiting on you" above newsletters and automated updates.'
          right={
            <SettingsToggle
              checked={bar.waitingOnYouFirst}
              onChange={(waitingOnYouFirst) =>
                patchSettings("menuBar", { waitingOnYouFirst })
              }
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 8. SECURITY
// ===========================================================================

export const SecurityPanel: React.FC = () => {
  const { settings, patchSettings, clearAccountCache, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.security;
  const sec = settings.security;
  const [newSender, setNewSender] = useState("");
  const [clearing, setClearing] = useState(false);

  const addTrustedSender = () => {
    const clean = newSender.trim().toLowerCase();
    if (!clean || /\s/.test(clean)) {
      showToast("Enter a valid sender email or domain", "warning");
      return;
    }
    if (sec.trustedImageSenders.includes(clean)) {
      showToast(`${clean} is already trusted`, "warning");
      return;
    }
    patchSettings("security", {
      trustedImageSenders: [...sec.trustedImageSenders, clean],
    });
    setNewSender("");
    showToast(`Trusted remote images from ${clean}`, "success");
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup
        title="Remote Images & Tracker Shield"
        footnote="When remote images are loaded, Poolb Mail fetches them via its Rust SSRF-safe poolb-proxy:// protocol with Referer and cookies stripped."
      >
        <SettingsRow
          iconTint="teal"
          icon={<Shield size={14} color="#FFF" />}
          title="Load remote images in emails"
          description="On by default via SSRF-safe proxy while tracking pixels stay blocked. Turn off to block remote images."
          right={
            <SettingsToggle
              checked={sec.alwaysLoadRemoteImages}
              onChange={(alwaysLoadRemoteImages) =>
                patchSettings("security", { alwaysLoadRemoteImages })
              }
            />
          }
        />
        <SettingsRow
          title="Always load images from contacts"
          description="Automatically load proxied remote images for addresses in your Contacts."
          right={
            <SettingsToggle
              checked={sec.alwaysLoadImagesFromContacts}
              onChange={(alwaysLoadImagesFromContacts) =>
                patchSettings("security", { alwaysLoadImagesFromContacts })
              }
            />
          }
        />
        <SettingsRow
          iconTint="green"
          icon={<ShieldCheck size={14} color="#FFF" />}
          title="Block tracking pixels"
          description="Strip 1×1 beacons, hidden spy pixels, and known email analytics domains even when images are enabled."
          right={
            <SettingsToggle
              checked={sec.blockTrackingPixels}
              onChange={(blockTrackingPixels) =>
                patchSettings("security", { blockTrackingPixels })
              }
            />
          }
        />
        <SettingsRow
          title="Strip URL tracking parameters"
          description="Remove utm_*, fbclid, gclid, and mc_eid parameters before opening links."
          right={
            <SettingsToggle
              checked={sec.stripUrlTrackingParams}
              onChange={(stripUrlTrackingParams) =>
                patchSettings("security", { stripUrlTrackingParams })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Phishing, Auth & SSRF Guards">
        <SettingsRow
          iconTint="orange"
          icon={<AlertTriangle size={14} color="#FFF" />}
          title="Phishing link warnings"
          description="Warn when visible link text disagrees with the actual destination or uses suspicious Punycode."
          right={
            <SettingsToggle
              checked={sec.phishingLinkWarnings}
              onChange={(phishingLinkWarnings) =>
                patchSettings("security", { phishingLinkWarnings })
              }
            />
          }
        />
        <SettingsRow
          title="SPF / DKIM / DMARC Verification"
          description="Displays sender authentication badges in the reader header via Rust mail-auth."
          right={<StatusBadge tone="green">Verified Locally</StatusBadge>}
        />
        <SettingsRow
          title="Fetch web page titles for Bookmarks"
          description="Opt-in SSRF-guarded fetcher blocking loopback, private LAN, and link-local IP ranges."
          right={
            <SettingsToggle
              checked={sec.fetchBookmarkTitles}
              onChange={(fetchBookmarkTitles) =>
                patchSettings("security", { fetchBookmarkTitles })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Trusted Image Senders">
        <SettingsRow
          title="Allow remote images from sender or domain"
          right={
            <div style={{ display: "flex", gap: 6 }}>
              <SettingsInput
                width={200}
                placeholder="sender@example.com"
                value={newSender}
                onChange={(e) => setNewSender(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && addTrustedSender()}
              />
              <SettingsButton onClick={addTrustedSender}>Add</SettingsButton>
            </div>
          }
        />
        {sec.trustedImageSenders.map((sender) => (
          <SettingsRow
            key={sender}
            title={sender}
            right={
              <SettingsButton
                size="sm"
                variant="ghost"
                aria-label={`Remove ${sender}`}
                onClick={() => {
                  patchSettings("security", {
                    trustedImageSenders: sec.trustedImageSenders.filter((s) => s !== sender),
                  });
                  showToast(`Removed ${sender} from trusted senders`, "info");
                }}
              >
                <Trash2 size={13} color="#FF453A" />
              </SettingsButton>
            }
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title="Credential Vault & Local Caches">
        <SettingsRow
          iconTint="blue"
          icon={<Lock size={14} color="#FFF" />}
          title="Windows Credential Manager"
          description="OAuth tokens, app passwords, AI keys, and MCP tokens live strictly in DPAPI Credential Manager (PoolbMail/*) — never in SQLite or settings.json."
          right={<StatusBadge tone="green">DPAPI Active</StatusBadge>}
        />
        <SettingsRow
          title="Clear cached bodies & remote image proxy cache"
          description="Safely removes decrypted local cache files; messages remain untouched on your mail servers."
          right={
            <SettingsButton
              variant="destructive"
              disabled={clearing}
              onClick={async () => {
                setClearing(true);
                try {
                  await clearAccountCache();
                  showToast("Local caches cleared", "success");
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : "Failed to clear caches",
                    "error"
                  );
                } finally {
                  setClearing(false);
                }
              }}
            >
              {clearing ? "Clearing…" : "Clear Caches"}
            </SettingsButton>
          }
        />
      </SettingsGroup>
    </>
  );
};
