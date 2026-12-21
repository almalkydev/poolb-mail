import React, { useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  BookOpen,
  Check,
  Download,
  FileText,
  Languages,
  LayoutPanelLeft,
  Palette,
  PenLine,
  Plus,
  Sparkles,
  Trash2,
  Type,
  Wand2,
} from "lucide-react";
import type {
  AccountIndicatorStyle,
  AccountListingMode,
  AfterRemoveAction,
  AppAccent,
  AppFontChoice,
  AppIconVariant,
  ColorTheme,
  EmailTemplate,
  InboxTab,
  InboxTabKind,
  ListDensity,
  MailboxRole,
  MailLayoutStyle,
  MarkAsReadDelay,
  ReaderAlignment,
  ReplyOpenMode,
  SavedSignature,
  SurfacePalette,
  VibrancyMaterial,
} from "../../lib/bindings";
import { SECTION_BY_ID } from "../registry";
import { PoolbMonogram } from "../../components/BrandMark";
import { useSettingsCtx } from "../SettingsContext";
import {
  SettingsButton,
  SettingsCard,
  SettingsGroup,
  SettingsHeader,
  SettingsInput,
  SettingsRow,
  SettingsSelect,
  SettingsSlider,
  SettingsTextArea,
  SettingsToggle,
  StatusBadge,
  contrastRatio,
  isHardToRead,
  makeReadableInk,
} from "../SettingsControls";
import {
  APP_ACCENT_PRESETS,
  APP_FONT_CHOICES,
  APP_ICON_VARIANTS,
  AVATAR_PALETTE,
  formatBytes,
} from "../types";

// ===========================================================================
// 17. LAYOUT
// ===========================================================================

const LAYOUT_CARDS: Array<{
  id: MailLayoutStyle;
  title: string;
  desc: string;
}> = [
  { id: "panels", title: "Panels", desc: "Classic 3-column inbox & reader" },
  { id: "wide", title: "Wide", desc: "Single-line list + optional Ask AI" },
  { id: "spark", title: "Spark", desc: "Day-grouped list + Mail/AI switch" },
  { id: "minimal", title: "Minimal", desc: "Calm Home greeting & triage groups" },
];

const LayoutMiniPreview: React.FC<{ mode: MailLayoutStyle; active: boolean }> = ({
  mode,
  active,
}) => {
  const accent = active ? "var(--accent, #0A84FF)" : "rgba(255,255,255,0.22)";
  const box = "rgba(255,255,255,0.08)";
  return (
    <div
      style={{
        height: 62,
        borderRadius: 7,
        background: "#121214",
        border: "1px solid rgba(255,255,255,0.08)",
        padding: 5,
        display: "flex",
        gap: 4,
      }}
    >
      {/* Rail + Sidebar */}
      <div style={{ width: 6, borderRadius: 2, background: "rgba(255,255,255,0.12)" }} />
      <div style={{ width: 20, borderRadius: 3, background: box }} />
      {mode === "panels" && (
        <>
          <div style={{ width: 34, borderRadius: 3, background: box, padding: 3, display: "flex", flexDirection: "column", gap: 3 }}>
            <div style={{ height: 7, borderRadius: 2, background: accent }} />
            <div style={{ height: 7, borderRadius: 2, background: "rgba(255,255,255,0.1)" }} />
            <div style={{ height: 7, borderRadius: 2, background: "rgba(255,255,255,0.07)" }} />
          </div>
          <div style={{ flex: 1, borderRadius: 3, background: box }} />
        </>
      )}
      {mode === "wide" && (
        <>
          <div style={{ flex: 1, borderRadius: 3, background: box, padding: 3, display: "flex", flexDirection: "column", gap: 3 }}>
            <div style={{ height: 6, borderRadius: 2, background: accent }} />
            <div style={{ height: 6, borderRadius: 2, background: "rgba(255,255,255,0.1)" }} />
            <div style={{ height: 6, borderRadius: 2, background: "rgba(255,255,255,0.07)" }} />
          </div>
          <div style={{ width: 26, borderRadius: 3, background: "rgba(191,90,242,0.18)" }} />
        </>
      )}
      {mode === "spark" && (
        <div style={{ flex: 1, borderRadius: 3, background: box, padding: 3, display: "flex", flexDirection: "column", gap: 3 }}>
          <div style={{ width: 28, height: 5, borderRadius: 2, background: accent }} />
          <div style={{ height: 6, borderRadius: 2, background: "rgba(255,255,255,0.1)" }} />
          <div style={{ width: 22, height: 4, borderRadius: 2, background: "rgba(255,255,255,0.16)", marginTop: 2 }} />
          <div style={{ height: 6, borderRadius: 2, background: "rgba(255,255,255,0.08)" }} />
        </div>
      )}
      {mode === "minimal" && (
        <div style={{ flex: 1, borderRadius: 3, background: box, padding: 4, display: "flex", flexDirection: "column", alignItems: "center", gap: 4 }}>
          <div style={{ width: "55%", height: 5, borderRadius: 2, background: accent }} />
          <div style={{ width: "75%", height: 14, borderRadius: 3, background: "rgba(255,255,255,0.1)" }} />
          <div style={{ width: "75%", height: 10, borderRadius: 3, background: "rgba(255,255,255,0.07)" }} />
        </div>
      )}
    </div>
  );
};

export const LayoutPanel: React.FC = () => {
  const { settings, patchSettings, accounts, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.layout;
  const app = settings.appearance;

  const setRailShortcut = (key: keyof typeof app.railShortcuts, val: boolean) => {
    patchSettings("appearance", {
      railShortcuts: { ...app.railShortcuts, [key]: val },
    });
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      <SettingsGroup title="Workspace Layout">
        <div
          style={{
            padding: 14,
            display: "grid",
            gridTemplateColumns: "repeat(2, 1fr)",
            gap: 10,
          }}
        >
          {LAYOUT_CARDS.map((card) => {
            const active = app.layout === card.id;
            return (
              <button
                key={card.id}
                type="button"
                onClick={() => patchSettings("appearance", { layout: card.id })}
                style={{
                  textAlign: "left",
                  padding: 10,
                  borderRadius: 10,
                  cursor: "pointer",
                  border: active
                    ? "1.5px solid var(--accent, #0A84FF)"
                    : "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  background: active
                    ? "rgba(10,132,255,0.12)"
                    : "var(--fill-hover, rgba(255,255,255,0.03))",
                  color: "var(--text-primary, #FFF)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 8,
                }}
              >
                <LayoutMiniPreview mode={card.id} active={active} />
                <div>
                  <div style={{ fontSize: 13, fontWeight: 600 }}>{card.title}</div>
                  <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    {card.desc}
                  </div>
                </div>
              </button>
            );
          })}
        </div>
        <SettingsRow
          iconTint="blue"
          icon={<LayoutPanelLeft size={14} color="#FFF" />}
          title="Message Density"
          right={
            <SettingsSelect<ListDensity>
              width={150}
              value={app.density}
              options={[
                { value: "compact", label: "Compact" },
                { value: "standard", label: "Standard" },
                { value: "roomy", label: "Roomy" },
              ]}
              onChange={(density) => patchSettings("appearance", { density })}
            />
          }
        />
      </SettingsGroup>

      {app.layout === "minimal" && (
        <SettingsGroup title="Minimal Home">
          <SettingsRow
            title="Show time-of-day editorial greeting"
            right={
              <SettingsToggle
                checked={app.minimalShowGreeting}
                onChange={(minimalShowGreeting) =>
                  patchSettings("appearance", { minimalShowGreeting })
                }
              />
            }
          />
          <SettingsRow
            title='Show "Don&apos;t forget" card'
            description="Surfaces today's meetings, Waiting for Reply, and unread bills."
            right={
              <SettingsToggle
                checked={app.minimalShowDontForget}
                onChange={(minimalShowDontForget) =>
                  patchSettings("appearance", { minimalShowDontForget })
                }
              />
            }
          />
        </SettingsGroup>
      )}

      <SettingsGroup title="Activity Rail & Shortcuts">
        <SettingsRow
          title="Show Left Account Bar (Activity Rail)"
          description="When off, view icons migrate into the top window bar."
          right={
            <SettingsToggle
              checked={app.showAccountBar}
              onChange={(showAccountBar) => patchSettings("appearance", { showAccountBar })}
            />
          }
        />
        {(
          [
            ["inbox", "All Inboxes"],
            ["important", "Important"],
            ["waiting", "Waiting for Reply"],
            ["snoozed", "Snoozed"],
            ["calendar", "Calendar"],
            ["contacts", "Contacts"],
            ["notes", "Notes"],
            ["bookmarks", "Bookmarks"],
          ] as const
        ).map(([k, label]) => (
          <SettingsRow
            key={k}
            title={label}
            right={
              <SettingsToggle
                checked={app.railShortcuts[k]}
                onChange={(v) => setRailShortcut(k, v)}
              />
            }
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title="Account Bar Extras">
        <SettingsRow
          title="Unread count badges"
          right={
            <SettingsToggle
              checked={app.showRailUnreadBadges}
              onChange={(showRailUnreadBadges) =>
                patchSettings("appearance", { showRailUnreadBadges })
              }
            />
          }
        />
        <SettingsRow
          title="Add Account (+) button"
          right={
            <SettingsToggle
              checked={app.showRailAddAccount}
              onChange={(showRailAddAccount) =>
                patchSettings("appearance", { showRailAddAccount })
              }
            />
          }
        />
        <SettingsRow
          title="Version tag in rail footer"
          right={
            <SettingsToggle
              checked={app.showRailVersion}
              onChange={(showRailVersion) =>
                patchSettings("appearance", { showRailVersion })
              }
            />
          }
        />
        {accounts.length > 0 && (
          <SettingsRow
            title="Reset hidden accounts on rail"
            right={
              <SettingsButton
                size="sm"
                onClick={() => {
                  patchSettings("appearance", { hiddenRailAccountIds: [] });
                  showToast("Restored all accounts on Activity Rail", "success");
                }}
              >
                Reset Account Bar
              </SettingsButton>
            }
          />
        )}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 18. SIDEBAR
// ===========================================================================

const MAILBOX_LABELS: Record<MailboxRole, string> = {
  inbox: "Inbox",
  important: "Important",
  flagged: "Starred",
  waiting_for_reply: "Waiting for Reply",
  snoozed: "Snoozed",
  scheduled: "Scheduled",
  drafts: "Drafts",
  sent: "Sent",
  archive: "Archive",
  all: "All Mail",
  junk: "Junk",
  trash: "Trash",
  other: "Other",
};

export const SidebarSettingsPanel: React.FC = () => {
  const { settings, patchSettings } = useSettingsCtx();
  const meta = SECTION_BY_ID.sidebar;
  const app = settings.appearance;

  const moveMailbox = (idx: number, dir: -1 | 1) => {
    const next = [...app.sidebarMailboxOrder];
    const target = idx + dir;
    if (target < 0 || target >= next.length) return;
    [next[idx], next[target]] = [next[target], next[idx]];
    patchSettings("appearance", { sidebarMailboxOrder: next });
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      <SettingsGroup title="Account Header & Colors">
        <SettingsRow
          iconTint="purple"
          iconName="panel-left"
          title="Show the account at the top"
          description="Displays active account avatar, address, and 1-click Copy Address when viewing a single account."
          right={
            <SettingsToggle
              checked={app.sidebarShowAccountHeader}
              onChange={(sidebarShowAccountHeader) =>
                patchSettings("appearance", { sidebarShowAccountHeader })
              }
            />
          }
        />
        <SettingsRow
          title="Accounts under All Inboxes"
          right={
            <SettingsSelect<AccountIndicatorStyle>
              width={150}
              value={app.sidebarAllInboxesStyle}
              options={[
                { value: "picture", label: "Avatar Tile" },
                { value: "color_line", label: "Color Line" },
              ]}
              onChange={(sidebarAllInboxesStyle) =>
                patchSettings("appearance", { sidebarAllInboxesStyle })
              }
            />
          }
        />
        <SettingsRow
          title="Show account colors in the message list"
          description="Adds a 3px account color stripe to rows in combined All Inboxes."
          right={
            <SettingsToggle
              checked={app.listShowAccountColors}
              onChange={(listShowAccountColors) =>
                patchSettings("appearance", { listShowAccountColors })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Standard Mailboxes Order & Nesting">
        {app.sidebarMailboxOrder.map((role, idx) => {
          const hidden = app.sidebarHiddenMailboxes.includes(role);
          const listing = app.sidebarMailboxAccountListing[role] ?? "folded";
          return (
            <SettingsRow
              key={role}
              title={MAILBOX_LABELS[role] ?? role}
              right={
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <SettingsSelect<AccountListingMode>
                    width={116}
                    value={listing}
                    options={[
                      { value: "open", label: "Open" },
                      { value: "folded", label: "Folded" },
                      { value: "dont_list", label: "Don't List" },
                    ]}
                    onChange={(mode) =>
                      patchSettings("appearance", {
                        sidebarMailboxAccountListing: {
                          ...app.sidebarMailboxAccountListing,
                          [role]: mode,
                        },
                      })
                    }
                  />
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Move ${MAILBOX_LABELS[role] ?? role} up`}
                    disabled={idx === 0}
                    onClick={() => moveMailbox(idx, -1)}
                  >
                    <ArrowUp size={13} />
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Move ${MAILBOX_LABELS[role] ?? role} down`}
                    disabled={idx === app.sidebarMailboxOrder.length - 1}
                    onClick={() => moveMailbox(idx, 1)}
                  >
                    <ArrowDown size={13} />
                  </SettingsButton>
                  <SettingsToggle
                    checked={!hidden}
                    onChange={(visible) => {
                      const next = visible
                        ? app.sidebarHiddenMailboxes.filter((r) => r !== role)
                        : [...app.sidebarHiddenMailboxes, role];
                      patchSettings("appearance", { sidebarHiddenMailboxes: next });
                    }}
                  />
                </div>
              }
            />
          );
        })}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 19. INBOX TABS
// ===========================================================================

export const InboxTabsPanel: React.FC = () => {
  const { settings, patchSettings, labels, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.inbox_tabs;
  const app = settings.appearance;

  const [newTabName, setNewTabName] = useState("");
  const [newTabLabel, setNewTabLabel] = useState(labels[0]?.key ?? "");
  const effectiveLabel =
    newTabLabel && labels.some((l) => l.key === newTabLabel)
      ? newTabLabel
      : labels[0]?.key ?? "";

  const toggleDefaultTab = (kind: InboxTabKind, enabled: boolean) => {
    const next = enabled
      ? app.inboxTabsDisabledDefaults.filter((k) => k !== kind)
      : [...app.inboxTabsDisabledDefaults, kind];
    patchSettings("appearance", { inboxTabsDisabledDefaults: next });
  };

  const addCustomTab = () => {
    if (!newTabName.trim()) {
      showToast("Enter a tab name first", "warning");
      return;
    }
    const nextTab: InboxTab = {
      id: `tab-${Date.now()}`,
      name: newTabName.trim(),
      kind: "custom",
      colorHex: AVATAR_PALETTE[app.customInboxTabs.length % AVATAR_PALETTE.length],
      enabled: true,
      categories: [],
      labelKeys: effectiveLabel ? [effectiveLabel] : [],
      sortOrder: app.customInboxTabs.length,
      unreadCount: 0,
    };
    patchSettings("appearance", {
      customInboxTabs: [...app.customInboxTabs, nextTab],
    });
    setNewTabName("");
    showToast(`Created inbox tab "${nextTab.name}"`, "success");
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      <SettingsGroup title="Inbox Split">
        <SettingsRow
          iconTint="blue"
          iconName="columns-3"
          title="Split the Inbox into tabs"
          right={
            <SettingsToggle
              checked={app.inboxTabsEnabled}
              onChange={(inboxTabsEnabled) =>
                patchSettings("appearance", { inboxTabsEnabled })
              }
            />
          }
        />
        <SettingsRow
          title="Show unread counts on tabs"
          right={
            <SettingsToggle
              checked={app.inboxTabsShowUnreadCounts}
              onChange={(inboxTabsShowUnreadCounts) =>
                patchSettings("appearance", { inboxTabsShowUnreadCounts })
              }
            />
          }
        />
        <SettingsRow
          title='Show combined "All" tab first'
          right={
            <SettingsToggle
              checked={app.inboxTabsShowAllTab}
              onChange={(inboxTabsShowAllTab) =>
                patchSettings("appearance", { inboxTabsShowAllTab })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Default Category Tabs">
        <SettingsRow
          iconTint="blue"
          iconName="columns-3"
          title="Primary"
          description="Personal human mail and security / OTP alerts."
          right={<StatusBadge tone="blue">Always On</StatusBadge>}
        />
        {(
          [
            ["updates", "Updates", "purple", "Notifications, automated updates, and receipts."],
            ["promotions", "Promotions", "pink", "Marketing offers and subscribed newsletters."],
            ["social", "Social", "green", "Social networks and community digests."],
          ] as const
        ).map(([kind, title, tint, desc]) => (
          <SettingsRow
            key={kind}
            iconTint={tint}
            iconName="tag"
            title={title}
            description={desc}
            right={
              <SettingsToggle
                checked={!app.inboxTabsDisabledDefaults.includes(kind)}
                onChange={(v) => toggleDefaultTab(kind, v)}
              />
            }
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title="Your Custom Tabs">
        <SettingsRow
          title="New label-backed tab"
          right={
            <div style={{ display: "flex", gap: 6 }}>
              <SettingsInput
                width={140}
                placeholder="Tab name"
                value={newTabName}
                onChange={(e) => setNewTabName(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && addCustomTab()}
              />
              <SettingsSelect
                width={140}
                value={effectiveLabel}
                options={labels.map((l) => ({ value: l.key, label: l.name }))}
                onChange={setNewTabLabel}
              />
              <SettingsButton variant="accent" size="sm" onClick={addCustomTab}>
                <Plus size={12} />
                <span>Add</span>
              </SettingsButton>
            </div>
          }
        />
        {app.customInboxTabs.map((tab) => (
          <SettingsRow
            key={tab.id}
            iconTint={tab.colorHex}
            iconName="tag"
            title={tab.name}
            description={
              tab.labelKeys.length > 0
                ? `Matches labels: ${tab.labelKeys.join(", ")}`
                : "Custom tab"
            }
            right={
              <SettingsButton
                size="sm"
                variant="ghost"
                aria-label={`Delete tab ${tab.name}`}
                onClick={() => {
                  patchSettings("appearance", {
                    customInboxTabs: app.customInboxTabs.filter((t) => t.id !== tab.id),
                  });
                  showToast(`Deleted inbox tab "${tab.name}"`, "info");
                }}
              >
                <Trash2 size={13} color="#FF453A" />
              </SettingsButton>
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 20. APPEARANCE (THEME + 10 ACCENTS + 5 SURFACES + WCAG FIX + VIBRANCY + SCALES)
// ===========================================================================

const SURFACE_KEYS: Array<{ key: keyof SurfacePalette; label: string; desc: string }> = [
  { key: "frame", label: "Frame", desc: "Outer titlebar & 64px activity rail" },
  { key: "sidebar", label: "Sidebar", desc: "Mailboxes, folders & labels pane" },
  { key: "list", label: "Message List", desc: "Virtualized thread list surface" },
  { key: "reader", label: "Reader", desc: "Thread reader & email card background" },
  { key: "assistant", label: "Assistant", desc: "Ask AI column surface" },
];

const DARK_DEFAULTS: SurfacePalette = {
  frame: "#0A0A0A",
  sidebar: "#111111",
  list: "#1A1A1A",
  reader: "#1A1A1A",
  assistant: "#161616",
};

const LIGHT_DEFAULTS: SurfacePalette = {
  frame: "#F4F4F4",
  sidebar: "#FBFBFB",
  list: "#FFFFFF",
  reader: "#FFFFFF",
  assistant: "#FBFBFB",
};

export const AppearancePanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.appearance;
  const app = settings.appearance;

  const isLightMode =
    app.theme === "light" ||
    (app.theme === "system" &&
      typeof window !== "undefined" &&
      !window.matchMedia("(prefers-color-scheme: dark)").matches);
  const surfaces = isLightMode ? app.surfacesLight : app.surfacesDark;
  const surfaceDefaults = isLightMode ? LIGHT_DEFAULTS : DARK_DEFAULTS;
  const defaultInk = isLightMode ? "#1A1A1A" : "#FFFFFF";

  const setSurfaceColor = (key: keyof SurfacePalette, hex: string) => {
    if (isLightMode) {
      patchSettings("appearance", { surfacesLight: { ...app.surfacesLight, [key]: hex } });
    } else {
      patchSettings("appearance", { surfacesDark: { ...app.surfacesDark, [key]: hex } });
    }
  };

  const setSurfaceInk = (key: keyof SurfacePalette, hex: string) => {
    const mapKey = `${app.theme}:${key}`;
    patchSettings("appearance", {
      surfaceTextOverrides: { ...app.surfaceTextOverrides, [mapKey]: hex },
    });
  };

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      {/* 3-Card Theme Picker */}
      <SettingsGroup title="Theme">
        <div style={{ padding: 14, display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 10 }}>
          {(
            [
              { id: "dark" as ColorTheme, label: "Dark", bg: "#141416", bar: "#262628" },
              { id: "light" as ColorTheme, label: "Light", bg: "#F4F4F7", bar: "#FFFFFF" },
              { id: "system" as ColorTheme, label: "Auto (System)", bg: "linear-gradient(135deg, #141416 50%, #F4F4F7 50%)", bar: "#636366" },
            ] as const
          ).map((t) => {
            const active = app.theme === t.id;
            return (
              <button
                key={t.id}
                type="button"
                onClick={() => patchSettings("appearance", { theme: t.id })}
                style={{
                  padding: 10,
                  borderRadius: 10,
                  cursor: "pointer",
                  border: active
                    ? "1.5px solid var(--accent, #0A84FF)"
                    : "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  background: active
                    ? "rgba(10,132,255,0.12)"
                    : "var(--fill-hover, rgba(255,255,255,0.03))",
                  color: "var(--text-primary)",
                  display: "flex",
                  flexDirection: "column",
                  alignItems: "center",
                  gap: 8,
                }}
              >
                <div
                  style={{
                    width: "100%",
                    height: 44,
                    borderRadius: 7,
                    background: t.bg,
                    border: "1px solid var(--border-separator, rgba(255,255,255,0.1))",
                    position: "relative",
                    overflow: "hidden",
                  }}
                >
                  <div
                    style={{
                      position: "absolute",
                      top: 6,
                      left: 6,
                      width: 24,
                      height: 30,
                      borderRadius: 4,
                      background: t.bar,
                      opacity: 0.85,
                    }}
                  />
                </div>
                <span style={{ fontSize: 12.5, fontWeight: 600 }}>{t.label}</span>
              </button>
            );
          })}
        </div>

        {/* 10 AppAccent Swatches */}
        <SettingsRow
          iconTint="indigo"
          icon={<Palette size={14} color="#FFF" />}
          title="Accent Color"
          description="10 presets including Windows Multicolour accent and Custom hex."
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
              {APP_ACCENT_PRESETS.map((preset) => {
                const selected = app.accent === preset.id;
                const fill =
                  preset.id === "multicolour"
                    ? "conic-gradient(#0A84FF, #BF5AF2, #FF375F, #FF9F0A, #30D158, #0A84FF)"
                    : preset.id === "custom"
                    ? app.customAccentHex
                    : preset.hex ?? "#0A84FF";
                return (
                  <button
                    key={preset.id}
                    type="button"
                    title={preset.label}
                    aria-label={preset.label}
                    onClick={() => patchSettings("appearance", { accent: preset.id as AppAccent })}
                    style={{
                      width: 20,
                      height: 20,
                      borderRadius: "50%",
                      background: fill,
                      border: "none",
                      boxShadow: selected
                        ? "0 0 0 2px var(--surface-settings-card-solid, #1C1C1E), 0 0 0 3.5px var(--accent, #0A84FF)"
                        : "inset 0 0 0 1px rgba(0,0,0,0.12)",
                      cursor: "pointer",
                      padding: 0,
                    }}
                  />
                );
              })}
              {app.accent === "custom" && (
                <input
                  type="color"
                  aria-label="Custom accent color"
                  value={app.customAccentHex}
                  onChange={(e) =>
                    patchSettings("appearance", { customAccentHex: e.target.value })
                  }
                  style={{ width: 24, height: 24, border: "none", background: "transparent", cursor: "pointer" }}
                />
              )}
            </div>
          }
        />

        {/* Windows 11 Vibrancy */}
        <SettingsRow
          title="Windows 11 Backdrop Vibrancy"
          description="Default opaque calibrated surfaces have zero DWM blur GPU overhead; optionally enable Mica or Acrylic."
          right={
            <SettingsSelect<VibrancyMaterial>
              width={162}
              value={app.useVibrancy ? app.vibrancyMaterial : "none"}
              options={[
                { value: "none", label: "Opaque Flat (Default)" },
                { value: "mica", label: "Windows 11 Mica" },
                { value: "mica_alt", label: "Mica Alt" },
                { value: "acrylic", label: "Acrylic Blur" },
              ]}
              onChange={(v) => {
                patchSettings("appearance", {
                  useVibrancy: v !== "none",
                  vibrancyMaterial: v,
                });
                showToast(
                  v === "none" ? "Switched to opaque flat surfaces" : `Enabled ${v.replace("_", " ")} backdrop`,
                  "success"
                );
              }}
            />
          }
        />
      </SettingsGroup>

      {/* 5 Per-Surface Custom Hex Pickers + Automatic WCAG Contrast Audit & 1-Click Fix */}
      <SettingsGroup
        title={`5 Calibrated Surface Colors (${isLightMode ? "Light" : "Dark"})`}
        headerRight={
          <SettingsButton
            size="sm"
            onClick={() => {
              patchSettings("appearance", {
                surfacesDark: DARK_DEFAULTS,
                surfacesLight: LIGHT_DEFAULTS,
                surfaceTextOverrides: {},
              });
              showToast("Restored calibrated default surfaces", "info");
            }}
          >
            Reset Surfaces
          </SettingsButton>
        }
        footnote="Poolb Mail checks WCAG AA contrast (4.5:1) live and flags hard-to-read combinations with a 1-click Fix."
      >
        {SURFACE_KEYS.map(({ key, label, desc }) => {
          const bgHex = surfaces[key];
          const inkKey = `${app.theme}:${key}`;
          const inkHex = app.surfaceTextOverrides[inkKey] ?? defaultInk;
          const ratio = contrastRatio(inkHex, bgHex);
          const hardToRead = isHardToRead(inkHex, bgHex);

          return (
            <SettingsRow
              key={key}
              title={
                <span style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <span>{label}</span>
                  <span
                    style={{
                      padding: "1px 7px",
                      borderRadius: 5,
                      fontSize: 11,
                      fontWeight: 600,
                      background: bgHex,
                      color: inkHex,
                      border: "1px solid rgba(255,255,255,0.14)",
                    }}
                  >
                    Aa · {ratio.toFixed(1)}:1
                  </span>
                  {hardToRead && (
                    <span
                      style={{
                        fontSize: 11,
                        fontWeight: 600,
                        color: "color-mix(in srgb, #FF9F0A 65%, var(--text-primary, #FFFFFF))",
                      }}
                    >
                      Hard to read
                    </span>
                  )}
                </span>
              }
              description={desc}
              right={
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  {hardToRead && (
                    <SettingsButton
                      size="sm"
                      variant="accent"
                      onClick={() => {
                        const fixed = makeReadableInk(bgHex, inkHex);
                        setSurfaceInk(key, fixed);
                        showToast(`Adjusted ${label} ink to ${fixed} (WCAG AA pass)`, "success");
                      }}
                    >
                      <Wand2 size={12} />
                      <span>Fix</span>
                    </SettingsButton>
                  )}
                  <input
                    type="color"
                    title={`${label} background`}
                    value={bgHex}
                    onChange={(e) => setSurfaceColor(key, e.target.value.toUpperCase())}
                    style={{ width: 24, height: 24, border: "none", background: "transparent", cursor: "pointer" }}
                  />
                  <input
                    type="color"
                    title={`${label} text color`}
                    value={inkHex}
                    onChange={(e) => setSurfaceInk(key, e.target.value.toUpperCase())}
                    style={{ width: 24, height: 24, border: "none", background: "transparent", cursor: "pointer" }}
                  />
                  {bgHex !== surfaceDefaults[key] && (
                    <SettingsButton
                      size="sm"
                      variant="ghost"
                      onClick={() => setSurfaceColor(key, surfaceDefaults[key])}
                    >
                      Reset
                    </SettingsButton>
                  )}
                </div>
              }
            />
          );
        })}
      </SettingsGroup>

      {/* Quick Scale & Density Controls */}
      <SettingsGroup title="Scale & Density">
        <SettingsRow
          title="App Zoom"
          description="Scales all chrome, spacing, and icons (Ctrl+= / Ctrl+- / Ctrl+0)."
          right={
            <SettingsSlider
              value={app.zoom}
              min={0.8}
              max={1.6}
              step={0.05}
              onChange={(zoom) => patchSettings("appearance", { zoom })}
            />
          }
        />
        <SettingsRow
          title="UI Text Scale"
          right={
            <SettingsSlider
              value={app.textScale}
              min={0.8}
              max={1.6}
              step={0.05}
              onChange={(textScale) => patchSettings("appearance", { textScale })}
            />
          }
        />
        <SettingsRow
          title="Email Body Scale"
          right={
            <SettingsSlider
              value={app.emailScale}
              min={0.8}
              max={2.0}
              step={0.05}
              onChange={(emailScale) => patchSettings("appearance", { emailScale })}
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 21. FONT
// ===========================================================================

export const FontPanel: React.FC = () => {
  const { settings, patchSettings } = useSettingsCtx();
  const meta = SECTION_BY_ID.font;
  const app = settings.appearance;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      <SettingsGroup title="Application Typeface (8 Fonts)">
        {APP_FONT_CHOICES.map((f) => {
          const active = app.font === f.id;
          return (
            <SettingsRow
              key={f.id}
              onClick={() => patchSettings("appearance", { font: f.id as AppFontChoice })}
              title={
                <span style={{ fontFamily: f.family, fontSize: 14 }}>{f.label}</span>
              }
              description={
                <span style={{ fontFamily: f.family }}>{f.sample}</span>
              }
              right={
                active ? (
                  <span
                    style={{
                      width: 20,
                      height: 20,
                      borderRadius: "50%",
                      background: "var(--accent, #0A84FF)",
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "center",
                    }}
                  >
                    <Check size={12} color="#FFF" />
                  </span>
                ) : null
              }
            />
          );
        })}
      </SettingsGroup>

      <SettingsGroup title="Independent Scale Sliders">
        <SettingsRow
          iconTint="gray"
          icon={<Type size={14} color="#FFF" />}
          title="Zoom (80% – 160%)"
          right={
            <SettingsSlider
              value={app.zoom}
              min={0.8}
              max={1.6}
              step={0.05}
              onChange={(zoom) => patchSettings("appearance", { zoom })}
            />
          }
        />
        <SettingsRow
          title="Text Size (80% – 160%)"
          right={
            <SettingsSlider
              value={app.textScale}
              min={0.8}
              max={1.6}
              step={0.05}
              onChange={(textScale) => patchSettings("appearance", { textScale })}
            />
          }
        />
        <SettingsRow
          title="Email Text Size (80% – 200%)"
          right={
            <SettingsSlider
              value={app.emailScale}
              min={0.8}
              max={2.0}
              step={0.05}
              onChange={(emailScale) => patchSettings("appearance", { emailScale })}
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 22. APP ICON
// ===========================================================================

export const AppIconPanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.app_icon;
  const app = settings.appearance;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={app.showsSettingsHeader}
      />

      <SettingsGroup
        title="Poolb Mail Taskbar Icon (9 Variants)"
        headerRight={
          <SettingsButton
            size="sm"
            onClick={() => {
              patchSettings("appearance", { appIcon: "classic" });
              showToast("Restored Classic Poolb Mail icon", "info");
            }}
          >
            Restore Default
          </SettingsButton>
        }
      >
        <div
          style={{
            padding: 14,
            display: "grid",
            gridTemplateColumns: "repeat(3, 1fr)",
            gap: 10,
          }}
        >
          {APP_ICON_VARIANTS.map((variant) => {
            const selected = app.appIcon === variant.id;
            return (
              <button
                key={variant.id}
                type="button"
                onClick={() => {
                  patchSettings("appearance", { appIcon: variant.id as AppIconVariant });
                  showToast(`Taskbar icon switched to ${variant.label}`, "success");
                }}
                style={{
                  padding: "12px 10px",
                  borderRadius: 11,
                  cursor: "pointer",
                  border: selected
                    ? "1.5px solid var(--accent, #0A84FF)"
                    : "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  background: selected
                    ? "rgba(10,132,255,0.12)"
                    : "var(--fill-hover, rgba(255,255,255,0.03))",
                  color: "var(--text-primary)",
                  display: "flex",
                  flexDirection: "column",
                  alignItems: "center",
                  gap: 8,
                }}
              >
                <div
                  style={{
                    width: 50,
                    height: 50,
                    borderRadius: 13,
                    background: variant.bg,
                    border: `1.5px solid ${variant.border}`,
                    boxShadow: "0 6px 16px rgba(0,0,0,0.32)",
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "center",
                  }}
                >
                  <PoolbMonogram size={30} color={variant.fg} />
                </div>
                <div style={{ textAlign: "center" }}>
                  <div style={{ fontSize: 12.5, fontWeight: 600 }}>{variant.label}</div>
                  <div style={{ fontSize: 11, color: "var(--text-secondary)" }}>
                    {variant.detail}
                  </div>
                </div>
              </button>
            );
          })}
        </div>
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 23. READING
// ===========================================================================

export const ReadingPanel: React.FC = () => {
  const { settings, patchSettings } = useSettingsCtx();
  const meta = SECTION_BY_ID.reading;
  const r = settings.reading;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Email Display & Dark Mode">
        <SettingsRow
          iconTint="blue"
          icon={<BookOpen size={14} color="#FFF" />}
          title="Dark mode for emails (OKLab Transform)"
          description="Perceptually inverts bright HTML email backgrounds while preserving photos, logos, and WCAG contrast."
          right={
            <SettingsToggle
              checked={r.darkModeForEmails}
              onChange={(darkModeForEmails) =>
                patchSettings("reading", { darkModeForEmails })
              }
            />
          }
        />
        <SettingsRow
          title="Email Alignment"
          right={
            <SettingsSelect<ReaderAlignment>
              width={150}
              value={r.readerAlignment}
              options={[
                { value: "left", label: "Left Aligned" },
                { value: "center", label: "Centered" },
              ]}
              onChange={(readerAlignment) =>
                patchSettings("reading", { readerAlignment })
              }
            />
          }
        />
        <SettingsRow
          title="Message preview lines"
          right={
            <SettingsSelect
              width={150}
              value={String(r.previewLines)}
              options={[
                { value: "0", label: "None" },
                { value: "1", label: "1 Line" },
                { value: "2", label: "2 Lines" },
                { value: "3", label: "3 Lines" },
                { value: "4", label: "4 Lines" },
              ]}
              onChange={(v) => patchSettings("reading", { previewLines: Number(v) })}
            />
          }
        />
        <SettingsRow
          title="Show sender avatars & pictures"
          right={
            <SettingsToggle
              checked={r.showSenderPictures}
              onChange={(showSenderPictures) =>
                patchSettings("reading", { showSenderPictures })
              }
            />
          }
        />
        <SettingsRow
          title="Tint unread message rows"
          description="Applies a subtle accent highlight (11% dark / 7% light) to unread threads."
          right={
            <SettingsToggle
              checked={r.unreadRowTint}
              onChange={(unreadRowTint) => patchSettings("reading", { unreadRowTint })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Threading & Reading Behavior">
        <SettingsRow
          title="Group conversations"
          description="Combine replies into threaded conversations."
          right={
            <SettingsToggle
              checked={r.groupConversations}
              onChange={(groupConversations) =>
                patchSettings("reading", { groupConversations })
              }
            />
          }
        />
        <SettingsRow
          title="Newest email first in thread"
          right={
            <SettingsToggle
              checked={r.newestEmailFirst}
              onChange={(newestEmailFirst) =>
                patchSettings("reading", { newestEmailFirst })
              }
            />
          }
        />
        <SettingsRow
          title="Mark as read delay"
          right={
            <SettingsSelect<MarkAsReadDelay>
              width={160}
              value={r.markAsReadDelay}
              options={[
                { value: "immediately", label: "Immediately" },
                { value: "one_sec", label: "After 1 second" },
                { value: "three_secs", label: "After 3 seconds" },
                { value: "five_secs", label: "After 5 seconds" },
                { value: "manual", label: "Manually only" },
              ]}
              onChange={(markAsReadDelay) =>
                patchSettings("reading", { markAsReadDelay })
              }
            />
          }
        />
        <SettingsRow
          title="After removing or archiving a message"
          right={
            <SettingsSelect<AfterRemoveAction>
              width={160}
              value={r.afterRemovingMessage}
              options={[
                { value: "next", label: "Open Next" },
                { value: "previous", label: "Open Previous" },
                { value: "back_to_list", label: "Back to List" },
              ]}
              onChange={(afterRemovingMessage) =>
                patchSettings("reading", { afterRemovingMessage })
              }
            />
          }
        />
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 24. COMPOSING
// ===========================================================================

export const ComposingPanel: React.FC = () => {
  const { settings, patchSettings, accounts } = useSettingsCtx();
  const meta = SECTION_BY_ID.composing;
  const c = settings.composing;
  const [keywordsDraft, setKeywordsDraft] = useState(c.attachmentKeywords.join(", "));

  useEffect(() => {
    setKeywordsDraft(c.attachmentKeywords.join(", "));
  }, [c.attachmentKeywords]);

  const commitKeywords = () => {
    const parsed = keywordsDraft
      .split(",")
      .map((w) => w.trim())
      .filter(Boolean);
    patchSettings("composing", { attachmentKeywords: parsed });
    setKeywordsDraft(parsed.join(", "));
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

      <SettingsGroup title="Drafting & Replies">
        <SettingsRow
          iconTint="green"
          icon={<PenLine size={14} color="#FFF" />}
          title="Default account for new emails"
          right={
            <SettingsSelect
              width={190}
              value={c.defaultAccountId ?? ""}
              options={[
                { value: "", label: "Last Used Account" },
                ...accounts.map((a) => ({
                  value: a.id,
                  label: a.accountName || a.email,
                })),
              ]}
              onChange={(v) =>
                patchSettings("composing", { defaultAccountId: v || null })
              }
            />
          }
        />
        <SettingsRow
          title="Open replies in"
          right={
            <SettingsSelect<ReplyOpenMode>
              width={170}
              value={c.replyOpenMode}
              options={[
                { value: "inline_below", label: "Below the Email" },
                { value: "separate_window", label: "Separate Window" },
              ]}
              onChange={(replyOpenMode) => patchSettings("composing", { replyOpenMode })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Sending Safeguards">
        <SettingsRow
          title="Undo Send delay"
          description="Hold outgoing mail in the durable Outbox so you can cancel before SMTP dispatch."
          right={
            <SettingsSelect
              width={145}
              value={String(c.undoSendSecs)}
              options={[
                { value: "0", label: "Off" },
                { value: "5", label: "5 seconds" },
                { value: "10", label: "10 seconds" },
                { value: "20", label: "20 seconds" },
                { value: "30", label: "30 seconds" },
              ]}
              onChange={(v) => patchSettings("composing", { undoSendSecs: Number(v) })}
            />
          }
        />
        <SettingsRow
          title="Remind me of forgotten attachments"
          description="Warns before sending if your message mentions a file without anything attached."
          right={
            <SettingsToggle
              checked={c.remindForgottenAttachments}
              onChange={(remindForgottenAttachments) =>
                patchSettings("composing", { remindForgottenAttachments })
              }
            />
          }
        />
        {c.remindForgottenAttachments && (
          <SettingsRow
            title="Attachment trigger keywords"
            description="Comma-separated words checked in the compose body."
            right={
              <SettingsInput
                width={250}
                value={keywordsDraft}
                onChange={(e) => setKeywordsDraft(e.target.value)}
                onBlur={commitKeywords}
                onKeyDown={(e) => e.key === "Enter" && commitKeywords()}
              />
            }
          />
        )}
      </SettingsGroup>

      <SettingsGroup title="Follow-Up Nudges">
        <SettingsRow
          title="Remind me to follow up"
          description='Places unanswered sent questions into "Waiting for Reply".'
          right={
            <SettingsToggle
              checked={c.remindFollowUps}
              onChange={(remindFollowUps) => patchSettings("composing", { remindFollowUps })}
            />
          }
        />
        {c.remindFollowUps && (
          <SettingsRow
            title="Follow-up delay"
            right={
              <SettingsSelect
                width={140}
                value={String(c.followUpDays)}
                options={[
                  { value: "2", label: "2 days" },
                  { value: "3", label: "3 days" },
                  { value: "5", label: "5 days" },
                  { value: "7", label: "7 days" },
                ]}
                onChange={(v) => patchSettings("composing", { followUpDays: Number(v) })}
              />
            }
          />
        )}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 25. SIGNATURES
// ===========================================================================

export const SignaturesPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    signatures,
    saveSignature,
    deleteSignature,
    accounts,
    updateAccount,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.signatures;

  const [selectedId, setSelectedId] = useState<string>(signatures[0]?.id ?? "");
  const [htmlMode, setHtmlMode] = useState(false);
  const [showOnWhite, setShowOnWhite] = useState(false);

  const activeSig =
    signatures.find((s) => s.id === selectedId) ?? signatures[0] ?? null;

  const createSignature = () => {
    const next: SavedSignature = {
      id: `sig-${Date.now()}`,
      accountId: accounts[0]?.id ?? null,
      name: `Signature ${signatures.length + 1}`,
      pieces: [],
      html: "<p>Best,<br/>Your Name</p>",
      plainText: "Best,\nYour Name",
      includeSeparator: settings.composing.signatureSeparatorDashes,
      updatedAt: Date.now(),
    };
    saveSignature(next);
    setSelectedId(next.id);
    showToast("Created new signature", "success");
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

      <SettingsCard>
        <SettingsRow
          iconTint="brown"
          iconName="signature"
          title='Put a "-- " line above the signature'
          description="Standard RFC 3676 signature delimiter."
          right={
            <SettingsToggle
              checked={settings.composing.signatureSeparatorDashes}
              onChange={(signatureSeparatorDashes) =>
                patchSettings("composing", { signatureSeparatorDashes })
              }
            />
          }
        />
      </SettingsCard>

      <SettingsGroup
        title={`Signatures (${signatures.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={createSignature}>
            <Plus size={12} />
            <span>Add Signature</span>
          </SettingsButton>
        }
      >
        <div style={{ display: "grid", gridTemplateColumns: "180px 1fr", minHeight: 240 }}>
          {/* List */}
          <div
            style={{
              borderRight: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
              padding: 8,
              display: "flex",
              flexDirection: "column",
              gap: 4,
            }}
          >
            {signatures.length === 0 ? (
              <div style={{ padding: 12, fontSize: 12, color: "var(--text-secondary)" }}>
                No signatures yet.
              </div>
            ) : (
              signatures.map((sig) => (
                <button
                  key={sig.id}
                  type="button"
                  onClick={() => setSelectedId(sig.id)}
                  style={{
                    textAlign: "left",
                    padding: "7px 9px",
                    borderRadius: 7,
                    border: "none",
                    cursor: "pointer",
                    background:
                      activeSig?.id === sig.id
                        ? "var(--accent, #0A84FF)"
                        : "transparent",
                    color: activeSig?.id === sig.id ? "#FFF" : "var(--text-primary)",
                    fontSize: 12.5,
                    fontWeight: activeSig?.id === sig.id ? 600 : 400,
                  }}
                >
                  {sig.name}
                </button>
              ))
            )}
          </div>

          {/* Editor */}
          <div style={{ padding: 12, display: "flex", flexDirection: "column", gap: 10 }}>
            {activeSig ? (
              <>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <SettingsInput
                    value={activeSig.name}
                    onChange={(e) =>
                      saveSignature({ ...activeSig, name: e.target.value, updatedAt: Date.now() })
                    }
                    placeholder="Signature name"
                  />
                  <SettingsButton size="sm" onClick={() => setHtmlMode((v) => !v)}>
                    {htmlMode ? "Plain Text" : "HTML"}
                  </SettingsButton>
                  <SettingsButton size="sm" onClick={() => setShowOnWhite((v) => !v)}>
                    {showOnWhite ? "Dark Bg" : "Show on White"}
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete signature ${activeSig.name}`}
                    onClick={() => {
                      deleteSignature(activeSig.id);
                      setSelectedId(signatures.find((s) => s.id !== activeSig.id)?.id ?? "");
                      showToast("Deleted signature", "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                </div>
                <SettingsTextArea
                  rows={6}
                  style={{
                    fontFamily: htmlMode ? "var(--font-mono)" : "var(--font-sans)",
                    background: showOnWhite ? "#FFFFFF" : "var(--surface-input, rgba(0,0,0,0.22))",
                    color: showOnWhite ? "#1A1A1A" : "var(--text-primary)",
                  }}
                  value={htmlMode ? activeSig.html : activeSig.plainText}
                  onChange={(e) => {
                    const val = e.target.value;
                    saveSignature({
                      ...activeSig,
                      html: htmlMode ? val : val.replace(/\n/g, "<br/>"),
                      plainText: htmlMode ? activeSig.plainText : val,
                      updatedAt: Date.now(),
                    });
                  }}
                />
              </>
            ) : (
              <div style={{ fontSize: 12.5, color: "var(--text-secondary)", padding: 14 }}>
                Click &ldquo;Add Signature&rdquo; to create your first signature.
              </div>
            )}
          </div>
        </div>
      </SettingsGroup>

      {accounts.length > 0 && (
        <SettingsGroup title="Per-Account Default Signatures">
          {accounts.map((acc) => (
            <SettingsRow
              key={acc.id}
              title={acc.accountName || acc.email}
              description={acc.email}
              right={
                <SettingsSelect
                  width={165}
                  value={acc.signatureId ?? ""}
                  options={[
                    { value: "", label: "None" },
                    ...signatures.map((s) => ({ value: s.id, label: s.name })),
                  ]}
                  onChange={(v) => updateAccount(acc.id, { signatureId: v || null })}
                />
              }
            />
          ))}
        </SettingsGroup>
      )}
    </>
  );
};

// ===========================================================================
// 26. TEMPLATES
// ===========================================================================

export const TemplatesPanel: React.FC = () => {
  const { settings, templates, saveTemplate, deleteTemplate, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.templates;

  const [query, setQuery] = useState("");
  const [selectedId, setSelectedId] = useState<string>(templates[0]?.id ?? "");

  const filtered = templates.filter(
    (t) =>
      !query.trim() ||
      t.name.toLowerCase().includes(query.toLowerCase()) ||
      t.subject.toLowerCase().includes(query.toLowerCase())
  );
  const activeTpl =
    templates.find((t) => t.id === selectedId) ?? filtered[0] ?? null;

  const createTemplate = () => {
    const next: EmailTemplate = {
      id: `tpl-${Date.now()}`,
      name: `Template ${templates.length + 1}`,
      to: [],
      cc: [],
      bcc: [],
      subject: "Following up on {{topic}}",
      htmlBody: "",
      plainBody: "Hi {{first_name}},\n\nChecking in regarding {{topic}}.\n\nBest,",
      attachments: [],
      fromAccountId: null,
      fromAliasId: null,
      sortOrder: templates.length,
      lastUsedAt: null,
      updatedAt: Date.now(),
    };
    saveTemplate(next);
    setSelectedId(next.id);
    showToast("Created new email template", "success");
  };

  const insertVar = (token: string) => {
    if (!activeTpl) return;
    saveTemplate({
      ...activeTpl,
      plainBody: `${activeTpl.plainBody}${activeTpl.plainBody.endsWith(" ") || !activeTpl.plainBody ? "" : " "}{{${token}}}`,
      updatedAt: Date.now(),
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

      <SettingsGroup
        title={`Templates (${templates.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={createTemplate}>
            <Plus size={12} />
            <span>Add Template</span>
          </SettingsButton>
        }
        footnote="Use {{variable}} placeholders to prompt for quick fill-in when inserting a template in Compose."
      >
        <div style={{ display: "grid", gridTemplateColumns: "200px 1fr", minHeight: 280 }}>
          <div
            style={{
              borderRight: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
              padding: 8,
              display: "flex",
              flexDirection: "column",
              gap: 6,
            }}
          >
            <SettingsInput
              placeholder="Search templates…"
              value={query}
              onChange={(e) => setQuery(e.target.value)}
              style={{ height: 28, fontSize: 12 }}
            />
            {filtered.length === 0 ? (
              <div style={{ padding: "12px 6px", fontSize: 12, color: "var(--text-secondary)" }}>
                No matching templates.
              </div>
            ) : (
              filtered.map((tpl) => (
                <button
                  key={tpl.id}
                  type="button"
                  onClick={() => setSelectedId(tpl.id)}
                  style={{
                    textAlign: "left",
                    padding: "7px 9px",
                    borderRadius: 7,
                    border: "none",
                    cursor: "pointer",
                    background:
                      activeTpl?.id === tpl.id
                        ? "var(--accent, #0A84FF)"
                        : "transparent",
                    color: activeTpl?.id === tpl.id ? "#FFF" : "var(--text-primary)",
                    fontSize: 12.5,
                    fontWeight: activeTpl?.id === tpl.id ? 600 : 400,
                  }}
                >
                  <div style={{ overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {tpl.name}
                  </div>
                  <div style={{ fontSize: 11, opacity: 0.65, overflow: "hidden", textOverflow: "ellipsis", whiteSpace: "nowrap" }}>
                    {tpl.subject || "No subject"}
                  </div>
                </button>
              ))
            )}
          </div>

          <div style={{ padding: 12, display: "flex", flexDirection: "column", gap: 10 }}>
            {activeTpl ? (
              <>
                <div style={{ display: "flex", gap: 8 }}>
                  <SettingsInput
                    value={activeTpl.name}
                    placeholder="Template name"
                    onChange={(e) =>
                      saveTemplate({ ...activeTpl, name: e.target.value, updatedAt: Date.now() })
                    }
                  />
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete template ${activeTpl.name}`}
                    onClick={() => {
                      deleteTemplate(activeTpl.id);
                      setSelectedId(templates.find((t) => t.id !== activeTpl.id)?.id ?? "");
                      showToast("Deleted template", "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                </div>
                <SettingsInput
                  value={activeTpl.subject}
                  placeholder="Subject line (supports {{variables}})"
                  onChange={(e) =>
                    saveTemplate({ ...activeTpl, subject: e.target.value, updatedAt: Date.now() })
                  }
                />
                <div style={{ display: "flex", alignItems: "center", gap: 5, flexWrap: "wrap" }}>
                  <span style={{ fontSize: 11, opacity: 0.6 }}>Insert variable:</span>
                  {["first_name", "company", "date", "topic", "link"].map((v) => (
                    <SettingsButton key={v} size="sm" onClick={() => insertVar(v)}>
                      {`{{${v}}}`}
                    </SettingsButton>
                  ))}
                </div>
                <SettingsTextArea
                  rows={6}
                  value={activeTpl.plainBody}
                  onChange={(e) =>
                    saveTemplate({
                      ...activeTpl,
                      plainBody: e.target.value,
                      htmlBody: e.target.value.replace(/\n/g, "<br/>"),
                      updatedAt: Date.now(),
                    })
                  }
                />
              </>
            ) : (
              <div style={{ padding: 14, fontSize: 12.5, color: "var(--text-secondary)" }}>
                Create a reusable template with {"{{variables}}"} to speed up recurring emails.
              </div>
            )}
          </div>
        </div>
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 27. TRANSLATION
// ===========================================================================

export const TranslationPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    languagePacks,
    downloadLanguagePack,
    removeLanguagePack,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.translation;
  const tr = settings.translation;

  const downloaded = languagePacks.filter((p) => p.downloaded);
  const available = languagePacks.filter((p) => !p.downloaded);

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Translation Engine">
        <SettingsRow
          iconTint="blue"
          icon={<Languages size={14} color="#FFF" />}
          title="Your Language (Default Target)"
          description="Incoming emails in other languages are auto-detected locally and translated into this language."
          right={
            <SettingsSelect
              width={165}
              value={tr.targetLanguage}
              options={[
                { value: "en", label: "English" },
                { value: "es", label: "Spanish" },
                { value: "fr", label: "French" },
                { value: "de", label: "German" },
                { value: "it", label: "Italian" },
                { value: "pt", label: "Portuguese" },
                { value: "ja", label: "Japanese" },
                { value: "ko", label: "Korean" },
                { value: "zh-Hans", label: "Chinese (Simplified)" },
                { value: "pl", label: "Polish" },
              ]}
              onChange={(targetLanguage) =>
                patchSettings("translation", { targetLanguage })
              }
            />
          }
        />
        <SettingsRow
          iconTint="purple"
          icon={<Sparkles size={14} color="#FFF" />}
          title="AI translation fallback"
          description="When an offline Mozilla Bergamot language pair is unavailable, optionally fall back to your configured AI provider."
          right={
            <SettingsToggle
              checked={tr.allowAiFallback}
              onChange={(allowAiFallback) =>
                patchSettings("translation", { allowAiFallback })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title={`Downloaded Offline Bergamot Packs (${downloaded.length})`}
        footnote="All Mozilla Bergamot neural models are SHA-256 verified and run 100% offline with zero network calls."
      >
        {downloaded.length === 0 ? (
          <SettingsRow
            title="No offline language packs installed"
            description="Download a pack below for instant offline neural translation."
          />
        ) : (
          downloaded.map((pack) => (
            <SettingsRow
              key={pack.code}
              title={pack.name}
              description={`v${pack.version} · ${formatBytes(pack.sizeBytes)} · Offline Ready`}
              right={
                <SettingsButton
                  size="sm"
                  onClick={() => removeLanguagePack(pack.code)}
                >
                  Remove
                </SettingsButton>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsGroup title="More Languages">
        {available.map((pack) => (
          <SettingsRow
            key={pack.code}
            title={pack.name}
            description={
              pack.downloading
                ? `Downloading & verifying SHA-256… ${pack.progressPercent ?? 0}%`
                : `v${pack.version} · ${formatBytes(pack.sizeBytes)}`
            }
            right={
              pack.downloading ? (
                <StatusBadge tone="blue">{`${pack.progressPercent ?? 0}%`}</StatusBadge>
              ) : (
                <SettingsButton
                  size="sm"
                  onClick={() => downloadLanguagePack(pack.code)}
                >
                  <Download size={12} />
                  <span>Download</span>
                </SettingsButton>
              )
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};
