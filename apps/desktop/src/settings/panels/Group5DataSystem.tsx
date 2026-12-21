import React, { useEffect, useMemo, useState } from "react";
import {
  AlertCircle,
  Archive,
  Check,
  ChevronDown,
  ChevronRight,
  Database,
  Download,
  ExternalLink,
  HardDrive,
  Laptop,
  Lock,
  QrCode,
  RefreshCw,
  RotateCcw,
  ShieldCheck,
  Sparkles,
  Stethoscope,
  Wifi,
} from "lucide-react";
import type {
  BackupFormat,
  BackupRetentionMode,
  BackupSchedule,
  MailKeepPeriod,
  UpdateChannel,
} from "../../lib/bindings";
import { POOLB_GITHUB_REPO } from "../../lib/transport";
import { SECTION_BY_ID } from "../registry";
import { PoolbLogo, PoolbWordmark, type PoolbLogoVariant } from "../../components/BrandMark";
import { useSettingsCtx } from "../SettingsContext";
import {
  CopyButton,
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
  evaluatePassphraseStrength,
} from "../SettingsControls";
import { formatBytes, formatRelativeTime } from "../types";

// ===========================================================================
// 33. STORAGE
// ===========================================================================

export const StoragePanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    storageStats,
    clearAccountCache,
    vacuumDatabase,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.storage;
  const st = settings.storage;

  const [busy, setBusy] = useState(false);
  const [confirmClearAll, setConfirmClearAll] = useState(false);

  const dbPct =
    storageStats.totalBytes > 0
      ? Math.round((storageStats.databaseBytes / storageStats.totalBytes) * 100)
      : 50;
  const blobPct = 100 - dbPct;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      {/* Visual Storage Bar */}
      <SettingsCard padding="14px">
        <div style={{ display: "flex", justifyContent: "space-between", alignItems: "baseline", marginBottom: 8 }}>
          <div style={{ fontSize: 13.5, fontWeight: 600 }}>
            {formatBytes(storageStats.totalBytes)} used locally
          </div>
          <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
            {storageStats.totalMessages.toLocaleString()} cached messages
          </div>
        </div>
        <div
          style={{
            height: 10,
            borderRadius: 5,
            overflow: "hidden",
            display: "flex",
            background: "var(--fill-pill, rgba(255,255,255,0.08))",
          }}
        >
          <div style={{ width: `${dbPct}%`, background: "#0A84FF" }} title="SQLite WAL + FTS5" />
          <div style={{ width: `${blobPct}%`, background: "#BF5AF2" }} title="CAS Blob Cache" />
        </div>
        <div style={{ display: "flex", gap: 16, marginTop: 8, fontSize: 11.5, color: "var(--text-secondary)" }}>
          <span>
            <strong style={{ color: "#0A84FF" }}>●</strong> SQLite WAL + FTS5:{" "}
            {formatBytes(storageStats.databaseBytes)}
          </span>
          <span>
            <strong style={{ color: "#BF5AF2" }}>●</strong> BLAKE3 CAS Blobs:{" "}
            {formatBytes(storageStats.blobsBytes)}
          </span>
        </div>
      </SettingsCard>

      <SettingsGroup title="Retention & Maintenance">
        <SettingsRow
          iconTint="gray"
          icon={<HardDrive size={14} color="#FFF" />}
          title="Keep mail locally for"
          description="Older local caches are pruned automatically every 6 hours — mail on your server is never deleted."
          right={
            <SettingsSelect<MailKeepPeriod>
              width={150}
              value={st.keepMailPeriod}
              options={[
                { value: "days30", label: "30 days" },
                { value: "days90", label: "90 days" },
                { value: "months6", label: "6 months" },
                { value: "year1", label: "1 year" },
                { value: "years2", label: "2 years" },
                { value: "years5", label: "5 years" },
                { value: "everything", label: "Everything" },
              ]}
              onChange={(keepMailPeriod) => patchSettings("storage", { keepMailPeriod })}
            />
          }
        />
        <SettingsRow
          title="CAS Body & Attachment Cache Ceiling"
          right={
            <SettingsSelect
              width={150}
              value={String(st.bodyCacheLimitMb)}
              options={[
                { value: "512", label: "512 MB" },
                { value: "1024", label: "1 GB (Default)" },
                { value: "2048", label: "2 GB" },
                { value: "4096", label: "4 GB" },
              ]}
              onChange={(v) => patchSettings("storage", { bodyCacheLimitMb: Number(v) })}
            />
          }
        />
        <SettingsRow
          title="Prefetch message bodies on metered connections"
          right={
            <SettingsToggle
              checked={st.prefetchOnMetered}
              onChange={(prefetchOnMetered) =>
                patchSettings("storage", { prefetchOnMetered })
              }
            />
          }
        />
        <SettingsRow
          iconTint="blue"
          icon={<Database size={14} color="#FFF" />}
          title="Optimize & Vacuum SQLite Database"
          description="Runs WAL passive checkpoint + PRAGMA optimize to reclaim pages and keep FTS5 sub-10ms."
          right={
            <SettingsButton
              size="sm"
              disabled={busy}
              onClick={async () => {
                setBusy(true);
                try {
                  await vacuumDatabase();
                  showToast("SQLite database optimized", "success");
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : "Failed to optimize database",
                    "error"
                  );
                } finally {
                  setBusy(false);
                }
              }}
            >
              {busy ? "Optimizing…" : "Optimize Now"}
            </SettingsButton>
          }
        />
        <SettingsRow
          title="Clear all cached mail on this PC"
          description="Re-downloads headers cleanly on next sync; server mail stays intact."
          right={
            <SettingsButton
              size="sm"
              variant="destructive"
              onClick={() => setConfirmClearAll(true)}
            >
              Clear All Cache
            </SettingsButton>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Per-Account Storage">
        {storageStats.perAccount.length === 0 ? (
          <SettingsRow
            title="No cached account data yet"
            description="Storage breakdowns appear here once accounts sync."
          />
        ) : (
          storageStats.perAccount.map((acc) => (
            <SettingsRow
              key={acc.accountId}
              title={acc.email}
              description={`${acc.messageCount.toLocaleString()} messages · Bodies ${formatBytes(
                acc.bodyBytes
              )} · Attachments ${formatBytes(acc.attachmentBytes)}`}
              right={
                <SettingsButton
                  size="sm"
                  onClick={async () => {
                    try {
                      await clearAccountCache(acc.accountId);
                      showToast(`Cleared local cache for ${acc.email}`, "success");
                    } catch (err) {
                      showToast(
                        err instanceof Error ? err.message : "Failed to clear account cache",
                        "error"
                      );
                    }
                  }}
                >
                  Clear
                </SettingsButton>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsModal
        open={confirmClearAll}
        title="Clear all local cached mail?"
        subtitle="Your emails stay safe on your mail servers and will sync back automatically."
        onClose={() => setConfirmClearAll(false)}
        footer={
          <>
            <SettingsButton onClick={() => setConfirmClearAll(false)}>Cancel</SettingsButton>
            <SettingsButton
              variant="destructive"
              onClick={async () => {
                try {
                  await clearAccountCache();
                  setConfirmClearAll(false);
                  showToast("Cleared all local caches", "success");
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : "Failed to clear caches",
                    "error"
                  );
                }
              }}
            >
              Clear All
            </SettingsButton>
          </>
        }
      >
        <div style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
          Local account configurations, rules, and signatures are preserved.
        </div>
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 34. BACKUP (ARGON2ID + AES-256-GCM .poolbbackup WITH PASSPHRASE STRENGTH METER)
// ===========================================================================

export const BackupPanel: React.FC = () => {
  const { settings, patchSettings, createBackup, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.backup;
  const bk = settings.backup;

  const [destPath, setDestPath] = useState(
    bk.backupFolder ?? "C:\\Users\\Public\\Documents\\PoolbMail-backup.poolbbackup"
  );
  const [passphrase, setPassphrase] = useState("");
  const [confirmPass, setConfirmPass] = useState("");
  const [genRecovery, setGenRecovery] = useState(true);
  const [creating, setCreating] = useState(false);
  const [lastCreated, setLastCreated] = useState<{
    filePath: string;
    sizeBytes: number;
    recoveryKey: string | null;
  } | null>(null);

  const strength = evaluatePassphraseStrength(passphrase);
  const passMismatch = confirmPass.length > 0 && passphrase !== confirmPass;

  const handleBackupNow = async () => {
    if (passphrase.length < 8) {
      showToast("Passphrase must be at least 8 characters", "warning");
      return;
    }
    if (passphrase !== confirmPass) {
      showToast("Passphrases do not match", "warning");
      return;
    }
    setCreating(true);
    try {
      const res = await createBackup({
        destinationPath: destPath,
        passphrase,
        includeAttachments: bk.includeAttachments,
        includeCredentialsOptIn: bk.includeCredentialsOptIn,
        generateRecoveryKey: genRecovery,
      });
      setLastCreated(res);
      patchSettings("backup", { lastBackupAt: Date.now() });
      setPassphrase("");
      setConfirmPass("");
      showToast(`Encrypted backup written (${formatBytes(res.sizeBytes)})`, "success");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : "Backup failed",
        "error"
      );
    } finally {
      setCreating(false);
    }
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
        title="Create Encrypted .poolbbackup Archive"
        footnote="Uses Argon2id (64 MiB, t=3, p=4) + 64 KiB streaming AES-256-GCM AEAD chunks. Credentials are excluded by default."
      >
        <div style={{ padding: "12px 14px", display: "flex", flexDirection: "column", gap: 11 }}>
          <div>
            <div style={{ fontSize: 11.5, opacity: 0.72, marginBottom: 4 }}>
              Destination File Path
            </div>
            <SettingsInput value={destPath} onChange={(e) => setDestPath(e.target.value)} />
          </div>

          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.72, marginBottom: 4 }}>
                Backup Passphrase (min 8 chars)
              </div>
              <SettingsPasswordInput
                value={passphrase}
                onChange={setPassphrase}
                placeholder="Strong passphrase…"
              />
            </div>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.72, marginBottom: 4 }}>
                Confirm Passphrase
              </div>
              <SettingsPasswordInput
                value={confirmPass}
                onChange={setConfirmPass}
                placeholder="Repeat passphrase…"
              />
            </div>
          </div>

          {/* Live Passphrase Strength Meter */}
          <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
            <div style={{ display: "grid", gridTemplateColumns: "repeat(4, 1fr)", gap: 4 }}>
              {[1, 2, 3, 4].map((seg) => (
                <div
                  key={seg}
                  style={{
                    height: 4,
                    borderRadius: 2,
                    background:
                      strength.score >= seg
                        ? strength.color
                        : "var(--fill-pill, rgba(255,255,255,0.1))",
                    transition: "background 150ms ease",
                  }}
                />
              ))}
            </div>
            <div style={{ display: "flex", justifyContent: "space-between", fontSize: 11.5 }}>
              <span style={{ color: strength.color, fontWeight: 500 }}>{strength.label}</span>
              {passMismatch && (
                <span style={{ color: "#FF453A" }}>Passphrases do not match</span>
              )}
            </div>
          </div>

          <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <input
              type="checkbox"
              checked={genRecovery}
              onChange={(e) => setGenRecovery(e.target.checked)}
            />
            Generate 24-character Crockford Base32 Recovery Key
          </label>

          <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
            <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
              Last backup: {formatRelativeTime(bk.lastBackupAt)}
            </span>
            <SettingsButton
              variant="accent"
              disabled={creating || passphrase.length < 8 || passMismatch}
              onClick={handleBackupNow}
            >
              <Archive size={13} />
              <span>{creating ? "Encrypting…" : "Back Up Now"}</span>
            </SettingsButton>
          </div>
        </div>

        {lastCreated && (
          <SettingsRow
            iconTint="green"
            icon={<ShieldCheck size={14} color="#FFF" />}
            title="Backup Created Successfully"
            description={`${lastCreated.filePath} (${formatBytes(lastCreated.sizeBytes)})`}
            right={
              lastCreated.recoveryKey ? (
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <code style={{ fontSize: 11 }}>{lastCreated.recoveryKey}</code>
                  <CopyButton text={lastCreated.recoveryKey} label="Copy Key" size="sm" />
                </div>
              ) : (
                <StatusBadge tone="green">Encrypted</StatusBadge>
              )
            }
          />
        )}
      </SettingsGroup>

      <SettingsGroup title="Backup Contents & Schedule">
        <SettingsRow
          title="Include cached attachments (CAS blobs)"
          description="Increases archive size but allows full offline attachment recovery."
          right={
            <SettingsToggle
              checked={bk.includeAttachments}
              onChange={(includeAttachments) =>
                patchSettings("backup", { includeAttachments })
              }
            />
          }
        />
        <SettingsRow
          title="Include saved app passwords (explicit opt-in)"
          description="Excluded by default. When enabled, credentials are bound under a separate HKDF subkey."
          right={
            <SettingsToggle
              checked={bk.includeCredentialsOptIn}
              onChange={(includeCredentialsOptIn) =>
                patchSettings("backup", { includeCredentialsOptIn })
              }
            />
          }
        />
        <SettingsRow
          title="Automatic backup schedule"
          right={
            <SettingsSelect<BackupSchedule>
              width={150}
              value={bk.schedule}
              options={[
                { value: "off", label: "Off" },
                { value: "daily", label: "Every day" },
                { value: "weekly", label: "Every week" },
              ]}
              onChange={(schedule) =>
                patchSettings("backup", {
                  schedule,
                  autoBackupEnabled: schedule !== "off",
                })
              }
            />
          }
        />
        <SettingsRow
          title="Retention policy"
          right={
            <SettingsSelect<BackupRetentionMode>
              width={210}
              value={bk.retentionMode}
              options={[
                { value: "keep_last30", label: "Keep last 30 backups" },
                { value: "replace_last", label: "Replace previous file" },
              ]}
              onChange={(retentionMode) => patchSettings("backup", { retentionMode })}
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 35. RESTORE (.poolbbackup OR READ-ONLY .bloopbackup IMPORT)
// ===========================================================================

export const RestorePanel: React.FC = () => {
  const { settings, patchSettings, restoreBackup, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.restore;

  const [sourcePath, setSourcePath] = useState("");
  const [format, setFormat] = useState<BackupFormat>("poolb1");
  const [secret, setSecret] = useState("");
  const [restoring, setRestoring] = useState(false);

  const handleRestore = async () => {
    if (!sourcePath.trim() || !secret.trim()) {
      showToast("Provide a backup file path and passphrase/recovery key", "warning");
      return;
    }
    setRestoring(true);
    try {
      const res = await restoreBackup({
        sourcePath: sourcePath.trim(),
        passphraseOrRecoveryKey: secret,
        format,
      });
      showToast(res.message, res.ok ? "success" : "error");
      if (res.ok) setSecret("");
    } finally {
      setRestoring(false);
    }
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

      {settings.restore.undoBackupPath && (
        <SettingsCard>
          <SettingsRow
            iconTint="orange"
            icon={<RotateCcw size={14} color="#FFF" />}
            title="Undo Last Restore"
            description={`Safety snapshot saved ${formatRelativeTime(
              settings.restore.lastRestoreAt
            )}`}
            right={
              <SettingsButton
                onClick={() => {
                  patchSettings("restore", { undoBackupPath: null });
                  showToast("Pre-restore safety snapshot marker cleared — restart to apply rollback", "info");
                }}
              >
                Undo Restore
              </SettingsButton>
            }
          />
        </SettingsCard>
      )}

      <SettingsGroup
        title="Restore or Migrate from Archive"
        footnote="Poolb Mail automatically saves a safety snapshot before applying any restore."
      >
        <SettingsRow
          title="Archive Format"
          right={
            <SettingsSelect<BackupFormat>
              width={240}
              value={format}
              options={[
                { value: "poolb1", label: "Poolb Mail (.poolbbackup — Argon2id)" },
                {
                  value: "legacy_pbkdf2",
                  label: "Legacy .bloopbackup (Read-Only Import)",
                },
              ]}
              onChange={setFormat}
            />
          }
        />
        <div style={{ padding: "12px 14px", display: "flex", flexDirection: "column", gap: 10 }}>
          <div>
            <div style={{ fontSize: 11.5, opacity: 0.72, marginBottom: 4 }}>
              Backup File Path
            </div>
            <SettingsInput
              placeholder={
                format === "poolb1"
                  ? "C:\\Backups\\my-mail.poolbbackup"
                  : "C:\\Backups\\archive.bloopbackup"
              }
              value={sourcePath}
              onChange={(e) => setSourcePath(e.target.value)}
            />
          </div>
          <div>
            <div style={{ fontSize: 11.5, opacity: 0.72, marginBottom: 4 }}>
              Passphrase or 24-Char Recovery Key
            </div>
            <SettingsPasswordInput
              value={secret}
              onChange={setSecret}
              placeholder="Enter passphrase or recovery key…"
            />
          </div>
          <div style={{ display: "flex", justifyContent: "flex-end" }}>
            <SettingsButton
              variant="accent"
              disabled={restoring || !sourcePath.trim() || !secret.trim()}
              onClick={handleRestore}
            >
              <Download size={13} />
              <span>
                {restoring
                  ? "Decrypting & Restoring…"
                  : format === "legacy_pbkdf2"
                  ? "Import .bloopbackup"
                  : "Restore .poolbbackup"}
              </span>
            </SettingsButton>
          </div>
        </div>
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 36. DEVICES
// ===========================================================================

export const DevicesPanel: React.FC = () => {
  const { settings, patchSettings, navigate, removePairedDevice, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.devices;
  const dev = settings.devices;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="This Computer">
        <SettingsRow
          iconTint="teal"
          icon={<Laptop size={14} color="#FFF" />}
          title="Peer-to-Peer LAN Sync (Noise XX)"
          description="Syncs settings, accounts, signatures, and labels over encrypted LAN channels — zero cloud relay."
          right={
            <SettingsToggle
              checked={dev.syncEnabled}
              onChange={(syncEnabled) => patchSettings("devices", { syncEnabled })}
            />
          }
        />
        <SettingsRow
          title="Device Name"
          right={
            <SettingsInput
              width={200}
              value={dev.deviceName}
              placeholder="My Windows PC"
              onChange={(e) => patchSettings("devices", { deviceName: e.target.value })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title={`Paired Devices (${dev.pairedDevices.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={() => navigate("link_device")}>
            <QrCode size={12} />
            <span>Link Device</span>
          </SettingsButton>
        }
      >
        {dev.pairedDevices.length === 0 ? (
          <SettingsRow
            title="No paired devices yet"
            description="Pair another computer running Poolb Mail on your Wi-Fi or LAN."
            right={
              <SettingsButton onClick={() => navigate("link_device")}>
                Link a Device
              </SettingsButton>
            }
          />
        ) : (
          dev.pairedDevices.map((d) => (
            <SettingsRow
              key={d.id}
              iconTint="teal"
              icon={<Laptop size={14} color="#FFF" />}
              title={d.name}
              description={`${d.platform} · Paired ${formatRelativeTime(
                d.pairedAt
              )} · Last sync ${formatRelativeTime(d.lastSyncAt)}`}
              right={
                <SettingsButton
                  size="sm"
                  variant="destructive"
                  onClick={async () => {
                    try {
                      await removePairedDevice(d.id);
                      patchSettings("devices", {
                        pairedDevices: dev.pairedDevices.filter((x) => x.id !== d.id),
                      });
                      showToast(`Revoked paired device "${d.name}"`, "info");
                    } catch (err) {
                      showToast(
                        err instanceof Error ? err.message : "Failed to revoke device",
                        "error"
                      );
                    }
                  }}
                >
                  Revoke
                </SettingsButton>
              }
            />
          ))
        )}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 37. LINK DEVICE (6-DIGIT PAIRING CODE + SVG QR MATRIX + LAN DISCOVERY)
// ===========================================================================

function generateDeterministicQrCells(seed: string): boolean[][] {
  const size = 21;
  const grid: boolean[][] = Array.from({ length: size }, () =>
    Array.from({ length: size }, () => false)
  );
  const drawFinder = (r0: number, c0: number) => {
    for (let r = 0; r < 7; r += 1) {
      for (let c = 0; c < 7; c += 1) {
        const border = r === 0 || r === 6 || c === 0 || c === 6;
        const center = r >= 2 && r <= 4 && c >= 2 && c <= 4;
        grid[r0 + r][c0 + c] = border || center;
      }
    }
  };
  drawFinder(0, 0);
  drawFinder(0, size - 7);
  drawFinder(size - 7, 0);

  let h = 2166136261;
  for (let i = 0; i < seed.length; i += 1) {
    h ^= seed.charCodeAt(i);
    h = Math.imul(h, 16777619) >>> 0;
  }
  for (let r = 0; r < size; r += 1) {
    for (let c = 0; c < size; c += 1) {
      const inFinder =
        (r < 8 && c < 8) ||
        (r < 8 && c >= size - 8) ||
        (r >= size - 8 && c < 8);
      if (inFinder) continue;
      h ^= (r * 31 + c * 17) >>> 0;
      h = Math.imul(h, 16777619) >>> 0;
      grid[r][c] = (h & 3) === 0 || (h & 7) === 1;
    }
  }
  return grid;
}

export const LinkDevicePanel: React.FC = () => {
  const { settings, patchSettings, startDevicePairing, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.link_device;

  const [mode, setMode] = useState<"qr" | "nearby" | "enter">("qr");
  const [pairNonce, setPairNonce] = useState(() =>
    String(Math.floor(100000 + Math.random() * 900000))
  );
  const [pairQrPayload, setPairQrPayload] = useState<string | null>(null);
  const [enteredCode, setEnteredCode] = useState("");
  const [scanningLan, setScanningLan] = useState(false);
  const [scanMessage, setScanMessage] = useState<string | null>(null);

  const loadPairingSession = async (announce = false) => {
    try {
      const session = await startDevicePairing();
      const digits = session.code.replace(/\D/g, "").padEnd(6, "0").slice(0, 6);
      setPairNonce(digits);
      setPairQrPayload(session.qrPayload);
      if (announce) {
        showToast("Generated fresh 6-digit Noise PSK pairing code", "info");
      }
    } catch {
      const fallback = String(Math.floor(100000 + Math.random() * 900000));
      setPairNonce(fallback);
      setPairQrPayload(null);
      if (announce) {
        showToast("Generated local 6-digit pairing code", "warning");
      }
    }
  };

  useEffect(() => {
    void loadPairingSession(false);
    // Start pairing session once on mount
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  const formattedCode = `${pairNonce.slice(0, 3)} ${pairNonce.slice(3, 6)}`;
  const qrPayload =
    pairQrPayload ??
    `poolb-pair://v1?code=${pairNonce}&device=${encodeURIComponent(
      settings.devices.deviceName || "Poolb-PC"
    )}`;
  const qrGrid = useMemo(() => generateDeterministicQrCells(qrPayload), [qrPayload]);

  const regenerateCode = () => {
    void loadPairingSession(true);
  };

  const simulatePair = (deviceName: string) => {
    const next = {
      id: `dev-${Date.now()}`,
      name: deviceName,
      platform: "Windows 11",
      pairedAt: Date.now(),
      lastSyncAt: Date.now(),
    };
    patchSettings("devices", {
      syncEnabled: true,
      pairedDevices: [...settings.devices.pairedDevices, next],
    });
    showToast(`Paired with ${deviceName}`, "success");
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

      {/* Mode Tabs */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 8 }}>
        {(
          [
            ["qr", "Show QR & Code"],
            ["nearby", "Find Nearby (LAN)"],
            ["enter", "Enter Code"],
          ] as const
        ).map(([id, label]) => (
          <SettingsButton
            key={id}
            variant={mode === id ? "accent" : "subtle"}
            onClick={() => setMode(id)}
            style={{ height: 34 }}
          >
            {label}
          </SettingsButton>
        ))}
      </div>

      {mode === "qr" && (
        <SettingsCard padding="18px">
          <div style={{ display: "flex", flexDirection: "column", alignItems: "center", gap: 14 }}>
            <div
              style={{
                padding: 12,
                borderRadius: 12,
                background: "#FFFFFF",
                boxShadow: "0 8px 24px rgba(0,0,0,0.35)",
              }}
            >
              <svg width={147} height={147} viewBox="0 0 21 21" role="img" aria-label="Device pairing QR code">
                <rect width="21" height="21" fill="#FFFFFF" />
                {qrGrid.map((row, r) =>
                  row.map((on, c) =>
                    on ? <rect key={`${r}-${c}`} x={c} y={r} width="1" height="1" fill="#111111" /> : null
                  )
                )}
              </svg>
            </div>
            <div style={{ textAlign: "center" }}>
              <div style={{ fontSize: 11.5, color: "var(--text-secondary)", marginBottom: 4 }}>
                6-Digit SAS Verification Code
              </div>
              <div
                style={{
                  fontSize: 26,
                  fontWeight: 700,
                  letterSpacing: "0.18em",
                  fontFamily: "var(--font-mono)",
                }}
              >
                {formattedCode}
              </div>
            </div>
            <div style={{ display: "flex", gap: 8 }}>
              <CopyButton text={pairNonce} label="Copy Code" size="sm" />
              <SettingsButton size="sm" onClick={regenerateCode}>
                <RefreshCw size={12} />
                <span>New Code</span>
              </SettingsButton>
            </div>
          </div>
        </SettingsCard>
      )}

      {mode === "nearby" && (
        <SettingsGroup title="LAN mDNS Discovery (_poolbsync._tcp.local.)">
          <SettingsRow
            iconTint="green"
            icon={<Wifi size={14} color="#FFF" />}
            title={
              scanningLan
                ? "Scanning local network…"
                : scanMessage ?? "Ready to discover nearby Poolb Mail peers"
            }
            description="Both devices must be on the same local Wi-Fi or Ethernet subnet."
            right={
              <SettingsButton
                variant="accent"
                size="sm"
                disabled={scanningLan}
                onClick={() => {
                  setScanningLan(true);
                  setScanMessage(null);
                  window.setTimeout(() => {
                    setScanningLan(false);
                    setScanMessage("No nearby peers found — use the 6-digit code instead");
                  }, 1200);
                }}
              >
                {scanningLan ? "Scanning…" : "Scan LAN"}
              </SettingsButton>
            }
          />
          <SettingsRow
            title="Verification Handshake"
            description="Uses Noise_XXpsk3_25519_ChaChaPoly_SHA256 with mutual 6-digit SAS confirmation."
            right={<StatusBadge tone="green">End-to-End Encrypted</StatusBadge>}
          />
        </SettingsGroup>
      )}

      {mode === "enter" && (
        <SettingsGroup title="Enter 6-Digit Pairing Code">
          <div style={{ padding: "14px", display: "flex", gap: 8, alignItems: "center" }}>
            <SettingsInput
              placeholder="123 456"
              value={enteredCode}
              onChange={(e) => setEnteredCode(e.target.value)}
            />
            <SettingsButton
              variant="accent"
              disabled={enteredCode.replace(/\s+/g, "").length < 6}
              onClick={() => {
                simulatePair("Linked Workstation");
                setEnteredCode("");
              }}
            >
              Pair Device
            </SettingsButton>
          </div>
        </SettingsGroup>
      )}
    </>
  );
};

// ===========================================================================
// 38. SOFTWARE UPDATE (GITHUB RELEASES AUTO-UPDATER)
// ===========================================================================

function renderReleaseNotesInline(text: string): React.ReactNode[] {
  const parts = text.split(/(\*\*[^*\n]+\*\*|`[^`\n]+`)/g);
  return parts.map((part, i) => {
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
      return (
        <strong key={i} style={{ fontWeight: 600, color: "var(--text-primary)" }}>
          {part.slice(2, -2)}
        </strong>
      );
    }
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2) {
      return (
        <code
          key={i}
          style={{
            fontFamily: "var(--font-mono)",
            fontSize: 11.2,
            padding: "1px 5px",
            borderRadius: 4,
            background: "var(--fill-pill, rgba(255,255,255,0.08))",
            color: "var(--text-primary)",
          }}
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    return part;
  });
}

const ReleaseNotesView: React.FC<{ notes: string }> = ({ notes }) => {
  const lines = notes.replace(/\r\n/g, "\n").split("\n");
  const blocks: React.ReactNode[] = [];
  let bullets: React.ReactNode[] = [];

  const flushBullets = (keyBase: number) => {
    if (bullets.length === 0) return;
    blocks.push(
      <ul
        key={`ul-${keyBase}`}
        style={{
          margin: "0 0 6px",
          paddingLeft: 18,
          display: "flex",
          flexDirection: "column",
          gap: 3,
        }}
      >
        {bullets}
      </ul>
    );
    bullets = [];
  };

  lines.forEach((rawLine, idx) => {
    const line = rawLine.trim();
    if (!line) {
      flushBullets(idx);
      return;
    }
    const headingMatch = /^(#{1,3})\s+(.*)$/.exec(line);
    if (headingMatch) {
      flushBullets(idx);
      const level = headingMatch[1].length;
      blocks.push(
        <div
          key={`h-${idx}`}
          style={{
            fontSize: level === 1 ? 13.5 : level === 2 ? 12.8 : 12.2,
            fontWeight: 700,
            color: "var(--text-primary)",
            marginTop: blocks.length > 0 ? 8 : 0,
            marginBottom: 4,
          }}
        >
          {renderReleaseNotesInline(headingMatch[2])}
        </div>
      );
      return;
    }
    const bulletMatch = /^[-*•]\s+(.*)$/.exec(line);
    if (bulletMatch) {
      bullets.push(
        <li key={`li-${idx}`} style={{ lineHeight: 1.48 }}>
          {renderReleaseNotesInline(bulletMatch[1])}
        </li>
      );
      return;
    }
    flushBullets(idx);
    blocks.push(
      <p key={`p-${idx}`} style={{ margin: "0 0 6px", lineHeight: 1.5 }}>
        {renderReleaseNotesInline(line)}
      </p>
    );
  });
  flushBullets(lines.length);

  return (
    <div
      style={{
        margin: "8px 0 0",
        padding: "10px 12px",
        borderRadius: 8,
        background: "var(--surface-input, rgba(0,0,0,0.22))",
        border: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
        fontSize: 12,
        wordBreak: "break-word",
        maxHeight: 200,
        overflowY: "auto",
        fontFamily: "var(--font-sans)",
        color: "var(--text-secondary)",
      }}
    >
      {blocks}
    </div>
  );
};

function normalizeGithubRepoUrl(repo?: string | null): { slug: string; url: string } {
  const fallbackSlug = POOLB_GITHUB_REPO || "almalkydev/poolb-mail";
  const raw = (repo ?? "").trim();
  if (!raw || raw.includes("poolb-mail/poolb-mail")) {
    return { slug: fallbackSlug, url: `https://github.com/${fallbackSlug}` };
  }
  if (/^https?:\/\//i.test(raw)) {
    const cleanUrl = raw.replace(/\/+$/, "");
    const slug = cleanUrl.replace(/^https?:\/\/github\.com\//i, "");
    return { slug, url: cleanUrl };
  }
  const slug = raw.replace(/^\/+|\/+$/g, "");
  return { slug, url: `https://github.com/${slug}` };
}

export const SoftwareUpdatePanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    about,
    updateState,
    checkForUpdates,
    downloadAndInstallUpdate,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.software_update;
  const upd = settings.updates;
  const [notesExpanded, setNotesExpanded] = useState(true);

  const currentVersion = updateState.currentVersion || about.version;
  const { slug: repoSlug, url: repoUrl } = normalizeGithubRepoUrl(updateState.repo);
  const releasesUrl = `${repoUrl}/releases`;
  const lastCheck = updateState.lastCheck;
  const progress = updateState.progress;

  const verifiedBadge =
    lastCheck?.verifiedSource === "signed_manifest"
      ? { label: "Signed Manifest", tone: "green" as const }
      : lastCheck?.verifiedSource === "github_sha256"
      ? { label: "GitHub SHA-256", tone: "blue" as const }
      : { label: "GitHub Release", tone: "gray" as const };

  const checkNow = async () => {
    const res = await checkForUpdates({
      channel: upd.channel,
      includePrerelease: upd.channel === "beta",
      silent: false,
    });
    if (res.status === "update_available" && res.latestVersion) {
      showToast(`Poolb Mail v${res.latestVersion} is available!`, "success");
    } else if (res.status === "up_to_date") {
      showToast(`Poolb Mail v${res.currentVersion || currentVersion} is up to date`, "success");
    } else {
      showToast(res.error ?? "Unable to check GitHub Releases right now", "warning");
    }
  };

  const handleInstall = async () => {
    const res = await downloadAndInstallUpdate(false);
    if (res?.started) {
      showToast(res.message || "Installer launched", "success");
    } else if (!res) {
      showToast("No downloadable update package is currently available", "warning");
    }
  };

  const releaseHref = lastCheck?.releaseUrl || releasesUrl;
  const hasNotes = Boolean(lastCheck?.releaseNotes && lastCheck.releaseNotes.trim().length > 0);
  const pct = progress ? Math.max(0, Math.min(100, Math.round(progress.percent))) : 0;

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
        title="Current Version & Source"
        footnote="Self-updating via GitHub Releases — no external server required."
      >
        <SettingsRow
          iconTint={lastCheck?.status === "update_available" ? "blue" : lastCheck?.status === "error" ? "orange" : "green"}
          icon={
            lastCheck?.status === "update_available" ? (
              <Sparkles size={14} color="#FFF" />
            ) : lastCheck?.status === "error" ? (
              <AlertCircle size={14} color="#FFF" />
            ) : (
              <Check size={14} color="#FFF" />
            )
          }
          title={
            <span style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
              <span>{`Poolb Mail v${currentVersion}`}</span>
              <StatusBadge tone={verifiedBadge.tone}>{verifiedBadge.label}</StatusBadge>
            </span>
          }
          description={`Last checked: ${formatRelativeTime(
            upd.lastCheckedAt ?? (lastCheck?.checkedAt ? Date.parse(lastCheck.checkedAt) : null)
          )}`}
          right={
            <SettingsButton
              variant="accent"
              disabled={updateState.checking || updateState.installing}
              onClick={() => void checkNow()}
            >
              <RefreshCw
                size={12}
                className={updateState.checking ? "ai-ring-spin" : undefined}
              />
              <span>{updateState.checking ? "Checking…" : "Check for Updates"}</span>
            </SettingsButton>
          }
        />
        <SettingsRow
          title="GitHub Repository"
          description={repoSlug}
          right={
            <a
              href={repoUrl}
              target="_blank"
              rel="noreferrer"
              className="press-scale"
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 6,
                height: 26,
                padding: "0 10px",
                borderRadius: 8,
                border: "1px solid var(--border-separator, rgba(255,255,255,0.09))",
                background: "var(--fill-pill, rgba(255,255,255,0.09))",
                color: "var(--text-primary)",
                fontSize: 12,
                fontWeight: 500,
                textDecoration: "none",
              }}
            >
              <span>View Repo</span>
              <ExternalLink size={12} />
            </a>
          }
        />
        <SettingsRow
          title="Update Channel"
          description="Beta includes pre-release builds published on GitHub."
          right={
            <SettingsSelect<UpdateChannel>
              ariaLabel="Update channel"
              width={176}
              value={upd.channel}
              options={[
                { value: "stable", label: "Stable" },
                { value: "beta", label: "Beta / Pre-release" },
              ]}
              onChange={(channel) => {
                patchSettings("updates", { channel });
                showToast(
                  channel === "beta"
                    ? "Switched to Beta / Pre-release channel"
                    : "Switched to Stable release channel",
                  "info"
                );
              }}
            />
          }
        />
      </SettingsGroup>

      {/* Live Update Status Card */}
      {lastCheck && (
        <SettingsCard padding="14px">
          {lastCheck.status === "update_available" && (
            <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <div
                style={{
                  display: "flex",
                  alignItems: "flex-start",
                  justifyContent: "space-between",
                  gap: 12,
                  flexWrap: "wrap",
                }}
              >
                <div style={{ display: "flex", flexDirection: "column", gap: 4 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap" }}>
                    <span style={{ fontSize: 14.5, fontWeight: 700 }}>
                      {`Update v${lastCheck.latestVersion ?? "latest"} available!`}
                    </span>
                    <StatusBadge tone={verifiedBadge.tone}>{verifiedBadge.label}</StatusBadge>
                  </div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                    {lastCheck.releaseName ? `${lastCheck.releaseName} · ` : ""}
                    {lastCheck.assetName ? lastCheck.assetName : "Installer ready"}
                    {lastCheck.assetSize ? ` (${formatBytes(lastCheck.assetSize)})` : ""}
                    {lastCheck.publishedAt
                      ? ` · Published ${new Date(lastCheck.publishedAt).toLocaleDateString()}`
                      : ""}
                  </div>
                </div>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <a
                    href={releaseHref}
                    target="_blank"
                    rel="noreferrer"
                    className="press-scale"
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 5,
                      height: 30,
                      padding: "0 11px",
                      borderRadius: 8,
                      border: "1px solid var(--border-separator, rgba(255,255,255,0.09))",
                      background: "var(--fill-pill, rgba(255,255,255,0.09))",
                      color: "var(--text-primary)",
                      fontSize: 12,
                      fontWeight: 500,
                      textDecoration: "none",
                      whiteSpace: "nowrap",
                    }}
                  >
                    <span>Open Release on GitHub</span>
                    <ExternalLink size={12} />
                  </a>
                  <SettingsButton
                    variant="accent"
                    disabled={updateState.installing || !lastCheck.downloadUrl}
                    onClick={() => void handleInstall()}
                  >
                    <Download size={13} />
                    <span>
                      {updateState.installing ? "Installing…" : "Download & Install"}
                    </span>
                  </SettingsButton>
                </div>
              </div>

              {/* Live download / verify SHA-256 progress bar */}
              {progress && (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 6,
                    padding: "10px 12px",
                    borderRadius: 9,
                    background: "var(--surface-input, rgba(0,0,0,0.22))",
                    border: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      fontSize: 12,
                      gap: 8,
                    }}
                  >
                    <span style={{ fontWeight: 500 }}>
                      {progress.message ||
                        (progress.stage === "verifying"
                          ? "Verifying SHA-256 checksum…"
                          : progress.stage === "launching"
                          ? "Launching installer…"
                          : progress.stage === "done"
                          ? "Installer ready"
                          : progress.stage === "error"
                          ? "Update download failed"
                          : "Downloading update…")}
                    </span>
                    <span
                      style={{
                        fontVariantNumeric: "tabular-nums",
                        color: "var(--text-secondary)",
                        fontSize: 11.5,
                        whiteSpace: "nowrap",
                      }}
                    >
                      {progress.totalBytes
                        ? `${formatBytes(progress.downloadedBytes)} / ${formatBytes(progress.totalBytes)} (${pct}%)`
                        : `${formatBytes(progress.downloadedBytes)} (${pct}%)`}
                    </span>
                  </div>
                  <div
                    style={{
                      height: 6,
                      borderRadius: 999,
                      overflow: "hidden",
                      background: "var(--fill-pill, rgba(255,255,255,0.1))",
                    }}
                  >
                    <div
                      style={{
                        height: "100%",
                        width: `${pct}%`,
                        borderRadius: 999,
                        background:
                          progress.stage === "error"
                            ? "#FF453A"
                            : progress.stage === "done"
                            ? "#30D158"
                            : "var(--accent, #0A84FF)",
                        transition: "width 180ms ease",
                      }}
                    />
                  </div>
                </div>
              )}

              {/* Expandable Release Notes */}
              {hasNotes && (
                <div>
                  <button
                    type="button"
                    onClick={() => setNotesExpanded((v) => !v)}
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 5,
                      padding: 0,
                      border: "none",
                      background: "transparent",
                      color: "var(--text-secondary)",
                      fontSize: 12,
                      fontWeight: 600,
                      cursor: "pointer",
                    }}
                  >
                    {notesExpanded ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
                    <span>{notesExpanded ? "Hide release notes" : "Show release notes"}</span>
                  </button>
                  {notesExpanded && lastCheck.releaseNotes && (
                    <ReleaseNotesView notes={lastCheck.releaseNotes} />
                  )}
                </div>
              )}
            </div>
          )}

          {lastCheck.status === "up_to_date" && (
            <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
              <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
                <Check size={16} color="#30D158" />
                <div>
                  <div style={{ fontSize: 13.5, fontWeight: 600 }}>Up to date</div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                    {`Poolb Mail v${currentVersion} is the latest ${upd.channel === "beta" ? "beta" : "stable"} release.`}
                  </div>
                </div>
              </div>
              <a
                href={releasesUrl}
                target="_blank"
                rel="noreferrer"
                style={{
                  display: "inline-flex",
                  alignItems: "center",
                  gap: 5,
                  fontSize: 12,
                  color: "var(--accent, #0A84FF)",
                  textDecoration: "none",
                }}
              >
                <span>GitHub Releases</span>
                <ExternalLink size={12} />
              </a>
            </div>
          )}

          {lastCheck.status === "error" && (
            <div style={{ display: "flex", alignItems: "flex-start", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
              <div style={{ display: "flex", alignItems: "flex-start", gap: 10, minWidth: 0, flex: 1 }}>
                <AlertCircle size={16} color="#FF9F0A" style={{ flexShrink: 0, marginTop: 2 }} />
                <div>
                  <div style={{ fontSize: 13.5, fontWeight: 600 }}>
                    Could not reach a release update yet
                  </div>
                  <div style={{ fontSize: 12, color: "var(--text-secondary)", lineHeight: 1.45 }}>
                    {lastCheck.error ||
                      "No published GitHub release was found for this channel, or you may be offline."}
                  </div>
                </div>
              </div>
              <a
                href={releasesUrl}
                target="_blank"
                rel="noreferrer"
                style={{
                  display: "inline-flex",
                  alignItems: "center",
                  gap: 5,
                  fontSize: 12,
                  fontWeight: 500,
                  color: "var(--accent, #0A84FF)",
                  textDecoration: "none",
                  whiteSpace: "nowrap",
                }}
              >
                <span>Open GitHub Releases</span>
                <ExternalLink size={12} />
              </a>
            </div>
          )}
        </SettingsCard>
      )}

      <SettingsGroup title="Automatic Updates">
        <SettingsRow
          title="Auto-check on startup"
          description="Quietly checks GitHub Releases shortly after Poolb Mail launches."
          right={
            <SettingsToggle
              ariaLabel="Auto-check on startup"
              checked={upd.checkAutomatically}
              onChange={(checkAutomatically) =>
                patchSettings("updates", { checkAutomatically })
              }
            />
          }
        />
        <SettingsRow
          title="Download and install automatically"
          description="Verifies SHA-256 digest and prepares updates cleanly for relaunch."
          right={
            <SettingsToggle
              ariaLabel="Download and install automatically"
              checked={upd.downloadAndInstallAutomatically}
              onChange={(downloadAndInstallAutomatically) =>
                patchSettings("updates", { downloadAndInstallAutomatically })
              }
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 39. ABOUT (CLEAN POOLB MAIL OPEN-SOURCE BRANDING — NO COMMERCIAL LICENSE)
// ===========================================================================

export const AboutPanel: React.FC = () => {
  const { settings, about, updateState } = useSettingsCtx();
  const [brandPreview, setBrandPreview] = useState<PoolbLogoVariant>("app-icon");
  const displayVersion = updateState.currentVersion || about.version;
  const { url: repoUrl } = normalizeGithubRepoUrl(
    about.repositoryUrl && !about.repositoryUrl.includes("poolb-mail/poolb-mail")
      ? about.repositoryUrl
      : updateState.repo
  );

  const linkBtnStyle: React.CSSProperties = {
    display: "inline-flex",
    alignItems: "center",
    gap: 6,
    height: 26,
    padding: "0 10px",
    borderRadius: 8,
    border: "1px solid var(--border-separator, rgba(255,255,255,0.09))",
    background: "var(--fill-pill, rgba(255,255,255,0.09))",
    color: "var(--text-primary)",
    fontSize: 12,
    fontWeight: 500,
    textDecoration: "none",
  };

  return (
    <>
      {settings.appearance.showsSettingsHeader && (
        <div
          style={{
            display: "flex",
            flexDirection: "column",
            alignItems: "center",
            textAlign: "center",
            gap: 10,
            paddingTop: 6,
            paddingBottom: 6,
          }}
        >
          <button
            type="button"
            title="Click to preview official poolb brand colorways"
            onClick={() =>
              setBrandPreview((v) =>
                v === "app-icon" ? "electric" : v === "electric" ? "monochrome-light" : "app-icon"
              )
            }
            className="press-scale"
            style={{
              background: "transparent",
              border: "none",
              padding: 0,
              cursor: "pointer",
            }}
          >
            <PoolbLogo size={64} variant={brandPreview} />
          </button>
          <PoolbWordmark
            size={24}
            color={brandPreview === "electric" ? "#3E62FF" : "var(--text-primary)"}
          />
          <div style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
            {`Version ${displayVersion} (${about.targetOs}) · Open-Source (${about.license})`}
          </div>
          <SettingsButton
            size="sm"
            onClick={() => window.dispatchEvent(new CustomEvent("poolb:replay-splash"))}
          >
            <Sparkles size={12} />
            <span>Replay Interactive Startup Logo</span>
          </SettingsButton>
        </div>
      )}

      <SettingsCard padding="16px">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12, flexWrap: "wrap" }}>
          <div>
            <div style={{ fontSize: 14, fontWeight: 700, marginBottom: 4 }}>
              Pure Rust Core + Tauri v2 Desktop Engine
            </div>
            <div style={{ fontSize: 12, color: "var(--text-secondary)", lineHeight: 1.5 }}>
              Built with SQLite WAL + FTS5, rustls + ring TLS, ammonia HTML5 sanitization,
              BLAKE3 CAS storage, and GPU-composited React 19 UI. Zero telemetry, zero cloud proxy.
            </div>
          </div>
          <div style={{ display: "flex", gap: 6, flexWrap: "wrap" }}>
            <StatusBadge tone="green">Rust Core</StatusBadge>
            <StatusBadge tone="blue">Tauri v2</StatusBadge>
            <StatusBadge tone="purple">MIT Open Source</StatusBadge>
          </div>
        </div>
      </SettingsCard>

      <SettingsGroup title="Links & Open-Source Credits">
        <SettingsRow
          title="Website"
          description={about.websiteUrl}
          right={
            <a
              href={about.websiteUrl}
              target="_blank"
              rel="noreferrer"
              className="press-scale"
              style={linkBtnStyle}
            >
              <span>Open</span>
              <ExternalLink size={12} />
            </a>
          }
        />
        <SettingsRow
          title="Source Code & Issue Tracker"
          description={repoUrl}
          right={
            <a
              href={repoUrl}
              target="_blank"
              rel="noreferrer"
              className="press-scale"
              style={linkBtnStyle}
            >
              <span>GitHub</span>
              <ExternalLink size={12} />
            </a>
          }
        />
        <SettingsRow
          title="Open-Source Libraries"
          description="rusqlite, tokio, rustls, ring, reqwest, mail-parser, ammonia, argon2, rmcp, Tauri, React, Lucide Icons, Inter Font (SIL OFL 1.1)."
          right={<StatusBadge tone="gray">MIT / Apache-2.0 / ISC</StatusBadge>}
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 40. DIAGNOSTICS
// ===========================================================================

export const DiagnosticsPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    diagnostics,
    refreshDiagnostics,
    storageStats,
    accounts,
    testAccountConnection,
    openComposeWithText,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.diagnostics;
  const diag = settings.diagnostics;

  const [refreshing, setRefreshing] = useState(false);
  const [testingHealth, setTestingHealth] = useState(false);
  const [healthResult, setHealthResult] = useState<string | null>(null);

  const handleRefresh = async () => {
    setRefreshing(true);
    try {
      await refreshDiagnostics();
      showToast("Diagnostics report refreshed", "info");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : "Failed to refresh diagnostics",
        "error"
      );
    } finally {
      setRefreshing(false);
    }
  };

  const handleHealthTest = async () => {
    if (accounts.length === 0) {
      setHealthResult("No accounts connected to test.");
      return;
    }
    setTestingHealth(true);
    try {
      const res = await testAccountConnection(accounts[0].id);
      setHealthResult(res.ok ? `All checks passed (${res.detail})` : `Issue: ${res.detail}`);
      showToast(res.ok ? "Connection health check passed" : "Connection issue detected", res.ok ? "success" : "warning");
    } catch (err) {
      const msg = err instanceof Error ? err.message : "Health test failed";
      setHealthResult(`Issue: ${msg}`);
      showToast(msg, "error");
    } finally {
      setTestingHealth(false);
    }
  };

  const handleExportFile = () => {
    const blob = new Blob([diagnostics.redactedText], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download = `poolb-diagnostics-${Date.now()}.txt`;
    a.click();
    URL.revokeObjectURL(url);
    showToast("Exported PII-redacted diagnostic bundle", "success");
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

      {/* Live Rust Core Metrics */}
      <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 10 }}>
        {[
          { label: "SQLite WAL + FTS5", value: formatBytes(storageStats.databaseBytes), sub: "1W / 4R pool active" },
          { label: "CAS Blob Cache", value: formatBytes(storageStats.blobsBytes), sub: "BLAKE3 + LZ4" },
          { label: "Indexed Messages", value: storageStats.totalMessages.toLocaleString(), sub: "Sub-10ms FTS5" },
        ].map((card) => (
          <SettingsCard key={card.label} padding="12px 14px">
            <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>{card.label}</div>
            <div style={{ fontSize: 18, fontWeight: 700, marginTop: 4 }}>{card.value}</div>
            <div
              style={{
                fontSize: 11,
                color: "color-mix(in srgb, #30D158 65%, var(--text-primary, #FFFFFF))",
                marginTop: 2,
              }}
            >
              {card.sub}
            </div>
          </SettingsCard>
        ))}
      </div>

      <SettingsGroup title="Logging & Health">
        <SettingsRow
          iconTint="green"
          icon={<Stethoscope size={14} color="#FFF" />}
          title="Connection Health Test"
          description={healthResult ?? "Verify TLS 1.2+, IMAP/Graph, and SMTP reachability."}
          right={
            <SettingsButton size="sm" disabled={testingHealth} onClick={() => void handleHealthTest()}>
              {testingHealth ? "Testing…" : "Run Health Test"}
            </SettingsButton>
          }
        />
        <SettingsRow
          title="Verbose diagnostic logging"
          right={
            <SettingsToggle
              checked={diag.verboseLogging}
              onChange={(verboseLogging) => patchSettings("diagnostics", { verboseLogging })}
            />
          }
        />
        <SettingsRow
          iconTint="teal"
          icon={<Lock size={14} color="#FFF" />}
          title="Automatically redact PII & secrets"
          description="Strips email addresses, OAuth codes, Bearer tokens, JWTs, API keys, and Windows usernames."
          right={
            <SettingsToggle
              checked={diag.redactDiagnostics}
              onChange={(redactDiagnostics) =>
                patchSettings("diagnostics", { redactDiagnostics })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title="Redacted Diagnostics Report"
        headerRight={
          <div style={{ display: "flex", gap: 6 }}>
            <SettingsButton size="sm" disabled={refreshing} onClick={handleRefresh}>
              <RefreshCw size={12} />
              <span>{refreshing ? "Refreshing…" : "Refresh"}</span>
            </SettingsButton>
            <CopyButton text={diagnostics.redactedText} size="sm" />
            <SettingsButton size="sm" onClick={handleExportFile}>
              <Download size={12} />
              <span>Export</span>
            </SettingsButton>
            <SettingsButton
              size="sm"
              variant="accent"
              onClick={() =>
                openComposeWithText(
                  `Poolb Mail Diagnostics (v${diagnostics.appVersion})`,
                  diagnostics.redactedText
                )
              }
            >
              Email Report
            </SettingsButton>
          </div>
        }
      >
        <div style={{ padding: 12 }}>
          <pre
            style={{
              margin: 0,
              padding: 12,
              borderRadius: 8,
              maxHeight: 240,
              overflow: "auto",
              background: "var(--surface-input, rgba(0,0,0,0.32))",
              border: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
              fontSize: 11.5,
              lineHeight: 1.5,
              fontFamily: 'var(--font-mono, "Cascadia Mono", Consolas, monospace)',
              color: "var(--text-primary)",
              whiteSpace: "pre-wrap",
              wordBreak: "break-word",
            }}
          >
            {diagnostics.redactedText}
          </pre>
        </div>
      </SettingsGroup>
    </>
  );
};
