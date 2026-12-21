import React, { useState } from "react";
import {
  ArrowDownCircle,
  CheckCircle2,
  ExternalLink,
  FileText,
  Loader2,
  ShieldCheck,
  X,
} from "lucide-react";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { formatBytes } from "../lib/format";

function verifiedLabel(source: "signed_manifest" | "github_sha256" | "github_unsigned" | null) {
  if (source === "signed_manifest") return "Signed manifest";
  if (source === "github_sha256") return "SHA-256 verified";
  if (source === "github_unsigned") return "GitHub release";
  return null;
}

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const tokens = text.split(/(\*\*[^*]+\*\*|`[^`]+`)/g);
  return tokens.map((tok, i) => {
    if (tok.startsWith("**") && tok.endsWith("**") && tok.length > 4) {
      return (
        <strong key={i} className="font-semibold text-[var(--text-primary)]">
          {tok.slice(2, -2)}
        </strong>
      );
    }
    if (tok.startsWith("`") && tok.endsWith("`") && tok.length > 2) {
      return (
        <code
          key={i}
          className="rounded-[4px] bg-[var(--fill-pill)] px-1 py-0.5 font-mono text-[10.5px] text-[var(--text-primary)]"
        >
          {tok.slice(1, -1)}
        </code>
      );
    }
    return tok;
  });
}

export const UpdateBanner: React.FC = () => {
  const updateState = useAppStore((s) => s.updateState);
  const settingsOpen = useAppStore((s) => s.modals.settingsOpen);
  const downloadAndInstallUpdate = useAppStore((s) => s.downloadAndInstallUpdate);
  const dismissUpdateBanner = useAppStore((s) => s.dismissUpdateBanner);
  const openSettings = useAppStore((s) => s.openSettings);

  const [notesOpen, setNotesOpen] = useState(false);

  const check = updateState.lastCheck;
  const progress = updateState.progress;
  const isAvailable = check?.status === "update_available" && Boolean(check.latestVersion);
  const shouldShow = (isAvailable && !updateState.bannerDismissed) || updateState.installing;

  if (!shouldShow || !check || settingsOpen) return null;

  const isDone = progress?.stage === "done";
  const isError = progress?.stage === "error";
  const isActive =
    progress?.stage === "downloading" ||
    progress?.stage === "verifying" ||
    progress?.stage === "launching";
  const badgeText = verifiedLabel(check.verifiedSource);
  const pct = Math.max(0, Math.min(100, progress?.percent ?? 0));

  const releaseUrl =
    check.releaseUrl || `https://github.com/${check.repo || updateState.repo}/releases`;

  return (
    <aside
      data-testid="update-banner"
      role="status"
      aria-live="polite"
      className={cn(
        "animate-toast-in fixed bottom-4 right-4 z-40 w-[min(372px,calc(100vw-24px))] overflow-hidden rounded-[14px] border"
      )}
      style={{
        backgroundColor: "var(--surface-popover)",
        borderColor: "var(--border-strong)",
        boxShadow: "var(--shadow-popover)",
        transformOrigin: "bottom right",
      }}
    >
      <div className="p-3">
        {/* Header Row */}
        <div className="flex items-start justify-between gap-2.5">
          <div className="flex min-w-0 items-center gap-2.5">
            <div
              className="flex h-8 w-8 shrink-0 items-center justify-center rounded-[9px]"
              style={{
                backgroundColor: isError
                  ? "rgba(255,69,58,0.14)"
                  : isDone
                    ? "rgba(48,209,88,0.14)"
                    : "rgba(var(--accent-rgb),0.16)",
                color: isError
                  ? "var(--palette-red)"
                  : isDone
                    ? "var(--palette-green)"
                    : "var(--accent)",
              }}
            >
              {isActive ? (
                <Loader2 size={16} className="animate-spin" />
              ) : isDone ? (
                <CheckCircle2 size={16} />
              ) : (
                <ArrowDownCircle size={16} />
              )}
            </div>

            <div className="min-w-0">
              <div className="flex items-center gap-1.5">
                <span className="truncate text-[13px] font-semibold text-[var(--text-primary)]">
                  {isActive
                    ? progress?.stage === "verifying"
                      ? "Verifying update…"
                      : progress?.stage === "launching"
                        ? "Launching installer…"
                        : "Downloading update…"
                    : isDone
                      ? "Update ready"
                      : isError
                        ? "Update failed"
                        : "Update available"}
                </span>
                {check.latestVersion && (
                  <span
                    className="shrink-0 rounded-full px-1.5 py-0.5 text-[10px] font-semibold tabular-nums"
                    style={{
                      backgroundColor: "rgba(var(--accent-rgb),0.16)",
                      color: "var(--accent)",
                    }}
                  >
                    v{check.latestVersion}
                  </span>
                )}
              </div>

              <div className="mt-0.5 flex items-center gap-1.5 text-[11px] text-[var(--text-secondary)]">
                <span className="truncate tabular-nums">
                  {isActive || isDone || isError
                    ? progress?.message
                    : `v${check.currentVersion} → v${check.latestVersion}`}
                </span>
                {!isActive && !isError && badgeText && (
                  <span className="inline-flex shrink-0 items-center gap-0.5 text-[10.5px] text-[var(--palette-green)]">
                    <ShieldCheck size={11} />
                    {badgeText}
                  </span>
                )}
              </div>
            </div>
          </div>

          <button
            type="button"
            onClick={dismissUpdateBanner}
            aria-label="Dismiss update banner"
            className="press-scale inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-[6px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            <X size={13} />
          </button>
        </div>

        {/* Live Download / Verify Progress Bar */}
        {(isActive || isDone) && (
          <div className="mt-2.5">
            <div className="h-[3px] w-full overflow-hidden rounded-full bg-[var(--fill-pill)]">
              <div
                className="h-full w-full origin-left rounded-full"
                style={{
                  backgroundColor: isDone ? "var(--palette-green)" : "var(--accent)",
                  transform: `scaleX(${Math.max(0.04, pct / 100)})`,
                  transition: "transform 180ms var(--ease-quad-out)",
                }}
              />
            </div>
            <div className="mt-1 flex items-center justify-between text-[10.5px] tabular-nums text-[var(--text-tertiary)]">
              <span>
                {progress?.downloadedBytes
                  ? `${formatBytes(progress.downloadedBytes)}${
                      progress.totalBytes ? ` / ${formatBytes(progress.totalBytes)}` : ""
                    }`
                  : "Connecting to GitHub Releases…"}
              </span>
              <span>{Math.round(pct)}%</span>
            </div>
          </div>
        )}

        {/* Expandable Release Notes */}
        {notesOpen && check.releaseNotes && (
          <div
            className="animate-popover-in mt-2.5 max-h-[156px] overflow-y-auto rounded-[9px] border p-2.5 text-[11.5px] leading-relaxed text-[var(--text-secondary)]"
            style={{
              backgroundColor: "var(--surface-input)",
              borderColor: "var(--border-separator)",
            }}
          >
            {check.releaseNotes.split("\n").map((line, i) => {
              const trimmed = line.trim();
              if (!trimmed) return <div key={i} className="h-1.5" />;
              if (trimmed.startsWith("#")) {
                return (
                  <p key={i} className="font-semibold text-[var(--text-primary)] mb-1">
                    {renderInlineMarkdown(trimmed.replace(/^#+\s*/, ""))}
                  </p>
                );
              }
              if (/^[-*]\s+/.test(trimmed)) {
                return (
                  <div key={i} className="flex items-start gap-1.5 pl-1">
                    <span className="mt-[6px] h-1 w-1 shrink-0 rounded-full bg-[var(--text-tertiary)]" />
                    <span>{renderInlineMarkdown(trimmed.replace(/^[-*]\s+/, ""))}</span>
                  </div>
                );
              }
              return <p key={i}>{renderInlineMarkdown(trimmed)}</p>;
            })}
            <div className="mt-2 flex items-center justify-between border-t border-[var(--border-separator)] pt-2">
              <a
                href={releaseUrl}
                target="_blank"
                rel="noreferrer"
                className="inline-flex items-center gap-1 text-[11px] font-medium text-[var(--accent)] hover:underline"
              >
                <ExternalLink size={11} />
                View on GitHub
              </a>
              <button
                type="button"
                onClick={() => openSettings("software_update")}
                className="text-[11px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)] transition-colors"
              >
                Open Software Update
              </button>
            </div>
          </div>
        )}

        {/* Actions */}
        <div className="mt-2.5 flex items-center gap-1.5">
          {!isDone && (
            <button
              type="button"
              disabled={isActive || !check.downloadUrl}
              onClick={() => void downloadAndInstallUpdate(false)}
              className={cn(
                "press-scale inline-flex h-[28px] flex-1 items-center justify-center gap-1.5 rounded-[8px] px-3 text-[12px] font-semibold text-white transition-opacity",
                isActive ? "opacity-75 cursor-default" : "hover:opacity-90"
              )}
              style={{ backgroundColor: "var(--accent)" }}
            >
              {isActive && <Loader2 size={12.5} className="animate-spin" />}
              {isActive ? "Installing…" : isError ? "Retry Install" : "Install & Restart"}
            </button>
          )}
          <button
            type="button"
            onClick={() => setNotesOpen((v) => !v)}
            className="press-scale inline-flex h-[28px] items-center gap-1 rounded-[8px] bg-[var(--fill-pill)] px-2.5 text-[11.5px] font-medium text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)] transition-colors"
          >
            <FileText size={12} />
            {notesOpen ? "Hide Notes" : "Release Notes"}
          </button>
          <button
            type="button"
            onClick={dismissUpdateBanner}
            className="press-scale inline-flex h-[28px] items-center rounded-[8px] px-2 text-[11.5px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
          >
            {isDone ? "Close" : "Later"}
          </button>
        </div>
      </div>
    </aside>
  );
};
