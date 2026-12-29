//! `poolb-core` — Frozen domain models, hexagonal async trait ports, security primitives,
//! and `ts-rs` typed IPC contracts for **Poolb Mail**.

pub mod crypto;
pub mod error;
pub mod ipc;
pub mod models;
pub mod ports;
pub mod redact;
pub mod secrets;
pub mod ssrf;

pub use error::{ErrorCode, ErrorPayload, PoolbError, PoolbResult};
pub use models::*;
pub use ports::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_defaults_match_design_and_security_specs() {
        let s = AppSettings::default();

        // Calibrated flat dark & light surface colors per spec-ui.md Section 1.2
        assert_eq!(s.appearance.theme, ColorTheme::Dark);
        assert!(!s.appearance.use_vibrancy);
        assert_eq!(s.appearance.vibrancy_material, VibrancyMaterial::None);
        assert_eq!(s.appearance.surfaces_dark.frame, "#0A0A0A");
        assert_eq!(s.appearance.surfaces_dark.sidebar, "#111111");
        assert_eq!(s.appearance.surfaces_dark.list, "#1A1A1A");
        assert_eq!(s.appearance.surfaces_dark.reader, "#1A1A1A");
        assert_eq!(s.appearance.surfaces_dark.assistant, "#161616");

        assert_eq!(s.appearance.surfaces_light.frame, "#F4F4F4");
        assert_eq!(s.appearance.surfaces_light.sidebar, "#FBFBFB");
        assert_eq!(s.appearance.surfaces_light.list, "#FFFFFF");
        assert_eq!(s.appearance.surfaces_light.reader, "#FFFFFF");
        assert_eq!(s.appearance.surfaces_light.assistant, "#FBFBFB");

        // Privacy & MCP safe defaults (remote images on by default via SSRF-safe proxy; trackers blocked)
        assert!(s.security.always_load_remote_images);
        assert!(s.security.block_tracking_pixels);
        assert!(s.security.strip_url_tracking_params);
        assert!(s.security.phishing_link_warnings);
        assert!(!s.security.fetch_bookmark_titles);
        assert!(!s.mcp.enabled);
        assert_eq!(s.mcp.port, 47800);
        assert!(!s.mcp.capabilities.send_mail);
        assert!(!s.mcp.capabilities.delete_permanently);
        assert!(s.mcp.capabilities.confirm_high_risk_actions);
        assert!(!s.cli.enabled);
        assert!(!s.backup.include_credentials_opt_in);
        assert!(s.diagnostics.redact_diagnostics);

        // 19 default triage groups (max 24)
        assert_eq!(s.classifier.groups.len(), 19);
        assert_eq!(TriageGroup::MAX_GROUPS, 24);

        // JSON roundtrip of entire AppSettings
        let json = serde_json::to_string(&s).expect("serialize AppSettings");
        let back: AppSettings = serde_json::from_str(&json).expect("deserialize AppSettings");
        assert_eq!(back, s);
    }

    #[test]
    fn domain_enums_and_presets_complete() {
        assert_eq!(MailProvider::all().len(), 9);
        assert_eq!(MailProvider::detect_from_email("user@gmail.com"), MailProvider::Gmail);
        assert_eq!(MailProvider::detect_from_email("user@outlook.com"), MailProvider::Outlook);
        assert_eq!(MailProvider::detect_from_email("user@icloud.com"), MailProvider::ICloud);
        assert_eq!(MailProvider::detect_from_email("user@yahoo.co.uk"), MailProvider::Yahoo);
        assert_eq!(MailProvider::detect_from_email("user@aol.com"), MailProvider::Aol);
        assert_eq!(MailProvider::detect_from_email("user@fastmail.fm"), MailProvider::Fastmail);
        assert_eq!(MailProvider::detect_from_email("user@zoho.com"), MailProvider::Zoho);
        assert_eq!(MailProvider::detect_from_email("onboarding@resend.dev"), MailProvider::Resend);
        assert_eq!(MailProvider::detect_from_email("inbox@acme.resend.app"), MailProvider::Resend);
        assert_eq!(MailProvider::detect_from_email("user@example.org"), MailProvider::Other);

        assert_eq!(MailLabel::defaults().len(), 7);
        assert_eq!(InboxTab::defaults().len(), 4);
        assert_eq!(AiProviderKind::all().len(), 11);
        assert_eq!(AiProviderKind::api_providers().len(), 5);
        assert_eq!(AiProviderKind::acp_cli_providers().len(), 6);
        assert_eq!(AiCustomPreset::all().len(), 7);
        assert_eq!(RewriteStyle::all().len(), 5);
        assert_eq!(McpClientInstallTarget::all().len(), 6);
        assert_eq!(AppAccent::all().len(), 10);
        assert_eq!(LabelColor::all().len(), 10);

        for preset in [
            ShortcutPreset::Poolb,
            ShortcutPreset::AppleMail,
            ShortcutPreset::Gmail,
            ShortcutPreset::Superhuman,
        ] {
            assert_eq!(preset.default_bindings().len(), 24);
        }
    }
}
