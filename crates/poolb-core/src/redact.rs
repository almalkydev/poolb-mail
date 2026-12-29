//! Automated PII, credential, OAuth, IMAP, and home-directory redactor for diagnostic logs.

use std::sync::LazyLock;

use regex::Regex;

static RE_WIN_USER_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([A-Z]:\\Users\\)([^\\/\s\x22']+)").expect("valid win path regex")
});
static RE_UNIX_USER_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(/(?:Users|home)/)([^/\s\x22']+)").expect("valid unix path regex")
});
static RE_AUTH_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(Authorization\s*:\s*(?:Bearer|Basic|Digest)\s+|x-api-key\s*:\s*)([^\s\r\n,;]+)")
        .expect("valid auth header regex")
});
static RE_JWT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\beyJ[A-Za-z0-9_-]{8,}\.eyJ[A-Za-z0-9_-]{8,}\.[A-Za-z0-9_-]{8,}\b")
        .expect("valid jwt regex")
});
static RE_API_KEYS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:sk-ant-[A-Za-z0-9_-]{10,}|sk-[A-Za-z0-9_-]{16,}|re_[A-Za-z0-9_]{16,}|AIza[A-Za-z0-9_-]{20,}|xai-[A-Za-z0-9_-]{16,}|poolb_[0-9a-fA-F]{16,}|gh[po]_[A-Za-z0-9]{20,})\b")
        .expect("valid api key regex")
});
static RE_IMAP_AUTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?im)^([A-Za-z0-9._-]+\s+(?:LOGIN|AUTHENTICATE\s+\S+))\s+.*$")
        .expect("valid imap auth regex")
});
static RE_OAUTH_QUERY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)([?&#](?:code|access_token|refresh_token|id_token|client_secret|state|token)=)([^&\s#\x22']+)")
        .expect("valid oauth query regex")
});
static RE_JSON_SECRETS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?i)("(?:password|passwd|access_token|refresh_token|id_token|api_key|apiKey|client_secret|secret|token)"\s*:\s*")([^"]*)""#)
        .expect("valid json secret regex")
});
static RE_EMAIL: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z0-9._%+\-]+@[A-Za-z0-9.\-]+\.[A-Za-z]{2,}\b").expect("valid email regex")
});
static RE_HIGH_ENTROPY: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b[A-Za-z0-9_\-]{36,}\b").expect("valid high entropy regex")
});

/// Redacts sensitive tokens, credentials, email addresses, and user paths from text
/// prior to writing diagnostic reports or sharing logs.
#[derive(Debug, Default, Clone, Copy)]
pub struct DiagnosticsRedactor;

impl DiagnosticsRedactor {
    /// Applies all redaction filters in deterministic order.
    #[must_use]
    pub fn redact(input: &str) -> String {
        let s = RE_IMAP_AUTH.replace_all(input, "$1 [REDACTED]");
        let s = RE_AUTH_HEADER.replace_all(&s, "$1[REDACTED]");
        let s = RE_JWT.replace_all(&s, "[JWT_REDACTED]");
        let s = RE_API_KEYS.replace_all(&s, "[KEY_REDACTED]");
        let s = RE_OAUTH_QUERY.replace_all(&s, "$1[REDACTED]");
        let s = RE_JSON_SECRETS.replace_all(&s, r#"$1[REDACTED]""#);
        let s = RE_WIN_USER_PATH.replace_all(&s, "$1[USER]");
        let s = RE_UNIX_USER_PATH.replace_all(&s, "$1[USER]");
        let s = RE_EMAIL.replace_all(&s, "[EMAIL_REDACTED]");
        // Redact remaining >=36-char mixed alphanumeric tokens (likely opaque secrets)
        // while leaving standard UUIDs (which contain hyphens at 8-4-4-4-12 and are 36 chars) intact.
        let s = RE_HIGH_ENTROPY.replace_all(&s, |caps: &regex::Captures<'_>| {
            let token = &caps[0];
            if is_uuid_like(token) {
                token.to_string()
            } else {
                let has_alpha = token.bytes().any(|b| b.is_ascii_alphabetic());
                let has_digit = token.bytes().any(|b| b.is_ascii_digit());
                if has_alpha && has_digit {
                    "[TOKEN_REDACTED]".to_string()
                } else {
                    token.to_string()
                }
            }
        });
        s.into_owned()
    }
}

fn is_uuid_like(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b[8] == b'-'
        && b[13] == b'-'
        && b[18] == b'-'
        && b[23] == b'-'
        && b.iter()
            .enumerate()
            .all(|(i, c)| matches!(i, 8 | 13 | 18 | 23) || c.is_ascii_hexdigit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redactor_strips_secrets_paths_emails_and_imap() {
        let sample = concat!(
            "Path: C:\\Users\\alice\\AppData\\Local\\PoolbMail\\mail.db\n",
            "Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NTY3ODkwIn0.abcDEF1234567890\n",
            "x-api-key: sk-ant-api03-verysecretvalue1234567890\n",
            "A001 LOGIN alice@example.com supersecretpassword\n",
            "GET http://127.0.0.1:4123/callback?code=4/0AfJohX_secret&state=xyz987\n",
            r#"{"refresh_token":"rt_super_secret_token","id":"01944c12-1234-7abc-8def-1234567890ab"}"#,
            "\nPoolb token: poolb_0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\n",
            "Resend key: re_123456789_ABCDEFGHIJKLMNOPQRST\n"
        );

        let redacted = DiagnosticsRedactor::redact(sample);
        assert!(!redacted.contains("alice"));
        assert!(!redacted.contains("supersecretpassword"));
        assert!(!redacted.contains("verysecretvalue"));
        assert!(!redacted.contains("AfJohX_secret"));
        assert!(!redacted.contains("rt_super_secret_token"));
        assert!(!redacted.contains("0123456789abcdef0123456789abcdef"));
        assert!(!redacted.contains("ABCDEFGHIJKLMNOPQRST"));
        assert!(redacted.contains("C:\\Users\\[USER]\\AppData"));
        assert!(redacted.contains("A001 LOGIN [REDACTED]"));
        // Preserves harmless UUIDv7 correlation IDs
        assert!(redacted.contains("01944c12-1234-7abc-8def-1234567890ab"));
    }
}
