import React, { useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Folder as FolderIcon,
  GitBranch,
  Keyboard,
  MoveHorizontal,
  Play,
  Plus,
  RotateCcw,
  Search,
  Shield,
  Sparkles,
  Tag,
  Trash2,
  Undo2,
} from "lucide-react";
import type {
  LabelColor,
  MailLabel,
  MailRule,
  RuleAction,
  RuleCondition,
  RuleField,
  RuleOperator,
  SearchField,
  SearchFolder,
  ShortcutAction,
  ShortcutPreset,
  SwipeAction,
} from "../../lib/bindings";
import { SECTION_BY_ID } from "../registry";
import { useSettingsCtx } from "../SettingsContext";
import {
  SettingsButton,
  SettingsCard,
  SettingsGroup,
  SettingsHeader,
  SettingsInput,
  SettingsModal,
  SettingsRow,
  SettingsSelect,
  SettingsToggle,
  StatusBadge,
  makeReadableInk,
} from "../SettingsControls";
import {
  LABEL_COLOR_HEX,
  SHORTCUT_ACTION_META,
  SHORTCUT_PRESET_DEFAULTS,
  formatRelativeTime,
} from "../types";

// ===========================================================================
// 28. RULES (12-FIELD / 12-ACTION VISUAL BUILDER + AI RULE WRITER + 200-ENTRY UNDO LOG)
// ===========================================================================

const RULE_FIELD_OPTIONS: Array<{ value: RuleField; label: string }> = [
  { value: "from", label: "From" },
  { value: "to", label: "To" },
  { value: "cc", label: "Cc" },
  { value: "any_recipient", label: "Any Recipient" },
  { value: "reply_to", label: "Reply-To" },
  { value: "subject", label: "Subject" },
  { value: "body", label: "Body" },
  { value: "attachment_name", label: "Attachment Name" },
  { value: "has_attachments", label: "Has Attachments" },
  { value: "mailing_list", label: "Mailing List" },
  { value: "category", label: "Category" },
  { value: "ai", label: "AI Condition" },
];

const RULE_OPERATOR_OPTIONS: Array<{ value: RuleOperator; label: string }> = [
  { value: "contains", label: "contains" },
  { value: "not_contains", label: "does not contain" },
  { value: "equals", label: "equals" },
  { value: "not_equals", label: "does not equal" },
  { value: "starts_with", label: "starts with" },
  { value: "ends_with", label: "ends with" },
  { value: "matches_regex", label: "matches regex" },
  { value: "is", label: "is" },
  { value: "is_not", label: "is not" },
];

const RULE_ACTION_KINDS: Array<{ value: RuleAction["kind"]; label: string }> = [
  { value: "move_to", label: "Move to Folder" },
  { value: "copy_to", label: "Copy to Folder" },
  { value: "archive", label: "Archive" },
  { value: "trash", label: "Move to Trash" },
  { value: "junk", label: "Mark as Junk" },
  { value: "mark_read", label: "Mark as Read" },
  { value: "star", label: "Star" },
  { value: "add_label", label: "Add Label" },
  { value: "forward", label: "Forward To" },
  { value: "reply", label: "Auto-Reply" },
  { value: "mute", label: "Mute Notifications" },
  { value: "always_notify", label: "Always Notify" },
];

function makeDefaultAction(kind: RuleAction["kind"], firstLabelKey: string): RuleAction {
  switch (kind) {
    case "move_to":
      return { kind: "move_to", accountId: null, folderPath: "Archive" };
    case "copy_to":
      return { kind: "copy_to", accountId: null, folderPath: "Archive" };
    case "add_label":
      return { kind: "add_label", labelKey: firstLabelKey || "cat:receipts" };
    case "forward":
      return { kind: "forward", addresses: [] };
    case "reply":
      return { kind: "reply", text: "Thanks for reaching out — I will follow up shortly." };
    default:
      return { kind };
  }
}

export const RulesPanel: React.FC = () => {
  const {
    settings,
    rules,
    saveRule,
    deleteRule,
    reorderRule,
    runRuleNow,
    authorRuleWithAi,
    ruleUndoLog,
    undoRuleExecution,
    accounts,
    labels,
    folders,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.rules;

  const [selectedId, setSelectedId] = useState<string>(rules[0]?.id ?? "");
  const [aiPrompt, setAiPrompt] = useState("");
  const [aiWriting, setAiWriting] = useState(false);
  const [runningRule, setRunningRule] = useState(false);
  const [showUndoLog, setShowUndoLog] = useState(false);
  const [forwardDrafts, setForwardDrafts] = useState<Record<string, string>>({});

  const activeRule = rules.find((r) => r.id === selectedId) ?? rules[0] ?? null;

  const createNewRule = () => {
    const now = Date.now();
    const next: MailRule = {
      id: `rule-${now}`,
      name: `New Rule ${rules.length + 1}`,
      enabled: true,
      sortOrder: rules.length,
      matchAll: true,
      stopsOtherRules: false,
      accountIds: [],
      conditions: [{ field: "from", operator: "contains", value: "" }],
      actions: [{ kind: "add_label", labelKey: labels[0]?.key ?? "cat:receipts" }],
      loopProtection: {
        refuseSelfSender: true,
        refuseAutoSubmitted: true,
        refuseBulkPrecedence: true,
        refuseNoreplySenders: true,
        dedupByMessageId: true,
        maxAutoActionsPerHour: 15,
      },
      createdAt: now,
      updatedAt: now,
    };
    saveRule(next);
    setSelectedId(next.id);
    showToast("Created new mail rule", "success");
  };

  const handleAiAuthor = async () => {
    if (!aiPrompt.trim()) {
      showToast("Describe the rule you want AI to build", "warning");
      return;
    }
    setAiWriting(true);
    try {
      const authored = await authorRuleWithAi(aiPrompt.trim(), activeRule);
      saveRule(authored);
      setSelectedId(authored.id);
      setAiPrompt("");
      showToast(`AI updated rule "${authored.name}"`, "success");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : "AI rule authoring failed",
        "error"
      );
    } finally {
      setAiWriting(false);
    }
  };

  const handleRunNow = async () => {
    if (!activeRule) return;
    setRunningRule(true);
    try {
      const res = await runRuleNow(activeRule.id);
      showToast(`Rule "${activeRule.name}" matched ${res.matchedCount} emails`, "success");
    } catch (err) {
      showToast(
        err instanceof Error ? err.message : "Failed to run rule",
        "error"
      );
    } finally {
      setRunningRule(false);
    }
  };

  const updateCond = (idx: number, patch: Partial<RuleCondition>) => {
    if (!activeRule) return;
    const conditions = activeRule.conditions.map((c, i) => (i === idx ? { ...c, ...patch } : c));
    saveRule({ ...activeRule, conditions, updatedAt: Date.now() });
  };

  const updateAct = (idx: number, nextAct: RuleAction) => {
    if (!activeRule) return;
    const actions = activeRule.actions.map((a, i) => (i === idx ? nextAct : a));
    saveRule({ ...activeRule, actions, updatedAt: Date.now() });
  };

  const uniqueFolderPaths = Array.from(new Set(folders.map((f) => f.path)));
  if (!uniqueFolderPaths.includes("Archive")) uniqueFolderPaths.unshift("Archive");

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      {/* Natural-Language AI Rule Writer */}
      <SettingsCard padding="12px 14px">
        <div style={{ display: "flex", alignItems: "center", gap: 8, marginBottom: 8 }}>
          <Sparkles size={14} color="#BF5AF2" />
          <span style={{ fontSize: 12.5, fontWeight: 600 }}>
            AI Rule Writer — describe a rule in plain English
          </span>
        </div>
        <div style={{ display: "flex", gap: 8 }}>
          <SettingsInput
            placeholder='e.g. "Move all receipts from Stripe to Finance, mark read, and label Receipts"'
            value={aiPrompt}
            onChange={(e) => setAiPrompt(e.target.value)}
            onKeyDown={(e) => e.key === "Enter" && handleAiAuthor()}
          />
          <SettingsButton variant="accent" disabled={aiWriting} onClick={handleAiAuthor}>
            {aiWriting ? "Writing…" : activeRule ? "Update / Create" : "Create with AI"}
          </SettingsButton>
        </div>
      </SettingsCard>

      {/* Split Rules List + Visual Builder */}
      <SettingsGroup
        title={`Rules (${rules.length})`}
        headerRight={
          <div style={{ display: "flex", gap: 6 }}>
            <SettingsButton size="sm" onClick={() => setShowUndoLog((v) => !v)}>
              <Undo2 size={12} />
              <span>Undo Log ({ruleUndoLog.length})</span>
            </SettingsButton>
            <SettingsButton size="sm" variant="accent" onClick={createNewRule}>
              <Plus size={12} />
              <span>New Rule</span>
            </SettingsButton>
          </div>
        }
      >
        <div style={{ display: "grid", gridTemplateColumns: "200px 1fr", minHeight: 340 }}>
          {/* Rules List */}
          <div
            style={{
              borderRight: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
              padding: 8,
              display: "flex",
              flexDirection: "column",
              gap: 4,
            }}
          >
            {rules.length === 0 ? (
              <div style={{ padding: 12, fontSize: 12, color: "var(--text-secondary)" }}>
                No rules yet. Create one visually or describe it with AI above.
              </div>
            ) : (
              rules.map((r, idx) => (
                <div
                  key={r.id}
                  onClick={() => setSelectedId(r.id)}
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    gap: 4,
                    padding: "7px 8px",
                    borderRadius: 7,
                    cursor: "pointer",
                    background:
                      activeRule?.id === r.id ? "var(--accent, #0A84FF)" : "transparent",
                    color: activeRule?.id === r.id ? "#FFF" : "var(--text-primary)",
                  }}
                >
                  <div style={{ minWidth: 0, flex: 1 }}>
                    <div
                      style={{
                        fontSize: 12.5,
                        fontWeight: activeRule?.id === r.id ? 600 : 500,
                        opacity: r.enabled ? 1 : 0.55,
                        overflow: "hidden",
                        textOverflow: "ellipsis",
                        whiteSpace: "nowrap",
                      }}
                    >
                      {r.name}
                    </div>
                    <div style={{ fontSize: 10.5, opacity: 0.65 }}>
                      {`${r.conditions.length} if · ${r.actions.length} then`}
                    </div>
                  </div>
                  <div style={{ display: "flex", flexDirection: "column" }}>
                    <button
                      type="button"
                      aria-label={`Move rule ${r.name} up`}
                      disabled={idx === 0}
                      onClick={(e) => {
                        e.stopPropagation();
                        reorderRule(r.id, "up");
                      }}
                      style={{
                        background: "transparent",
                        border: "none",
                        color: "inherit",
                        cursor: "pointer",
                        opacity: idx === 0 ? 0.25 : 0.75,
                        padding: 0,
                      }}
                    >
                      <ArrowUp size={11} />
                    </button>
                    <button
                      type="button"
                      aria-label={`Move rule ${r.name} down`}
                      disabled={idx === rules.length - 1}
                      onClick={(e) => {
                        e.stopPropagation();
                        reorderRule(r.id, "down");
                      }}
                      style={{
                        background: "transparent",
                        border: "none",
                        color: "inherit",
                        cursor: "pointer",
                        opacity: idx === rules.length - 1 ? 0.25 : 0.75,
                        padding: 0,
                      }}
                    >
                      <ArrowDown size={11} />
                    </button>
                  </div>
                </div>
              ))
            )}
          </div>

          {/* Visual Rule Editor */}
          <div style={{ padding: 14, display: "flex", flexDirection: "column", gap: 14 }}>
            {activeRule ? (
              <>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <SettingsInput
                    value={activeRule.name}
                    onChange={(e) =>
                      saveRule({ ...activeRule, name: e.target.value, updatedAt: Date.now() })
                    }
                    placeholder="Rule name"
                  />
                  <SettingsToggle
                    ariaLabel="Rule enabled"
                    checked={activeRule.enabled}
                    onChange={(enabled) =>
                      saveRule({ ...activeRule, enabled, updatedAt: Date.now() })
                    }
                  />
                  <SettingsButton size="sm" disabled={runningRule} onClick={handleRunNow}>
                    <Play size={12} />
                    <span>{runningRule ? "Running…" : "Run Now"}</span>
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete rule ${activeRule.name}`}
                    onClick={() => {
                      deleteRule(activeRule.id);
                      setSelectedId(rules.find((r) => r.id !== activeRule.id)?.id ?? "");
                      showToast(`Deleted rule "${activeRule.name}"`, "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                </div>

                {/* Account scope + match all/any */}
                <div style={{ display: "flex", alignItems: "center", gap: 8, flexWrap: "wrap", fontSize: 12 }}>
                  <span>Apply to</span>
                  <SettingsSelect
                    width={165}
                    value={activeRule.accountIds[0] ?? ""}
                    options={[
                      { value: "", label: "Every Account" },
                      ...accounts.map((a) => ({
                        value: a.id,
                        label: a.accountName || a.email,
                      })),
                    ]}
                    onChange={(v) =>
                      saveRule({
                        ...activeRule,
                        accountIds: v ? [v] : [],
                        updatedAt: Date.now(),
                      })
                    }
                  />
                  <span>when</span>
                  <SettingsSelect
                    width={92}
                    value={activeRule.matchAll ? "all" : "any"}
                    options={[
                      { value: "all", label: "ALL" },
                      { value: "any", label: "ANY" },
                    ]}
                    onChange={(v) =>
                      saveRule({ ...activeRule, matchAll: v === "all", updatedAt: Date.now() })
                    }
                  />
                  <span>conditions match:</span>
                </div>

                {/* Conditions */}
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  {activeRule.conditions.map((cond, idx) => (
                    <div
                      key={idx}
                      style={{
                        display: "grid",
                        gridTemplateColumns: "130px 128px 1fr 28px",
                        gap: 6,
                        alignItems: "center",
                      }}
                    >
                      <SettingsSelect<RuleField>
                        width="100%"
                        value={cond.field}
                        options={RULE_FIELD_OPTIONS}
                        onChange={(field) => updateCond(idx, { field })}
                      />
                      <SettingsSelect<RuleOperator>
                        width="100%"
                        value={cond.operator}
                        options={RULE_OPERATOR_OPTIONS}
                        onChange={(operator) => updateCond(idx, { operator })}
                      />
                      <SettingsInput
                        value={cond.value}
                        placeholder={
                          cond.field === "ai"
                            ? "Plain-English AI condition…"
                            : cond.field === "has_attachments" || cond.field === "mailing_list"
                            ? "true"
                            : "Match value…"
                        }
                        onChange={(e) => updateCond(idx, { value: e.target.value })}
                      />
                      <SettingsButton
                        size="sm"
                        variant="ghost"
                        aria-label={`Remove condition ${idx + 1}`}
                        disabled={activeRule.conditions.length <= 1}
                        onClick={() =>
                          saveRule({
                            ...activeRule,
                            conditions: activeRule.conditions.filter((_, i) => i !== idx),
                            updatedAt: Date.now(),
                          })
                        }
                      >
                        <Trash2 size={12} />
                      </SettingsButton>
                    </div>
                  ))}
                  <div>
                    <SettingsButton
                      size="sm"
                      onClick={() =>
                        saveRule({
                          ...activeRule,
                          conditions: [
                            ...activeRule.conditions,
                            { field: "subject", operator: "contains", value: "" },
                          ],
                          updatedAt: Date.now(),
                        })
                      }
                    >
                      <Plus size={12} />
                      <span>Add Condition</span>
                    </SettingsButton>
                  </div>
                </div>

                {/* Actions */}
                <div style={{ display: "flex", flexDirection: "column", gap: 6 }}>
                  <div style={{ fontSize: 12, fontWeight: 600, opacity: 0.75 }}>Then perform:</div>
                  {activeRule.actions.map((act, idx) => (
                    <div
                      key={idx}
                      style={{
                        display: "grid",
                        gridTemplateColumns: "155px 1fr 28px",
                        gap: 6,
                        alignItems: "center",
                      }}
                    >
                      <SettingsSelect<RuleAction["kind"]>
                        width="100%"
                        value={act.kind}
                        options={RULE_ACTION_KINDS}
                        onChange={(kind) =>
                          updateAct(idx, makeDefaultAction(kind, labels[0]?.key ?? ""))
                        }
                      />
                      <div>
                        {(act.kind === "move_to" || act.kind === "copy_to") && (
                          <SettingsSelect
                            width="100%"
                            value={act.folderPath}
                            options={uniqueFolderPaths.map((p) => ({ value: p, label: p }))}
                            onChange={(folderPath) =>
                              updateAct(idx, { ...act, folderPath })
                            }
                          />
                        )}
                        {act.kind === "add_label" && (
                          <SettingsSelect
                            width="100%"
                            value={act.labelKey}
                            options={labels.map((l) => ({ value: l.key, label: l.name }))}
                            onChange={(labelKey) =>
                              updateAct(idx, { kind: "add_label", labelKey })
                            }
                          />
                        )}
                        {act.kind === "forward" && (() => {
                          const draftKey = `${activeRule.id}:${idx}`;
                          const draftVal = forwardDrafts[draftKey] ?? act.addresses.join(", ");
                          return (
                            <SettingsInput
                              placeholder="recipient@domain.com, …"
                              value={draftVal}
                              onChange={(e) =>
                                setForwardDrafts((prev) => ({ ...prev, [draftKey]: e.target.value }))
                              }
                              onBlur={() => {
                                const addresses = draftVal
                                  .split(",")
                                  .map((s) => s.trim())
                                  .filter(Boolean);
                                updateAct(idx, { kind: "forward", addresses });
                                setForwardDrafts((prev) => {
                                  const next = { ...prev };
                                  delete next[draftKey];
                                  return next;
                                });
                              }}
                            />
                          );
                        })()}
                        {act.kind === "reply" && (
                          <SettingsInput
                            placeholder="Auto-reply body text"
                            value={act.text}
                            onChange={(e) =>
                              updateAct(idx, { kind: "reply", text: e.target.value })
                            }
                          />
                        )}
                      </div>
                      <SettingsButton
                        size="sm"
                        variant="ghost"
                        aria-label={`Remove action ${idx + 1}`}
                        disabled={activeRule.actions.length <= 1}
                        onClick={() =>
                          saveRule({
                            ...activeRule,
                            actions: activeRule.actions.filter((_, i) => i !== idx),
                            updatedAt: Date.now(),
                          })
                        }
                      >
                        <Trash2 size={12} />
                      </SettingsButton>
                    </div>
                  ))}
                  <div>
                    <SettingsButton
                      size="sm"
                      onClick={() =>
                        saveRule({
                          ...activeRule,
                          actions: [...activeRule.actions, { kind: "mark_read" }],
                          updatedAt: Date.now(),
                        })
                      }
                    >
                      <Plus size={12} />
                      <span>Add Action</span>
                    </SettingsButton>
                  </div>
                </div>

                {/* Stop other rules & Loop protection */}
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: 8,
                    paddingTop: 8,
                    borderTop: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                    }}
                  >
                    <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                      <Shield size={13} color="#30D158" />
                      <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                        Stop evaluating subsequent rules after match
                      </span>
                    </div>
                    <SettingsToggle
                      checked={activeRule.stopsOtherRules}
                      onChange={(stopsOtherRules) =>
                        saveRule({ ...activeRule, stopsOtherRules, updatedAt: Date.now() })
                      }
                    />
                  </div>
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      fontSize: 11,
                      color: "var(--text-secondary)",
                    }}
                  >
                    <span>
                      Loop protection guardrails: refuses self, Auto-Submitted, bulk, and no-reply · max{" "}
                      {activeRule.loopProtection.maxAutoActionsPerHour}/hr
                    </span>
                    <StatusBadge tone="green">Protected</StatusBadge>
                  </div>
                </div>
              </>
            ) : (
              <div style={{ padding: 20, fontSize: 12.5, color: "var(--text-secondary)" }}>
                Select a rule or click &ldquo;New Rule&rdquo; to configure conditions and actions.
              </div>
            )}
          </div>
        </div>
      </SettingsGroup>

      {/* 200-Entry Rule Undo Log */}
      {showUndoLog && (
        <SettingsGroup
          title={`Rule Execution Undo Log (Last ${ruleUndoLog.length} / 200)`}
          footnote="Every automatic move, flag, or label applied by Rules can be reversed with one click."
        >
          {ruleUndoLog.length === 0 ? (
            <SettingsRow
              title="No recent rule executions"
              description="Run a rule or wait for incoming mail to populate the undo audit log."
            />
          ) : (
            ruleUndoLog.slice(0, 20).map((entry) => (
              <SettingsRow
                key={entry.id}
                title={`${entry.messageIds.length} message${
                  entry.messageIds.length === 1 ? "" : "s"
                } affected`}
                description={`${formatRelativeTime(entry.createdAt)}${
                  entry.movedToFolder ? ` · Moved to ${entry.movedToFolder}` : ""
                }${entry.addedLabels.length > 0 ? ` · Labels: ${entry.addedLabels.join(", ")}` : ""}${
                  entry.markedRead ? " · Marked Read" : ""
                }`}
                right={
                  entry.undone ? (
                    <StatusBadge tone="gray">Undone</StatusBadge>
                  ) : (
                    <SettingsButton
                      size="sm"
                      onClick={() => {
                        undoRuleExecution(entry.id);
                        showToast("Reversed rule execution", "success");
                      }}
                    >
                      <Undo2 size={12} />
                      <span>Undo</span>
                    </SettingsButton>
                  )
                }
              />
            ))
          )}
        </SettingsGroup>
      )}
    </>
  );
};

// ===========================================================================
// 29. LABELS (7 DEFAULT + CUSTOM CRUD + 10 COLORS)
// ===========================================================================

const LABEL_COLOR_KEYS = Object.keys(LABEL_COLOR_HEX) as LabelColor[];

export const LabelsPanel: React.FC = () => {
  const { settings, patchSettings, labels, saveLabel, deleteLabel, showToast } =
    useSettingsCtx();
  const meta = SECTION_BY_ID.labels;
  const prefs = settings.labelsPrefs;

  const [newName, setNewName] = useState("");
  const [newColor, setNewColor] = useState<LabelColor>("blue");

  const defaultLabels = labels.filter((l) => l.isDefault);
  const customLabels = labels.filter((l) => !l.isDefault);

  const createCustomLabel = () => {
    const clean = newName.trim();
    if (!clean) {
      showToast("Enter a label name first", "warning");
      return;
    }
    if (labels.some((l) => l.name.toLowerCase() === clean.toLowerCase())) {
      showToast(`Label "${clean}" already exists`, "warning");
      return;
    }
    const key = `user:${clean.toLowerCase().replace(/[^a-z0-9]+/g, "-")}-${Date.now().toString(36)}`;
    const next: MailLabel = {
      key,
      name: clean,
      color: newColor,
      icon: "tag",
      isDefault: false,
      showInSidebar: true,
      sortOrder: labels.length,
    };
    saveLabel(next);
    setNewName("");
    showToast(`Created label "${clean}"`, "success");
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

      <SettingsGroup title="Label Behavior">
        <SettingsRow
          iconTint="pink"
          icon={<Tag size={14} color="#FFF" />}
          title="Label new mail automatically"
          description="Applies instant offline rule-based labels (Receipts, Newsletters, Security, Updates, Social, Promotions)."
          right={
            <SettingsToggle
              checked={prefs.autoLabelNewMail}
              onChange={(autoLabelNewMail) =>
                patchSettings("labelsPrefs", { autoLabelNewMail })
              }
            />
          }
        />
        <SettingsRow
          title="Show labels in the message list"
          right={
            <SettingsToggle
              checked={prefs.showInMessageList}
              onChange={(showInMessageList) =>
                patchSettings("labelsPrefs", { showInMessageList })
              }
            />
          }
        />
        <SettingsRow
          title="Show Labels section in the sidebar"
          right={
            <SettingsToggle
              checked={prefs.showInSidebar}
              onChange={(showInSidebar) => patchSettings("labelsPrefs", { showInSidebar })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title={`Default Labels (${defaultLabels.length})`}>
        {defaultLabels.map((lbl) => (
          <SettingsRow
            key={lbl.key}
            iconTint={LABEL_COLOR_HEX[lbl.color]}
            icon={<Tag size={13} color="#FFF" />}
            title={lbl.name}
            description={lbl.key}
            right={
              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <SettingsSelect<LabelColor>
                  width={106}
                  value={lbl.color}
                  options={LABEL_COLOR_KEYS.map((c) => ({
                    value: c,
                    label: c.charAt(0).toUpperCase() + c.slice(1),
                  }))}
                  onChange={(color) => saveLabel({ ...lbl, color })}
                />
                <SettingsToggle
                  checked={lbl.showInSidebar}
                  onChange={(showInSidebar) => saveLabel({ ...lbl, showInSidebar })}
                />
              </div>
            }
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title={`Your Custom Labels (${customLabels.length})`}>
        <SettingsRow
          title="Create custom label"
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <SettingsInput
                width={150}
                placeholder="Label name"
                value={newName}
                onChange={(e) => setNewName(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && createCustomLabel()}
              />
              <SettingsSelect<LabelColor>
                width={102}
                value={newColor}
                options={LABEL_COLOR_KEYS.map((c) => ({
                  value: c,
                  label: c.charAt(0).toUpperCase() + c.slice(1),
                }))}
                onChange={setNewColor}
              />
              <SettingsButton variant="accent" size="sm" onClick={createCustomLabel}>
                <Plus size={12} />
                <span>Add</span>
              </SettingsButton>
            </div>
          }
        />
        {customLabels.map((lbl) => (
          <SettingsRow
            key={lbl.key}
            iconTint={LABEL_COLOR_HEX[lbl.color]}
            icon={<Tag size={13} color="#FFF" />}
            title={lbl.name}
            right={
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <SettingsToggle
                  checked={lbl.showInSidebar}
                  onChange={(showInSidebar) => saveLabel({ ...lbl, showInSidebar })}
                />
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Delete label ${lbl.name}`}
                  onClick={() => {
                    deleteLabel(lbl.key);
                    showToast(`Deleted label "${lbl.name}"`, "info");
                  }}
                >
                  <Trash2 size={13} color="#FF453A" />
                </SettingsButton>
              </div>
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 30. FOLDERS & SMART SEARCH FOLDERS
// ===========================================================================

export const FoldersPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    accounts,
    folders,
    updateFolder,
    createFolder,
    deleteFolder,
    searchFolders,
    saveSearchFolder,
    deleteSearchFolder,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.folders;

  const [filterAccountId, setFilterAccountId] = useState<string>(accounts[0]?.id ?? "");
  const [folderQuery, setFolderQuery] = useState("");
  const [newFolderName, setNewFolderName] = useState("");

  const [sfModalOpen, setSfModalOpen] = useState(false);
  const [sfName, setSfName] = useState("");
  const [sfText, setSfText] = useState("");
  const [sfField, setSfField] = useState<SearchField>("all");
  const [sfUnreadOnly, setSfUnreadOnly] = useState(false);
  const [sfWithAttach, setSfWithAttach] = useState(false);

  const visibleFolders = folders.filter(
    (f) =>
      (!filterAccountId || f.accountId === filterAccountId) &&
      (!folderQuery.trim() ||
        f.name.toLowerCase().includes(folderQuery.toLowerCase()) ||
        f.path.toLowerCase().includes(folderQuery.toLowerCase()))
  );

  const handleCreateFolder = () => {
    const accId = filterAccountId || accounts[0]?.id;
    if (!accId) {
      showToast("Connect an account before creating folders", "warning");
      return;
    }
    if (!newFolderName.trim()) {
      showToast("Enter a folder name first", "warning");
      return;
    }
    createFolder(accId, newFolderName.trim());
    setNewFolderName("");
    showToast(`Created folder "${newFolderName.trim()}"`, "success");
  };

  const handleCreateSearchFolder = () => {
    if (!sfName.trim()) return;
    const next: SearchFolder = {
      id: `sf-${Date.now()}`,
      name: sfName.trim(),
      icon: "search",
      criteria: {
        text: sfText.trim(),
        field: sfField,
        accountIds: null,
        unreadOnly: sfUnreadOnly,
        starredOnly: false,
        withAttachments: sfWithAttach,
        days: 30,
        categories: [],
        labelKeys: [],
      },
      sortOrder: searchFolders.length,
    };
    saveSearchFolder(next);
    setSfName("");
    setSfText("");
    setSfModalOpen(false);
    showToast(`Saved Smart Folder "${next.name}"`, "success");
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
          iconTint="cyan"
          icon={<FolderIcon size={14} color="#FFF" />}
          title="Show Folders in the sidebar"
          right={
            <SettingsToggle
              checked={settings.foldersPrefs.showInSidebar}
              onChange={(showInSidebar) =>
                patchSettings("foldersPrefs", { showInSidebar })
              }
            />
          }
        />
      </SettingsCard>

      <SettingsGroup title={`Account Folders (${visibleFolders.length})`}>
        <div
          style={{
            padding: "10px 14px",
            display: "flex",
            gap: 8,
            flexWrap: "wrap",
            alignItems: "center",
          }}
        >
          <SettingsSelect
            width={175}
            value={filterAccountId}
            options={[
              { value: "", label: "All Accounts" },
              ...accounts.map((a) => ({
                value: a.id,
                label: a.accountName || a.email,
              })),
            ]}
            onChange={setFilterAccountId}
          />
          <SettingsInput
            width={175}
            placeholder="Search folders…"
            value={folderQuery}
            onChange={(e) => setFolderQuery(e.target.value)}
          />
          <div style={{ display: "flex", gap: 6, marginLeft: "auto" }}>
            <SettingsInput
              width={135}
              placeholder="New folder name"
              value={newFolderName}
              onChange={(e) => setNewFolderName(e.target.value)}
              onKeyDown={(e) => e.key === "Enter" && handleCreateFolder()}
            />
            <SettingsButton variant="accent" size="sm" onClick={handleCreateFolder}>
              <Plus size={12} />
              <span>New</span>
            </SettingsButton>
          </div>
        </div>

        {visibleFolders.length === 0 ? (
          <SettingsRow
            title="No folders match"
            description="Adjust the account filter or search query, or create a new folder above."
          />
        ) : (
          visibleFolders.map((fld) => (
          <SettingsRow
            key={fld.id}
            title={
              <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <span>{fld.name}</span>
                {fld.role !== "other" && <StatusBadge tone="blue">{fld.role}</StatusBadge>}
              </span>
            }
            description={`${fld.path} · ${fld.totalCount} messages (${fld.unreadCount} unread)`}
            right={
              <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                <SettingsToggle
                  checked={fld.showInSidebar}
                  onChange={(showInSidebar) => updateFolder(fld.id, { showInSidebar })}
                />
                {fld.role === "other" && (
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Delete folder ${fld.name}`}
                    onClick={() => {
                      deleteFolder(fld.id);
                      showToast(`Deleted folder "${fld.name}"`, "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                )}
              </div>
            }
          />
        ))
        )}
      </SettingsGroup>

      <SettingsGroup
        title={`Smart Search Folders (${searchFolders.length})`}
        headerRight={
          <SettingsButton size="sm" variant="accent" onClick={() => setSfModalOpen(true)}>
            <Plus size={12} />
            <span>New Smart Folder</span>
          </SettingsButton>
        }
      >
        {searchFolders.length === 0 ? (
          <SettingsRow
            title="No Smart Search Folders yet"
            description="Pin saved FTS5 queries (like Unread with Attachments) directly into your sidebar."
          />
        ) : (
          searchFolders.map((sf) => (
            <SettingsRow
              key={sf.id}
              iconTint="indigo"
              icon={<Search size={13} color="#FFF" />}
              title={sf.name}
              description={`${sf.criteria.field}: "${sf.criteria.text || "*"}"${
                sf.criteria.unreadOnly ? " · Unread" : ""
              }${sf.criteria.withAttachments ? " · Has Attachments" : ""}`}
              right={
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Delete smart folder ${sf.name}`}
                  onClick={() => {
                    deleteSearchFolder(sf.id);
                    showToast(`Deleted Smart Folder "${sf.name}"`, "info");
                  }}
                >
                  <Trash2 size={13} color="#FF453A" />
                </SettingsButton>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsModal
        open={sfModalOpen}
        title="New Smart Search Folder"
        onClose={() => setSfModalOpen(false)}
        footer={
          <>
            <SettingsButton onClick={() => setSfModalOpen(false)}>Cancel</SettingsButton>
            <SettingsButton
              variant="accent"
              disabled={!sfName.trim()}
              onClick={handleCreateSearchFolder}
            >
              Save Smart Folder
            </SettingsButton>
          </>
        }
      >
        <div style={{ display: "flex", flexDirection: "column", gap: 10 }}>
          <SettingsInput
            placeholder="Smart folder name (e.g. Unread Invoices)"
            value={sfName}
            onChange={(e) => setSfName(e.target.value)}
          />
          <div style={{ display: "grid", gridTemplateColumns: "120px 1fr", gap: 8 }}>
            <SettingsSelect<SearchField>
              width="100%"
              value={sfField}
              options={[
                { value: "all", label: "Any Field" },
                { value: "from", label: "From" },
                { value: "to", label: "To" },
                { value: "subject", label: "Subject" },
                { value: "body", label: "Body" },
              ]}
              onChange={setSfField}
            />
            <SettingsInput
              placeholder="Search keywords…"
              value={sfText}
              onChange={(e) => setSfText(e.target.value)}
            />
          </div>
          <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <input
              type="checkbox"
              checked={sfUnreadOnly}
              onChange={(e) => setSfUnreadOnly(e.target.checked)}
            />
            Unread messages only
          </label>
          <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
            <input
              type="checkbox"
              checked={sfWithAttach}
              onChange={(e) => setSfWithAttach(e.target.checked)}
            />
            Has attachments
          </label>
        </div>
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 31. SWIPE & HOVER
// ===========================================================================

const SWIPE_OPTIONS: Array<{ value: SwipeAction; label: string; color: string }> = [
  { value: "archive", label: "Archive", color: "#30D158" },
  { value: "delete", label: "Delete", color: "#FF453A" },
  { value: "toggle_read", label: "Mark Read / Unread", color: "#0A84FF" },
  { value: "star", label: "Star", color: "#FFD60A" },
  { value: "snooze", label: "Snooze", color: "#FF9F0A" },
  { value: "move", label: "Move to Folder", color: "#BF5AF2" },
  { value: "junk", label: "Mark Junk", color: "#FF375F" },
  { value: "reply", label: "Reply", color: "#40CBE0" },
  { value: "none", label: "None", color: "#8E8E93" },
];

export const SwipeHoverPanel: React.FC = () => {
  const { settings, patchSettings, folders, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.swipe_hover;
  const sh = settings.swipeAndHover;

  const setHover = (idx: 0 | 1 | 2, action: SwipeAction) => {
    const next: [SwipeAction, SwipeAction, SwipeAction] = [...sh.hoverActions];
    next[idx] = action;
    patchSettings("swipeAndHover", { hoverActions: next });
  };

  const colorFor = (a: SwipeAction) =>
    SWIPE_OPTIONS.find((o) => o.value === a)?.color ?? "#8E8E93";
  const labelFor = (a: SwipeAction) =>
    SWIPE_OPTIONS.find((o) => o.value === a)?.label ?? a;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      {/* Interactive Swipe Visual Preview */}
      <SettingsCard padding="14px">
        <div
          style={{
            display: "flex",
            alignItems: "stretch",
            borderRadius: 10,
            overflow: "hidden",
            border: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
            height: 54,
          }}
        >
          {sh.swipeRightFull !== "none" && (
            <div
              style={{
                width: 82,
                background: colorFor(sh.swipeRightFull),
                color: makeReadableInk(colorFor(sh.swipeRightFull)),
                fontSize: 11,
                fontWeight: 600,
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                textAlign: "center",
                padding: 4,
              }}
            >
              {labelFor(sh.swipeRightFull)}
            </div>
          )}
          <div
            style={{
              flex: 1,
              background: "var(--surface-list, #1A1A1A)",
              padding: "8px 12px",
              display: "flex",
              flexDirection: "column",
              justifyContent: "center",
            }}
          >
            <div style={{ fontSize: 12.5, fontWeight: 600 }}>Maya Lin</div>
            <div style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
              Swipe left or right with 2 fingers (&gt;50% triggers full swipe)
            </div>
          </div>
          {sh.swipeLeftFull !== "none" && (
            <div
              style={{
                width: 82,
                background: colorFor(sh.swipeLeftFull),
                color: makeReadableInk(colorFor(sh.swipeLeftFull)),
                fontSize: 11,
                fontWeight: 600,
                display: "flex",
                alignItems: "center",
                justifyContent: "center",
                textAlign: "center",
                padding: 4,
              }}
            >
              {labelFor(sh.swipeLeftFull)}
            </div>
          )}
        </div>
      </SettingsCard>

      <SettingsGroup
        title="Trackpad & Touch Swipes"
        headerRight={
          <SettingsButton
            size="sm"
            onClick={() => {
              patchSettings("swipeAndHover", {
                swipeRightFull: "toggle_read",
                swipeRightSecond: "snooze",
                swipeLeftFull: "archive",
                swipeLeftSecond: "delete",
              });
              showToast("Restored default swipe gestures", "info");
            }}
          >
            Restore Defaults
          </SettingsButton>
        }
      >
        <SettingsRow
          iconTint="indigo"
          icon={<MoveHorizontal size={14} color="#FFF" />}
          title="Swipe Right — Full Swipe"
          right={
            <SettingsSelect<SwipeAction>
              width={168}
              value={sh.swipeRightFull}
              options={SWIPE_OPTIONS}
              onChange={(swipeRightFull) =>
                patchSettings("swipeAndHover", { swipeRightFull })
              }
            />
          }
        />
        <SettingsRow
          title="Swipe Right — Second Action"
          right={
            <SettingsSelect<SwipeAction>
              width={168}
              value={sh.swipeRightSecond}
              options={SWIPE_OPTIONS}
              onChange={(swipeRightSecond) =>
                patchSettings("swipeAndHover", { swipeRightSecond })
              }
            />
          }
        />
        <SettingsRow
          title="Swipe Left — Full Swipe"
          right={
            <SettingsSelect<SwipeAction>
              width={168}
              value={sh.swipeLeftFull}
              options={SWIPE_OPTIONS}
              onChange={(swipeLeftFull) =>
                patchSettings("swipeAndHover", { swipeLeftFull })
              }
            />
          }
        />
        <SettingsRow
          title="Swipe Left — Second Action"
          right={
            <SettingsSelect<SwipeAction>
              width={168}
              value={sh.swipeLeftSecond}
              options={SWIPE_OPTIONS}
              onChange={(swipeLeftSecond) =>
                patchSettings("swipeAndHover", { swipeLeftSecond })
              }
            />
          }
        />
        <SettingsRow
          title="Move to Folder Target"
          description="Used whenever a swipe or hover slot is assigned to Move."
          right={
            <SettingsSelect
              width={168}
              value={sh.moveTargetFolder ?? ""}
              options={[
                { value: "", label: "Prompt Each Time" },
                ...Array.from(new Set(folders.map((f) => f.path))).map((p) => ({
                  value: p,
                  label: p,
                })),
              ]}
              onChange={(v) =>
                patchSettings("swipeAndHover", { moveTargetFolder: v || null })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Hover Quick Actions">
        <SettingsRow
          title="Show quick action buttons on hover"
          description="Displays up to 3 circular icon buttons on the hovered message row."
          right={
            <SettingsToggle
              checked={sh.showHoverButtons}
              onChange={(showHoverButtons) =>
                patchSettings("swipeAndHover", { showHoverButtons })
              }
            />
          }
        />
        {([0, 1, 2] as const).map((idx) => (
          <SettingsRow
            key={idx}
            title={`Hover Slot ${idx + 1}`}
            right={
              <SettingsSelect<SwipeAction>
                width={168}
                value={sh.hoverActions[idx]}
                options={SWIPE_OPTIONS}
                onChange={(v) => setHover(idx, v)}
              />
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 32. KEYBOARD SHORTCUTS (4 PRESETS + LIVE KEY RECORDER FOR ALL 24 ACTIONS)
// ===========================================================================

function formatKeyEvent(e: KeyboardEvent): string | null {
  if (["Control", "Shift", "Alt", "Meta"].includes(e.key)) return null;
  const parts: string[] = [];
  if (e.ctrlKey || e.metaKey) parts.push("Ctrl");
  if (e.altKey) parts.push("Alt");
  if (e.shiftKey && (e.key.length > 1 || /^[a-zA-Z]$/.test(e.key))) parts.push("Shift");
  const key =
    e.key === " "
      ? "Space"
      : e.key.length === 1
      ? e.key.toUpperCase()
      : e.key;
  parts.push(key);
  return parts.join("+");
}

export const KeyboardShortcutsPanel: React.FC = () => {
  const { settings, patchSettings, showToast } = useSettingsCtx();
  const meta = SECTION_BY_ID.shortcuts;
  const sc = settings.shortcuts;

  const [recordingAction, setRecordingAction] = useState<ShortcutAction | null>(null);
  const [conflictAction, setConflictAction] = useState<ShortcutAction | null>(null);

  const effectiveBindings: Record<ShortcutAction, string> = {
    ...SHORTCUT_PRESET_DEFAULTS[sc.preset],
    ...(sc.customBindings as Partial<Record<ShortcutAction, string>>),
  };

  useEffect(() => {
    if (!recordingAction) return;
    const onKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();
      if (e.key === "Escape") {
        setRecordingAction(null);
        return;
      }
      const combo = formatKeyEvent(e);
      if (!combo) return;

      const conflict = (Object.entries(effectiveBindings) as Array<[ShortcutAction, string]>).find(
        ([act, val]) => act !== recordingAction && val.toLowerCase() === combo.toLowerCase()
      );
      if (conflict) {
        setConflictAction(recordingAction);
        showToast(`"${combo}" is already used by ${conflict[0]}`, "warning");
        window.setTimeout(() => setConflictAction(null), 500);
        return;
      }

      patchSettings("shortcuts", {
        customBindings: {
          ...sc.customBindings,
          [recordingAction]: combo,
        },
      });
      setRecordingAction(null);
      showToast(`Bound shortcut to ${combo}`, "success");
    };
    window.addEventListener("keydown", onKeyDown, true);
    return () => window.removeEventListener("keydown", onKeyDown, true);
  }, [recordingAction, effectiveBindings, sc.customBindings, patchSettings, showToast]);

  const groups = ["Compose & Reply", "Triage", "Navigation", "Search & AI"] as const;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Shortcut Preset">
        <SettingsRow
          iconTint="gray"
          icon={<Keyboard size={14} color="#FFF" />}
          title="Use shortcuts from"
          description="Switches all 24 default bindings cleanly to your preferred muscle memory."
          right={
            <div style={{ display: "flex", gap: 8 }}>
              <SettingsSelect<ShortcutPreset>
                width={150}
                value={sc.preset}
                options={[
                  { value: "poolb", label: "Poolb (Default)" },
                  { value: "apple_mail", label: "Apple Mail" },
                  { value: "gmail", label: "Gmail" },
                  { value: "superhuman", label: "Superhuman" },
                ]}
                onChange={(preset) => {
                  patchSettings("shortcuts", { preset, customBindings: {} });
                  showToast(`Switched keyboard preset to ${preset}`, "success");
                }}
              />
              <SettingsButton
                size="sm"
                onClick={() => {
                  patchSettings("shortcuts", { customBindings: {} });
                  showToast("Restored preset defaults", "info");
                }}
              >
                <RotateCcw size={12} />
                <span>Reset</span>
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      {groups.map((grp) => (
        <SettingsGroup key={grp} title={grp}>
          {SHORTCUT_ACTION_META.filter((m) => m.group === grp).map((item) => {
            const isRecording = recordingAction === item.action;
            const isConflict = conflictAction === item.action;
            const isCustom = Boolean(sc.customBindings[item.action]);
            return (
              <SettingsRow
                key={item.action}
                title={
                  <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    <span>{item.label}</span>
                    {isCustom && <StatusBadge tone="purple">Custom</StatusBadge>}
                  </span>
                }
                right={
                  <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                    {isCustom && (
                      <SettingsButton
                        size="sm"
                        variant="ghost"
                        aria-label={`Reset ${item.label} shortcut`}
                        onClick={() => {
                          const next = { ...sc.customBindings };
                          delete next[item.action];
                          patchSettings("shortcuts", { customBindings: next });
                          showToast(`Reset ${item.label} to preset default`, "info");
                        }}
                      >
                        <RotateCcw size={12} />
                      </SettingsButton>
                    )}
                    <button
                      type="button"
                      className="press-scale"
                      onClick={() =>
                        setRecordingAction(isRecording ? null : item.action)
                      }
                      style={{
                        minWidth: 96,
                        height: 28,
                        padding: "0 10px",
                        borderRadius: 7,
                        border: isConflict
                          ? "1.5px solid #FF453A"
                          : isRecording
                          ? "1.5px solid var(--accent, #0A84FF)"
                          : "1px solid var(--border-strong, rgba(255,255,255,0.12))",
                        background: isRecording
                          ? "rgba(10,132,255,0.18)"
                          : "var(--fill-pill, rgba(255,255,255,0.07))",
                        color: "var(--text-primary)",
                        fontSize: 12,
                        fontWeight: 600,
                        fontFamily: "var(--font-mono)",
                        cursor: "pointer",
                        transform: isConflict ? "translateX(4px)" : "none",
                        transition: "transform 80ms ease, border-color 120ms ease",
                      }}
                    >
                      {isRecording ? "Press keys…" : effectiveBindings[item.action]}
                    </button>
                  </div>
                }
              />
            );
          })}
        </SettingsGroup>
      ))}

      <SettingsGroup title="Always Available (Reserved)">
        {[
          ["Open selected message", "Enter"],
          ["Back / Clear selection / Close modal", "Esc"],
          ["Switch to Account 1–9", "Ctrl+1 … Ctrl+9"],
          ["Switch Workspace 0–9", "Alt+0 … Alt+9"],
          ["Undo last mail action", "Ctrl+Z"],
          ["Open Settings", "Ctrl+,"],
          ["Settings Back / Forward", "Alt+← / Alt+→"],
        ].map(([label, keys]) => (
          <SettingsRow
            key={label}
            title={label}
            right={
              <kbd
                style={{
                  padding: "2px 8px",
                  borderRadius: 5,
                  fontSize: 11.5,
                  fontFamily: "var(--font-mono)",
                  background: "var(--fill-pill, rgba(255,255,255,0.07))",
                  color: "var(--text-secondary)",
                }}
              >
                {keys}
              </kbd>
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};
