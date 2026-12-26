import React, { useMemo, useState } from "react";
import {
  AlertCircle,
  Bookmark as BookmarkIcon,
  Copy,
  ExternalLink,
  Folder as FolderIcon,
  Globe,
  LayoutGrid,
  List,
  Mail,
  Plus,
  Search,
  StickyNote,
  Tag,
  Trash2,
  X,
} from "lucide-react";
import type { Bookmark } from "../lib/bindings";
import { cn } from "../lib/cn";
import { formatRelativeTime } from "../lib/format";
import { useAppStore } from "../stores/useAppStore";
import { openContextMenu } from "../components/ContextMenu";
import {
  extractHostname,
  getTagColor,
  makeAvatarGradient,
  safeOpenExternalUrl,
  validateSafeExternalUrl,
} from "./viewsUtils";

type BookmarkFilterTab = "all" | "links" | "emails";
type ViewLayout = "grid" | "list";

const DEFAULT_FOLDERS = ["Reading List", "Engineering", "Design", "Receipts & Docs"];

export const BookmarksPage: React.FC = () => {
  const bookmarks = useAppStore((s) => s.bookmarks);
  const addBookmarkUrl = useAppStore((s) => s.addBookmarkUrl);
  const saveBookmark = useAppStore((s) => s.saveBookmark);
  const deleteBookmark = useAppStore((s) => s.deleteBookmark);
  const openThread = useAppStore((s) => s.openThread);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const pushToast = useAppStore((s) => s.pushToast);

  const [urlInput, setUrlInput] = useState("");
  const [urlError, setUrlError] = useState<string | null>(null);
  const [addingUrl, setAddingUrl] = useState(false);

  const [searchQuery, setSearchQuery] = useState("");
  const [layout, setLayout] = useState<ViewLayout>("grid");
  const [filterTab, setFilterTab] = useState<BookmarkFilterTab>("all");
  const [selectedFolder, setSelectedFolder] = useState<string | null>(null);
  const [selectedTag, setSelectedTag] = useState<string | null>(null);

  const [editingNoteId, setEditingNoteId] = useState<string | null>(null);
  const [editingNoteText, setEditingNoteText] = useState("");
  const [addingTagForId, setAddingTagForId] = useState<string | null>(null);
  const [newTagText, setNewTagText] = useState("");

  const counts = useMemo(() => {
    const links = bookmarks.filter((b) => Boolean(b.url) && !b.emailRef).length;
    const emails = bookmarks.filter((b) => Boolean(b.emailRef)).length;
    return { all: bookmarks.length, links, emails };
  }, [bookmarks]);

  const folders = useMemo(() => {
    const set = new Set<string>(DEFAULT_FOLDERS);
    for (const b of bookmarks) {
      if (b.folder) set.add(b.folder);
    }
    return Array.from(set);
  }, [bookmarks]);

  const allTags = useMemo(() => {
    const set = new Set<string>();
    for (const b of bookmarks) {
      for (const t of b.tags) set.add(t.toLowerCase());
    }
    return Array.from(set).sort();
  }, [bookmarks]);

  const filteredBookmarks = useMemo(() => {
    const q = searchQuery.trim().toLowerCase();
    return bookmarks
      .filter((b) => {
        if (filterTab === "links" && b.emailRef) return false;
        if (filterTab === "emails" && !b.emailRef) return false;
        if (selectedFolder && b.folder !== selectedFolder) return false;
        if (selectedTag && !b.tags.some((t) => t.toLowerCase() === selectedTag)) return false;
        if (!q) return true;
        return (
          b.title.toLowerCase().includes(q) ||
          b.excerpt.toLowerCase().includes(q) ||
          b.note.toLowerCase().includes(q) ||
          (b.url?.toLowerCase().includes(q) ?? false) ||
          (b.folder?.toLowerCase().includes(q) ?? false) ||
          (b.emailRef?.senderName.toLowerCase().includes(q) ?? false) ||
          (b.emailRef?.senderEmail.toLowerCase().includes(q) ?? false) ||
          b.tags.some((t) => t.toLowerCase().includes(q))
        );
      })
      .sort((a, b) => b.updatedAt - a.updatedAt);
  }, [bookmarks, filterTab, selectedFolder, selectedTag, searchQuery]);

  const handleQuickAddUrl = async (e: React.FormEvent) => {
    e.preventDefault();
    const check = validateSafeExternalUrl(urlInput);
    if (!check.ok) {
      setUrlError(check.error);
      return;
    }
    setUrlError(null);
    setAddingUrl(true);
    try {
      await addBookmarkUrl(
        check.url,
        selectedFolder ?? "Reading List",
        selectedTag ? [selectedTag] : []
      );
      setUrlInput("");
      pushToast({
        label: `Saved ${check.hostname}`,
        kind: "move",
        undoToken: null,
        expiresAt: Date.now() + 2400,
      });
    } catch {
      const now = Date.now();
      const fallback: Bookmark = {
        id: `bm_${now}_${Math.random().toString(36).slice(2, 6)}`,
        title: check.prettyTitle,
        url: check.url,
        excerpt: `Saved link from ${check.hostname}`,
        faviconUrl: null,
        emailRef: null,
        note: "",
        tags: selectedTag ? [selectedTag] : [],
        folder: selectedFolder ?? "Reading List",
        createdAt: now,
        updatedAt: now,
      };
      await saveBookmark(fallback);
      setUrlInput("");
    } finally {
      setAddingUrl(false);
    }
  };

  const handleSaveInlineNote = async (bm: Bookmark) => {
    setEditingNoteId(null);
    if (editingNoteText === bm.note) return;
    await saveBookmark({
      ...bm,
      note: editingNoteText.trim(),
      updatedAt: Date.now(),
    });
  };

  const handleAddTag = async (bm: Bookmark) => {
    const clean = newTagText.trim().toLowerCase();
    setAddingTagForId(null);
    setNewTagText("");
    if (!clean || bm.tags.some((t) => t.toLowerCase() === clean)) return;
    await saveBookmark({
      ...bm,
      tags: [...bm.tags, clean],
      updatedAt: Date.now(),
    });
  };

  const handleRemoveTag = async (bm: Bookmark, tag: string) => {
    await saveBookmark({
      ...bm,
      tags: bm.tags.filter((t) => t !== tag),
      updatedAt: Date.now(),
    });
  };

  const handleChangeFolder = async (bm: Bookmark, folder: string) => {
    await saveBookmark({
      ...bm,
      folder: folder || null,
      updatedAt: Date.now(),
    });
  };

  const handleDelete = async (bm: Bookmark) => {
    await deleteBookmark(bm.id);
    pushToast({
      label: `Removed "${bm.title}"`,
      kind: "delete",
      undoToken: null,
      expiresAt: Date.now() + 2400,
    });
  };

  const handleOpenEmailRef = (bm: Bookmark) => {
    if (!bm.emailRef) return;
    setActiveView("mail");
    void openThread(bm.emailRef.messageId);
  };

  const renderCard = (bm: Bookmark) => {
    const isEmail = Boolean(bm.emailRef);
    const host = extractHostname(bm.url);
    const seed = isEmail ? bm.emailRef!.senderEmail : host || bm.title;
    const grad = makeAvatarGradient(seed);
    const monogram = isEmail
      ? (bm.emailRef!.senderName || bm.emailRef!.senderEmail).slice(0, 1).toUpperCase()
      : (host || bm.title).slice(0, 1).toUpperCase();

    const isEditingNote = editingNoteId === bm.id;

    return (
      <article
        key={bm.id}
        onContextMenu={(e) =>
          openContextMenu(e, [
            { kind: "header", id: "hdr-bm", label: bm.title || host || "Bookmark" },
            {
              id: "bm-open",
              label: isEmail ? "Open Linked Email" : "Open Link",
              icon: isEmail ? <Mail size={13.5} /> : <ExternalLink size={13.5} />,
              onSelect: () => {
                if (isEmail) handleOpenEmailRef(bm);
                else if (bm.url) safeOpenExternalUrl(bm.url);
              },
            },
            ...(bm.url
              ? [
                  {
                    id: "bm-copy",
                    label: "Copy URL",
                    icon: <Copy size={13.5} />,
                    onSelect: () => {
                      if (bm.url) {
                        void navigator.clipboard?.writeText(bm.url);
                      }
                      pushToast({
                        label: "Copied URL",
                        kind: "move",
                        undoToken: null,
                        expiresAt: Date.now() + 2000,
                      });
                    },
                  },
                ]
              : []),
            { kind: "separator", id: "sep-bm" },
            {
              id: "bm-delete",
              label: "Delete Bookmark",
              icon: <Trash2 size={13.5} />,
              danger: true,
              onSelect: () => void handleDelete(bm),
            },
          ])
        }
        className={cn(
          "rounded-[12px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] hover:border-[var(--border-strong)] transition-colors flex flex-col gap-2.5 p-3.5 poolb-row",
          layout === "list" && "md:flex-row md:items-start md:gap-4"
        )}
      >
        {/* Safe Monogram / Icon Tile (Zero unguarded external image fetches!) */}
        <div
          className={cn(
            "flex items-center justify-between gap-2.5",
            layout === "list" && "md:w-[210px] md:shrink-0 md:flex-col md:items-start"
          )}
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div
              style={{ background: grad.background }}
              className="w-9 h-9 rounded-[9px] shrink-0 flex items-center justify-center text-white font-bold text-[14px] shadow-xs"
            >
              {isEmail ? <Mail className="w-4 h-4" /> : monogram || <Globe className="w-4 h-4" />}
            </div>
            <div className="min-w-0">
              <div className="text-[11.5px] font-semibold text-[var(--text-primary)] truncate">
                {isEmail ? bm.emailRef!.senderName : host || "Web Link"}
              </div>
              <div className="text-[10.5px] text-[var(--text-tertiary)] truncate">
                {isEmail
                  ? `Saved email · ${formatRelativeTime(bm.emailRef!.date)}`
                  : formatRelativeTime(bm.createdAt)}
              </div>
            </div>
          </div>

          {/* Folder Pill Selector */}
          <div className="inline-flex items-center gap-1 px-2 h-6 rounded-full bg-[var(--fill-pill)] text-[10.5px] font-semibold text-[var(--text-secondary)] shrink-0">
            <FolderIcon className="w-3 h-3 shrink-0" />
            <select
              aria-label="Bookmark folder"
              value={bm.folder ?? ""}
              onChange={(e) => void handleChangeFolder(bm, e.target.value)}
              className="bg-transparent text-[10.5px] font-semibold text-[var(--text-secondary)] focus:outline-none cursor-pointer"
            >
              <option value="" className="bg-[var(--surface-popover)]">Unfiled</option>
              {folders.map((f) => (
                <option key={f} value={f} className="bg-[var(--surface-popover)]">
                  {f}
                </option>
              ))}
            </select>
          </div>
        </div>

        {/* Main Content: Title, Excerpt, Personal Note, Tags */}
        <div className="flex-1 min-w-0 flex flex-col gap-2 select-text">
          <div>
            <h2 className="text-[14px] font-semibold leading-snug text-[var(--text-primary)] line-clamp-2">
              {bm.title}
            </h2>
            {bm.excerpt && (
              <p className="mt-1 text-[12px] leading-relaxed text-[var(--text-secondary)] line-clamp-2">
                {bm.excerpt}
              </p>
            )}
          </div>

          {/* Inline Personal Note */}
          {isEditingNote ? (
            <div className="space-y-1.5">
              <textarea
                rows={2}
                autoFocus
                value={editingNoteText}
                onChange={(e) => setEditingNoteText(e.target.value)}
                onBlur={() => void handleSaveInlineNote(bm)}
                onKeyDown={(e) => {
                  if (e.key === "Enter" && !e.shiftKey) {
                    e.preventDefault();
                    void handleSaveInlineNote(bm);
                  } else if (e.key === "Escape") {
                    setEditingNoteId(null);
                  }
                }}
                placeholder="Write a personal note…"
                className="w-full p-2 rounded-[8px] bg-[var(--fill-pill)] text-[12px] text-[var(--text-primary)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)] resize-none"
              />
            </div>
          ) : (
            <button
              type="button"
              onClick={() => {
                setEditingNoteId(bm.id);
                setEditingNoteText(bm.note);
              }}
              className="w-full text-left px-2.5 py-1.5 rounded-[8px] bg-[var(--fill-pill)]/50 hover:bg-[var(--fill-pill)] text-[11.5px] flex items-start gap-1.5 transition-colors"
            >
              <StickyNote className="w-3.5 h-3.5 text-[var(--palette-yellow)] shrink-0 mt-0.5" />
              <span
                className={cn(
                  "line-clamp-2",
                  bm.note ? "text-[var(--text-primary)]" : "text-[var(--text-tertiary)] italic"
                )}
              >
                {bm.note || "Add a personal note…"}
              </span>
            </button>
          )}

          {/* Tag Chips + Inline Add Tag */}
          <div className="flex items-center gap-1 flex-wrap">
            {bm.tags.map((t) => {
              const hex = getTagColor(t);
              return (
                <span
                  key={t}
                  style={{ color: hex, backgroundColor: `${hex}1F` }}
                  className="px-2 py-0.5 rounded-full text-[10.5px] font-semibold inline-flex items-center gap-1"
                >
                  <span>#{t}</span>
                  <button
                    type="button"
                    onClick={() => void handleRemoveTag(bm, t)}
                    className="hover:opacity-70"
                  >
                    <X className="w-2.5 h-2.5" />
                  </button>
                </span>
              );
            })}

            {addingTagForId === bm.id ? (
              <form
                onSubmit={(e) => {
                  e.preventDefault();
                  void handleAddTag(bm);
                }}
                className="inline-flex items-center"
              >
                <input
                  type="text"
                  autoFocus
                  value={newTagText}
                  onChange={(e) => setNewTagText(e.target.value)}
                  onBlur={() => void handleAddTag(bm)}
                  placeholder="tag…"
                  className="w-20 h-5 px-2 rounded-full bg-[var(--fill-pill)] text-[10.5px] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
              </form>
            ) : (
              <button
                type="button"
                onClick={() => {
                  setAddingTagForId(bm.id);
                  setNewTagText("");
                }}
                className="px-2 py-0.5 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[10.5px] font-medium text-[var(--text-secondary)] inline-flex items-center gap-0.5"
              >
                <Plus className="w-2.5 h-2.5" />
                <span>tag</span>
              </button>
            )}
          </div>
        </div>

        {/* Footer Actions */}
        <div
          className={cn(
            "pt-2 border-t border-[var(--border-separator)] flex items-center justify-between gap-2",
            layout === "list" && "md:pt-0 md:border-t-0 md:flex-col md:items-end md:justify-between md:shrink-0"
          )}
        >
          {isEmail ? (
            <button
              type="button"
              onClick={() => handleOpenEmailRef(bm)}
              className="h-7 px-3 rounded-full bg-[var(--accent)] text-white text-[11.5px] font-semibold inline-flex items-center gap-1.5 hover:opacity-90 transition-opacity"
            >
              <Mail className="w-3.5 h-3.5" />
              <span>Open Email</span>
            </button>
          ) : (
            <button
              type="button"
              onClick={() => safeOpenExternalUrl(bm.url)}
              className="h-7 px-3 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[11.5px] font-semibold inline-flex items-center gap-1.5 text-[var(--text-primary)] transition-colors"
            >
              <ExternalLink className="w-3.5 h-3.5" />
              <span>Open in Browser</span>
            </button>
          )}

          <div className="flex items-center gap-1">
            {bm.url && (
              <button
                type="button"
                onClick={() => {
                  void navigator.clipboard?.writeText(bm.url!);
                  pushToast({
                    label: "Copied link URL",
                    kind: "move",
                    undoToken: null,
                    expiresAt: Date.now() + 2000,
                  });
                }}
                className="h-7 w-7 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--fill-selected)] text-[var(--text-secondary)] hover:text-[var(--text-primary)] inline-flex items-center justify-center"
                title="Copy URL"
              >
                <Copy className="w-3.5 h-3.5" />
              </button>
            )}
            <button
              type="button"
              onClick={() => void handleDelete(bm)}
              className="h-7 w-7 rounded-full bg-[var(--fill-pill)] hover:bg-[var(--destructive-fill)] text-[var(--text-secondary)] hover:text-white inline-flex items-center justify-center transition-colors"
              title="Delete Bookmark"
            >
              <Trash2 className="w-3.5 h-3.5" />
            </button>
          </div>
        </div>
      </article>
    );
  };

  return (
    <div className="flex flex-col h-full w-full p-2 pt-2 pr-1 pb-1 overflow-hidden bg-[var(--surface-frame)] text-[var(--text-primary)] select-none">
      <section className="flex-1 min-h-0 rounded-[8px] bg-[var(--surface-list)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        {/* Top Bar: Header + URL Quick-Add + Search + Grid/List */}
        <header className="px-5 py-3.5 border-b border-[var(--border-separator)] space-y-3 shrink-0">
          <div className="flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-center gap-2.5">
              <div className="w-8 h-8 rounded-[8px] bg-[var(--palette-blue)]/15 text-[var(--palette-blue)] flex items-center justify-center">
                <BookmarkIcon className="w-4 h-4" />
              </div>
              <div>
                <h1 className="text-[17px] font-bold font-display leading-tight">
                  Bookmarks &amp; Read Later
                </h1>
                <p className="text-[11.5px] text-[var(--text-secondary)]">
                  {counts.all} saved item{counts.all === 1 ? "" : "s"} · {counts.links} web links ·{" "}
                  {counts.emails} emails
                </p>
              </div>
            </div>

            {/* Search + Grid/List Switcher */}
            <div className="flex items-center gap-2">
              <div className="relative w-[240px]">
                <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
                <input
                  type="text"
                  value={searchQuery}
                  onChange={(e) => setSearchQuery(e.target.value)}
                  placeholder="Search bookmarks, notes, tags…"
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

              <div className="flex items-center rounded-[8px] bg-[var(--fill-pill)] p-0.5">
                <button
                  type="button"
                  onClick={() => setLayout("grid")}
                  className={cn(
                    "h-7 w-7 rounded-[6px] inline-flex items-center justify-center transition-colors",
                    layout === "grid"
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  )}
                  title="Grid view"
                >
                  <LayoutGrid className="w-3.5 h-3.5" />
                </button>
                <button
                  type="button"
                  onClick={() => setLayout("list")}
                  className={cn(
                    "h-7 w-7 rounded-[6px] inline-flex items-center justify-center transition-colors",
                    layout === "list"
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                      : "text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                  )}
                  title="List view"
                >
                  <List className="w-3.5 h-3.5" />
                </button>
              </div>
            </div>
          </div>

          {/* URL Quick-Add Bar */}
          <form onSubmit={handleQuickAddUrl} className="space-y-1.5">
            <div className="flex items-center gap-2">
              <div className="relative flex-1">
                <Globe className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
                <input
                  type="text"
                  value={urlInput}
                  onChange={(e) => {
                    setUrlInput(e.target.value);
                    if (urlError) setUrlError(null);
                  }}
                  placeholder="Paste any https:// URL to save for later…"
                  className="w-full h-9 pl-9 pr-3 rounded-[10px] bg-[var(--fill-pill)] border border-[var(--border-separator)] text-[13px] text-[var(--text-primary)] placeholder:text-[var(--text-tertiary)] focus:outline-none focus:border-[var(--accent)]"
                />
              </div>
              <button
                type="submit"
                disabled={addingUrl || !urlInput.trim()}
                className="h-9 px-4 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold inline-flex items-center gap-1.5 hover:opacity-90 disabled:opacity-40 transition-opacity shrink-0"
              >
                <Plus className="w-3.5 h-3.5 stroke-[2.5]" />
                <span>{addingUrl ? "Saving…" : "Add"}</span>
              </button>
            </div>
            {urlError && (
              <div className="flex items-center gap-1.5 text-[11.5px] text-[var(--text-error)] px-1">
                <AlertCircle className="w-3.5 h-3.5 shrink-0" />
                <span>{urlError}</span>
              </div>
            )}
          </form>

          {/* Filter Tabs + Folder & Tag Chips */}
          <div className="flex items-center justify-between gap-3 flex-wrap">
            <div className="flex items-center gap-1.5">
              {(
                [
                  { id: "all", label: "All", count: counts.all },
                  { id: "links", label: "Web Links", count: counts.links },
                  { id: "emails", label: "Saved Emails", count: counts.emails },
                ] as const
              ).map((tab) => {
                const active = filterTab === tab.id;
                return (
                  <button
                    key={tab.id}
                    type="button"
                    onClick={() => setFilterTab(tab.id)}
                    className={cn(
                      "h-7 px-3 rounded-full text-[12px] font-semibold inline-flex items-center gap-1.5 transition-colors",
                      active
                        ? "inbox-tab-primary-active"
                        : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    <span>{tab.label}</span>
                    <span className={cn("text-[10.5px]", active ? "opacity-90" : "opacity-60")}>
                      {tab.count}
                    </span>
                  </button>
                );
              })}
            </div>

            {/* Folders & Tags Filter Strip */}
            <div className="flex items-center gap-1.5 overflow-x-auto">
              <button
                type="button"
                onClick={() => setSelectedFolder(null)}
                className={cn(
                  "h-6 px-2.5 rounded-full text-[11px] font-semibold inline-flex items-center gap-1 shrink-0 transition-colors",
                  selectedFolder === null
                    ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                    : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                )}
              >
                <FolderIcon className="w-3 h-3" />
                <span>All Folders</span>
              </button>
              {folders.map((f) => {
                const active = selectedFolder === f;
                return (
                  <button
                    key={f}
                    type="button"
                    onClick={() => setSelectedFolder(active ? null : f)}
                    className={cn(
                      "h-6 px-2.5 rounded-full text-[11px] font-semibold shrink-0 transition-colors",
                      active
                        ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                        : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                    )}
                  >
                    {f}
                  </button>
                );
              })}

              {allTags.length > 0 && (
                <>
                  <span className="w-[1px] h-4 bg-[var(--border-separator)] mx-0.5 shrink-0" />
                  {allTags.map((tag) => {
                    const active = selectedTag === tag;
                    const hex = getTagColor(tag);
                    return (
                      <button
                        key={tag}
                        type="button"
                        onClick={() => setSelectedTag(active ? null : tag)}
                        className={cn(
                          "h-6 px-2.5 rounded-full text-[11px] font-semibold inline-flex items-center gap-1 shrink-0 transition-colors",
                          active
                            ? "bg-[var(--fill-selected)] text-[var(--text-primary)]"
                            : "bg-[var(--fill-pill)] text-[var(--text-secondary)] hover:text-[var(--text-primary)]"
                        )}
                      >
                        <Tag className="w-2.5 h-2.5" style={{ color: hex }} />
                        <span>{tag}</span>
                      </button>
                    );
                  })}
                </>
              )}
            </div>
          </div>
        </header>

        {/* Gallery / List Content */}
        <div className="flex-1 min-h-0 overflow-y-auto p-5">
          {filteredBookmarks.length === 0 ? (
            <div className="h-full flex flex-col items-center justify-center text-center gap-2 py-12">
              <BookmarkIcon className="w-10 h-10 text-[var(--text-tertiary)] opacity-50" />
              <p className="text-[15px] font-semibold">No bookmarks found</p>
              <p className="text-[12.5px] text-[var(--text-secondary)] max-w-[280px]">
                Paste a web URL above or bookmark an important email to build your reading queue.
              </p>
            </div>
          ) : layout === "grid" ? (
            <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3.5">
              {filteredBookmarks.map(renderCard)}
            </div>
          ) : (
            <div className="max-w-[980px] mx-auto flex flex-col gap-2.5">
              {filteredBookmarks.map(renderCard)}
            </div>
          )}
        </div>
      </section>
    </div>
  );
};

export default BookmarksPage;
