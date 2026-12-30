//! 1:1 Rust mirror of `rattle/crates/env_filter`.

use std::collections::BTreeMap;
use std::path::{Component, Path};
use std::sync::OnceLock;

pub const LINKER_PREFIX_BYTES: [u8; 3] = [76, 68, 95]; // "LD_"
pub const FORBIDDEN_ENV_PREFIXES: [&str; 4] = ["DISCORD_", "TELEGRAM_", "SLACK_", "LD_"];
pub const ALLOWED_ENV_PREFIXES: [&str; 3] = ["LC_", "XDG_", "JEO_PROVIDER_"];
pub const REDACTED_LINE_MARKER: &str = "[line left out: it looked like it held a secret]";

pub const ALLOWED_STATIC_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SYSTEMROOT",
    "COMSPEC",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TERM",
    "TERMINFO",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TZ",
    "NO_COLOR",
    "FORCE_COLOR",
    "COLORTERM",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
    "NODE_EXTRA_CA_CERTS",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "NO_PROXY",
    "http_proxy",
    "https_proxy",
    "no_proxy",
    "JEO_CONFIG_DIR",
    "JEO_BOT_HOME",
    "JEO_BOTS_HOME",
    "JEO_BOT_RUN_ID",
    "JEO_BOT_DISPATCH_ID",
    "JEO_SESSION_DIR",
    "JEO_WIKI_ROOT",
    "JEO_BOT_TURN_SLUG",
    "JEO_NO_MEMORY",
    "JEO_STATIC_MEMORY",
    "ANTHROPIC_API_KEY",
    "ANTHROPIC_AUTH_TOKEN",
    "ANTHROPIC_BASE_URL",
    "OPENAI_API_KEY",
    "OPENAI_BASE_URL",
    "GEMINI_API_KEY",
    "GOOGLE_API_KEY",
    "OPENROUTER_API_KEY",
    "GROQ_API_KEY",
    "DEEPSEEK_API_KEY",
    "XAI_API_KEY",
    "MISTRAL_API_KEY",
    "PERPLEXITY_API_KEY",
    "KIMI_API_KEY",
    "MOONSHOT_API_KEY",
    "OLLAMA_HOST",
    "CODEX_HOME",
    "CLAUDE_CONFIG_DIR",
    "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC",
    "JEO_GEMINI_CREDS_PATH",
];

pub const NEVER_READ_FOLDERS: &[&str] = &[
    "credentials",
    "devices",
    "identity",
    "sessions",
    "vault",
    "mcp-tokens",
    "logs",
    "sandboxes",
    "codex-home",
    ".git",
    "node_modules",
    ".ssh",
    ".aws",
    ".gnupg",
    ".kube",
    ".docker",
    ".config",
];

pub fn has_ld_prefix(key: &str) -> bool {
    let bytes = key.as_bytes();
    bytes.len() >= LINKER_PREFIX_BYTES.len()
        && bytes[..LINKER_PREFIX_BYTES.len()]
            .iter()
            .zip(LINKER_PREFIX_BYTES.iter())
            .all(|(a, b)| a.to_ascii_uppercase() == *b)
}

pub fn is_forbidden_env_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    if FORBIDDEN_ENV_PREFIXES
        .iter()
        .any(|prefix| upper.starts_with(prefix))
    {
        return true;
    }
    if (upper.contains("DISCORD") || upper.contains("TELEGRAM") || upper.contains("SLACK"))
        && (upper.contains("TOKEN")
            || upper.contains("SECRET")
            || upper.contains("WEBHOOK")
            || upper.contains("SIGNING")
            || upper.contains("PUBLIC_KEY"))
    {
        return true;
    }
    if matches!(
        upper.as_str(),
        "LD_PRELOAD"
            | "LD_LIBRARY_PATH"
            | "DYLD_INSERT_LIBRARIES"
            | "DYLD_LIBRARY_PATH"
            | "NODE_OPTIONS"
    ) {
        return true;
    }
    false
}

pub fn is_env_key_allowed(key: &str) -> bool {
    if key.is_empty() || is_forbidden_env_key(key) {
        return false;
    }
    if ALLOWED_STATIC_ENV_KEYS.contains(&key) {
        return true;
    }
    ALLOWED_ENV_PREFIXES
        .iter()
        .any(|prefix| key.starts_with(prefix))
}

/// Build a minimal, isolated child process environment for bot turns.
/// Both `base_env` and `extra` are strictly restricted to `is_env_key_allowed`,
/// ensuring messaging tokens, linker-injection vars, ambient harness vars,
/// and unlisted host secrets can never enter child processes.
pub fn build_bot_child_env(
    base_env: &BTreeMap<String, String>,
    extra: &BTreeMap<String, Option<String>>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in base_env {
        if is_env_key_allowed(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    for (k, opt_v) in extra {
        if !is_env_key_allowed(k) {
            let k_upper = k.to_ascii_uppercase();
            out.retain(|ek, _| ek.to_ascii_uppercase() != k_upper);
            continue;
        }
        match opt_v {
            Some(v) => {
                out.insert(k.clone(), v.clone());
            }
            None => {
                let k_upper = k.to_ascii_uppercase();
                out.retain(|ek, _| ek.to_ascii_uppercase() != k_upper);
            }
        }
    }
    out
}

/// Minimal OS-only allowlist for untrusted repo hooks, automation `--precheck` commands,
/// and `git` subprocesses. Excludes all AI provider keys, tokens, base URLs, and bot dirs.
pub const MINIMAL_SUBPROCESS_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "USERPROFILE",
    "APPDATA",
    "LOCALAPPDATA",
    "SYSTEMROOT",
    "COMSPEC",
    "USER",
    "LOGNAME",
    "SHELL",
    "LANG",
    "TERM",
    "TERMINFO",
    "TMPDIR",
    "TMP",
    "TEMP",
    "TZ",
    "NO_COLOR",
    "FORCE_COLOR",
    "COLORTERM",
    "SSL_CERT_FILE",
    "SSL_CERT_DIR",
];

pub fn is_minimal_subprocess_env_key(key: &str) -> bool {
    if key.is_empty() || is_forbidden_env_key(key) {
        return false;
    }
    if MINIMAL_SUBPROCESS_ENV_KEYS.contains(&key) {
        return true;
    }
    key.starts_with("LC_") || key.starts_with("XDG_")
}

/// Build an OS-only minimal subprocess environment with zero AI provider keys or secrets.
pub fn build_minimal_subprocess_env(
    base_env: &BTreeMap<String, String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for (k, v) in base_env {
        if is_minimal_subprocess_env_key(k) {
            out.insert(k.clone(), v.clone());
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RiskFinding {
    pub kind: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RedactionReport {
    pub text: String,
    pub redacted_lines: usize,
    pub dropped_key_blocks: usize,
    pub scrubbed_urls: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PiiRedactionReport {
    pub text: String,
    pub redacted_lines: usize,
    pub dropped_key_blocks: usize,
    pub scrubbed_urls: usize,
    pub redacted_pii: usize,
}

/// Redact secrets via `redact_secrets`, then scrub structured PII (Korean RRN,
/// US SSN, Luhn-checked card PANs, phone numbers, and email addresses) without regex.
pub fn redact_secrets_and_pii(text: &str) -> PiiRedactionReport {
    let prepared = join_secret_continuation_lines(text);
    let base = redact_secrets(&prepared);
    let mut out_lines = Vec::new();
    let mut redacted_pii = 0usize;

    for line in base.text.split('\n') {
        if line == REDACTED_LINE_MARKER {
            out_lines.push(line.to_string());
            continue;
        }
        let (step1, c1) = scrub_kr_rrn(line);
        let (step2, c2) = scrub_us_ssn(&step1);
        let (step3, c3) = scrub_card_pan(&step2);
        let (step4, c4) = scrub_phone(&step3);
        let (step5, c5) = scrub_email(&step4);
        redacted_pii += c1 + c2 + c3 + c4 + c5;
        out_lines.push(step5);
    }

    PiiRedactionReport {
        text: out_lines.join("\n"),
        redacted_lines: base.redacted_lines,
        dropped_key_blocks: base.dropped_key_blocks,
        scrubbed_urls: base.scrubbed_urls,
        redacted_pii,
    }
}

/// R3-M2: Whole-text multi-line secret & PII redaction that preserves exact 1:1 `\n`
/// line count so code chunk `start_line`/`end_line` always match the original file.
pub fn redact_secrets_and_pii_preserving_lines(text: &str) -> PiiRedactionReport {
    const MAX_CHAIN_JOINS: u8 = 4;
    let raw_lines: Vec<&str> = text.split('\n').collect();
    let mut out_lines: Vec<String> = raw_lines
        .iter()
        .map(|l| l.strip_suffix('\r').unwrap_or(l).to_string())
        .collect();

    // Group lines using the exact same continuation rules as `join_secret_continuation_lines`,
    // while tracking the original 0-based line indices belonging to each logical group.
    let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
    let mut in_pem_group = false;
    let mut pending_join = false;
    let mut join_depth: u8 = 0;

    for (idx, raw_line) in raw_lines.iter().enumerate() {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if in_pem_group {
            groups.push((line.to_string(), vec![idx]));
            if is_pem_end(line) {
                in_pem_group = false;
            }
            pending_join = false;
            join_depth = 0;
            continue;
        }
        if is_pem_begin(line) {
            in_pem_group = !is_pem_end(line);
            groups.push((line.to_string(), vec![idx]));
            pending_join = false;
            join_depth = 0;
            continue;
        }
        let trimmed = line.trim();
        if pending_join {
            if let Some((prev_text, prev_indices)) = groups.last_mut() {
                prev_indices.push(idx);
                if !trimmed.is_empty() {
                    prev_text.push(' ');
                    prev_text.push_str(trimmed);
                    join_depth = join_depth.saturating_add(1);
                    pending_join = join_depth < MAX_CHAIN_JOINS
                        && line_awaits_secret_continuation(prev_text.trim());
                }
                continue;
            }
        }
        groups.push((line.to_string(), vec![idx]));
        join_depth = 0;
        pending_join = line_awaits_secret_continuation(trimmed);
    }

    let scrub_pii_line = |s: &str| -> (String, usize) {
        let (s1, c1) = scrub_kr_rrn(s);
        let (s2, c2) = scrub_us_ssn(&s1);
        let (s3, c3) = scrub_card_pan(&s2);
        let (s4, c4) = scrub_phone(&s3);
        let (s5, c5) = scrub_email(&s4);
        (s5, c1 + c2 + c3 + c4 + c5)
    };

    let mut in_key_block = false;
    let mut redacted_lines = 0usize;
    let mut dropped_key_blocks = 0usize;
    let mut scrubbed_urls = 0usize;
    let mut redacted_pii = 0usize;

    for (logical_line, orig_indices) in groups {
        if in_key_block {
            redacted_lines += 1;
            for orig_idx in orig_indices {
                out_lines[orig_idx] = String::new();
            }
            if is_pem_end(&logical_line) {
                in_key_block = false;
            }
            continue;
        }
        if is_pem_begin(&logical_line) {
            in_key_block = !is_pem_end(&logical_line);
            dropped_key_blocks += 1;
            redacted_lines += 1;
            out_lines[orig_indices[0]] = REDACTED_LINE_MARKER.to_string();
            for orig_idx in &orig_indices[1..] {
                out_lines[*orig_idx] = String::new();
            }
            continue;
        }
        if line_looks_secret(&logical_line) {
            redacted_lines += 1;
            out_lines[orig_indices[0]] = REDACTED_LINE_MARKER.to_string();
            for orig_idx in &orig_indices[1..] {
                out_lines[*orig_idx] = String::new();
            }
            continue;
        }
        let mut single_pii = 0usize;
        for &orig_idx in &orig_indices {
            let (url_scrubbed, url_cnt) = scrub_urls(&out_lines[orig_idx]);
            scrubbed_urls += url_cnt;
            let (pii_scrubbed, pii_cnt) = scrub_pii_line(&url_scrubbed);
            single_pii += pii_cnt;
            out_lines[orig_idx] = pii_scrubbed;
        }
        if orig_indices.len() > 1 {
            let (_, joined_pii) = scrub_pii_line(&logical_line);
            if joined_pii > single_pii {
                redacted_pii += joined_pii;
                out_lines[orig_indices[0]] = REDACTED_LINE_MARKER.to_string();
                for orig_idx in &orig_indices[1..] {
                    out_lines[*orig_idx] = String::new();
                }
                continue;
            }
        }
        redacted_pii += single_pii;
    }

    PiiRedactionReport {
        text: out_lines.join("\n"),
        redacted_lines,
        dropped_key_blocks,
        scrubbed_urls,
        redacted_pii,
    }
}

fn is_valid_kr_rrn_digits(d: &[u8; 13]) -> bool {
    let month = d[2] * 10 + d[3];
    let day = d[4] * 10 + d[5];
    let gender = d[6];
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) || !(1..=8).contains(&gender) {
        return false;
    }
    const WEIGHTS: [u32; 12] = [2, 3, 4, 5, 6, 7, 8, 9, 2, 3, 4, 5];
    let sum: u32 = WEIGHTS
        .iter()
        .zip(d[..12].iter())
        .map(|(w, digit)| w * u32::from(*digit))
        .sum();
    let expected = if gender <= 4 {
        (11 - (sum % 11)) % 10
    } else {
        (13 - (sum % 11)) % 10
    };
    u32::from(d[12]) == expected
}

fn scrub_kr_rrn(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 14 <= bytes.len() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let next_ok = i + 14 == bytes.len() || !bytes[i + 14].is_ascii_digit();
            let sep = bytes[i + 6];
            if prev_ok
                && next_ok
                && (sep == b'-' || sep == b' ')
                && bytes[i..i + 6].iter().all(u8::is_ascii_digit)
                && bytes[i + 7..i + 14].iter().all(u8::is_ascii_digit)
            {
                let mut d = [0u8; 13];
                for k in 0..6 {
                    d[k] = bytes[i + k] - b'0';
                }
                for k in 0..7 {
                    d[6 + k] = bytes[i + 7 + k] - b'0';
                }
                if is_valid_kr_rrn_digits(&d) {
                    out.push_str("[REDACTED_KR_RRN]");
                    count += 1;
                    i += 14;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

fn scrub_us_ssn(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        if i + 11 <= bytes.len() {
            let prev_ok = i == 0 || !bytes[i - 1].is_ascii_digit();
            let next_ok = i + 11 == bytes.len() || !bytes[i + 11].is_ascii_digit();
            if prev_ok
                && next_ok
                && bytes[i + 3] == b'-'
                && bytes[i + 6] == b'-'
                && bytes[i..i + 3].iter().all(u8::is_ascii_digit)
                && bytes[i + 4..i + 6].iter().all(u8::is_ascii_digit)
                && bytes[i + 7..i + 11].iter().all(u8::is_ascii_digit)
            {
                let area = &line[i..i + 3];
                let group = &line[i + 4..i + 6];
                let serial = &line[i + 7..i + 11];
                let area_num: u16 = area.parse().unwrap_or(0);
                if area_num != 0
                    && area_num != 666
                    && area_num < 900
                    && group != "00"
                    && serial != "0000"
                {
                    out.push_str("[REDACTED_SSN]");
                    count += 1;
                    i += 11;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

fn matches_card_prefix(digits: &[u8]) -> bool {
    if digits.len() < 13 || digits.len() > 19 {
        return false;
    }
    let d0 = digits[0];
    let p2 = u16::from(d0) * 10 + u16::from(digits[1]);
    let p4 = p2 * 100 + u16::from(digits[2]) * 10 + u16::from(digits[3]);
    d0 == 4
        || (51..=55).contains(&p2)
        || (2221..=2720).contains(&p4)
        || p2 == 34
        || p2 == 37
        || p4 == 6011
        || p2 == 65
        || p2 == 35
        || p2 == 62
}

fn passes_luhn(digits: &[u8]) -> bool {
    let mut sum = 0u32;
    let mut double = false;
    for &d in digits.iter().rev() {
        let mut val = u32::from(d);
        if double {
            val *= 2;
            if val > 9 {
                val -= 9;
            }
        }
        sum += val;
        double = !double;
    }
    sum > 0 && sum % 10 == 0
}

fn scrub_card_pan(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_ok && bytes[i].is_ascii_digit() {
            let mut j = i;
            let mut digits = Vec::with_capacity(20);
            let mut boundaries = Vec::with_capacity(8);
            while j < bytes.len() {
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    digits.push(bytes[j] - b'0');
                    j += 1;
                }
                if digits.len() > 19 {
                    break;
                }
                let next_ok = j == bytes.len() || !bytes[j].is_ascii_alphanumeric();
                if (13..=19).contains(&digits.len()) && next_ok {
                    boundaries.push((digits.len(), j));
                }
                if j + 1 < bytes.len()
                    && (bytes[j] == b'-' || bytes[j] == b' ')
                    && bytes[j + 1].is_ascii_digit()
                {
                    j += 1;
                } else {
                    break;
                }
            }
            const PREFERRED_CARD_LENS: [usize; 7] = [16, 15, 19, 18, 17, 14, 13];
            let matched_end = PREFERRED_CARD_LENS.iter().find_map(|&want_len| {
                boundaries.iter().find_map(|&(dlen, end)| {
                    if dlen == want_len
                        && matches_card_prefix(&digits[..dlen])
                        && passes_luhn(&digits[..dlen])
                    {
                        Some(end)
                    } else {
                        None
                    }
                })
            });
            if let Some(end) = matched_end {
                out.push_str("[REDACTED_CARD]");
                count += 1;
                i = end;
                continue;
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

/// Returns `true` for invisible formatting, BiDi override/isolate, soft-hyphen,
/// word-joiner, zero-width, BOM, and Unicode Tag characters.
pub fn is_invisible_or_bidi_char(c: char) -> bool {
    matches!(
        c as u32,
        0x00AD
            | 0x061C
            | 0x180E
            | 0x200B..=0x200F
            | 0x202A..=0x202E
            | 0x2060..=0x2064
            | 0x2066..=0x2069
            | 0xFEFF
            | 0xE0000..=0xE007F
    )
}

/// Strip ANSI escape sequences (CSI, OSC, DCS/APC/PM/SOS, 2-byte ESC), 8-bit C1
/// controls, C0 controls except `\n` and `\t`, DEL, and invisible/BiDi/zero-width
/// Unicode formatting characters.
pub fn strip_ansi_bidi_and_controls(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            match chars.peek().copied() {
                Some('[') => {
                    chars.next();
                    // CSI sequence ends with a final byte in 0x40..=0x7E.
                    for n in chars.by_ref() {
                        if ('@'..='~').contains(&n) {
                            break;
                        }
                    }
                }
                Some(']') => {
                    chars.next();
                    // OSC sequence ends with BEL (\x07) or ST (\x1b\\).
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some('P' | '_' | '^' | 'X') => {
                    chars.next();
                    // DCS/APC/PM/SOS string ends with ST (\x1b\\) or BEL.
                    while let Some(n) = chars.next() {
                        if n == '\x07' {
                            break;
                        }
                        if n == '\x1b' && chars.peek() == Some(&'\\') {
                            chars.next();
                            break;
                        }
                    }
                }
                Some(_) => {
                    chars.next();
                }
                None => {}
            }
            continue;
        }
        let code = c as u32;
        if code == 0x9B {
            // 8-bit C1 CSI
            for n in chars.by_ref() {
                if ('@'..='~').contains(&n) {
                    break;
                }
            }
            continue;
        }
        if code == 0x9D {
            // 8-bit C1 OSC
            while let Some(n) = chars.next() {
                if n == '\x07' || n as u32 == 0x9C {
                    break;
                }
                if n == '\x1b' && chars.peek() == Some(&'\\') {
                    chars.next();
                    break;
                }
            }
            continue;
        }
        if (0x80..=0x9F).contains(&code) {
            continue;
        }
        if (code < 0x20 && c != '\n' && c != '\t') || code == 0x7F {
            continue;
        }
        if is_invisible_or_bidi_char(c) {
            continue;
        }
        out.push(c);
    }
    out
}

/// Strip ANSI/BiDi/C0/C1/zero-width characters FIRST so obfuscated split secrets
/// are reassembled, then redact secrets and PII.
pub fn sanitize_for_storage_and_display(input: &str) -> String {
    let stripped = strip_ansi_bidi_and_controls(input);
    redact_secrets_and_pii(&stripped).text
}

/// Strip URL `userinfo@` credentials, `?query` parameters, and `#fragment`
/// suffixes, plus ANSI/BiDi/C0/C1/zero-width controls and secret/PII tokens.
pub fn strip_url_credentials_and_query(raw: &str) -> String {
    let clean = strip_ansi_bidi_and_controls(raw);
    let trimmed = clean.trim();
    if let Some((scheme, rest)) = trimmed.split_once("://") {
        let auth_end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = &rest[..auth_end];
        let host_port = authority
            .rsplit_once('@')
            .map(|(_, hp)| hp)
            .unwrap_or(authority);
        let tail = &rest[auth_end..];
        let path_only = tail.split(['?', '#']).next().unwrap_or("");
        let rebuilt = format!("{scheme}://{host_port}{path_only}");
        redact_secrets_and_pii(&rebuilt).text
    } else {
        let no_query = trimmed.split(['?', '#']).next().unwrap_or("");
        redact_secrets_and_pii(no_query).text
    }
}

fn line_awaits_secret_continuation(trimmed: &str) -> bool {
    if trimmed.is_empty() {
        return false;
    }
    let lower = trimmed.to_ascii_lowercase();
    let ends_auth_scheme = lower == "bearer"
        || lower == "basic"
        || lower == "token"
        || lower == "digest"
        || lower.ends_with(" bearer")
        || lower.ends_with(":bearer")
        || lower.ends_with("=bearer")
        || lower.ends_with(" basic")
        || lower.ends_with(":basic")
        || lower.ends_with("=basic")
        || lower.ends_with(" token")
        || lower.ends_with(":token")
        || lower.ends_with("=token")
        || lower.ends_with(" digest")
        || lower.ends_with(":digest")
        || lower.ends_with("=digest");
    if ends_auth_scheme {
        return true;
    }
    let stripped_sep = lower
        .strip_suffix(':')
        .or_else(|| lower.strip_suffix('='))
        .map(|s| s.trim_end_matches(['"', '\'', ' ', '\t']));
    if let Some(lhs) = stripped_sep {
        let key_token = lhs
            .rsplit(|c: char| c.is_whitespace() || matches!(c, '{' | ',' | '"' | '\''))
            .next()
            .unwrap_or("")
            .replace('-', "_");
        const SAFE_KEYS: &[&str] = &[
            "public_key",
            "ssh_public_key",
            "sort_key",
            "cache_key",
            "primary_key",
            "foreign_key",
            "normalized_key",
            "lease_key",
            "token_limit",
            "max_tokens",
            "token_count",
            "secret_name",
            "secret_path",
            "token_path",
        ];
        if !SAFE_KEYS
            .iter()
            .any(|s| key_token == *s || key_token.ends_with(s))
            && (matches!(
                key_token.as_str(),
                "authorization"
                    | "proxy_authorization"
                    | "password"
                    | "passwd"
                    | "pwd"
                    | "passphrase"
                    | "secret"
                    | "token"
                    | "key"
                    | "apikey"
                    | "api_key"
                    | "비밀번호"
                    | "암호"
                    | "비밀키"
                    | "시크릿"
                    | "인증키"
                    | "토큰"
                    | "접근토큰"
                    | "액세스토큰"
            ) || key_token.ends_with("_key")
                || key_token.ends_with("_secret")
                || key_token.ends_with("_token")
                || key_token.ends_with("_password")
                || key_token.ends_with("_passwd")
                || key_token.ends_with("_apikey"))
        {
            return true;
        }
    }
    false
}

fn join_secret_continuation_lines(input: &str) -> String {
    const MAX_CHAIN_JOINS: u8 = 4;
    let mut joined_lines: Vec<String> = Vec::new();
    let mut in_pem = false;
    let mut pending_join = false;
    let mut join_depth: u8 = 0;

    for raw_line in input.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if in_pem {
            joined_lines.push(line.to_string());
            if is_pem_end(line) {
                in_pem = false;
            }
            pending_join = false;
            join_depth = 0;
            continue;
        }
        if is_pem_begin(line) {
            in_pem = !is_pem_end(line);
            joined_lines.push(line.to_string());
            pending_join = false;
            join_depth = 0;
            continue;
        }
        let trimmed = line.trim();
        if pending_join {
            if trimmed.is_empty() {
                continue;
            }
            if let Some(prev) = joined_lines.last_mut() {
                prev.push(' ');
                prev.push_str(trimmed);
                join_depth = join_depth.saturating_add(1);
                pending_join =
                    join_depth < MAX_CHAIN_JOINS && line_awaits_secret_continuation(prev.trim());
            } else {
                pending_join = false;
                join_depth = 0;
            }
            continue;
        }
        joined_lines.push(line.to_string());
        join_depth = 0;
        pending_join = line_awaits_secret_continuation(trimmed);
    }

    joined_lines.join("\n")
}

/// Two-pass single-line redaction for persisted memory rows, tags, and `MEMORY.md`:
/// pre-join dangling auth/secret header lines (outside PEM blocks), redact,
/// collapse whitespace, and redact again so multi-line or spaced secrets/PII
/// (e.g. `password:\nsecret`, `Authorization:\nBearer\n<tok>`, `010 1234\n5678`)
/// are always scrubbed while preserving multi-line PEM block detection on pass 1.
pub fn redact_and_collapse_single_line(input: &str) -> String {
    let prepared = join_secret_continuation_lines(input);
    let pass1 = redact_secrets_and_pii(&prepared).text;
    let collapsed = pass1.split_whitespace().collect::<Vec<_>>().join(" ");
    redact_secrets_and_pii(&collapsed).text
}

fn scrub_phone(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !bytes[i - 1].is_ascii_alphanumeric();
        if prev_ok {
            // Korean mobile: 010-XXXX-XXXX, 010[ +]XXXX[ +]XXXX, or 010XXXXXXXX
            if bytes[i..].starts_with(b"010") {
                if i + 13 <= bytes.len()
                    && bytes[i + 3] == b'-'
                    && bytes[i + 8] == b'-'
                    && bytes[i + 4..i + 8].iter().all(u8::is_ascii_digit)
                    && bytes[i + 9..i + 13].iter().all(u8::is_ascii_digit)
                    && (i + 13 == bytes.len() || !bytes[i + 13].is_ascii_alphanumeric())
                {
                    out.push_str("[REDACTED_PHONE]");
                    count += 1;
                    i += 13;
                    continue;
                }
                if i + 3 < bytes.len() && bytes[i + 3] == b' ' {
                    let mut p = i + 3;
                    while p < bytes.len() && bytes[p] == b' ' {
                        p += 1;
                    }
                    if p + 4 <= bytes.len() && bytes[p..p + 4].iter().all(u8::is_ascii_digit) {
                        let mid_start = p + 4;
                        let mut q = mid_start;
                        while q < bytes.len() && bytes[q] == b' ' {
                            q += 1;
                        }
                        if q > mid_start
                            && q + 4 <= bytes.len()
                            && bytes[q..q + 4].iter().all(u8::is_ascii_digit)
                            && (q + 4 == bytes.len() || !bytes[q + 4].is_ascii_alphanumeric())
                        {
                            out.push_str("[REDACTED_PHONE]");
                            count += 1;
                            i = q + 4;
                            continue;
                        }
                    }
                }
                if i + 11 <= bytes.len()
                    && bytes[i + 3..i + 11].iter().all(u8::is_ascii_digit)
                    && (i + 11 == bytes.len() || !bytes[i + 11].is_ascii_alphanumeric())
                {
                    out.push_str("[REDACTED_PHONE]");
                    count += 1;
                    i += 11;
                    continue;
                }
            }
            // E.164: +[1-9] followed by 7..=14 more digits (total 8..=15 digits)
            if bytes[i] == b'+' && i + 1 < bytes.len() && (b'1'..=b'9').contains(&bytes[i + 1]) {
                let mut j = i + 1;
                let mut digit_count = 0usize;
                let mut best_end: Option<usize> = None;
                while j < bytes.len() {
                    while j < bytes.len() && bytes[j].is_ascii_digit() {
                        digit_count += 1;
                        j += 1;
                    }
                    if digit_count > 15 {
                        break;
                    }
                    let next_ok = j == bytes.len() || !bytes[j].is_ascii_alphanumeric();
                    if (8..=15).contains(&digit_count) && next_ok {
                        best_end = Some(j);
                    }
                    if j + 1 < bytes.len()
                        && (bytes[j] == b'-' || bytes[j] == b' ')
                        && bytes[j + 1].is_ascii_digit()
                    {
                        j += 1;
                    } else {
                        break;
                    }
                }
                if let Some(end) = best_end {
                    out.push_str("[REDACTED_PHONE]");
                    count += 1;
                    i = end;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

fn is_email_local_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-')
}

fn is_email_domain_byte(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'-' || b == b'.'
}

fn scrub_email(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let mut out = String::with_capacity(line.len());
    let mut count = 0usize;
    let mut i = 0usize;
    while i < bytes.len() {
        let prev_ok = i == 0 || !is_email_local_byte(bytes[i - 1]);
        if prev_ok && bytes[i].is_ascii_alphanumeric() {
            let mut local_end = i;
            while local_end < bytes.len() && is_email_local_byte(bytes[local_end]) {
                local_end += 1;
            }
            if local_end > i
                && bytes[local_end - 1] != b'.'
                && local_end < bytes.len()
                && bytes[local_end] == b'@'
            {
                let dom_start = local_end + 1;
                let mut dom_end = dom_start;
                while dom_end < bytes.len() && is_email_domain_byte(bytes[dom_end]) {
                    dom_end += 1;
                }
                while dom_end > dom_start && bytes[dom_end - 1] == b'.' {
                    dom_end -= 1;
                }
                let domain = &line[dom_start..dom_end];
                let next_ok = dom_end == bytes.len()
                    || !(bytes[dom_end].is_ascii_alphanumeric()
                        || bytes[dom_end] == b'-'
                        || bytes[dom_end] == b'_');
                let domain_valid = if next_ok && domain.contains('.') {
                    let labels: Vec<&str> = domain.split('.').collect();
                    let all_labels_ok = labels
                        .iter()
                        .all(|lbl| !lbl.is_empty() && !lbl.starts_with('-') && !lbl.ends_with('-'));
                    let tld_ok = labels.last().is_some_and(|tld| {
                        tld.len() >= 2 && tld.bytes().all(|b| b.is_ascii_alphabetic())
                    });
                    all_labels_ok && tld_ok
                } else {
                    false
                };
                if domain_valid {
                    out.push_str("[REDACTED_EMAIL]");
                    count += 1;
                    i = dom_end;
                    continue;
                }
            }
        }
        let ch = line[i..].chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    (out, count)
}

const PRE_TOKEN_OR_JWT: u8 = 1;
const PRE_HINT: u8 = 2;
const PRE_PEM: u8 = 4;
pub(crate) const PRE_SCHEME: u8 = 8;
const PRE_NON_ASCII: u8 = 16;

const LOWER_LUT: [u8; 256] = {
    let mut t = [0u8; 256];
    let mut i = 0usize;
    while i < 256 {
        t[i] = if i >= b'A' as usize && i <= b'Z' as usize {
            (i + 32) as u8
        } else {
            i as u8
        };
        i += 1;
    }
    t
};

struct FastLinePrecheck {
    trigram_bits: [u64; 64],
    offsets: [u16; 4097],
    entries: Vec<(u32, &'static [u8], u8)>,
}

#[inline(always)]
pub(crate) fn trigram_hash_u32(tri: u32) -> usize {
    (tri.wrapping_mul(0x9E37_79B1) >> 20) as usize
}

#[inline(always)]
pub(crate) fn pack_trigram(b0: u8, b1: u8, b2: u8) -> u32 {
    ((b0 as u32) << 16) | ((b1 as u32) << 8) | (b2 as u32)
}

fn line_precheck_matcher() -> &'static FastLinePrecheck {
    static MATCHER: OnceLock<FastLinePrecheck> = OnceLock::new();
    MATCHER.get_or_init(|| {
        const PATS: &[(&[u8], u8)] = &[
            (b"sk-ant-", PRE_TOKEN_OR_JWT),
            (b"sk_live_", PRE_TOKEN_OR_JWT),
            (b"sk_test_", PRE_TOKEN_OR_JWT),
            (b"rk_live_", PRE_TOKEN_OR_JWT),
            (b"rk_test_", PRE_TOKEN_OR_JWT),
            (b"sk-", PRE_TOKEN_OR_JWT),
            (b"glpat-", PRE_TOKEN_OR_JWT),
            (b"xoxb-", PRE_TOKEN_OR_JWT),
            (b"xoxp-", PRE_TOKEN_OR_JWT),
            (b"xoxa-", PRE_TOKEN_OR_JWT),
            (b"xoxs-", PRE_TOKEN_OR_JWT),
            (b"xoxe-", PRE_TOKEN_OR_JWT),
            (b"gho_", PRE_TOKEN_OR_JWT),
            (b"ghp_", PRE_TOKEN_OR_JWT),
            (b"ghu_", PRE_TOKEN_OR_JWT),
            (b"ghs_", PRE_TOKEN_OR_JWT),
            (b"ghr_", PRE_TOKEN_OR_JWT),
            (b"github_pat_", PRE_TOKEN_OR_JWT),
            (b"npm_", PRE_TOKEN_OR_JWT),
            (b"hf_", PRE_TOKEN_OR_JWT),
            (b"gsk_", PRE_TOKEN_OR_JWT),
            (b"ya29.", PRE_TOKEN_OR_JWT),
            (b"dop_v1_", PRE_TOKEN_OR_JWT),
            (b"re_", PRE_TOKEN_OR_JWT),
            (b"sbp_", PRE_TOKEN_OR_JWT),
            (b"sg.", PRE_TOKEN_OR_JWT),
            (b"akia", PRE_TOKEN_OR_JWT),
            (b"asia", PRE_TOKEN_OR_JWT),
            (b"aiza", PRE_TOKEN_OR_JWT),
            (b"tvly-", PRE_TOKEN_OR_JWT),
            (b"bearer ", PRE_TOKEN_OR_JWT),
            (b"eyj", PRE_TOKEN_OR_JWT),
            (b"hooks.slack.com/services/", PRE_TOKEN_OR_JWT),
            (b"discord.com/api/", PRE_TOKEN_OR_JWT),
            (b"discordapp.com/api/", PRE_TOKEN_OR_JWT),
            (b"ptb.discord.com/api/", PRE_TOKEN_OR_JWT),
            (b"canary.discord.com/api/", PRE_TOKEN_OR_JWT),
            (b"ptb.discordapp.com/api/", PRE_TOKEN_OR_JWT),
            (b"canary.discordapp.com/api/", PRE_TOKEN_OR_JWT),
            (b"key", PRE_HINT),
            (b"token", PRE_HINT),
            (b"secret", PRE_HINT),
            (b"credential", PRE_HINT),
            (b"pass", PRE_HINT),
            (b"pwd", PRE_HINT),
            (b"authorization", PRE_HINT),
            (b"bearer", PRE_HINT),
            (b"-----begin ", PRE_PEM),
            (b"://", PRE_SCHEME),
        ];
        let mut trigram_bits = [0u64; 64];
        let mut buckets: Vec<Vec<(u32, &'static [u8], u8)>> =
            (0..4096).map(|_| Vec::new()).collect();
        for &(pat, kind) in PATS {
            let tri = pack_trigram(pat[0], pat[1], pat[2]);
            let h = trigram_hash_u32(tri);
            trigram_bits[h >> 6] |= 1u64 << (h & 63);
            buckets[h].push((tri, pat, kind));
        }
        let mut offsets = [0u16; 4097];
        let mut entries = Vec::with_capacity(PATS.len());
        for (idx, b) in buckets.into_iter().enumerate() {
            offsets[idx] = entries.len() as u16;
            entries.extend(b);
        }
        offsets[4096] = entries.len() as u16;
        FastLinePrecheck {
            trigram_bits,
            offsets,
            entries,
        }
    })
}

#[inline(always)]
pub(crate) fn precheck_trigram_bits() -> &'static [u64; 64] {
    &line_precheck_matcher().trigram_bits
}

#[inline(always)]
pub(crate) fn precheck_hit_at(
    bytes: &[u8],
    pos: usize,
    tri: u32,
    h: usize,
    flags: &mut u8,
) -> bool {
    let m = line_precheck_matcher();
    let s = m.offsets[h] as usize;
    let e = m.offsets[h + 1] as usize;
    let rem = bytes.len() - pos;
    let mut all_done = true;
    for &(pat_tri, pat, kind) in &m.entries[s..e] {
        if (*flags & kind) != 0 {
            continue;
        }
        if pat_tri == tri
            && rem >= pat.len()
            && bytes[pos..pos + pat.len()].eq_ignore_ascii_case(pat)
        {
            *flags |= kind;
        } else {
            all_done = false;
        }
    }
    all_done
}

fn fast_precheck_line(line: &str) -> u8 {
    let mut flags = if line.is_ascii() { 0u8 } else { PRE_NON_ASCII };
    let bytes = line.as_bytes();
    let len = bytes.len();
    if len < 3 {
        return flags;
    }
    let m = line_precheck_matcher();
    let mut live = m.trigram_bits;
    let mut tri =
        ((LOWER_LUT[bytes[0] as usize] as u32) << 8) | (LOWER_LUT[bytes[1] as usize] as u32);
    for (idx_m2, &b) in bytes[2..].iter().enumerate() {
        tri = ((tri << 8) | (LOWER_LUT[b as usize] as u32)) & 0x00FF_FFFF;
        let h = trigram_hash_u32(tri);
        let word = h >> 6;
        let bit = 1u64 << (h & 63);
        if (live[word] & bit) != 0 && precheck_hit_at(bytes, idx_m2, tri, h, &mut flags) {
            live[word] &= !bit;
        }
    }
    flags
}

/// Reuses precomputed fused ASCII precheck flags to skip a redundant full-input scan.
pub(crate) fn redact_secrets_with_ascii_flags(
    text: &str,
    env_flags: u8,
    has_cr: bool,
) -> RedactionReport {
    if env_flags == 0 && !has_cr {
        return RedactionReport {
            text: text.to_string(),
            redacted_lines: 0,
            dropped_key_blocks: 0,
            scrubbed_urls: 0,
        };
    }
    if env_flags == PRE_SCHEME && !has_cr {
        let (scrubbed, count) = scrub_urls(text);
        return RedactionReport {
            text: scrubbed,
            redacted_lines: 0,
            dropped_key_blocks: 0,
            scrubbed_urls: count,
        };
    }
    redact_secrets(text)
}

pub fn redact_secrets(text: &str) -> RedactionReport {
    // Fast single-line clean path (avoids Vec + second full copy when no secret/URL triggers exist).
    if !text.contains('\n') {
        let line = text.strip_suffix('\r').unwrap_or(text);
        let flags = fast_precheck_line(line);
        if flags == 0 {
            return RedactionReport {
                text: line.to_string(),
                redacted_lines: 0,
                dropped_key_blocks: 0,
                scrubbed_urls: 0,
            };
        }
        if (flags & PRE_PEM) != 0 && is_pem_begin(line) {
            return RedactionReport {
                text: REDACTED_LINE_MARKER.to_string(),
                redacted_lines: 1,
                dropped_key_blocks: 1,
                scrubbed_urls: 0,
            };
        }
        if (flags & (PRE_TOKEN_OR_JWT | PRE_HINT | PRE_NON_ASCII)) != 0
            && line_looks_secret_with_flags(line, flags)
        {
            return RedactionReport {
                text: REDACTED_LINE_MARKER.to_string(),
                redacted_lines: 1,
                dropped_key_blocks: 0,
                scrubbed_urls: 0,
            };
        }
        if (flags & PRE_SCHEME) != 0 {
            let (scrubbed, count) = scrub_urls(line);
            return RedactionReport {
                text: scrubbed,
                redacted_lines: 0,
                dropped_key_blocks: 0,
                scrubbed_urls: count,
            };
        }
        return RedactionReport {
            text: line.to_string(),
            redacted_lines: 0,
            dropped_key_blocks: 0,
            scrubbed_urls: 0,
        };
    }

    let mut out_lines = Vec::new();
    let mut in_key_block = false;
    let mut redacted_lines = 0usize;
    let mut dropped_key_blocks = 0usize;
    let mut scrubbed_urls = 0usize;

    for raw_line in text.split('\n') {
        let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
        if in_key_block {
            redacted_lines += 1;
            if is_pem_end(line) {
                in_key_block = false;
            }
            continue;
        }
        let flags = fast_precheck_line(line);
        if flags == 0 {
            out_lines.push(line.to_string());
            continue;
        }
        if (flags & PRE_PEM) != 0 && is_pem_begin(line) {
            in_key_block = !is_pem_end(line);
            dropped_key_blocks += 1;
            redacted_lines += 1;
            out_lines.push(REDACTED_LINE_MARKER.to_string());
            continue;
        }
        if (flags & (PRE_TOKEN_OR_JWT | PRE_HINT | PRE_NON_ASCII)) != 0
            && line_looks_secret_with_flags(line, flags)
        {
            redacted_lines += 1;
            out_lines.push(REDACTED_LINE_MARKER.to_string());
            continue;
        }
        if (flags & PRE_SCHEME) != 0 {
            let (scrubbed, count) = scrub_urls(line);
            scrubbed_urls += count;
            out_lines.push(scrubbed);
        } else {
            out_lines.push(line.to_string());
        }
    }

    RedactionReport {
        text: out_lines.join("\n"),
        redacted_lines,
        dropped_key_blocks,
        scrubbed_urls,
    }
}

fn is_pem_begin(line: &str) -> bool {
    let Some(pos) = line.find("-----BEGIN ") else {
        return false;
    };
    let rest = &line[pos + "-----BEGIN ".len()..];
    rest.contains("KEY-----")
        || rest.contains("PRIVATE KEY BLOCK-----")
        || rest.contains("CERTIFICATE-----")
}

fn is_pem_end(line: &str) -> bool {
    let Some(pos) = line.find("-----END ") else {
        return false;
    };
    let rest = &line[pos + "-----END ".len()..];
    rest.contains("KEY-----")
        || rest.contains("PRIVATE KEY BLOCK-----")
        || rest.contains("CERTIFICATE-----")
}

fn has_korean_secret_assignment(line: &str) -> bool {
    // M-6: Fast-path out when no assignment separator exists (avoids 7 full scans on 500 KB Korean prose).
    if !line.contains(':') && !line.contains('=') {
        return false;
    }
    const KO_LABELS: &[&str] = &[
        "비밀번호",
        "암호",
        "비밀키",
        "시크릿",
        "인증키",
        "접근토큰",
        "액세스토큰",
    ];
    for label in KO_LABELS {
        let mut cursor = 0;
        while let Some(rel) = line[cursor..].find(label) {
            let start = cursor + rel;
            let end = start + label.len();
            let after = line[end..].trim_start_matches(['"', '\'', ' ', '\t']);
            if let Some(val_raw) = after.strip_prefix(':').or_else(|| after.strip_prefix('=')) {
                let val = val_raw.trim_start_matches([' ', '\t', '"', '\'']);
                let lower_val = val.to_ascii_lowercase();
                if !val.is_empty()
                    && !matches!(val.as_bytes()[0], b',' | b'}' | b']')
                    && !lower_val.starts_with("null")
                    && !lower_val.starts_with("none")
                    && !lower_val.starts_with("[redacted")
                    && !lower_val.starts_with("[line left out")
                {
                    return true;
                }
            }
            cursor = end;
        }
    }
    false
}

fn line_looks_secret(line: &str) -> bool {
    line_looks_secret_with_flags(line, fast_precheck_line(line))
}

fn line_looks_secret_with_flags(line: &str, flags: u8) -> bool {
    if (flags & PRE_TOKEN_OR_JWT) != 0 && (has_secret_token_shape(line) || has_jwt_shape(line)) {
        return true;
    }
    if (flags & PRE_NON_ASCII) != 0 && has_korean_secret_assignment(line) {
        return true;
    }
    if (flags & PRE_HINT) == 0 {
        return false;
    }
    let lower = line.to_ascii_lowercase();
    has_secret_assignment(&lower)
}

fn has_secret_token_shape(line: &str) -> bool {
    const PREFIXES: &[(&str, usize)] = &[
        ("sk-ant-", 8),
        ("sk_live_", 12),
        ("sk_test_", 12),
        ("rk_live_", 12),
        ("rk_test_", 12),
        ("sk-", 16),
        ("glpat-", 16),
        ("xoxb-", 8),
        ("xoxp-", 8),
        ("xoxa-", 8),
        ("xoxs-", 8),
        ("xoxe-", 8),
        ("gho_", 16),
        ("ghp_", 16),
        ("ghu_", 16),
        ("ghs_", 16),
        ("ghr_", 16),
        ("github_pat_", 16),
        ("npm_", 20),
        ("hf_", 20),
        ("gsk_", 16),
        ("ya29.", 16),
        ("dop_v1_", 16),
        ("re_", 16),
        ("sbp_", 16),
        ("SG.", 16),
        ("AKIA", 16),
        ("ASIA", 16),
        ("AIza", 20),
        ("tvly-", 12),
    ];

    for (prefix, min_tail) in PREFIXES {
        let mut cursor = 0;
        while let Some(rel) = line[cursor..].find(prefix) {
            let pos = cursor + rel;
            let boundary_ok = pos == 0 || {
                let prev = line.as_bytes()[pos - 1];
                !(prev.is_ascii_alphanumeric() || prev == b'_' || prev == b'-')
            };
            let tail_start = pos + prefix.len();
            if boundary_ok {
                let tail_len = line[tail_start..]
                    .bytes()
                    .take_while(|b| {
                        b.is_ascii_alphanumeric() || *b == b'_' || *b == b'-' || *b == b'.'
                    })
                    .count();
                if tail_len >= *min_tail {
                    return true;
                }
            }
            cursor = tail_start;
        }
    }

    let lower = line.to_ascii_lowercase();
    if has_webhook_secret_url(&lower) {
        return true;
    }
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("bearer ") {
        let pos = cursor + rel + 7;
        let after = lower[pos..].trim_start();
        let tok_len = after
            .bytes()
            .take_while(|b| {
                b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'~' | b'+' | b'/' | b'-')
            })
            .count();
        if tok_len >= 16 {
            return true;
        }
        cursor = pos;
    }
    false
}

fn has_webhook_secret_url(lower: &str) -> bool {
    // Slack incoming webhook URLs: http(s)://hooks.slack.com/services/<T>/<B>/<X>
    {
        let marker = "hooks.slack.com/services/";
        let mut cursor = 0;
        while let Some(rel) = lower[cursor..].find(marker) {
            let abs = cursor + rel;
            let scheme_ok = lower[..abs].ends_with("https://") || lower[..abs].ends_with("http://");
            let tail_start = abs + marker.len();
            if scheme_ok {
                let tail_end = lower[tail_start..]
                    .find(|c: char| {
                        c.is_ascii_whitespace()
                            || matches!(c, '?' | '#' | ')' | ']' | '"' | '\'' | '>')
                    })
                    .map_or(lower.len(), |off| tail_start + off);
                let tail = &lower[tail_start..tail_end];
                let segs: Vec<&str> = tail.split('/').filter(|s| !s.is_empty()).collect();
                if segs.len() >= 3 && segs.last().is_some_and(|last| !last.is_empty()) {
                    return true;
                }
            }
            cursor = tail_start;
        }
    }

    // Discord webhook URLs across standard, ptb, and canary hosts and optional /api/v<N>/ prefixes.
    const DISCORD_API_MARKERS: &[&str] = &[
        "discord.com/api/",
        "discordapp.com/api/",
        "ptb.discord.com/api/",
        "canary.discord.com/api/",
        "ptb.discordapp.com/api/",
        "canary.discordapp.com/api/",
    ];
    for &marker in DISCORD_API_MARKERS {
        let mut cursor = 0;
        while let Some(rel) = lower[cursor..].find(marker) {
            let abs = cursor + rel;
            let scheme_ok = lower[..abs].ends_with("https://") || lower[..abs].ends_with("http://");
            let after_api = abs + marker.len();
            if scheme_ok {
                let mut rem = &lower[after_api..];
                if let Some(after_v) = rem.strip_prefix('v') {
                    let digit_len = after_v.bytes().take_while(|b| b.is_ascii_digit()).count();
                    if digit_len > 0 && after_v[digit_len..].starts_with('/') {
                        rem = &after_v[digit_len + 1..];
                    }
                }
                if let Some(tail_full) = rem.strip_prefix("webhooks/") {
                    let tail_end = tail_full
                        .find(|c: char| {
                            c.is_ascii_whitespace()
                                || matches!(c, '?' | '#' | ')' | ']' | '"' | '\'' | '>')
                        })
                        .unwrap_or(tail_full.len());
                    let segs: Vec<&str> = tail_full[..tail_end]
                        .split('/')
                        .filter(|s| !s.is_empty())
                        .collect();
                    if segs.len() >= 2 && segs.last().is_some_and(|last| last.len() >= 4) {
                        return true;
                    }
                }
            }
            cursor = after_api;
        }
    }
    false
}

fn has_jwt_shape(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    if has_webhook_secret_url(&lower) {
        return true;
    }
    let mut cursor = 0;
    while let Some(rel) = lower[cursor..].find("eyj") {
        let start = cursor + rel;
        let rest = &line[start..];
        let segs: Vec<&str> = rest
            .split(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-' && c != '.')
            .next()
            .unwrap_or("")
            .split('.')
            .collect();
        if segs.len() >= 3 && segs[0].len() >= 13 && segs[1].len() >= 10 && segs[2].len() >= 6 {
            return true;
        }
        cursor = start + 3;
    }
    false
}

fn has_secret_assignment(lower: &str) -> bool {
    let normalized = lower.replace('-', "_");
    const SAFE_TOKEN_SUFFIXES: &[&str] = &[
        "token_limit",
        "token_count",
        "token_budget",
        "token_window",
        "token_size",
        "token_length",
        "token_max",
        "token_min",
        "token_usage",
        "token_cost",
        "token_rate",
        "token_price",
        "token_pricing",
        "token_ratio",
        "token_threshold",
        "token_offset",
        "token_index",
    ];
    const SECRET_KEYS: &[&str] = &[
        "x_api_key",
        "x_goog_api_key",
        "api_key",
        "apikey",
        "encryption_key",
        "signing_key",
        "master_key",
        "hmac_key",
        "aes_key",
        "access_token",
        "refresh_token",
        "bot_token",
        "auth_token",
        "client_secret",
        "jwt_secret",
        "session_secret",
        "app_secret",
        "private_key",
        "secret_access_key",
        "secret_key",
        "secret_token",
        "webhook_secret",
        "signing_secret",
        "db_password",
        "database_password",
        "credential",
        "credentials",
        "passphrase",
        "password",
        "passwd",
        "pwd",
        "authorization",
        "token",
        "secret",
    ];
    const SAFE_GENERIC_KEYS: &[&str] = &[
        "public_key",
        "ssh_public_key",
        "sort_key",
        "cache_key",
        "primary_key",
        "foreign_key",
        "normalized_key",
        "lease_key",
        "token_limit",
        "max_tokens",
        "token_count",
        "secret_name",
        "secret_path",
        "token_path",
    ];
    const GENERIC_SECRET_SUFFIXES: &[&str] = &[
        "_key",
        "_secret",
        "_token",
        "_password",
        "_passwd",
        "_apikey",
    ];

    for key in SECRET_KEYS {
        let mut cursor = 0;
        while let Some(rel) = normalized[cursor..].find(key) {
            let start = cursor + rel;
            let end = start + key.len();
            let prev_ok = start == 0
                || normalized[..start]
                    .chars()
                    .next_back()
                    .is_none_or(|c| !c.is_ascii_alphanumeric());
            if !prev_ok {
                cursor = end;
                continue;
            }
            if *key == "token"
                && SAFE_TOKEN_SUFFIXES
                    .iter()
                    .any(|s| normalized[start..].starts_with(s))
            {
                cursor = end;
                continue;
            }
            let after = normalized[end..].trim_start_matches(['"', '\'', ' ', '\t']);
            if let Some(val_raw) = after.strip_prefix(':').or_else(|| after.strip_prefix('=')) {
                let val = val_raw.trim_start_matches([' ', '\t', '"', '\'']);
                if !val.is_empty() && !matches!(val.as_bytes()[0], b',' | b'}' | b']') {
                    return true;
                }
            }
            cursor = end;
        }
    }

    // Match arbitrary identifier assignments ending in *_key, *_secret, *_token, *_password, *_passwd, *_apikey
    for sep in ['=', ':'] {
        let mut cursor = 0;
        while let Some(rel) = normalized[cursor..].find(sep) {
            let sep_pos = cursor + rel;
            let lhs = normalized[..sep_pos].trim_end_matches([' ', '\t', '"', '\'']);
            let ident_start = lhs
                .char_indices()
                .rev()
                .find(|&(_, c)| !c.is_ascii_alphanumeric() && c != '_')
                .map_or(0, |(idx, c)| idx + c.len_utf8());
            let ident = &lhs[ident_start..];
            if !ident.is_empty()
                && !SAFE_GENERIC_KEYS.contains(&ident)
                && !SAFE_GENERIC_KEYS.iter().any(|safe| ident.ends_with(safe))
                && GENERIC_SECRET_SUFFIXES
                    .iter()
                    .any(|sfx| ident.ends_with(sfx))
            {
                let rhs_raw = normalized[sep_pos + 1..].trim_start_matches([' ', '\t', '"', '\'']);
                let val_end = rhs_raw
                    .find(|c: char| {
                        c.is_ascii_whitespace() || matches!(c, ',' | '}' | ']' | '"' | '\'')
                    })
                    .unwrap_or(rhs_raw.len());
                let val = &rhs_raw[..val_end];
                let is_placeholder = matches!(
                    val,
                    "null" | "none" | "true" | "false" | "example" | "placeholder" | "changeme"
                ) || (val.starts_with('<') && val.ends_with('>'))
                    || val.starts_with("[redacted");
                if val.len() >= 8 && !is_placeholder {
                    return true;
                }
            }
            cursor = sep_pos + 1;
        }
    }
    false
}

/// M-6: Strictly single-pass `O(n)` URL credential/query/fragment scrubber.
/// Scans `bytes` monotonically for `b"://"` with bounded <=11-byte scheme lookback
/// (zero full-slice `to_ascii_lowercase()` copies!).
fn scrub_urls(line: &str) -> (String, usize) {
    let bytes = line.as_bytes();
    let len = bytes.len();
    if len < 6 {
        return (line.to_string(), 0);
    }

    let mut out: Option<String> = None;
    let mut cursor = 0usize;
    let mut scan = 0usize;
    let mut count = 0usize;

    while scan + 2 < len {
        // Fast byte search for `:` followed by `//`.
        let rel = match bytes[scan..len - 2].iter().position(|&b| b == b':') {
            Some(r) => r,
            None => break,
        };
        let colon = scan + rel;
        if bytes[colon + 1] != b'/' || bytes[colon + 2] != b'/' {
            scan = colon + 1;
            continue;
        }
        // Suffix-match longest-first schemes directly against `bytes[cursor..colon]`
        // for 100% Pass-2/3 equivalence (e.g. `foohttp://a@b`, `my_sftp://u:p@h`).
        const SCHEMES_LONGEST_FIRST: &[&[u8]] = &[
            b"mongodb+srv",
            b"postgresql",
            b"postgres",
            b"mongodb",
            b"rediss",
            b"https",
            b"mysql",
            b"redis",
            b"amqps",
            b"http",
            b"amqp",
            b"sftp",
            b"ftp",
            b"ssh",
        ];
        let prefix = &bytes[cursor..colon];
        if !SCHEMES_LONGEST_FIRST.iter().any(|s| {
            prefix.len() >= s.len() && prefix[prefix.len() - s.len()..].eq_ignore_ascii_case(s)
        }) {
            scan = colon + 1;
            continue;
        }

        let scheme_end = colon + 3;
        let mut url_end = scheme_end;
        while url_end < len {
            let b = bytes[url_end];
            if b.is_ascii_whitespace() || matches!(b, b')' | b']' | b'"' | b'\'' | b'>') {
                break;
            }
            url_end += 1;
        }

        let body_bytes = &bytes[scheme_end..url_end];
        let mut auth_end = body_bytes.len();
        let mut q_pos: Option<usize> = None;
        let mut f_pos: Option<usize> = None;
        let mut at_pos: Option<usize> = None;
        for (i, &b) in body_bytes.iter().enumerate() {
            if auth_end == body_bytes.len() {
                if b == b'@' {
                    at_pos = Some(i);
                } else if b == b'/' || b == b'?' || b == b'#' {
                    auth_end = i;
                }
            }
            if q_pos.is_none() && b == b'?' {
                q_pos = Some(i);
            }
            if f_pos.is_none() && b == b'#' {
                f_pos = Some(i);
                break;
            }
        }

        let body_start_off = at_pos.map_or(0, |p| p + 1);
        let cut_q = q_pos.filter(|&p| p >= body_start_off);
        let cut_f = f_pos.filter(|&p| p >= body_start_off);
        let modified = at_pos.is_some() || cut_q.is_some() || cut_f.is_some();
        if modified {
            let buf = out.get_or_insert_with(|| String::with_capacity(line.len()));
            buf.push_str(&line[cursor..scheme_end]);
            match (cut_q, cut_f) {
                (Some(qp), Some(fp)) if qp < fp => {
                    buf.push_str(&line[scheme_end + body_start_off..scheme_end + qp]);
                    buf.push_str("?…");
                }
                (Some(qp), _) => {
                    buf.push_str(&line[scheme_end + body_start_off..scheme_end + qp]);
                    buf.push_str("?…");
                }
                (None, Some(fp)) => {
                    buf.push_str(&line[scheme_end + body_start_off..scheme_end + fp]);
                    buf.push_str("#…");
                }
                (None, None) => {
                    buf.push_str(&line[scheme_end + body_start_off..url_end]);
                }
            }
            cursor = url_end;
            count += 1;
        }
        scan = url_end;
    }

    match out {
        Some(mut buf) => {
            buf.push_str(&line[cursor..]);
            (buf, count)
        }
        None => (line.to_string(), 0),
    }
}

pub fn scan_risk_findings(text: &str) -> Vec<RiskFinding> {
    let mut findings = Vec::new();
    let lower = text.to_ascii_lowercase();

    if crate::skill_lifecycle_fsm::has_remote_shell_exec_pattern(&lower) {
        findings.push(RiskFinding {
            kind: "pipe-to-shell".to_string(),
            detail: "download piped or substituted into a shell".to_string(),
        });
    }
    if lower.contains("sudo ") {
        findings.push(RiskFinding {
            kind: "sudo".to_string(),
            detail: "contains privileged sudo invocation".to_string(),
        });
    }
    if lower.contains("curl ")
        && (lower.contains(" -d @") || lower.contains(" --data @") || lower.contains(" -f @"))
    {
        findings.push(RiskFinding {
            kind: "sends-file".to_string(),
            detail: "curl uploads a local file body".to_string(),
        });
    }
    if text.chars().any(is_invisible_or_bidi_char) {
        findings.push(RiskFinding {
            kind: "invisible-unicode".to_string(),
            detail: "contains invisible bidirectional or zero-width unicode characters".to_string(),
        });
    }
    findings
}

pub fn is_never_read_import_path(rel_path: &Path) -> bool {
    for component in rel_path.components() {
        if matches!(component, Component::ParentDir) {
            return true;
        }
        let seg = component.as_os_str().to_string_lossy().to_ascii_lowercase();
        if NEVER_READ_FOLDERS.contains(&seg.as_str()) {
            return true;
        }
    }
    let Some(name_os) = rel_path.file_name() else {
        return false;
    };
    let name = name_os.to_string_lossy().to_ascii_lowercase();
    if name == ".env" || name.starts_with(".env.") || name == ".envrc" || name.ends_with(".env") {
        return true;
    }
    if matches!(
        name.as_str(),
        ".netrc"
            | ".npmrc"
            | ".pypirc"
            | ".pgpass"
            | ".htpasswd"
            | ".zsh_history"
            | ".bash_history"
            | "known_hosts"
            | "auth.json"
            | "auth_profiles"
            | "openclaw.json"
            | "clawdbot.json"
            | "moltbot.json"
            | "config.yaml"
            | "config.yml"
            | "config.toml"
            | "tools.json"
            | ".claude.json"
    ) {
        return true;
    }
    if name.starts_with("id_rsa")
        || name.starts_with("id_dsa")
        || name.starts_with("id_ecdsa")
        || name.starts_with("id_ed25519")
        || name.starts_with("auth-profiles")
        || name.starts_with("auth_profiles")
    {
        return true;
    }
    for ext in [
        ".pem",
        ".key",
        ".p12",
        ".pfx",
        ".ppk",
        ".jks",
        ".kdbx",
        ".ovpn",
        ".keychain",
        ".keychain-db",
        ".sqlite",
        ".sqlite3",
        ".db",
        ".db-wal",
        ".db-shm",
    ] {
        if name.ends_with(ext) {
            return true;
        }
    }
    ["secret", "token", "credential", "password"]
        .iter()
        .any(|needle| name.contains(needle))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_bot_child_env_strips_ambient_harness_extra_and_host_secrets() {
        let mut base = BTreeMap::new();
        base.insert("PATH".into(), "/usr/bin".into());
        base.insert("HOME".into(), "/tmp/home".into());
        base.insert("HARNESS_SESSION_ID".into(), "secret".into());
        base.insert("HARNESS_TOKEN".into(), "tok".into());
        base.insert("DISCORD_BOT_TOKEN".into(), "disc".into());
        base.insert("TELEGRAM_TOKEN".into(), "tg".into());
        base.insert("SLACK_BOT_TOKEN".into(), "sl".into());
        base.insert("GITHUB_TOKEN".into(), "ghp_xxx".into());
        base.insert("AWS_SECRET_ACCESS_KEY".into(), "aws".into());
        base.insert("LC_ALL".into(), "en_US.UTF-8".into());
        base.insert("ANTHROPIC_API_KEY".into(), "sk-ant-ok".into());

        let mut extra = BTreeMap::new();
        extra.insert("HARNESS_INJECTED".into(), Some("nope".into()));
        extra.insert("GITHUB_TOKEN".into(), Some("inject-nope".into()));
        extra.insert("LD_PRELOAD".into(), Some("/tmp/evil.so".into()));
        extra.insert("JEO_BOT_TURN_SLUG".into(), Some("sec".into()));

        let filtered = build_bot_child_env(&base, &extra);
        assert_eq!(filtered.get("PATH").map(String::as_str), Some("/usr/bin"));
        assert_eq!(
            filtered.get("LC_ALL").map(String::as_str),
            Some("en_US.UTF-8")
        );
        assert_eq!(
            filtered.get("JEO_BOT_TURN_SLUG").map(String::as_str),
            Some("sec")
        );
        assert!(!filtered.keys().any(|k| has_ld_prefix(k)));
        assert!(!filtered.contains_key("HARNESS_SESSION_ID"));
        assert!(!filtered.contains_key("HARNESS_TOKEN"));
        assert!(!filtered.contains_key("HARNESS_INJECTED"));
        assert!(!filtered.contains_key("DISCORD_BOT_TOKEN"));
        assert!(!filtered.contains_key("TELEGRAM_TOKEN"));
        assert!(!filtered.contains_key("SLACK_BOT_TOKEN"));
        assert!(!filtered.contains_key("GITHUB_TOKEN"));
        assert!(!filtered.contains_key("AWS_SECRET_ACCESS_KEY"));
        assert!(!filtered.contains_key("LD_PRELOAD"));
    }

    #[test]
    fn build_bot_child_env_isolates_all_discord_and_slack_vars() {
        let mut base = BTreeMap::new();
        base.insert("PATH".into(), "/usr/bin".into());
        base.insert("DISCORD_BOT_TOKEN".into(), "disc-tok".into());
        base.insert(
            "DISCORD_WEBHOOK_URL".into(),
            "https://discord.com/api/webhooks/1/a".into(),
        );
        base.insert("DISCORD_PUBLIC_KEY".into(), "abcd".into());
        base.insert("MY_DISCORD_WEBHOOK".into(), "https://example.com".into());
        base.insert("SLACK_BOT_TOKEN".into(), "xoxb-tok".into());
        base.insert(
            "SLACK_WEBHOOK_URL".into(),
            "https://hooks.slack.com/services/T/B/X".into(),
        );
        base.insert("SLACK_SIGNING_SECRET".into(), "sig-sec".into());
        base.insert("TEAM_SLACK_SIGNING".into(), "sig".into());

        let mut extra = BTreeMap::new();
        extra.insert("DISCORD_PUBLIC_KEY".into(), Some("inject".into()));
        extra.insert("SLACK_SIGNING_SECRET".into(), Some("inject".into()));
        extra.insert("SLACK_BOT_TOKEN".into(), Some("inject".into()));
        extra.insert("DISCORD_WEBHOOK_URL".into(), Some("inject".into()));

        let filtered = build_bot_child_env(&base, &extra);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered.get("PATH").map(String::as_str), Some("/usr/bin"));
        for k in [
            "DISCORD_BOT_TOKEN",
            "DISCORD_WEBHOOK_URL",
            "DISCORD_PUBLIC_KEY",
            "MY_DISCORD_WEBHOOK",
            "SLACK_BOT_TOKEN",
            "SLACK_WEBHOOK_URL",
            "SLACK_SIGNING_SECRET",
            "TEAM_SLACK_SIGNING",
        ] {
            assert!(!filtered.contains_key(k), "expected {k} stripped");
            assert!(is_forbidden_env_key(k), "expected {k} forbidden");
        }
    }

    #[test]
    fn scrub_urls_linear_handles_userinfo_query_fragment_and_schemes() {
        let (s1, c1) =
            scrub_urls("see https://user:pw@example.com/path?tok=1#sec and plain http://ok.test/a");
        assert_eq!(c1, 1);
        assert_eq!(
            s1,
            "see https://example.com/path?… and plain http://ok.test/a"
        );

        let (s2, c2) =
            scrub_urls("HTTP://a@b postgres://u:p@db:5432/app?ssl=1 mongodb+srv://x@cluster/");
        assert_eq!(c2, 3);
        assert_eq!(
            s2,
            "HTTP://b postgres://db:5432/app?… mongodb+srv://cluster/"
        );

        let (s3, c3) = scrub_urls("not a url: foo:bar baz://nope curl http://x ");
        assert_eq!(c3, 0);
        assert_eq!(s3, "not a url: foo:bar baz://nope curl http://x ");
    }

    #[test]
    fn redact_secrets_scrubs_keys_tokens_assignments_bearers_and_urls() {
        let sample = "\
hello world
-----BEGIN PGP PRIVATE KEY BLOCK-----
abc123
-----END PGP PRIVATE KEY BLOCK-----
token_limit: 4096
x-api-key: my-super-secret-value
the bearer token is bearer abcdefghijklmnopqrstuvwx
sk-ant-api03-1234567890abcdef
postgres://admin:pw@db.example.com/app
https://user:p@ss@db.example.com/app
HTTPS://user:pass@example.com/hook?key=secret#fragsecret
https://example.com/cb#access_token=xyz
";
        let report = redact_secrets(sample);
        assert!(report.text.contains("hello world"));
        assert!(report.text.contains("token_limit: 4096"));
        assert!(!report.text.contains("abc123"));
        assert!(!report.text.contains("my-super-secret-value"));
        assert!(!report.text.contains("abcdefghijklmnopqrstuvwx"));
        assert!(!report.text.contains("sk-ant-api03-1234567890abcdef"));
        assert!(!report.text.contains("admin:pw@"));
        assert!(!report.text.contains("p@ss@"));
        assert!(!report.text.contains("user:pass@"));
        assert!(!report.text.contains("fragsecret"));
        assert!(!report.text.contains("access_token=xyz"));
        assert!(report.text.contains("HTTPS://example.com/hook?…"));
        assert_eq!(report.dropped_key_blocks, 1);
        assert_eq!(report.scrubbed_urls, 3);
    }

    #[test]
    fn import_never_read_paths() {
        assert!(is_never_read_import_path(Path::new(".env.local")));
        assert!(is_never_read_import_path(Path::new("../escape")));
        assert!(is_never_read_import_path(Path::new("credentials/a.json")));
        assert!(is_never_read_import_path(Path::new("keys/id_ed25519")));
        assert!(is_never_read_import_path(Path::new("tools.json")));
        assert!(is_never_read_import_path(Path::new("state.db")));
        assert!(!is_never_read_import_path(Path::new("SOUL.md")));
        assert!(!is_never_read_import_path(Path::new("MEMORY.md")));
    }

    #[test]
    fn build_bot_child_env_allows_claude_config_dir_and_strips_host_injections() {
        let mut base = BTreeMap::new();
        base.insert("PATH".into(), "/usr/bin".into());
        base.insert("HOME".into(), "/tmp/home".into());
        base.insert("USERPROFILE".into(), "/tmp/home".into());
        base.insert("CLAUDE_CONFIG_DIR".into(), "/tmp/claude-alt".into());
        base.insert(
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC".into(),
            "1".into(),
        );
        base.insert("HARNESS_SESSION_ID".into(), "strip".into());
        base.insert("CLAUDECODE".into(), "1".into());
        base.insert("ANTIGRAVITY_CSRF_TOKEN".into(), "strip".into());
        base.insert("DISCORD_BOT_TOKEN".into(), "strip".into());
        base.insert("GITHUB_TOKEN".into(), "strip".into());
        base.insert("AWS_SECRET_ACCESS_KEY".into(), "strip".into());
        base.insert("DYLD_INSERT_LIBRARIES".into(), "/tmp/evil.dylib".into());
        base.insert("NODE_OPTIONS".into(), "--require=/tmp/evil.js".into());

        let filtered = build_bot_child_env(&base, &BTreeMap::new());
        assert_eq!(
            filtered.get("CLAUDE_CONFIG_DIR").map(String::as_str),
            Some("/tmp/claude-alt")
        );
        assert_eq!(
            filtered.get("USERPROFILE").map(String::as_str),
            Some("/tmp/home")
        );
        assert_eq!(
            filtered
                .get("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC")
                .map(String::as_str),
            Some("1")
        );
        for blocked in [
            "HARNESS_SESSION_ID",
            "CLAUDECODE",
            "ANTIGRAVITY_CSRF_TOKEN",
            "DISCORD_BOT_TOKEN",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "DYLD_INSERT_LIBRARIES",
            "NODE_OPTIONS",
        ] {
            assert!(
                !filtered.contains_key(blocked),
                "expected {blocked} to be stripped"
            );
        }
    }

    #[test]
    fn redact_secrets_handles_quoted_pem_encryption_key_and_word_boundaries() {
        // 1. Quoted PEM block assignment
        let quoted_pem =
            "SSH_KEY=\"-----BEGIN RSA PRIVATE KEY-----\nMIIEowIBAAKCAQEA\n-----END RSA PRIVATE KEY-----\"\nafter=ok\n";
        let r1 = redact_secrets(quoted_pem);
        assert_eq!(r1.dropped_key_blocks, 1);
        assert!(!r1.text.contains("MIIEowIBAAKCAQEA"));
        assert!(!r1.text.contains("BEGIN RSA PRIVATE KEY"));
        assert!(r1.text.contains("after=ok"));

        // 1b. Single-line PEM block does not swallow subsequent lines
        let single_pem =
            "SSH_KEY=\"-----BEGIN RSA PRIVATE KEY-----ABC-----END RSA PRIVATE KEY-----\"\nkeep_me\n";
        let r1b = redact_secrets(single_pem);
        assert_eq!(r1b.dropped_key_blocks, 1);
        assert!(r1b.text.contains("keep_me"));

        // 2. ENCRYPTION_KEY=<hex> and generic *_KEY assignments
        let enc = redact_secrets("ENCRYPTION_KEY=0123456789abcdef0123456789abcdef");
        assert_eq!(enc.redacted_lines, 1);
        assert!(!enc.text.contains("0123456789abcdef"));

        let custom_key = redact_secrets("MY_SERVICE_TOKEN=abcdef1234567890");
        assert_eq!(custom_key.redacted_lines, 1);
        assert!(!custom_key.text.contains("abcdef1234567890"));

        // 3-5. Ordinary words containing prefix substrings must NOT falsely trigger
        for safe in [
            "core_memory_budget_chars",
            "task-management-overview",
            "disk-utilization-reports",
            "public_key=ssh-ed25519-example",
            "max_tokens=100000000",
        ] {
            let r = redact_secrets(safe);
            assert_eq!(r.redacted_lines, 0, "false positive on {safe}: {}", r.text);
            assert_eq!(r.text, safe);
        }

        // Real token AFTER benign prefix substring on same line MUST still redact
        let mixed = "task-management-overview sk-1234567890abcdef1234";
        let rm = redact_secrets(mixed);
        assert_eq!(rm.redacted_lines, 1);
        assert!(!rm.text.contains("sk-1234567890abcdef1234"));
    }

    #[test]
    fn redact_secrets_redacts_discord_and_slack_webhook_urls() {
        for secret_url in [
            "https://discord.com/api/webhooks/123456789/abc_DEF-secret",
            "https://discordapp.com/api/webhooks/123456789/token12345?wait=true",
            "https://ptb.discord.com/api/webhooks/123456789/ptbSecret1",
            "https://canary.discord.com/api/webhooks/123456789/canarySecret1",
            "https://ptb.discordapp.com/api/webhooks/123456789/ptbLegacy1",
            "https://canary.discordapp.com/api/webhooks/123456789/canaryLegacy1",
            "https://discord.com/api/v10/webhooks/123456789/v10Secret1",
            "https://ptb.discord.com/api/v9/webhooks/123456789/v9PtbSecret",
            "https://canary.discord.com/api/v10/webhooks/123456789/v10Canary",
            "https://hooks.slack.com/services/T0001/B0002/SECRETTOKEN",
        ] {
            let report = redact_secrets(&format!("webhook: {secret_url}"));
            assert_eq!(
                report.redacted_lines, 1,
                "expected redaction for {secret_url}"
            );
            for leak in [
                "abc_DEF-secret",
                "token12345",
                "ptbSecret1",
                "canarySecret1",
                "ptbLegacy1",
                "canaryLegacy1",
                "v10Secret1",
                "v9PtbSecret",
                "v10Canary",
                "SECRETTOKEN",
            ] {
                assert!(
                    !report.text.contains(leak),
                    "leaked '{leak}' for {secret_url}: {}",
                    report.text
                );
            }
        }
        for safe_url in [
            "https://discord.com/developers/docs",
            "https://discord.com/api/v10/channels/123456789",
            "https://docs.discord.com/webhooks/overview",
            "https://hooks.slack.com/",
            "https://example.com/api/webhooks/123/abc",
        ] {
            let report = redact_secrets(safe_url);
            assert_eq!(
                report.redacted_lines, 0,
                "unexpected redaction for {safe_url}"
            );
            assert_eq!(report.text, safe_url);
        }
    }

    #[test]
    fn redact_secrets_and_pii_scrubs_valid_classes_and_preserves_non_pii() {
        // Valid Korean RRNs (citizen check digit 8, foreign check digit 1) and invalid checksum.
        let rrn_ok = redact_secrets_and_pii("id 900101-1234568 and 900101 5234561");
        assert_eq!(rrn_ok.text, "id [REDACTED_KR_RRN] and [REDACTED_KR_RRN]");
        assert_eq!(rrn_ok.redacted_pii, 2);
        let rrn_bad = redact_secrets_and_pii("not rrn 900101-1234569 or 901301-1234568");
        assert_eq!(rrn_bad.text, "not rrn 900101-1234569 or 901301-1234568");
        assert_eq!(rrn_bad.redacted_pii, 0);

        // US SSN valid vs invalid area/group/serial.
        let ssn_ok = redact_secrets_and_pii("ssn=123-45-6789");
        assert_eq!(ssn_ok.text, "ssn=[REDACTED_SSN]");
        let ssn_bad =
            redact_secrets_and_pii("000-45-6789 666-45-6789 900-45-6789 123-00-6789 123-45-0000");
        assert_eq!(ssn_bad.redacted_pii, 0);

        // Card PAN (Luhn-valid Visa/MC/Amex vs Luhn-invalid).
        let card_ok = redact_secrets_and_pii(
            "visa 4111-1111-1111-1111 mc 5500 0000 0000 0004 amex 378282246310005",
        );
        assert_eq!(
            card_ok.text,
            "visa [REDACTED_CARD] mc [REDACTED_CARD] amex [REDACTED_CARD]"
        );
        assert_eq!(card_ok.redacted_pii, 3);
        let card_bad = redact_secrets_and_pii("bad 4111-1111-1111-1112");
        assert_eq!(card_bad.redacted_pii, 0);

        // Phones (Korean 010 formats and E.164).
        let phones = redact_secrets_and_pii(
            "kr 010-1234-5678 / 010 1234 5678 / 01012345678 / +821012345678",
        );
        assert_eq!(
            phones.text,
            "kr [REDACTED_PHONE] / [REDACTED_PHONE] / [REDACTED_PHONE] / [REDACTED_PHONE]"
        );
        assert_eq!(phones.redacted_pii, 4);

        // Email vs bare @slug room mention.
        let email = redact_secrets_and_pii("ping @ops and @release-ops or mail alice@example.test");
        assert_eq!(
            email.text,
            "ping @ops and @release-ops or mail [REDACTED_EMAIL]"
        );
        assert_eq!(email.redacted_pii, 1);

        // Secret lines stay redacted via redact_secrets.
        let combined = redact_secrets_and_pii("api_key: supersecret12345\ncontact bob@example.com");
        assert_eq!(combined.redacted_lines, 1);
        assert_eq!(combined.redacted_pii, 1);
        assert!(combined.text.contains(REDACTED_LINE_MARKER));
        assert!(combined.text.contains("contact [REDACTED_EMAIL]"));

        // Unicode Tag characters (U+E0000..=U+E007F) detected as invisible-unicode.
        let findings = scan_risk_findings("clean\u{E0041}text");
        assert!(findings.iter().any(|f| f.kind == "invisible-unicode"));
    }

    #[test]
    fn redact_pii_handles_trailing_digits_and_sentence_period() {
        let card_cvv = redact_secrets_and_pii("4111 1111 1111 1111 123");
        assert_eq!(card_cvv.text, "[REDACTED_CARD] 123");
        assert_eq!(card_cvv.redacted_pii, 1);

        let card_year = redact_secrets_and_pii("4111-1111-1111-1111 2026");
        assert_eq!(card_year.text, "[REDACTED_CARD] 2026");
        assert_eq!(card_year.redacted_pii, 1);

        let phone_ext = redact_secrets_and_pii("+82 10 1234 5678 1234");
        assert_eq!(phone_ext.text, "[REDACTED_PHONE] 1234");
        assert_eq!(phone_ext.redacted_pii, 1);

        let email_period = redact_secrets_and_pii("Send to bob@example.com.");
        assert_eq!(email_period.text, "Send to [REDACTED_EMAIL].");
        assert_eq!(email_period.redacted_pii, 1);
    }

    #[test]
    fn h1_utf8_boundaries_around_colons_and_equals_never_panic() {
        let inputs = [
            "access token 한도: 100",
            "내 password는 이것=abc",
            "API token 발급 방법: 예시입니다",
            "🔥api_key=supersecretvalue123",
            "내my_secret_token=supersecretvalue123",
            "中文密钥secret_key:supersecret999",
            "토큰:값 그리고 키=값",
            "🎯password: hunter2secret",
        ];
        for sample in inputs {
            let out = redact_secrets_and_pii(sample);
            let _ = out.text;
        }
        assert!(redact_secrets_and_pii("🔥api_key=supersecretvalue123")
            .text
            .contains(REDACTED_LINE_MARKER));
        assert!(redact_secrets_and_pii("🎯password: hunter2secret")
            .text
            .contains(REDACTED_LINE_MARKER));
    }

    #[test]
    fn h3_two_pass_redaction_and_l4_invisible_chars() {
        assert!(
            !redact_and_collapse_single_line("password:\nhunter2secret").contains("hunter2secret")
        );
        assert!(
            !redact_and_collapse_single_line("Authorization: Bearer\nabcdefghijklmnop123456")
                .contains("abcdefghijklmnop123456")
        );
        assert!(!redact_and_collapse_single_line(
            "Authorization: Bearer\n\nabcdefghijklmnop123456"
        )
        .contains("abcdefghijklmnop123456"));
        assert_eq!(
            redact_and_collapse_single_line("call 010 1234\n5678"),
            "call [REDACTED_PHONE]"
        );
        assert_eq!(
            redact_and_collapse_single_line("call 010  1234  5678"),
            "call [REDACTED_PHONE]"
        );
        let pem = "keep\n-----BEGIN PRIVATE KEY-----\nMIIBVQIBADANBgkqhki\n-----END PRIVATE KEY-----\nafter";
        let pem_out = redact_and_collapse_single_line(pem);
        assert!(!pem_out.contains("MIIBVQIBADANBgkqhki"));
        assert!(pem_out.contains(REDACTED_LINE_MARKER));
        assert!(pem_out.contains("after"));

        for ch in ['\u{2060}', '\u{061C}', '\u{00AD}'] {
            let s = format!("clean{ch}text");
            assert!(
                scan_risk_findings(&s)
                    .iter()
                    .any(|f| f.kind == "invisible-unicode"),
                "expected invisible-unicode for U+{:04X}",
                ch as u32
            );
        }
    }

    #[test]
    fn r2_m2_chained_multiline_auth_headers_redacted() {
        for sample in [
            "Authorization:\nBearer\nabcdefghijklmnop123456",
            "Authorization:\n\nBearer\n\nabcdefghijklmnop123456",
            "Proxy-Authorization:\nBearer\nabcdefghijklmnop123456",
            "Authorization:\nBasic\nabcdefghijklmnop123456",
            "Authorization: Bearer\nabcdefghijklmnop123456",
            "Authorization:\nToken\nabcdefghijklmnop123456",
        ] {
            let out = redact_and_collapse_single_line(sample);
            assert!(
                !out.contains("abcdefghijklmnop123456"),
                "leaked token for {sample:?}: {out:?}"
            );
            assert!(out.contains(REDACTED_LINE_MARKER));
        }

        let mixed = "keep this note\nAuthorization:\nBearer\nabcdefghijklmnop123456";
        let mixed_out = redact_and_collapse_single_line(mixed);
        assert!(mixed_out.contains("keep this note"));
        assert!(!mixed_out.contains("abcdefghijklmnop123456"));

        assert_eq!(
            redact_and_collapse_single_line("benign line one\nbenign line two"),
            "benign line one benign line two"
        );
    }

    #[test]
    fn phase_b_pass2_multiline_korean_secrets_and_env_deny_list() {
        for sample in [
            "Authorization:\nBearer\nSUPER_SPLIT_TOK_998877",
            "password:\nSPLIT_PASS_998877",
            "\"password\":\nSPLIT_JSON_PASS_998877",
            "비밀번호: KO_SECRET_998877",
            "비밀번호:\nKO_SPLIT_998877",
            "암호=KO_PASS_998877",
            "암호:\nKO_PASS_SPLIT_998877",
            "비밀키: KO_PRIV_998877",
        ] {
            let out = redact_secrets_and_pii(sample).text;
            assert!(
                !out.contains("998877"),
                "secret leaked for {sample:?}: {out:?}"
            );
            assert!(out.contains(REDACTED_LINE_MARKER));
        }

        // Safe keys must not falsely join unrelated lines.
        let safe_doc = "cache_key:\nbenign_value_123";
        assert_eq!(redact_secrets_and_pii(safe_doc).text, safe_doc);

        for bad in [
            ".npmrc",
            ".netrc",
            "credentials.json",
            "prod.env",
            ".envrc",
            "nested/dir/local.env",
            "certs/server.pem",
            "keys/id_ed25519",
        ] {
            assert!(
                is_never_read_import_path(Path::new(bad)),
                "expected '{bad}' to be excluded"
            );
        }
        assert!(!is_never_read_import_path(Path::new("src/main.rs")));
    }

    #[test]
    fn m8_strip_ansi_bidi_controls_before_redaction_and_url_scrubbing() {
        let obfuscated = "token=\x1b[31msk-\u{200B}proj-\u{202E}1234567890\u{FEFF}abcdef123456\x1b[0m\u{200C}\u{200D}";
        let cleaned = sanitize_for_storage_and_display(obfuscated);
        assert!(
            !cleaned.contains("1234567890"),
            "split secret leaked: {cleaned:?}"
        );
        assert!(!cleaned.contains('\x1b'));
        assert!(!cleaned.contains('\u{200B}'));
        assert!(!cleaned.contains('\u{200C}'));
        assert!(!cleaned.contains('\u{200D}'));
        assert!(!cleaned.contains('\u{202E}'));
        assert!(!cleaned.contains('\u{FEFF}'));

        let c1_input = "hello\u{009B}31mworld\u{009D}0;title\x07\x08!";
        assert_eq!(strip_ansi_bidi_and_controls(c1_input), "helloworld!");

        let osc_input = "ok\x1b]8;;https://evil.example\x1b\\label\x1b]8;;\x1b\\";
        assert_eq!(strip_ansi_bidi_and_controls(osc_input), "oklabel");

        let url = "http://admin:supersecret@127.0.0.1:8017/v1?api_key=sk-proj-1234567890abcdef1234567890abcdef#frag";
        assert_eq!(
            strip_url_credentials_and_query(url),
            "http://127.0.0.1:8017/v1"
        );
        assert_eq!(
            strip_url_credentials_and_query("http://user:pw@localhost:18018/?token=abc"),
            "http://localhost:18018/"
        );
    }

    #[test]
    fn minimal_subprocess_env_strips_provider_keys_and_secrets() {
        let mut base = BTreeMap::new();
        for (k, v) in [
            ("PATH", "/usr/bin:/bin"),
            ("HOME", "/tmp/home"),
            ("LC_ALL", "C"),
            ("XDG_RUNTIME_DIR", "/tmp/xdg"),
            ("OPENAI_API_KEY", "sk-openai-test"),
            ("ANTHROPIC_API_KEY", "sk-ant-test"),
            ("GEMINI_API_KEY", "gem-test"),
            ("OPENROUTER_API_KEY", "or-test"),
            ("GITHUB_TOKEN", "ghp-test"),
            ("AWS_SECRET_ACCESS_KEY", "aws-test"),
            ("JEO_PROVIDER_CUSTOM", "prov-test"),
            ("JEO_BOT_RUN_ID", "run_1"),
            ("JEO_BOT_DISPATCH_ID", "wrk_1"),
            ("CLAUDE_CONFIG_DIR", "/tmp/claude"),
            ("LD_PRELOAD", "/tmp/evil.so"),
        ] {
            base.insert(k.to_string(), v.to_string());
        }
        let minimal = build_minimal_subprocess_env(&base);
        assert_eq!(
            minimal.get("PATH").map(String::as_str),
            Some("/usr/bin:/bin")
        );
        assert_eq!(minimal.get("HOME").map(String::as_str), Some("/tmp/home"));
        assert_eq!(minimal.get("LC_ALL").map(String::as_str), Some("C"));
        assert_eq!(
            minimal.get("XDG_RUNTIME_DIR").map(String::as_str),
            Some("/tmp/xdg")
        );
        for banned in [
            "OPENAI_API_KEY",
            "ANTHROPIC_API_KEY",
            "GEMINI_API_KEY",
            "OPENROUTER_API_KEY",
            "GITHUB_TOKEN",
            "AWS_SECRET_ACCESS_KEY",
            "JEO_PROVIDER_CUSTOM",
            "JEO_BOT_RUN_ID",
            "JEO_BOT_DISPATCH_ID",
            "CLAUDE_CONFIG_DIR",
            "LD_PRELOAD",
        ] {
            assert!(!minimal.contains_key(banned), "minimal env leaked {banned}");
        }

        // build_bot_child_env must allow JEO_BOT_RUN_ID and JEO_BOT_DISPATCH_ID (M2)
        let bot_env = build_bot_child_env(&base, &BTreeMap::new());
        assert_eq!(
            bot_env.get("JEO_BOT_RUN_ID").map(String::as_str),
            Some("run_1")
        );
        assert_eq!(
            bot_env.get("JEO_BOT_DISPATCH_ID").map(String::as_str),
            Some("wrk_1")
        );
    }

    #[test]
    fn scrub_urls_matches_legacy_reference_exactly() {
        fn legacy_find_next_scheme(s: &str) -> Option<(usize, usize)> {
            const SCHEMES: &[&str] = &[
                "https://",
                "http://",
                "postgres://",
                "postgresql://",
                "mysql://",
                "redis://",
                "rediss://",
                "mongodb://",
                "mongodb+srv://",
                "amqp://",
                "amqps://",
                "sftp://",
                "ftp://",
                "ssh://",
            ];
            let lower = s.to_ascii_lowercase();
            let mut best: Option<(usize, usize)> = None;
            for scheme in SCHEMES {
                if let Some(pos) = lower.find(scheme) {
                    if best.is_none_or(|(bp, _)| pos < bp) {
                        best = Some((pos, scheme.len()));
                    }
                }
            }
            best
        }

        fn legacy_scrub_urls(line: &str) -> (String, usize) {
            let mut out = String::with_capacity(line.len());
            let mut cursor = 0;
            let mut count = 0;
            while let Some((start, scheme_len)) = legacy_find_next_scheme(&line[cursor..]) {
                let abs_start = cursor + start;
                out.push_str(&line[cursor..abs_start]);
                let scheme_end = abs_start + scheme_len;
                let url_end = line[scheme_end..]
                    .find(|c: char| {
                        c.is_ascii_whitespace() || matches!(c, ')' | ']' | '"' | '\'' | '>')
                    })
                    .map_or(line.len(), |off| scheme_end + off);
                let scheme = &line[abs_start..scheme_end];
                let mut body = &line[scheme_end..url_end];
                let mut modified = false;
                let authority_end = body.find(['/', '?', '#']).unwrap_or(body.len());
                if let Some(at_pos) = body[..authority_end].rfind('@') {
                    body = &body[at_pos + 1..];
                    modified = true;
                }
                let mut body_out = if let Some(q_pos) = body.find('?') {
                    modified = true;
                    format!("{}?…", &body[..q_pos])
                } else {
                    body.to_string()
                };
                if let Some(f_pos) = body_out.find('#') {
                    modified = true;
                    body_out.truncate(f_pos);
                    body_out.push_str("#…");
                }
                if modified {
                    count += 1;
                }
                out.push_str(scheme);
                out.push_str(&body_out);
                cursor = url_end;
            }
            out.push_str(&line[cursor..]);
            (out, count)
        }

        for case in [
            "http://a@b?q=1#frag",
            "http://a@b#frag?q=1",
            "foohttp://a@b",
            "my_sftp://u:p@h/x?k=v#f",
            "http://u?p@host",
            "http://u@v@host/p",
            "http://http://a@b",
            "http://a@b)",
            "HTTPS://USER@HOST/p?a=1",
            "line1 http://a@b\nline2 https://c:d@e/f?x=1#y\nline3 curl http://plain",
            "mongodb+srv://u:p@cluster.example.net/db?retryWrites=true#top",
            "postgresql://admin:pw@db:5432/app",
            "curl http://x",
            "no urls here: just text",
            "://bare",
        ] {
            assert_eq!(
                scrub_urls(case),
                legacy_scrub_urls(case),
                "mismatch on case: {case:?}"
            );
        }
    }
}
