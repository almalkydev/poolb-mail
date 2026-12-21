//! Complete `AppSettings` covering all 39 Settings sections of Poolb Mail.
//!
//! Zero secrets are stored inside `AppSettings`; all API keys, passwords, and tokens
//! live exclusively in `SecretVault` (Windows Credential Manager).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::ai::{AiCustomPreset, AiProviderKind, EmailClassifierKind, TriageGroup};
use super::calendar::ExtraTimeZone;
use super::common::{AccountId, TimestampMs, WorkspaceId};
use super::mail::{InboxTab, InboxTabKind, MailboxRole};
use super::mcp::{CliSettings, McpSettings};

/// Complete application settings snapshot shared lock-free across all subsystems.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AppSettings {
    pub schema_version: u32,
    // 1. General
    pub general: GeneralSettings,
    // 2. Accounts prefs (accounts list stored in AccountStore)
    pub accounts_prefs: AccountsSettings,
    // 3. Workspaces
    pub workspaces: WorkspacesSettings,
    // 4. Calendar
    pub calendar: CalendarSettings,
    // 5. Notifications
    pub notifications: NotificationSettings,
    // 6. Notch Actions
    pub notch_actions: NotchActionsSettings,
    // 7. Menu Bar / System Tray
    pub menu_bar: MenuBarSettings,
    // 8. Security & Privacy
    pub security: SecuritySettings,
    // 9. AI Hub
    pub ai: AiHubSettings,
    // 10. Auto Suggest Replies
    pub auto_suggest: AutoSuggestSettings,
    // 11. AI Providers
    pub ai_providers: AiProvidersSettings,
    // 12. AI Memory
    pub ai_memory: AiMemorySettings,
    // 13. Email Classifier
    pub classifier: ClassifierSettings,
    // 14. MCP
    pub mcp: McpSettings,
    // 15. Command Line
    pub cli: CliSettings,
    // 16. Ask AI
    pub ask_ai: AskAiSettings,
    // 17-22. Appearance, Layout, Sidebar, Inbox Tabs, Font, App Icon
    pub appearance: AppearanceSettings,
    // 23. Reading
    pub reading: ReadingSettings,
    // 24-25. Composing & Signatures prefs
    pub composing: ComposingSettings,
    // 26. Labels prefs
    pub labels_prefs: LabelsSettings,
    // 27. Folders prefs
    pub folders_prefs: FoldersSettings,
    // 28. Translation
    pub translation: TranslationSettings,
    // 29. Swipe & Hover
    pub swipe_and_hover: SwipeAndHoverSettings,
    // 30. Keyboard Shortcuts
    pub shortcuts: KeyboardShortcutSettings,
    // 31. Storage
    pub storage: StorageSettings,
    // 32. Backup
    pub backup: BackupSettings,
    // 33. Restore
    pub restore: RestoreSettings,
    // 34-35. Devices & Link Device
    pub devices: DevicesSettings,
    // 36. Software Update
    pub updates: SoftwareUpdateSettings,
    // 37-39. Diagnostics & About metadata
    pub diagnostics: DiagnosticsSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            schema_version: 1,
            general: GeneralSettings::default(),
            accounts_prefs: AccountsSettings::default(),
            workspaces: WorkspacesSettings::default(),
            calendar: CalendarSettings::default(),
            notifications: NotificationSettings::default(),
            notch_actions: NotchActionsSettings::default(),
            menu_bar: MenuBarSettings::default(),
            security: SecuritySettings::default(),
            ai: AiHubSettings::default(),
            auto_suggest: AutoSuggestSettings::default(),
            ai_providers: AiProvidersSettings::default(),
            ai_memory: AiMemorySettings::default(),
            classifier: ClassifierSettings::default(),
            mcp: McpSettings::default(),
            cli: CliSettings::default(),
            ask_ai: AskAiSettings::default(),
            appearance: AppearanceSettings::default(),
            reading: ReadingSettings::default(),
            composing: ComposingSettings::default(),
            labels_prefs: LabelsSettings::default(),
            folders_prefs: FoldersSettings::default(),
            translation: TranslationSettings::default(),
            swipe_and_hover: SwipeAndHoverSettings::default(),
            shortcuts: KeyboardShortcutSettings::default(),
            storage: StorageSettings::default(),
            backup: BackupSettings::default(),
            restore: RestoreSettings::default(),
            devices: DevicesSettings::default(),
            updates: SoftwareUpdateSettings::default(),
            diagnostics: DiagnosticsSettings::default(),
        }
    }
}

// ---------------------------------------------------------------------------
// 1. General
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct GeneralSettings {
    pub launch_at_login: bool,
    pub language: String,
    /// Undo time limit for archive/delete/move/label actions (`10 | 30 | 60 | 300` seconds).
    pub undo_time_limit_secs: u32,
    pub welcome_tour_completed: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            language: "en".to_string(),
            undo_time_limit_secs: 30,
            welcome_tour_completed: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 2. Accounts Preferences
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AccountsSettings {
    pub selected_account_id: Option<AccountId>,
    pub default_compose_account_id: Option<AccountId>,
}

// ---------------------------------------------------------------------------
// 3. Workspaces
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct WorkspacesSettings {
    pub active_workspace_id: Option<WorkspaceId>,
    pub all_accounts_show_unread: bool,
    pub workspace_focus_enabled: bool,
}

impl Default for WorkspacesSettings {
    fn default() -> Self {
        Self {
            active_workspace_id: None,
            all_accounts_show_unread: true,
            workspace_focus_enabled: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Calendar
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum CalendarViewMode {
    Day,
    #[default]
    Week,
    Month,
    Year,
    CustomDays,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct CalendarSettings {
    pub event_reminder_minutes: Option<u32>,
    pub default_view: CalendarViewMode,
    pub custom_day_count: u8,
    pub show_weekends: bool,
    pub show_declined: bool,
    pub show_week_numbers: bool,
    pub extra_time_zones: Vec<ExtraTimeZone>,
}

impl Default for CalendarSettings {
    fn default() -> Self {
        Self {
            event_reminder_minutes: Some(15),
            default_view: CalendarViewMode::Week,
            custom_day_count: 3,
            show_weekends: true,
            show_declined: false,
            show_week_numbers: false,
            extra_time_zones: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 5. Notifications
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct NotificationSettings {
    pub enabled: bool,
    #[ts(type = "number | null")]
    pub paused_until: Option<TimestampMs>,
    pub event_reminder_minutes: Option<u32>,
    /// Collapse into a single summary toast when more than N messages arrive in one sync batch.
    pub burst_collapse_threshold: u32,
    pub sound_enabled: bool,
}

impl Default for NotificationSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            paused_until: None,
            event_reminder_minutes: Some(15),
            burst_collapse_threshold: 3,
            sound_enabled: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 6. Notch Actions (Quick Notification Actions & HUD)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum NotchAction {
    None,
    #[default]
    Archive,
    MarkRead,
    Delete,
    Star,
    Snooze,
    Reply,
    Junk,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct NotchActionsSettings {
    pub enabled: bool,
    pub fit_to_email: bool,
    pub action_slots: [NotchAction; 3],
    pub important_only: bool,
    pub quiet_in_dnd: bool,
    pub quiet_while_presenting: bool,
    pub quiet_over_fullscreen: bool,
    pub quiet_on_call: bool,
}

impl Default for NotchActionsSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            fit_to_email: true,
            action_slots: [NotchAction::Archive, NotchAction::MarkRead, NotchAction::Delete],
            important_only: false,
            quiet_in_dnd: true,
            quiet_while_presenting: true,
            quiet_over_fullscreen: true,
            quiet_on_call: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 7. Menu Bar / System Tray
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconStyle {
    #[default]
    ColorAppIcon,
    MonochromeEnvelope,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TrayBadgeMode {
    #[default]
    AllUnread,
    ImportantOnly,
    Off,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct MenuBarSettings {
    pub show_in_tray: bool,
    pub minimize_to_tray_on_close: bool,
    pub icon_style: TrayIconStyle,
    pub badge_mode: TrayBadgeMode,
    pub global_hotkey: Option<String>,
    pub emails_listed: u8,
    pub waiting_on_you_first: bool,
}

impl Default for MenuBarSettings {
    fn default() -> Self {
        Self {
            show_in_tray: true,
            minimize_to_tray_on_close: true,
            icon_style: TrayIconStyle::ColorAppIcon,
            badge_mode: TrayBadgeMode::AllUnread,
            global_hotkey: Some("Ctrl+Alt+P".to_string()),
            emails_listed: 12,
            waiting_on_you_first: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 8. Security & Privacy
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct SecuritySettings {
    /// Default `false`: remote images are blocked and fetched via SSRF-safe `poolb-proxy://` only on opt-in.
    pub always_load_remote_images: bool,
    pub always_load_images_from_contacts: bool,
    pub block_tracking_pixels: bool,
    pub strip_url_tracking_params: bool,
    pub phishing_link_warnings: bool,
    /// Opt-in SSRF-guarded bookmark `<title>` fetcher (default `false`).
    pub fetch_bookmark_titles: bool,
    pub trusted_image_senders: Vec<String>,
}

impl Default for SecuritySettings {
    fn default() -> Self {
        Self {
            always_load_remote_images: false,
            always_load_images_from_contacts: false,
            block_tracking_pixels: true,
            strip_url_tracking_params: true,
            phishing_link_warnings: true,
            fetch_bookmark_titles: false,
            trusted_image_senders: Vec::new(),
        }
    }
}

// ---------------------------------------------------------------------------
// 9-16. AI Settings (Hub, Auto Suggest, Providers, Memory, Classifier, Ask AI)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AiHubSettings {
    pub enabled: bool,
    pub active_provider: AiProviderKind,
    pub selected_models: BTreeMap<String, String>,
    pub custom_base_url: Option<String>,
    pub custom_name: Option<String>,
    pub custom_preset: Option<AiCustomPreset>,
    pub custom_model: Option<String>,
}

impl Default for AiHubSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            active_provider: AiProviderKind::Gemini,
            selected_models: BTreeMap::new(),
            custom_base_url: None,
            custom_name: None,
            custom_preset: None,
            custom_model: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AutoSuggestSettings {
    pub enabled: bool,
}

impl Default for AutoSuggestSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderMode {
    SubscriptionCli,
    #[default]
    ApiKey,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AiProvidersSettings {
    pub preferred_mode: AiProviderMode,
    pub provider_models: BTreeMap<String, String>,
    pub gemini_fallback_enabled: bool,
}

impl Default for AiProvidersSettings {
    fn default() -> Self {
        Self {
            preferred_mode: AiProviderMode::ApiKey,
            provider_models: BTreeMap::new(),
            gemini_fallback_enabled: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AiMemorySettings {
    pub enabled: bool,
    /// Number of past reply examples shown to AI (`2` Fewer, `4` Standard, `6` More).
    pub examples_count: u8,
    pub allow_agentic_lookups: bool,
    pub ignored_recipients: Vec<String>,
}

impl Default for AiMemorySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            examples_count: 4,
            allow_agentic_lookups: true,
            ignored_recipients: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct ClassifierSettings {
    pub enabled: bool,
    pub kind: EmailClassifierKind,
    pub look_at_photos: bool,
    pub custom_base_url: Option<String>,
    pub custom_model: Option<String>,
    pub groups: Vec<TriageGroup>,
}

impl Default for ClassifierSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            kind: EmailClassifierKind::PrimaryAi,
            look_at_photos: false,
            custom_base_url: None,
            custom_model: None,
            groups: TriageGroup::defaults(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AskAiOpenMode {
    #[default]
    MainWindow,
    SeparateWindow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AnswerLength {
    Short,
    #[default]
    Balanced,
    Detailed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AskAiDefaultScope {
    #[default]
    AllAccounts,
    ViewedAccount,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AskAiSettings {
    pub open_mode: AskAiOpenMode,
    pub float_always_on_top: bool,
    pub show_chat_sidebar: bool,
    pub show_column_in_wide_layout: bool,
    pub answer_length: AnswerLength,
    pub suggest_follow_ups: bool,
    pub include_open_email: bool,
    pub default_search_scope: AskAiDefaultScope,
    pub custom_instructions: String,
    pub show_greeting: bool,
    pub enabled_starters: BTreeMap<String, bool>,
}

impl Default for AskAiSettings {
    fn default() -> Self {
        let mut starters = BTreeMap::new();
        starters.insert("needsReply".to_string(), true);
        starters.insert("catchUp".to_string(), true);
        starters.insert("urgent".to_string(), true);
        starters.insert("newsletters".to_string(), true);
        Self {
            open_mode: AskAiOpenMode::MainWindow,
            float_always_on_top: false,
            show_chat_sidebar: true,
            show_column_in_wide_layout: true,
            answer_length: AnswerLength::Balanced,
            suggest_follow_ups: true,
            include_open_email: true,
            default_search_scope: AskAiDefaultScope::AllAccounts,
            custom_instructions: String::new(),
            show_greeting: true,
            enabled_starters: starters,
        }
    }
}

// ---------------------------------------------------------------------------
// 17-22. Appearance, Theme, Surfaces, Layout, Sidebar, Inbox Tabs, Font, Icon
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ColorTheme {
    #[default]
    Dark,
    Light,
    System,
}

/// Optional Windows 11 DWM backdrop vibrancy (`None` = calibrated opaque flat surfaces default).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum VibrancyMaterial {
    #[default]
    None,
    Mica,
    MicaAlt,
    Acrylic,
}

/// The 5 customizable flat calibrated surface layers from `spec-ui.md` Section 1.2.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct SurfacePalette {
    pub frame: String,
    pub sidebar: String,
    pub list: String,
    pub reader: String,
    pub assistant: String,
}

impl SurfacePalette {
    /// Calibrated dark surface defaults: `#0A0A0A`, `#111111`, `#1A1A1A`, `#1A1A1A`, `#161616`.
    #[must_use]
    pub fn dark_default() -> Self {
        Self {
            frame: "#0A0A0A".to_string(),
            sidebar: "#111111".to_string(),
            list: "#1A1A1A".to_string(),
            reader: "#1A1A1A".to_string(),
            assistant: "#161616".to_string(),
        }
    }

    /// Calibrated light surface defaults: `#F4F4F4`, `#FBFBFB`, `#FFFFFF`, `#FFFFFF`, `#FBFBFB`.
    #[must_use]
    pub fn light_default() -> Self {
        Self {
            frame: "#F4F4F4".to_string(),
            sidebar: "#FBFBFB".to_string(),
            list: "#FFFFFF".to_string(),
            reader: "#FFFFFF".to_string(),
            assistant: "#FBFBFB".to_string(),
        }
    }
}

/// All 10 accent color presets from `spec-ui.md` Section 1.4.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AppAccent {
    #[default]
    Multicolour,
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Graphite,
    Custom,
}

impl AppAccent {
    #[must_use]
    pub const fn all() -> [Self; 10] {
        [
            Self::Multicolour,
            Self::Blue,
            Self::Purple,
            Self::Pink,
            Self::Red,
            Self::Orange,
            Self::Yellow,
            Self::Green,
            Self::Graphite,
            Self::Custom,
        ]
    }

    #[must_use]
    pub const fn hex(self) -> Option<&'static str> {
        match self {
            Self::Multicolour | Self::Custom => None,
            Self::Blue => Some("#007AFF"),
            Self::Purple => Some("#A64FA8"),
            Self::Pink => Some("#F74F9E"),
            Self::Red => Some("#FF5257"),
            Self::Orange => Some("#F7821C"),
            Self::Yellow => Some("#FFC700"),
            Self::Green => Some("#61BA45"),
            Self::Graphite => Some("#8C8C8C"),
        }
    }
}

/// 8 user-selectable application typefaces.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AppFontChoice {
    #[default]
    System,
    Rounded,
    Serif,
    Monospaced,
    AvenirNext,
    HelveticaNeue,
    GillSans,
    Georgia,
}

/// 3 message list density modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ListDensity {
    Compact,
    #[default]
    Standard,
    Roomy,
}

/// 4 main window layout modes (`Panels | Wide | Spark | Minimal`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailLayoutStyle {
    #[default]
    Panels,
    Wide,
    Spark,
    Minimal,
}

/// 9 Poolb Mail dynamic taskbar/app icon variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AppIconVariant {
    #[default]
    Classic,
    Tinted,
    Leather,
    Blueprint,
    Cloud,
    Chrome,
    Comic,
    Airmail,
    Bold,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AccountListingMode {
    #[default]
    Open,
    Folded,
    DontList,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AccountIndicatorStyle {
    #[default]
    Picture,
    ColorLine,
}

/// Toggleable top shortcuts on the 64px activity rail (or top bar when rail hidden).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct RailShortcutsConfig {
    pub inbox: bool,
    pub important: bool,
    pub waiting: bool,
    pub snoozed: bool,
    pub calendar: bool,
    pub contacts: bool,
    pub notes: bool,
    pub bookmarks: bool,
}

impl Default for RailShortcutsConfig {
    fn default() -> Self {
        Self {
            inbox: true,
            important: false,
            waiting: false,
            snoozed: false,
            calendar: true,
            contacts: true,
            notes: true,
            bookmarks: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct AppearanceSettings {
    pub theme: ColorTheme,
    pub use_vibrancy: bool,
    pub vibrancy_material: VibrancyMaterial,
    pub surfaces_dark: SurfacePalette,
    pub surfaces_light: SurfacePalette,
    pub surface_text_overrides: BTreeMap<String, String>,
    pub accent: AppAccent,
    pub custom_accent_hex: String,
    pub font: AppFontChoice,
    /// `0.80..=1.60`
    pub zoom: f32,
    /// `0.80..=1.60`
    pub text_scale: f32,
    /// `0.80..=2.00`
    pub email_scale: f32,
    pub density: ListDensity,
    pub layout: MailLayoutStyle,
    pub app_icon: AppIconVariant,
    pub minimal_show_greeting: bool,
    pub minimal_show_dont_forget: bool,
    pub show_account_bar: bool,
    pub rail_shortcuts: RailShortcutsConfig,
    pub hidden_rail_account_ids: Vec<AccountId>,
    pub show_rail_unread_badges: bool,
    pub show_rail_add_account: bool,
    pub show_rail_version: bool,
    pub sidebar_show_account_header: bool,
    pub sidebar_mailbox_order: Vec<MailboxRole>,
    pub sidebar_hidden_mailboxes: Vec<MailboxRole>,
    pub sidebar_mailbox_account_listing: BTreeMap<String, AccountListingMode>,
    pub sidebar_all_inboxes_style: AccountIndicatorStyle,
    pub list_show_account_colors: bool,
    pub wide_show_label_badges: bool,
    pub wide_show_ask_ai: bool,
    pub inbox_tabs_enabled: bool,
    pub inbox_tabs_show_unread_counts: bool,
    pub inbox_tabs_show_all_tab: bool,
    pub inbox_tabs_disabled_defaults: Vec<InboxTabKind>,
    pub custom_inbox_tabs: Vec<InboxTab>,
    pub shows_settings_header: bool,
    pub sidebar_width: u16,
    pub list_width: u16,
}

impl Default for AppearanceSettings {
    fn default() -> Self {
        Self {
            theme: ColorTheme::Dark,
            use_vibrancy: false,
            vibrancy_material: VibrancyMaterial::None,
            surfaces_dark: SurfacePalette::dark_default(),
            surfaces_light: SurfacePalette::light_default(),
            surface_text_overrides: BTreeMap::new(),
            accent: AppAccent::Multicolour,
            custom_accent_hex: "#40C8E0".to_string(),
            font: AppFontChoice::System,
            zoom: 1.0,
            text_scale: 1.0,
            email_scale: 1.0,
            density: ListDensity::Standard,
            layout: MailLayoutStyle::Panels,
            app_icon: AppIconVariant::Classic,
            minimal_show_greeting: true,
            minimal_show_dont_forget: true,
            show_account_bar: true,
            rail_shortcuts: RailShortcutsConfig::default(),
            hidden_rail_account_ids: Vec::new(),
            show_rail_unread_badges: true,
            show_rail_add_account: true,
            show_rail_version: true,
            sidebar_show_account_header: false,
            sidebar_mailbox_order: vec![
                MailboxRole::Inbox,
                MailboxRole::Drafts,
                MailboxRole::Sent,
                MailboxRole::Archive,
                MailboxRole::Junk,
                MailboxRole::Trash,
                MailboxRole::Flagged,
                MailboxRole::Snoozed,
                MailboxRole::Scheduled,
                MailboxRole::All,
            ],
            sidebar_hidden_mailboxes: vec![
                MailboxRole::Important,
                MailboxRole::WaitingForReply,
                MailboxRole::All,
            ],
            sidebar_mailbox_account_listing: BTreeMap::new(),
            sidebar_all_inboxes_style: AccountIndicatorStyle::Picture,
            list_show_account_colors: true,
            wide_show_label_badges: true,
            wide_show_ask_ai: true,
            inbox_tabs_enabled: true,
            inbox_tabs_show_unread_counts: true,
            inbox_tabs_show_all_tab: false,
            inbox_tabs_disabled_defaults: Vec::new(),
            custom_inbox_tabs: Vec::new(),
            shows_settings_header: true,
            sidebar_width: 240,
            list_width: 340,
        }
    }
}

// ---------------------------------------------------------------------------
// 23. Reading
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReaderAlignment {
    #[default]
    Left,
    Center,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MarkAsReadDelay {
    #[default]
    Immediately,
    OneSec,
    ThreeSecs,
    FiveSecs,
    Manual,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum AfterRemoveAction {
    #[default]
    Next,
    Previous,
    BackToList,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct ReadingSettings {
    /// Preview lines in card row (`0..=4`).
    pub preview_lines: u8,
    pub show_sender_icons: bool,
    pub unread_row_tint: bool,
    pub show_sender_pictures: bool,
    pub reader_alignment: ReaderAlignment,
    pub dark_mode_for_emails: bool,
    pub mark_as_read_delay: MarkAsReadDelay,
    pub after_removing_message: AfterRemoveAction,
    pub group_conversations: bool,
    pub newest_email_first: bool,
}

impl Default for ReadingSettings {
    fn default() -> Self {
        Self {
            preview_lines: 2,
            show_sender_icons: true,
            unread_row_tint: true,
            show_sender_pictures: true,
            reader_alignment: ReaderAlignment::Left,
            dark_mode_for_emails: true,
            mark_as_read_delay: MarkAsReadDelay::Immediately,
            after_removing_message: AfterRemoveAction::Next,
            group_conversations: true,
            newest_email_first: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 24-25. Composing & Signatures
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ReplyOpenMode {
    #[default]
    InlineBelow,
    SeparateWindow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct ComposingSettings {
    pub default_account_id: Option<AccountId>,
    pub reply_open_mode: ReplyOpenMode,
    pub remind_forgotten_attachments: bool,
    pub attachment_keywords: Vec<String>,
    /// Undo Send window in seconds (`0 | 5 | 10 | 20 | 30`).
    pub undo_send_secs: u16,
    pub remind_follow_ups: bool,
    /// Follow-up nudge delay in days (`0 | 2 | 3 | 5 | 7`).
    pub follow_up_days: u8,
    pub signature_separator_dashes: bool,
}

impl Default for ComposingSettings {
    fn default() -> Self {
        Self {
            default_account_id: None,
            reply_open_mode: ReplyOpenMode::InlineBelow,
            remind_forgotten_attachments: true,
            attachment_keywords: vec![
                "attached".to_string(),
                "attachment".to_string(),
                "enclosed".to_string(),
                "see attached".to_string(),
            ],
            undo_send_secs: 10,
            remind_follow_ups: true,
            follow_up_days: 3,
            signature_separator_dashes: true,
        }
    }
}

// ---------------------------------------------------------------------------
// 26-28. Labels, Folders, Translation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct LabelsSettings {
    pub auto_label_new_mail: bool,
    pub show_in_message_list: bool,
    pub show_in_sidebar: bool,
}

impl Default for LabelsSettings {
    fn default() -> Self {
        Self {
            auto_label_new_mail: true,
            show_in_message_list: true,
            show_in_sidebar: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct FoldersSettings {
    pub show_in_sidebar: bool,
}

impl Default for FoldersSettings {
    fn default() -> Self {
        Self {
            show_in_sidebar: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct TranslationSettings {
    pub target_language: String,
    pub allow_ai_fallback: bool,
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            target_language: "en".to_string(),
            allow_ai_fallback: false,
        }
    }
}

// ---------------------------------------------------------------------------
// 29. Swipe & Hover
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum SwipeAction {
    #[default]
    None,
    Archive,
    Delete,
    ToggleRead,
    Star,
    Snooze,
    Move,
    Junk,
    Reply,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct SwipeAndHoverSettings {
    pub swipe_right_full: SwipeAction,
    pub swipe_right_second: SwipeAction,
    pub swipe_left_full: SwipeAction,
    pub swipe_left_second: SwipeAction,
    pub show_hover_buttons: bool,
    pub hover_actions: [SwipeAction; 3],
    pub move_target_folder: Option<String>,
}

impl Default for SwipeAndHoverSettings {
    fn default() -> Self {
        Self {
            swipe_right_full: SwipeAction::ToggleRead,
            swipe_right_second: SwipeAction::Snooze,
            swipe_left_full: SwipeAction::Archive,
            swipe_left_second: SwipeAction::Delete,
            show_hover_buttons: true,
            hover_actions: [
                SwipeAction::Archive,
                SwipeAction::Delete,
                SwipeAction::ToggleRead,
            ],
            move_target_folder: None,
        }
    }
}

// ---------------------------------------------------------------------------
// 30. Keyboard Shortcuts (4 Presets + 24 Customizable Actions)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutPreset {
    #[default]
    Poolb,
    AppleMail,
    Gmail,
    Superhuman,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum ShortcutAction {
    // Compose & Reply
    NewMessage,
    Reply,
    ReplyAll,
    Forward,
    Send,
    AttachFiles,
    WriteWithAi,
    // Triage
    Archive,
    Delete,
    ToggleRead,
    ToggleStar,
    Snooze,
    MoveToFolder,
    Labels,
    MarkJunk,
    // Navigation
    NextMessage,
    PreviousMessage,
    GoToInbox,
    GoToSent,
    GoToDrafts,
    // Search & AI
    SearchPalette,
    FindInMessage,
    ToggleAskAi,
    RefreshSync,
}

impl ShortcutAction {
    #[must_use]
    pub const fn all() -> [Self; 24] {
        [
            Self::NewMessage,
            Self::Reply,
            Self::ReplyAll,
            Self::Forward,
            Self::Send,
            Self::AttachFiles,
            Self::WriteWithAi,
            Self::Archive,
            Self::Delete,
            Self::ToggleRead,
            Self::ToggleStar,
            Self::Snooze,
            Self::MoveToFolder,
            Self::Labels,
            Self::MarkJunk,
            Self::NextMessage,
            Self::PreviousMessage,
            Self::GoToInbox,
            Self::GoToSent,
            Self::GoToDrafts,
            Self::SearchPalette,
            Self::FindInMessage,
            Self::ToggleAskAi,
            Self::RefreshSync,
        ]
    }
}

impl ShortcutPreset {
    /// Returns the complete 24-action default shortcut map for the chosen preset.
    #[must_use]
    pub fn default_bindings(self) -> BTreeMap<ShortcutAction, String> {
        use ShortcutAction as A;
        let pairs: [(ShortcutAction, &str); 24] = match self {
            Self::Poolb => [
                (A::NewMessage, "Ctrl+N"),
                (A::Reply, "R"),
                (A::ReplyAll, "A"),
                (A::Forward, "F"),
                (A::Send, "Ctrl+Enter"),
                (A::AttachFiles, "Ctrl+Shift+A"),
                (A::WriteWithAi, "Ctrl+Shift+J"),
                (A::Archive, "E"),
                (A::Delete, "Delete"),
                (A::ToggleRead, "U"),
                (A::ToggleStar, "S"),
                (A::Snooze, "H"),
                (A::MoveToFolder, "V"),
                (A::Labels, "L"),
                (A::MarkJunk, "!"),
                (A::NextMessage, "J"),
                (A::PreviousMessage, "K"),
                (A::GoToInbox, "G I"),
                (A::GoToSent, "G T"),
                (A::GoToDrafts, "G D"),
                (A::SearchPalette, "Ctrl+K"),
                (A::FindInMessage, "Ctrl+F"),
                (A::ToggleAskAi, "Ctrl+J"),
                (A::RefreshSync, "Ctrl+Shift+N"),
            ],
            Self::AppleMail => [
                (A::NewMessage, "Ctrl+N"),
                (A::Reply, "Ctrl+R"),
                (A::ReplyAll, "Ctrl+Shift+R"),
                (A::Forward, "Ctrl+Shift+F"),
                (A::Send, "Ctrl+Shift+D"),
                (A::AttachFiles, "Ctrl+Shift+A"),
                (A::WriteWithAi, "Ctrl+Shift+J"),
                (A::Archive, "Ctrl+Shift+E"),
                (A::Delete, "Delete"),
                (A::ToggleRead, "Ctrl+Shift+U"),
                (A::ToggleStar, "Ctrl+Shift+L"),
                (A::Snooze, "H"),
                (A::MoveToFolder, "V"),
                (A::Labels, "L"),
                (A::MarkJunk, "Ctrl+Shift+J"),
                (A::NextMessage, "ArrowDown"),
                (A::PreviousMessage, "ArrowUp"),
                (A::GoToInbox, "Ctrl+1"),
                (A::GoToSent, "Ctrl+2"),
                (A::GoToDrafts, "Ctrl+3"),
                (A::SearchPalette, "Ctrl+Alt+F"),
                (A::FindInMessage, "Ctrl+F"),
                (A::ToggleAskAi, "Ctrl+J"),
                (A::RefreshSync, "Ctrl+Shift+N"),
            ],
            Self::Gmail => [
                (A::NewMessage, "C"),
                (A::Reply, "R"),
                (A::ReplyAll, "A"),
                (A::Forward, "F"),
                (A::Send, "Ctrl+Enter"),
                (A::AttachFiles, "Ctrl+Shift+A"),
                (A::WriteWithAi, "Ctrl+Shift+J"),
                (A::Archive, "E"),
                (A::Delete, "#"),
                (A::ToggleRead, "Shift+U"),
                (A::ToggleStar, "S"),
                (A::Snooze, "B"),
                (A::MoveToFolder, "V"),
                (A::Labels, "L"),
                (A::MarkJunk, "!"),
                (A::NextMessage, "J"),
                (A::PreviousMessage, "K"),
                (A::GoToInbox, "G I"),
                (A::GoToSent, "G T"),
                (A::GoToDrafts, "G D"),
                (A::SearchPalette, "/"),
                (A::FindInMessage, "Ctrl+F"),
                (A::ToggleAskAi, "Ctrl+J"),
                (A::RefreshSync, "Ctrl+Shift+N"),
            ],
            Self::Superhuman => [
                (A::NewMessage, "C"),
                (A::Reply, "R"),
                (A::ReplyAll, "A"),
                (A::Forward, "F"),
                (A::Send, "Ctrl+Enter"),
                (A::AttachFiles, "Ctrl+Shift+A"),
                (A::WriteWithAi, "Ctrl+Shift+J"),
                (A::Archive, "E"),
                (A::Delete, "#"),
                (A::ToggleRead, "U"),
                (A::ToggleStar, "S"),
                (A::Snooze, "H"),
                (A::MoveToFolder, "V"),
                (A::Labels, "L"),
                (A::MarkJunk, "!"),
                (A::NextMessage, "J"),
                (A::PreviousMessage, "K"),
                (A::GoToInbox, "G I"),
                (A::GoToSent, "G T"),
                (A::GoToDrafts, "G D"),
                (A::SearchPalette, "/"),
                (A::FindInMessage, "Ctrl+F"),
                (A::ToggleAskAi, "Ctrl+J"),
                (A::RefreshSync, "Ctrl+Shift+N"),
            ],
        };
        pairs
            .into_iter()
            .map(|(k, v)| (k, v.to_string()))
            .collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct KeyboardShortcutSettings {
    pub preset: ShortcutPreset,
    pub custom_bindings: BTreeMap<ShortcutAction, String>,
}

impl KeyboardShortcutSettings {
    /// Resolves effective bindings: preset defaults overlaid with any user custom overrides.
    #[must_use]
    pub fn effective_bindings(&self) -> BTreeMap<ShortcutAction, String> {
        let mut map = self.preset.default_bindings();
        for (action, combo) in &self.custom_bindings {
            map.insert(*action, combo.clone());
        }
        map
    }
}

// ---------------------------------------------------------------------------
// 31-39. Storage, Backup, Restore, Devices, Software Update, Diagnostics, About
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum MailKeepPeriod {
    Days30,
    Days90,
    Months6,
    #[default]
    Year1,
    Years2,
    Years5,
    Everything,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct StorageSettings {
    pub keep_mail_period: MailKeepPeriod,
    pub body_cache_limit_mb: u32,
    pub prefetch_on_metered: bool,
}

impl Default for StorageSettings {
    fn default() -> Self {
        Self {
            keep_mail_period: MailKeepPeriod::Year1,
            body_cache_limit_mb: 1024,
            prefetch_on_metered: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackupSchedule {
    #[default]
    Off,
    Daily,
    Weekly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum BackupRetentionMode {
    #[default]
    KeepLast30,
    ReplaceLast,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct BackupSettings {
    pub auto_backup_enabled: bool,
    pub backup_folder: Option<String>,
    pub schedule: BackupSchedule,
    pub schedule_hour: u8,
    pub retention_mode: BackupRetentionMode,
    pub include_attachments: bool,
    /// Credentials are EXCLUDED by default; explicit opt-in required.
    pub include_credentials_opt_in: bool,
    #[ts(type = "number | null")]
    pub last_backup_at: Option<TimestampMs>,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self {
            auto_backup_enabled: false,
            backup_folder: None,
            schedule: BackupSchedule::Off,
            schedule_hour: 3,
            retention_mode: BackupRetentionMode::KeepLast30,
            include_attachments: false,
            include_credentials_opt_in: false,
            last_backup_at: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct RestoreSettings {
    #[ts(type = "number | null")]
    pub last_restore_at: Option<TimestampMs>,
    pub undo_backup_path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct PairedDevice {
    pub id: String,
    pub name: String,
    pub platform: String,
    #[ts(type = "number")]
    pub paired_at: TimestampMs,
    #[ts(type = "number | null")]
    pub last_sync_at: Option<TimestampMs>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct DevicesSettings {
    pub sync_enabled: bool,
    pub device_id: String,
    pub device_name: String,
    pub paired_devices: Vec<PairedDevice>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct SoftwareUpdateSettings {
    pub check_automatically: bool,
    pub download_and_install_automatically: bool,
    #[ts(type = "number | null")]
    pub last_checked_at: Option<TimestampMs>,
    pub channel: UpdateChannel,
}

impl Default for SoftwareUpdateSettings {
    fn default() -> Self {
        Self {
            check_automatically: true,
            download_and_install_automatically: false,
            last_checked_at: None,
            channel: UpdateChannel::Stable,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[serde(default)]
pub struct DiagnosticsSettings {
    pub verbose_logging: bool,
    pub redact_diagnostics: bool,
}

impl Default for DiagnosticsSettings {
    fn default() -> Self {
        Self {
            verbose_logging: false,
            redact_diagnostics: true,
        }
    }
}

/// Read-only application identity metadata rendered in Settings -> About.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
pub struct AboutInfo {
    pub app_name: String,
    pub version: String,
    pub target_os: String,
    pub license: String,
    pub website_url: String,
    pub repository_url: String,
}

impl Default for AboutInfo {
    fn default() -> Self {
        Self {
            app_name: "Poolb Mail".to_string(),
            version: env!("CARGO_PKG_VERSION").to_string(),
            target_os: std::env::consts::OS.to_string(),
            license: "MIT".to_string(),
            website_url: "https://poolb.app".to_string(),
            repository_url: "https://github.com/poolb-mail/poolb-mail".to_string(),
        }
    }
}
