import React, { useMemo, useState } from "react";
import { ChevronDown, ChevronRight, Search, X } from "lucide-react";
import { SETTINGS_GROUPS, SETTINGS_SECTIONS, searchSettingsSections } from "./registry";
import { SquircleIcon } from "./SettingsControls";
import { useSettingsCtx } from "./SettingsContext";
import { getInitials, hashAccountColor, type SettingsSectionId } from "./types";

export interface SettingsSidebarProps {
  searchQuery: string;
  onSearchChange: (q: string) => void;
  width?: number;
}

export const SettingsSidebar: React.FC<SettingsSidebarProps> = ({
  searchQuery,
  onSearchChange,
  width = 252,
}) => {
  const { activeSection, activeAccountId, navigate, accounts } = useSettingsCtx();
  const [accountsExpanded, setAccountsExpanded] = useState(true);
  const [hoveredKey, setHoveredKey] = useState<string | null>(null);

  const searchHits = useMemo(() => searchSettingsSections(searchQuery), [searchQuery]);
  const isSearching = searchQuery.trim().length > 0;

  return (
    <aside
      aria-label="Settings navigation"
      style={{
        width,
        minWidth: width,
        display: "flex",
        flexDirection: "column",
        borderRadius: 10,
        background: "var(--surface-settings-sidebar, #262628)",
        border: "1px solid var(--border-separator, rgba(255,255,255,0.06))",
        margin: "10px 0 10px 10px",
        overflow: "hidden",
        userSelect: "none",
      }}
    >
      {/* Top rounded Search input (exact match to screenshots) */}
      <div style={{ padding: "10px 10px 8px" }}>
        <div
          style={{
            position: "relative",
            display: "flex",
            alignItems: "center",
          }}
        >
          <Search
            size={14}
            style={{
              position: "absolute",
              left: 10,
              color: "var(--text-secondary, rgba(255,255,255,0.45))",
              pointerEvents: "none",
            }}
          />
          <input
            type="text"
            value={searchQuery}
            onChange={(e) => onSearchChange(e.target.value)}
            placeholder="Search"
            aria-label="Search settings"
            style={{
              width: "100%",
              height: 30,
              padding: "0 28px 0 30px",
              borderRadius: 8,
              border: "1px solid var(--border-separator, rgba(255,255,255,0.06))",
              background: "var(--fill-pill, rgba(255,255,255,0.07))",
              color: "var(--text-primary, #FFFFFF)",
              fontSize: 12.5,
              outline: "none",
              boxSizing: "border-box",
            }}
          />
          {searchQuery && (
            <button
              type="button"
              aria-label="Clear search"
              onClick={() => onSearchChange("")}
              style={{
                position: "absolute",
                right: 6,
                width: 18,
                height: 18,
                borderRadius: 9,
                border: "none",
                background: "var(--fill-pill-hover, rgba(255,255,255,0.14))",
                color: "var(--text-primary, #FFFFFF)",
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                cursor: "pointer",
                padding: 0,
              }}
            >
              <X size={11} />
            </button>
          )}
        </div>
      </div>

      {/* Scrollable section list */}
      <div
        style={{
          flex: 1,
          overflowY: "auto",
          padding: "2px 8px 12px",
          display: "flex",
          flexDirection: "column",
        }}
      >
        {isSearching ? (
          searchHits.length === 0 ? (
            <div
              style={{
                padding: "28px 12px",
                textAlign: "center",
                fontSize: 12.5,
                color: "var(--text-secondary, rgba(255,255,255,0.5))",
              }}
            >
              No settings match &ldquo;{searchQuery}&rdquo;
            </div>
          ) : (
            <div style={{ display: "flex", flexDirection: "column", gap: 2 }}>
              {searchHits.map(({ section, matchedControls }) => {
                const isSelected = activeSection === section.id && !activeAccountId;
                const rowKey = `hit-${section.id}`;
                return (
                  <button
                    key={section.id}
                    type="button"
                    aria-current={isSelected ? "page" : undefined}
                    className="press-scale"
                    onClick={() => navigate(section.id)}
                    onMouseEnter={() => setHoveredKey(rowKey)}
                    onMouseLeave={() => setHoveredKey(null)}
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      alignItems: "stretch",
                      gap: 2,
                      padding: "6px 8px",
                      borderRadius: 7,
                      border: "none",
                      textAlign: "left",
                      cursor: "pointer",
                      background: isSelected
                        ? "var(--accent, #0A84FF)"
                        : hoveredKey === rowKey
                        ? "var(--fill-hover, rgba(255,255,255,0.06))"
                        : "transparent",
                      color: isSelected
                        ? "#FFFFFF"
                        : "var(--text-primary, rgba(255,255,255,0.92))",
                      transition: "background 120ms ease, transform 90ms ease",
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 9 }}>
                      <SquircleIcon
                        tint={section.tint}
                        size="sidebar"
                        iconName={section.iconName}
                      />
                      <span
                        style={{
                          fontSize: 13,
                          fontWeight: isSelected ? 600 : 500,
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {section.title}
                      </span>
                    </div>
                    {matchedControls.length > 0 && (
                      <div
                        style={{
                          paddingLeft: 29,
                          fontSize: 11,
                          opacity: isSelected ? 0.85 : 0.58,
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {matchedControls.slice(0, 2).join(" · ")}
                      </div>
                    )}
                  </button>
                );
              })}
            </div>
          )
        ) : (
          SETTINGS_GROUPS.map((grp, grpIdx) => {
            const items = SETTINGS_SECTIONS.filter((s) => s.group === grp.id);
            return (
              <div
                key={grp.id}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: 1.5,
                  marginTop: grpIdx === 0 ? 0 : 14,
                }}
              >
                {items.map((section) => {
                  const isAccounts = section.id === "accounts";
                  const isSelected =
                    activeSection === section.id &&
                    (!isAccounts || activeAccountId === null);
                  const rowKey = `sec-${section.id}`;

                  return (
                    <React.Fragment key={section.id}>
                      <div
                        role="button"
                        tabIndex={0}
                        aria-current={isSelected ? "page" : undefined}
                        className="press-scale"
                        onClick={() => navigate(section.id as SettingsSectionId)}
                        onKeyDown={(e) => {
                          if (e.key === "Enter" || e.key === " ") {
                            e.preventDefault();
                            navigate(section.id as SettingsSectionId);
                          }
                        }}
                        onMouseEnter={() => setHoveredKey(rowKey)}
                        onMouseLeave={() => setHoveredKey(null)}
                        style={{
                          display: "flex",
                          alignItems: "center",
                          justifyContent: "space-between",
                          height: 31,
                          padding: "0 8px",
                          borderRadius: 7,
                          cursor: "pointer",
                          background: isSelected
                            ? "var(--accent, #0A84FF)"
                            : hoveredKey === rowKey
                            ? "var(--fill-hover, rgba(255,255,255,0.06))"
                            : "transparent",
                          color: isSelected
                            ? "#FFFFFF"
                            : "var(--text-primary, rgba(255,255,255,0.92))",
                          transition: "background 120ms ease, transform 90ms ease",
                        }}
                      >
                        <div
                          style={{
                            display: "flex",
                            alignItems: "center",
                            gap: 9,
                            minWidth: 0,
                          }}
                        >
                          <SquircleIcon
                            tint={section.tint}
                            size="sidebar"
                            iconName={section.iconName}
                          />
                          <span
                            style={{
                              fontSize: 13,
                              fontWeight: isSelected ? 600 : 500,
                              overflow: "hidden",
                              textOverflow: "ellipsis",
                              whiteSpace: "nowrap",
                            }}
                          >
                            {section.title}
                          </span>
                        </div>
                        {isAccounts && accounts.length > 0 && (
                          <button
                            type="button"
                            aria-label={
                              accountsExpanded ? "Collapse accounts" : "Expand accounts"
                            }
                            onClick={(e) => {
                              e.stopPropagation();
                              setAccountsExpanded((v) => !v);
                            }}
                            style={{
                              background: "transparent",
                              border: "none",
                              color: isSelected
                                ? "rgba(255,255,255,0.85)"
                                : "var(--text-secondary, rgba(255,255,255,0.45))",
                              padding: 2,
                              display: "flex",
                              alignItems: "center",
                              cursor: "pointer",
                            }}
                          >
                            {accountsExpanded ? (
                              <ChevronDown size={13} />
                            ) : (
                              <ChevronRight size={13} />
                            )}
                          </button>
                        )}
                      </div>

                      {/* Expandable per-account nested rows under Accounts (matching Screenshot 1) */}
                      {isAccounts && accountsExpanded && accounts.length > 0 && (
                        <div
                          style={{
                            display: "flex",
                            flexDirection: "column",
                            gap: 1.5,
                            paddingLeft: 18,
                            paddingTop: 1,
                            paddingBottom: 2,
                          }}
                        >
                          {accounts.map((acc) => {
                            const accSelected =
                              activeSection === "accounts" && activeAccountId === acc.id;
                            const accKey = `acc-${acc.id}`;
                            const bg = hashAccountColor(acc.email, acc.colorIndex);
                            return (
                              <div
                                key={acc.id}
                                role="button"
                                tabIndex={0}
                                aria-current={accSelected ? "page" : undefined}
                                className="press-scale"
                                onClick={() => navigate("accounts", acc.id)}
                                onKeyDown={(e) => {
                                  if (e.key === "Enter" || e.key === " ") {
                                    e.preventDefault();
                                    navigate("accounts", acc.id);
                                  }
                                }}
                                onMouseEnter={() => setHoveredKey(accKey)}
                                onMouseLeave={() => setHoveredKey(null)}
                                style={{
                                  display: "flex",
                                  alignItems: "center",
                                  gap: 8,
                                  height: 29,
                                  padding: "0 8px",
                                  borderRadius: 7,
                                  cursor: "pointer",
                                  background: accSelected
                                    ? "var(--accent, #0A84FF)"
                                    : hoveredKey === accKey
                                    ? "var(--fill-hover, rgba(255,255,255,0.06))"
                                    : "transparent",
                                  color: accSelected
                                    ? "#FFFFFF"
                                    : "var(--text-primary, rgba(255,255,255,0.9))",
                                  transition: "background 120ms ease, transform 90ms ease",
                                }}
                              >
                                <div
                                  style={{
                                    width: 19,
                                    height: 19,
                                    borderRadius: 5,
                                    background: bg,
                                    color: "#FFFFFF",
                                    fontSize: 9.5,
                                    fontWeight: 700,
                                    display: "flex",
                                    alignItems: "center",
                                    justifyContent: "center",
                                    flexShrink: 0,
                                  }}
                                >
                                  {getInitials(acc.displayName || acc.email)}
                                </div>
                                <span
                                  style={{
                                    fontSize: 12.5,
                                    fontWeight: accSelected ? 600 : 400,
                                    overflow: "hidden",
                                    textOverflow: "ellipsis",
                                    whiteSpace: "nowrap",
                                  }}
                                >
                                  {acc.email}
                                </span>
                              </div>
                            );
                          })}
                        </div>
                      )}
                    </React.Fragment>
                  );
                })}
              </div>
            );
          })
        )}
      </div>
    </aside>
  );
};
