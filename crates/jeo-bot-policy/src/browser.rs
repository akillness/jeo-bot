//! Pure-safe Browser policy: strict canonical SSRF validation, mutating-action gating,
//! password-entry refusal, and lightweight HTML DOM text/password-field extraction.

use crate::router::{canonical_url_origin, is_ip_private_or_reserved};
use jeo_bot_types::BrowserActionKind;
use std::net::{IpAddr, SocketAddr};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ValidatedBrowserUrl {
    pub url: String,
    pub origin: String,
    pub scheme: String,
    pub host: String,
    pub port: u16,
    pub is_loopback_test: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExtractedDomSnapshot {
    pub title: String,
    pub text: String,
    pub password_field_detected: bool,
}

fn is_canonical_loopback(host: &str) -> bool {
    matches!(host, "localhost" | "127.0.0.1" | "::1" | "[::1]")
}

fn is_obfuscated_ip(host: &str) -> bool {
    if host.parse::<IpAddr>().is_ok() {
        return false; // canonical IP handled explicitly
    }
    let lower = host.to_ascii_lowercase();
    if lower.starts_with("0x") || lower.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let parts: Vec<&str> = lower.split('.').collect();
    if parts.len() <= 4
        && parts.iter().all(|p| {
            !p.is_empty()
                && (p.bytes().all(|b| b.is_ascii_digit())
                    || (p.starts_with("0x") && p[2..].bytes().all(|b| b.is_ascii_hexdigit())))
        })
    {
        return true;
    }
    false
}

/// Strict canonical URL validation for the sandboxed Browser tool.
/// Blocks `file://`, `javascript:`, `data:`, userinfo `@`, RFC1918, link-local (`169.254.*`),
/// loopback, CGNAT, ULA, IPv6-mapped (`::ffff:...`), hex/octal/decimal obfuscated IPs,
/// `.local`/`.internal`/`.arpa`, and DNS-rebinding domains.
/// `allow_loopback_for_test` permits ONLY canonical `127.0.0.1`, `localhost`, or `[::1]`.
pub fn validate_browser_url(
    raw_url: &str,
    allow_loopback_for_test: bool,
) -> Result<ValidatedBrowserUrl, String> {
    let url = raw_url.trim();
    if url.is_empty()
        || url.len() > 2048
        || url
            .chars()
            .any(|c| c.is_ascii_control() || c.is_ascii_whitespace())
    {
        return Err("browser URL is empty, too long, or contains whitespace/control chars".into());
    }
    if url.contains('\\') {
        return Err("browser URL backslashes are forbidden".into());
    }
    let lower = url.to_ascii_lowercase();
    if lower.contains("%2e") || lower.contains("%2f") || lower.contains("%5c") {
        return Err("browser URL percent-encoded path traversal is forbidden".into());
    }
    let Some((scheme, rest)) = url.split_once("://") else {
        return Err("browser URL must include http:// or https:// scheme".into());
    };
    let scheme_l = scheme.to_ascii_lowercase();
    if scheme_l != "http" && scheme_l != "https" {
        return Err(format!(
            "browser URL scheme '{scheme_l}' is forbidden (only http/https allowed)"
        ));
    }
    let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..auth_end];
    if authority.is_empty() || authority.contains('@') {
        return Err("browser URL missing host or contains forbidden userinfo (@)".into());
    }

    let (host_bare, port) = if let Some(after) = authority.strip_prefix('[') {
        let close = after
            .find(']')
            .ok_or_else(|| "malformed IPv6 host in browser URL".to_string())?;
        let inner = after[..close].to_ascii_lowercase();
        let tail = &after[close + 1..];
        let p = if tail.is_empty() {
            if scheme_l == "https" {
                443
            } else {
                80
            }
        } else {
            let ps = tail
                .strip_prefix(':')
                .ok_or_else(|| "malformed port after IPv6 host".to_string())?;
            ps.parse::<u16>()
                .ok()
                .filter(|v| *v >= 1)
                .ok_or_else(|| "invalid port in browser URL".to_string())?
        };
        (inner, p)
    } else if let Some((h, ps)) = authority.rsplit_once(':') {
        let p = ps
            .parse::<u16>()
            .ok()
            .filter(|v| *v >= 1)
            .ok_or_else(|| "invalid port in browser URL".to_string())?;
        (h.to_ascii_lowercase(), p)
    } else {
        (
            authority.to_ascii_lowercase(),
            if scheme_l == "https" { 443 } else { 80 },
        )
    };

    if host_bare.is_empty() {
        return Err("browser URL host cannot be empty".into());
    }
    if is_obfuscated_ip(&host_bare) {
        return Err(format!(
            "SSRF blocked obfuscated numeric/hex/octal host '{host_bare}'"
        ));
    }

    let loopback_allowed = allow_loopback_for_test && is_canonical_loopback(&host_bare);
    if !loopback_allowed {
        if let Ok(ip) = host_bare.parse::<IpAddr>() {
            if is_ip_private_or_reserved(ip) {
                return Err(format!("SSRF blocked private/reserved IP '{ip}'"));
            }
        } else {
            let h = host_bare.trim_end_matches('.');
            if h == "localhost"
                || h.ends_with(".localhost")
                || h.ends_with(".local")
                || h.ends_with(".internal")
                || h.ends_with(".arpa")
                || h.ends_with(".home.arpa")
            {
                return Err(format!("SSRF blocked internal/loopback domain '{h}'"));
            }
            const REBIND: &[&str] = &[
                "nip.io",
                "sslip.io",
                "xip.io",
                "lvh.me",
                "localtest.me",
                "vcap.me",
            ];
            if REBIND
                .iter()
                .any(|d| h == *d || h.ends_with(&format!(".{d}")))
            {
                return Err(format!("SSRF blocked DNS-rebinding domain '{h}'"));
            }
        }
    }

    let origin = canonical_url_origin(url)
        .ok_or_else(|| "failed to canonicalize browser URL origin".to_string())?;
    Ok(ValidatedBrowserUrl {
        url: url.to_string(),
        origin,
        scheme: scheme_l,
        host: host_bare,
        port,
        is_loopback_test: loopback_allowed,
    })
}

/// Validates resolved DNS socket addresses against SSRF (prevents DNS rebinding).
pub fn validate_resolved_browser_ips(
    addrs: &[SocketAddr],
    allow_loopback_for_test: bool,
) -> Result<(), String> {
    if addrs.is_empty() {
        return Err("browser host resolved to zero addresses".into());
    }
    for sa in addrs {
        let ip = sa.ip();
        let is_canonical_lo = match ip {
            IpAddr::V4(v4) => v4.is_loopback(),
            IpAddr::V6(v6) => v6.is_loopback() && v6.to_ipv4_mapped().is_none(),
        };
        if allow_loopback_for_test && is_canonical_lo {
            continue;
        }
        if is_ip_private_or_reserved(ip) {
            return Err(format!("SSRF blocked resolved private/reserved IP '{ip}'"));
        }
    }
    Ok(())
}

pub fn is_state_mutating_browser_action(action: BrowserActionKind) -> bool {
    action.is_mutating()
}

pub fn is_password_or_secret_field(
    action: BrowserActionKind,
    selector: &str,
    field_type: Option<&str>,
) -> bool {
    if action == BrowserActionKind::PasswordEntry {
        return true;
    }
    if field_type
        .map(|t| t.trim().eq_ignore_ascii_case("password"))
        .unwrap_or(false)
    {
        return true;
    }
    let s = selector.to_ascii_lowercase();
    s.contains("password") || s.contains("passwd") || s.contains("passcode") || s.contains("secret")
}

/// Lightweight pure-safe HTML DOM text extractor & `<input type="password">` detector.
pub fn extract_dom_snapshot(html: &str, max_chars: usize) -> ExtractedDomSnapshot {
    let lower = html.to_ascii_lowercase();
    let title = if let Some(s) = lower.find("<title") {
        if let Some(gt) = lower[s..].find('>') {
            let content_start = s + gt + 1;
            if let Some(end) = lower[content_start..].find("</title>") {
                decode_basic_entities(html[content_start..content_start + end].trim())
            } else {
                String::new()
            }
        } else {
            String::new()
        }
    } else {
        String::new()
    };

    let password_field_detected = lower.contains("type=\"password\"")
        || lower.contains("type='password'")
        || lower.contains("type=password");

    // Strip <script>, <style>, and <noscript> blocks and tags safely.
    let bytes = html.as_bytes();
    let mut out = String::with_capacity(html.len().min(max_chars));
    let mut i = 0usize;
    let mut skip_until: Option<&'static str> = None;
    let mut in_tag = false;
    while i < bytes.len() && out.chars().count() < max_chars {
        if let Some(end_tag) = skip_until {
            if let Some(pos) = lower[i..].find(end_tag) {
                i += pos + end_tag.len();
                skip_until = None;
                continue;
            }
            break;
        }
        if bytes[i] == b'<' {
            let rest_l = &lower[i..];
            if rest_l.starts_with("<script") {
                skip_until = Some("</script>");
                continue;
            } else if rest_l.starts_with("<style") {
                skip_until = Some("</style>");
                continue;
            } else if rest_l.starts_with("<noscript") {
                skip_until = Some("</noscript>");
                continue;
            }
            in_tag = true;
            if !out.ends_with(' ') && !out.is_empty() {
                out.push(' ');
            }
            i += 1;
            continue;
        }
        if in_tag {
            if bytes[i] == b'>' {
                in_tag = false;
            }
            i += 1;
            continue;
        }
        if let Some(ch) = html[i..].chars().next() {
            if ch.is_whitespace() {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
            } else {
                out.push(ch);
            }
            i += ch.len_utf8();
        } else {
            break;
        }
    }
    let decoded = decode_basic_entities(out.trim());
    let text: String = decoded.chars().take(max_chars).collect();
    ExtractedDomSnapshot {
        title: title.chars().take(200).collect(),
        text,
        password_field_detected,
    }
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&nbsp;", " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_ssrf_blocks_private_obfuscated_and_non_http() {
        for bad in [
            "file:///etc/passwd",
            "javascript:alert(1)",
            "data:text/html,hi",
            "http://127.0.0.1:8080/a",
            "http://localhost/a",
            "http://[::1]:8080/",
            "http://[::ffff:127.0.0.1]/",
            "http://10.0.0.1/",
            "http://172.16.0.5/",
            "http://192.168.1.1/",
            "http://169.254.169.254/latest/meta-data/",
            "http://0x7f000001/",
            "http://2130706433/",
            "http://0177.0.0.1/",
            "https://user:pass@example.com/",
            "http://foo.local/",
            "http://127.0.0.1.nip.io/",
        ] {
            assert!(
                validate_browser_url(bad, false).is_err(),
                "expected SSRF block for {bad}"
            );
        }
        assert!(validate_browser_url("https://example.com/docs", false).is_ok());
        // Test flag allows ONLY canonical loopback, still blocks RFC1918/metadata/file/hex
        assert!(validate_browser_url("http://127.0.0.1:18080/mock", true).is_ok());
        assert!(validate_browser_url("http://169.254.169.254/", true).is_err());
        assert!(validate_browser_url("http://0x7f000001/", true).is_err());
        assert!(validate_browser_url("file:///etc/passwd", true).is_err());
    }

    #[test]
    fn dom_extraction_strips_script_and_detects_password_fields() {
        let html = "<html><head><title>Login &amp; Auth</title><style>.x{color:red}</style></head><body><script>alert(1)</script><h1>Sign in</h1><input type=\"password\" name=\"pw\"></body></html>";
        let snap = extract_dom_snapshot(html, 1024);
        assert_eq!(snap.title, "Login & Auth");
        assert!(snap.password_field_detected);
        assert!(snap.text.contains("Sign in"));
        assert!(!snap.text.contains("alert(1)"));
        assert!(!snap.text.contains("color:red"));
    }
}
