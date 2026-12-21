import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  Bold,
  Check,
  CheckSquare,
  Code,
  Columns2,
  Eye,
  FileText,
  Heading2,
  Italic,
  List,
  Mail,
  PenLine,
  Pin,
  PinOff,
  Plus,
  Quote,
  Search,
  Send,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import type { Note } from "../lib/bindings";
import { cn } from "../lib/cn";
import { formatRelativeTime } from "../lib/format";
import { useAppStore } from "../stores/useAppStore";
import {
  extractNotePreview,
  getTagColor,
  NOTE_TAG_COLORS,
  renderSafeMarkdown,
} from "./viewsUtils";

type EditorMode = "write" | "split" | "preview";

export const NotesPage: React.FC = () => {
  const notes = useAppStore((s) => s.notes);
  const saveNote = useAppStore((s) => s.saveNote);
  const deleteNote = useAppStore((s) => s.deleteNote);
  const openCompose = useAppStore((s) => s.openCompose);
  const openThread = useAppStore((s) => s.openThread);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const pushToast = useAppStore((s) => s.pushToast);

  const [searchQuery, setSearchQuery] = useState("");
  const [activeTagFilter, setActiveTagFilter] = useState<string | null>(null);
  const [selectedNoteId, setSelectedNoteId] = useState<string | null>(() => notes[0]?.id ?? null);
  const [editorMode, setEditorMode] = useState<EditorMode>("split");
  const [tagPopoverOpen, setTagPopoverOpen] = useState(false);
  const [customTagInput, setCustomTagInput] = useState("");

  // Local draft buffer for instant typing + debounced auto-save
  const [draftTitle, setDraftTitle] = useState("");
  const [draftText, setDraftText] = useState("");
  const [saveState, setSaveState] = useState<"saved" | "saving">("saved");

  const saveTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const textareaRef = useRef<HTMLTextAreaElement | null>(null);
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

  // Cleanup debounce timer on unmount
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
      }, 360);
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
  }, [notes, searchQuery, activeTagFilter]);

  const pinnedNotes = useMemo(
    () => filteredNotes.filter((n) => n.isPinned),
    [filteredNotes]
  );
  const unpinnedNotes = useMemo(
    () => filteredNotes.filter((n) => !n.isPinned),
    [filteredNotes]
  );

  const handleCreateNote = async () => {
    const now = Date.now();
    const fresh: Note = {
      id: `note_${now}_${Math.random().toString(36).slice(2, 6)}`,
      title: "Untitled Note",
      text: "",
      preview: "",
      isPinned: false,
      linkedMessageId: null,
      tags: activeTagFilter ? [activeTagFilter] : [],
      createdAt: now,
      updatedAt: now,
    };
    await saveNote(fresh);
    setSelectedNoteId(fresh.id);
    setDraftTitle(fresh.title);
    setDraftText("");
    setEditorMode((m) => (m === "preview" ? "write" : m));
  };

  const handleDeleteNote = async (note: Note) => {
    await deleteNote(note.id);
    if (selectedNoteId === note.id) {
      const remaining = notes.filter((n) => n.id !== note.id);
      setSelectedNoteId(remaining[0]?.id ?? null);
    }
    pushToast({
      label: `Deleted "${note.title}"`,
      kind: "delete",
      undoToken: null,
      expiresAt: Date.now() + 2400,
    });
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

  const renderNoteRow = (note: Note) => {
    const active = selectedNoteId === note.id;
    const primaryTagColor = note.tags[0] ? getTagColor(note.tags[0]) : null;

    return (
      <button
        key={note.id}
        type="button"
        onClick={() => setSelectedNoteId(note.id)}
        className={cn(
          "w-full p-2.5 rounded-[10px] text-left transition-colors flex flex-col gap-1 poolb-row",
          active
            ? "bg-[var(--fill-selected)]"
            : "hover:bg-[var(--fill-hover)]"
        )}
      >
        <div className="flex items-center gap-1.5 min-w-0">
          {primaryTagColor && (
            <span
              style={{ backgroundColor: primaryTagColor }}
              className="w-2 h-2 rounded-full shrink-0"
            />
          )}
          <span className="flex-1 text-[13px] font-semibold truncate text-[var(--text-primary)]">
            {note.title || "Untitled Note"}
          </span>
          {note.isPinned && (
            <Pin className="w-3 h-3 text-[var(--palette-orange)] shrink-0" />
          )}
        </div>

        <p className="text-[11.5px] text-[var(--text-secondary)] line-clamp-2 leading-snug">
          {note.preview || "Empty note…"}
        </p>

        <div className="flex items-center justify-between gap-2 mt-0.5">
          <div className="flex items-center gap-1 min-w-0 overflow-hidden">
            {note.tags.slice(0, 2).map((t) => (
              <span
                key={t}
                style={{
                  color: getTagColor(t),
                  backgroundColor: `${getTagColor(t)}1F`,
                }}
                className="px-1.5 py-0.5 rounded-[5px] text-[10px] font-semibold truncate"
              >
                {t}
              </span>
            ))}
            {note.linkedMessageId && (
              <Mail className="w-3 h-3 text-[var(--text-tertiary)] shrink-0" />
            )}
          </div>
          <span className="text-[10.5px] text-[var(--text-tertiary)] shrink-0 tabular-nums">
            {formatRelativeTime(note.updatedAt)}
          </span>
        </div>
      </button>
    );
  };

  return (
    <div className="flex h-full w-full gap-2 p-2 pt-2 pr-1 pb-1 overflow-hidden bg-[var(--surface-frame)] text-[var(--text-primary)] select-none">
      {/* =================================================================== */}
      {/* LEFT PANE: Note List (280px)                                        */}
      {/* =================================================================== */}
      <aside className="w-[280px] shrink-0 h-full rounded-[8px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        <div className="p-3 pb-2 space-y-2.5 border-b border-[var(--border-separator)]">
          <div className="flex items-center justify-between gap-2">
            <div>
              <h1 className="text-[15px] font-bold font-display leading-tight">Notes</h1>
              <p className="text-[11px] text-[var(--text-secondary)]">
                {notes.length} note{notes.length === 1 ? "" : "s"}
              </p>
            </div>
            <button
              type="button"
              onClick={() => void handleCreateNote()}
              className="h-8 px-3 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12px] font-semibold inline-flex items-center gap-1 hover:opacity-90 transition-opacity"
            >
              <Plus className="w-3.5 h-3.5 stroke-[2.5]" />
              <span>New Note</span>
            </button>
          </div>

          {/* Search Input */}
          <div className="relative">
            <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search notes & tags…"
              className="w-full h-8 pl-8 pr-7 rounded-full bg-[var(--fill-pill)] text-[12.5px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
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
                All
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

        {/* Pinned + All Notes List */}
        <div className="flex-1 min-h-0 overflow-y-auto p-2 space-y-3">
          {filteredNotes.length === 0 ? (
            <div className="py-14 px-4 text-center space-y-2">
              <FileText className="w-8 h-8 mx-auto text-[var(--text-tertiary)] opacity-50" />
              <p className="text-[13px] font-semibold">No notes match</p>
              <p className="text-[11.5px] text-[var(--text-secondary)]">
                Create a scratchpad note or clear your search filter.
              </p>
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
                    All Notes
                  </div>
                  {unpinnedNotes.map(renderNoteRow)}
                </div>
              )}
            </>
          )}
        </div>
      </aside>

      {/* =================================================================== */}
      {/* RIGHT PANE: Fast Markdown Editor + Safe Preview                     */}
      {/* =================================================================== */}
      <section className="flex-1 min-w-0 h-full rounded-[8px] bg-[var(--surface-reader)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        {selectedNote ? (
          <>
            {/* Top Editor Toolbar */}
            <header className="px-4 py-2.5 border-b border-[var(--border-separator)] flex items-center justify-between gap-2 flex-wrap shrink-0">
              <div className="flex items-center gap-2">
                {/* Auto-save indicator */}
                <span className="inline-flex items-center gap-1 text-[11.5px] font-medium text-[var(--text-secondary)]">
                  {saveState === "saving" ? (
                    <span>Saving…</span>
                  ) : (
                    <>
                      <Check className="w-3.5 h-3.5 text-[var(--palette-green)]" />
                      <span>Saved</span>
                    </>
                  )}
                </span>

                {/* Linked Email Badge */}
                {selectedNote.linkedMessageId && (
                  <button
                    type="button"
                    onClick={() => handleJumpToLinkedEmail(selectedNote.linkedMessageId!)}
                    className="h-6 px-2.5 rounded-full bg-[var(--accent)]/15 text-[var(--accent)] text-[11px] font-semibold inline-flex items-center gap-1 hover:bg-[var(--accent)]/25 transition-colors"
                  >
                    <Mail className="w-3 h-3" />
                    <span>Linked Email</span>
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
                        "h-6 px-2 rounded-[6px] inline-flex items-center gap-1 transition-colors",
                        editorMode === m.id
                          ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                          : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                      )}
                    >
                      {m.icon}
                      <span>{m.label}</span>
                    </button>
                  ))}
                </div>

                {/* Pin Toggle */}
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
                      className="absolute right-0 mt-1.5 w-[230px] rounded-[12px] bg-[var(--surface-popover)] border border-[var(--border-separator)] p-2.5 z-30 space-y-2 animate-modal-in"
                    >
                      <div className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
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
                        className="flex items-center gap-1 pt-1"
                      >
                        <input
                          type="text"
                          value={customTagInput}
                          onChange={(e) => setCustomTagInput(e.target.value)}
                          placeholder="Add custom tag…"
                          className="flex-1 h-7 px-2 rounded-[7px] bg-[var(--fill-pill)] text-[11.5px] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                        />
                        <button
                          type="submit"
                          className="h-7 px-2 rounded-[7px] bg-[var(--accent)] text-white text-[11px] font-semibold"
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
                  className="h-7 px-3 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[11.5px] font-semibold inline-flex items-center gap-1.5 text-[var(--text-primary)] transition-colors"
                >
                  <Send className="w-3 h-3" />
                  <span>Send as Email</span>
                </button>

                {/* Delete Note */}
                <button
                  type="button"
                  onClick={() => void handleDeleteNote(selectedNote)}
                  className="h-7 w-7 rounded-[7px] bg-[var(--fill-pill)] hover:bg-[var(--destructive-fill)] text-[var(--text-secondary)] hover:text-white inline-flex items-center justify-center transition-colors"
                  title="Delete Note"
                >
                  <Trash2 className="w-3.5 h-3.5" />
                </button>
              </div>
            </header>

            {/* Title + Active Tags + Quick Markdown Formatting Bar */}
            <div className="px-6 pt-4 pb-2 space-y-2 shrink-0">
              <input
                type="text"
                value={draftTitle}
                onChange={(e) => {
                  const next = e.target.value;
                  setDraftTitle(next);
                  scheduleAutoSave(selectedNote, next, draftText);
                }}
                placeholder="Note title…"
                className="w-full bg-transparent text-[22px] font-bold font-display text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none select-text"
              />

              <div className="flex items-center justify-between gap-2 flex-wrap">
                <div className="flex items-center gap-1.5 flex-wrap">
                  {selectedNote.tags.map((tag) => (
                    <span
                      key={tag}
                      style={{
                        color: getTagColor(tag),
                        backgroundColor: `${getTagColor(tag)}20`,
                      }}
                      className="px-2 py-0.5 rounded-full text-[11px] font-semibold inline-flex items-center gap-1"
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
                  <span className="text-[11px] text-[var(--text-tertiary)]">
                    Updated {formatRelativeTime(selectedNote.updatedAt)}
                  </span>
                </div>

                {editorMode !== "preview" && (
                  <div className="flex items-center gap-0.5 rounded-full bg-[var(--fill-pill)] px-1.5 py-0.5">
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("## ", "", "Heading")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Heading"
                    >
                      <Heading2 className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("**", "**", "bold")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Bold"
                    >
                      <Bold className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("*", "*", "italic")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Italic"
                    >
                      <Italic className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("`", "`", "code")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Inline code"
                    >
                      <Code className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("- ", "", "List item")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Bulleted list"
                    >
                      <List className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("- [ ] ", "", "Task")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Checklist item"
                    >
                      <CheckSquare className="w-3.5 h-3.5" />
                    </button>
                    <button
                      type="button"
                      onClick={() => insertMarkdownSnippet("> ", "", "Quote")}
                      className="h-6 w-6 rounded-full inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                      title="Blockquote"
                    >
                      <Quote className="w-3.5 h-3.5" />
                    </button>
                  </div>
                )}
              </div>
            </div>

            {/* Body: Write / Split / Safe Preview */}
            <div className="flex-1 min-h-0 flex overflow-hidden border-t border-[var(--border-separator)]">
              {editorMode !== "preview" && (
                <div
                  className={cn(
                    "flex-1 min-w-0 h-full flex flex-col",
                    editorMode === "split" && "border-r border-[var(--border-separator)]"
                  )}
                >
                  <textarea
                    ref={textareaRef}
                    value={draftText}
                    onChange={(e) => {
                      const next = e.target.value;
                      setDraftText(next);
                      scheduleAutoSave(selectedNote, draftTitle, next);
                    }}
                    placeholder="Write in Markdown… supports # headings, **bold**, `code`, - [ ] checklists, > quotes, and links."
                    className="flex-1 w-full h-full px-6 py-4 bg-transparent text-[13.5px] leading-[1.65] font-mono text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none resize-none select-text"
                  />
                </div>
              )}

              {editorMode !== "write" && (
                <div className="flex-1 min-w-0 h-full overflow-y-auto px-6 py-4 select-text">
                  {draftText.trim() ? (
                    renderSafeMarkdown(draftText, handleToggleCheckboxLine)
                  ) : (
                    <p className="text-[13px] text-[var(--text-tertiary)] italic">
                      Nothing to preview yet. Start typing Markdown on the left.
                    </p>
                  )}
                </div>
              )}
            </div>
          </>
        ) : (
          <div className="flex-1 flex flex-col items-center justify-center p-6 text-center gap-3">
            <FileText className="w-10 h-10 text-[var(--text-tertiary)] opacity-50" />
            <p className="text-[15px] font-semibold">No Note Selected</p>
            <p className="text-[12.5px] text-[var(--text-secondary)] max-w-[260px]">
              Capture fast Markdown meeting notes, checklists, or linked email scratchpads.
            </p>
            <button
              type="button"
              onClick={() => void handleCreateNote()}
              className="mt-1 h-8 px-4 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold"
            >
              + New Note
            </button>
          </div>
        )}
      </section>
    </div>
  );
};

export default NotesPage;
