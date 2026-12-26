import React, { useEffect, useMemo, useRef, useState } from "react";
import {
  ArrowUpDown,
  Building2,
  Cake,
  Clock,
  Copy,
  Crown,
  Download,
  ExternalLink,
  Gift,
  Globe,
  Mail,
  MapPin,
  MoreHorizontal,
  PanelLeft,
  Pencil,
  Phone,
  Plus,
  Search,
  Sparkles,
  Star,
  Trash2,
  Upload,
  User,
  Users,
  X,
} from "lucide-react";
import type { Contact, ContactAddress, ContactGroup, LabeledValue } from "../lib/bindings";
import { cn } from "../lib/cn";
import { formatRelativeTime, getInitials } from "../lib/format";
import { transport } from "../lib/transport";
import { useAppStore } from "../stores/useAppStore";
import { openContextMenu } from "../components/ContextMenu";
import {
  exportContactsToVcard,
  getUpcomingBirthdays,
  makeAvatarGradient,
  parseVcardText,
} from "./viewsUtils";

type SortMode = "name" | "recent" | "frequent";

interface ContactFormState {
  id: string | null;
  displayName: string;
  givenName: string;
  familyName: string;
  nickname: string;
  company: string;
  jobTitle: string;
  emails: LabeledValue[];
  phones: LabeledValue[];
  urls: LabeledValue[];
  addresses: ContactAddress[];
  birthday: string;
  notes: string;
  isVip: boolean;
  isStarred: boolean;
}

function contactToForm(c: Contact): ContactFormState {
  return {
    id: c.id,
    displayName: c.displayName,
    givenName: c.givenName ?? "",
    familyName: c.familyName ?? "",
    nickname: c.nickname ?? "",
    company: c.company ?? "",
    jobTitle: c.jobTitle ?? "",
    emails: c.emails.length > 0 ? c.emails.map((e) => ({ ...e })) : [{ label: "work", value: c.primaryEmail ?? "" }],
    phones: c.phones.map((p) => ({ ...p })),
    urls: c.urls.map((u) => ({ ...u })),
    addresses: c.addresses.map((a) => ({ ...a })),
    birthday: c.birthday ?? "",
    notes: c.notes,
    isVip: c.isVip,
    isStarred: c.isStarred,
  };
}

function emptyContactForm(): ContactFormState {
  return {
    id: null,
    displayName: "",
    givenName: "",
    familyName: "",
    nickname: "",
    company: "",
    jobTitle: "",
    emails: [{ label: "work", value: "" }],
    phones: [],
    urls: [],
    addresses: [],
    birthday: "",
    notes: "",
    isVip: false,
    isStarred: false,
  };
}

function formatSourceBadge(source: Contact["source"]): { label: string; color: string } {
  if (source === "poolb") return { label: "Saved in Poolb", color: "var(--palette-blue)" };
  if (source === "imported") return { label: "Imported vCard", color: "var(--palette-teal)" };
  return { label: "From your mail", color: "var(--palette-purple)" };
}

export const ContactsPage: React.FC = () => {
  const contacts = useAppStore((s) => s.contacts);
  const threads = useAppStore((s) => s.threads);
  const saveContact = useAppStore((s) => s.saveContact);
  const deleteContact = useAppStore((s) => s.deleteContact);
  const refreshContacts = useAppStore((s) => s.refreshContacts);
  const openCompose = useAppStore((s) => s.openCompose);
  const openThread = useAppStore((s) => s.openThread);
  const setActiveView = useAppStore((s) => s.setActiveView);
  const setFilters = useAppStore((s) => s.setFilters);
  const pushToast = useAppStore((s) => s.pushToast);

  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [activeGroup, setActiveGroup] = useState<ContactGroup>("all");
  const [sortMode, setSortMode] = useState<SortMode>("name");
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedContactId, setSelectedContactId] = useState<string | null>(
    () => contacts[0]?.id ?? null
  );
  const [detailWidth, setDetailWidth] = useState(380);
  const [resizingDetail, setResizingDetail] = useState(false);
  const [editingForm, setEditingForm] = useState<ContactFormState | null>(null);
  const [moreMenuOpen, setMoreMenuOpen] = useState(false);

  const vcardInputRef = useRef<HTMLInputElement | null>(null);
  const moreMenuRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!selectedContactId && contacts.length > 0 && !editingForm) {
      setSelectedContactId(contacts[0].id);
    }
  }, [contacts, selectedContactId, editingForm]);

  useEffect(() => {
    if (!moreMenuOpen) return;
    const onDown = (e: MouseEvent) => {
      if (moreMenuRef.current && !moreMenuRef.current.contains(e.target as Node)) {
        setMoreMenuOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [moreMenuOpen]);

  useEffect(() => {
    if (!resizingDetail) return;
    const onMove = (e: MouseEvent) => {
      const next = Math.min(560, Math.max(320, window.innerWidth - e.clientX - 8));
      setDetailWidth(next);
    };
    const onUp = () => setResizingDetail(false);
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
    return () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
  }, [resizingDetail]);

  const visibleContacts = useMemo(() => contacts.filter((c) => !c.isHidden), [contacts]);

  // 14-day Upcoming Birthdays
  const upcomingBirthdays = useMemo(
    () => getUpcomingBirthdays(visibleContacts, 14),
    [visibleContacts]
  );

  // Live smart group counts
  const groupCounts = useMemo(() => {
    const recentCutoff = Date.now() - 14 * 86_400_000;
    return {
      all: visibleContacts.length,
      starred: visibleContacts.filter((c) => c.isStarred || c.isVip).length,
      frequent: visibleContacts.filter((c) => c.frequency >= 5).length,
      recent: visibleContacts.filter(
        (c) => (c.lastContactedAt ?? 0) >= recentCutoff
      ).length,
      saved: visibleContacts.filter((c) => c.source === "poolb" || c.source === "imported").length,
      from_mail: visibleContacts.filter((c) => c.source === "mail_mined").length,
      upcoming_birthdays: upcomingBirthdays.length,
    };
  }, [visibleContacts, upcomingBirthdays.length]);

  const filteredContacts = useMemo(() => {
    const recentCutoff = Date.now() - 14 * 86_400_000;
    const bdayIds = new Set(upcomingBirthdays.map((b) => b.contact.id));

    let list = visibleContacts.filter((c) => {
      switch (activeGroup) {
        case "starred":
          return c.isStarred || c.isVip;
        case "frequent":
          return c.frequency >= 5;
        case "recent":
          return (c.lastContactedAt ?? 0) >= recentCutoff;
        case "saved":
          return c.source === "poolb" || c.source === "imported";
        case "from_mail":
          return c.source === "mail_mined";
        case "upcoming_birthdays":
          return bdayIds.has(c.id);
        default:
          return true;
      }
    });

    const q = searchQuery.trim().toLowerCase();
    if (q) {
      list = list.filter(
        (c) =>
          c.displayName.toLowerCase().includes(q) ||
          (c.company?.toLowerCase().includes(q) ?? false) ||
          (c.jobTitle?.toLowerCase().includes(q) ?? false) ||
          (c.primaryEmail?.toLowerCase().includes(q) ?? false) ||
          c.emails.some((e) => e.value.toLowerCase().includes(q)) ||
          c.phones.some((p) => p.value.toLowerCase().includes(q))
      );
    }

    return list.slice().sort((a, b) => {
      if (sortMode === "recent") {
        return (b.lastContactedAt ?? b.updatedAt) - (a.lastContactedAt ?? a.updatedAt);
      }
      if (sortMode === "frequent") {
        return b.frequency - a.frequency || a.displayName.localeCompare(b.displayName);
      }
      return a.displayName.localeCompare(b.displayName);
    });
  }, [visibleContacts, activeGroup, upcomingBirthdays, searchQuery, sortMode]);

  // Alphabetical sticky sections when sorted by Name
  const sections = useMemo(() => {
    if (sortMode !== "name") {
      return [{ letter: sortMode === "recent" ? "Most Recent" : "Most Frequent", items: filteredContacts }];
    }
    const map = new Map<string, Contact[]>();
    for (const c of filteredContacts) {
      const first = (c.displayName || c.primaryEmail || "#").trim().charAt(0).toUpperCase();
      const letter = /^[A-Z]$/.test(first) ? first : "#";
      const arr = map.get(letter) ?? [];
      arr.push(c);
      map.set(letter, arr);
    }
    return Array.from(map.entries())
      .sort(([a], [b]) => (a === "#" ? 1 : b === "#" ? -1 : a.localeCompare(b)))
      .map(([letter, items]) => ({ letter, items }));
  }, [filteredContacts, sortMode]);

  const selectedContact = useMemo(
    () => contacts.find((c) => c.id === selectedContactId) ?? null,
    [contacts, selectedContactId]
  );

  // Matching email threads for selected contact
  const contactThreads = useMemo(() => {
    if (!selectedContact) return [];
    const emailSet = new Set(
      [selectedContact.primaryEmail, ...selectedContact.emails.map((e) => e.value)]
        .filter((v): v is string => Boolean(v))
        .map((v) => v.toLowerCase())
    );
    if (emailSet.size === 0) return [];
    return threads
      .filter(
        (t) =>
          emailSet.has(t.lastSender.email.toLowerCase()) ||
          t.participants.some((p) => emailSet.has(p.email.toLowerCase()))
      )
      .sort((a, b) => b.lastMessageAt - a.lastMessageAt)
      .slice(0, 6);
  }, [selectedContact, threads]);

  const smartGroups: Array<{
    id: ContactGroup;
    label: string;
    icon: React.ReactNode;
    count: number;
  }> = [
    { id: "all", label: "All Contacts", icon: <Users className="w-4 h-4" />, count: groupCounts.all },
    { id: "starred", label: "VIP / Starred", icon: <Star className="w-4 h-4 text-[var(--palette-yellow)]" />, count: groupCounts.starred },
    { id: "frequent", label: "Frequent", icon: <Sparkles className="w-4 h-4 text-[var(--palette-purple)]" />, count: groupCounts.frequent },
    { id: "recent", label: "Recent", icon: <Clock className="w-4 h-4 text-[var(--palette-cyan)]" />, count: groupCounts.recent },
    { id: "saved", label: "Saved in Poolb", icon: <User className="w-4 h-4 text-[var(--palette-blue)]" />, count: groupCounts.saved },
    { id: "from_mail", label: "From Mail", icon: <Mail className="w-4 h-4 text-[var(--palette-green)]" />, count: groupCounts.from_mail },
  ];

  const activeGroupLabel =
    smartGroups.find((g) => g.id === activeGroup)?.label ?? "Contacts";

  const handleToggleStar = async (c: Contact) => {
    await saveContact({ ...c, isStarred: !c.isStarred, updatedAt: Date.now() });
  };

  const handleToggleVip = async (c: Contact) => {
    const nextVip = !c.isVip;
    await saveContact({
      ...c,
      isVip: nextVip,
      isStarred: nextVip ? true : c.isStarred,
      updatedAt: Date.now(),
    });
  };

  const handleExportVcard = async (subset?: Contact[]) => {
    const list = subset ?? filteredContacts;
    const text =
      !subset && activeGroup === "all" && !searchQuery
        ? await transport.exportContactsVcard().catch(() => exportContactsToVcard(list))
        : exportContactsToVcard(list);

    const blob = new Blob([text], { type: "text/vcard;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download =
      subset && subset.length === 1
        ? `${subset[0].displayName.replace(/[^a-z0-9_-]+/gi, "_") || "contact"}.vcf`
        : "poolb-contacts.vcf";
    a.click();
    URL.revokeObjectURL(url);
    pushToast({
      label: `Exported ${list.length} contact${list.length === 1 ? "" : "s"} (.vcf)`,
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2400,
    });
  };

  const handleImportVcardFile = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = "";
    if (!file) return;
    const text = await file.text();
    let importedCount = 0;
    try {
      const imported = await transport.importContactsVcard(text);
      importedCount = imported.length;
      await refreshContacts();
    } catch {
      const parsed = parseVcardText(text);
      for (const c of parsed) {
        await saveContact(c);
      }
      importedCount = parsed.length;
    }
    pushToast({
      label:
        importedCount > 0
          ? `Imported ${importedCount} contact${importedCount === 1 ? "" : "s"} from vCard`
          : "No valid vCard entries found",
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2600,
    });
  };

  const handleSaveForm = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!editingForm) return;
    const existing = editingForm.id
      ? contacts.find((c) => c.id === editingForm.id) ?? null
      : null;
    const cleanEmails = editingForm.emails.filter((em) => em.value.trim().length > 0);
    const cleanPhones = editingForm.phones.filter((ph) => ph.value.trim().length > 0);
    const cleanUrls = editingForm.urls.filter((u) => u.value.trim().length > 0);
    const cleanAddresses = editingForm.addresses.filter(
      (a) => a.street.trim() || a.city.trim() || a.country.trim()
    );

    const displayName =
      editingForm.displayName.trim() ||
      [editingForm.givenName.trim(), editingForm.familyName.trim()].filter(Boolean).join(" ") ||
      cleanEmails[0]?.value ||
      "Unnamed Contact";

    const now = Date.now();
    const record: Contact = {
      id: existing?.id ?? `contact_${now}_${Math.random().toString(36).slice(2, 6)}`,
      source: existing?.source === "imported" ? "imported" : "poolb",
      displayName,
      givenName: editingForm.givenName.trim() || null,
      familyName: editingForm.familyName.trim() || null,
      nickname: editingForm.nickname.trim() || null,
      company: editingForm.company.trim() || null,
      jobTitle: editingForm.jobTitle.trim() || null,
      primaryEmail: cleanEmails[0]?.value.trim() || null,
      emails: cleanEmails,
      phones: cleanPhones,
      addresses: cleanAddresses,
      urls: cleanUrls,
      birthday: editingForm.birthday.trim() || null,
      notes: editingForm.notes,
      avatarBlobHash: existing?.avatarBlobHash ?? null,
      isVip: editingForm.isVip,
      isStarred: editingForm.isStarred || editingForm.isVip,
      isHidden: false,
      frequency: existing?.frequency ?? 0,
      lastContactedAt: existing?.lastContactedAt ?? null,
      createdAt: existing?.createdAt ?? now,
      updatedAt: now,
    };

    await saveContact(record);
    setSelectedContactId(record.id);
    setEditingForm(null);
    pushToast({
      label: existing ? `Updated ${displayName}` : `Saved ${displayName}`,
      kind: "move",
      undoToken: null,
      expiresAt: Date.now() + 2400,
    });
  };

  const handleDeleteContact = async (c: Contact) => {
    await deleteContact(c.id);
    if (selectedContactId === c.id) {
      const remaining = contacts.filter((x) => x.id !== c.id);
      setSelectedContactId(remaining[0]?.id ?? null);
    }
    setMoreMenuOpen(false);
    pushToast({
      label: `Deleted ${c.displayName}`,
      kind: "delete",
      undoToken: null,
      expiresAt: Date.now() + 2500,
    });
  };

  const handleEmailContact = (c: Contact, emailOverride?: string) => {
    const email = emailOverride ?? c.primaryEmail ?? c.emails[0]?.value;
    if (!email) return;
    openCompose({
      to: [{ name: c.displayName || null, email }],
    });
  };

  const handleJumpToThread = (threadId: string) => {
    setActiveView("mail");
    void openThread(threadId);
  };

  const handleSearchSenderInMail = (email: string) => {
    setActiveView("mail");
    setFilters({ searchQuery: `from:${email}` });
  };

  return (
    <div className="flex h-full w-full gap-2 p-2 pt-2 pr-1 pb-1 overflow-hidden bg-[var(--surface-frame)] text-[var(--text-primary)] select-none">
      {/* Hidden vCard file input */}
      <input
        ref={vcardInputRef}
        type="file"
        accept=".vcf,text/vcard"
        onChange={handleImportVcardFile}
        className="hidden"
      />

      {/* =================================================================== */}
      {/* LEFT PANE: Contacts Smart Groups Sidebar (220px, collapsible)       */}
      {/* =================================================================== */}
      <aside
        aria-label="Contacts Sidebar"
        style={{
          width: sidebarOpen ? 220 : 0,
          opacity: sidebarOpen ? 1 : 0,
          transform: sidebarOpen ? "translateX(0)" : "translateX(-36px)",
          transition:
            "width 300ms var(--ease-spring-smooth), opacity 220ms var(--ease-quad-out), transform 300ms var(--ease-spring-smooth)",
        }}
        className={cn(
          "shrink-0 h-full overflow-hidden rounded-[8px] bg-[var(--surface-sidebar)] border border-[var(--border-separator)] flex flex-col poolb-pane",
          !sidebarOpen && "border-transparent pointer-events-none"
        )}
      >
        <div className="w-[220px] h-full flex flex-col">
          {/* Primary + New Contact Pill */}
          <div className="p-3 pb-2">
            <button
              type="button"
              onClick={() => {
                setEditingForm(emptyContactForm());
              }}
              className="w-full h-9 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[13px] font-semibold inline-flex items-center justify-center gap-1.5 hover:opacity-90 transition-opacity"
            >
              <Plus className="w-4 h-4 stroke-[2.5]" />
              <span>New Contact</span>
            </button>
          </div>

          {/* Smart Group Filters */}
          <nav className="flex-1 overflow-y-auto px-2 py-1 space-y-0.5">
            {smartGroups.map((g) => {
              const active = activeGroup === g.id;
              return (
                <button
                  key={g.id}
                  type="button"
                  onClick={() => setActiveGroup(g.id)}
                  className={cn(
                    "w-full h-8 px-2.5 rounded-[9px] flex items-center gap-2.5 text-[13px] font-medium transition-colors",
                    active
                      ? "bg-[var(--fill-selected)] text-[var(--text-primary)] font-semibold"
                      : "text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]"
                  )}
                >
                  <span className="shrink-0 opacity-90">{g.icon}</span>
                  <span className="flex-1 truncate text-left">{g.label}</span>
                  <span className="text-[11px] font-semibold text-[var(--text-tertiary)] tabular-nums">
                    {g.count}
                  </span>
                </button>
              );
            })}
          </nav>

          {/* vCard Import / Export Footer */}
          <div className="p-2.5 border-t border-[var(--border-separator)] space-y-1">
            <button
              type="button"
              onClick={() => vcardInputRef.current?.click()}
              className="w-full h-8 px-2.5 rounded-[8px] flex items-center gap-2 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
            >
              <Upload className="w-3.5 h-3.5" />
              <span>Import vCard (.vcf)</span>
            </button>
            <button
              type="button"
              onClick={() => void handleExportVcard()}
              className="w-full h-8 px-2.5 rounded-[8px] flex items-center gap-2 text-[12px] font-medium text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] transition-colors"
            >
              <Download className="w-3.5 h-3.5" />
              <span>Export vCard (.vcf)</span>
            </button>
          </div>
        </div>
      </aside>

      {/* =================================================================== */}
      {/* CENTER PANE: Contacts List + 14-Day Upcoming Birthdays Banner       */}
      {/* =================================================================== */}
      <section className="flex-1 min-w-[320px] h-full rounded-[8px] bg-[var(--surface-list)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane">
        {/* Header */}
        <header className="px-3.5 pt-3 pb-2 flex items-center justify-between gap-2 shrink-0">
          <div className="flex items-center gap-2 min-w-0">
            <button
              type="button"
              onClick={() => setSidebarOpen((o) => !o)}
              className={cn(
                "h-7 w-7 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)]",
                sidebarOpen && "bg-[var(--fill-pill)] text-[var(--text-primary)]"
              )}
              title="Toggle Contacts Sidebar"
            >
              <PanelLeft className="w-4 h-4" />
            </button>
            <div className="min-w-0">
              <h1 className="text-[15px] font-semibold leading-tight truncate">
                {activeGroupLabel}
              </h1>
              <p className="text-[11.5px] text-[var(--text-secondary)]">
                {filteredContacts.length} contact{filteredContacts.length === 1 ? "" : "s"}
              </p>
            </div>
          </div>

          {/* Sort Picker */}
          <div className="flex items-center gap-1.5 rounded-full bg-[var(--fill-pill)] px-2.5 h-7">
            <ArrowUpDown className="w-3 h-3 text-[var(--text-secondary)]" />
            <select
              aria-label="Sort contacts"
              value={sortMode}
              onChange={(e) => setSortMode(e.target.value as SortMode)}
              className="bg-transparent text-[11.5px] font-medium text-[var(--text-primary)] focus:outline-none cursor-pointer"
            >
              <option value="name" className="bg-[var(--surface-popover)]">Name</option>
              <option value="recent" className="bg-[var(--surface-popover)]">Recent</option>
              <option value="frequent" className="bg-[var(--surface-popover)]">Frequent</option>
            </select>
          </div>
        </header>

        {/* Search Input */}
        <div className="px-3.5 pb-2.5 shrink-0">
          <div className="relative">
            <Search className="w-3.5 h-3.5 absolute left-3 top-1/2 -translate-y-1/2 text-[var(--text-tertiary)]" />
            <input
              type="text"
              value={searchQuery}
              onChange={(e) => setSearchQuery(e.target.value)}
              placeholder="Search names, emails, companies"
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
        </div>

        {/* 14-Day Upcoming Birthdays Pinned Banner */}
        {upcomingBirthdays.length > 0 && !searchQuery && (
          <div className="mx-3.5 mb-2.5 rounded-[10px] bg-[#FF375F]/10 border border-[#FF375F]/25 p-2.5 shrink-0">
            <div className="flex items-center gap-1.5 text-[11px] font-semibold uppercase tracking-wider text-[#FF375F] mb-1.5">
              <Cake className="w-3.5 h-3.5" />
              <span>Upcoming Birthdays (14 Days)</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {upcomingBirthdays.map((item) => (
                <button
                  key={item.contact.id}
                  type="button"
                  onClick={() => {
                    setSelectedContactId(item.contact.id);
                    setEditingForm(null);
                  }}
                  className={cn(
                    "px-2.5 py-1 rounded-full text-[11.5px] font-medium inline-flex items-center gap-1.5 transition-colors",
                    selectedContactId === item.contact.id
                      ? "bg-[#FF375F] text-white"
                      : "bg-[var(--surface-list)]/80 hover:bg-[var(--surface-list)] text-[var(--text-primary)]"
                  )}
                >
                  {item.isToday ? (
                    <Cake className="w-3.5 h-3.5 text-[#FF375F] shrink-0" style={selectedContactId === item.contact.id ? { color: "#fff" } : undefined} />
                  ) : (
                    <Gift className="w-3.5 h-3.5 text-[#FF375F] shrink-0" style={selectedContactId === item.contact.id ? { color: "#fff" } : undefined} />
                  )}
                  <span className="font-semibold">{item.contact.displayName}</span>
                  <span className="opacity-75 text-[11px]">
                    {item.isToday ? "Today!" : `${item.monthDay} · ${item.label}`}
                  </span>
                </button>
              ))}
            </div>
          </div>
        )}

        {/* Alphabetical Sticky-Header Contact List (46px rows) */}
        <div className="flex-1 min-h-0 overflow-y-auto px-2 pb-3">
          {filteredContacts.length === 0 ? (
            <div className="h-full flex flex-col items-center justify-center text-center p-6 gap-2">
              <Users className="w-9 h-9 text-[var(--text-tertiary)] opacity-60" />
              <p className="text-[14px] font-semibold">No contacts found</p>
              <p className="text-[12px] text-[var(--text-secondary)] max-w-[240px]">
                Try a different search or add a new contact to your Poolb address book.
              </p>
              <button
                type="button"
                onClick={() => setEditingForm(emptyContactForm())}
                className="mt-2 h-8 px-4 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12px] font-semibold"
              >
                + New Contact
              </button>
            </div>
          ) : (
            sections.map((sec) => (
              <div key={sec.letter} className="mb-1">
                <div className="sticky top-0 z-10 h-[22px] px-2.5 flex items-center text-[11px] font-semibold text-[var(--text-secondary)] bg-[var(--surface-list)]/95 backdrop-blur-xs">
                  {sec.letter}
                </div>
                <div className="space-y-0.5">
                  {sec.items.map((c) => {
                    const active = selectedContactId === c.id && !editingForm;
                    const grad = makeAvatarGradient(c.primaryEmail || c.displayName);
                    return (
                      <button
                        key={c.id}
                        type="button"
                        onClick={() => {
                          setSelectedContactId(c.id);
                          setEditingForm(null);
                        }}
                        onContextMenu={(e) =>
                          openContextMenu(e, [
                            { kind: "header", id: "hdr-ct", label: c.displayName || c.primaryEmail || "Contact" },
                            ...(c.primaryEmail
                              ? [
                                  {
                                    id: "ct-email",
                                    label: "Send Email",
                                    icon: <Mail size={13.5} />,
                                    onSelect: () =>
                                      useAppStore.getState().openCompose({
                                        to: [{ name: c.displayName || null, email: c.primaryEmail! }],
                                      }),
                                  },
                                  {
                                    id: "ct-copy",
                                    label: "Copy Email",
                                    icon: <Copy size={13.5} />,
                                    onSelect: () => {
                                      void navigator.clipboard?.writeText(c.primaryEmail!);
                                      pushToast({
                                        label: `Copied ${c.primaryEmail}`,
                                        kind: "move",
                                        undoToken: null,
                                        expiresAt: Date.now() + 2000,
                                      });
                                    },
                                  },
                                ]
                              : []),
                            {
                              id: "ct-star",
                              label: c.isStarred ? "Remove Star" : "Star Contact",
                              icon: <Star size={13.5} />,
                              onSelect: () => void handleToggleStar(c),
                            },
                            { kind: "separator", id: "sep-ct" },
                            {
                              id: "ct-delete",
                              label: "Delete Contact",
                              icon: <Trash2 size={13.5} />,
                              danger: true,
                              onSelect: () =>
                                void deleteContact(c.id).then(() => {
                                  if (selectedContactId === c.id) setSelectedContactId(null);
                                  pushToast({
                                    label: `Deleted ${c.displayName || "contact"}`,
                                    kind: "delete",
                                    undoToken: null,
                                    expiresAt: Date.now() + 2400,
                                  });
                                }),
                            },
                          ])
                        }
                        className={cn(
                          "w-full h-[46px] px-2.5 rounded-[9px] flex items-center gap-2.5 text-left transition-colors poolb-row",
                          active
                            ? "bg-[var(--fill-selected)]"
                            : "hover:bg-[var(--fill-hover)]"
                        )}
                      >
                        <div
                          style={{ background: grad.background }}
                          className="w-8 h-8 rounded-full shrink-0 flex items-center justify-center text-[11.5px] font-bold text-white"
                        >
                          {getInitials(c.displayName || c.primaryEmail || "?")}
                        </div>
                        <div className="flex-1 min-w-0">
                          <div className="flex items-center gap-1.5">
                            <span className="text-[13px] font-semibold truncate">
                              {c.displayName}
                            </span>
                            {c.isVip && (
                              <Crown className="w-3 h-3 text-[var(--palette-yellow)] shrink-0" />
                            )}
                            {c.isStarred && !c.isVip && (
                              <Star className="w-3 h-3 text-[var(--palette-yellow)] fill-[var(--palette-yellow)] shrink-0" />
                            )}
                          </div>
                          <div className="text-[11.5px] text-[var(--text-secondary)] truncate">
                            {c.company
                              ? `${c.company}${c.primaryEmail ? ` · ${c.primaryEmail}` : ""}`
                              : c.primaryEmail || "No email"}
                          </div>
                        </div>
                        {activeGroup === "frequent" && c.frequency > 0 && (
                          <span className="text-[10.5px] font-semibold text-[var(--text-tertiary)] tabular-nums shrink-0">
                            {c.frequency}×
                          </span>
                        )}
                      </button>
                    );
                  })}
                </div>
              </div>
            ))
          )}
        </div>
      </section>

      {/* =================================================================== */}
      {/* RESIZE HANDLE                                                       */}
      {/* =================================================================== */}
      <div
        role="separator"
        aria-orientation="vertical"
        data-dragging={resizingDetail}
        onMouseDown={() => setResizingDetail(true)}
        onDoubleClick={() => setDetailWidth(380)}
        className="resize-handle"
        title="Drag to resize detail card (double-click to reset)"
      />

      {/* =================================================================== */}
      {/* RIGHT PANE: Contact Detail Card / Inline Create-Edit Form (380px)   */}
      {/* =================================================================== */}
      <aside
        style={{ width: detailWidth }}
        className="shrink-0 h-full rounded-[8px] bg-[var(--surface-reader)] border border-[var(--border-separator)] flex flex-col overflow-hidden poolb-pane"
      >
        {editingForm ? (
          /* Inline Create / Edit Contact Form */
          <form onSubmit={handleSaveForm} className="flex-1 min-h-0 flex flex-col overflow-hidden">
            <div className="px-4 py-3 border-b border-[var(--border-separator)] flex items-center justify-between">
              <span className="text-[14px] font-semibold">
                {editingForm.id ? "Edit Contact" : "New Contact"}
              </span>
              <button
                type="button"
                onClick={() => setEditingForm(null)}
                className="h-7 w-7 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)]"
              >
                <X className="w-4 h-4" />
              </button>
            </div>

            <div className="flex-1 overflow-y-auto p-4 space-y-3 text-[12.5px]">
              <input
                type="text"
                autoFocus
                required
                value={editingForm.displayName}
                onChange={(e) => setEditingForm({ ...editingForm, displayName: e.target.value })}
                placeholder="Full name"
                className="w-full h-9 px-3 rounded-[9px] bg-[var(--fill-pill)] text-[14px] font-semibold focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
              />
              <div className="grid grid-cols-2 gap-2">
                <input
                  type="text"
                  value={editingForm.givenName}
                  onChange={(e) => setEditingForm({ ...editingForm, givenName: e.target.value })}
                  placeholder="First name"
                  className="h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
                <input
                  type="text"
                  value={editingForm.familyName}
                  onChange={(e) => setEditingForm({ ...editingForm, familyName: e.target.value })}
                  placeholder="Last name"
                  className="h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
              </div>
              <div className="grid grid-cols-2 gap-2">
                <input
                  type="text"
                  value={editingForm.jobTitle}
                  onChange={(e) => setEditingForm({ ...editingForm, jobTitle: e.target.value })}
                  placeholder="Job title"
                  className="h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
                <input
                  type="text"
                  value={editingForm.company}
                  onChange={(e) => setEditingForm({ ...editingForm, company: e.target.value })}
                  placeholder="Company"
                  className="h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)] focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
              </div>

              {/* Emails */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Emails
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      setEditingForm({
                        ...editingForm,
                        emails: [...editingForm.emails, { label: "work", value: "" }],
                      })
                    }
                    className="text-[11px] font-semibold text-[var(--accent)] hover:underline"
                  >
                    + Add Email
                  </button>
                </div>
                {editingForm.emails.map((em, idx) => (
                  <div key={idx} className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={em.label}
                      onChange={(e) => {
                        const next = editingForm.emails.slice();
                        next[idx] = { ...next[idx], label: e.target.value };
                        setEditingForm({ ...editingForm, emails: next });
                      }}
                      className="w-20 h-8 px-2 rounded-[7px] bg-[var(--fill-pill)] text-[11.5px]"
                      placeholder="work"
                    />
                    <input
                      type="email"
                      value={em.value}
                      onChange={(e) => {
                        const next = editingForm.emails.slice();
                        next[idx] = { ...next[idx], value: e.target.value };
                        setEditingForm({ ...editingForm, emails: next });
                      }}
                      className="flex-1 h-8 px-2.5 rounded-[7px] bg-[var(--fill-pill)]"
                      placeholder="name@example.com"
                    />
                    {editingForm.emails.length > 1 && (
                      <button
                        type="button"
                        onClick={() =>
                          setEditingForm({
                            ...editingForm,
                            emails: editingForm.emails.filter((_, i) => i !== idx),
                          })
                        }
                        className="h-7 w-7 rounded-[6px] inline-flex items-center justify-center text-[var(--text-tertiary)] hover:text-[var(--palette-red)]"
                      >
                        <X className="w-3.5 h-3.5" />
                      </button>
                    )}
                  </div>
                ))}
              </div>

              {/* Phones */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Phones
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      setEditingForm({
                        ...editingForm,
                        phones: [...editingForm.phones, { label: "mobile", value: "" }],
                      })
                    }
                    className="text-[11px] font-semibold text-[var(--accent)] hover:underline"
                  >
                    + Add Phone
                  </button>
                </div>
                {editingForm.phones.map((ph, idx) => (
                  <div key={idx} className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={ph.label}
                      onChange={(e) => {
                        const next = editingForm.phones.slice();
                        next[idx] = { ...next[idx], label: e.target.value };
                        setEditingForm({ ...editingForm, phones: next });
                      }}
                      className="w-20 h-8 px-2 rounded-[7px] bg-[var(--fill-pill)] text-[11.5px]"
                      placeholder="mobile"
                    />
                    <input
                      type="tel"
                      value={ph.value}
                      onChange={(e) => {
                        const next = editingForm.phones.slice();
                        next[idx] = { ...next[idx], value: e.target.value };
                        setEditingForm({ ...editingForm, phones: next });
                      }}
                      className="flex-1 h-8 px-2.5 rounded-[7px] bg-[var(--fill-pill)]"
                      placeholder="+1 (555) 010-2020"
                    />
                    <button
                      type="button"
                      onClick={() =>
                        setEditingForm({
                          ...editingForm,
                          phones: editingForm.phones.filter((_, i) => i !== idx),
                        })
                      }
                      className="h-7 w-7 rounded-[6px] inline-flex items-center justify-center text-[var(--text-tertiary)] hover:text-[var(--palette-red)]"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>

              {/* URLs */}
              <div className="space-y-1.5">
                <div className="flex items-center justify-between">
                  <span className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                    Websites
                  </span>
                  <button
                    type="button"
                    onClick={() =>
                      setEditingForm({
                        ...editingForm,
                        urls: [...editingForm.urls, { label: "website", value: "" }],
                      })
                    }
                    className="text-[11px] font-semibold text-[var(--accent)] hover:underline"
                  >
                    + Add URL
                  </button>
                </div>
                {editingForm.urls.map((u, idx) => (
                  <div key={idx} className="flex items-center gap-1.5">
                    <input
                      type="text"
                      value={u.label}
                      onChange={(e) => {
                        const next = editingForm.urls.slice();
                        next[idx] = { ...next[idx], label: e.target.value };
                        setEditingForm({ ...editingForm, urls: next });
                      }}
                      className="w-20 h-8 px-2 rounded-[7px] bg-[var(--fill-pill)] text-[11.5px]"
                      placeholder="website"
                    />
                    <input
                      type="url"
                      value={u.value}
                      onChange={(e) => {
                        const next = editingForm.urls.slice();
                        next[idx] = { ...next[idx], value: e.target.value };
                        setEditingForm({ ...editingForm, urls: next });
                      }}
                      className="flex-1 h-8 px-2.5 rounded-[7px] bg-[var(--fill-pill)]"
                      placeholder="https://example.com"
                    />
                    <button
                      type="button"
                      onClick={() =>
                        setEditingForm({
                          ...editingForm,
                          urls: editingForm.urls.filter((_, i) => i !== idx),
                        })
                      }
                      className="h-7 w-7 rounded-[6px] inline-flex items-center justify-center text-[var(--text-tertiary)] hover:text-[var(--palette-red)]"
                    >
                      <X className="w-3.5 h-3.5" />
                    </button>
                  </div>
                ))}
              </div>

              {/* Birthday & VIP */}
              <div className="space-y-1.5">
                <label className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                  Birthday (YYYY-MM-DD or --MM-DD)
                </label>
                <input
                  type="text"
                  value={editingForm.birthday}
                  onChange={(e) => setEditingForm({ ...editingForm, birthday: e.target.value })}
                  placeholder="1992-05-14 or --05-14"
                  className="w-full h-8 px-2.5 rounded-[8px] bg-[var(--fill-pill)]"
                />
              </div>

              <div className="flex items-center gap-4 pt-1">
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={editingForm.isStarred}
                    onChange={(e) =>
                      setEditingForm({ ...editingForm, isStarred: e.target.checked })
                    }
                    className="h-4 w-4 accent-[var(--accent)]"
                  />
                  <span>Starred</span>
                </label>
                <label className="flex items-center gap-2 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={editingForm.isVip}
                    onChange={(e) =>
                      setEditingForm({ ...editingForm, isVip: e.target.checked })
                    }
                    className="h-4 w-4 accent-[var(--accent)]"
                  />
                  <span>VIP Sender</span>
                </label>
              </div>

              <div className="space-y-1">
                <label className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                  Notes
                </label>
                <textarea
                  rows={4}
                  value={editingForm.notes}
                  onChange={(e) => setEditingForm({ ...editingForm, notes: e.target.value })}
                  placeholder="Relationship notes, preferences, context…"
                  className="w-full p-2.5 rounded-[8px] bg-[var(--fill-pill)] resize-none focus:outline-none focus:ring-1 focus:ring-[var(--accent)]"
                />
              </div>
            </div>

            <div className="p-3 border-t border-[var(--border-separator)] flex items-center gap-2">
              <button
                type="submit"
                className="flex-1 h-8 rounded-full bg-[var(--compose-bg)] text-[var(--compose-ink)] text-[12.5px] font-semibold hover:opacity-90"
              >
                {editingForm.id ? "Save Contact" : "Create Contact"}
              </button>
              <button
                type="button"
                onClick={() => setEditingForm(null)}
                className="h-8 px-3.5 rounded-full bg-[var(--fill-pill)] text-[12.5px] font-medium text-[var(--text-secondary)]"
              >
                Cancel
              </button>
            </div>
          </form>
        ) : selectedContact ? (
          /* Contact Detail Card */
          <div className="flex-1 min-h-0 overflow-y-auto p-5 select-text">
            {(() => {
              const grad = makeAvatarGradient(
                selectedContact.primaryEmail || selectedContact.displayName
              );
              const badge = formatSourceBadge(selectedContact.source);
              const subtitle = [selectedContact.jobTitle, selectedContact.company]
                .filter(Boolean)
                .join(" · ");

              return (
                <div className="space-y-5">
                  {/* Hero Header: 76px Avatar, 19px SemiBold Name, Role, Source Pill */}
                  <div className="flex flex-col items-center text-center">
                    <div
                      style={{ width: 76, height: 76, background: grad.background }}
                      className="rounded-full flex items-center justify-center text-[26px] font-bold text-white shadow-sm"
                    >
                      {getInitials(
                        selectedContact.displayName || selectedContact.primaryEmail || "?"
                      )}
                    </div>

                    <h2 className="mt-3 text-[19px] font-semibold leading-snug text-[var(--text-primary)] flex items-center gap-1.5">
                      <span>{selectedContact.displayName}</span>
                      {selectedContact.isVip && (
                        <Crown className="w-4 h-4 text-[var(--palette-yellow)]" />
                      )}
                    </h2>

                    {subtitle && (
                      <p className="mt-0.5 text-[12.5px] text-[var(--text-secondary)]">
                        {subtitle}
                      </p>
                    )}

                    <span
                      style={{ color: badge.color }}
                      className="mt-2 px-2.5 py-0.5 rounded-full text-[11px] font-semibold bg-[var(--fill-pill)]"
                    >
                      {badge.label}
                    </span>

                    {/* 4 Circular Action Buttons */}
                    <div className="mt-4 flex items-center gap-3">
                      <button
                        type="button"
                        disabled={!selectedContact.primaryEmail && selectedContact.emails.length === 0}
                        onClick={() => handleEmailContact(selectedContact)}
                        className="flex flex-col items-center gap-1 group disabled:opacity-40"
                      >
                        <span className="h-10 w-10 rounded-full bg-[var(--accent)] text-white inline-flex items-center justify-center group-hover:opacity-90 transition-opacity">
                          <Mail className="w-4 h-4" />
                        </span>
                        <span className="text-[10.5px] font-medium text-[var(--text-secondary)]">
                          Email
                        </span>
                      </button>

                      <button
                        type="button"
                        onClick={() => void handleToggleStar(selectedContact)}
                        className="flex flex-col items-center gap-1 group"
                      >
                        <span
                          className={cn(
                            "h-10 w-10 rounded-full inline-flex items-center justify-center transition-colors",
                            selectedContact.isStarred || selectedContact.isVip
                              ? "bg-[var(--palette-yellow)]/20 text-[var(--palette-yellow)]"
                              : "bg-[var(--fill-pill)] text-[var(--text-primary)] group-hover:bg-[var(--fill-selected)]"
                          )}
                        >
                          <Star
                            className={cn(
                              "w-4 h-4",
                              (selectedContact.isStarred || selectedContact.isVip) &&
                                "fill-current"
                            )}
                          />
                        </span>
                        <span className="text-[10.5px] font-medium text-[var(--text-secondary)]">
                          {selectedContact.isVip ? "VIP" : "Star"}
                        </span>
                      </button>

                      <button
                        type="button"
                        onClick={() => setEditingForm(contactToForm(selectedContact))}
                        className="flex flex-col items-center gap-1 group"
                      >
                        <span className="h-10 w-10 rounded-full bg-[var(--fill-pill)] group-hover:bg-[var(--fill-selected)] text-[var(--text-primary)] inline-flex items-center justify-center transition-colors">
                          <Pencil className="w-4 h-4" />
                        </span>
                        <span className="text-[10.5px] font-medium text-[var(--text-secondary)]">
                          Edit
                        </span>
                      </button>

                      <div className="relative" ref={moreMenuRef}>
                        <button
                          type="button"
                          onClick={() => setMoreMenuOpen((o) => !o)}
                          className="flex flex-col items-center gap-1 group"
                        >
                          <span className="h-10 w-10 rounded-full bg-[var(--fill-pill)] group-hover:bg-[var(--fill-selected)] text-[var(--text-primary)] inline-flex items-center justify-center transition-colors">
                            <MoreHorizontal className="w-4 h-4" />
                          </span>
                          <span className="text-[10.5px] font-medium text-[var(--text-secondary)]">
                            More
                          </span>
                        </button>

                        {moreMenuOpen && (
                          <div
                            style={{ boxShadow: "var(--shadow-popover)" }}
                            className="absolute right-0 mt-1.5 w-48 rounded-[10px] bg-[var(--surface-popover)] border border-[var(--border-separator)] p-1.5 z-30 text-left animate-modal-in"
                          >
                            <button
                              type="button"
                              onClick={() => {
                                void handleToggleVip(selectedContact);
                                setMoreMenuOpen(false);
                              }}
                              className="w-full px-2.5 py-1.5 rounded-[7px] text-[12px] hover:bg-[var(--fill-hover)] flex items-center gap-2"
                            >
                              <Crown className="w-3.5 h-3.5 text-[var(--palette-yellow)]" />
                              <span>
                                {selectedContact.isVip ? "Remove VIP Status" : "Mark as VIP"}
                              </span>
                            </button>
                            <button
                              type="button"
                              onClick={() => {
                                void handleExportVcard([selectedContact]);
                                setMoreMenuOpen(false);
                              }}
                              className="w-full px-2.5 py-1.5 rounded-[7px] text-[12px] hover:bg-[var(--fill-hover)] flex items-center gap-2"
                            >
                              <Download className="w-3.5 h-3.5" />
                              <span>Export vCard (.vcf)</span>
                            </button>
                            <div className="my-1 h-[1px] bg-[var(--border-separator)]" />
                            <button
                              type="button"
                              onClick={() => void handleDeleteContact(selectedContact)}
                              className="w-full px-2.5 py-1.5 rounded-[7px] text-[12px] text-[var(--palette-red)] hover:bg-[var(--palette-red)]/15 flex items-center gap-2"
                            >
                              <Trash2 className="w-3.5 h-3.5" />
                              <span>Delete Contact</span>
                            </button>
                          </div>
                        )}
                      </div>
                    </div>
                  </div>

                  {/* Structured Fields Card */}
                  <div className="rounded-[12px] bg-[var(--fill-pill)]/55 border border-[var(--border-separator)] divide-y divide-[var(--border-separator)]">
                    {selectedContact.emails.map((em, idx) => (
                      <div key={`em-${idx}`} className="px-3.5 py-2.5 flex items-center justify-between gap-2">
                        <div className="min-w-0">
                          <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                            {em.label || "email"}
                          </div>
                          <button
                            type="button"
                            onClick={() => handleEmailContact(selectedContact, em.value)}
                            className="text-[13px] text-[var(--accent)] hover:underline truncate block max-w-full"
                          >
                            {em.value}
                          </button>
                        </div>
                        <button
                          type="button"
                          onClick={() => {
                            void navigator.clipboard?.writeText(em.value);
                            pushToast({
                              label: `Copied ${em.value}`,
                              kind: "move",
                              undoToken: null,
                              expiresAt: Date.now() + 2000,
                            });
                          }}
                          className="h-7 w-7 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] hover:text-[var(--text-primary)] shrink-0"
                          title="Copy email"
                        >
                          <Copy className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    ))}

                    {selectedContact.phones.map((ph, idx) => (
                      <div key={`ph-${idx}`} className="px-3.5 py-2.5 flex items-center justify-between gap-2">
                        <div className="min-w-0">
                          <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                            <Phone className="w-3 h-3" />
                            <span>{ph.label || "phone"}</span>
                          </div>
                          <div className="text-[13px] text-[var(--text-primary)]">{ph.value}</div>
                        </div>
                        <button
                          type="button"
                          onClick={() => {
                            void navigator.clipboard?.writeText(ph.value);
                            pushToast({
                              label: `Copied ${ph.value}`,
                              kind: "move",
                              undoToken: null,
                              expiresAt: Date.now() + 2000,
                            });
                          }}
                          className="h-7 w-7 rounded-[7px] inline-flex items-center justify-center text-[var(--text-secondary)] hover:bg-[var(--fill-hover)] shrink-0"
                        >
                          <Copy className="w-3.5 h-3.5" />
                        </button>
                      </div>
                    ))}

                    {selectedContact.addresses.map((adr, idx) => (
                      <div key={`adr-${idx}`} className="px-3.5 py-2.5">
                        <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                          <MapPin className="w-3 h-3" />
                          <span>{adr.label || "address"}</span>
                        </div>
                        <div className="text-[12.5px] text-[var(--text-primary)] mt-0.5 leading-snug">
                          {[adr.street, [adr.city, adr.region, adr.postalCode].filter(Boolean).join(", "), adr.country]
                            .filter(Boolean)
                            .join("\n")}
                        </div>
                      </div>
                    ))}

                    {selectedContact.urls.map((u, idx) => (
                      <div key={`url-${idx}`} className="px-3.5 py-2.5 flex items-center justify-between gap-2">
                        <div className="min-w-0">
                          <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                            <Globe className="w-3 h-3" />
                            <span>{u.label || "website"}</span>
                          </div>
                          <a
                            href={u.value}
                            target="_blank"
                            rel="noopener noreferrer"
                            className="text-[12.5px] text-[var(--accent)] hover:underline truncate block"
                          >
                            {u.value}
                          </a>
                        </div>
                        <ExternalLink className="w-3.5 h-3.5 text-[var(--text-tertiary)] shrink-0" />
                      </div>
                    ))}

                    {selectedContact.birthday && (
                      <div className="px-3.5 py-2.5 flex items-center justify-between">
                        <div>
                          <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                            <Cake className="w-3 h-3 text-[#FF375F]" />
                            <span>Birthday</span>
                          </div>
                          <div className="text-[13px] text-[var(--text-primary)] mt-0.5">
                            {selectedContact.birthday}
                          </div>
                        </div>
                      </div>
                    )}

                    {selectedContact.company && (
                      <div className="px-3.5 py-2.5">
                        <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)] flex items-center gap-1">
                          <Building2 className="w-3 h-3" />
                          <span>Organization</span>
                        </div>
                        <div className="text-[12.5px] text-[var(--text-primary)] mt-0.5">
                          {selectedContact.company}
                          {selectedContact.jobTitle ? ` — ${selectedContact.jobTitle}` : ""}
                        </div>
                      </div>
                    )}
                  </div>

                  {/* Notes Block */}
                  {selectedContact.notes.trim() && (
                    <div className="rounded-[12px] bg-[var(--fill-pill)]/55 border border-[var(--border-separator)] p-3.5 space-y-1">
                      <div className="text-[10.5px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                        Notes
                      </div>
                      <p className="text-[12.5px] leading-relaxed text-[var(--text-secondary)] whitespace-pre-wrap">
                        {selectedContact.notes}
                      </p>
                    </div>
                  )}

                  {/* Email History Quick-Jump Section */}
                  <div className="space-y-2">
                    <div className="flex items-center justify-between">
                      <span className="text-[11px] font-semibold uppercase tracking-wider text-[var(--text-tertiary)]">
                        Email History
                      </span>
                      {selectedContact.primaryEmail && (
                        <button
                          type="button"
                          onClick={() => handleSearchSenderInMail(selectedContact.primaryEmail!)}
                          className="text-[11.5px] font-semibold text-[var(--accent)] hover:underline"
                        >
                          Search all mail
                        </button>
                      )}
                    </div>

                    {contactThreads.length === 0 ? (
                      <div className="rounded-[10px] bg-[var(--fill-pill)]/40 p-3 text-[12px] text-[var(--text-secondary)]">
                        No recent threads loaded for this contact yet.
                      </div>
                    ) : (
                      <div className="space-y-1.5">
                        {contactThreads.map((t) => (
                          <button
                            key={t.id}
                            type="button"
                            onClick={() => handleJumpToThread(t.id)}
                            className="w-full p-2.5 rounded-[10px] bg-[var(--fill-pill)]/50 hover:bg-[var(--fill-hover)] border border-[var(--border-separator)] text-left transition-colors"
                          >
                            <div className="flex items-center justify-between gap-2">
                              <span
                                className={cn(
                                  "text-[12.5px] truncate",
                                  !t.isRead ? "font-semibold text-[var(--text-primary)]" : "font-medium"
                                )}
                              >
                                {t.subject}
                              </span>
                              <span className="text-[10.5px] text-[var(--text-tertiary)] shrink-0 tabular-nums">
                                {formatRelativeTime(t.lastMessageAt)}
                              </span>
                            </div>
                            <p className="text-[11.5px] text-[var(--text-secondary)] truncate mt-0.5">
                              {t.snippet}
                            </p>
                          </button>
                        ))}
                      </div>
                    )}
                  </div>
                </div>
              );
            })()}
          </div>
        ) : (
          <div className="flex-1 flex flex-col items-center justify-center p-6 text-center gap-2">
            <User className="w-10 h-10 text-[var(--text-tertiary)] opacity-50" />
            <p className="text-[14px] font-semibold">Select a Contact</p>
            <p className="text-[12px] text-[var(--text-secondary)] max-w-[220px]">
              Choose someone from the list to view details, email history, or edit their card.
            </p>
          </div>
        )}
      </aside>
    </div>
  );
};

export default ContactsPage;
