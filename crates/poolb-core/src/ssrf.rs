//! Shared SSRF IP/URL validator, outbound tracking-parameter stripper,
//! and anti-phishing link inspection helpers.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use url::Url;

use crate::error::{PoolbError, PoolbResult};
use crate::models::{PhishingWarning, PhishingWarningKind};

/// Tracking query parameters stripped from outbound URLs when privacy stripping is enabled.
const TRACKING_EXACT_PARAMS: &[&str] = &[
    "fbclid",
    "gclid",
    "gbraid",
    "wbraid",
    "dclid",
    "msclkid",
    "mc_cid",
    "mc_eid",
    "mkt_tok",
    "igshid",
    "yclid",
    "_hsenc",
    "_hsmi",
    "hsctatracking",
    "vero_id",
    "vero_conv",
    "oly_enc_id",
    "oly_anon_id",
    "rb_clickid",
    "s_cid",
    "ref_src",
    "ref_url",
    "spm",
    "si",
    "wickedid",
    "twclid",
    "ttclid",
    "li_fat_id",
];

/// Returns `true` ONLY if the IP address is globally routable on the public internet.
///
/// Rejects loopback, RFC 1918 private networks, link-local (incl. cloud metadata `169.254.169.254`),
/// CGNAT (`100.64.0.0/10`), ULA (`fc00::/7`), IPv4-mapped private IPv6 (`::ffff:127.0.0.1`),
/// NAT64, documentation ranges, benchmarking ranges, multicast, broadcast, and unspecified addresses.
#[must_use]
pub fn is_public_routable_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_routable_ipv4(v4),
        IpAddr::V6(v6) => is_public_routable_ipv6(v6),
    }
}

#[must_use]
fn is_public_routable_ipv4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _d] = ip.octets();
    // 0.0.0.0/8 (unspecified / "this network")
    if a == 0 {
        return false;
    }
    // 10.0.0.0/8 (RFC 1918)
    if a == 10 {
        return false;
    }
    // 100.64.0.0/10 (RFC 6598 CGNAT)
    if a == 100 && (64..=127).contains(&b) {
        return false;
    }
    // 127.0.0.0/8 (Loopback)
    if a == 127 {
        return false;
    }
    // 169.254.0.0/16 (Link-local / AWS/Azure/GCP IMDS)
    if a == 169 && b == 254 {
        return false;
    }
    // 172.16.0.0/12 (RFC 1918)
    if a == 172 && (16..=31).contains(&b) {
        return false;
    }
    // 192.0.0.0/24 (IETF protocol assignments)
    if a == 192 && b == 0 && c == 0 {
        return false;
    }
    // 192.0.2.0/24 (TEST-NET-1)
    if a == 192 && b == 0 && c == 2 {
        return false;
    }
    // 192.168.0.0/16 (RFC 1918)
    if a == 192 && b == 168 {
        return false;
    }
    // 198.18.0.0/15 (Benchmarking)
    if a == 198 && (18..=19).contains(&b) {
        return false;
    }
    // 198.51.100.0/24 (TEST-NET-2)
    if a == 198 && b == 51 && c == 100 {
        return false;
    }
    // 203.0.113.0/24 (TEST-NET-3)
    if a == 203 && b == 0 && c == 113 {
        return false;
    }
    // 224.0.0.0/4 (Multicast) and 240.0.0.0/4 (Reserved & Broadcast 255.255.255.255)
    if a >= 224 {
        return false;
    }
    true
}

#[must_use]
fn is_public_routable_ipv6(ip: Ipv6Addr) -> bool {
    // Handle IPv4-mapped (::ffff:a.b.c.d) and deprecated IPv4-compatible (::a.b.c.d)
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_public_routable_ipv4(v4);
    }
    if ip.is_unspecified() || ip.is_loopback() || ip.is_multicast() {
        return false;
    }
    let segs = ip.segments();
    // IPv4-compatible ::/96 (excluding :: and ::1 already checked)
    if segs[0..6] == [0, 0, 0, 0, 0, 0] {
        return false;
    }
    // NAT64 well-known prefix 64:ff9b::/96 and local-use 64:ff9b:1::/48
    if segs[0] == 0x0064 && segs[1] == 0xff9b {
        return false;
    }
    // Discard-only 100::/64
    if segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0 {
        return false;
    }
    // Documentation 2001:db8::/32
    if segs[0] == 0x2001 && segs[1] == 0x0db8 {
        return false;
    }
    // Unique Local Address (ULA) fc00::/7
    if (segs[0] & 0xfe00) == 0xfc00 {
        return false;
    }
    // Link-local unicast fe80::/10 and deprecated site-local fec0::/10
    if (segs[0] & 0xffc0) == 0xfe80 || (segs[0] & 0xffc0) == 0xfec0 {
        return false;
    }
    true
}

/// Validates an outbound URL before DNS resolution (scheme, credentials, local hostnames, literal IPs).
pub fn validate_outbound_url(raw: &str, require_https: bool) -> PoolbResult<Url> {
    let parsed = Url::parse(raw)
        .map_err(|e| PoolbError::InvalidInput(format!("invalid URL: {e}")))?;

    match parsed.scheme() {
        "https" => {}
        "http" if !require_https => {}
        scheme => {
            return Err(PoolbError::SsrfBlocked(format!(
                "disallowed URL scheme '{scheme}'"
            )));
        }
    }

    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err(PoolbError::SsrfBlocked(
            "URLs with embedded credentials are not allowed".to_string(),
        ));
    }

    let host = parsed
        .host()
        .ok_or_else(|| PoolbError::SsrfBlocked("URL missing host".to_string()))?;

    match host {
        url::Host::Ipv4(v4) => {
            if !is_public_routable_ip(IpAddr::V4(v4)) {
                return Err(PoolbError::SsrfBlocked(format!(
                    "non-public IPv4 host rejected: {v4}"
                )));
            }
        }
        url::Host::Ipv6(v6) => {
            if !is_public_routable_ip(IpAddr::V6(v6)) {
                return Err(PoolbError::SsrfBlocked(format!(
                    "non-public IPv6 host rejected: {v6}"
                )));
            }
        }
        url::Host::Domain(domain) => {
            let lower = domain.trim_end_matches('.').to_ascii_lowercase();
            if lower.is_empty()
                || lower == "localhost"
                || lower.ends_with(".localhost")
                || lower.ends_with(".local")
                || lower.ends_with(".internal")
                || lower.ends_with(".arpa")
                || !lower.contains('.')
            {
                return Err(PoolbError::SsrfBlocked(format!(
                    "local or non-public hostname rejected: {domain}"
                )));
            }
        }
    }

    Ok(parsed)
}

/// Validates every resolved socket address returned by DNS before establishing a TCP connection.
pub fn validate_resolved_addrs(addrs: &[SocketAddr]) -> PoolbResult<()> {
    if addrs.is_empty() {
        return Err(PoolbError::SsrfBlocked(
            "DNS resolution returned no addresses".to_string(),
        ));
    }
    for addr in addrs {
        if !is_public_routable_ip(addr.ip()) {
            return Err(PoolbError::SsrfBlocked(format!(
                "resolved to non-public IP address: {}",
                addr.ip()
            )));
        }
    }
    Ok(())
}

/// Strips known marketing/analytics tracking query parameters (`utm_*`, `fbclid`, `gclid`, etc.)
/// while preserving all functional parameters and URL fragments.
#[must_use]
pub fn strip_tracking_params(raw_url: &str) -> String {
    let Ok(mut parsed) = Url::parse(raw_url) else {
        return raw_url.to_string();
    };
    if parsed.query().is_none() {
        return raw_url.to_string();
    }

    let kept: Vec<(String, String)> = parsed
        .query_pairs()
        .filter(|(k, _)| {
            let lower = k.to_ascii_lowercase();
            !lower.starts_with("utm_") && !TRACKING_EXACT_PARAMS.contains(&lower.as_str())
        })
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();

    if kept.is_empty() {
        parsed.set_query(None);
    } else {
        let mut pairs = parsed.query_pairs_mut();
        pairs.clear();
        for (k, v) in kept {
            pairs.append_pair(&k, &v);
        }
    }
    parsed.to_string()
}

/// Detects deceptive links where anchor display text contains a domain different from the `href` host,
/// or where `href` uses Punycode (`xn--`) homograph encoding.
#[must_use]
pub fn detect_url_phishing_mismatch(display_text: &str, href: &str) -> Option<PhishingWarning> {
    let target_url = Url::parse(href).ok()?;
    let target_host = target_url.host_str()?.to_ascii_lowercase();

    if target_host.split('.').any(|label| label.starts_with("xn--")) {
        return Some(PhishingWarning {
            kind: PhishingWarningKind::PunycodeHomograph,
            message: format!("Link destination uses internationalized Punycode domain: {target_host}"),
            detail: Some(href.to_string()),
            href: Some(href.to_string()),
        });
    }

    let trimmed = display_text.trim();
    let display_host_opt = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        Url::parse(trimmed)
            .ok()
            .and_then(|u| u.host_str().map(str::to_ascii_lowercase))
    } else {
        extract_schemeless_display_host(trimmed)
    };

    if let Some(d_host) = display_host_opt
        && d_host != target_host
        && !target_host.ends_with(&format!(".{d_host}"))
        && !d_host.ends_with(&format!(".{target_host}"))
    {
        return Some(PhishingWarning {
            kind: PhishingWarningKind::DisplayUrlMismatch,
            message: format!("Link displays '{d_host}' but actually opens '{target_host}'"),
            detail: Some(href.to_string()),
            href: Some(href.to_string()),
        });
    }

    None
}

/// Extracts a hostname when an anchor's display text looks like a bare domain or URL
/// without a scheme (e.g., `paypal.com/verify` or `login.microsoft.com`), ignoring
/// normal prose or email addresses.
fn extract_schemeless_display_host(trimmed: &str) -> Option<String> {
    if trimmed.is_empty()
        || trimmed.contains(char::is_whitespace)
        || trimmed.contains('@')
        || trimmed.contains("://")
    {
        return None;
    }
    let candidate = trimmed
        .trim_end_matches(|c: char| matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')'));
    let host_part = candidate
        .split(['/', '?', '#'])
        .next()?
        .split(':')
        .next()?
        .to_ascii_lowercase();
    let labels: Vec<&str> = host_part.split('.').collect();
    if labels.len() < 2 {
        return None;
    }
    let tld = *labels.last()?;
    // Require realistic alphabetic TLD (2..=24 chars) and valid DNS labels to avoid false
    // positives on version numbers like `v1.0.4` or filenames like `report.pdf`.
    if tld.len() < 2
        || tld.len() > 24
        || !tld.bytes().all(|b| b.is_ascii_alphabetic())
        || matches!(
            tld,
            "pdf" | "png" | "jpg" | "jpeg" | "gif" | "svg" | "zip" | "tar" | "gz" | "exe"
                | "msi" | "dmg" | "doc" | "docx" | "xls" | "xlsx" | "ppt" | "pptx" | "txt"
                | "csv" | "json" | "xml" | "html" | "css" | "js" | "ts" | "rs" | "py" | "md"
        )
    {
        return None;
    }
    if !labels.iter().all(|label| {
        !label.is_empty()
            && !label.starts_with('-')
            && !label.ends_with('-')
            && label
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-')
    }) {
        return None;
    }
    Some(host_part)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::str::FromStr;

    #[test]
    fn ssrf_rejects_all_private_and_special_ips() {
        let blocked = [
            "0.0.0.0",
            "127.0.0.1",
            "127.255.255.254",
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "100.127.255.254",
            "192.0.2.1",
            "198.18.0.1",
            "224.0.0.1",
            "255.255.255.255",
            "::",
            "::1",
            "fc00::1",
            "fd12:3456::1",
            "fe80::1",
            "ff02::1",
            "::ffff:127.0.0.1",
            "::ffff:169.254.169.254",
            "::ffff:10.0.0.5",
            "2001:db8::1",
            "64:ff9b::127.0.0.1",
        ];
        for s in blocked {
            let ip = IpAddr::from_str(s).unwrap();
            assert!(!is_public_routable_ip(ip), "expected {s} to be blocked");
        }

        let allowed = [
            "1.1.1.1",
            "8.8.8.8",
            "93.184.216.34",
            "172.32.0.1",
            "100.128.0.1",
            "2606:4700:4700::1111",
            "::ffff:93.184.216.34",
        ];
        for s in allowed {
            let ip = IpAddr::from_str(s).unwrap();
            assert!(is_public_routable_ip(ip), "expected {s} to be public");
        }
    }

    #[test]
    fn outbound_url_validator_blocks_local_and_plaintext() {
        assert!(validate_outbound_url("https://example.com/img.png", true).is_ok());
        assert!(validate_outbound_url("http://example.com/img.png", true).is_err());
        assert!(validate_outbound_url("http://example.com/img.png", false).is_ok());
        assert!(validate_outbound_url("https://localhost/secret", true).is_err());
        assert!(validate_outbound_url("https://127.0.0.1/secret", true).is_err());
        assert!(validate_outbound_url("https://169.254.169.254/latest/meta-data", true).is_err());
        assert!(validate_outbound_url("https://printer.local/status", true).is_err());
        assert!(validate_outbound_url("https://user:pass@example.com/", true).is_err());
        assert!(validate_outbound_url("file:///C:/Windows/win.ini", false).is_err());
    }

    #[test]
    fn tracking_param_stripper_preserves_functional_params() {
        let cleaned = strip_tracking_params(
            "https://example.com/article?id=42&utm_source=newsletter&fbclid=abc123&page=2&mc_eid=xyz#top",
        );
        assert_eq!(cleaned, "https://example.com/article?id=42&page=2#top");

        let all_tracking = strip_tracking_params("https://example.com/?utm_medium=email&gclid=999");
        assert_eq!(all_tracking, "https://example.com/");
    }

    #[test]
    fn phishing_mismatch_and_punycode_detected() {
        let w = detect_url_phishing_mismatch("https://bank.example.com/login", "https://evil.invalid/steal");
        assert!(matches!(
            w.map(|x| x.kind),
            Some(PhishingWarningKind::DisplayUrlMismatch)
        ));

        let p = detect_url_phishing_mismatch("Sign in", "https://xn--pypal-4ve.com/");
        assert!(matches!(
            p.map(|x| x.kind),
            Some(PhishingWarningKind::PunycodeHomograph)
        ));

        // Schemeless deceptive domain display text
        let bare = detect_url_phishing_mismatch("paypal.com/verify", "https://evil.invalid/phish");
        assert!(matches!(
            bare.map(|x| x.kind),
            Some(PhishingWarningKind::DisplayUrlMismatch)
        ));
        // Normal filenames / matching subdomains / email addresses must not false-positive
        assert!(detect_url_phishing_mismatch("invoice.pdf", "https://cdn.example.com/1").is_none());
        assert!(detect_url_phishing_mismatch("support@paypal.com", "https://help.example.com").is_none());
        assert!(detect_url_phishing_mismatch("https://example.com/docs", "https://docs.example.com/x").is_none());
    }
}
