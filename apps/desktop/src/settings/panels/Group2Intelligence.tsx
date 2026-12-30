import React, { useEffect, useState } from "react";
import {
  ArrowDown,
  ArrowUp,
  Brain,
  Check,
  ChevronDown,
  ChevronRight,
  Cpu,
  ExternalLink,
  KeyRound,
  Lock,
  MessageSquareReply,
  Plug,
  Plus,
  RefreshCw,
  ShieldCheck,
  Sparkles,
  Terminal,
  Trash2,
  WandSparkles,
} from "lucide-react";
import type {
  AiProviderKind,
  AiProviderMode,
  AnswerLength,
  AskAiDefaultScope,
  AskAiOpenMode,
  EmailClassifierKind,
  McpCapabilityMatrix,
  TriageGroup,
} from "../../lib/bindings";
import { SECTION_BY_ID } from "../registry";
import { useSettingsCtx } from "../SettingsContext";
import {
  CopyButton,
  SettingsButton,
  SettingsCard,
  SettingsGroup,
  SettingsHeader,
  SettingsInput,
  SettingsModal,
  SettingsPasswordInput,
  SettingsRow,
  SettingsSelect,
  SettingsTextArea,
  SettingsToggle,
  StatusBadge,
} from "../SettingsControls";
import {
  AI_CUSTOM_PRESETS,
  AI_PROVIDER_META,
  DEFAULT_TRIAGE_GROUPS,
  SHORTCUT_PRESET_DEFAULTS,
  formatRelativeTime,
} from "../types";

// ===========================================================================
// 9. AI HUB
// ===========================================================================

export const AiHubPanel: React.FC = () => {
  const { settings, patchSettings, navigate, aiProviders } = useSettingsCtx();
  const meta = SECTION_BY_ID.ai;
  const activeInfo = aiProviders.find((p) => p.provider === settings.ai.activeProvider);
  const activeMeta = AI_PROVIDER_META[settings.ai.activeProvider];

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup>
        <SettingsRow
          iconTint="purple"
          icon={<Sparkles size={14} color="#FFF" />}
          title="Enable AI features"
          description="Show Ask AI, email summaries, auto-suggested replies, and inline writing tools."
          right={
            <SettingsToggle
              checked={settings.ai.enabled}
              onChange={(enabled) => patchSettings("ai", { enabled })}
            />
          }
        />
        <SettingsRow
          iconTint={activeMeta.tint}
          icon={<Cpu size={14} color="#FFF" />}
          title="Active AI Provider"
          description={
            activeInfo?.status === "ready"
              ? `Model: ${activeInfo.activeModel || activeMeta.defaultModel || "Auto"}`
              : "Configure an API key, Ollama, or local CLI plan in AI Providers."
          }
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <SettingsSelect<AiProviderKind>
                width={154}
                value={settings.ai.activeProvider}
                options={(Object.keys(AI_PROVIDER_META) as AiProviderKind[]).map((k) => ({
                  value: k,
                  label: AI_PROVIDER_META[k].displayName,
                }))}
                onChange={(activeProvider) => patchSettings("ai", { activeProvider })}
              />
              <SettingsButton size="sm" onClick={() => navigate("ai_providers")}>
                Configure
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Always-On Privacy Guardrails">
        <SettingsRow
          iconTint="teal"
          icon={<ShieldCheck size={14} color="#FFF" />}
          title="OTP / 2FA & Password Reset Shield"
          description="Automatically hides sign-in codes, magic links, and password resets (32 patterns) from all AI tools."
          right={<StatusBadge tone="green">Enforced</StatusBadge>}
        />
        <SettingsRow
          iconTint="red"
          icon={<Lock size={14} color="#FFF" />}
          title="Trash Exclusion & Untrusted Content Framing"
          description="Trash is never accessible to AI or MCP, and email prose is framed strictly as untrusted data."
          right={<StatusBadge tone="green">Enforced</StatusBadge>}
        />
        <SettingsRow
          iconTint="blue"
          icon={<Sparkles size={14} color="#FFF" />}
          title="Streaming Responses"
          description="Low-latency Server-Sent Events streaming over Rust reqwest with 90s idle timeout."
          right={<StatusBadge tone="blue">SSE Live</StatusBadge>}
        />
      </SettingsGroup>

      <SettingsGroup title="AI Subsystems">
        {(
          [
            ["ask_ai", "Ask AI", "Panel placement, custom instructions, starters, and 5 rewrite styles"],
            ["auto_suggest", "Auto Suggest Replies", "3 single-click reply stances for human emails"],
            ["ai_providers", "AI Providers", "11 providers: OpenAI, Claude, Gemini Free, Grok, 7 Custom presets, 6 CLIs"],
            ["ai_memory", "AI Memory", "On-device Sent-mail TF-IDF writing style & recipient habits"],
            ["email_classifier", "Email Classifier", "Tier-1 local + Tier-2 AI triage across up to 24 groups"],
            ["mcp", "MCP Server", "Loopback 127.0.0.1:47800 server & 6 one-click client installers"],
          ] as const
        ).map(([id, title, desc]) => (
          <SettingsRow
            key={id}
            iconTint={SECTION_BY_ID[id].tint}
            iconName={SECTION_BY_ID[id].iconName}
            title={title}
            description={desc}
            onClick={() => navigate(id)}
            chevron
          />
        ))}
      </SettingsGroup>
    </>
  );
};

// ===========================================================================
// 10. AUTO SUGGEST REPLIES
// ===========================================================================

export const AutoSuggestPanel: React.FC = () => {
  const { settings, patchSettings, navigate } = useSettingsCtx();
  const meta = SECTION_BY_ID.auto_suggest;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup>
        <SettingsRow
          iconTint="blue"
          icon={<MessageSquareReply size={14} color="#FFF" />}
          title="Suggest replies automatically"
          description="When you open an unanswered human email in Primary (or from support@), show 3 short reply stances immediately."
          right={
            <SettingsToggle
              checked={settings.autoSuggest.enabled}
              onChange={(enabled) => patchSettings("autoSuggest", { enabled })}
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="How Scope & Style Matching Work">
        <SettingsRow
          title="Automatic Scope"
          description="Triggers only on Primary human conversations and support@ threads. Automatically skips newsletters, promotions, receipts, security codes, and no-reply@ senders."
          right={<StatusBadge tone="blue">Primary + Support</StatusBadge>}
        />
        <SettingsRow
          title="Style & Tone Matching"
          description="Uses your local AI Memory (up to 4 past replies to similar senders) so suggested stances match how you commit or ask follow-ups."
          right={
            <SettingsButton size="sm" onClick={() => navigate("ai_memory")}>
              AI Memory
            </SettingsButton>
          }
        />
      </SettingsGroup>

      <SettingsCard padding="14px">
        <div style={{ fontSize: 11.5, color: "var(--text-secondary)", marginBottom: 8 }}>
          Preview of inline suggestion chips:
        </div>
        <div style={{ display: "flex", flexWrap: "wrap", gap: 8 }}>
          {[
            "1. Sounds great — count me in",
            "2. Interested, can you share details?",
            "3. Passing on this one, thanks",
          ].map((chip) => (
            <span
              key={chip}
              style={{
                padding: "6px 12px",
                borderRadius: 999,
                fontSize: 12,
                fontWeight: 500,
                background: "rgba(191, 90, 242, 0.14)",
                border: "1px solid rgba(191, 90, 242, 0.35)",
                color: "var(--text-primary, #FFF)",
              }}
            >
              {chip}
            </span>
          ))}
        </div>
      </SettingsCard>
    </>
  );
};

// ===========================================================================
// 11. AI PROVIDERS (ALL 11 PROVIDERS + 7 CUSTOM PRESETS + FREE GEMINI WIZARD)
// ===========================================================================

const HTTP_PROVIDERS: AiProviderKind[] = ["gemini", "open_ai", "anthropic", "xai", "custom"];
const CLI_PROVIDERS: AiProviderKind[] = [
  "claude_code",
  "codex",
  "antigravity",
  "grok_cli",
  "fx",
  "open_code",
];

export const AiProvidersPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    aiProviders,
    saveAiApiKey,
    removeAiApiKey,
    testAiProvider,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.ai_providers;

  const [freeWizardOpen, setFreeWizardOpen] = useState(false);
  const [freeGeminiKey, setFreeGeminiKey] = useState("");
  const [freeConnecting, setFreeConnecting] = useState(false);
  const [freeError, setFreeError] = useState<string | null>(null);

  const [draftKeys, setDraftKeys] = useState<Record<string, string>>({});
  const [testingId, setTestingId] = useState<AiProviderKind | null>(null);

  const [customName, setCustomName] = useState(settings.ai.customName ?? "");
  const [customBaseUrl, setCustomBaseUrl] = useState(
    settings.ai.customBaseUrl ?? "http://localhost:11434/v1"
  );
  const [customModel, setCustomModel] = useState(settings.ai.customModel ?? "");

  const getInfo = (kind: AiProviderKind) =>
    aiProviders.find((p) => p.provider === kind);

  const handleSaveKey = async (provider: AiProviderKind) => {
    const key = (draftKeys[provider] ?? "").trim();
    if (!key && provider !== "custom") {
      showToast("Enter an API key first", "warning");
      return;
    }
    const res = await saveAiApiKey(
      provider,
      key,
      provider === "custom" ? customBaseUrl.trim() : null,
      provider === "custom" ? customName.trim() || "Custom AI" : null
    );
    if (res.ok) {
      setDraftKeys((prev) => ({ ...prev, [provider]: "" }));
      showToast(`${AI_PROVIDER_META[provider].displayName} saved to Credential Manager`, "success");
    } else {
      showToast(res.error ?? "Failed to validate API key", "error");
    }
  };

  const handleTest = async (provider: AiProviderKind) => {
    setTestingId(provider);
    try {
      const res = await testAiProvider(provider);
      showToast(res.detail, res.ok ? "success" : "error");
    } finally {
      setTestingId(null);
    }
  };

  const handleConnectFreeGemini = async () => {
    if (!freeGeminiKey.trim()) {
      setFreeError("Paste your Google AI Studio API key (starts with AIza).");
      return;
    }
    setFreeConnecting(true);
    setFreeError(null);
    try {
      const res = await saveAiApiKey("gemini", freeGeminiKey.trim());
      if (res.ok) {
        patchSettings("ai", { activeProvider: "gemini", enabled: true });
        setFreeGeminiKey("");
        setFreeWizardOpen(false);
        showToast("Connected free Google Gemini key!", "success");
      } else {
        setFreeError(res.error ?? "Could not verify that Gemini key.");
      }
    } finally {
      setFreeConnecting(false);
    }
  };

  const applyCustomPreset = (presetInfo: (typeof AI_CUSTOM_PRESETS)[number]) => {
    setCustomName(presetInfo.displayName);
    setCustomBaseUrl(presetInfo.baseUrl);
    if (presetInfo.recommendedModel) setCustomModel(presetInfo.recommendedModel);
    patchSettings("ai", {
      customPreset: presetInfo.preset,
      customName: presetInfo.displayName,
      customBaseUrl: presetInfo.baseUrl,
      customModel: presetInfo.recommendedModel ?? settings.ai.customModel,
    });
    showToast(`Applied ${presetInfo.displayName} preset`, "info");
  };

  const geminiInfo = getInfo("gemini");

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      {/* 2-Card Mode Switcher */}
      <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 10 }}>
        {(
          [
            {
              mode: "api_key" as AiProviderMode,
              title: "API Keys & Local Servers",
              desc: "OpenAI, Claude, Gemini, Grok, Ollama, LM Studio & 7 presets",
              icon: <KeyRound size={16} />,
            },
            {
              mode: "subscription_cli" as AiProviderMode,
              title: "Use a Plan You Have (CLI)",
              desc: "Claude Code, Codex, Antigravity, Grok CLI, fx & OpenCode",
              icon: <Terminal size={16} />,
            },
          ] as const
        ).map((card) => {
          const active = settings.aiProviders.preferredMode === card.mode;
          return (
            <button
              key={card.mode}
              type="button"
              onClick={() =>
                patchSettings("aiProviders", { preferredMode: card.mode })
              }
              style={{
                textAlign: "left",
                padding: "13px 14px",
                borderRadius: 12,
                cursor: "pointer",
                border: active
                  ? "1.5px solid var(--accent, #0A84FF)"
                  : "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                background: active
                  ? "rgba(10, 132, 255, 0.12)"
                  : "var(--surface-settings-card, rgba(255,255,255,0.055))",
                color: "var(--text-primary, #FFF)",
                display: "flex",
                flexDirection: "column",
                gap: 6,
              }}
            >
              <div style={{ display: "flex", alignItems: "center", gap: 8, fontWeight: 600, fontSize: 13 }}>
                {card.icon}
                <span>{card.title}</span>
              </div>
              <div style={{ fontSize: 11.5, color: "var(--text-secondary)", lineHeight: 1.4 }}>
                {card.desc}
              </div>
            </button>
          );
        })}
      </div>

      {/* Free Gemini Setup Banner */}
      <SettingsCard>
        <SettingsRow
          iconTint="blue"
          icon={<Sparkles size={14} color="#FFF" />}
          title="Free AI with Google Gemini"
          description="Google gives a free Gemini API key — no card, no payment. Stored strictly in Windows Credential Manager."
          right={
            <SettingsButton
              variant={geminiInfo?.keyHint.configured ? "subtle" : "accent"}
              onClick={() => setFreeWizardOpen(true)}
            >
              {geminiInfo?.keyHint.configured ? "Update Free Key" : "Set Up Free AI"}
            </SettingsButton>
          }
        />
      </SettingsCard>

      {/* HTTP API Providers */}
      <SettingsGroup
        title="HTTP API Providers (5)"
        footnote="Keys are stored in Windows Credential Manager (PoolbMail/ai-key/*) and never leave your machine except to the chosen provider endpoint."
      >
        {HTTP_PROVIDERS.filter((k) => k !== "custom").map((kind) => {
          const pMeta = AI_PROVIDER_META[kind];
          const info = getInfo(kind);
          const isActive = settings.ai.activeProvider === kind;
          const selectedModel =
            settings.ai.selectedModels[kind] ?? info?.activeModel ?? pMeta.defaultModel;

          return (
            <div key={kind} style={{ padding: "12px 14px", display: "flex", flexDirection: "column", gap: 9 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <span style={{ fontSize: 13.5, fontWeight: 600 }}>{pMeta.displayName}</span>
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    {pMeta.company}
                  </span>
                  {info?.status === "ready" ? (
                    <StatusBadge tone="green">Ready</StatusBadge>
                  ) : (
                    <StatusBadge tone="gray">Not Configured</StatusBadge>
                  )}
                  {isActive && <StatusBadge tone="purple">Active</StatusBadge>}
                </div>
                <div style={{ display: "flex", gap: 6 }}>
                    {!isActive && (
                      <SettingsButton
                        size="sm"
                        onClick={() => {
                          patchSettings("ai", { activeProvider: kind });
                          showToast(`Switched active AI provider to ${pMeta.displayName}`, "success");
                        }}
                      >
                        Use
                      </SettingsButton>
                    )}
                  <SettingsButton
                    size="sm"
                    disabled={testingId === kind}
                    onClick={() => handleTest(kind)}
                  >
                    {testingId === kind ? "Testing…" : "Test"}
                  </SettingsButton>
                </div>
              </div>

              <div style={{ display: "flex", gap: 8, alignItems: "center" }}>
                <SettingsPasswordInput
                  width="100%"
                  value={draftKeys[kind] ?? ""}
                  onChange={(v) => setDraftKeys((prev) => ({ ...prev, [kind]: v }))}
                  placeholder={
                    info?.keyHint.configured && info.keyHint.hint
                      ? `Saved (${info.keyHint.hint}) — enter new key to replace`
                      : pMeta.keyPlaceholder ?? "API Key"
                  }
                />
                <SettingsButton size="sm" variant="accent" onClick={() => handleSaveKey(kind)}>
                  Save
                </SettingsButton>
                {info?.keyHint.configured && (
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    aria-label={`Remove ${pMeta.displayName} API key`}
                    onClick={() => {
                      removeAiApiKey(kind);
                      showToast(`Removed ${pMeta.displayName} key`, "info");
                    }}
                  >
                    <Trash2 size={13} color="#FF453A" />
                  </SettingsButton>
                )}
              </div>

              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
                <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>Model</span>
                  <SettingsInput
                    width={220}
                    value={selectedModel}
                    onChange={(e) =>
                      patchSettings("ai", {
                        selectedModels: {
                          ...settings.ai.selectedModels,
                          [kind]: e.target.value,
                        },
                      })
                    }
                    style={{ height: 27, fontSize: 12 }}
                  />
                </div>
                {pMeta.keysUrl && (
                  <a
                    href={pMeta.keysUrl}
                    target="_blank"
                    rel="noreferrer"
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 4,
                      fontSize: 11.5,
                      color: "var(--palette-blue, #0A84FF)",
                      textDecoration: "none",
                    }}
                  >
                    <span>Get API key</span>
                    <ExternalLink size={11} />
                  </a>
                )}
              </div>

              {kind === "gemini" && (
                <div
                  style={{
                    display: "flex",
                    alignItems: "center",
                    justifyContent: "space-between",
                    paddingTop: 4,
                  }}
                >
                  <span style={{ fontSize: 11.5, color: "var(--text-secondary)" }}>
                    Automatic 4-model Gemini flash fallback on rate limits / timeouts
                  </span>
                  <SettingsToggle
                    checked={settings.aiProviders.geminiFallbackEnabled}
                    onChange={(geminiFallbackEnabled) =>
                      patchSettings("aiProviders", { geminiFallbackEnabled })
                    }
                  />
                </div>
              )}
            </div>
          );
        })}
      </SettingsGroup>

      {/* Custom OpenAI-Compatible Provider + 7 Built-in Presets */}
      <SettingsGroup
        title="Custom OpenAI-Compatible Server (7 Built-in Presets)"
        headerRight={
          settings.ai.activeProvider === "custom" ? (
            <StatusBadge tone="purple">Active</StatusBadge>
          ) : (
            <SettingsButton
              size="sm"
              onClick={() => patchSettings("ai", { activeProvider: "custom" })}
            >
              Use Custom
            </SettingsButton>
          )
        }
      >
        <div style={{ padding: "12px 14px", display: "flex", flexDirection: "column", gap: 10 }}>
          <div style={{ display: "flex", flexWrap: "wrap", gap: 6 }}>
            {AI_CUSTOM_PRESETS.map((preset) => {
              const selected = settings.ai.customPreset === preset.preset;
              return (
                <SettingsButton
                  key={preset.preset}
                  size="sm"
                  variant={selected ? "accent" : "subtle"}
                  onClick={() => applyCustomPreset(preset)}
                >
                  {preset.displayName}
                  {preset.isLocal ? " (Local)" : ""}
                </SettingsButton>
              );
            })}
          </div>
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1.6fr", gap: 8 }}>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.7, marginBottom: 4 }}>Provider Name</div>
              <SettingsInput
                placeholder="Ollama / OpenRouter"
                value={customName}
                onChange={(e) => setCustomName(e.target.value)}
              />
            </div>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.7, marginBottom: 4 }}>Base URL (/v1)</div>
              <SettingsInput
                placeholder="http://localhost:11434/v1"
                value={customBaseUrl}
                onChange={(e) => setCustomBaseUrl(e.target.value)}
              />
            </div>
          </div>
          <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 8 }}>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.7, marginBottom: 4 }}>Model ID</div>
              <SettingsInput
                placeholder="llama3.2 / deepseek-chat"
                value={customModel}
                onChange={(e) => setCustomModel(e.target.value)}
              />
            </div>
            <div>
              <div style={{ fontSize: 11.5, opacity: 0.7, marginBottom: 4 }}>
                API Key (Optional for Local)
              </div>
              <SettingsPasswordInput
                value={draftKeys.custom ?? ""}
                onChange={(v) => setDraftKeys((prev) => ({ ...prev, custom: v }))}
                placeholder="Optional key"
              />
            </div>
          </div>
          <div style={{ display: "flex", justifyContent: "flex-end", gap: 8 }}>
            <SettingsButton
              size="sm"
              disabled={testingId === "custom"}
              onClick={() => handleTest("custom")}
            >
              {testingId === "custom" ? "Checking…" : "Test Connection"}
            </SettingsButton>
            <SettingsButton
              size="sm"
              variant="accent"
              onClick={async () => {
                const url = customBaseUrl.trim();
                if (!/^https?:\/\/\S+/.test(url)) {
                  showToast("Base URL must start with http:// or https://", "warning");
                  return;
                }
                patchSettings("ai", {
                  customName: customName.trim() || "Custom AI",
                  customBaseUrl: url,
                  customModel: customModel.trim() || null,
                });
                await handleSaveKey("custom");
              }}
            >
              Save Custom Endpoint
            </SettingsButton>
          </div>
        </div>
      </SettingsGroup>

      {/* 6 Local CLI ACP Subscription Agents */}
      <SettingsGroup
        title="Local CLI Subscription ACP Agents (6)"
        footnote="Runs each local agent sandboxed in a Windows Job Object with strict tool whitelisting — filesystem, shell, and web permissions are always rejected."
      >
        {CLI_PROVIDERS.map((kind) => {
          const pMeta = AI_PROVIDER_META[kind];
          const info = getInfo(kind);
          const isActive = settings.ai.activeProvider === kind;
          const status = info?.status ?? "not_installed";
          const tone =
            status === "ready"
              ? "green"
              : status === "signed_out"
              ? "orange"
              : "gray";

          return (
            <SettingsRow
              key={kind}
              iconTint={pMeta.tint}
              icon={<Terminal size={13} color="#FFF" />}
              title={
                <span style={{ display: "flex", alignItems: "center", gap: 7 }}>
                  <span>{pMeta.displayName}</span>
                  <code style={{ fontSize: 11, opacity: 0.65 }}>{pMeta.binary}</code>
                  <StatusBadge tone={tone}>
                    {status === "ready"
                      ? "Detected on PATH"
                      : status === "signed_out"
                      ? "Signed Out"
                      : "Not Detected"}
                  </StatusBadge>
                  {isActive && <StatusBadge tone="purple">Active</StatusBadge>}
                </span>
              }
              description={pMeta.installHint}
              right={
                <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  {kind === "claude_code" && (
                    <SettingsSelect
                      width={96}
                      value={settings.ai.selectedModels.claude_code ?? "haiku"}
                      options={[
                        { value: "haiku", label: "haiku" },
                        { value: "sonnet", label: "sonnet" },
                        { value: "opus", label: "opus" },
                      ]}
                      onChange={(m) =>
                        patchSettings("ai", {
                          selectedModels: {
                            ...settings.ai.selectedModels,
                            claude_code: m,
                          },
                        })
                      }
                    />
                  )}
                  {pMeta.installHint && status !== "ready" && (
                    <CopyButton text={pMeta.installHint} label="Copy" size="sm" />
                  )}
                  <SettingsButton
                    size="sm"
                    disabled={testingId === kind}
                    onClick={() => handleTest(kind)}
                  >
                    Test
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant={isActive ? "accent" : "subtle"}
                    onClick={() => {
                      patchSettings("ai", { activeProvider: kind });
                      showToast(`Active AI provider set to ${pMeta.displayName}`, "success");
                    }}
                  >
                    {isActive ? "Active" : "Use"}
                  </SettingsButton>
                </div>
              }
            />
          );
        })}
      </SettingsGroup>

      {/* Guided Free Gemini Wizard Modal */}
      <SettingsModal
        open={freeWizardOpen}
        title="Set Up Free AI with Google Gemini"
        subtitle="Google gives a free Gemini key: no card, no payment. It's yours alone, and Poolb Mail keeps it in Windows Credential Manager."
        onClose={() => {
          setFreeWizardOpen(false);
          setFreeError(null);
        }}
        footer={
          <>
            <SettingsButton
              onClick={() => {
                setFreeWizardOpen(false);
                setFreeError(null);
              }}
            >
              Cancel
            </SettingsButton>
            <SettingsButton
              variant="accent"
              disabled={freeConnecting}
              onClick={handleConnectFreeGemini}
            >
              {freeConnecting ? "Verifying…" : "Test & Connect"}
            </SettingsButton>
          </>
        }
      >
        <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 12 }}>
            <div>
              <div style={{ fontSize: 13, fontWeight: 600 }}>Step 1 — Get your free key</div>
              <div style={{ fontSize: 12, color: "var(--text-secondary)" }}>
                Create a free API key in Google AI Studio.
              </div>
            </div>
            <a
              href="https://aistudio.google.com/apikey"
              target="_blank"
              rel="noreferrer"
              className="press-scale"
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: 6,
                height: 30,
                padding: "0 13px",
                borderRadius: 8,
                border: "1px solid var(--border-separator, rgba(255,255,255,0.09))",
                background: "var(--fill-pill, rgba(255,255,255,0.09))",
                color: "var(--text-primary, #FFFFFF)",
                fontSize: 12.5,
                fontWeight: 500,
                textDecoration: "none",
                whiteSpace: "nowrap",
              }}
            >
              <span>Open Google AI Studio</span>
              <ExternalLink size={12} />
            </a>
          </div>
          <div>
            <div style={{ fontSize: 13, fontWeight: 600, marginBottom: 6 }}>
              Step 2 — Paste your key
            </div>
            <SettingsPasswordInput
              value={freeGeminiKey}
              onChange={setFreeGeminiKey}
              onKeyDown={(e) => {
                if (e.key === "Enter" && !freeConnecting) {
                  void handleConnectFreeGemini();
                }
              }}
              placeholder="AIza…"
              ariaLabel="Google Gemini API Key"
            />
            {freeError && (
              <div style={{ fontSize: 11.5, color: "var(--text-error, #FF9E94)", marginTop: 6 }}>
                {freeError}
              </div>
            )}
          </div>
        </div>
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 12. AI MEMORY
// ===========================================================================

export const AiMemoryPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    writingProfile,
    rebuildAiMemory,
    forgetAllAiMemory,
    forgetRecipientMemory,
    allowRecipientMemory,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.ai_memory;
  const mem = settings.aiMemory;
  const [rebuilding, setRebuilding] = useState(false);
  const [confirmForgetAll, setConfirmForgetAll] = useState(false);
  const [blockInput, setBlockInput] = useState("");

  const addBlocked = () => {
    const clean = blockInput.trim().toLowerCase();
    if (!clean || /\s/.test(clean)) {
      showToast("Enter a valid email address or domain", "warning");
      return;
    }
    if (mem.ignoredRecipients.includes(clean)) {
      showToast(`${clean} is already blocked`, "warning");
      return;
    }
    forgetRecipientMemory(clean);
    setBlockInput("");
    showToast(`Excluded ${clean} from AI Memory`, "info");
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

      <SettingsGroup footnote="100% on-device TF-IDF indexing of your Sent mail. Nothing is uploaded unless a matching snippet is attached to a reply prompt.">
        <SettingsRow
          iconTint="pink"
          icon={<Brain size={14} color="#FFF" />}
          title="Learn from my sent mail"
          description={`Learned from ${writingProfile.totalSamples} sent emails · Last indexed ${formatRelativeTime(
            writingProfile.lastIndexedAt
          )}`}
          right={
            <SettingsToggle
              checked={mem.enabled}
              onChange={(enabled) => patchSettings("aiMemory", { enabled })}
            />
          }
        />
        <SettingsRow
          title="Index Maintenance"
          description="Rebuild the local TF-IDF index from Sent mail or wipe all learned records."
          right={
            <div style={{ display: "flex", gap: 8 }}>
              <SettingsButton
                size="sm"
                disabled={rebuilding}
                onClick={async () => {
                  setRebuilding(true);
                  try {
                    await rebuildAiMemory();
                    showToast("Rebuilt local AI Memory index", "success");
                  } catch (err) {
                    showToast(
                      err instanceof Error ? err.message : "Failed to rebuild AI Memory",
                      "error"
                    );
                  } finally {
                    setRebuilding(false);
                  }
                }}
              >
                <RefreshCw size={12} />
                <span>{rebuilding ? "Indexing…" : "Rebuild Index"}</span>
              </SettingsButton>
              <SettingsButton
                size="sm"
                variant="destructive"
                onClick={() => setConfirmForgetAll(true)}
              >
                Forget All
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="When Writing">
        <SettingsRow
          title="Past emails to show the AI"
          description="How many similar past replies to include as tone examples."
          right={
            <SettingsSelect
              width={150}
              value={String(mem.examplesCount)}
              options={[
                { value: "2", label: "Fewer (2)" },
                { value: "4", label: "Standard (4)" },
                { value: "6", label: "More (6)" },
              ]}
              onChange={(v) => patchSettings("aiMemory", { examplesCount: Number(v) })}
            />
          }
        />
        <SettingsRow
          title="Let AI look things up while it writes"
          description="Allows search_past_replies, writing_style, and local mailbox lookup tools during reply drafting."
          right={
            <SettingsToggle
              checked={mem.allowAgenticLookups}
              onChange={(allowAgenticLookups) =>
                patchSettings("aiMemory", { allowAgenticLookups })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup title="How You Write (Extracted Style Profile)">
        <SettingsRow
          title="Usual Greeting"
          right={
            <span style={{ fontSize: 12.5, fontWeight: 500 }}>
              {writingProfile.skipsGreeting
                ? "Usually skips greeting"
                : writingProfile.globalGreeting ?? "Not enough samples"}
            </span>
          }
        />
        <SettingsRow
          title="Usual Sign-Off"
          right={
            <span style={{ fontSize: 12.5, fontWeight: 500 }}>
              {writingProfile.globalSignOff ?? "Not enough samples"}
            </span>
          }
        />
        <SettingsRow
          title="Median Reply Length"
          right={
            <StatusBadge tone="purple">
              {writingProfile.medianWordCount > 0
                ? `${writingProfile.medianWordCount} words`
                : "—"}
            </StatusBadge>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="People You Write To Most">
        {writingProfile.topRecipients.length === 0 ? (
          <SettingsRow
            title="No recipient profiles yet"
            description="Rebuild the index after sending emails to see per-person habits."
          />
        ) : (
          writingProfile.topRecipients.map((r) => (
            <SettingsRow
              key={r.email}
              title={r.name ? `${r.name} (${r.email})` : r.email}
              description={`${r.sampleCount} replies · Greeting: ${
                r.skipsGreeting ? "none" : r.greeting ?? "varies"
              } · Sign-off: ${r.signOff ?? "varies"} · ~${r.medianWordCount} words`}
              right={
                <SettingsButton
                  size="sm"
                  onClick={() => {
                    forgetRecipientMemory(r.email);
                    showToast(`Forgot memory for ${r.email}`, "info");
                  }}
                >
                  Forget
                </SettingsButton>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsGroup title="Not Learning From (Blocklist)">
        <SettingsRow
          title="Exclude an email address"
          right={
            <div style={{ display: "flex", gap: 6 }}>
              <SettingsInput
                width={200}
                placeholder="person@company.com"
                value={blockInput}
                onChange={(e) => setBlockInput(e.target.value)}
                onKeyDown={(e) => e.key === "Enter" && addBlocked()}
              />
              <SettingsButton onClick={addBlocked}>Block</SettingsButton>
            </div>
          }
        />
        {mem.ignoredRecipients.map((email) => (
          <SettingsRow
            key={email}
            title={email}
            right={
              <SettingsButton
                size="sm"
                onClick={() => {
                  allowRecipientMemory(email);
                  showToast(`Re-enabled learning for ${email}`, "success");
                }}
              >
                Learn Again
              </SettingsButton>
            }
          />
        ))}
      </SettingsGroup>

      <SettingsModal
        open={confirmForgetAll}
        title="Forget all learned AI Memory?"
        subtitle="Deletes local TF-IDF reply vectors and disables learning. Your actual Sent emails are never touched."
        onClose={() => setConfirmForgetAll(false)}
        footer={
          <>
            <SettingsButton onClick={() => setConfirmForgetAll(false)}>Cancel</SettingsButton>
            <SettingsButton
              variant="destructive"
              onClick={() => {
                forgetAllAiMemory();
                setConfirmForgetAll(false);
                showToast("AI Memory cleared", "info");
              }}
            >
              Forget All
            </SettingsButton>
          </>
        }
      >
        <div style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
          You can re-enable and rebuild your local writing profile anytime.
        </div>
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 13. EMAIL CLASSIFIER (TIER-1 + TIER-2 + 19 DEFAULT / UP TO 24 GROUPS)
// ===========================================================================

export const EmailClassifierPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    navigate,
    classifierProgress,
    startClassifyInbox,
    stopClassifyInbox,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.email_classifier;
  const cls = settings.classifier;

  const [editingGroup, setEditingGroup] = useState<TriageGroup | null>(null);

  const saveGroup = () => {
    if (!editingGroup || !editingGroup.name.trim()) return;
    const exists = cls.groups.some((g) => g.id === editingGroup.id);
    const next = exists
      ? cls.groups.map((g) => (g.id === editingGroup.id ? editingGroup : g))
      : [...cls.groups, { ...editingGroup, sortOrder: cls.groups.length }];
    patchSettings("classifier", { groups: next });
    setEditingGroup(null);
    showToast(`Saved triage group "${editingGroup.name}"`, "success");
  };

  const moveGroup = (index: number, dir: -1 | 1) => {
    const next = [...cls.groups];
    const target = index + dir;
    if (target < 0 || target >= next.length) return;
    [next[index], next[target]] = [next[target], next[index]];
    patchSettings("classifier", {
      groups: next.map((g, i) => ({ ...g, sortOrder: i })),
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

      <SettingsCard>
        <SettingsRow
          iconTint="blue"
          iconName="layout-panel-left"
          title="Used by Minimal Home, Inbox Tabs, and AI Rules"
          description="Tier-1 local deterministic rules run in microseconds offline; Tier-2 batched AI triage refines custom groups."
          right={
            <div style={{ display: "flex", gap: 6 }}>
              <SettingsButton size="sm" onClick={() => navigate("inbox_tabs")}>
                Inbox Tabs
              </SettingsButton>
              <SettingsButton size="sm" onClick={() => navigate("layout")}>
                Layout
              </SettingsButton>
            </div>
          }
        />
      </SettingsCard>

      <SettingsGroup title="Classification Pipeline">
        <SettingsRow
          iconTint="orange"
          iconName="filter"
          title="Sort mail with AI (Tier-2 Triage)"
          description="Automatically assigns incoming mail into your smart triage groups."
          right={
            <SettingsToggle
              checked={cls.enabled}
              onChange={(enabled) => patchSettings("classifier", { enabled })}
            />
          }
        />
        <SettingsRow
          title="Split Inbox into Category Tabs"
          description="Quick shortcut for Settings → Inbox Tabs."
          right={
            <SettingsToggle
              checked={settings.appearance.inboxTabsEnabled}
              onChange={(inboxTabsEnabled) =>
                patchSettings("appearance", { inboxTabsEnabled })
              }
            />
          }
        />
        <SettingsRow
          title="Classifier Backend"
          right={
            <SettingsSelect<EmailClassifierKind>
              width={205}
              value={cls.kind}
              options={[
                { value: "primary_ai", label: "Your AI Provider (15/batch)" },
                { value: "jev", label: "Jev by TypeSafe (25/batch)" },
                { value: "custom", label: "Custom OpenAI-Compatible" },
                { value: "local_only", label: "Local Tier-1 Rules Only" },
              ]}
              onChange={(kind) => patchSettings("classifier", { kind })}
            />
          }
        />
        {cls.kind === "jev" && (
          <SettingsRow
            title="Look at attachment photos"
            description="Sends scaled previews for attachment-heavy emails with minimal body text."
            right={
              <SettingsToggle
                checked={cls.lookAtPhotos}
                onChange={(lookAtPhotos) => patchSettings("classifier", { lookAtPhotos })}
              />
            }
          />
        )}
        {cls.kind === "custom" && (
          <>
            <SettingsRow
              title="Custom Classifier Base URL"
              right={
                <SettingsInput
                  width={240}
                  placeholder="http://localhost:11434/v1"
                  value={cls.customBaseUrl ?? ""}
                  onChange={(e) =>
                    patchSettings("classifier", { customBaseUrl: e.target.value || null })
                  }
                />
              }
            />
            <SettingsRow
              title="Custom Classifier Model"
              right={
                <SettingsInput
                  width={200}
                  placeholder="llama3.2:3b"
                  value={cls.customModel ?? ""}
                  onChange={(e) =>
                    patchSettings("classifier", { customModel: e.target.value || null })
                  }
                />
              }
            />
          </>
        )}
        <SettingsRow
          title="Batch Re-classify Inbox"
          description={
            classifierProgress.running
              ? classifierProgress.total > 0
                ? `Sorting ${classifierProgress.processed} of ${classifierProgress.total} threads…`
                : "Sorting inbox threads…"
              : "Re-evaluate Inbox threads with your current triage groups."
          }
          right={
            classifierProgress.running ? (
              <SettingsButton variant="destructive" size="sm" onClick={stopClassifyInbox}>
                Stop
              </SettingsButton>
            ) : (
              <SettingsButton variant="accent" size="sm" onClick={startClassifyInbox}>
                Sort Now
              </SettingsButton>
            )
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title={`Triage Groups (${cls.groups.length} / 24)`}
        headerRight={
          <div style={{ display: "flex", gap: 6 }}>
            <SettingsButton
              size="sm"
              onClick={() => {
                patchSettings("classifier", { groups: DEFAULT_TRIAGE_GROUPS });
                showToast("Restored 19 default triage groups", "info");
              }}
            >
              Restore 19 Defaults
            </SettingsButton>
            <SettingsButton
              size="sm"
              variant="accent"
              disabled={cls.groups.length >= 24}
              onClick={() =>
                setEditingGroup({
                  id: `grp-${Date.now()}`,
                  name: "",
                  criteria: "",
                  isForPersonalMail: false,
                  showsInFull: false,
                  canWait: false,
                  sortOrder: cls.groups.length,
                })
              }
            >
              <Plus size={12} />
              <span>Add Group</span>
            </SettingsButton>
          </div>
        }
        footnote="Groups marked Personal Only are automatically protected against bulk newsletters and automated senders."
      >
        {cls.groups.map((grp, idx) => (
          <SettingsRow
            key={grp.id}
            title={
              <span style={{ display: "flex", alignItems: "center", gap: 6, flexWrap: "wrap" }}>
                <span>{grp.name}</span>
                {grp.isForPersonalMail && <StatusBadge tone="purple">Personal Only</StatusBadge>}
                {grp.showsInFull && <StatusBadge tone="blue">Show in Full</StatusBadge>}
                {grp.canWait && <StatusBadge tone="gray">Can Wait</StatusBadge>}
              </span>
            }
            description={grp.criteria}
            right={
              <div style={{ display: "flex", gap: 4 }}>
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Move ${grp.name} up`}
                  disabled={idx === 0}
                  onClick={() => moveGroup(idx, -1)}
                >
                  <ArrowUp size={13} />
                </SettingsButton>
                <SettingsButton
                  size="sm"
                  variant="ghost"
                  aria-label={`Move ${grp.name} down`}
                  disabled={idx === cls.groups.length - 1}
                  onClick={() => moveGroup(idx, 1)}
                >
                  <ArrowDown size={13} />
                </SettingsButton>
                <SettingsButton size="sm" onClick={() => setEditingGroup({ ...grp })}>
                  Edit
                </SettingsButton>
              </div>
            }
          />
        ))}
      </SettingsGroup>

      <SettingsModal
        open={Boolean(editingGroup)}
        title={
          editingGroup && cls.groups.some((g) => g.id === editingGroup.id)
            ? `Edit Group — ${editingGroup.name}`
            : "New Triage Group"
        }
        onClose={() => setEditingGroup(null)}
        footer={
          <>
            {editingGroup && cls.groups.some((g) => g.id === editingGroup.id) && (
              <SettingsButton
                variant="destructive"
                style={{ marginRight: "auto" }}
                onClick={() => {
                  patchSettings("classifier", {
                    groups: cls.groups.filter((g) => g.id !== editingGroup.id),
                  });
                  showToast(`Deleted triage group "${editingGroup.name}"`, "info");
                  setEditingGroup(null);
                }}
              >
                Delete
              </SettingsButton>
            )}
            <SettingsButton onClick={() => setEditingGroup(null)}>Cancel</SettingsButton>
            <SettingsButton
              variant="accent"
              disabled={!editingGroup?.name.trim()}
              onClick={saveGroup}
            >
              Save Group
            </SettingsButton>
          </>
        }
      >
        {editingGroup && (
          <div style={{ display: "flex", flexDirection: "column", gap: 12 }}>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>Group Name</div>
              <SettingsInput
                value={editingGroup.name}
                placeholder="e.g. Clients, Invoices, Travel"
                onChange={(e) => setEditingGroup({ ...editingGroup, name: e.target.value })}
              />
            </div>
            <div>
              <div style={{ fontSize: 12, marginBottom: 4, opacity: 0.75 }}>
                Natural-Language Criteria
              </div>
              <SettingsTextArea
                rows={3}
                value={editingGroup.criteria}
                placeholder="Describe what kind of emails belong in this group…"
                onChange={(e) => setEditingGroup({ ...editingGroup, criteria: e.target.value })}
              />
            </div>
            <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
              <input
                type="checkbox"
                checked={editingGroup.isForPersonalMail}
                onChange={(e) =>
                  setEditingGroup({ ...editingGroup, isForPersonalMail: e.target.checked })
                }
              />
              Personal human mail only (block bulk/automated mail)
            </label>
            <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
              <input
                type="checkbox"
                checked={editingGroup.showsInFull}
                onChange={(e) =>
                  setEditingGroup({ ...editingGroup, showsInFull: e.target.checked })
                }
              />
              Show expanded in full on Minimal Home
            </label>
            <label style={{ display: "flex", alignItems: "center", gap: 8, fontSize: 12.5 }}>
              <input
                type="checkbox"
                checked={editingGroup.canWait}
                onChange={(e) =>
                  setEditingGroup({ ...editingGroup, canWait: e.target.checked })
                }
              />
              Low urgency ("Can wait" bucket)
            </label>
          </div>
        )}
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 14. MCP SERVER (LOOPBACK 127.0.0.1:47800 + 6 CLIENT INSTALLERS + AUDIT LOG)
// ===========================================================================

export const McpPanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    accounts,
    mcpStatus,
    mcpClients,
    mcpAuditLog,
    rotateMcpToken,
    copyMcpToken,
    toggleMcpClientInstall,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.mcp;
  const mcp = settings.mcp;

  const [portInput, setPortInput] = useState(String(mcp.port));
  const [expandedClient, setExpandedClient] = useState<string | null>(null);
  const [confirmRotate, setConfirmRotate] = useState(false);

  useEffect(() => {
    setPortInput(String(mcp.port));
  }, [mcp.port]);

  const updateCap = (key: keyof McpCapabilityMatrix, value: boolean) => {
    patchSettings("mcp", {
      capabilities: {
        ...mcp.capabilities,
        [key]: value,
      },
    });
  };

  const applyPort = () => {
    const parsed = Number(portInput);
    if (!Number.isInteger(parsed) || parsed < 1024 || parsed > 65535) {
      showToast("Port must be between 1024 and 65535", "warning");
      return;
    }
    patchSettings("mcp", { port: parsed });
    showToast(`MCP loopback port updated to 127.0.0.1:${parsed}`, "success");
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

      <SettingsGroup title="Local Streamable HTTP Server">
        <SettingsRow
          iconTint="teal"
          icon={<Plug size={14} color="#FFF" />}
          title="Let AI apps use your mail (MCP Server)"
          description="Hard-bound strictly to 127.0.0.1 with Host/Origin CSRF checks and constant-time Bearer auth."
          right={
            <SettingsToggle
              checked={mcp.enabled}
              onChange={(enabled) => patchSettings("mcp", { enabled })}
            />
          }
        />
        <SettingsRow
          title="Server Status"
          description={
            mcpStatus.lastClientName
              ? `Last used by ${mcpStatus.lastClientName} · ${formatRelativeTime(
                  mcpStatus.lastActivityAt
                )}`
              : "No external MCP clients have connected yet."
          }
          right={
            <StatusBadge tone={mcp.enabled && mcpStatus.running ? "green" : "gray"}>
              {mcp.enabled && mcpStatus.running ? "Running" : "Stopped"}
            </StatusBadge>
          }
        />
        <SettingsRow
          title="Loopback Endpoint"
          description="Streamable HTTP (MCP 2025-06-18)"
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <code style={{ fontSize: 11.5, opacity: 0.85 }}>
                {`http://127.0.0.1:${mcp.port}/mcp`}
              </code>
              <CopyButton text={`http://127.0.0.1:${mcp.port}/mcp`} size="sm" />
            </div>
          }
        />
        <SettingsRow
          title="Port"
          right={
            <div style={{ display: "flex", gap: 6 }}>
              <SettingsInput
                width={96}
                value={portInput}
                onChange={(e) => setPortInput(e.target.value)}
              />
              <SettingsButton size="sm" onClick={applyPort}>
                Apply
              </SettingsButton>
            </div>
          }
        />
        <SettingsRow
          title="Bearer Token"
          description="Stored in Windows Credential Manager (mcp-token)."
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <code style={{ fontSize: 11.5, opacity: 0.8 }}>
                {mcp.tokenHint ?? mcpStatus.tokenHint.hint ?? "Not generated"}
              </code>
              <CopyButton onGetText={copyMcpToken} label="Copy" size="sm" />
              <SettingsButton size="sm" onClick={() => setConfirmRotate(true)}>
                Rotate
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title="Capabilities (Least-Privilege Matrix)"
        footnote="Trash and OTP/2FA sign-in emails are permanently hidden from MCP regardless of permissions."
      >
        <SettingsRow
          title="Search & read email"
          description="list_accounts, list_emails, search_emails, read_email, read_thread, list_folders, list_labels."
          right={<StatusBadge tone="green">Always When Enabled</StatusBadge>}
        />
        <SettingsRow
          title="Organize email"
          description="Archive, move, mark read/starred, snooze, and add/remove labels (max 200 per call)."
          right={
            <SettingsToggle
              checked={mcp.capabilities.organizeMail}
              onChange={(v) => updateCap("organizeMail", v)}
            />
          }
        />
        <SettingsRow
          title="Draft emails"
          description="Create, list, and revise drafts in Compose without sending."
          right={
            <SettingsToggle
              checked={mcp.capabilities.draftMail}
              onChange={(v) => updateCap("draftMail", v)}
            />
          }
        />
        <SettingsRow
          title={
            <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <span>Send email (AllowsSending)</span>
              <StatusBadge tone="orange">Default Off</StatusBadge>
            </span>
          }
          description="Allows external apps to dispatch or schedule emails via send_email / reply_to_email."
          right={
            <SettingsToggle
              checked={mcp.capabilities.sendMail}
              onChange={(v) => updateCap("sendMail", v)}
            />
          }
        />
        <SettingsRow
          title={
            <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <span>Permanent delete</span>
              <StatusBadge tone="red">High Risk</StatusBadge>
            </span>
          }
          description="Allow permanent expunge beyond moving to Trash."
          right={
            <SettingsToggle
              checked={mcp.capabilities.deletePermanently}
              onChange={(v) => updateCap("deletePermanently", v)}
            />
          }
        />
        <SettingsRow
          title="Read Calendar"
          description="List upcoming meetings and schedule windows via list_calendar_events."
          right={
            <SettingsToggle
              checked={mcp.capabilities.readCalendar}
              onChange={(v) => updateCap("readCalendar", v)}
            />
          }
        />
        <SettingsRow
          title="Read Contacts"
          description="Look up people and VIP contacts via search_contacts."
          right={
            <SettingsToggle
              checked={mcp.capabilities.readContacts}
              onChange={(v) => updateCap("readContacts", v)}
            />
          }
        />
        <SettingsRow
          title="Read AI Memory"
          description="Query your local writing style and past reply memory via search_ai_memory."
          right={
            <SettingsToggle
              checked={mcp.capabilities.readAiMemory}
              onChange={(v) => updateCap("readAiMemory", v)}
            />
          }
        />
        <SettingsRow
          title="Modify Calendar Events"
          right={
            <SettingsToggle
              checked={mcp.capabilities.modifyCalendar}
              onChange={(v) => updateCap("modifyCalendar", v)}
            />
          }
        />
        <SettingsRow
          title="Require native confirmation for high-risk actions"
          description="Prompt in Poolb Mail before executing send_email or permanent deletions."
          right={
            <SettingsToggle
              checked={mcp.capabilities.confirmHighRiskActions}
              onChange={(v) => updateCap("confirmHighRiskActions", v)}
            />
          }
        />
      </SettingsGroup>

      {accounts.length > 0 && (
        <SettingsGroup title="Account Visibility">
          {accounts.map((acc) => {
            const visible = !mcp.hiddenAccountIds.includes(acc.id);
            return (
              <SettingsRow
                key={acc.id}
                title={acc.accountName || acc.email}
                description={acc.email}
                right={
                  <SettingsToggle
                    checked={visible}
                    onChange={(allow) => {
                      const hiddenAccountIds = allow
                        ? mcp.hiddenAccountIds.filter((id) => id !== acc.id)
                        : [...mcp.hiddenAccountIds, acc.id];
                      patchSettings("mcp", { hiddenAccountIds });
                    }}
                  />
                }
              />
            );
          })}
        </SettingsGroup>
      )}

      {/* 6 One-Click Client Installer Cards */}
      <SettingsGroup title="Connect an AI App (6 One-Click Installers)">
        {mcpClients.length === 0 ? (
          <SettingsRow
            title="No MCP client presets available"
            description="Client installers populate automatically once the desktop bridge connects."
          />
        ) : (
          mcpClients.map((client) => {
          const expanded = expandedClient === client.target;
          return (
            <div key={client.target} style={{ padding: "10px 14px" }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 10 }}>
                <div style={{ minWidth: 0 }}>
                  <div style={{ display: "flex", alignItems: "center", gap: 7 }}>
                    <span style={{ fontSize: 13.5, fontWeight: 600 }}>{client.displayName}</span>
                    {client.installed && <StatusBadge tone="green">Installed</StatusBadge>}
                  </div>
                  <div
                    style={{
                      fontSize: 11,
                      fontFamily: "var(--font-mono)",
                      color: "var(--text-secondary)",
                      overflow: "hidden",
                      textOverflow: "ellipsis",
                      whiteSpace: "nowrap",
                    }}
                  >
                    {client.configPath}
                  </div>
                </div>
                <div style={{ display: "flex", gap: 6, flexShrink: 0 }}>
                  <SettingsButton
                    size="sm"
                    variant="ghost"
                    onClick={() => setExpandedClient(expanded ? null : client.target)}
                  >
                    {expanded ? <ChevronDown size={13} /> : <ChevronRight size={13} />}
                    <span>Config</span>
                  </SettingsButton>
                  <SettingsButton
                    size="sm"
                    variant={client.installed ? "subtle" : "accent"}
                    onClick={async () => {
                      const wasInstalled = client.installed;
                      try {
                        await toggleMcpClientInstall(client.target, !wasInstalled);
                        showToast(
                          wasInstalled
                            ? `Removed Poolb Mail from ${client.displayName}`
                            : `Installed Poolb Mail MCP into ${client.displayName}`,
                          "success"
                        );
                      } catch (err) {
                        showToast(
                          err instanceof Error ? err.message : "MCP installer failed",
                          "error"
                        );
                      }
                    }}
                  >
                    {client.installed ? "Remove" : "Install"}
                  </SettingsButton>
                </div>
              </div>

              {expanded && (
                <div
                  style={{
                    marginTop: 8,
                    padding: 10,
                    borderRadius: 8,
                    background: "var(--surface-input, rgba(0,0,0,0.28))",
                    border: "1px solid var(--border-separator, rgba(255,255,255,0.08))",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                      marginBottom: 6,
                    }}
                  >
                    <span style={{ fontSize: 11, opacity: 0.65 }}>Set It Up by Hand</span>
                    <CopyButton text={client.manualSnippet} size="sm" />
                  </div>
                  <pre
                    style={{
                      margin: 0,
                      fontSize: 11.5,
                      fontFamily: "var(--font-mono)",
                      whiteSpace: "pre-wrap",
                      wordBreak: "break-all",
                      color: "var(--text-primary)",
                    }}
                  >
                    {client.manualSnippet}
                  </pre>
                </div>
              )}
            </div>
          );
        })
        )}
      </SettingsGroup>

      {/* Live MCP Audit Log */}
      <SettingsGroup title={`Recent MCP Activity (${mcpAuditLog.length})`}>
        {mcpAuditLog.length === 0 ? (
          <SettingsRow
            title="No MCP requests recorded yet"
            description="Every tool call from external AI clients is audited here with its decision and latency."
          />
        ) : (
          mcpAuditLog.slice(0, 15).map((entry) => (
            <SettingsRow
              key={entry.id}
              title={
                <span style={{ display: "flex", alignItems: "center", gap: 6 }}>
                  <code style={{ fontSize: 12 }}>{entry.toolName}</code>
                  <span style={{ fontSize: 11.5, opacity: 0.6 }}>by {entry.clientName}</span>
                </span>
              }
              description={`${entry.argsSummary || "no args"} · ${formatRelativeTime(
                entry.timestamp
              )} · ${entry.durationMs}ms`}
              right={
                <StatusBadge
                  tone={
                    entry.decision === "allowed" || entry.decision === "user_approved"
                      ? "green"
                      : "red"
                  }
                >
                  {entry.decision}
                </StatusBadge>
              }
            />
          ))
        )}
      </SettingsGroup>

      <SettingsModal
        open={confirmRotate}
        title="Rotate MCP Bearer Token?"
        subtitle="Any external app using the current token directly over HTTP will need the new token. Stdio clients fetch the updated token automatically from Windows Credential Manager."
        onClose={() => setConfirmRotate(false)}
        footer={
          <>
            <SettingsButton onClick={() => setConfirmRotate(false)}>Cancel</SettingsButton>
            <SettingsButton
              variant="destructive"
              onClick={async () => {
                try {
                  await rotateMcpToken();
                  setConfirmRotate(false);
                  showToast("Generated new 256-bit MCP Bearer token", "success");
                } catch (err) {
                  showToast(
                    err instanceof Error ? err.message : "Failed to rotate MCP token",
                    "error"
                  );
                }
              }}
            >
              Rotate Token
            </SettingsButton>
          </>
        }
      >
        <div style={{ fontSize: 12.5, color: "var(--text-secondary)" }}>
          The old token will be invalidated immediately.
        </div>
      </SettingsModal>
    </>
  );
};

// ===========================================================================
// 15. COMMAND LINE (CLI)
// ===========================================================================

export const CommandLinePanel: React.FC = () => {
  const {
    settings,
    patchSettings,
    accounts,
    cliTokenPreview,
    copyCliToken,
    rotateCliToken,
    installCliPath,
    showToast,
  } = useSettingsCtx();
  const meta = SECTION_BY_ID.command_line;
  const cli = settings.cli;
  const [installingPath, setInstallingPath] = useState(false);

  const updateCap = (key: keyof McpCapabilityMatrix, value: boolean) => {
    patchSettings("cli", {
      capabilities: { ...cli.capabilities, [key]: value },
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

      <SettingsGroup title="CLI Local IPC">
        <SettingsRow
          iconTint="gray"
          icon={<Terminal size={14} color="#FFF" />}
          title="Let the command line use your mail"
          description="Connects poolb.exe over an owner-only DACL Windows Named Pipe."
          right={
            <SettingsToggle
              checked={cli.enabled}
              onChange={(enabled) => patchSettings("cli", { enabled })}
            />
          }
        />
        <SettingsRow
          title="Windows User PATH"
          description="Adds %LOCALAPPDATA%\\PoolbMail\\bin so you can run `poolb` from any terminal."
          right={
            cli.installedOnPath ? (
              <StatusBadge tone="green">
                <Check size={10} /> Installed on PATH
              </StatusBadge>
            ) : (
              <SettingsButton
                variant="accent"
                size="sm"
                disabled={installingPath}
                onClick={async () => {
                  setInstallingPath(true);
                  try {
                    const ok = await installCliPath();
                    if (ok) showToast("Added poolb to User PATH", "success");
                  } catch (err) {
                    showToast(
                      err instanceof Error ? err.message : "Failed to update User PATH",
                      "error"
                    );
                  } finally {
                    setInstallingPath(false);
                  }
                }}
              >
                {installingPath ? "Adding…" : "Add to PATH"}
              </SettingsButton>
            )
          }
        />
        <SettingsRow
          title="CLI Bearer Token"
          description="Separate token from MCP, stored in Windows Credential Manager (cli-token)."
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
              <code style={{ fontSize: 11.5, opacity: 0.8 }}>{cliTokenPreview}</code>
              <CopyButton onGetText={copyCliToken} size="sm" />
              <SettingsButton
                size="sm"
                onClick={async () => {
                  try {
                    await rotateCliToken();
                    showToast("Rotated CLI token", "success");
                  } catch (err) {
                    showToast(
                      err instanceof Error ? err.message : "Failed to rotate CLI token",
                      "error"
                    );
                  }
                }}
              >
                Rotate
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Try It in PowerShell">
        {[
          "poolb inbox --unread --limit 10",
          'poolb search "from:finance has:attachment" --json',
          "poolb status",
        ].map((cmd) => (
          <SettingsRow
            key={cmd}
            title={<code style={{ fontSize: 12, fontFamily: "var(--font-mono)" }}>{cmd}</code>}
            right={<CopyButton text={cmd} size="sm" />}
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title="CLI Permissions">
        <SettingsRow
          title="Organize mail (archive, move, mark, snooze)"
          right={
            <SettingsToggle
              checked={cli.capabilities.organizeMail}
              onChange={(v) => updateCap("organizeMail", v)}
            />
          }
        />
        <SettingsRow
          title="Create & update drafts"
          right={
            <SettingsToggle
              checked={cli.capabilities.draftMail}
              onChange={(v) => updateCap("draftMail", v)}
            />
          }
        />
        <SettingsRow
          title="Send email from CLI"
          description="Default off for safety."
          right={
            <SettingsToggle
              checked={cli.capabilities.sendMail}
              onChange={(v) => updateCap("sendMail", v)}
            />
          }
        />
        <SettingsRow
          title="Require native confirmation before sending"
          description="Prompt in Poolb Mail before executing `poolb send` or `poolb reply`."
          right={
            <SettingsToggle
              checked={cli.capabilities.confirmHighRiskActions}
              onChange={(v) => updateCap("confirmHighRiskActions", v)}
            />
          }
        />
        <SettingsRow
          title="Read Calendar"
          description="Allow `poolb calendar` to list upcoming events."
          right={
            <SettingsToggle
              checked={cli.capabilities.readCalendar}
              onChange={(v) => updateCap("readCalendar", v)}
            />
          }
        />
        <SettingsRow
          title="Read Contacts"
          description="Allow `poolb contacts` to search your directory."
          right={
            <SettingsToggle
              checked={cli.capabilities.readContacts}
              onChange={(v) => updateCap("readContacts", v)}
            />
          }
        />
        <SettingsRow
          title="Read AI Memory"
          description="Allow `poolb ai --memory` to query learned writing style."
          right={
            <SettingsToggle
              checked={cli.capabilities.readAiMemory}
              onChange={(v) => updateCap("readAiMemory", v)}
            />
          }
        />
        <SettingsRow
          title="Modify Poolb Mail settings via CLI"
          right={
            <SettingsToggle
              checked={cli.capabilities.changeSettings}
              onChange={(v) => updateCap("changeSettings", v)}
            />
          }
        />
      </SettingsGroup>

      {accounts.length > 0 && (
        <SettingsGroup title="CLI Account Visibility">
          {accounts.map((acc) => {
            const visible = !cli.hiddenAccountIds.includes(acc.id);
            return (
              <SettingsRow
                key={acc.id}
                title={acc.accountName || acc.email}
                description={acc.email}
                right={
                  <SettingsToggle
                    checked={visible}
                    onChange={(allow) => {
                      const hiddenAccountIds = allow
                        ? cli.hiddenAccountIds.filter((id) => id !== acc.id)
                        : [...cli.hiddenAccountIds, acc.id];
                      patchSettings("cli", { hiddenAccountIds });
                    }}
                  />
                }
              />
            );
          })}
        </SettingsGroup>
      )}
    </>
  );
};

// ===========================================================================
// 16. ASK AI
// ===========================================================================

const STARTER_ITEMS = [
  { key: "needsReply", label: "What needs a reply?", tint: "blue" as const },
  { key: "catchUp", label: "Catch me up on today", tint: "orange" as const },
  { key: "urgent", label: "Anything urgent?", tint: "red" as const },
  { key: "newsletters", label: "Clear out newsletters", tint: "purple" as const },
];

const REWRITE_STYLE_INFO = [
  { label: "Sound Like Me", desc: "Matches your local AI Memory greeting, sign-off, and length", memory: true },
  { label: "Shorter", desc: "More direct while preserving every key point", memory: true },
  { label: "Friendlier", desc: "Warmer tone without adding fluff", memory: true },
  { label: "More Formal", desc: "Polished professional phrasing", memory: true },
  { label: "Fix Spelling & Grammar", desc: "Pure copy-edit changing nothing else", memory: false },
];

export const AskAiPanel: React.FC = () => {
  const { settings, patchSettings, navigate } = useSettingsCtx();
  const meta = SECTION_BY_ID.ask_ai;
  const ask = settings.askAi;

  return (
    <>
      <SettingsHeader
        tint={meta.tint}
        iconName={meta.iconName}
        title={meta.title}
        subtitle={meta.subtitle}
        visible={settings.appearance.showsSettingsHeader}
      />

      <SettingsGroup title="Opening & Placement">
        <SettingsRow
          iconTint="indigo"
          icon={<WandSparkles size={14} color="#FFF" />}
          title="Open Ask AI in"
          right={
            <SettingsSelect<AskAiOpenMode>
              width={168}
              value={ask.openMode}
              options={[
                { value: "main_window", label: "Main Window" },
                { value: "separate_window", label: "Separate Window" },
              ]}
              onChange={(openMode) => patchSettings("askAi", { openMode })}
            />
          }
        />
        <SettingsRow
          title="Keep Ask AI window always on top"
          right={
            <SettingsToggle
              checked={ask.floatAlwaysOnTop}
              onChange={(floatAlwaysOnTop) => patchSettings("askAi", { floatAlwaysOnTop })}
            />
          }
        />
        <SettingsRow
          title="Show earlier chats sidebar"
          right={
            <SettingsToggle
              checked={ask.showChatSidebar}
              onChange={(showChatSidebar) => patchSettings("askAi", { showChatSidebar })}
            />
          }
        />
        <SettingsRow
          title="Show Ask AI column in Wide List layout"
          right={
            <SettingsToggle
              checked={ask.showColumnInWideLayout}
              onChange={(showColumnInWideLayout) => {
                patchSettings("askAi", { showColumnInWideLayout });
                patchSettings("appearance", { wideShowAskAi: showColumnInWideLayout });
              }}
            />
          }
        />
        <SettingsRow
          title="Keyboard shortcut"
          right={
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <kbd
                style={{
                  padding: "2px 8px",
                  borderRadius: 5,
                  fontSize: 11.5,
                  fontFamily: "var(--font-mono)",
                  background: "var(--fill-pill, rgba(255,255,255,0.08))",
                  color: "var(--text-primary)",
                }}
              >
                {settings.shortcuts.customBindings.toggle_ask_ai ??
                  SHORTCUT_PRESET_DEFAULTS[settings.shortcuts.preset].toggle_ask_ai}
              </kbd>
              <SettingsButton size="sm" onClick={() => navigate("shortcuts")}>
                Change
              </SettingsButton>
            </div>
          }
        />
      </SettingsGroup>

      <SettingsGroup title="Answers & Context">
        <SettingsRow
          title="Answer length"
          right={
            <SettingsSelect<AnswerLength>
              width={150}
              value={ask.answerLength}
              options={[
                { value: "short", label: "Short" },
                { value: "balanced", label: "Balanced" },
                { value: "detailed", label: "Detailed" },
              ]}
              onChange={(answerLength) => patchSettings("askAi", { answerLength })}
            />
          }
        />
        <SettingsRow
          title="Suggest follow-up questions"
          description="Show 2–3 clickable next-step pills after each answer."
          right={
            <SettingsToggle
              checked={ask.suggestFollowUps}
              onChange={(suggestFollowUps) => patchSettings("askAi", { suggestFollowUps })}
            />
          }
        />
        <SettingsRow
          title="Ask about the open email"
          description="Automatically attach context from the currently open message."
          right={
            <SettingsToggle
              checked={ask.includeOpenEmail}
              onChange={(includeOpenEmail) => patchSettings("askAi", { includeOpenEmail })}
            />
          }
        />
        <SettingsRow
          title="Default search scope"
          right={
            <SettingsSelect<AskAiDefaultScope>
              width={185}
              value={ask.defaultSearchScope}
              options={[
                { value: "all_accounts", label: "All Accounts" },
                { value: "viewed_account", label: "Account You're Viewing" },
              ]}
              onChange={(defaultSearchScope) =>
                patchSettings("askAi", { defaultSearchScope })
              }
            />
          }
        />
      </SettingsGroup>

      <SettingsGroup
        title="Custom Instructions"
        footnote="Appended to Ask AI's system instructions unless it conflicts with safety guardrails."
      >
        <div style={{ padding: "12px 14px" }}>
          <SettingsTextArea
            rows={3}
            placeholder="e.g. Always highlight invoice totals in USD and call out deadlines first…"
            value={ask.customInstructions}
            onChange={(e) =>
              patchSettings("askAi", { customInstructions: e.target.value })
            }
          />
        </div>
      </SettingsGroup>

      <SettingsGroup title="Inline Compose Bar — 5 Rewrite Styles">
        {REWRITE_STYLE_INFO.map((st) => (
          <SettingsRow
            key={st.label}
            title={st.label}
            description={st.desc}
            right={
              <StatusBadge tone={st.memory ? "purple" : "gray"}>
                {st.memory ? "Uses AI Memory" : "Pure Copy-Edit"}
              </StatusBadge>
            }
          />
        ))}
      </SettingsGroup>

      <SettingsGroup title="Before Your First Question">
        <SettingsRow
          title="Show editorial serif greeting"
          description='"Good afternoon, <FirstName>" on empty Ask AI conversations.'
          right={
            <SettingsToggle
              checked={ask.showGreeting}
              onChange={(showGreeting) => patchSettings("askAi", { showGreeting })}
            />
          }
        />
        {STARTER_ITEMS.map((item) => (
          <SettingsRow
            key={item.key}
            iconTint={item.tint}
            icon={<Sparkles size={13} color="#FFF" />}
            title={item.label}
            right={
              <SettingsToggle
                checked={ask.enabledStarters[item.key] ?? true}
                onChange={(checked) =>
                  patchSettings("askAi", {
                    enabledStarters: {
                      ...ask.enabledStarters,
                      [item.key]: checked,
                    },
                  })
                }
              />
            }
          />
        ))}
      </SettingsGroup>
    </>
  );
};
