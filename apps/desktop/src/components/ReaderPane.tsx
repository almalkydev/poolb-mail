import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  Archive,
  ArrowLeft,
  ArrowUpRight,
  Calendar,
  Check,
  CheckCircle2,
  Clock,
  Copy,
  Download,
  FileText,
  Forward,
  Image as ImageIcon,
  Languages,
  Loader2,
  Mail,
  MailOpen,
  MoreHorizontal,
  OctagonAlert,
  Paperclip,
  Printer,
  RefreshCw,
  Reply,
  ReplyAll,
  Send,
  ShieldCheck,
  ShieldAlert,
  Square,
  Star,
  Tag,
  Trash2,
  Undo2,
  X,
} from "lucide-react";
import type {
  EmailAddress,
  Message,
  ReplySuggestion,
  RewriteStyle,
  TranslationResult,
} from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { buildSandboxedEmailDocument } from "../lib/darkMail";
import {
  formatBytes,
  formatRelativeTime,
  getInitials,
  getThreadEffectiveLabelKeys,
  hashColor,
  LABEL_COLOR_HEX,
} from "../lib/format";
import { extractErrorMessage, isTauriRuntime, transport } from "../lib/transport";
import { SparkleIcon } from "./BrandMark";
import { openContextMenu, openContextMenuAt, type ContextMenuItem } from "./ContextMenu";

function escapeHtmlReply(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function prefixSubjectOnce(subject: string, prefix: "Re:" | "Fwd:"): string {
  const trimmed = (subject || "").trim();
  if (trimmed.toLowerCase().startsWith(prefix.toLowerCase())) return trimmed;
  return `${prefix} ${trimmed}`;
}

function resolveReplyTargets(msg: Message, ownEmail?: string | null): EmailAddress[] {
  const own = (ownEmail ?? "").trim().toLowerCase();
  if (msg.replyTo && msg.replyTo.length > 0) {
    return msg.replyTo;
  }
  if (own && msg.from.email.trim().toLowerCase() === own && msg.to.length > 0) {
    return msg.to;
  }
  return [msg.from];
}

function resolveReplyAllRecipients(
  msg: Message,
  ownEmail?: string | null
): { to: EmailAddress[]; cc: EmailAddress[] } {
  const own = (ownEmail ?? "").trim().toLowerCase();
  const seen = new Set<string>();
  const primary = resolveReplyTargets(msg, ownEmail);
  const to: EmailAddress[] = [];
  for (const addr of primary) {
    const key = addr.email.trim().toLowerCase();
    if (key && !seen.has(key)) {
      seen.add(key);
      to.push(addr);
    }
  }
  const cc: EmailAddress[] = [];
  for (const addr of [...msg.to, ...msg.cc]) {
    const key = addr.email.trim().toLowerCase();
    if (key && key !== own && !seen.has(key)) {
      seen.add(key);
      cc.push(addr);
    }
  }
  return { to, cc };
}

function buildReplyReferences(msg: Message): string[] {
  const refs = [...msg.references];
  if (msg.rfcMessageId && !refs.includes(msg.rfcMessageId)) {
    refs.push(msg.rfcMessageId);
  }
  return refs;
}

function extractUnsubscribeTarget(header: string): string | null {
  const matches = Array.from(header.matchAll(/<([^>]+)>/g)).map((m) => m[1].trim());
  const candidates = matches.length > 0 ? matches : [header.trim()];
  const httpsTarget = candidates.find((u) => /^https?:\/\//i.test(u));
  if (httpsTarget) return httpsTarget;
  const mailtoTarget = candidates.find((u) => /^mailto:/i.test(u));
  return mailtoTarget ?? null;
}

interface AutoSizeEmailFrameProps {
  messageId: string;
  srcDoc: string;
  onEmailContextMenu: (x: number, y: number, selectedText: string) => void;
}

/**
 * Zero-JS sandboxed email iframe that auto-fits its exact content height (eliminating wasted
 * vertical empty space and awkward nested scrollbars) and routes right-clicks + external links
 * cleanly through Poolb Mail instead of Edge's browser menu.
 */
const AutoSizeEmailFrame: React.FC<AutoSizeEmailFrameProps> = ({
  messageId,
  srcDoc,
  onEmailContextMenu,
}) => {
  const iframeRef = useRef<HTMLIFrameElement | null>(null);
  const [height, setHeight] = useState<number>(120);
  const ctxCbRef = useRef(onEmailContextMenu);
  ctxCbRef.current = onEmailContextMenu;

  const measure = () => {
    const iframe = iframeRef.current;
    const doc = iframe?.contentDocument;
    if (!doc?.body) return;
    // Measure actual bounding content bottom so tall empty layout containers never inflate height.
    const bodyScroll = doc.body.scrollHeight;
    const docScroll = doc.documentElement?.scrollHeight ?? 0;
    const contentHeight = Math.max(bodyScroll, docScroll);
    const clamped = Math.max(56, Math.min(contentHeight + 12, 4800));
    setHeight((prev) => (Math.abs(prev - clamped) > 2 ? clamped : prev));
  };

  useEffect(() => {
    const t1 = window.setTimeout(measure, 80);
    const t2 = window.setTimeout(measure, 360);
    return () => {
      window.clearTimeout(t1);
      window.clearTimeout(t2);
    };
  }, [srcDoc]);

  const handleLoad = () => {
    const iframe = iframeRef.current;
    const doc = iframe?.contentDocument;
    if (!iframe || !doc) return;

    measure();

    // Re-measure as images finish loading
    const imgs = Array.from(doc.querySelectorAll("img"));
    for (const img of imgs) {
      if (!img.complete) {
        img.addEventListener("load", measure, { once: true });
        img.addEventListener("error", measure, { once: true });
      }
    }

    // Intercept right-click inside email body -> show Poolb Email Context Menu instead of Edge menu
    doc.addEventListener("contextmenu", (ev: MouseEvent) => {
      ev.preventDefault();
      ev.stopPropagation();
      const rect = iframe.getBoundingClientRect();
      const sel = doc.getSelection()?.toString() ?? "";
      ctxCbRef.current(rect.left + ev.clientX, rect.top + ev.clientY, sel);
    });

    // Route external links inside email cleanly in Tauri WebView2
    if (isTauriRuntime()) {
      doc.addEventListener("click", (ev: MouseEvent) => {
        const target = ev.target as HTMLElement | null;
        const anchor = target?.closest?.("a[href]") as HTMLAnchorElement | null;
        if (!anchor) return;
        const href = anchor.getAttribute("href")?.trim();
        if (href && /^(https?:\/\/|mailto:)/i.test(href)) {
          ev.preventDefault();
          void transport.openExternalUrl(href);
        }
      });
    }
  };

  return (
    <iframe
      ref={iframeRef}
      title={`Message ${messageId}`}
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
      referrerPolicy="no-referrer"
      srcDoc={srcDoc}
      onLoad={handleLoad}
      className="block w-full border-0 bg-transparent"
      style={{ height, overflow: "hidden" }}
    />
  );
};

const REWRITE_STYLES: Array<{ style: RewriteStyle; label: string }> = [
  { style: "my_voice", label: "Sound Like Me" },
  { style: "shorter", label: "Shorter" },
  { style: "friendlier", label: "Friendlier" },
  { style: "formal", label: "More Formal" },
  { style: "proofread", label: "Fix Spelling" },
];

interface ReaderPaneProps {
  onBack?: () => void;
}

export const ReaderPane: React.FC<ReaderPaneProps> = ({ onBack }) => {
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const labels = useAppStore((s) => s.labels);
  const threads = useAppStore((s) => s.threads);
  const selectedThreadIds = useAppStore((s) => s.selectedThreadIds);
  const activeThread = useAppStore((s) => s.activeThread);
  const messages = useAppStore((s) => s.messages);

  const runBatchAction = useAppStore((s) => s.runBatchAction);
  const clearSelection = useAppStore((s) => s.clearSelection);
  const openCompose = useAppStore((s) => s.openCompose);
  const sendMail = useAppStore((s) => s.sendMail);
  const pushToast = useAppStore((s) => s.pushToast);

  const [expandedMsgIds, setExpandedMsgIds] = useState<Set<string>>(new Set());
  const [summaryText, setSummaryText] = useState<string | null>(null);
  const [summarizing, setSummarizing] = useState(false);
  const [translation, setTranslation] = useState<TranslationResult | null>(null);
  const [translating, setTranslating] = useState(false);
  const [showOriginal, setShowOriginal] = useState(false);
  const [allowedRemoteIds, setAllowedRemoteIds] = useState<Set<string>>(new Set());
  const [downloadedAtts, setDownloadedAtts] = useState<Set<string>>(new Set());
  const [rsvpOverrides, setRsvpOverrides] = useState<Record<string, string>>({});
  const [showLabelMenu, setShowLabelMenu] = useState(false);
  const [showSnoozeMenu, setShowSnoozeMenu] = useState(false);

  // Inline Reply + AutoSuggest + Ask AI Rewrite
  const [replyOpen, setReplyOpen] = useState(false);
  const [replyBody, setReplyBody] = useState("");
  const [prevReplyBody, setPrevReplyBody] = useState<string | null>(null);
  const [suggestions, setSuggestions] = useState<ReplySuggestion[]>([]);
  const [showAiBar, setShowAiBar] = useState(false);
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiBusy, setAiBusy] = useState(false);
  const [aiStatusText, setAiStatusText] = useState<string | null>(null);
  const [sendingReply, setSendingReply] = useState(false);
  const aiReqSeqRef = React.useRef(0);

  const lastMessage = messages[messages.length - 1];

  useEffect(() => {
    setSummaryText(activeThread?.aiSummary ?? null);
    setTranslation(null);
    setShowOriginal(false);
    setReplyOpen(false);
    setReplyBody("");
    setPrevReplyBody(null);
    setShowAiBar(false);
    if (messages.length > 0) {
      setExpandedMsgIds(new Set([messages[messages.length - 1].id]));
    }
  }, [activeThread?.id, messages.length]);

  useEffect(() => {
    if (!lastMessage || !settings.ai.enabled || !settings.autoSuggest.enabled) {
      setSuggestions([]);
      return;
    }
    if (lastMessage.category !== "primary") {
      setSuggestions([]);
      return;
    }
    let cancelled = false;
    transport
      .suggestReplies({ messageId: lastMessage.id, isFollowUp: false })
      .then((res) => {
        if (!cancelled) setSuggestions(res);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [lastMessage?.id, settings.ai.enabled, settings.autoSuggest.enabled]);

  const labelsByKey = useMemo(
    () => Object.fromEntries(labels.map((l) => [l.key, l])),
    [labels]
  );

  // 3-card Fanned Multi-Selection View (spec-ui Section 2.6.6)
  if (selectedThreadIds.length > 1) {
    const selectedThreads = threads.filter((t) => selectedThreadIds.includes(t.id));
    const previewCards = selectedThreads.slice(0, 3);
    const rotations = [0, -1.6, 1.9];
    return (
      <section
        className="poolb-pane flex flex-1 flex-col items-center justify-center rounded-[10px] border border-[var(--border-edge)] p-8 select-none"
        style={{ backgroundColor: "var(--surface-reader)" }}
      >
        <div className="relative mb-8 h-[140px] w-[300px]">
          {previewCards
            .slice()
            .reverse()
            .map((t, revIdx) => {
              const i = previewCards.length - 1 - revIdx;
              return (
                <div
                  key={t.id}
                  style={{
                    transform: `translateY(${-10 * i}px) scale(${1 - 0.055 * i}) rotate(${rotations[i] ?? 0}deg)`,
                    transition: "transform 380ms var(--ease-back-soft)",
                    backgroundColor: "var(--surface-elevated)",
                    boxShadow: "var(--shadow-popover)",
                  }}
                  className="absolute inset-x-0 bottom-0 rounded-[14px] border border-[var(--border-strong)] p-4"
                >
                  <div className="text-[12px] font-semibold text-[var(--text-primary)] truncate">
                    {t.lastSender.name ?? t.lastSender.email}
                  </div>
                  <div className="mt-0.5 text-[12px] text-[var(--text-secondary)] truncate">
                    {t.subject}
                  </div>
                  <div className="mt-1.5 text-[11px] text-[var(--text-tertiary)] line-clamp-2">
                    {t.snippet}
                  </div>
                </div>
              );
            })}
        </div>

        <h2 className="font-editorial text-[30px] text-[var(--text-primary)]">
          {selectedThreadIds.length} messages selected
        </h2>

        <div className="mt-6 flex flex-wrap items-center justify-center gap-2">
          <button
            type="button"
            onClick={() => void runBatchAction("archive")}
            className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
          >
            <Archive size={14} /> Archive
          </button>
          <button
            type="button"
            onClick={() => void runBatchAction("trash")}
            className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium text-[var(--palette-red)] hover:bg-[var(--fill-pill-hover)]"
          >
            <Trash2 size={14} /> Delete
          </button>
          <button
            type="button"
            onClick={() => void runBatchAction("mark_read")}
            className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
          >
            <MailOpen size={14} /> Mark Read
          </button>
          <button
            type="button"
            onClick={() => void runBatchAction("star")}
            className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
          >
            <Star size={14} /> Star
          </button>
          <button
            type="button"
            onClick={clearSelection}
            className="inline-flex h-[34px] items-center gap-1.5 rounded-full px-3 text-[12.5px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
          >
            Clear Selection
          </button>
        </div>
      </section>
    );
  }

  if (!activeThread) {
    return (
      <section
        className="poolb-pane flex flex-1 flex-col items-center justify-center rounded-[10px] border border-[var(--border-edge)] p-8 text-center select-none"
        style={{ backgroundColor: "var(--surface-reader)" }}
      >
        <Mail size={40} strokeWidth={1.3} className="mb-3 opacity-20" />
        <p className="text-[15px] font-semibold text-[var(--text-primary)]">No Conversation Selected</p>
        <p className="mt-1 text-[12.5px] text-[var(--text-secondary)]">
          Select a thread from the list or press <kbd className="rounded bg-[var(--fill-pill)] px-1.5 py-0.5 text-[11px]">Ctrl+K</kbd> to search.
        </p>
      </section>
    );
  }

  const handleSummarize = async () => {
    setSummarizing(true);
    try {
      const text = await transport.summarizeThread({
        messageId: lastMessage?.id ?? null,
        threadId: activeThread.id,
        forceRefresh: true,
      });
      setSummaryText(text);
    } catch (err) {
      pushToast({
        label: extractErrorMessage(err),
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 6000,
      });
    } finally {
      setSummarizing(false);
    }
  };

  const handleTranslate = async () => {
    if (!lastMessage) return;
    setTranslating(true);
    try {
      const res = await transport.translateMessage({
        messageId: lastMessage.id,
        targetLanguage: settings.translation.targetLanguage,
        allowAiFallback: settings.translation.allowAiFallback,
      });
      setTranslation(res);
      setShowOriginal(false);
    } catch (err) {
      pushToast({
        label: extractErrorMessage(err),
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 6000,
      });
    } finally {
      setTranslating(false);
    }
  };

  const handleCancelInlineAi = () => {
    aiReqSeqRef.current += 1;
    setAiBusy(false);
    setAiStatusText(null);
    void transport.cancelAiInline().catch(() => {});
  };

  const handleRewrite = async (style: RewriteStyle) => {
    if (!replyBody.trim() || aiBusy) return;
    const seq = ++aiReqSeqRef.current;
    const label = REWRITE_STYLES.find((r) => r.style === style)?.label ?? "Rewriting";
    setAiBusy(true);
    setAiStatusText(`Applying "${label}"…`);
    const snapshot = replyBody;
    setPrevReplyBody(snapshot);
    try {
      const next = await transport.rewriteText({
        text: snapshot,
        style,
        accountId: activeThread.accountId,
        recipientEmail: lastMessage?.from.email ?? null,
        hasSignature: false,
      });
      if (seq !== aiReqSeqRef.current) return;
      if (next && next.trim()) setReplyBody(next);
    } catch (err) {
      if (seq !== aiReqSeqRef.current) return;
      const msg = extractErrorMessage(err);
      if (!msg.toLowerCase().includes("cancel")) {
        pushToast({
          label: msg,
          kind: "move",
          undoToken: null,
          expiresAt: Date.now() + 6000,
        });
      }
    } finally {
      if (seq === aiReqSeqRef.current) {
        setAiBusy(false);
        setAiStatusText(null);
      }
    }
  };

  const handleExpandSuggestion = async (instruction: string, isGist: boolean) => {
    if (!lastMessage || aiBusy) return;
    const seq = ++aiReqSeqRef.current;
    setReplyOpen(true);
    setAiBusy(true);
    setAiStatusText("Drafting reply…");
    const snapshot = replyBody;
    setPrevReplyBody(snapshot || null);
    try {
      const expanded = await transport.expandReply({
        messageId: lastMessage.id,
        instruction,
        isSuggestionGist: isGist,
        replyMode: "reply",
        existingDraft: snapshot || null,
        hasSignature: false,
      });
      if (seq !== aiReqSeqRef.current) return;
      if (expanded && expanded.trim()) {
        setReplyBody(expanded);
        setAiPrompt("");
      }
    } catch (err) {
      if (seq !== aiReqSeqRef.current) return;
      const msg = extractErrorMessage(err);
      if (!msg.toLowerCase().includes("cancel")) {
        pushToast({
          label: msg,
          kind: "move",
          undoToken: null,
          expiresAt: Date.now() + 6000,
        });
      }
    } finally {
      if (seq === aiReqSeqRef.current) {
        setAiBusy(false);
        setAiStatusText(null);
      }
    }
  };

  const handleSendInlineReply = async () => {
    if (!lastMessage || !replyBody.trim()) return;
    setSendingReply(true);
    try {
      const replyTargets = resolveReplyTargets(lastMessage, account?.email);
      await sendMail({
        accountId: activeThread.accountId,
        aliasId: null,
        draftId: null,
        to: replyTargets,
        cc: [],
        bcc: [],
        subject: prefixSubjectOnce(activeThread.subject, "Re:"),
        htmlBody: `<p>${escapeHtmlReply(replyBody).replace(/\n/g, "<br/>")}</p>`,
        plainBody: replyBody,
        inReplyTo: lastMessage.rfcMessageId,
        references: buildReplyReferences(lastMessage),
        answeringMessageId: lastMessage.id,
        attachments: [],
        scheduledAt: null,
        undoDelaySecs: null,
      });
      setReplyBody("");
      setReplyOpen(false);
    } catch (err) {
      pushToast({
        label: `Reply failed: ${extractErrorMessage(err)}`,
        kind: "send",
        undoToken: null,
        expiresAt: Date.now() + 5000,
      });
    } finally {
      setSendingReply(false);
    }
  };

  const handleDownloadAttachment = async (att: Message["attachments"][number]) => {
    if (!att.blobHash) {
      pushToast({
        label: `"${att.filename}" has no local cached copy yet — try syncing the message.`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4000,
      });
      return;
    }
    try {
      const data = await transport.readAttachmentBlob({
        blobHash: att.blobHash,
        filename: att.filename,
        contentType: att.contentType,
      });
      const bin = atob(data.dataBase64);
      const bytes = new Uint8Array(bin.length);
      for (let i = 0; i < bin.length; i++) bytes[i] = bin.charCodeAt(i);
      const blob = new Blob([bytes], { type: data.contentType || "application/octet-stream" });
      const url = URL.createObjectURL(blob);
      const a = document.createElement("a");
      a.href = url;
      a.download = data.filename || att.filename || "attachment";
      document.body.appendChild(a);
      a.click();
      a.remove();
      window.setTimeout(() => URL.revokeObjectURL(url), 5000);
      setDownloadedAtts((prev) => new Set(prev).add(att.id));
      pushToast({
        label: `Saved "${att.filename}"`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 3000,
      });
    } catch (err) {
      pushToast({
        label: `Could not download "${att.filename}": ${extractErrorMessage(err)}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 4500,
      });
    }
  };

  const isDarkTheme =
    settings.appearance.theme === "dark" ||
    (settings.appearance.theme === "system" &&
      typeof window !== "undefined" &&
      window.matchMedia("(prefers-color-scheme: dark)").matches);
  const useDarkEmail = isDarkTheme && settings.reading.darkModeForEmails;
  const readerBg = isDarkTheme ? settings.appearance.surfacesDark.reader : settings.appearance.surfacesLight.reader;
  const account = accounts.find((a) => a.id === activeThread.accountId);

  return (
    <section
      aria-label="Email Thread Reader"
      className="poolb-pane flex min-w-[380px] flex-1 flex-col overflow-hidden rounded-[10px] border border-[var(--border-edge)]"
      style={{ backgroundColor: "var(--surface-reader)" }}
    >
      {/* Top Action Toolbar (62px) */}
      <div className="flex h-[62px] shrink-0 items-center justify-between gap-2 border-b border-[var(--border-separator)] px-4">
        <div className="flex items-center gap-2">
          {onBack && (
            <button
              type="button"
              onClick={onBack}
              title="Back to List (Esc)"
              className="inline-flex h-[36px] items-center gap-1 rounded-full bg-[var(--fill-pill)] px-3 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
            >
              <ArrowLeft size={14} /> Back
            </button>
          )}

          {/* Left Group 1: Archive, Snooze, Junk, Delete */}
          <div className="relative flex items-center gap-0.5 rounded-[18px] bg-[var(--fill-pill)] p-1">
            <button
              type="button"
              onClick={() => void runBatchAction("archive", [activeThread.id])}
              title="Archive (E)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <Archive size={15} />
            </button>
            <button
              type="button"
              onClick={() => setShowSnoozeMenu((v) => !v)}
              title="Snooze (H)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <Clock size={15} />
            </button>
            <button
              type="button"
              onClick={() => void runBatchAction("mark_junk", [activeThread.id])}
              title="Mark Junk (!)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <OctagonAlert size={15} />
            </button>
            <button
              type="button"
              onClick={() => void runBatchAction("trash", [activeThread.id])}
              title="Delete"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--palette-red)]"
            >
              <Trash2 size={15} />
            </button>

            {showSnoozeMenu && (
              <div
                className="animate-modal-in absolute left-0 top-[42px] z-30 w-[200px] rounded-[12px] p-1.5"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                {[
                  { label: "Later Today (3h)", ms: Date.now() + 3 * 3_600_000 },
                  { label: "Tomorrow 8:00 AM", ms: Date.now() + 24 * 3_600_000 },
                  { label: "Next Week", ms: Date.now() + 7 * 86_400_000 },
                ].map((opt) => (
                  <button
                    key={opt.label}
                    type="button"
                    onClick={() => {
                      setShowSnoozeMenu(false);
                      void runBatchAction("snooze", [activeThread.id], { snoozeUntil: opt.ms });
                    }}
                    className="flex w-full items-center justify-between rounded-[8px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)]"
                  >
                    <span>{opt.label}</span>
                    <Clock size={12} className="text-[var(--palette-orange)]" />
                  </button>
                ))}
              </div>
            )}
          </div>

          {/* Left Group 2: Labels, Star */}
          <div className="relative flex items-center gap-0.5 rounded-[18px] bg-[var(--fill-pill)] p-1">
            <button
              type="button"
              onClick={() => setShowLabelMenu((v) => !v)}
              title="Labels (L)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <Tag size={15} />
            </button>
            <button
              type="button"
              onClick={() =>
                void runBatchAction(activeThread.isStarred ? "unstar" : "star", [activeThread.id])
              }
              title="Star (S)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--palette-yellow)]"
            >
              <Star
                size={15}
                fill={activeThread.isStarred ? "#FFD60A" : "none"}
                color={activeThread.isStarred ? "#FFD60A" : "currentColor"}
              />
            </button>

            {showLabelMenu && (
              <div
                className="animate-modal-in absolute left-0 top-[42px] z-30 w-[210px] rounded-[12px] p-1.5"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                {labels.map((lbl) => {
                  const effectiveLabels = getThreadEffectiveLabelKeys(activeThread);
                  const active = effectiveLabels.includes(lbl.key);
                  const hex = LABEL_COLOR_HEX[lbl.color] ?? "#2973EB";
                  return (
                    <button
                      key={lbl.key}
                      type="button"
                      onClick={() => {
                        setShowLabelMenu(false);
                        void runBatchAction(active ? "remove_label" : "add_label", [activeThread.id], {
                          labelKey: lbl.key,
                        });
                      }}
                      className="flex w-full items-center justify-between rounded-[8px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)]"
                    >
                      <span className="flex items-center gap-2">
                        <span className="h-2.5 w-2.5 rounded-full" style={{ backgroundColor: hex }} />
                        <span>{lbl.name}</span>
                      </span>
                      {active && <Check size={13} className="text-[var(--accent)]" />}
                    </button>
                  );
                })}
              </div>
            )}
          </div>
        </div>

        {/* Right Groups: Summarize, Translate, Mark Unread, Print, More */}
        <div className="flex items-center gap-2">
          <div className="flex items-center gap-0.5 rounded-[18px] bg-[var(--fill-pill)] p-1">
            {settings.ai.enabled && (
              <button
                type="button"
                onClick={() => void handleSummarize()}
                title="AI Summary"
                className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--palette-purple)] hover:bg-[var(--fill-hover)]"
              >
                <SparkleIcon size={14} />
              </button>
            )}
            <button
              type="button"
              onClick={() => void handleTranslate()}
              title="Translate Message"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <Languages size={15} />
            </button>
          </div>

          <div className="flex items-center gap-0.5 rounded-[18px] bg-[var(--fill-pill)] p-1">
            <button
              type="button"
              onClick={() =>
                void runBatchAction(activeThread.isRead ? "mark_unread" : "mark_read", [activeThread.id])
              }
              title="Toggle Read/Unread (U)"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              {activeThread.isRead ? <Mail size={15} /> : <MailOpen size={15} />}
            </button>
            <button
              type="button"
              onClick={() => window.print()}
              title="Print"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <Printer size={15} />
            </button>
            <button
              type="button"
              onClick={(e) => {
                const rect = e.currentTarget.getBoundingClientRect();
                openContextMenuAt(rect.right - 200, rect.bottom + 6, [
                  { kind: "header", id: "hdr-more-thr", label: "Conversation Actions" },
                  {
                    id: "more-copy-subj",
                    label: "Copy Subject",
                    icon: <Copy size={13.5} />,
                    onSelect: () => {
                      void navigator.clipboard?.writeText(activeThread.subject);
                      pushToast({
                        label: "Subject copied",
                        kind: "move",
                        undoToken: null,
                        expiresAt: Date.now() + 2000,
                      });
                    },
                  },
                  {
                    id: "more-copy-sender",
                    label: "Copy Sender Email",
                    icon: <Copy size={13.5} />,
                    onSelect: () => {
                      const email = lastMessage?.from.email ?? activeThread.lastSender.email;
                      void navigator.clipboard?.writeText(email);
                      pushToast({
                        label: `Copied ${email}`,
                        kind: "move",
                        undoToken: null,
                        expiresAt: Date.now() + 2000,
                      });
                    },
                  },
                  { kind: "separator", id: "sep-more-1" },
                  {
                    id: "more-read",
                    label: activeThread.isRead ? "Mark as Unread" : "Mark as Read",
                    icon: activeThread.isRead ? <Mail size={13.5} /> : <MailOpen size={13.5} />,
                    onSelect: () =>
                      void runBatchAction(
                        activeThread.isRead ? "mark_unread" : "mark_read",
                        [activeThread.id]
                      ),
                  },
                  {
                    id: "more-junk",
                    label: "Mark as Junk",
                    icon: <OctagonAlert size={13.5} />,
                    onSelect: () => void runBatchAction("mark_junk", [activeThread.id]),
                  },
                  {
                    id: "more-delete",
                    label: "Delete Conversation",
                    icon: <Trash2 size={13.5} />,
                    danger: true,
                    onSelect: () => void runBatchAction("trash", [activeThread.id]),
                  },
                ]);
              }}
              title="More Actions"
              className="inline-flex h-[28px] w-[30px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              <MoreHorizontal size={15} />
            </button>
          </div>
        </div>
      </div>

      {/* Scrollable Thread Content */}
      <div className="flex-1 overflow-y-auto px-6 py-5">
        <div
          className={cn(
            "max-w-[1200px] space-y-4",
            settings.reading.readerAlignment === "center" && "mx-auto"
          )}
        >
          {/* Subject & Labels Strip */}
          <div>
            <h1 className="font-display text-[20px] font-bold leading-snug text-[var(--text-primary)] select-text">
              {activeThread.subject}
            </h1>
            <div className="mt-2 flex flex-wrap items-center gap-1.5">
              {account && (
                <span className="rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--text-secondary)]">
                  {account.accountName}
                </span>
              )}
              {getThreadEffectiveLabelKeys(activeThread).map((lk) => {
                const lbl = labelsByKey[lk];
                if (!lbl) return null;
                const hex = LABEL_COLOR_HEX[lbl.color] ?? "#2973EB";
                return (
                  <span
                    key={lk}
                    style={{ backgroundColor: `${hex}28`, color: hex }}
                    className="inline-flex h-[22px] items-center gap-1 rounded-[11px] px-2.5 text-[11px] font-semibold"
                  >
                    {lbl.name}
                    <button
                      type="button"
                      onClick={() =>
                        void runBatchAction("remove_label", [activeThread.id], { labelKey: lk })
                      }
                      className="hover:opacity-75"
                    >
                      <X size={11} />
                    </button>
                  </span>
                );
              })}
            </div>
          </div>

          {/* AISummaryBox with animated AIBorder & ShimmerLines */}
          {(summarizing || summaryText) && (
            <div
              className={cn(
                "rounded-[16px] p-4",
                summarizing ? "ai-border-active" : "border border-[var(--border-separator)] bg-[var(--surface-settings-card)]"
              )}
            >
              <div className="mb-2 flex items-center justify-between">
                <div className="flex items-center gap-1.5 text-[12px] font-semibold text-[var(--palette-purple)]">
                  <SparkleIcon size={13} />
                  <span>AI Summary</span>
                </div>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    onClick={() => void handleSummarize()}
                    className="rounded-full p-1 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    title="Regenerate"
                  >
                    <RefreshCw size={12} className={cn(summarizing && "animate-spin")} />
                  </button>
                  <button
                    type="button"
                    onClick={() => setSummaryText(null)}
                    className="rounded-full p-1 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    title="Dismiss"
                  >
                    <X size={12} />
                  </button>
                </div>
              </div>
              {summarizing ? (
                <div className="space-y-2">
                  <div className="shimmer-line h-3 w-11/12 rounded" />
                  <div className="shimmer-line h-3 w-4/5 rounded" style={{ animationDelay: "120ms" }} />
                </div>
              ) : (
                <p className="text-[13px] leading-relaxed text-[var(--text-primary)]/90 whitespace-pre-line">
                  {summaryText}
                </p>
              )}
            </div>
          )}

          {/* TranslationCard */}
          {(translating || translation) && (
            <div className="rounded-[16px] border border-[var(--palette-blue)]/30 bg-[var(--palette-blue)]/8 p-4">
              <div className="mb-2 flex items-center justify-between">
                <div className="flex items-center gap-2 text-[12px] font-semibold text-[var(--palette-blue)]">
                  <Languages size={14} />
                  <span>
                    {translating
                      ? "Translating…"
                      : `Translated from ${translation?.sourceLanguage.toUpperCase()} → ${translation?.targetLanguage.toUpperCase()} (${translation?.engine === "offline_bergamot" ? "Offline Neural" : "AI"})`}
                  </span>
                </div>
                {translation && (
                  <div className="flex items-center gap-2">
                    <button
                      type="button"
                      onClick={() => setShowOriginal((v) => !v)}
                      className="rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium hover:bg-[var(--fill-pill-hover)]"
                    >
                      {showOriginal ? "Show Translation" : "Show Original"}
                    </button>
                    <button
                      type="button"
                      onClick={() => setTranslation(null)}
                      className="text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    >
                      <X size={13} />
                    </button>
                  </div>
                )}
              </div>
              {!translating && translation && !showOriginal && (
                <p className="text-[13.5px] leading-relaxed text-[var(--text-primary)] whitespace-pre-line select-text">
                  {translation.translatedText ||
                    (translation.translatedHtml
                      ? translation.translatedHtml.replace(/<[^>]+>/g, " ").replace(/\s+/g, " ").trim()
                      : "")}
                </p>
              )}
            </div>
          )}

          {/* Thread Messages Stack */}
          <div className="space-y-3">
            {messages.map((msg) => {
              const expanded = expandedMsgIds.has(msg.id);
              const senderName = msg.from.name || msg.from.email;
              const avatarBg = hashColor(msg.from.email);
              const remoteAllowed =
                settings.security.alwaysLoadRemoteImages ||
                allowedRemoteIds.has(msg.id) ||
                !msg.remoteImagesBlocked;

              if (!expanded) {
                return (
                  <button
                    key={msg.id}
                    type="button"
                    onClick={() =>
                      setExpandedMsgIds((prev) => {
                        const next = new Set(prev);
                        next.add(msg.id);
                        return next;
                      })
                    }
                    className="flex h-[56px] w-full items-center gap-3 rounded-[12px] bg-[var(--surface-settings-card)] px-4 text-left hover:bg-[var(--fill-hover)] transition-colors"
                  >
                    <div
                      style={{ background: `linear-gradient(180deg, ${avatarBg}, ${avatarBg}cc)` }}
                      className="flex h-[32px] w-[32px] shrink-0 items-center justify-center rounded-full text-[11px] font-bold text-white"
                    >
                      {getInitials(senderName)}
                    </div>
                    <div className="min-w-0 flex-1">
                      <div className="flex items-center justify-between gap-2">
                        <span className="text-[13px] font-semibold truncate">{senderName}</span>
                        <span className="text-[11.5px] text-[var(--text-secondary)] shrink-0">
                          {formatRelativeTime(msg.date)}
                        </span>
                      </div>
                      <p className="truncate text-[12px] text-[var(--text-secondary)]">{msg.snippet}</p>
                    </div>
                  </button>
                );
              }

              const srcDoc = buildSandboxedEmailDocument({
                html: msg.sanitizedHtml || `<p>${msg.plainText ?? msg.snippet}</p>`,
                darkMode: useDarkEmail,
                readerBg,
                emailScale: settings.appearance.emailScale,
                allowRemoteImages: remoteAllowed,
              });

              const rsvpStatus = rsvpOverrides[msg.id] ?? msg.calendarInvite?.myRsvp ?? "needs_action";

              const buildMessageContextItems = (selectedText = ""): ContextMenuItem[] => {
                const items: ContextMenuItem[] = [];
                if (selectedText.trim()) {
                  items.push(
                    {
                      id: "msg-copy-sel",
                      label: "Copy",
                      icon: <Copy size={13.5} />,
                      shortcut: "Ctrl+C",
                      onSelect: () => {
                        void navigator.clipboard?.writeText(selectedText);
                      },
                    },
                    { kind: "separator", id: "sep-msg-copy" }
                  );
                }
                items.push(
                  {
                    id: "msg-reply",
                    label: "Reply",
                    icon: <Reply size={13.5} />,
                    shortcut: "R",
                    onSelect: () => setReplyOpen(true),
                  },
                  {
                    id: "msg-reply-all",
                    label: "Reply All",
                    icon: <ReplyAll size={13.5} />,
                    shortcut: "A",
                    onSelect: () => {
                      const rec = resolveReplyAllRecipients(msg, account?.email);
                      openCompose({
                        accountId: msg.accountId,
                        to: rec.to,
                        cc: rec.cc,
                        subject: prefixSubjectOnce(msg.subject, "Re:"),
                        inReplyTo: msg.rfcMessageId,
                        references: buildReplyReferences(msg),
                        replyToMessageId: msg.id,
                        replyMode: "reply_all",
                      });
                    },
                  },
                  {
                    id: "msg-forward",
                    label: "Forward",
                    icon: <Forward size={13.5} />,
                    shortcut: "F",
                    onSelect: () =>
                      openCompose({
                        accountId: msg.accountId,
                        subject: prefixSubjectOnce(msg.subject, "Fwd:"),
                        body: msg.plainText ?? msg.snippet,
                        replyMode: "forward",
                      }),
                  },
                  { kind: "separator", id: "sep-msg-ai" },
                  {
                    id: "msg-summarize",
                    label: "Summarize with AI",
                    icon: <SparkleIcon size={13} />,
                    onSelect: () => void handleSummarize(),
                  },
                  {
                    id: "msg-translate",
                    label: "Translate Email",
                    icon: <Languages size={13.5} />,
                    onSelect: () => void handleTranslate(),
                  },
                  { kind: "separator", id: "sep-msg-actions" },
                  {
                    id: "msg-unread",
                    label: activeThread.isRead ? "Mark as Unread" : "Mark as Read",
                    icon: activeThread.isRead ? <Mail size={13.5} /> : <MailOpen size={13.5} />,
                    onSelect: () =>
                      void runBatchAction(
                        activeThread.isRead ? "mark_unread" : "mark_read",
                        [activeThread.id]
                      ),
                  },
                  {
                    id: "msg-star",
                    label: activeThread.isStarred ? "Remove Star" : "Star",
                    icon: <Star size={13.5} />,
                    onSelect: () =>
                      void runBatchAction(
                        activeThread.isStarred ? "unstar" : "star",
                        [activeThread.id]
                      ),
                  },
                  {
                    id: "msg-archive",
                    label: "Archive",
                    icon: <Archive size={13.5} />,
                    shortcut: "E",
                    onSelect: () => void runBatchAction("archive", [activeThread.id]),
                  },
                  {
                    id: "msg-print",
                    label: "Print Email",
                    icon: <Printer size={13.5} />,
                    onSelect: () => window.print(),
                  },
                  { kind: "separator", id: "sep-msg-del" },
                  {
                    id: "msg-delete",
                    label: "Delete",
                    icon: <Trash2 size={13.5} />,
                    danger: true,
                    onSelect: () => void runBatchAction("trash", [activeThread.id]),
                  }
                );
                return items;
              };

              return (
                <article
                  key={msg.id}
                  onContextMenu={(e) =>
                    openContextMenu(
                      e,
                      buildMessageContextItems(window.getSelection()?.toString() ?? "")
                    )
                  }
                  className="rounded-[14px] border border-[var(--border-separator)] bg-[var(--surface-settings-card)]/40 p-4"
                >
                  {/* Message Header */}
                  <div className="flex items-start justify-between gap-3">
                    <div className="flex items-center gap-3 min-w-0">
                      <div
                        style={{ background: `linear-gradient(180deg, ${avatarBg}, ${avatarBg}cc)` }}
                        className="flex h-[40px] w-[40px] shrink-0 items-center justify-center rounded-full text-[13px] font-bold text-white"
                      >
                        {getInitials(senderName)}
                      </div>
                      <div className="min-w-0">
                        <div className="flex items-center gap-2 flex-wrap">
                          <span className="text-[14px] font-semibold text-[var(--text-primary)]">
                            {senderName}
                          </span>
                          <span className="text-[12px] text-[var(--text-secondary)] truncate">
                            &lt;{msg.from.email}&gt;
                          </span>
                          {msg.authStatus?.dmarc === "pass" && (
                            <span
                              title={msg.authStatus.summary ?? "SPF, DKIM & DMARC Verified"}
                              className="inline-flex items-center gap-0.5 rounded-full bg-[var(--palette-green)]/15 px-1.5 py-0.2 text-[10px] font-semibold text-[var(--palette-green)]"
                            >
                              <ShieldCheck size={11} /> Verified
                            </span>
                          )}
                        </div>
                        <div className="text-[11.5px] text-[var(--text-secondary)] truncate">
                          To: {msg.to.map((r) => r.name || r.email).join(", ")}
                          {msg.cc.length > 0 && ` · Cc: ${msg.cc.map((r) => r.name || r.email).join(", ")}`}
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-1 shrink-0">
                      <span className="mr-1.5 text-[11.5px] text-[var(--text-secondary)]">
                        {new Date(msg.date).toLocaleString([], {
                          month: "short",
                          day: "numeric",
                          hour: "numeric",
                          minute: "2-digit",
                        })}
                      </span>
                      <button
                        type="button"
                        onClick={() => setReplyOpen(true)}
                        title="Reply (R)"
                        className="rounded-full p-1.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      >
                        <Reply size={14} />
                      </button>
                      <button
                        type="button"
                        onClick={() => {
                          const rec = resolveReplyAllRecipients(msg, account?.email);
                          openCompose({
                            accountId: msg.accountId,
                            to: rec.to,
                            cc: rec.cc,
                            subject: prefixSubjectOnce(msg.subject, "Re:"),
                            inReplyTo: msg.rfcMessageId,
                            references: buildReplyReferences(msg),
                            replyToMessageId: msg.id,
                            replyMode: "reply_all",
                          });
                        }}
                        title="Reply All (A)"
                        className="rounded-full p-1.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      >
                        <ReplyAll size={14} />
                      </button>
                      <button
                        type="button"
                        onClick={() =>
                          openCompose({
                            accountId: msg.accountId,
                            subject: prefixSubjectOnce(msg.subject, "Fwd:"),
                            body: msg.plainText ?? msg.snippet,
                            replyMode: "forward",
                          })
                        }
                        title="Forward (F)"
                        className="rounded-full p-1.5 text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      >
                        <Forward size={14} />
                      </button>
                    </div>
                  </div>

                  {/* Privacy Tracker Shield & Info Row */}
                  {(msg.trackingBlockedCount > 0 ||
                    (!remoteAllowed && msg.remoteImagesCount > 0) ||
                    msg.listUnsubscribe ||
                    msg.phishingWarnings.length > 0) && (
                    <div className="mt-3 flex flex-wrap items-center gap-2">
                      {msg.trackingBlockedCount > 0 && (
                        <span
                          title={`Blocked tracker domains:\n${msg.blockedTrackerDomains.join("\n")}`}
                          className="inline-flex items-center gap-1.5 rounded-full bg-[var(--palette-teal)]/15 px-2.5 py-1 text-[11.5px] font-medium text-[var(--palette-teal)]"
                        >
                          <ShieldCheck size={13} />
                          {msg.trackingBlockedCount} {msg.trackingBlockedCount === 1 ? "tracker" : "trackers"} blocked
                        </span>
                      )}

                      {!remoteAllowed && msg.remoteImagesCount > 0 && (
                        <div className="inline-flex items-center gap-2 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11.5px] text-[var(--text-secondary)]">
                          <ImageIcon size={12} />
                          <span>Remote images hidden</span>
                          <button
                            type="button"
                            onClick={() =>
                              setAllowedRemoteIds((prev) => new Set(prev).add(msg.id))
                            }
                            className="font-semibold text-[var(--accent)] hover:underline"
                          >
                            Load images
                          </button>
                        </div>
                      )}

                      {msg.listUnsubscribe && (
                        <button
                          type="button"
                          onClick={() => {
                            const target = extractUnsubscribeTarget(msg.listUnsubscribe!);
                            if (target) {
                              void transport.openExternalUrl(target);
                              pushToast({
                                label: `Opened unsubscribe link for ${msg.from.email}`,
                                kind: "move",
                                undoToken: null,
                                expiresAt: Date.now() + 3500,
                              });
                            } else {
                              pushToast({
                                label: "No valid unsubscribe link in message headers",
                                kind: "move",
                                undoToken: null,
                                expiresAt: Date.now() + 3000,
                              });
                            }
                          }}
                          className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        >
                          Unsubscribe
                        </button>
                      )}

                      {msg.phishingWarnings.length > 0 && (
                        <span className="inline-flex items-center gap-1.5 rounded-full bg-[var(--palette-red)]/15 px-2.5 py-1 text-[11.5px] font-semibold text-[var(--palette-red)]">
                          <ShieldAlert size={13} />
                          {msg.phishingWarnings[0].message}
                        </span>
                      )}
                    </div>
                  )}

                  {/* Inline Calendar Invite (.ics) RSVP Card */}
                  {msg.calendarInvite && (
                    <div className="mt-3 flex flex-wrap items-center justify-between gap-3 rounded-[12px] border border-[var(--palette-blue)]/30 bg-[var(--palette-blue)]/8 px-4 py-3">
                      <div className="flex items-start gap-3">
                        <Calendar size={18} className="mt-0.5 text-[var(--palette-blue)] shrink-0" />
                        <div>
                          <div className="text-[13.5px] font-semibold text-[var(--text-primary)]">
                            {msg.calendarInvite.title}
                          </div>
                          <div className="text-[12px] text-[var(--text-secondary)]">
                            {new Date(msg.calendarInvite.startAt).toLocaleString([], {
                              weekday: "short",
                              month: "short",
                              day: "numeric",
                              hour: "numeric",
                              minute: "2-digit",
                            })}
                            {msg.calendarInvite.location ? ` · ${msg.calendarInvite.location}` : ""}
                          </div>
                        </div>
                      </div>
                      <div className="flex items-center gap-1.5">
                        {(["accepted", "tentative", "declined"] as const).map((st) => (
                          <button
                            key={st}
                            type="button"
                            onClick={async () => {
                              setRsvpOverrides((p) => ({ ...p, [msg.id]: st }));
                              const inv = msg.calendarInvite;
                              if (inv) {
                                try {
                                  const calId =
                                    useAppStore.getState().calendars[0]?.id ?? "cal_local";
                                  const evId = `ics_${inv.icalUid || msg.id}`;
                                  await useAppStore.getState().saveCalendarEvent({
                                    id: evId,
                                    calendarId: calId,
                                    accountId: msg.accountId,
                                    source: "local",
                                    remoteId: null,
                                    remoteEtag: null,
                                    icalUid: inv.icalUid,
                                    title: inv.title,
                                    description: null,
                                    location: inv.location,
                                    meetingUrl: inv.meetingUrl,
                                    startAt: inv.startAt,
                                    endAt: inv.endAt,
                                    allDay: inv.allDay,
                                    timeZone: null,
                                    recurrence: null,
                                    recurrenceMasterId: null,
                                    attendees: inv.attendees,
                                    organizer: inv.organizer,
                                    myRsvp: st,
                                    look: st === "tentative" ? "awaiting" : "standard",
                                    isCancelled: false,
                                    reminderMinutes: 15,
                                    linkedMessageId: msg.id,
                                    colorOverride: null,
                                    canEdit: true,
                                    createdAt: Date.now(),
                                    updatedAt: Date.now(),
                                  });
                                } catch {
                                  /* best-effort calendar persistence */
                                }
                              }
                              pushToast({
                                label: `RSVP saved to Calendar: ${st}`,
                                kind: "move",
                                undoToken: null,
                                expiresAt: Date.now() + 3000,
                              });
                            }}
                            className={cn(
                              "rounded-full px-3 py-1 text-[11.5px] font-semibold capitalize transition-colors",
                              rsvpStatus === st
                                ? "bg-[var(--accent)] text-white"
                                : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                            )}
                          >
                            {st === "accepted" ? "Accept" : st === "tentative" ? "Maybe" : "Decline"}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}

                  {/* Auto-Sized Sandboxed HTML Email Body Iframe (Zero JS Execution!) */}
                  <div className="mt-3 overflow-hidden rounded-[8px]">
                    <AutoSizeEmailFrame
                      messageId={msg.id}
                      srcDoc={srcDoc}
                      onEmailContextMenu={(x, y, sel) =>
                        openContextMenuAt(x, y, buildMessageContextItems(sel))
                      }
                    />
                  </div>

                  {/* Attachment Cards Grid */}
                  {msg.attachments.length > 0 && (
                    <div className="mt-4 flex flex-wrap gap-2.5 border-t border-[var(--border-separator)] pt-3.5">
                      {msg.attachments.map((att) => {
                        const done = att.downloaded || downloadedAtts.has(att.id);
                        return (
                          <div
                            key={att.id}
                            className="flex h-[64px] w-[240px] items-center justify-between gap-2.5 rounded-[12px] border border-[var(--border-separator)] bg-[var(--fill-pill)] px-3"
                          >
                            <div className="flex items-center gap-2.5 min-w-0">
                              <div className="flex h-[36px] w-[36px] shrink-0 items-center justify-center rounded-[8px] bg-[var(--fill-selected)] text-[var(--accent)]">
                                <FileText size={17} />
                              </div>
                              <div className="min-w-0">
                                <div className="truncate text-[12.5px] font-medium text-[var(--text-primary)]">
                                  {att.filename}
                                </div>
                                <div className="text-[11px] text-[var(--text-secondary)]">
                                  {formatBytes(att.sizeBytes)}
                                </div>
                              </div>
                            </div>
                            <button
                              type="button"
                              onClick={() => void handleDownloadAttachment(att)}
                              title={done ? "Download again" : "Download"}
                              className="inline-flex h-[28px] w-[28px] shrink-0 items-center justify-center rounded-full bg-[var(--fill-hover)] hover:bg-[var(--fill-selected)]"
                            >
                              {done ? (
                                <CheckCircle2 size={15} className="text-[var(--palette-green)]" />
                              ) : (
                                <Download size={14} className="text-[var(--text-secondary)]" />
                              )}
                            </button>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </article>
              );
            })}
          </div>

          {/* Inline ReplyBox + Auto-Suggest 3-Chip Bar + Ask AI 5 Rewrite Styles */}
          <div className="pt-2">
            {!replyOpen ? (
              <div className="space-y-2.5">
                {/* Auto-Suggest Reply 3-Chip Bar */}
                {suggestions.length > 0 && (
                  <div className="flex flex-wrap items-center gap-2">
                    <span className="inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--palette-purple)]">
                      <SparkleIcon size={12} /> Quick reply:
                    </span>
                    {suggestions.map((sug) => (
                      <button
                        key={sug.id}
                        type="button"
                        onClick={() => void handleExpandSuggestion(sug.gist, true)}
                        className="rounded-full border border-[var(--palette-purple)]/25 bg-[var(--palette-purple)]/10 px-3 py-1 text-[12px] font-medium text-[var(--text-primary)] hover:bg-[var(--palette-purple)]/20 transition-colors"
                      >
                        {sug.gist}
                      </button>
                    ))}
                  </div>
                )}

                {/* Collapsed Action Pill Row */}
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setReplyOpen(true)}
                    className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
                  >
                    <Reply size={14} /> Reply
                  </button>
                  <button
                    type="button"
                    onClick={() => {
                      if (!lastMessage) return;
                      const rec = resolveReplyAllRecipients(lastMessage, account?.email);
                      openCompose({
                        accountId: activeThread.accountId,
                        to: rec.to,
                        cc: rec.cc,
                        subject: prefixSubjectOnce(activeThread.subject, "Re:"),
                        inReplyTo: lastMessage.rfcMessageId,
                        references: buildReplyReferences(lastMessage),
                        replyToMessageId: lastMessage.id,
                        replyMode: "reply_all",
                      });
                    }}
                    className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
                  >
                    <ReplyAll size={14} /> Reply All
                  </button>
                  <button
                    type="button"
                    onClick={() =>
                      lastMessage &&
                      openCompose({
                        accountId: activeThread.accountId,
                        subject: prefixSubjectOnce(activeThread.subject, "Fwd:"),
                        body: lastMessage.plainText ?? lastMessage.snippet,
                        replyMode: "forward",
                      })
                    }
                    className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-4 text-[12.5px] font-medium hover:bg-[var(--fill-pill-hover)]"
                  >
                    <Forward size={14} /> Forward
                  </button>
                  {settings.ai.enabled && (
                    <button
                      type="button"
                      onClick={() => {
                        setReplyOpen(true);
                        setShowAiBar(true);
                      }}
                      className="inline-flex h-[34px] items-center gap-1.5 rounded-full bg-[var(--palette-purple)]/15 px-3.5 text-[12.5px] font-medium text-[var(--palette-purple)] hover:bg-[var(--palette-purple)]/25"
                    >
                      <SparkleIcon size={13} /> Write with AI
                    </button>
                  )}
                </div>
              </div>
            ) : (
              /* Expanded Inline Reply Box */
              <div className="rounded-[14px] border border-[var(--border-strong)] bg-[var(--surface-elevated)] p-3.5">
                <div className="mb-2 flex items-center justify-between text-[12px] text-[var(--text-secondary)]">
                  <span>
                    Replying to{" "}
                    <strong className="text-[var(--text-primary)]">
                      {lastMessage
                        ? resolveReplyTargets(lastMessage, account?.email)
                            .map((r) => r.name || r.email)
                            .join(", ")
                        : ""}
                    </strong>
                  </span>
                  <div className="flex items-center gap-1">
                    <button
                      type="button"
                      onClick={() =>
                        openCompose({
                          accountId: activeThread.accountId,
                          to: lastMessage ? resolveReplyTargets(lastMessage, account?.email) : [],
                          subject: prefixSubjectOnce(activeThread.subject, "Re:"),
                          body: replyBody,
                          inReplyTo: lastMessage?.rfcMessageId ?? null,
                          references: lastMessage ? buildReplyReferences(lastMessage) : [],
                          replyToMessageId: lastMessage?.id,
                          replyMode: "reply",
                        })
                      }
                      title="Pop out to Compose Window"
                      className="rounded p-1 hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    >
                      <ArrowUpRight size={14} />
                    </button>
                    <button
                      type="button"
                      onClick={() => setReplyOpen(false)}
                      className="rounded p-1 hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                    >
                      <X size={14} />
                    </button>
                  </div>
                </div>

                {/* Inline Write-with-AI Instruction + 5 Rewrite Chips */}
                {showAiBar && (
                  <div
                    className={cn(
                      "mb-2.5 space-y-2 rounded-[10px] bg-[var(--palette-purple)]/10 p-2.5 transition-all",
                      aiBusy && "ring-1 ring-[var(--palette-purple)]/50"
                    )}
                  >
                    <div className="flex items-center gap-2">
                      {aiBusy ? (
                        <Loader2 size={14} className="animate-spin text-[var(--palette-purple)] shrink-0" />
                      ) : (
                        <SparkleIcon size={13} className="text-[var(--palette-purple)] shrink-0" />
                      )}
                      <input
                        type="text"
                        value={aiPrompt}
                        disabled={aiBusy}
                        onChange={(e) => setAiPrompt(e.target.value)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" && aiPrompt.trim() && !aiBusy) {
                            e.preventDefault();
                            void handleExpandSuggestion(aiPrompt, false);
                          }
                        }}
                        placeholder={aiBusy && aiStatusText ? aiStatusText : "Say what to reply, like 'yes, Thursday at 10 AM works'…"}
                        className="flex-1 bg-transparent text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-secondary)] focus:outline-none disabled:opacity-70"
                      />
                      {aiBusy ? (
                        <button
                          type="button"
                          onClick={handleCancelInlineAi}
                          aria-label="Cancel AI reply"
                          title="Cancel"
                          className="press-scale inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px] bg-[#FF453A] text-white hover:bg-[#E0352B] transition-colors"
                        >
                          <Square size={10} className="fill-white" />
                        </button>
                      ) : (
                        <button
                          type="button"
                          disabled={!aiPrompt.trim()}
                          onClick={() => void handleExpandSuggestion(aiPrompt, false)}
                          className="press-scale rounded-full bg-[var(--palette-purple)] px-3 py-1 text-[11.5px] font-semibold text-white disabled:opacity-40"
                        >
                          Draft
                        </button>
                      )}
                    </div>
                    {aiBusy && aiStatusText && (
                      <div className="flex items-center gap-2 text-[11px] font-medium text-[var(--palette-purple)]">
                        <span className="h-1.5 w-1.5 rounded-full bg-[var(--palette-purple)] animate-pulse" />
                        <span>{aiStatusText}</span>
                      </div>
                    )}
                    <div className="flex flex-wrap items-center gap-1.5">
                      {REWRITE_STYLES.map((r) => (
                        <button
                          key={r.style}
                          type="button"
                          disabled={aiBusy || !replyBody.trim()}
                          onClick={() => void handleRewrite(r.style)}
                          className="rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)] disabled:opacity-40"
                        >
                          {r.label}
                        </button>
                      ))}
                      {prevReplyBody !== null && (
                        <button
                          type="button"
                          onClick={() => {
                            setReplyBody(prevReplyBody);
                            setPrevReplyBody(null);
                          }}
                          className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--palette-orange)]"
                        >
                          <Undo2 size={11} /> Undo
                        </button>
                      )}
                    </div>
                  </div>
                )}

                <textarea
                  value={replyBody}
                  onChange={(e) => setReplyBody(e.target.value)}
                  onKeyDown={(e) => {
                    if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                      e.preventDefault();
                      void handleSendInlineReply();
                    }
                  }}
                  rows={4}
                  placeholder="Write your reply… (Ctrl+Enter to send)"
                  className="w-full resize-y bg-transparent text-[13.5px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
                />

                <div className="mt-2 flex items-center justify-between pt-2 border-t border-[var(--border-separator)]">
                  <div className="flex items-center gap-1.5">
                    {settings.ai.enabled && (
                      <button
                        type="button"
                        onClick={() => setShowAiBar((v) => !v)}
                        className={cn(
                          "inline-flex h-[30px] items-center gap-1.5 rounded-full px-3 text-[12px] font-medium transition-colors",
                          showAiBar
                            ? "bg-[var(--palette-purple)]/20 text-[var(--palette-purple)]"
                            : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        )}
                      >
                        <SparkleIcon size={12} /> Ask AI
                      </button>
                    )}
                    <button
                      type="button"
                      onClick={() =>
                        pushToast({
                          label: "Use Pop-out Compose for file attachments",
                          kind: "move",
                          undoToken: null,
                          expiresAt: Date.now() + 2500,
                        })
                      }
                      className="inline-flex h-[30px] w-[30px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      title="Attach"
                    >
                      <Paperclip size={13} />
                    </button>
                  </div>

                  <button
                    type="button"
                    disabled={sendingReply || !replyBody.trim()}
                    onClick={() => void handleSendInlineReply()}
                    style={{
                      backgroundColor: "var(--compose-bg)",
                      color: "var(--compose-ink)",
                    }}
                    className="inline-flex h-[32px] items-center gap-1.5 rounded-full px-4 text-[12.5px] font-semibold transition-opacity hover:opacity-90 disabled:opacity-40"
                  >
                    <Send size={13} />
                    <span>{sendingReply ? "Sending…" : "Send"}</span>
                  </button>
                </div>
              </div>
            )}
          </div>
        </div>
      </div>
    </section>
  );
};
