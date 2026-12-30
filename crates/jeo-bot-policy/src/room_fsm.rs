//! 1:1 Rust mirror of `rattle/crates/room_fsm`.

use jeo_bot_types::SessionStatus;
use std::collections::BTreeSet;

pub const DEFAULT_ROOM_MAX_HOPS: u32 = 4;
pub const DEFAULT_ROOM_MAX_TURNS: u32 = 12;
pub const MAX_ROOM_HOPS_LIMIT: u32 = 20;
pub const MAX_ROOM_TURNS_LIMIT: u32 = 64;
pub const MAX_SESSION_TITLE_CHARS: u32 = 120;
pub const NO_REPLY_SENTINEL: &str = "NO_REPLY";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandoffDecision {
    Queue { next_hop: u32, next_turns: u32 },
    CappedHop,
    CappedTurns,
    CancelledByStop,
}

pub fn clamp_max_hops(requested: u32) -> u32 {
    requested.clamp(1, MAX_ROOM_HOPS_LIMIT)
}

pub fn clamp_max_turns(requested: u32) -> u32 {
    requested.clamp(1, MAX_ROOM_TURNS_LIMIT)
}

pub fn can_session_transition(from: SessionStatus, to: SessionStatus) -> bool {
    match from {
        SessionStatus::Active => match to {
            SessionStatus::Active => false,
            SessionStatus::Paused => true,
            SessionStatus::Archived => true,
        },
        SessionStatus::Paused => match to {
            SessionStatus::Active => true,
            SessionStatus::Paused => false,
            SessionStatus::Archived => true,
        },
        SessionStatus::Archived => match to {
            SessionStatus::Active => true,
            SessionStatus::Paused => false,
            SessionStatus::Archived => false,
        },
    }
}

pub fn can_dispatch_in_session(status: SessionStatus) -> bool {
    matches!(status, SessionStatus::Active)
}

pub fn is_quiet_reply(text: &str) -> bool {
    text.trim() == NO_REPLY_SENTINEL
}

pub fn compute_stop_cutoff(current_cutoff: u64, latest_seq: u64) -> u64 {
    current_cutoff.max(latest_seq)
}

pub fn is_seq_fenced(source_seq: u64, stopped_through_seq: u64) -> bool {
    source_seq <= stopped_through_seq
}

pub fn decide_handoff(
    current_hop: u32,
    used_turns: u32,
    max_hops: u32,
    max_turns: u32,
    source_seq: u64,
    stopped_through_seq: u64,
) -> HandoffDecision {
    if is_seq_fenced(source_seq, stopped_through_seq) {
        return HandoffDecision::CancelledByStop;
    }
    let next_hop = current_hop.saturating_add(1);
    if next_hop > max_hops {
        return HandoffDecision::CappedHop;
    }
    if used_turns >= max_turns {
        return HandoffDecision::CappedTurns;
    }
    HandoffDecision::Queue {
        next_hop,
        next_turns: used_turns.saturating_add(1),
    }
}

/// Extract `@slug` mentions from prose while ignoring `>` blockquote lines,
/// line-start fenced code blocks (```` ``` ```` and `~~~` with exact length
/// matching), and multi-backtick inline code spans.
pub fn extract_room_mentions(
    text: &str,
    member_slugs: &[String],
    sender: Option<&str>,
) -> Vec<String> {
    let members: BTreeSet<String> = member_slugs
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let sender_norm = sender.map(|s| s.trim().to_ascii_lowercase());

    // Drop blockquotes first so `> ``` ` cannot desync code fence tracking.
    let no_quotes = drop_blockquotes(text);
    let no_fences = strip_fenced_blocks(&no_quotes);
    let stripped = strip_inline_code_spans(&no_fences);
    let bytes = stripped.as_bytes();
    let mut seen = BTreeSet::new();
    let mut out = Vec::new();
    let mut i = 0;

    while i < bytes.len() {
        if bytes[i] == b'@' {
            let valid_prefix = if i == 0 {
                true
            } else {
                let prev = bytes[i - 1] as char;
                prev.is_ascii_whitespace() || matches!(prev, '(' | '[' | '{' | '"' | '\'')
            };
            if valid_prefix && i + 1 < bytes.len() {
                let start = i + 1;
                let mut end = start;
                while end < bytes.len() {
                    let b = bytes[end];
                    if b.is_ascii_alphanumeric() || b == b'-' {
                        end += 1;
                    } else {
                        break;
                    }
                }
                if end > start {
                    let raw_candidate = &stripped[start..end];
                    let trimmed = raw_candidate.trim_end_matches('-');
                    let boundary_ok = if end >= bytes.len() {
                        true
                    } else {
                        let next = bytes[end];
                        !(next.is_ascii_alphanumeric() || next == b'_' || next == b'-')
                    };
                    if boundary_ok && !trimmed.is_empty() && !trimmed.starts_with('-') {
                        let slug = trimmed.to_ascii_lowercase();
                        let is_sender = sender_norm.as_deref() == Some(slug.as_str());
                        if !is_sender && members.contains(&slug) && seen.insert(slug.clone()) {
                            out.push(slug);
                        }
                    }
                }
                i = end;
                continue;
            }
        }
        i += 1;
    }

    out
}

fn drop_blockquotes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split('\n') {
        let trimmed = line.trim_start();
        if !trimmed.starts_with('>') {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

fn leading_fence_run(line: &str) -> Option<(char, usize)> {
    let bytes = line.as_bytes();
    let mut idx = 0;
    while idx < bytes.len() && idx < 3 && bytes[idx] == b' ' {
        idx += 1;
    }
    if idx >= bytes.len() {
        return None;
    }
    let ch = bytes[idx] as char;
    if ch != '`' && ch != '~' {
        return None;
    }
    let mut count = 0;
    while idx + count < bytes.len() && bytes[idx + count] as char == ch {
        count += 1;
    }
    if count >= 3 {
        Some((ch, count))
    } else {
        None
    }
}

fn strip_fenced_blocks(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut fence: Option<(char, usize)> = None;

    for line in text.split('\n') {
        match fence {
            None => {
                if let Some((ch, len)) = leading_fence_run(line) {
                    // Check if a closing run of the same marker exists on the same line (e.g. ```@beta```)
                    let trimmed = line.trim_start();
                    let rest = &trimmed[len..];
                    let marker: String = std::iter::repeat_n(ch, len).collect();
                    if rest.contains(&marker) {
                        out.push(' ');
                    } else {
                        fence = Some((ch, len));
                    }
                    out.push('\n');
                } else {
                    out.push_str(line);
                    out.push('\n');
                }
            }
            Some((open_ch, open_len)) => {
                if let Some((ch, len)) = leading_fence_run(line) {
                    if ch == open_ch && len >= open_len {
                        fence = None;
                    }
                }
                out.push('\n');
            }
        }
    }
    out
}

fn strip_inline_code_spans(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;

    while i < chars.len() {
        if chars[i] == '`' {
            let mut run = 0;
            while i + run < chars.len() && chars[i + run] == '`' {
                run += 1;
            }
            // Find matching closing run of exact length `run`
            let mut j = i + run;
            let mut matched_end = None;
            while j < chars.len() {
                if chars[j] == '`' {
                    let mut close_run = 0;
                    while j + close_run < chars.len() && chars[j + close_run] == '`' {
                        close_run += 1;
                    }
                    if close_run == run {
                        matched_end = Some(j + close_run);
                        break;
                    }
                    j += close_run;
                } else {
                    j += 1;
                }
            }
            if let Some(end) = matched_end {
                out.push(' ');
                i = end;
            } else {
                for _ in 0..run {
                    out.push('`');
                }
                i += run;
            }
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

/// Escape both opening and closing XML-like fence tags so untrusted text cannot
/// break prompt framing.
pub fn escape_prompt_fence(text: &str) -> String {
    let mut out = text.to_string();
    for tag in [
        "bot-persona",
        "bot-memory",
        "group-room",
        "room-message",
        "bot-skills",
        "skill",
        "bot-kg",
        "bot-ontology",
        "bot-skill",
        "bot-eval",
        "jev-decision",
        "tool-output",
        "episodic-turn",
        "team-request",
        "team-context",
        "team-result",
    ] {
        out = escape_tag_ci(&out, tag);
    }
    out
}

/// Escape characters that could break XML attribute quoting.
pub fn escape_xml_attr(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if (c as u32) < 0x20 || c == '\x7f' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

fn is_fence_ws_or_invisible(c: char) -> bool {
    c.is_whitespace()
        || crate::env_filter::is_invisible_or_bidi_char(c)
        || matches!(
            c as u32,
            0x00A0
                | 0x1680
                | 0x180E
                | 0x2000..=0x200A
                | 0x2028..=0x2029
                | 0x202F
                | 0x205F
                | 0x2060..=0x2064
                | 0x3000
        )
}

fn escape_tag_ci(input: &str, tag: &str) -> String {
    let tag_bytes = tag.to_ascii_lowercase();
    let tag_ascii = tag_bytes.as_bytes();
    let mut result = String::with_capacity(input.len());
    let mut cursor = 0usize;

    while let Some(rel) = input[cursor..].find('<') {
        let start = cursor + rel;
        result.push_str(&input[cursor..start]);

        let mut scan = start + 1;
        // Skip optional Unicode whitespace and invisible/BiDi characters after `<`.
        while let Some(ch) = input[scan..].chars().next() {
            if is_fence_ws_or_invisible(ch) {
                scan += ch.len_utf8();
            } else {
                break;
            }
        }
        // Optional `/` for closing tags (`< /bot-memory>`, `<\u{200B}/bot-kg>`).
        if input[scan..].starts_with('/') {
            scan += 1;
            while let Some(ch) = input[scan..].chars().next() {
                if is_fence_ws_or_invisible(ch) {
                    scan += ch.len_utf8();
                } else {
                    break;
                }
            }
        }
        // Match ASCII tag bytes case-insensitively, skipping embedded invisible/BiDi chars.
        let mut matched = true;
        for &want in tag_ascii {
            while let Some(ch) = input[scan..].chars().next() {
                if is_fence_ws_or_invisible(ch) && !ch.is_whitespace() {
                    scan += ch.len_utf8();
                } else {
                    break;
                }
            }
            match input[scan..].chars().next() {
                Some(ch) if ch.is_ascii() && ch.to_ascii_lowercase() as u8 == want => {
                    scan += ch.len_utf8();
                }
                _ => {
                    matched = false;
                    break;
                }
            }
        }
        if matched {
            while let Some(ch) = input[scan..].chars().next() {
                if is_fence_ws_or_invisible(ch) && !ch.is_whitespace() {
                    scan += ch.len_utf8();
                } else {
                    break;
                }
            }
            let boundary = input[scan..]
                .chars()
                .next()
                .is_none_or(|c| !c.is_ascii_alphanumeric() && c != '-' && c != '_');
            if boundary {
                result.push_str("&lt;");
                cursor = start + 1;
                continue;
            }
        }
        result.push('<');
        cursor = start + 1;
    }
    result.push_str(&input[cursor..]);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mentions_ignore_code_backticks_blockquotes_and_multi_backticks() {
        let members = vec![
            "alpha".to_string(),
            "beta-ops".to_string(),
            "gamma".to_string(),
        ];
        let text = "\
> ```\n\
Hello @alpha, please check!\n\
````\n\
```@beta-ops```\n\
````\n\
~~~\n\
@gamma inside tilde block\n\
~~~\n\
Inline ``@beta-ops`` and `@gamma` should be ignored.\n\
> @gamma inside blockquote\n\
Also ask (@beta-ops) and @alpha again and @nonexistent.\n";
        assert_eq!(
            extract_room_mentions(text, &members, Some("gamma")),
            vec!["alpha".to_string(), "beta-ops".to_string()]
        );
    }

    #[test]
    fn mentions_exclude_sender_and_respect_email_boundary() {
        let members = vec!["sec".to_string(), "ops".to_string()];
        assert_eq!(
            extract_room_mentions("mail user@sec.com, @sec and @ops", &members, Some("sec")),
            vec!["ops".to_string()]
        );
    }

    #[test]
    fn handoff_decision_enforces_fence_hops_and_turns() {
        assert_eq!(
            decide_handoff(0, 0, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, 5, 5),
            HandoffDecision::CancelledByStop
        );
        assert_eq!(
            decide_handoff(0, 0, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, 6, 5),
            HandoffDecision::Queue {
                next_hop: 1,
                next_turns: 1
            }
        );
        assert_eq!(
            decide_handoff(4, 4, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, 6, 0),
            HandoffDecision::CappedHop
        );
        assert_eq!(
            decide_handoff(1, 12, DEFAULT_ROOM_MAX_HOPS, DEFAULT_ROOM_MAX_TURNS, 6, 0),
            HandoffDecision::CappedTurns
        );
    }

    #[test]
    fn stop_cutoff_monotonic_and_fence_escape() {
        assert_eq!(compute_stop_cutoff(10, 7), 10);
        assert_eq!(compute_stop_cutoff(10, 14), 14);
        assert!(is_seq_fenced(14, 14));
        assert!(!is_seq_fenced(15, 14));
        assert!(is_quiet_reply("  NO_REPLY \n"));
        assert!(!is_quiet_reply("NO_REPLY please"));
        assert_eq!(
            escape_prompt_fence(
                "hi <group-room> and </GROUP-ROOM> <room-message seq=\"1\"> </ROOM-MESSAGE> <skill name=\"x\"> </SKILL> bye"
            ),
            "hi &lt;group-room> and &lt;/GROUP-ROOM> &lt;room-message seq=\"1\"> &lt;/ROOM-MESSAGE> &lt;skill name=\"x\"> &lt;/SKILL> bye"
        );
        assert_eq!(
            escape_xml_attr("a\"b<c>&'d"),
            "a&quot;b&lt;c&gt;&amp;&#39;d"
        );
    }

    #[test]
    fn escape_prompt_fence_escapes_all_extended_tags_ci() {
        for tag in [
            "bot-kg",
            "bot-ontology",
            "bot-skill",
            "bot-eval",
            "jev-decision",
            "tool-output",
            "episodic-turn",
            "bot-skills",
            "team-request",
            "team-context",
            "team-result",
        ] {
            let upper = tag.to_ascii_uppercase();
            let input = format!("<{tag}>payload</{upper}> <{upper} attr=\"1\"></{tag}>");
            let escaped = escape_prompt_fence(&input);
            assert!(
                !escaped.contains(&format!("<{tag}")),
                "opening tag leaked for {tag}: {escaped}"
            );
            assert!(
                !escaped.contains(&format!("</{upper}")),
                "closing tag leaked for {tag}: {escaped}"
            );
            assert!(escaped.contains(&format!("&lt;{tag}>")));
            assert!(escaped.contains(&format!("&lt;/{upper}>")));
        }
    }

    #[test]
    fn l4_escape_prompt_fence_handles_whitespace_and_invisible_chars() {
        for raw in [
            "< /bot-memory>",
            "<\u{200B} bot-kg>",
            "</\u{2060} tool-output>",
            "<bot-\u{200B}kg>",
            "<\u{061C}/bot-ontology>",
            "<bot\u{00AD}-skill>",
            "<\t / \u{2060}episodic-turn>",
        ] {
            let escaped = escape_prompt_fence(raw);
            assert!(
                escaped.starts_with("&lt;"),
                "expected leading '<' escaped for {raw:?}, got {escaped:?}"
            );
        }
        assert_eq!(escape_prompt_fence("a < b and c < 5"), "a < b and c < 5");
    }

    #[test]
    fn l5_escape_prompt_fence_unicode_whitespace_and_separators() {
        for sep in ['\u{00A0}', '\u{3000}', '\u{2064}', '\u{180E}'] {
            for raw in [
                format!("<{sep}/bot-memory>"),
                format!("</{sep}bot-memory>"),
                format!("<{sep}bot-memory>"),
                format!("<{sep}/{sep}bot-kg>"),
                format!("</{sep}tool-output>"),
            ] {
                let escaped = escape_prompt_fence(&raw);
                assert!(
                    escaped.starts_with("&lt;"),
                    "expected escape for U+{:04X} in {raw:?}, got {escaped:?}",
                    sep as u32
                );
            }
        }
    }

    #[test]
    fn session_lifecycle_transition_matrix_and_dispatch_guard() {
        let mut allowed_count = 0;
        for from in SessionStatus::ALL {
            for to in SessionStatus::ALL {
                let expected = matches!(
                    (from, to),
                    (SessionStatus::Active, SessionStatus::Paused)
                        | (SessionStatus::Active, SessionStatus::Archived)
                        | (SessionStatus::Paused, SessionStatus::Active)
                        | (SessionStatus::Paused, SessionStatus::Archived)
                        | (SessionStatus::Archived, SessionStatus::Active)
                );
                assert_eq!(
                    can_session_transition(from, to),
                    expected,
                    "unexpected transition result for {from:?} -> {to:?}"
                );
                if expected {
                    allowed_count += 1;
                }
            }
        }
        assert_eq!(allowed_count, 5);
        assert!(can_dispatch_in_session(SessionStatus::Active));
        assert!(!can_dispatch_in_session(SessionStatus::Paused));
        assert!(!can_dispatch_in_session(SessionStatus::Archived));
    }
}
