import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Bold,
  Check,
  CheckCircle2,
  CheckSquare,
  Code,
  Columns2,
  Copy,
  CopyPlus,
  Eye,
  FileText,
  Heading1,
  Heading2,
  Italic,
  List,
  ListChecks,
  Mail,
  Minus,
  NotebookPen,
  PenLine,
  Pin,
  PinOff,
  Plus,
  Quote,
  Search,
  Send,
  Sparkles,
  Tag,
  Trash2,
  Users,
  X,
} from "lucide-react";
import type { Note } from "../lib/bindings";
import { cn } from "../lib/cn";
import { formatRelativeTime } from "../lib/format";
import { useAppStore } from "../stores/useAppStore";
import { openContextMenu } from "../components/ContextMenu";
import {
  extractNotePreview,
  getTagColor,
  NOTE_TAG_COLORS,
  renderSafeMarkdown,
} from "./viewsUtils";

type EditorMode = "write" | "split" | "preview";
type QuickFilter = "all" | "pinned" | "linked";

interface NoteTemplate {
  id: string;
  title: string;
  subtitle: string;
  icon: React.FC<{ className?: string }>;
  accent: string;
  tag: string;
  defaultTitle: string;
  body: string;
}

const STARTER_TEMPLATES: NoteTemplate[] = [
  {
    id: "blank",
    title: "Blank Scratchpad",
    subtitle: "Clean Markdown canvas for quick thoughts & drafts",
    icon: NotebookPen,
    accent: "#3E62FF",
    tag: "personal",
    defaultTitle: "Untitled Note",
    body: "",
  },
  {
    id: "meeting",
    title: "Meeting Notes",
    subtitle: "Agenda, key decisions, and follow-up action items",
    icon: Users,
    accent: "#BF5AF2",
    tag: "meeting",
    defaultTitle: `Meeting Notes · ${new Date().toLocaleDateString(undefined, { month: "short", day: "numeric" })}`,
    body: [
      "## Agenda",
      "- Review current priorities and blockers",
      "- Confirm timeline and owners",
      "",
      "## Key Decisions",
      "- ",
      "",
      "## Action Items",
      "- [ ] Send summary email to attendees",
      "- [ ] Schedule follow-up check-in",
    ].join("\n"),
  },
  {
    id: "checklist",
    title: "Daily Checklist",
    subtitle: "Interactive tasks you can check off right inside Preview",
    icon: ListChecks,
    accent: "#30D158",
    tag: "todo",
    defaultTitle: `Today's Focus · ${new Date().toLocaleDateString(undefined, { weekday: "short", month: "short", day: "numeric" })}`,
    body: [
      "## Top 3 Priorities",
      "- [ ] Clear Waiting for Reply emails",
      "- [ ] Follow up on open threads",
      "- [ ] Prepare tomorrow's schedule",
      "",
      "## Quick Notes",
      "- ",
    ].join("\n"),
  },
  {
    id: "draft",
    title: "Email Outline",
    subtitle: "Draft a structured message and send directly to Compose",
    icon: Sparkles,
    accent: "#40CBE0",
    tag: "work",
    defaultTitle: "Email Outline",
    body: [
      "## Summary",
      "Main point in one clear sentence.",
      "",
      "## Details",
      "- Key context or numbers",
      "- Proposed next step",
      "",
      "## Ask",
      "> Let me know if Thursday works on your end.",
    ].join("\n"),
  },
];

function countChecklistProgress(text: string): { done: number; total: number } {
  const matches = text.match(/^\s*[-*]\s+\[[ xX]\]/gm);
  if (!matches) return { done: 0, total: 0 };
  const done = matches.filter((m) => /\[[xX]\]/.test(m)).length;
  return { done, total: matches.length };
}

function countWords(text: string): number {
  const trimmed = text.trim();
  if (!trimmed) return 0;
  return trimmed.split(/\s+/).length;
}

export const NotesPage: React.FC = () => {
  const notes = useAppStore((s) => s.notes);
  const saveNote = useAppStore((s) => s.saveNote);
  const deleteNote = useAppStore((s) => s.deleteNote);
  const openCompose = useAppStore((s) => s.openCompose);
  const openThread = useAppStore((s) => s.openThread);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const pushToast = useAppStore((s) => s.pushToast);

  const [searchQuery, setSearchQuery] = useState("");
  const [quickFilter, setQuickFilter] = useState<QuickFilter>("all");
  const [activeTagFilter, setActiveTagFilter] = useState<string | null>(null);
  const [selectedNoteId, setSelectedNoteId] = useState<string | null>(() => notes[0]?.id ?? null);
  const [editorMode, setEditorMode] = useState<EditorMode>("write");
  const [tagPopoverOpen, setTagPopoverOpen] = useState(false);
  const [customTagInput, setCustomTagInput] = useState("");
  const [copied, setCopied] = useState(false);

  // Local draft buffer for zero-latency typing + debounced auto-save
  const [draftTitle, setDraftTitle] = useState("");
  const [draftText, setDraftText] = useState("");
  const [saveState, setSaveState] = useState<"saved" | "saving">("saved");

  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
  const titleInputRef = useRef<HTMLInputElement | null>(null);
  const tagPopoverRef = useRef<HTMLDivElement | null>(null);

  const selectedNote = useMemo(
    () => notes.find((n) => n.id === selectedNoteId) ?? null,
    [notes, selectedNoteId]
  );

  // Sync draft buffer whenever selectedNoteId changes
  useEffect(() => {
    if (selectedNote) {
      setDraftTitle(selectedNote.title);
      setDraftText(selectedNote.text);
      setSaveState("saved");
    } else if (notes.length > 0 && !selectedNoteId) {
      setSelectedNoteId(notes[0].id);
    }
  }, [selectedNoteId, selectedNote?.id]);

  // Close tag popover on outside click
  useEffect(() => {
    if (!tagPopoverOpen) return;
    const onDown = (e: MouseEvent) => {
      if (tagPopoverRef.current && !tagPopoverRef.current.contains(e.target as Node)) {
        setTagPopoverOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [tagPopoverOpen]);

  useEffect(() => {
    return () => {
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
    };
  }, []);

  const scheduleAutoSave = useCallback(
    (note: Note, nextTitle: string, nextText: string) => {
      setSaveState("saving");
      if (saveTimerRef.current) clearTimeout(saveTimerRef.current);
      saveTimerRef.current = setTimeout(() => {
        const updated: Note = {
          ...note,
          title: nextTitle.trim() || "Untitled Note",
          text: nextText,
          preview: extractNotePreview(nextText),
          updatedAt: Date.now(),
        };
        void saveNote(updated).then(() => setSaveState("saved"));
      }, 320);
    },
    [saveNote]
  );

  const allAvailableTags = useMemo(() => {
    const set = new Set<string>(Object.keys(NOTE_TAG_COLORS));
    for (const n of notes) {
      for (const t of n.tags) set.add(t.toLowerCase());
    }
    return Array.from(set);
  }, [notes]);

  const activeFilterTags = useMemo(() => {
    const used = new Set<string>();
    for (const n of notes) {
      for (const t of n.tags) used.add(t.toLowerCase());
    }
    return Array.from(used).sort();
  }, [notes]);

  const filteredNotes = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return notes
      .filter((n) => {
        if (quickFilter === "pinned" && !n.isPinned) return false;
        if (quickFilter === "linked" && !n.linkedMessageId) return false;
        if (activeTagFilter && !n.tags.some((t) => t.toLowerCase() === activeTagFilter)) {
          return false;
        }
        if (!q) return true;
        return (
          n.title.toLowerCase().includes(q) ||
          n.text.toLowerCase().includes(q) ||
          n.tags.some((t) => t.toLowerCase().includes(q))
        );
      })
      .sort((a, b) => b.updatedAt - a.updatedAt);
  }, [notes, searchQuery, quickFilter, activeTagFilter]);

  const pinnedNotes = useMemo(
    () => filteredNotes.filter((n) => n.isPinned),
    [filteredNotes]
  );
  const unpinnedNotes = useMemo(
    () => filteredNotes.filter((n) => !n.isPinned),
    [filteredNotes]
  );

  const handleCreateNote = async (template?: NoteTemplate) => {
    const now = Date.now();
    const title = template?.defaultTitle ?? "Untitled Note";
    const body = template?.body ?? "";
    const tags = template?.tag
      ? [template.tag]
      : activeTagFilter
        ? [activeTagFilter]
        : [];
    const fresh: Note = {
      id: `note_${now}_${Math.random().toString(36).slice(2, 6)}`,
      title,
      text: body,
      preview: extractNotePreview(body),
      isPinned: quickFilter === "pinned",
      linkedMessageId: null,
      tags,
      createdAt: now,
      updatedAt: now,
    };
    await saveNote(fresh);
    setSelectedNoteId(fresh.id);
    setDraftTitle(fresh.title);
    setDraftText(fresh.text);
    setEditorMode(template?.id === "checklist" ? "split" : "write");
    requestAnimationFrame(() => {
      if (template && template.id !== "blank") {
        textareaRef.current?.focus();
      } else {
        titleInputRef.current?.focus();
        titleInputRef.current?.select();
      }
    });
  };

  const handleDuplicateNote = async (note: Note) => {
    const now = Date.now();
    const copy: Note = {
      ...note,
      id: `note_${now}_${Math.random().toString(36).slice(2, 6)}`,
      title: `${draftTitle.trim() || note.title} (Copy)`,
      text: draftText,
      preview: extractNotePreview(draftText),
      isPinned: false,
      createdAt: now,
      updatedAt: now,
    };
    await saveNote(copy);
    setSelectedNoteId(copy.id);
    pushToast({
      label: `Duplicated "${note.title}"`,
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2400,
    });
  };

  const handleDeleteNote = async (note: Note) => {
    // Cancel any pending debounced auto-save so it never resurrects the deleted note.
    if (saveTimerRef.current) {
      clearTimeout(saveTimerRef.current);
      saveTimerRef.current = null;
    }
    try {
      await deleteNote(note.id);
      if (selectedNoteId === note.id) {
        const remaining = notes.filter((n) => n.id !== note.id);
        setSelectedNoteId(remaining[0]?.id ?? null);
      }
      pushToast({
        label: `Deleted "${note.title || "Untitled Note"}"`,
        kind: "delete",
        undoToken: null,
        expiresAt: Date.now() + 2600,
      });
    } catch {
      pushToast({
        label: "Could not delete note",
        kind: "delete",
        undoToken: null,
        expiresAt: Date.now() + 3500,
      });
    }
  };

  const handleTogglePin = async (note: Note) => {
    await saveNote({
      ...note,
      title: draftTitle.trim() || note.title,
      text: draftText,
      preview: extractNotePreview(draftText),
      isPinned: !note.isPinned,
      updatedAt: Date.now(),
    });
  };

  const handleToggleTag = async (tag: string) => {
    if (!selectedNote) return;
    const norm = tag.trim().toLowerCase();
    if (!norm) return;
    const exists = selectedNote.tags.some((t) => t.toLowerCase() === norm);
    const nextTags = exists
      ? selectedNote.tags.filter((t) => t.toLowerCase() !== norm)
      : [...selectedNote.tags, norm];
    await saveNote({
      ...selectedNote,
      title: draftTitle.trim() || selectedNote.title,
      text: draftText,
      preview: extractNotePreview(draftText),
      tags: nextTags,
      updatedAt: Date.now(),
    });
  };

  const handleCopyMarkdown = () => {
    if (!selectedNote) return;
    const full = `# ${draftTitle.trim() || selectedNote.title}\n\n${draftText}`;
    void navigator.clipboard?.writeText(full);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1800);
  };

  const handleSendAsEmail = () => {
    if (!selectedNote) return;
    openCompose({
      subject: draftTitle.trim() || selectedNote.title,
      body: draftText,
    });
  };

  const handleJumpToLinkedEmail = (messageId: string) => {
    setActiveView("mail");
    void openThread(messageId);
  };

  const insertMarkdownSnippet = (prefix: string, suffix = "", placeholder = "text") => {
    if (!selectedNote || !textareaRef.current) return;
    const el = textareaRef.current;
    const start = el.selectionStart;
    const end = el.selectionEnd;
    const selected = draftText.slice(start, end) || placeholder;
    const nextText =
      draftText.slice(0, start) + prefix + selected + suffix + draftText.slice(end);
    setDraftText(nextText);
    scheduleAutoSave(selectedNote, draftTitle, nextText);
    requestAnimationFrame(() => {
      el.focus();
      el.setSelectionRange(start + prefix.length, start + prefix.length + selected.length);
    });
  };

  const handleToggleCheckboxLine = (lineIndex: number) => {
    if (!selectedNote) return;
    const lines = draftText.split(/\r?\n/);
    const line = lines[lineIndex];
    if (!line) return;
    if (/^\s*[-*]\s+\[ \]/.test(line)) {
      lines[lineIndex] = line.replace("[ ]", "[x]");
    } else if (/^\s*[-*]\s+\[[xX]\]/.test(line)) {
      lines[lineIndex] = line.replace(/\[[xX]\]/, "[ ]");
    }
    const nextText = lines.join("\n");
    setDraftText(nextText);
    scheduleAutoSave(selectedNote, draftTitle, nextText);
  };

  const wordCount = useMemo(() => countWords(draftText), [draftText]);
  const readMinutes = Math.max(1, Math.ceil(wordCount / 220));
  const checklist = useMemo(() => countChecklistProgress(draftText), [draftText]);

  const pinnedCount = useMemo(() => notes.filter((n) => n.isPinned).length, [notes]);
  const linkedCount = useMemo(() => notes.filter((n) => n.linkedMessageId).length, [notes]);

  const renderNoteRow = (note: Note) => {
    const active = selectedNoteId === note.id;
    const primaryTagColor = note.tags[0] ? getTagColor(note.tags[0]) : null;
    const tasks = countChecklistProgress(note.text);

    return (
      <div
        key={note.id}
        role="button"
        tabIndex={0}
        onClick={() => setSelectedNoteId(note.id)}
        onContextMenu={(e) =>
          openContextMenu(e, [
            { kind: "header", id: "hdr-note", label: note.title || "Untitled Note" },
            {
              id: "note-open",
              label: "Open Note",
              icon: <FileText size={13.5} />,
              onSelect: () => setSelectedNoteId(note.id),
            },
            {
              id: "note-pin",
              label: note.isPinned ? "Unpin Note" : "Pin Note",
              icon: note.isPinned ? <PinOff size={13.5} /> : <Pin size={13.5} />,
              onSelect: () => void handleTogglePin(note),
            },
            {
              id: "note-dup",
              label: "Duplicate Note",
              icon: <CopyPlus size={13.5} />,
              onSelect: () => void handleDuplicateNote(note),
            },
            {
              id: "note-copy",
              label: "Copy Markdown",
              icon: <Copy size={13.5} />,
              onSelect: () => {
                const full = `# ${note.title || "Untitled Note"}\n\n${note.text}`;
                void navigator.clipboard?.writeText(full);
                pushToast({
                  label: "Copied note Markdown",
                  kind: "move",
                  undoToken: null,
                  expiresAt: Date.now() + 2000,
                });
              },
            },
            {
              id: "note-email",
              label: "Send as Email",
              icon: <Send size={13.5} />,
              onSelect: () =>
                openCompose({
                  subject: note.title || "Untitled Note",
                  body: note.text,
                }),
            },
            { kind: "separator", id: "sep-note-del" },
            {
              id: "note-delete",
              label: "Delete Note",
              icon: <Trash2 size={13.5} />,
              danger: true,
              onSelect: () => void handleDeleteNote(note),
            },
          ])
        }
        onKeyDown={(e) => {
          if (e.key === "Enter" || e.key === " ") {
            e.preventDefault();
            setSelectedNoteId(note.id);
          }
        }}
        className={cn(
          "group relative w-full cursor-pointer rounded-[11px] border px-3 py-2.5 text-left transition-all flex flex-col gap-1.5",
          active
            ? "border-[#3E62FF]/40 bg-[#3E62FF]/10"
            : "border-transparent hover:border-[var(--border-separator)] hover:bg-[var(--fill-hover)]"
        )}
      >
        {active && (
          <span
            aria-hidden="true"
            className="absolute left-0 top-2.5 bottom-2.5 w-[3px] rounded-r-full bg-[#3E62FF]"
          />
        )}

        <div className="flex items-center gap-1.5 min-w-0">
          {primaryTagColor && (
            <span
              style={{ backgroundColor: primaryTagColor }}
              className="h-2 w-2 rounded-full shrink-0"
            />
          )}
          <span className="flex-1 text-[13px] font-semibold truncate text-[var(--text-primary)]">
            {note.title || "Untitled Note"}
          </span>
          {note.isPinned && (
            <Pin className="w-3 h-3 text-[var(--palette-orange)] shrink-0" />
          )}
          <button
            type="button"
            title="Delete note"
            aria-label={`Delete ${note.title || "note"}`}
            onClick={(e) => {
              e.stopPropagation();
              void handleDeleteNote(note);
            }}
            className="inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-[6px] text-[var(--text-tertiary)] opacity-0 transition-all group-hover:opacity-100 hover:bg-[#FF453A]/15 hover:text-[#FF453A]"
          >
            <Trash2 className="w-3 h-3" />
          </button>
        </div>

        <p className="text-[11.5px] text-[var(--text-secondary)] line-clamp-2 leading-[1.45]">
          {note.preview || "Start writing…"}
        </p>

        <div className="flex items-center justify-between gap-2 pt-0.5">
          <div className="flex items-center gap-1 min-w-0 overflow-hidden">
            {note.tags.slice(0, 2).map((t) => (
              <span
                key={t}
                style={{
                  color: getTagColor(t),
                  backgroundColor: `${getTagColor(t)}1F`,
                }}
                className="px-1.5 py-0.5 rounded-[5px] text-[10px] font-semibold truncate capitalize"
              >
                {t}
              </span>
            ))}
            {tasks.total > 0 && (
              <span
                className={cn(
                  "inline-flex items-center gap-0.5 rounded-[5px] px-1.5 py-0.5 text-[10px] font-semibold tabular-nums",
                  tasks.done === tasks.total
                    ? "bg-[var(--palette-green)]/15 text-[var(--palette-green)]"
                    : "bg-[var(--fill-pill)] text-[var(--text-secondary)]"
                )}
              >
                <CheckSquare className="w-2.5 h-2.5" />
                {tasks.done}/{tasks.total}
              </span>
            )}
            {note.linkedMessageId && (
              <Mail className="w-3 h-3 text-[#3E62FF] shrink-0" />
            )}
          </div>
          <span className="text-[10.5px] text-[var(--text-tertiary)] shrink-0 tabular-nums">
            {formatRelativeTime(note.updatedAt)}
          </span>
        </div>
      </div>
    );
  };

  return (
    <div className="flex h-full w-full gap-2 p-2 pt-2 pr-1 pb-1 overflow-hidden bg-[var(--surface-frame)] text-[var(--text-primary)] select-none">
      {/* =================================================================== */}
      {/* LEFT PANE: Refined Notes Sidebar (300px)                            */}
      {/* =================================================================== */}
      <aside
        onContextMenu={(e) =>
          openContextMenu(e, [
            { kind: "header", id: "hdr-notes-new", label: "Notes" },
            {
              id: "notes-new-blank",
              label: "New Blank Note",
              icon: <NotebookPen size={13.5} />,
              onSelect: () => void handleCreateNote(STARTER_TEMPLATES[0]),
            },
            {
              id: "notes-new-meeting",
              label: "New Meeting Notes",
              icon: <Users size={13.5} />,
              onSelect: () => void handleCreateNote(STARTER_TEMPLATES[1]),
            },
            {
              id: "notes-new-checklist",
              label: "New Daily Checklist",
              icon: <ListChecks size={13.5} />,
              onSelect: () => void handleCreateNote(STARTER_TEMPLATES[2]),
            },
          ])
        }
        className="w-[300px] shrink-0 h-full rounded-[10px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane"
      >
        <div className="p-3.5 pb-3 space-y-3 border-b border-[var(--border-separator)]">
          <div className="flex items-center justify-between gap-2">
            <div>
              <h1 className="text-[16px] font-bold font-display leading-tight tracking-[-0.01em]">
                Notes
              </h1>
              <p className="mt-0.5 text-[11.5px] text-[var(--text-secondary)] tabular-nums">
                {notes.length === 0
                  ? "Local Markdown workspace"
                  : `${notes.length} note${notes.length === 1 ? "" : "s"}`}
              </p>
            </div>
            <button
              type="button"
              onClick={() => void handleCreateNote()}
              className="press-scale h-8 px-3.5 rounded-full bg-[#3E62FF] text-white text-[12px] font-semibold inline-flex items-center gap-1.5 hover:bg-[#3356F0] transition-colors shadow-sm"
            >
              <Plus className="w-3.5 h-3.5 stroke-[2.5]" />
              <span>New</span>
            </button>
          </div>

          {/* Search Capsule */}
          <div className="relative">
            <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search notes, tasks, tags…"
              className="w-full h-[34px] pl-8.5 pr-7 rounded-[9px] bg-[var(--fill-pill)] border border-transparent text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:border-[#3E62FF]/50 focus:outline-none transition-colors"
            />
            {searchQuery && (
              <button
                type="button"
                onClick={() => setSearchQuery("")}
                className="absolute right-2.5 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)] hover:text-[var(--text-primary)]"
              >
                <X className="w-3.5 h-3.5" />
              </button>
            )}
          </div>

          {/* Quick View Filter Tabs */}
          <div className="grid grid-cols-3 gap-1 rounded-[9px] bg-[var(--fill-pill)] p-0.5 text-[11.5px] font-semibold">
            {(
              [
                { id: "all" as const, label: "All", count: notes.length },
                { id: "pinned" as const, label: "Pinned", count: pinnedCount },
                { id: "linked" as const, label: "Linked", count: linkedCount },
              ]
            ).map((tab) => (
              <button
                key={tab.id}
                type="button"
                onClick={() => setQuickFilter(tab.id)}
                className={cn(
                  "h-6 rounded-[7px] inline-flex items-center justify-center gap-1 transition-colors",
                  quickFilter === tab.id
                    ? "bg-[var(--surface-list)] text-[var(--text-primary)] shadow-xs"
                    : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                )}
              >
                <span>{tab.label}</span>
                {tab.count > 0 && (
                  <span className="text-[10px] text-[var(--text-tertiary)] tabular-nums">
                    {tab.count}
                  </span>
                )}
              </button>
            ))}
          </div>

          {/* Color Tag Filter Pills */}
          {activeFilterTags.length > 0 && (
            <div className="flex items-center gap-1 overflow-x-auto pb-0.5">
              <button
                type="button"
                onClick={() => setActiveTagFilter(null)}
                className={cn(
                  "px-2.5 h-6 rounded-full text-[11px] font-semibold shrink-0 transition-colors",
                  activeTagFilter === null
                    ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                    : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                )}
              >
                All tags
              </button>
              {activeFilterTags.map((tag) => {
                const active = activeTagFilter === tag;
                const hex = getTagColor(tag);
                return (
                  <button
                    key={tag}
                    type="button"
                    onClick={() => setActiveTagFilter(active ? null : tag)}
                    className={cn(
                      "px-2.5 h-6 rounded-full text-[11px] font-semibold inline-flex items-center gap-1.5 shrink-0 transition-colors",
                      active
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    <span
                      style={{ backgroundColor: hex }}
                      className="w-2 h-2 rounded-full shrink-0"
                    />
                    <span className="capitalize">{tag}</span>
                  </button>
                );
              })}
            </div>
          )}
        </div>

        {/* Notes List */}
        <div className="flex-1 min-h-0 overflow-y-auto p-2.5 space-y-3.5">
          {filteredNotes.length === 0 ? (
            <div className="py-12 px-4 text-center flex flex-col items-center">
              <div className="h-11 w-11 rounded-[12px] bg-[#3E62FF]/12 border border-[#3E62FF]/20 flex items-center justify-center text-[#3E62FF]">
                <NotebookPen className="w-5 h-5" />
              </div>
              <p className="mt-3 text-[13.5px] font-semibold text-[var(--text-primary)]">
                {notes.length === 0 ? "Your workspace is clear" : "No matching notes"}
              </p>
              <p className="mt-1 text-[11.5px] text-[var(--text-secondary)] leading-relaxed max-w-[210px]">
                {notes.length === 0
                  ? "Pick a starter template on the right or create a quick scratchpad."
                  : "Try clearing your search or switching filter tabs."}
              </p>
              {notes.length > 0 && (
                <button
                  type="button"
                  onClick={() => {
                    setSearchQuery("");
                    setQuickFilter("all");
                    setActiveTagFilter(null);
                  }}
                  className="mt-3 rounded-full bg-[var(--fill-pill)] px-3.5 py-1.5 text-[11.5px] font-semibold text-[var(--text-primary)] hover:bg-[var(--fill-pill-hover)]"
                >
                  Clear filters
                </button>
              )}
            </div>
          ) : (
            <>
              {pinnedNotes.length > 0 && (
                <div className="space-y-1">
                  <div className="px-2 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Pinned
                  </div>
                  {pinnedNotes.map(renderNoteRow)}
                </div>
              )}

              {unpinnedNotes.length > 0 && (
                <div className="space-y-1">
                  <div className="px-2 text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    {pinnedNotes.length > 0 ? "Recent" : "All Notes"}
                  </div>
                  {unpinnedNotes.map(renderNoteRow)}
                </div>
              )}
            </>
          )}
        </div>
      </aside>

      {/* =================================================================== */}
      {/* RIGHT PANE: Studio Markdown Editor or Starter Template Canvas       */}
      {/* =================================================================== */}
      <section className="flex-1 min-w-0 h-full rounded-[10px] bg-[var(--surface-reader)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        {selectedNote ? (
          <>
            {/* Top Editor Action Bar */}
            <header className="px-5 py-2.5 border-b border-[var(--border-separator)] flex items-center justify-between gap-3 flex-wrap shrink-0">
              <div className="flex items-center gap-2.5 min-w-0">
                <span className="inline-flex items-center gap-1.5 text-[11.5px] font-medium text-[var(--text-secondary)]">
                  {saveState === "saving" ? (
                    <>
                      <span className="h-1.5 w-1.5 rounded-full bg-[#3E62FF] animate-pulse" />
                      <span>Saving…</span>
                    </>
                  ) : (
                    <>
                      <CheckCircle2 className="w-3.5 h-3.5 text-[var(--palette-green)]" />
                      <span>Saved</span>
                    </>
                  )}
                </span>

                <span className="text-[11px] text-[var(--text-tertiary)]">·</span>
                <span className="text-[11.5px] text-[var(--text-secondary)] tabular-nums">
                  {wordCount} {wordCount === 1 ? "word" : "words"} · {readMinutes} min read
                </span>

                {checklist.total > 0 && (
                  <>
                    <span className="text-[11px] text-[var(--text-tertiary)]">·</span>
                    <span className="inline-flex items-center gap-1 rounded-full bg-[var(--palette-green)]/12 px-2 py-0.5 text-[11px] font-semibold text-[var(--palette-green)] tabular-nums">
                      <CheckSquare className="w-3 h-3" />
                      {checklist.done}/{checklist.total} done
                    </span>
                  </>
                )}

                {selectedNote.linkedMessageId && (
                  <button
                    type="button"
                    onClick={() => handleJumpToLinkedEmail(selectedNote.linkedMessageId!)}
                    className="h-6 px-2.5 rounded-full bg-[#3E62FF]/15 text-[#6FA8FF] text-[11px] font-semibold inline-flex items-center gap-1 hover:bg-[#3E62FF]/25 transition-colors"
                  >
                    <Mail className="w-3 h-3" />
                    <span>Open Linked Email</span>
                  </button>
                )}
              </div>

              <div className="flex items-center gap-1.5">
                {/* Write | Split | Preview Toggle */}
                <div className="flex items-center rounded-[8px] bg-[var(--fill-pill)] p-0.5 text-[11.5px] font-semibold">
                  {(
                    [
                      { id: "write", label: "Write", icon: <PenLine className="w-3 h-3" /> },
                      { id: "split", label: "Split", icon: <Columns2 className="w-3 h-3" /> },
                      { id: "preview", label: "Preview", icon: <Eye className="w-3 h-3" /> },
                    ] as const
                  ).map((m) => (
                    <button
                      key={m.id}
                      type="button"
                      onClick={() => setEditorMode(m.id)}
                      className={cn(
                        "h-6 px-2.5 rounded-[6px] inline-flex items-center gap-1 transition-colors",
                        editorMode === m.id
                          ? "bg-[var(--surface-list)] text-[var(--text-primary)] shadow-xs"
                          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      )}
                    >
                      {m.icon}
                      <span>{m.label}</span>
                    </button>
                  ))}
                </div>

                {/* Copy Markdown */}
                <button
                  type="button"
                  onClick={handleCopyMarkdown}
                  className="h-7 w-7 rounded-[7px] bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center transition-colors"
                  title={copied ? "Copied!" : "Copy Markdown"}
                >
                  {copied ? (
                    <Check className="w-3.5 h-3.5 text-[var(--palette-green)]" />
                  ) : (
                    <Copy className="w-3.5 h-3.5" />
                  )}
                </button>

                {/* Duplicate */}
                <button
                  type="button"
                  onClick={() => void handleDuplicateNote(selectedNote)}
                  className="h-7 w-7 rounded-[7px] bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center transition-colors"
                  title="Duplicate note"
                >
                  <CopyPlus className="w-3.5 h-3.5" />
                </button>

                {/* Pin */}
                <button
                  type="button"
                  onClick={() => void handleTogglePin(selectedNote)}
                  className={cn(
                    "h-7 w-7 rounded-[7px] inline-flex items-center justify-center transition-colors",
                    selectedNote.isPinned
                      ? "bg-[var(--palette-orange)]/20 text-[var(--palette-orange)]"
                      : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  )}
                  title={selectedNote.isPinned ? "Unpin note" : "Pin note"}
                >
                  {selectedNote.isPinned ? (
                    <PinOff className="w-3.5 h-3.5" />
                  ) : (
                    <Pin className="w-3.5 h-3.5" />
                  )}
                </button>

                {/* Color Tag Picker */}
                <div className="relative" ref={tagPopoverRef}>
                  <button
                    type="button"
                    onClick={() => setTagPopoverOpen((o) => !o)}
                    className={cn(
                      "h-7 px-2.5 rounded-[7px] text-[11.5px] font-semibold inline-flex items-center gap-1 transition-colors",
                      tagPopoverOpen
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                    title="Manage note tags"
                  >
                    <Tag className="w-3.5 h-3.5" />
                    <span>Tags</span>
                  </button>

                  {tagPopoverOpen && (
                    <div
                      style={{ boxShadow: "var(--shadow-popover)" }}
                      className="absolute right-0 mt-1.5 w-[240px] rounded-[12px] bg-[var(--surface-popover)] border border-[var(--border-separator)] p-3 z-30 space-y-2.5 animate-modal-in"
                    >
                      <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                        Color Tags
                      </div>
                      <div className="flex flex-wrap gap-1.5">
                        {allAvailableTags.map((tag) => {
                          const active = selectedNote.tags.some(
                            (t) => t.toLowerCase() === tag
                          );
                          const hex = getTagColor(tag);
                          return (
                            <button
                              key={tag}
                              type="button"
                              onClick={() => void handleToggleTag(tag)}
                              className={cn(
                                "px-2 py-1 rounded-full text-[11px] font-semibold inline-flex items-center gap-1.5 border transition-colors",
                                active
                                  ? "bg-[var(--fill-selected)] border-[var(--text-secondary)] text-[var(--text-primary)]"
                                  : "bg-[var(--fill-pill)] border-transparent text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                              )}
                            >
                              <span
                                style={{ backgroundColor: hex }}
                                className="w-2 h-2 rounded-full"
                              />
                              <span className="capitalize">{tag}</span>
                            </button>
                          );
                        })}
                      </div>
                      <form
                        onSubmit={(e) => {
                          e.preventDefault();
                          if (customTagInput.trim()) {
                            void handleToggleTag(customTagInput);
                            setCustomTagInput("");
                          }
                        }}
                        className="flex items-center gap-1.5 pt-1"
                      >
                        <input
                          type="text"
                          value={customTagInput}
                          onChange={(e) => setCustomTagInput(e.target.value)}
                          placeholder="Add custom tag…"
                          className="flex-1 h-7 px-2.5 rounded-[7px] bg-[var(--fill-pill)] text-[11.5px] focus:outline-none focus:ring-1 focus:ring-[#3E62FF]"
                        />
                        <button
                          type="submit"
                          className="h-7 px-2.5 rounded-[7px] bg-[#3E62FF] text-white text-[11px] font-semibold"
                        >
                          Add
                        </button>
                      </form>
                    </div>
                  )}
                </div>

                {/* Send as Email */}
                <button
                  type="button"
                  onClick={handleSendAsEmail}
                  style={{ backgroundColor: "var(--compose-bg)", color: "var(--compose-ink)" }}
                  className="press-scale h-7 px-3 rounded-full text-[11.5px] font-semibold inline-flex items-center gap-1.5 transition-opacity hover:opacity-90"
                >
                  <Send className="w-3 h-3" />
                  <span>Send as Email</span>
                </button>

                {/* Delete */}
                <button
                  type="button"
                  data-testid="delete-note-button"
                  onClick={() => void handleDeleteNote(selectedNote)}
                  className="press-scale h-7 px-2.5 rounded-[7px] bg-[#FF453A]/12 hover:bg-[#FF453A] text-[#FF453A] hover:text-white text-[11.5px] font-semibold inline-flex items-center gap-1.5 transition-colors"
                  title="Delete Note"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                  <span>Delete</span>
                </button>
              </div>
            </header>

            {/* Formatting & Metadata Strip */}
            <div className="px-6 pt-5 pb-3 shrink-0">
              <div className={cn("mx-auto", editorMode !== "split" && "max-w-[780px]")}>
                <input
                  ref={titleInputRef}
                  type="text"
                  value={draftTitle}
                  onChange={(e) => {
                    const next = e.target.value;
                    setDraftTitle(next);
                    scheduleAutoSave(selectedNote, next, draftText);
                  }}
                  placeholder="Untitled Note"
                  className="w-full bg-transparent text-[26px] font-bold font-display tracking-[-0.02em] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none select-text"
                />

                <div className="mt-2.5 flex items-center justify-between gap-3 flex-wrap">
                  <div className="flex items-center gap-1.5 flex-wrap">
                    {selectedNote.tags.map((tag) => (
                      <span
                        key={tag}
                        style={{
                          color: getTagColor(tag),
                          backgroundColor: `${getTagColor(tag)}20`,
                        }}
                        className="px-2.5 py-0.5 rounded-full text-[11px] font-semibold inline-flex items-center gap-1"
                      >
                        <span className="capitalize">{tag}</span>
                        <button
                          type="button"
                          onClick={() => void handleToggleTag(tag)}
                          className="hover:opacity-70"
                        >
                          <X className="w-2.5 h-2.5" />
                        </button>
                      </span>
                    ))}
                    <span className="text-[11.5px] text-[var(--text-tertiary)]">
                      Updated {formatRelativeTime(selectedNote.updatedAt)}
                    </span>
                  </div>

                  {editorMode !== "preview" && (
                    <div className="flex items-center gap-0.5 rounded-[9px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] px-1.5 py-1">
                      {[
                        { icon: Heading1, title: "Heading 1", fn: () => insertMarkdownSnippet("# ", "", "Title") },
                        { icon: Heading2, title: "Heading 2", fn: () => insertMarkdownSnippet("## ", "", "Section") },
                        { icon: Bold, title: "Bold", fn: () => insertMarkdownSnippet("**", "**", "bold") },
                        { icon: Italic, title: "Italic", fn: () => insertMarkdownSnippet("*", "*", "italic") },
                        { icon: Code, title: "Inline code", fn: () => insertMarkdownSnippet("`", "`", "code") },
                        { icon: List, title: "Bulleted list", fn: () => insertMarkdownSnippet("- ", "", "Item") },
                        { icon: CheckSquare, title: "Checklist item", fn: () => insertMarkdownSnippet("- [ ] ", "", "Task") },
                        { icon: Quote, title: "Quote", fn: () => insertMarkdownSnippet("> ", "", "Quote") },
                        { icon: Minus, title: "Divider", fn: () => insertMarkdownSnippet("\n---\n", "", "") },
                      ].map((tool) => (
                        <button
                          key={tool.title}
                          type="button"
                          onClick={tool.fn}
                          className="h-6 w-6 rounded-[6px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
                          title={tool.title}
                        >
                          <tool.icon className="w-3.5 h-3.5" />
                        </button>
                      ))}
                    </div>
                  )}
                </div>
              </div>
            </div>

            {/* Editor & Preview Canvas */}
            <div className="flex-1 min-h-0 flex overflow-hidden border-t border-[var(--border-separator)]">
              {editorMode !== "preview" && (
                <div
                  className={cn(
                    "flex-1 min-w-0 h-full overflow-y-auto px-6 py-5",
                    editorMode === "split" && "border-r border-[var(--border-separator)]"
                  )}
                >
                  <div className={cn("h-full mx-auto", editorMode !== "split" && "max-w-[780px]")}>
                    <textarea
                      ref={textareaRef}
                      value={draftText}
                      onChange={(e) => {
                        const next = e.target.value;
                        setDraftText(next);
                        scheduleAutoSave(selectedNote, draftTitle, next);
                      }}
                      placeholder="Write freely in Markdown — supports # headings, **bold**, - [ ] interactive checklists, > quotes, and code blocks…"
                      className="w-full h-full min-h-[380px] bg-transparent text-[14.5px] leading-[1.72] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none resize-none select-text"
                    />
                  </div>
                </div>
              )}

              {editorMode !== "write" && (
                <div className="flex-1 min-w-0 h-full overflow-y-auto px-6 py-5 select-text">
                  <div className={cn("mx-auto", editorMode !== "split" && "max-w-[780px]")}>
                    {draftText.trim() ? (
                      renderSafeMarkdown(draftText, handleToggleCheckboxLine)
                    ) : (
                      <div className="flex flex-col items-center justify-center py-16 text-center text-[var(--text-tertiary)]">
                        <FileText className="w-7 h-7 opacity-40" />
                        <p className="mt-2 text-[13px]">
                          Switch to Write or Split to start drafting this note.
                        </p>
                      </div>
                    )}
                  </div>
                </div>
              )}
            </div>
          </>
        ) : (
          /* Studio Starter Canvas when no note is open */
          <div className="relative flex-1 flex flex-col items-center justify-center overflow-y-auto p-8">
            <div
              aria-hidden="true"
              className="pointer-events-none absolute inset-0"
              style={{
                background:
                  "radial-gradient(ellipse 60% 45% at 50% 30%, rgba(62, 98, 255, 0.08) 0%, transparent 72%)",
              }}
            />

            <div className="relative z-10 w-full max-w-[620px] text-center">
              <div className="mx-auto inline-flex h-12 w-12 items-center justify-center rounded-[14px] border border-[#3E62FF]/25 bg-[#3E62FF]/12 text-[#3E62FF]">
                <NotebookPen className="w-6 h-6" />
              </div>

              <h2 className="mt-4 font-editorial text-[30px] leading-tight text-[var(--text-primary)]">
                Capture notes alongside your inbox
              </h2>
              <p className="mx-auto mt-2 max-w-[440px] text-[13.5px] leading-relaxed text-[var(--text-secondary)]">
                Keep fast local Markdown notes, meeting checklists, and email outlines — stored
                privately on your PC and ready to send in one click.
              </p>

              {/* 4 Starter Template Cards */}
              <div className="mt-7 grid grid-cols-1 gap-3 text-left sm:grid-cols-2">
                {STARTER_TEMPLATES.map((tpl) => {
                  const Icon = tpl.icon;
                  return (
                    <button
                      key={tpl.id}
                      type="button"
                      onClick={() => void handleCreateNote(tpl)}
                      className="press-scale group rounded-[14px] border border-[var(--border-separator)] bg-[var(--surface-sidebar)] p-4 text-left transition-all hover:border-[var(--border-strong)] hover:bg-[var(--fill-hover)]"
                    >
                      <div className="flex items-center justify-between">
                        <div
                          className="inline-flex h-8 w-8 items-center justify-center rounded-[9px]"
                          style={{
                            backgroundColor: `${tpl.accent}1E`,
                            color: tpl.accent,
                          }}
                        >
                          <Icon className="w-4 h-4" />
                        </div>
                        <Plus className="w-4 h-4 text-[var(--text-tertiary)] group-hover:text-[var(--text-primary)] transition-colors" />
                      </div>
                      <div className="mt-3 text-[13.5px] font-semibold text-[var(--text-primary)]">
                        {tpl.title}
                      </div>
                      <p className="mt-1 text-[12px] leading-snug text-[var(--text-secondary)]">
                        {tpl.subtitle}
                      </p>
                    </button>
                  );
                })}
              </div>
            </div>
          </div>
        )}
      </section>
    </div>
  );
};

export default NotesPage;
