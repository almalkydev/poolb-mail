import React, { useEffect, useRef, useState } from "react";
import {
  Bold,
  Clock,
  Eraser,
  FileText,
  Italic,
  Link as LinkIcon,
  List,
  ListOrdered,
  Loader2,
  Paperclip,
  Send,
  Smile,
  Square,
  Strikethrough,
  Trash2,
  Type,
  Underline,
  Undo2,
  X,
} from "lucide-react";
import type {
  Draft,
  DraftAttachment,
  EmailAddress,
  EmailTemplate,
  RewriteStyle,
  SavedSignature,
} from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { extractErrorMessage, transport } from "../lib/transport";
import { SparkleIcon } from "./BrandMark";
import { PoolbSelect } from "./PoolbInputs";

const EMOJIS: Array<{ ch: string; kw: string }> = [
  { ch: "😀", kw: "grin smile happy" }, { ch: "😃", kw: "smile happy joy" }, { ch: "😄", kw: "smile laugh" },
  { ch: "😁", kw: "grin teeth" }, { ch: "😆", kw: "laugh lol" }, { ch: "😅", kw: "sweat nervous smile" },
  { ch: "😂", kw: "joy tears laugh lol" }, { ch: "🤣", kw: "rofl laugh" }, { ch: "😊", kw: "blush warm smile" },
  { ch: "😇", kw: "angel halo" }, { ch: "🙂", kw: "slight smile" }, { ch: "😉", kw: "wink" },
  { ch: "😍", kw: "heart eyes love" }, { ch: "🥰", kw: "love hearts" }, { ch: "😘", kw: "kiss" },
  { ch: "😎", kw: "cool sunglasses" }, { ch: "🤩", kw: "star struck" }, { ch: "🥳", kw: "party celebrate" },
  { ch: "🤔", kw: "think hmm" }, { ch: "🤨", kw: "skeptical eyebrow" }, { ch: "😐", kw: "neutral" },
  { ch: "😴", kw: "sleep tired" }, { ch: "🤯", kw: "mind blown" }, { ch: "😬", kw: "grimace awkward" },
  { ch: "🙏", kw: "pray thanks please" }, { ch: "👍", kw: "thumbs up ok yes approve" }, { ch: "👎", kw: "thumbs down no" },
  { ch: "👏", kw: "clap applause" }, { ch: "🙌", kw: "hooray hands celebrate" }, { ch: "🤝", kw: "handshake deal" },
  { ch: "🔥", kw: "fire lit hot" }, { ch: "✨", kw: "sparkles magic shine" }, { ch: "🚀", kw: "rocket launch ship" },
  { ch: "🎉", kw: "tada party confetti" }, { ch: "💡", kw: "idea bulb" }, { ch: "❤️", kw: "red heart love" },
  { ch: "💙", kw: "blue heart" }, { ch: "💜", kw: "purple heart" }, { ch: "💚", kw: "green heart" },
  { ch: "✅", kw: "check done yes" }, { ch: "⚡", kw: "zap fast lightning" }, { ch: "📌", kw: "pin" },
  { ch: "📎", kw: "paperclip attach" }, { ch: "📅", kw: "calendar date" }, { ch: "☕", kw: "coffee" },
  { ch: "🍵", kw: "tea" }, { ch: "🍕", kw: "pizza" }, { ch: "🌍", kw: "earth globe world" },
  { ch: "🏠", kw: "home house" }, { ch: "💻", kw: "laptop computer code" }, { ch: "🔒", kw: "lock security" },
  { ch: "🛡️", kw: "shield protect security" }, { ch: "📝", kw: "memo note write" },
];

function escapeHtmlText(text: string): string {
  return text
    .replace(/&/g, "&amp;")
    .replace(/</g, "&lt;")
    .replace(/>/g, "&gt;")
    .replace(/"/g, "&quot;");
}

function parseRecipientInput(raw: string): EmailAddress[] {
  return raw
    .split(/[,;]+/)
    .map((part) => part.trim())
    .filter((part) => part.length > 0)
    .map((part) => {
      const m = part.match(/^(.*)<([^>]+)>$/);
      if (m) {
        const name = m[1].trim().replace(/^"|"$/g, "");
        return { name: name || null, email: m[2].trim() };
      }
      return { name: null, email: part };
    });
}

function fileToBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => {
      const result = typeof reader.result === "string" ? reader.result : "";
      const comma = result.indexOf(",");
      resolve(comma >= 0 ? result.slice(comma + 1) : result);
    };
    reader.onerror = () => reject(reader.error ?? new Error("Failed reading file"));
    reader.readAsDataURL(file);
  });
}

const COMPOSE_SLASH_COMMANDS = [
  { cmd: "/bullet", label: "Bulleted List", insert: "\n• " },
  { cmd: "/number", label: "Numbered List", insert: "\n1. " },
  { cmd: "/link", label: "Insert Link", insert: "[Link Text](https://)" },
  { cmd: "/large", label: "Large Heading", insert: "\n## " },
  { cmd: "/huge", label: "Huge Heading", insert: "\n# " },
  { cmd: "/normal", label: "Normal Text", insert: "\n" },
  { cmd: "/small", label: "Small Note", insert: "\n— " },
  { cmd: "/center", label: "Center Block", insert: "\n" },
  { cmd: "/left", label: "Align Left", insert: "\n" },
  { cmd: "/right", label: "Align Right", insert: "\n" },
  { cmd: "/clear", label: "Clear Formatting", insert: "" },
];

const REWRITE_CHIPS: Array<{ style: RewriteStyle; label: string }> = [
  { style: "my_voice", label: "Sound Like Me" },
  { style: "shorter", label: "Shorter" },
  { style: "friendlier", label: "Friendlier" },
  { style: "formal", label: "More Formal" },
  { style: "proofread", label: "Fix Spelling & Grammar" },
];

export const ComposeModal: React.FC = () => {
  const open = useAppStore((s) => s.modals.composeOpen);
  const init = useAppStore((s) => s.modals.composeInit);
  const accounts = useAppStore((s) => s.accounts);
  const contacts = useAppStore((s) => s.contacts);
  const settings = useAppStore((s) => s.settings);

  const closeCompose = useAppStore((s) => s.closeCompose);
  const sendMail = useAppStore((s) => s.sendMail);
  const saveDraftStore = useAppStore((s) => s.saveDraft);
  const deleteDraftStore = useAppStore((s) => s.deleteDraft);
  const pushToast = useAppStore((s) => s.pushToast);

  const [accountId, setAccountId] = useState("");
  const [toList, setToList] = useState<EmailAddress[]>([]);
  const [toInput, setToInput] = useState("");
  const [ccList, setCcList] = useState<EmailAddress[]>([]);
  const [ccInput, setCcInput] = useState("");
  const [bccList, setBccList] = useState<EmailAddress[]>([]);
  const [bccInput, setBccInput] = useState("");
  const [showCcBcc, setShowCcBcc] = useState(false);
  const [subject, setSubject] = useState("");
  const [body, setBody] = useState("");
  const [prevBody, setPrevBody] = useState<string | null>(null);
  const [showFormatBar, setShowFormatBar] = useState(true);
  const [showEmojiPicker, setShowEmojiPicker] = useState(false);
  const [emojiSearch, setEmojiSearch] = useState("");
  const [showAiBar, setShowAiBar] = useState(false);
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiBusy, setAiBusy] = useState(false);
  const [aiStatusText, setAiStatusText] = useState<string | null>(null);
  const [showScheduleMenu, setShowScheduleMenu] = useState(false);
  const [showTemplatesMenu, setShowTemplatesMenu] = useState(false);
  const [templates, setTemplates] = useState<EmailTemplate[]>([]);
  const [signatures, setSignatures] = useState<SavedSignature[]>([]);
  const [selectedSigId, setSelectedSigId] = useState<string | null>(null);
  const [attachments, setAttachments] = useState<DraftAttachment[]>([]);
  const [attaching, setAttaching] = useState(false);
  const [sending, setSending] = useState(false);
  const [savedLabel, setSavedLabel] = useState("New draft");

  const bodyRef = useRef<HTMLTextAreaElement>(null);
  const wasOpenRef = useRef(false);
  const aiReqSeqRef = useRef(0);
  const draftIdRef = useRef<string | null>(null);
  const createdAtRef = useRef<number>(Date.now());
  const hasPersistedDraftRef = useRef(false);
  const discardedOrSentRef = useRef(false);
  const autoSaveTimerRef = useRef<number | null>(null);

  // Only initialize draft fields on open transition (false -> true) so background account
  // sync updates NEVER reset or wipe the user's in-progress email or AI generation!
  useEffect(() => {
    if (!open) {
      wasOpenRef.current = false;
      if (autoSaveTimerRef.current !== null) {
        window.clearTimeout(autoSaveTimerRef.current);
        autoSaveTimerRef.current = null;
      }
      return;
    }
    if (wasOpenRef.current) return;
    wasOpenRef.current = true;
    discardedOrSentRef.current = false;

    const defAcc =
      init?.accountId ??
      settings.composing.defaultAccountId ??
      accounts[0]?.id ??
      "";
    draftIdRef.current = init?.draftId ?? null;
    hasPersistedDraftRef.current = Boolean(init?.draftId);
    createdAtRef.current = Date.now();

    setAccountId(defAcc);
    setToList(init?.to ?? []);
    setToInput("");
    setCcList(init?.cc ?? []);
    setCcInput("");
    setBccList(init?.bcc ?? []);
    setBccInput("");
    setShowCcBcc(((init?.cc?.length ?? 0) + (init?.bcc?.length ?? 0)) > 0);
    setSubject(init?.subject ?? "");
    setBody(init?.body ?? "");
    setPrevBody(null);
    setAttachments(init?.attachments ?? []);
    setShowAiBar(false);
    setAiBusy(false);
    setAiStatusText(null);
    setShowEmojiPicker(false);
    setShowScheduleMenu(false);
    setSavedLabel(init?.draftId ? "Draft saved" : "New draft");

    Promise.all([transport.listTemplates(), transport.listSignatures()])
      .then(([tpls, sigs]) => {
        setTemplates(tpls);
        setSignatures(sigs);
        if (init?.signatureId !== undefined) {
          setSelectedSigId(init.signatureId);
        } else {
          const match = sigs.find((s) => s.accountId === defAcc);
          setSelectedSigId(match?.id ?? null);
        }
      })
      .catch(() => {});
  }, [open, init, accounts, settings.composing.defaultAccountId]);

  const buildDraftPayload = (): Draft | null => {
    const finalTo = [...toList, ...parseRecipientInput(toInput)];
    const finalCc = [...ccList, ...parseRecipientInput(ccInput)];
    const finalBcc = [...bccList, ...parseRecipientInput(bccInput)];

    const hasContent =
      finalTo.length > 0 ||
      finalCc.length > 0 ||
      finalBcc.length > 0 ||
      subject.trim().length > 0 ||
      body.trim().length > 0 ||
      attachments.length > 0;
    if (!hasContent) return null;

    if (!draftIdRef.current) {
      draftIdRef.current =
        typeof crypto !== "undefined" && "randomUUID" in crypto
          ? `draft_${crypto.randomUUID()}`
          : `draft_${Date.now()}_${Math.random().toString(36).slice(2, 8)}`;
    }
    const now = Date.now();
    const acc = accounts.find((a) => a.id === accountId) ?? accounts[0];
    return {
      id: draftIdRef.current,
      accountId: accountId || acc?.id || "acc_work",
      aliasId: null,
      from: acc ? { name: acc.displayName || null, email: acc.email } : null,
      to: finalTo,
      cc: finalCc,
      bcc: finalBcc,
      subject,
      htmlBody: body.trim()
        ? `<p>${escapeHtmlText(body).replace(/\n/g, "<br/>")}</p>`
        : "",
      plainBody: body,
      quoteHtml: null,
      quoteText: null,
      inReplyTo: init?.inReplyTo ?? null,
      references: init?.references ?? [],
      replyToMessageId: init?.replyToMessageId ?? null,
      replyMode: init?.replyMode ?? null,
      attachments,
      signatureId: selectedSigId,
      remoteUid: null,
      createdAt: createdAtRef.current,
      updatedAt: now,
    };
  };

  const persistDraftNow = async (silent = true): Promise<boolean> => {
    if (discardedOrSentRef.current) return false;
    const payload = buildDraftPayload();
    if (!payload) return false;
    setSavedLabel("Saving…");
    try {
      await saveDraftStore(payload);
      hasPersistedDraftRef.current = true;
      setSavedLabel("Draft saved");
      if (!silent) {
        pushToast({
          label: "Draft saved",
          kind: "move",
          undoToken: null,
          expiresAt: Date.now() + 2500,
        });
      }
      return true;
    } catch {
      setSavedLabel("Save failed");
      return false;
    }
  };

  // Debounced auto-save (800ms) while editing so drafts are never lost
  useEffect(() => {
    if (!open || !wasOpenRef.current || discardedOrSentRef.current || sending) return;
    const hasContent =
      toList.length > 0 ||
      toInput.trim().length > 0 ||
      ccList.length > 0 ||
      ccInput.trim().length > 0 ||
      bccList.length > 0 ||
      bccInput.trim().length > 0 ||
      subject.trim().length > 0 ||
      body.trim().length > 0 ||
      attachments.length > 0;
    if (!hasContent) return;

    setSavedLabel("Unsaved changes…");
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
    }
    autoSaveTimerRef.current = window.setTimeout(() => {
      void persistDraftNow(true);
    }, 800);

    return () => {
      if (autoSaveTimerRef.current !== null) {
        window.clearTimeout(autoSaveTimerRef.current);
        autoSaveTimerRef.current = null;
      }
    };
  }, [
    open,
    accountId,
    toList,
    toInput,
    ccList,
    ccInput,
    bccList,
    bccInput,
    subject,
    body,
    selectedSigId,
    attachments,
    sending,
  ]);

  const handleCloseAndSaveDraft = async () => {
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    const saved = await persistDraftNow(true);
    if (saved) {
      pushToast({
        label: "Saved to Drafts",
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 2600,
      });
    }
    closeCompose();
  };

  const handleDiscardDraft = async () => {
    discardedOrSentRef.current = true;
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    if (draftIdRef.current && hasPersistedDraftRef.current) {
      try {
        await deleteDraftStore(draftIdRef.current);
      } catch {
        /* ignore */
      }
      pushToast({
        label: "Draft discarded",
        kind: "delete",
        undoToken: null,
        expiresAt: Date.now() + 2500,
      });
    }
    closeCompose();
  };

  // Escape key saves non-empty draft cleanly before closing
  useEffect(() => {
    if (!open) return;
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") {
        e.preventDefault();
        e.stopPropagation();
        void handleCloseAndSaveDraft();
      }
    };
    window.addEventListener("keydown", onEsc, true);
    return () => window.removeEventListener("keydown", onEsc, true);
  }, [open, accountId, toList, toInput, ccList, ccInput, bccList, bccInput, subject, body, selectedSigId, attachments]);

  if (!open) return null;

  const commitRecipient = (
    raw: string,
    setter: React.Dispatch<React.SetStateAction<EmailAddress[]>>,
    clearInput: () => void
  ) => {
    const parsed = parseRecipientInput(raw);
    if (parsed.length === 0) return;
    setter((prev) => [...prev, ...parsed]);
    clearInput();
  };

  const activeLine = body.split("\n").pop() ?? "";
  const slashMatches = activeLine.startsWith("/")
    ? COMPOSE_SLASH_COMMANDS.filter((c) => c.cmd.startsWith(activeLine.toLowerCase()))
    : [];

  const handleCancelAi = () => {
    aiReqSeqRef.current += 1;
    setAiBusy(false);
    setAiStatusText(null);
    void transport.cancelAiInline().catch(() => {});
  };

  const handleRewrite = async (style: RewriteStyle) => {
    if (!body.trim() || aiBusy) return;
    const seq = ++aiReqSeqRef.current;
    const label = REWRITE_CHIPS.find((c) => c.style === style)?.label ?? "Rewriting";
    setAiBusy(true);
    setAiStatusText(`Applying "${label}"…`);
    const snapshot = body;
    setPrevBody(snapshot);
    try {
      const rewritten = await transport.rewriteText({
        text: snapshot,
        style,
        accountId,
        recipientEmail: toList[0]?.email ?? null,
        hasSignature: Boolean(selectedSigId),
      });
      if (seq !== aiReqSeqRef.current) return;
      if (rewritten && rewritten.trim()) {
        setBody(rewritten);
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

  const handleAiCompose = async () => {
    if (!aiPrompt.trim() || aiBusy) return;
    const seq = ++aiReqSeqRef.current;
    const promptText = aiPrompt.trim();
    setAiBusy(true);
    setAiStatusText("Writing your email…");
    const snapshot = body;
    setPrevBody(snapshot || null);
    try {
      const expanded = await transport.expandReply({
        messageId: init?.replyToMessageId ?? "new",
        instruction: promptText,
        isSuggestionGist: false,
        replyMode: init?.replyMode ?? "new",
        existingDraft: snapshot || null,
        hasSignature: Boolean(selectedSigId),
      });
      if (seq !== aiReqSeqRef.current) return;
      if (expanded && expanded.trim()) {
        setBody(expanded);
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

  const handleSend = async (scheduledAt: number | null = null) => {
    if (attaching) {
      pushToast({
        label: "Wait a moment — attachments are still loading…",
        kind: "send",
        undoToken: null,
        expiresAt: Date.now() + 2500,
      });
      return;
    }
    const finalTo = [...toList, ...parseRecipientInput(toInput)];
    const finalCc = [...ccList, ...parseRecipientInput(ccInput)];
    const finalBcc = [...bccList, ...parseRecipientInput(bccInput)];
    if (finalTo.length === 0) {
      pushToast({
        label: "Add at least one recipient before sending.",
        kind: "send",
        undoToken: null,
        expiresAt: Date.now() + 3000,
      });
      return;
    }

    // Forgotten-attachment check
    if (
      settings.composing.remindForgottenAttachments &&
      attachments.length === 0 &&
      settings.composing.attachmentKeywords.some((kw) =>
        body.toLowerCase().includes(kw.toLowerCase())
      )
    ) {
      const proceed = window.confirm(
        "You mentioned an attachment, but no files are attached. Send anyway?"
      );
      if (!proceed) return;
    }

    setSending(true);
    discardedOrSentRef.current = true;
    if (autoSaveTimerRef.current !== null) {
      window.clearTimeout(autoSaveTimerRef.current);
      autoSaveTimerRef.current = null;
    }
    try {
      const sig = signatures.find((s) => s.id === selectedSigId);
      const sep = settings.composing.signatureSeparatorDashes ? "\n\n-- \n" : "\n\n";
      const fullPlain = sig ? `${body}${sep}${sig.plainText}` : body;
      const fullHtml = `<p>${escapeHtmlText(body).replace(/\n/g, "<br/>")}</p>${sig ? `<br/>${sig.html}` : ""}`;

      await sendMail({
        accountId: accountId || accounts[0]?.id || "acc_work",
        aliasId: null,
        draftId: draftIdRef.current ?? init?.draftId ?? null,
        to: finalTo,
        cc: finalCc,
        bcc: finalBcc,
        subject: subject.trim() || "(No Subject)",
        htmlBody: fullHtml,
        plainBody: fullPlain,
        inReplyTo: init?.inReplyTo ?? null,
        references: init?.references ?? [],
        answeringMessageId: init?.replyToMessageId ?? null,
        attachments,
        scheduledAt,
        undoDelaySecs: null,
      });
      closeCompose();
    } catch (err) {
      discardedOrSentRef.current = false;
      pushToast({
        label: `Send failed: ${extractErrorMessage(err)}`,
        kind: "send",
        undoToken: null,
        expiresAt: Date.now() + 5000,
      });
    } finally {
      setSending(false);
    }
  };

  const contactMatches = toInput.trim()
    ? contacts.filter(
        (c) =>
          c.displayName.toLowerCase().includes(toInput.toLowerCase()) ||
          (c.primaryEmail?.toLowerCase().includes(toInput.toLowerCase()) ?? false)
      )
    : [];

  return (
    <div
      className="fixed inset-0 z-50 flex items-center justify-center p-4"
      style={{ backgroundColor: "var(--scrim-modal)" }}
      onClick={() => void handleCloseAndSaveDraft()}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label="Compose Message"
        onClick={(e) => e.stopPropagation()}
        style={{
          backgroundColor: "var(--surface-sheet)",
          boxShadow: "var(--shadow-modal)",
        }}
        className="animate-modal-in relative flex h-[560px] w-full max-w-[680px] flex-col overflow-hidden rounded-[16px] border border-[var(--border-strong)]"
      >
        {/* Top Titlebar (36px) */}
        <div className="flex h-[38px] shrink-0 items-center justify-between border-b border-[var(--border-separator)] px-4">
          <button
            type="button"
            onClick={() => void persistDraftNow(false)}
            title="Save draft now"
            className="text-[11.5px] text-[var(--text-tertiary)] hover:text-[var(--text-primary)] transition-colors"
          >
            {savedLabel}
          </button>
          <span className="max-w-[340px] truncate text-[13px] font-semibold text-[var(--text-primary)]">
            {subject.trim() || "New Message"}
          </span>
          <button
            type="button"
            onClick={() => void handleCloseAndSaveDraft()}
            title="Save draft and close"
            className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
          >
            <X size={14} />
          </button>
        </div>

        {/* Header Fields: From, To, Cc/Bcc, Subject */}
        <div className="shrink-0 divide-y divide-[var(--border-separator)] border-b border-[var(--border-separator)] text-[13px]">
          {/* From */}
          <div className="flex items-center gap-2 px-4 py-1.5">
            <span className="w-[54px] text-[12px] text-[var(--text-secondary)]">From</span>
            <PoolbSelect
              ariaLabel="From account"
              value={accountId}
              options={accounts.map((acc) => ({
                value: acc.id,
                label: `${acc.displayName} <${acc.email}>`,
              }))}
              onChange={setAccountId}
              className="flex-1"
            />
          </div>

          {/* To */}
          <div className="relative flex flex-wrap items-center gap-1.5 px-4 py-2">
            <span className="w-[54px] text-[12px] text-[var(--text-secondary)]">To</span>
            {toList.map((r, idx) => (
              <span
                key={`${r.email}_${idx}`}
                className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[12px]"
              >
                <span>{r.name || r.email}</span>
                <button
                  type="button"
                  onClick={() => setToList((prev) => prev.filter((_, i) => i !== idx))}
                  className="text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                >
                  <X size={11} />
                </button>
              </span>
            ))}
            <input
              type="text"
              value={toInput}
              onChange={(e) => setToInput(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === "Enter" || e.key === "," || e.key === "Tab") {
                  if (toInput.trim()) {
                    e.preventDefault();
                    commitRecipient(toInput, setToList, () => setToInput(""));
                  }
                }
              }}
              placeholder={toList.length === 0 ? "Recipients…" : ""}
              className="min-w-[140px] flex-1 bg-transparent text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
            />
            {!showCcBcc && (
              <button
                type="button"
                onClick={() => setShowCcBcc(true)}
                className="text-[11.5px] font-medium text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
              >
                Cc / Bcc
              </button>
            )}

            {contactMatches.length > 0 && (
              <div
                className="absolute left-[70px] top-full z-30 mt-1 w-[280px] rounded-[10px] p-1"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                {contactMatches.slice(0, 5).map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => {
                      if (c.primaryEmail) {
                        setToList((p) => [...p, { name: c.displayName, email: c.primaryEmail! }]);
                        setToInput("");
                      }
                    }}
                    className="flex w-full flex-col rounded-[7px] px-2.5 py-1.5 text-left hover:bg-[var(--fill-hover)]"
                  >
                    <span className="text-[12.5px] font-medium">{c.displayName}</span>
                    <span className="text-[11px] text-[var(--text-secondary)]">{c.primaryEmail}</span>
                  </button>
                ))}
              </div>
            )}
          </div>

          {showCcBcc && (
            <>
              <div className="flex flex-wrap items-center gap-1.5 px-4 py-1.5">
                <span className="w-[54px] text-[12px] text-[var(--text-secondary)]">Cc</span>
                {ccList.map((r, i) => (
                  <span key={i} className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2 py-0.5 text-[12px]">
                    {r.name || r.email}
                    <button type="button" onClick={() => setCcList((p) => p.filter((_, idx) => idx !== i))}>
                      <X size={10} />
                    </button>
                  </span>
                ))}
                <input
                  type="text"
                  value={ccInput}
                  onChange={(e) => setCcInput(e.target.value)}
                  onKeyDown={(e) => {
                    if ((e.key === "Enter" || e.key === "," || e.key === "Tab") && ccInput.trim()) {
                      e.preventDefault();
                      commitRecipient(ccInput, setCcList, () => setCcInput(""));
                    }
                  }}
                  className="flex-1 bg-transparent text-[12.5px] focus:outline-none"
                />
              </div>
              <div className="flex flex-wrap items-center gap-1.5 px-4 py-1.5">
                <span className="w-[54px] text-[12px] text-[var(--text-secondary)]">Bcc</span>
                {bccList.map((r, i) => (
                  <span key={i} className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2 py-0.5 text-[12px]">
                    {r.name || r.email}
                    <button type="button" onClick={() => setBccList((p) => p.filter((_, idx) => idx !== i))}>
                      <X size={10} />
                    </button>
                  </span>
                ))}
                <input
                  type="text"
                  value={bccInput}
                  onChange={(e) => setBccInput(e.target.value)}
                  onKeyDown={(e) => {
                    if ((e.key === "Enter" || e.key === "," || e.key === "Tab") && bccInput.trim()) {
                      e.preventDefault();
                      commitRecipient(bccInput, setBccList, () => setBccInput(""));
                    }
                  }}
                  className="flex-1 bg-transparent text-[12.5px] focus:outline-none"
                />
              </div>
            </>
          )}

          {/* Subject */}
          <div className="flex items-center gap-2 px-4 py-2">
            <span className="w-[54px] text-[12px] text-[var(--text-secondary)]">Subject</span>
            <input
              type="text"
              value={subject}
              onChange={(e) => {
                setSubject(e.target.value);
                setSavedLabel("Draft saved");
              }}
              placeholder="Subject"
              className="flex-1 bg-transparent text-[14px] font-semibold text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
            />
          </div>
        </div>

        {/* Formatting Pill Bar */}
        {showFormatBar && (
          <div className="relative mx-3 mt-2.5 flex items-center gap-0.5 rounded-[18px] bg-[var(--fill-hover)] px-2 py-1">
            {[
              { icon: Bold, title: "Bold (Ctrl+B)", wrap: "**" },
              { icon: Italic, title: "Italic (Ctrl+I)", wrap: "_" },
              { icon: Underline, title: "Underline (Ctrl+U)", wrap: "__" },
              { icon: Strikethrough, title: "Strikethrough", wrap: "~~" },
            ].map((btn) => (
              <button
                key={btn.title}
                type="button"
                title={btn.title}
                onClick={() => setBody((b) => `${b}${btn.wrap}text${btn.wrap}`)}
                className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
              >
                <btn.icon size={13.5} />
              </button>
            ))}
            <span className="mx-1 h-4 w-[1px] bg-[var(--border-separator)]" />
            <button
              type="button"
              title="Bulleted List"
              onClick={() => setBody((b) => `${b}\n• `)}
              className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
            >
              <List size={14} />
            </button>
            <button
              type="button"
              title="Numbered List"
              onClick={() => setBody((b) => `${b}\n1. `)}
              className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
            >
              <ListOrdered size={14} />
            </button>
            <span className="mx-1 h-4 w-[1px] bg-[var(--border-separator)]" />
            <button
              type="button"
              title="Add Link (Ctrl+K)"
              onClick={() => setBody((b) => `${b} [link](https://)`)}
              className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
            >
              <LinkIcon size={13.5} />
            </button>
            <button
              type="button"
              title="Emoji Picker"
              onClick={() => setShowEmojiPicker((v) => !v)}
              className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
            >
              <Smile size={14} />
            </button>
            <button
              type="button"
              title="Clear Formatting"
              onClick={() => setBody((b) => b.replace(/[*_~`#]/g, ""))}
              className="inline-flex h-[26px] w-[26px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-pill)] hover:text-[var(--text-primary)]"
            >
              <Eraser size={13.5} />
            </button>

            {/* 9-Column EmojiPicker Popover */}
            {showEmojiPicker && (
              <div
                className="animate-modal-in absolute left-2 top-[38px] z-40 w-[324px] rounded-[12px] p-2.5"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                <input
                  type="text"
                  value={emojiSearch}
                  onChange={(e) => setEmojiSearch(e.target.value)}
                  placeholder="Filter emoji…"
                  className="mb-2 h-[28px] w-full rounded-[7px] bg-[var(--surface-input)] px-2.5 text-[12px] focus:outline-none"
                />
                <div className="grid max-h-[180px] grid-cols-9 gap-1 overflow-y-auto">
                  {EMOJIS.filter(
                    (em) =>
                      !emojiSearch.trim() ||
                      em.kw.includes(emojiSearch.trim().toLowerCase()) ||
                      em.ch.includes(emojiSearch.trim())
                  ).map((em, i) => (
                    <button
                      key={i}
                      type="button"
                      onClick={() => {
                        setBody((b) => b + em.ch);
                        setShowEmojiPicker(false);
                        setEmojiSearch("");
                      }}
                      className="flex h-[30px] w-[30px] items-center justify-center rounded-[6px] text-[17px] hover:bg-[var(--fill-hover)]"
                    >
                      {em.ch}
                    </button>
                  ))}
                </div>
              </div>
            )}
          </div>
        )}

        {/* ComposeAIBar */}
        {showAiBar && (
          <div
            className={cn(
              "mx-4 mt-2.5 space-y-2 rounded-[12px] bg-[var(--palette-purple)]/10 p-2.5 transition-all",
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
                    void handleAiCompose();
                  }
                }}
                placeholder={aiBusy && aiStatusText ? aiStatusText : "Ask AI to write or revise this email…"}
                className="flex-1 bg-transparent text-[12.5px] focus:outline-none disabled:opacity-70"
              />
              {aiBusy ? (
                <button
                  type="button"
                  onClick={handleCancelAi}
                  aria-label="Cancel AI generation"
                  title="Cancel"
                  className="press-scale inline-flex h-[26px] w-[26px] items-center justify-center rounded-[7px] bg-[#FF453A] text-white hover:bg-[#E0352B] transition-colors"
                >
                  <Square size={10} className="fill-white" />
                </button>
              ) : (
                <button
                  type="button"
                  disabled={!aiPrompt.trim()}
                  onClick={() => void handleAiCompose()}
                  className="press-scale rounded-full bg-[var(--palette-purple)] px-3 py-1 text-[11.5px] font-semibold text-white disabled:opacity-40"
                >
                  Write
                </button>
              )}
              <button
                type="button"
                onClick={() => {
                  if (aiBusy) handleCancelAi();
                  setShowAiBar(false);
                }}
              >
                <X size={13} />
              </button>
            </div>
            {aiBusy && aiStatusText && (
              <div className="flex items-center gap-2 text-[11px] font-medium text-[var(--palette-purple)]">
                <span className="h-1.5 w-1.5 rounded-full bg-[var(--palette-purple)] animate-pulse" />
                <span>{aiStatusText}</span>
              </div>
            )}
            <div className="flex flex-wrap items-center gap-1.5">
              {REWRITE_CHIPS.map((chip) => (
                <button
                  key={chip.style}
                  type="button"
                  disabled={aiBusy || !body.trim()}
                  onClick={() => void handleRewrite(chip.style)}
                  className="rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium hover:bg-[var(--fill-pill-hover)] disabled:opacity-40"
                >
                  {chip.label}
                </button>
              ))}
              {prevBody !== null && !aiBusy && (
                <button
                  type="button"
                  onClick={() => {
                    setBody(prevBody);
                    setPrevBody(null);
                  }}
                  className="inline-flex items-center gap-1 rounded-full bg-[var(--fill-pill)] px-2.5 py-0.5 text-[11px] font-medium text-[var(--palette-orange)]"
                >
                  <Undo2 size={11} /> Undo
                </button>
              )}
            </div>
          </div>
        )}

        {/* Editor Area + 11 Slash Commands */}
        <div className="relative flex-1 overflow-y-auto px-5 py-3">
          {slashMatches.length > 0 && (
            <div
              className="animate-modal-in absolute left-5 top-2 z-30 w-[260px] rounded-[12px] p-1.5"
              style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
            >
              {slashMatches.map((sc) => (
                <button
                  key={sc.cmd}
                  type="button"
                  onClick={() => {
                    const lines = body.split("\n");
                    lines[lines.length - 1] = sc.insert.trimStart();
                    setBody(lines.join("\n"));
                    bodyRef.current?.focus();
                  }}
                  className="flex w-full items-center justify-between rounded-[7px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)]"
                >
                  <span className="font-mono font-semibold text-[var(--accent)]">{sc.cmd}</span>
                  <span className="text-[var(--text-secondary)]">{sc.label}</span>
                </button>
              ))}
            </div>
          )}

          <textarea
            ref={bodyRef}
            value={body}
            onChange={(e) => setBody(e.target.value)}
            onKeyDown={(e) => {
              if ((e.ctrlKey || e.metaKey) && e.key === "Enter") {
                e.preventDefault();
                void handleSend();
              }
            }}
            placeholder="Write your message… (type / for 11 formatting commands)"
            className="h-full min-h-[160px] w-full resize-none bg-transparent text-[14px] leading-relaxed text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
          />

          {attachments.length > 0 && (
            <div className="mt-2 flex flex-wrap gap-1.5">
              {attachments.map((att) => (
                <span
                  key={att.id}
                  className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11.5px]"
                >
                  <Paperclip size={11} />
                  <span>{att.filename}</span>
                  <button
                    type="button"
                    onClick={() => setAttachments((p) => p.filter((a) => a.id !== att.id))}
                  >
                    <X size={11} />
                  </button>
                </span>
              ))}
            </div>
          )}
        </div>

        {/* Bottom Action Bar */}
        <div className="relative flex shrink-0 items-center justify-between border-t border-[var(--border-separator)] px-3.5 py-2.5">
          <div className="flex items-center gap-1.5">
            <label
              title="Attach Files"
              className="inline-flex h-[32px] w-[32px] cursor-pointer items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
            >
              <Paperclip size={14} />
              <input
                type="file"
                multiple
                className="hidden"
                onChange={async (e) => {
                  const files = Array.from(e.target.files ?? []);
                  e.target.value = "";
                  if (files.length === 0) return;
                  setAttaching(true);
                  try {
                    const staged: DraftAttachment[] = [];
                    for (const f of files) {
                      if (f.size > 25 * 1024 * 1024) {
                        pushToast({
                          label: `"${f.name}" exceeds the 25 MB attachment limit.`,
                          kind: "send",
                          undoToken: null,
                          expiresAt: Date.now() + 4500,
                        });
                        continue;
                      }
                      const b64 = await fileToBase64(f);
                      const res = await transport.stageOutgoingAttachment({
                        filename: f.name,
                        contentType: f.type || "application/octet-stream",
                        dataBase64: b64,
                      });
                      staged.push({
                        id: `att_${Date.now()}_${Math.random().toString(36).slice(2, 7)}`,
                        filename: res.filename,
                        contentType: res.contentType,
                        sizeBytes: res.sizeBytes,
                        filePath: null,
                        blobHash: res.blobHash,
                      });
                    }
                    if (staged.length > 0) {
                      setAttachments((prev) => [...prev, ...staged]);
                    }
                  } catch (err) {
                    pushToast({
                      label: `Attachment error: ${extractErrorMessage(err)}`,
                      kind: "send",
                      undoToken: null,
                      expiresAt: Date.now() + 5000,
                    });
                  } finally {
                    setAttaching(false);
                  }
                }}
              />
            </label>

            <button
              type="button"
              onClick={() => setShowFormatBar((v) => !v)}
              title="Toggle Formatting Bar"
              className={cn(
                "inline-flex h-[32px] w-[32px] items-center justify-center rounded-full transition-colors",
                showFormatBar
                  ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                  : "bg-[var(--fill-pill)] text-[var(--text-secondary)]"
              )}
            >
              <Type size={14} />
            </button>

            {settings.ai.enabled && (
              <button
                type="button"
                onClick={() => setShowAiBar((v) => !v)}
                title="Write with AI (Ctrl+Shift+J)"
                className={cn(
                  "inline-flex h-[32px] w-[32px] items-center justify-center rounded-full transition-colors",
                  showAiBar
                    ? "bg-[var(--palette-purple)]/25 text-[var(--palette-purple)]"
                    : "bg-[var(--fill-pill)] text-[var(--palette-purple)] hover:bg-[var(--fill-pill-hover)]"
                )}
              >
                <SparkleIcon size={14} />
              </button>
            )}

            {/* Templates Menu */}
            <div className="relative">
              <button
                type="button"
                onClick={() => setShowTemplatesMenu((v) => !v)}
                title="Insert Template"
                className="inline-flex h-[32px] w-[32px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
              >
                <FileText size={14} />
              </button>
              {showTemplatesMenu && (
                <div
                  className="animate-modal-in absolute bottom-full left-0 mb-2 w-[220px] rounded-[12px] p-1.5 z-40"
                  style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
                >
                  {templates.map((tpl) => (
                    <button
                      key={tpl.id}
                      type="button"
                      onClick={() => {
                        setSubject(tpl.subject);
                        setBody(tpl.plainBody);
                        setShowTemplatesMenu(false);
                      }}
                      className="block w-full truncate rounded-[7px] px-2.5 py-1.5 text-left text-[12px] hover:bg-[var(--fill-hover)]"
                    >
                      {tpl.name}
                    </button>
                  ))}
                </div>
              )}
            </div>

            {signatures.length > 0 && (
              <PoolbSelect
                ariaLabel="Signature"
                value={selectedSigId ?? ""}
                width={154}
                options={[
                  { value: "", label: "No Signature" },
                  ...signatures.map((s) => ({ value: s.id, label: `Sig: ${s.name}` })),
                ]}
                onChange={(val) => setSelectedSigId(val || null)}
              />
            )}

            <button
              type="button"
              onClick={() => void handleDiscardDraft()}
              title="Discard Draft"
              className="inline-flex h-[32px] w-[32px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--palette-red)]"
            >
              <Trash2 size={14} />
            </button>
          </div>

          <div className="flex items-center gap-2">
            {/* Send Later Clock Flyout */}
            <div className="relative">
              <button
                type="button"
                onClick={() => setShowScheduleMenu((v) => !v)}
                title="Send Later"
                className="inline-flex h-[32px] items-center gap-1 rounded-full bg-[var(--fill-pill)] px-3 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
              >
                <Clock size={13} />
                <span>Later</span>
              </button>
              {showScheduleMenu && (
                <div
                  className="animate-modal-in absolute bottom-full right-0 mb-2 w-[210px] rounded-[12px] p-1.5 z-40"
                  style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
                >
                  {[
                    { label: "This Evening · 6:00 PM", ms: Date.now() + 3 * 3_600_000 },
                    { label: "Tomorrow Morning · 8:00 AM", ms: Date.now() + 18 * 3_600_000 },
                    { label: "Tomorrow Afternoon · 1:00 PM", ms: Date.now() + 23 * 3_600_000 },
                    { label: "Monday Morning · 8:00 AM", ms: Date.now() + 3 * 86_400_000 },
                  ].map((opt) => (
                    <button
                      key={opt.label}
                      type="button"
                      onClick={() => {
                        setShowScheduleMenu(false);
                        void handleSend(opt.ms);
                      }}
                      className="block w-full rounded-[7px] px-2.5 py-1.5 text-left text-[12px] hover:bg-[var(--fill-hover)]"
                    >
                      {opt.label}
                    </button>
                  ))}
                </div>
              )}
            </div>

            {/* Primary Send Pill */}
            <button
              type="button"
              disabled={sending}
              onClick={() => void handleSend(null)}
              style={{
                backgroundColor: "var(--compose-bg)",
                color: "var(--compose-ink)",
              }}
              className="inline-flex h-[32px] items-center gap-1.5 rounded-[16px] px-4 text-[13px] font-semibold transition-opacity hover:opacity-90 disabled:opacity-50"
            >
              <Send size={13} />
              <span>{sending ? "Sending…" : "Send"}</span>
            </button>
          </div>
        </div>
      </div>
    </div>
  );
};
