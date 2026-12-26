import React, { useMemo, useRef, useState } from "react";
import {
  AlertCircle,
  AlertTriangle,
  ArrowUp,
  Check,
  ChevronDown,
  Clock,
  Copy,
  Inbox,
  Mic,
  Newspaper,
  Paperclip,
  Reply,
  Square,
  SquarePen,
  Sun,
  Wrench,
  X,
} from "lucide-react";
import type { AiApprovalRequest, AiChatScope, AiToolCall } from "../lib/bindings";
import { useAppStore } from "../stores/useAppStore";
import { cn } from "../lib/cn";
import { formatRelativeTime } from "../lib/format";
import { SparkleIcon } from "./BrandMark";
import { openContextMenu } from "./ContextMenu";

function normalizeBodyPreview(raw: string): string {
  return raw
    .replace(/\\r\\n/g, "\n")
    .replace(/\\n/g, "\n")
    .replace(/\\t/g, "  ")
    .trim();
}

function formatToolCallLabel(tc: AiToolCall): string {
  if (tc.summary && tc.summary.trim() && !/^[a-z0-9_]+$/.test(tc.summary.trim())) {
    return tc.summary.trim();
  }
  const running = tc.status === "running";
  const failed = tc.status === "failed";
  const cancelled = tc.status === "cancelled";

  switch (tc.name) {
    case "send_email":
      if (running) return "Sending mail…";
      if (cancelled) return "Send cancelled";
      if (failed) return "Could not send mail";
      return "Mail sent";
    case "draft_email":
      if (running) return "Drafting email…";
      if (cancelled) return "Draft cancelled";
      return "Draft ready";
    case "search_emails":
      return running ? "Searching mail…" : "Searched mail";
    case "list_emails":
      return running ? "Checking inbox…" : "Checked inbox";
    case "read_email":
    case "read_thread":
      return running ? "Reading email…" : "Read email";
    case "list_accounts":
      return running ? "Checking accounts…" : "Checked accounts";
    case "list_folders":
      return running ? "Checking folders…" : "Checked folders";
    case "list_labels":
      return running ? "Checking labels…" : "Checked labels";
    case "propose_action":
      if (running) return "Preparing action…";
      if (cancelled) return "Action cancelled";
      return "Action completed";
    case "ask_question":
      return running ? "Waiting for your answer…" : "Answered question";
    case "list_events":
      return running ? "Checking calendar…" : "Checked calendar";
    case "create_event":
      return running ? "Creating event…" : "Event created";
    case "change_event":
      return running ? "Updating event…" : "Event updated";
    case "delete_event":
      return running ? "Removing event…" : "Event removed";
    case "respond_to_invite":
      return running ? "Updating RSVP…" : "RSVP updated";
    default:
      return tc.name.replace(/_/g, " ").replace(/^\w/, (c) => c.toUpperCase());
  }
}

function renderInlineMarkdown(text: string): React.ReactNode[] {
  const parts = text.split(/(\*\*[^*\n]+\*\*|`[^`\n]+`|\*[^*\n]+\*)/g);
  return parts.map((part, idx) => {
    if (part.startsWith("**") && part.endsWith("**") && part.length > 4) {
      return (
        <strong key={idx} className="font-semibold text-[var(--text-primary)]">
          {part.slice(2, -2)}
        </strong>
      );
    }
    if (part.startsWith("`") && part.endsWith("`") && part.length > 2) {
      return (
        <code
          key={idx}
          className="rounded-[4px] bg-[var(--fill-pill)] px-1.5 py-0.5 font-mono text-[12px] text-[var(--text-primary)]"
        >
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("*") && part.endsWith("*") && part.length > 2) {
      return (
        <em key={idx} className="italic">
          {part.slice(1, -1)}
        </em>
      );
    }
    return part;
  });
}

function renderMarkdown(content: string): React.ReactNode {
  const lines = content.split(/\r?\n/);
  const blocks: React.ReactNode[] = [];
  let i = 0;

  while (i < lines.length) {
    const line = lines[i];
    const trimmed = line.trim();

    if (!trimmed) {
      i++;
      continue;
    }

    if (/^#{1,3}\s+/.test(trimmed)) {
      const headingText = trimmed.replace(/^#{1,3}\s+/, "");
      blocks.push(
        <p key={`h-${i}`} className="font-semibold text-[var(--text-primary)] mt-1">
          {renderInlineMarkdown(headingText)}
        </p>
      );
      i++;
      continue;
    }

    if (/^[-*]\s+/.test(trimmed)) {
      const items: string[] = [];
      const start = i;
      while (i < lines.length && /^[-*]\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^[-*]\s+/, ""));
        i++;
      }
      blocks.push(
        <ul key={`ul-${start}`} className="list-disc space-y-1 pl-5">
          {items.map((item, j) => (
            <li key={j}>{renderInlineMarkdown(item)}</li>
          ))}
        </ul>
      );
      continue;
    }

    if (/^\d+\.\s+/.test(trimmed)) {
      const items: string[] = [];
      const start = i;
      while (i < lines.length && /^\d+\.\s+/.test(lines[i].trim())) {
        items.push(lines[i].trim().replace(/^\d+\.\s+/, ""));
        i++;
      }
      blocks.push(
        <ol key={`ol-${start}`} className="list-decimal space-y-1 pl-5">
          {items.map((item, j) => (
            <li key={j}>{renderInlineMarkdown(item)}</li>
          ))}
        </ol>
      );
      continue;
    }

    const paraLines: string[] = [];
    const start = i;
    while (
      i < lines.length &&
      lines[i].trim() !== "" &&
      !/^#{1,3}\s+/.test(lines[i].trim()) &&
      !/^[-*]\s+/.test(lines[i].trim()) &&
      !/^\d+\.\s+/.test(lines[i].trim())
    ) {
      paraLines.push(lines[i].trim());
      i++;
    }
    blocks.push(
      <p key={`p-${start}`}>
        {paraLines.map((pl, j) => (
          <React.Fragment key={j}>
            {j > 0 && <br />}
            {renderInlineMarkdown(pl)}
          </React.Fragment>
        ))}
      </p>
    );
  }

  return <div className="space-y-2">{blocks}</div>;
}

const SLASH_COMMANDS = [
  { cmd: "/summarize", desc: "Summarize recent unread threads" },
  { cmd: "/reply", desc: "Draft a reply to the open email" },
  { cmd: "/urgent", desc: "Find urgent messages needing action" },
  { cmd: "/unread", desc: "List all unread emails across accounts" },
  { cmd: "/newsletters", desc: "Find and clean up newsletters" },
  { cmd: "/receipts", desc: "Summarize recent receipts & invoices" },
  { cmd: "/schedule", desc: "Check upcoming meetings & availability" },
  { cmd: "/followups", desc: "Show threads waiting for a reply" },
  { cmd: "/draft", desc: "Compose a new email draft with AI" },
  { cmd: "/cleanup", desc: "Propose bulk archive/cleanup actions" },
  { cmd: "/memory", desc: "Inspect learned writing style habits" },
];

const STARTER_PROMPTS = [
  {
    key: "needsReply",
    text: "What needs a reply?",
    color: "#0A84FF",
    icon: Reply,
  },
  {
    key: "catchUp",
    text: "Catch me up on today",
    color: "#FF9F0A",
    icon: Sun,
  },
  {
    key: "urgent",
    text: "Anything urgent?",
    color: "#FF453A",
    icon: AlertCircle,
  },
  {
    key: "newsletters",
    text: "Clear out newsletters",
    color: "#BF5AF2",
    icon: Newspaper,
  },
];

interface AiChatViewProps {
  compact?: boolean;
}

export const AiChatView: React.FC<AiChatViewProps> = ({ compact = false }) => {
  const settings = useAppStore((s) => s.settings);
  const accounts = useAppStore((s) => s.accounts);
  const aiProviders = useAppStore((s) => s.aiProviders);
  const aiSessions = useAppStore((s) => s.aiSessions);
  const activeAiSessionId = useAppStore((s) => s.activeAiSessionId);
  const aiStreaming = useAppStore((s) => s.aiStreaming);
  const aiStreamingText = useAppStore((s) => s.aiStreamingText);
  const aiPendingUserPrompt = useAppStore((s) => s.aiPendingUserPrompt);
  const aiLiveToolCalls = useAppStore((s) => s.aiLiveToolCalls);
  const aiPendingApprovals = useAppStore((s) => s.aiPendingApprovals);
  const aiLastError = useAppStore((s) => s.aiLastError);
  const threads = useAppStore((s) => s.threads);

  const sendAiPrompt = useAppStore((s) => s.sendAiPrompt);
  const cancelAiPrompt = useAppStore((s) => s.cancelAiPrompt);
  const newAiSession = useAppStore((s) => s.newAiSession);
  const selectAiSession = useAppStore((s) => s.selectAiSession);
  const resolveAiApproval = useAppStore((s) => s.resolveAiApproval);
  const openSettings = useAppStore((s) => s.openSettings);
  const openCompose = useAppStore((s) => s.openCompose);
  const openThread = useAppStore((s) => s.openThread);

  const [input, setInput] = useState("");
  const [scope, setScope] = useState<AiChatScope>({ kind: "all_accounts" });
  const [showScopeMenu, setShowScopeMenu] = useState(false);
  const [showModelMenu, setShowModelMenu] = useState(false);
  const [showHistory, setShowHistory] = useState(false);
  const [listening, setListening] = useState(false);
  const textareaRef = useRef<HTMLTextAreaElement>(null);

  const activeSession = useMemo(
    () => aiSessions.find((s) => s.id === activeAiSessionId) ?? null,
    [aiSessions, activeAiSessionId]
  );

  const activeProvider = useMemo(
    () =>
      aiProviders.find((p) => p.provider === settings.ai.activeProvider) ??
      aiProviders[0],
    [aiProviders, settings.ai.activeProvider]
  );

  const isUnconfigured = activeProvider?.status !== "ready";
  const firstName = accounts[0]?.displayName?.split(" ")[0] ?? "Ahmed";
  const slashMatches = input.startsWith("/")
    ? SLASH_COMMANDS.filter((c) => c.cmd.startsWith(input.split(" ")[0].toLowerCase()))
    : [];

  const scopeLabel =
    scope.kind === "all_accounts"
      ? "All Accounts"
      : scope.kind === "account"
        ? accounts.find((a) => a.id === scope.accountId)?.accountName ?? "Account"
        : "Open Email";

  const handleSend = async (overrideText?: string) => {
    const text = (overrideText ?? input).trim();
    if (!text || aiStreaming) return;
    setInput("");
    await sendAiPrompt(text, scope);
  };

  const renderApprovalCard = (appr: AiApprovalRequest) => {
    const resolved = appr.status !== "pending";
    return (
      <div
        key={appr.id}
        className="mt-2.5 rounded-[14px] border border-[var(--border-strong)] bg-[var(--surface-elevated)] p-3.5"
      >
        <div className="flex items-center justify-between gap-2">
          <span className="inline-flex items-center gap-1.5 text-[11.5px] font-semibold uppercase tracking-wide text-[var(--palette-purple)]">
            <Wrench size={12} />
            {appr.kind.kind === "propose_action"
              ? `Proposed Action: ${appr.kind.action}`
              : appr.kind.kind === "draft_email"
                ? "AI Draft Ready"
                : appr.kind.kind === "send_email"
                  ? "Approval Required to Send"
                  : "Confirm Action"}
          </span>
          {resolved && (
            <span
              className={cn(
                "rounded-full px-2 py-0.5 text-[10.5px] font-semibold capitalize",
                appr.status === "approved"
                  ? "bg-[var(--palette-green)]/15 text-[var(--palette-green)]"
                  : "bg-[var(--palette-red)]/15 text-[var(--palette-red)]"
              )}
            >
              {appr.status}
            </span>
          )}
        </div>

        {appr.kind.kind === "propose_action" && (
          <div className="mt-2 space-y-1 text-[12.5px]">
            {appr.kind.reason && <p className="text-[var(--text-secondary)]">{appr.kind.reason}</p>}
            <ul className="list-disc pl-4 text-[var(--text-primary)]">
              {appr.kind.messageSubjects.map((sub, i) => (
                <li key={i} className="truncate">{sub}</li>
              ))}
            </ul>
          </div>
        )}

        {(appr.kind.kind === "draft_email" || appr.kind.kind === "send_email") && (
          <div className="mt-2 space-y-1.5 rounded-[10px] bg-[var(--surface-list)] p-2.5 text-[12px]">
            <div>
              <span className="text-[var(--text-secondary)]">To: </span>
              <span>{appr.kind.to.map((r) => r.name || r.email).join(", ")}</span>
            </div>
            <div>
              <span className="text-[var(--text-secondary)]">Subject: </span>
              <span className="font-medium">{appr.kind.subject}</span>
            </div>
            <p className="whitespace-pre-line border-t border-[var(--border-separator)] pt-1.5 text-[var(--text-primary)]/90">
              {normalizeBodyPreview(appr.kind.body)}
            </p>
          </div>
        )}

        {!resolved && (
          <div className="mt-3 flex flex-wrap items-center gap-2">
            <button
              type="button"
              onClick={() =>
                void resolveAiApproval({
                  approvalId: appr.id,
                  approved: true,
                  userResponse: null,
                  openInCompose: false,
                })
              }
              className="inline-flex h-[30px] items-center gap-1.5 rounded-full bg-[var(--accent)] px-3.5 text-[12px] font-semibold text-white hover:opacity-90"
            >
              <Check size={13} /> Approve
            </button>
            {(appr.kind.kind === "draft_email" || appr.kind.kind === "send_email") && (
              <button
                type="button"
                onClick={() => {
                  if (appr.kind.kind === "draft_email" || appr.kind.kind === "send_email") {
                    openCompose({
                      accountId: appr.kind.fromAccountId,
                      to: appr.kind.to,
                      cc: appr.kind.cc,
                      subject: appr.kind.subject,
                      body: appr.kind.body,
                    });
                  }
                }}
                className="inline-flex h-[30px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-3.5 text-[12px] font-medium hover:bg-[var(--fill-pill-hover)]"
              >
                Open in Compose
              </button>
            )}
            <button
              type="button"
              onClick={() =>
                void resolveAiApproval({
                  approvalId: appr.id,
                  approved: false,
                  userResponse: null,
                  openInCompose: false,
                })
              }
              className="inline-flex h-[30px] items-center gap-1 rounded-full bg-[var(--fill-pill)] px-3 text-[12px] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
            >
              <X size={13} /> Reject
            </button>
          </div>
        )}
      </div>
    );
  };

  const composerCard = (
    <div
      className={cn(
        "relative w-full rounded-[18px] transition-all",
        aiStreaming
          ? "ai-border-active"
          : "border border-[var(--border-separator)] bg-[var(--surface-elevated)]/90"
      )}
    >
      {/* 11 Slash Commands Popup */}
      {slashMatches.length > 0 && (
        <div
          className="animate-modal-in absolute bottom-full left-0 mb-2 w-full max-h-[220px] overflow-y-auto rounded-[12px] p-1.5 z-30"
          style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
        >
          {slashMatches.map((sc) => (
            <button
              key={sc.cmd}
              type="button"
              onClick={() => {
                setInput(`${sc.cmd} `);
                textareaRef.current?.focus();
              }}
              className="flex w-full items-center justify-between rounded-[8px] px-2.5 py-1.5 text-left hover:bg-[var(--fill-hover)]"
            >
              <span className="font-mono text-[12px] font-semibold text-[var(--accent)]">{sc.cmd}</span>
              <span className="text-[11.5px] text-[var(--text-secondary)]">{sc.desc}</span>
            </button>
          ))}
        </div>
      )}

      <textarea
        ref={textareaRef}
        value={input}
        onChange={(e) => setInput(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && !e.shiftKey) {
            e.preventDefault();
            void handleSend();
          }
        }}
        rows={2}
        placeholder="How can I help with your mail?"
        className="w-full resize-none bg-transparent px-4 pt-3.5 pb-1 text-[14px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none"
      />

      {/* Composer Bottom Control Bar (matching Screenshot 1 & 2!) */}
      <div className="flex items-center justify-between gap-2 px-3 pb-2.5 pt-1">
        <div className="flex items-center gap-1.5">
          <button
            type="button"
            title="Attach file to AI context"
            className="inline-flex h-[30px] w-[30px] items-center justify-center rounded-full bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
          >
            <Paperclip size={13.5} />
          </button>

          {/* Search Scope Dropdown */}
          <div className="relative">
            <button
              type="button"
              onClick={() => setShowScopeMenu((v) => !v)}
              className="inline-flex h-[30px] items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-3 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
            >
              <span className="opacity-75">Search</span>
              <Inbox size={12.5} />
              <span className="text-[var(--text-primary)]">{scopeLabel}</span>
              <ChevronDown size={12} />
            </button>

            {showScopeMenu && (
              <div
                className="animate-modal-in absolute bottom-full left-0 mb-1.5 w-[210px] rounded-[12px] p-1.5 z-30"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                <button
                  type="button"
                  onClick={() => {
                    setScope({ kind: "all_accounts" });
                    setShowScopeMenu(false);
                  }}
                  className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)]"
                >
                  <Inbox size={13} /> All Accounts
                </button>
                {accounts.map((acc) => (
                  <button
                    key={acc.id}
                    type="button"
                    onClick={() => {
                      setScope({ kind: "account", accountId: acc.id });
                      setShowScopeMenu(false);
                    }}
                    className="flex w-full items-center gap-2 rounded-[8px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)] truncate"
                  >
                    <span className="truncate">{acc.accountName}</span>
                  </button>
                ))}
              </div>
            )}
          </div>
        </div>

        {/* Right Controls: Model Picker, Voice Mic, Send Up-Arrow */}
        <div className="flex items-center gap-1.5">
          <div className="relative">
            <button
              type="button"
              onClick={() => setShowModelMenu((v) => !v)}
              className="inline-flex h-[28px] items-center gap-1 rounded-full px-2.5 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
            >
              {isUnconfigured && (
                <AlertTriangle size={12} className="text-[var(--palette-orange)]" />
              )}
              <span>{activeProvider?.displayName ?? "Gemini"}</span>
              <ChevronDown size={12} />
            </button>

            {showModelMenu && (
              <div
                className="animate-modal-in absolute bottom-full right-0 mb-1.5 w-[200px] rounded-[12px] p-1.5 z-30"
                style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
              >
                {aiProviders.slice(0, 6).map((p) => (
                  <button
                    key={p.provider}
                    type="button"
                    onClick={() => {
                      setShowModelMenu(false);
                      openSettings("ai_providers");
                    }}
                    className="flex w-full items-center justify-between rounded-[8px] px-2.5 py-1.5 text-[12px] hover:bg-[var(--fill-hover)]"
                  >
                    <span>{p.displayName}</span>
                    <span
                      className={cn(
                        "text-[10px]",
                        p.status === "ready" ? "text-[var(--palette-green)]" : "text-[var(--text-tertiary)]"
                      )}
                    >
                      {p.status === "ready" ? "Ready" : "Setup"}
                    </span>
                  </button>
                ))}
              </div>
            )}
          </div>

          <button
            type="button"
            onClick={() => setListening((v) => !v)}
            title="Voice Dictation"
            className={cn(
              "inline-flex h-[30px] w-[30px] items-center justify-center rounded-full transition-colors",
              listening
                ? "bg-[var(--palette-red)] text-white"
                : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
            )}
          >
            <Mic size={13.5} />
          </button>

          {aiStreaming ? (
            <button
              type="button"
              data-testid="ai-cancel-button"
              onClick={() => void cancelAiPrompt()}
              aria-label="Cancel prompt"
              title="Stop generating"
              className="press-scale inline-flex h-[30px] w-[30px] items-center justify-center rounded-[8px] bg-[#FF453A] text-white hover:bg-[#E0352B] transition-colors shadow-sm"
            >
              <Square size={11} className="fill-white" />
            </button>
          ) : (
            <button
              type="button"
              disabled={!input.trim()}
              onClick={() => void handleSend()}
              title="Send (Enter)"
              className="inline-flex h-[30px] w-[30px] items-center justify-center rounded-full bg-[var(--fill-pill-hover)] text-[var(--text-primary)] hover:bg-[var(--accent)] hover:text-white disabled:opacity-40 transition-colors"
            >
              <ArrowUp size={14} strokeWidth={2.2} />
            </button>
          )}
        </div>
      </div>
    </div>
  );

  return (
    <section
      aria-label="Ask AI Assistant"
      className="poolb-pane relative flex min-w-[340px] flex-1 flex-col overflow-hidden rounded-[10px] border border-[var(--border-edge)]"
      style={{ backgroundColor: compact ? "var(--surface-assistant)" : "var(--surface-reader)" }}
    >
      {/* Top Header: + Gemini (left) & History / New Chat (right) */}
      <div className="flex h-[52px] shrink-0 items-center justify-between px-4">
        <div className="flex items-center gap-2 text-[14px] font-semibold text-[var(--text-primary)]">
          <SparkleIcon size={14} className="text-[var(--text-primary)]" />
          <span>{activeProvider?.displayName ?? "Gemini"}</span>
        </div>

        <div className="relative flex items-center gap-1 rounded-full bg-[var(--fill-pill)] p-0.5">
          <button
            type="button"
            onClick={() => setShowHistory((v) => !v)}
            title="Chat History"
            className="inline-flex h-[28px] w-[28px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
          >
            <Clock size={14} />
          </button>
          <button
            type="button"
            onClick={() => {
              newAiSession();
              setShowHistory(false);
            }}
            title="New Chat"
            className="inline-flex h-[28px] w-[28px] items-center justify-center rounded-full text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
          >
            <SquarePen size={13.5} />
          </button>

          {showHistory && (
            <div
              className="animate-modal-in absolute right-0 top-[36px] z-30 w-[250px] rounded-[12px] p-2"
              style={{ backgroundColor: "var(--surface-popover)", boxShadow: "var(--shadow-popover)" }}
            >
              <div className="px-2 pb-1.5 text-[11px] font-semibold text-[var(--text-secondary)]">
                Recent Chats
              </div>
              {aiSessions.length === 0 ? (
                <div className="px-2 py-4 text-center text-[12px] text-[var(--text-tertiary)]">
                  No past chats yet
                </div>
              ) : (
                <div className="max-h-[220px] space-y-0.5 overflow-y-auto">
                  {aiSessions.map((s) => (
                    <button
                      key={s.id}
                      type="button"
                      onClick={() => {
                        selectAiSession(s.id);
                        setShowHistory(false);
                      }}
                      className={cn(
                        "flex w-full items-center justify-between rounded-[8px] px-2 py-1.5 text-left text-[12px] hover:bg-[var(--fill-hover)]",
                        s.id === activeAiSessionId && "bg-[var(--fill-selected)]"
                      )}
                    >
                      <span className="truncate">{s.title}</span>
                      <span className="ml-2 shrink-0 text-[10px] text-[var(--text-tertiary)]">
                        {formatRelativeTime(s.updatedAt)}
                      </span>
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}
        </div>
      </div>

      {/* Empty State vs Active Conversation */}
      {!activeSession && !aiStreaming && !aiLastError ? (
        <div className="flex flex-1 flex-col items-center justify-center px-6 pb-10">
          <div className="w-full max-w-[540px]">
            {settings.askAi.showGreeting && (
              <div className="mb-4">
                <h2
                  className={cn(
                    "font-editorial flex items-center gap-2.5 text-[var(--text-primary)]",
                    compact ? "text-[24px]" : "text-[30px]"
                  )}
                >
                  <SparkleIcon size={compact ? 18 : 22} className="shrink-0" />
                  <span>Hello, {firstName}</span>
                </h2>

                {isUnconfigured && (
                  <div className="mt-2.5 space-y-1.5">
                    <p className="text-[13px] text-[var(--text-secondary)]">
                      Set up free AI with Google Gemini to chat. It takes a minute and costs nothing.
                    </p>
                    <button
                      type="button"
                      onClick={() => openSettings("ai_providers")}
                      className="inline-flex items-center gap-1.5 text-[13px] font-medium text-[var(--palette-purple)] hover:underline"
                    >
                      <SparkleIcon size={12} />
                      <span>Set Up Free AI</span>
                    </button>
                  </div>
                )}
              </div>
            )}

            {composerCard}

            {/* 4 Colored Starter Prompt Rows (exact Screenshot 1!) */}
            <div className="mt-4 space-y-1 pl-1">
              {STARTER_PROMPTS.filter((s) => settings.askAi.enabledStarters[s.key] !== false).map(
                (starter) => {
                  const Icon = starter.icon;
                  return (
                    <button
                      key={starter.key}
                      type="button"
                      onClick={() => void handleSend(starter.text)}
                      className="flex w-full items-center gap-2.5 rounded-[9px] px-2.5 py-2 text-left text-[13px] text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
                    >
                      <span style={{ color: starter.color }} className="inline-flex shrink-0 opacity-85">
                        <Icon size={14} strokeWidth={2} />
                      </span>
                      <span>{starter.text}</span>
                    </button>
                  );
                }
              )}
            </div>
          </div>
        </div>
      ) : (
        /* Active Conversation Stream */
        <>
          <div className="flex-1 overflow-y-auto px-5 pb-4">
            <div className="mx-auto max-w-[660px] space-y-5">
              {activeSession?.messages.map((msg) => {
                if (msg.role === "user") {
                  return (
                    <div key={msg.id} className="flex justify-end">
                      <div
                        onContextMenu={(e) =>
                          openContextMenu(e, [
                            { kind: "header", id: "hdr-ai-u", label: "Your Prompt" },
                            {
                              id: "ai-u-copy",
                              label: "Copy Prompt",
                              icon: <Copy size={13.5} />,
                              onSelect: () => {
                                void navigator.clipboard?.writeText(msg.content);
                              },
                            },
                            {
                              id: "ai-u-new",
                              label: "New Chat",
                              icon: <SquarePen size={13.5} />,
                              onSelect: () => newAiSession(),
                            },
                          ])
                        }
                        className="max-w-[82%] rounded-[16px] bg-[var(--fill-selected)] px-4 py-2.5 text-[13.5px] text-[var(--text-primary)]"
                      >
                        {msg.content}
                      </div>
                    </div>
                  );
                }

                return (
                  <div
                    key={msg.id}
                    onContextMenu={(e) =>
                      openContextMenu(e, [
                        { kind: "header", id: "hdr-ai-a", label: "Ask AI Response" },
                        {
                          id: "ai-a-copy",
                          label: "Copy Response",
                          icon: <Copy size={13.5} />,
                          onSelect: () => {
                            void navigator.clipboard?.writeText(msg.content);
                          },
                        },
                        {
                          id: "ai-a-new",
                          label: "New Chat",
                          icon: <SquarePen size={13.5} />,
                          onSelect: () => newAiSession(),
                        },
                      ])
                    }
                    className="space-y-2.5"
                  >
                    {/* Tool Steps Pill */}
                    {msg.toolCalls.length > 0 && (
                      <div className="flex flex-wrap gap-1.5">
                        {msg.toolCalls.map((tc) => (
                          <span
                            key={tc.id}
                            className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11px] text-[var(--text-secondary)]"
                          >
                            <Wrench size={11} className="text-[var(--palette-teal)]" />
                            <span>{formatToolCallLabel(tc)}</span>
                          </span>
                        ))}
                      </div>
                    )}

                    {/* Assistant Response Text */}
                    <div className="text-[13.5px] leading-relaxed text-[var(--text-primary)]/95">
                      {renderMarkdown(msg.content)}
                    </div>

                    {/* Interactive Human-in-the-Loop Approval Cards */}
                    {msg.approvals.map((appr) => renderApprovalCard(appr))}

                    {/* Referenced Emails Cards */}
                    {msg.referencedEmails.length > 0 && (
                      <div className="grid grid-cols-1 gap-1.5 pt-1 sm:grid-cols-2">
                        {msg.referencedEmails.map((ref) => {
                          const matchedThread = threads.find((t) => t.subject === ref.subject);
                          return (
                            <button
                              key={ref.messageId}
                              type="button"
                              onClick={() => matchedThread && void openThread(matchedThread.id)}
                              className="flex flex-col rounded-[10px] border border-[var(--border-separator)] bg-[var(--surface-settings-card)] p-2.5 text-left hover:bg-[var(--fill-hover)] transition-colors"
                            >
                              <span className="truncate text-[12px] font-semibold text-[var(--text-primary)]">
                                {ref.senderName}
                              </span>
                              <span className="truncate text-[11.5px] text-[var(--text-secondary)]">
                                {ref.subject}
                              </span>
                            </button>
                          );
                        })}
                      </div>
                    )}

                    {/* Follow-up Question Pills */}
                    {settings.askAi.suggestFollowUps && msg.followUps.length > 0 && (
                      <div className="flex flex-wrap gap-1.5 pt-1">
                        {msg.followUps.map((fu) => (
                          <button
                            key={fu}
                            type="button"
                            onClick={() => void handleSend(fu)}
                            className="rounded-full border border-[var(--border-separator)] bg-[var(--fill-pill)] px-3 py-1 text-[11.5px] text-[var(--text-secondary)] hover:bg-[var(--fill-pill-hover)] hover:text-[var(--text-primary)]"
                          >
                            {fu}
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                );
              })}

              {aiLastError && !aiStreaming && (
                <div
                  role="alert"
                  className="rounded-[14px] border border-[var(--palette-red)]/30 bg-[var(--palette-red)]/10 p-3.5 text-[12.5px]"
                >
                  <div className="flex items-start gap-2.5">
                    <AlertCircle size={16} className="mt-0.5 shrink-0 text-[var(--palette-red)]" />
                    <div className="min-w-0 flex-1 space-y-2">
                      <p className="leading-relaxed text-[var(--text-primary)]">{aiLastError}</p>
                      <div className="flex flex-wrap items-center gap-2">
                        <button
                          type="button"
                          onClick={() => openSettings("ai_providers")}
                          className="rounded-full bg-[var(--fill-pill)] px-3 py-1 text-[11.5px] font-semibold text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]"
                        >
                          Open AI Providers
                        </button>
                      </div>
                    </div>
                  </div>
                </div>
              )}

              {aiStreaming && (
                <div className="space-y-3">
                  {/* Show the user's just-sent prompt immediately */}
                  {aiPendingUserPrompt && (
                    <div className="flex justify-end">
                      <div className="max-w-[82%] rounded-[16px] bg-[var(--fill-selected)] px-4 py-2.5 text-[13.5px] text-[var(--text-primary)]">
                        {aiPendingUserPrompt}
                      </div>
                    </div>
                  )}

                  {/* Live tool execution steps */}
                  {aiLiveToolCalls.length > 0 && (
                    <div className="flex flex-wrap gap-1.5">
                      {aiLiveToolCalls.map((tc) => (
                        <span
                          key={tc.id}
                          className="inline-flex items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-2.5 py-1 text-[11px] text-[var(--text-secondary)]"
                        >
                          <Wrench size={11} className="text-[var(--palette-teal)]" />
                          <span>{formatToolCallLabel(tc)}</span>
                        </span>
                      ))}
                    </div>
                  )}

                  {/* Live Human-in-the-Loop Approval Cards (e.g. Send Email confirmation!) */}
                  {aiPendingApprovals.map((appr) => renderApprovalCard(appr))}

                  <div className="inline-flex items-center gap-1.5 text-[11.5px] text-[var(--palette-purple)]">
                    <SparkleIcon size={12} className="ai-ring-spin" />
                    <span>
                      {aiPendingApprovals.length > 0
                        ? "Waiting for your confirmation…"
                        : "Thinking…"}
                    </span>
                  </div>
                  {aiStreamingText && (
                    <div className="text-[13.5px] leading-relaxed text-[var(--text-primary)]">
                      {renderMarkdown(aiStreamingText)}
                    </div>
                  )}
                </div>
              )}
            </div>
          </div>

          <div className="shrink-0 px-5 pb-4 pt-2">
            <div className="mx-auto max-w-[660px]">{composerCard}</div>
          </div>
        </>
      )}
    </section>
  );
};
