//! Slack structured card validator with strict Unicode code-point limits (up to 20 issues)
//! and SSRF host filtering (`is_non_public_host`).

use jeo_bot_types::{SlackCard, SlackCardBlock, SlackCardLink, SlackCardValidationIssue};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

pub const SLACK_CARD_MAX_ISSUES: usize = 20;
pub const SLACK_CARD_MAX_BLOCKS: usize = 50;
pub const SLACK_CARD_MAX_TITLE_CHARS: usize = 150;
pub const SLACK_CARD_MAX_SUBTITLE_CHARS: usize = 3_000;
pub const SLACK_CARD_MAX_FALLBACK_CHARS: usize = 39_000;
pub const SLACK_CARD_MAX_TEXT_CHARS: usize = 3_000;
pub const SLACK_CARD_MAX_FIELDS: usize = 10;
pub const SLACK_CARD_MAX_FIELD_FORMATTED_CHARS: usize = 2_000;
pub const SLACK_CARD_MAX_TABLES: usize = 1;
pub const SLACK_CARD_MAX_TABLE_CAPTION_CHARS: usize = 150;
pub const SLACK_CARD_MAX_TABLE_COLS: usize = 20;
pub const SLACK_CARD_MAX_TABLE_ROWS: usize = 100;
pub const SLACK_CARD_MAX_TABLE_CHARS: usize = 10_000;
pub const SLACK_CARD_MAX_CHARTS: usize = 2;
pub const SLACK_CARD_MAX_PIE_SEGMENTS: usize = 12;
pub const SLACK_CARD_MAX_CHART_CATS: usize = 20;
pub const SLACK_CARD_MAX_CHART_SERIES: usize = 12;
pub const SLACK_CARD_MAX_CHART_LABEL_CHARS: usize = 20;
pub const SLACK_CARD_MAX_CHART_TITLE_CHARS: usize = 50;
pub const SLACK_CARD_MAX_LINKS: usize = 25;

fn push_issue(issues: &mut Vec<SlackCardValidationIssue>, path: &str, message: impl Into<String>) {
    if issues.len() < SLACK_CARD_MAX_ISSUES {
        issues.push(SlackCardValidationIssue {
            path: path.to_string(),
            message: message.into(),
        });
    }
}

fn char_len(s: &str) -> usize {
    s.chars().count()
}

fn is_non_public_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_private() // RFC1918: 10/8, 172.16/12, 192.168/16
        || ip.is_loopback() // 127/8
        || ip.is_link_local() // 169.254/16
        || ip.is_broadcast()
        || ip.is_unspecified() // 0/8
        || o[0] == 0 // 0.0.0.0/8 ("this network")
        || o[0] >= 240 // 240.0.0.0/4 (reserved / future use / broadcast)
        || ip.is_multicast()
        || ip.is_documentation()
        || (o[0] == 100 && (64..=127).contains(&o[1])) // CGNAT 100.64.0.0/10
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] == 18 || o[1] == 19))
}

fn is_non_public_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(v4) = ip.to_ipv4_mapped() {
        return is_non_public_ipv4(v4);
    }
    let segs = ip.segments();
    // IPv4-compatible deprecated prefix ::/96 (e.g. ::127.0.0.1)
    if segs[0..6] == [0, 0, 0, 0, 0, 0] {
        return true;
    }
    // NAT64 well-known prefix 64:ff9b::/96 -> inspect embedded IPv4
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2..6] == [0, 0, 0, 0] {
        let v4 = Ipv4Addr::new(
            (segs[6] >> 8) as u8,
            (segs[6] & 0xff) as u8,
            (segs[7] >> 8) as u8,
            (segs[7] & 0xff) as u8,
        );
        return is_non_public_ipv4(v4);
    }
    // NAT64 local-use prefix 64:ff9b:1::/48
    if segs[0] == 0x0064 && segs[1] == 0xff9b && segs[2] == 0x0001 {
        return true;
    }
    // 6to4 2002::/16 -> inspect embedded IPv4
    if segs[0] == 0x2002 {
        let v4 = Ipv4Addr::new(
            (segs[1] >> 8) as u8,
            (segs[1] & 0xff) as u8,
            (segs[2] >> 8) as u8,
            (segs[2] & 0xff) as u8,
        );
        return is_non_public_ipv4(v4);
    }
    // Teredo 2001:0000::/32 or Discard 100::/64
    if (segs[0] == 0x2001 && segs[1] == 0x0000)
        || (segs[0] == 0x0100 && segs[1] == 0 && segs[2] == 0 && segs[3] == 0)
    {
        return true;
    }
    ip.is_loopback() // ::1
        || ip.is_unspecified() // ::
        || ip.is_multicast() // ff00::/8
        || (segs[0] & 0xfe00) == 0xfc00 // ULA fc00::/7
        || (segs[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        || (segs[0] == 0x2001 && segs[1] == 0x0db8) // documentation
}

fn parse_inet_aton_part(part: &str) -> Option<u32> {
    if part.is_empty() {
        return None;
    }
    if let Some(hex) = part.strip_prefix("0x").or_else(|| part.strip_prefix("0X")) {
        if hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        return u32::from_str_radix(hex, 16).ok();
    }
    if part.len() > 1 && part.starts_with('0') {
        if !part.bytes().all(|b| matches!(b, b'0'..=b'7')) {
            return None;
        }
        return u32::from_str_radix(part, 8).ok();
    }
    if !part.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    part.parse::<u32>().ok()
}

/// Parses POSIX `inet_aton` canonical IPv4 forms (`2130706433`, `0x7f.1`, `127.1`, `0177.0.0.1`, etc.).
fn parse_canonical_ipv4(host: &str) -> Option<Ipv4Addr> {
    let parts: Vec<&str> = host.split('.').collect();
    if parts.is_empty() || parts.len() > 4 {
        return None;
    }
    let vals: Option<Vec<u32>> = parts.iter().map(|p| parse_inet_aton_part(p)).collect();
    let v = vals?;
    let addr = match v.as_slice() {
        [a] => *a,
        [a, b] if *a <= 0xff && *b <= 0x00ff_ffff => (a << 24) | b,
        [a, b, c] if *a <= 0xff && *b <= 0xff && *c <= 0xffff => (a << 24) | (b << 16) | c,
        [a, b, c, d] if *a <= 0xff && *b <= 0xff && *c <= 0xff && *d <= 0xff => {
            (a << 24) | (b << 16) | (c << 8) | d
        }
        _ => return None,
    };
    Some(Ipv4Addr::from(addr))
}

/// Returns true if `host` is a non-public IP or reserved internal hostname blocked by SSRF policy.
pub fn is_non_public_host(raw_host: &str) -> bool {
    let trimmed = raw_host.trim();
    if trimmed.is_empty()
        || trimmed.contains('%')
        || trimmed.bytes().any(|b| b <= 0x20 || b >= 0x7f)
    {
        return true;
    }
    let host = trimmed
        .trim_start_matches('[')
        .trim_end_matches(']')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if host.is_empty() || host == "localhost" || host.ends_with(".localhost") {
        return true;
    }
    if let Ok(ip) = host.parse::<IpAddr>() {
        return match ip {
            IpAddr::V4(v4) => is_non_public_ipv4(v4),
            IpAddr::V6(v6) => is_non_public_ipv6(v6),
        };
    }
    if let Some(v4) = parse_canonical_ipv4(&host) {
        return is_non_public_ipv4(v4);
    }
    // Reject trailing numeric-only final label that could hide alternative IPv4 encodings.
    if let Some(last) = host.rsplit('.').next() {
        if parse_inet_aton_part(last).is_some() {
            return true;
        }
    }
    if host.ends_with(".local")
        || host.ends_with(".internal")
        || host.ends_with(".corp")
        || host.ends_with(".lan")
        || host == "metadata.google.internal"
        || host == "example.com"
        || host == "example.org"
        || host == "example.net"
        || host.ends_with(".example.com")
        || host.ends_with(".example.org")
        || host.ends_with(".example.net")
        || host.ends_with(".example")
    {
        return true;
    }
    false
}

fn extract_url_host(url: &str) -> Option<String> {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))?;
    let authority = rest.split(['/', '?', '#']).next()?;
    if authority.is_empty() || authority.contains('@') {
        return None;
    }
    if let Some(after_open) = authority.strip_prefix('[') {
        let close = after_open.find(']')?;
        return Some(after_open[..close].to_string());
    }
    Some(authority.split(':').next().unwrap_or("").to_string())
}

pub fn validate_slack_card(raw: &Value) -> Result<SlackCard, Vec<SlackCardValidationIssue>> {
    let mut issues = Vec::new();
    let Some(obj) = raw.as_object() else {
        push_issue(&mut issues, "", "card must be a JSON object");
        return Err(issues);
    };

    let title = obj
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    if title.trim().is_empty() {
        push_issue(&mut issues, "title", "title is required");
    } else if char_len(&title) > SLACK_CARD_MAX_TITLE_CHARS {
        push_issue(
            &mut issues,
            "title",
            format!("title exceeds {SLACK_CARD_MAX_TITLE_CHARS} Unicode code points"),
        );
    }

    let subtitle = obj
        .get("subtitle")
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(ref s) = subtitle {
        if char_len(s) > SLACK_CARD_MAX_SUBTITLE_CHARS {
            push_issue(
                &mut issues,
                "subtitle",
                format!("subtitle exceeds {SLACK_CARD_MAX_SUBTITLE_CHARS} Unicode code points"),
            );
        }
    }

    let fallback_text = obj
        .get("fallback_text")
        .or_else(|| obj.get("fallbackText"))
        .and_then(Value::as_str)
        .map(str::to_string);
    if let Some(ref fb) = fallback_text {
        if char_len(fb) > SLACK_CARD_MAX_FALLBACK_CHARS {
            push_issue(
                &mut issues,
                "fallback_text",
                format!(
                    "fallback_text exceeds {SLACK_CARD_MAX_FALLBACK_CHARS} Unicode code points"
                ),
            );
        }
    }

    let mut blocks_out = Vec::new();
    let blocks_raw = obj
        .get("blocks")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let total_block_slots = 1 + usize::from(subtitle.is_some()) + blocks_raw.len();
    if total_block_slots > SLACK_CARD_MAX_BLOCKS {
        push_issue(
            &mut issues,
            "blocks",
            format!("total blocks (title+subtitle+blocks={total_block_slots}) exceed max {SLACK_CARD_MAX_BLOCKS}"),
        );
    }

    let mut table_count = 0usize;
    let mut chart_count = 0usize;

    for (idx, b) in blocks_raw.iter().enumerate() {
        if issues.len() >= SLACK_CARD_MAX_ISSUES {
            break;
        }
        let bpath = format!("blocks[{idx}]");
        let Some(bobj) = b.as_object() else {
            push_issue(&mut issues, &bpath, "block must be an object");
            continue;
        };
        let btype = bobj.get("type").and_then(Value::as_str).unwrap_or("");
        match btype {
            "text" => {
                let text = bobj
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let muted = bobj.get("muted").and_then(Value::as_bool).unwrap_or(false);
                if text.is_empty() || char_len(&text) > SLACK_CARD_MAX_TEXT_CHARS {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.text"),
                        format!("text must be 1..={SLACK_CARD_MAX_TEXT_CHARS} chars"),
                    );
                } else {
                    blocks_out.push(SlackCardBlock::Text { text, muted });
                }
            }
            "fields" => {
                let fields: Vec<String> = bobj
                    .get("fields")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_string)
                            .collect()
                    })
                    .unwrap_or_default();
                if fields.is_empty() || fields.len() > SLACK_CARD_MAX_FIELDS {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.fields"),
                        format!("fields count must be 1..={SLACK_CARD_MAX_FIELDS}"),
                    );
                }
                for (fi, fv) in fields.iter().enumerate() {
                    if char_len(fv) > SLACK_CARD_MAX_FIELD_FORMATTED_CHARS {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.fields[{fi}]"),
                            format!("field exceeds {SLACK_CARD_MAX_FIELD_FORMATTED_CHARS} chars"),
                        );
                    }
                }
                blocks_out.push(SlackCardBlock::Fields { fields });
            }
            "table" => {
                table_count += 1;
                if table_count > SLACK_CARD_MAX_TABLES {
                    push_issue(
                        &mut issues,
                        &bpath,
                        format!("at most {SLACK_CARD_MAX_TABLES} table allowed per card"),
                    );
                }
                let caption = bobj
                    .get("caption")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(ref c) = caption {
                    if char_len(c) > SLACK_CARD_MAX_TABLE_CAPTION_CHARS {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.caption"),
                            format!("caption exceeds {SLACK_CARD_MAX_TABLE_CAPTION_CHARS} chars"),
                        );
                    }
                }
                let mut columns = Vec::new();
                match bobj.get("columns").and_then(Value::as_array) {
                    Some(col_arr) => {
                        for (ci, cv) in col_arr.iter().enumerate() {
                            match cv.as_str() {
                                Some(s) => columns.push(s.to_string()),
                                None => push_issue(
                                    &mut issues,
                                    &format!("{bpath}.columns[{ci}]"),
                                    "table column header must be a string",
                                ),
                            }
                        }
                    }
                    None => push_issue(
                        &mut issues,
                        &format!("{bpath}.columns"),
                        "table columns must be an array of strings",
                    ),
                }
                let mut rows = Vec::new();
                match bobj.get("rows").and_then(Value::as_array) {
                    Some(row_arr) => {
                        for (ri, rv) in row_arr.iter().enumerate() {
                            let Some(cells) = rv.as_array() else {
                                push_issue(
                                    &mut issues,
                                    &format!("{bpath}.rows[{ri}]"),
                                    "table row must be an array of strings",
                                );
                                continue;
                            };
                            if !columns.is_empty() && cells.len() != columns.len() {
                                push_issue(
                                    &mut issues,
                                    &format!("{bpath}.rows[{ri}]"),
                                    format!(
                                        "table row width {} does not match column count {}",
                                        cells.len(),
                                        columns.len()
                                    ),
                                );
                            }
                            let mut row_out = Vec::with_capacity(cells.len());
                            for (ci, cv) in cells.iter().enumerate() {
                                match cv.as_str() {
                                    Some(s) => row_out.push(s.to_string()),
                                    None => push_issue(
                                        &mut issues,
                                        &format!("{bpath}.rows[{ri}][{ci}]"),
                                        "table cell must be a string (non-string values rejected)",
                                    ),
                                }
                            }
                            rows.push(row_out);
                        }
                    }
                    None => push_issue(
                        &mut issues,
                        &format!("{bpath}.rows"),
                        "table rows must be an array of string arrays",
                    ),
                }
                if columns.is_empty() || columns.len() > SLACK_CARD_MAX_TABLE_COLS {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.columns"),
                        format!("table columns must be 1..={SLACK_CARD_MAX_TABLE_COLS}"),
                    );
                }
                if rows.is_empty() || rows.len() > SLACK_CARD_MAX_TABLE_ROWS {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.rows"),
                        format!("table rows must be 1..={SLACK_CARD_MAX_TABLE_ROWS}"),
                    );
                }
                let mut total_chars = caption.as_deref().map(char_len).unwrap_or(0);
                total_chars += columns.iter().map(|c| char_len(c)).sum::<usize>();
                for r in &rows {
                    total_chars += r.iter().map(|c| char_len(c)).sum::<usize>();
                }
                if total_chars > SLACK_CARD_MAX_TABLE_CHARS {
                    push_issue(
                        &mut issues,
                        &bpath,
                        format!(
                            "table total chars {total_chars} exceed {SLACK_CARD_MAX_TABLE_CHARS}"
                        ),
                    );
                }
                blocks_out.push(SlackCardBlock::Table {
                    caption,
                    columns,
                    rows,
                });
            }
            "chart" => {
                chart_count += 1;
                if chart_count > SLACK_CARD_MAX_CHARTS {
                    push_issue(
                        &mut issues,
                        &bpath,
                        format!("at most {SLACK_CARD_MAX_CHARTS} charts allowed per card"),
                    );
                }
                let kind = bobj
                    .get("kind")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_ascii_lowercase();
                let ctitle = bobj
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::to_string);
                if let Some(ref t) = ctitle {
                    if char_len(t) > SLACK_CARD_MAX_CHART_TITLE_CHARS {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.title"),
                            format!("chart title exceeds {SLACK_CARD_MAX_CHART_TITLE_CHARS} chars"),
                        );
                    }
                }
                if kind == "pie" {
                    let mut segs = BTreeMap::new();
                    if let Some(sm) = bobj.get("segments").and_then(Value::as_object) {
                        for (k, v) in sm {
                            if char_len(k) > SLACK_CARD_MAX_CHART_LABEL_CHARS {
                                push_issue(
                                    &mut issues,
                                    &format!("{bpath}.segments.{k}"),
                                    format!("segment label exceeds {SLACK_CARD_MAX_CHART_LABEL_CHARS} chars"),
                                );
                            }
                            if let Some(f) = v.as_f64() {
                                if f.is_finite() {
                                    segs.insert(k.clone(), f);
                                }
                            }
                        }
                    }
                    if segs.is_empty() || segs.len() > SLACK_CARD_MAX_PIE_SEGMENTS {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.segments"),
                            format!("pie chart segments must be 1..={SLACK_CARD_MAX_PIE_SEGMENTS}"),
                        );
                    }
                    blocks_out.push(SlackCardBlock::Chart {
                        kind,
                        title: ctitle,
                        categories: None,
                        series: None,
                        segments: Some(segs),
                    });
                } else if matches!(kind.as_str(), "bar" | "line" | "area") {
                    let cats: Vec<String> = bobj
                        .get("categories")
                        .and_then(Value::as_array)
                        .map(|a| {
                            a.iter()
                                .filter_map(Value::as_str)
                                .map(str::to_string)
                                .collect()
                        })
                        .unwrap_or_default();
                    let uniq_cats: BTreeSet<&str> = cats.iter().map(String::as_str).collect();
                    if cats.is_empty() || cats.len() > SLACK_CARD_MAX_CHART_CATS {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.categories"),
                            format!("chart categories must be 1..={SLACK_CARD_MAX_CHART_CATS}"),
                        );
                    } else if uniq_cats.len() != cats.len() {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.categories"),
                            "chart categories must be unique",
                        );
                    }
                    for c in &cats {
                        if char_len(c) > SLACK_CARD_MAX_CHART_LABEL_CHARS {
                            push_issue(
                                &mut issues,
                                &format!("{bpath}.categories"),
                                format!("category label exceeds {SLACK_CARD_MAX_CHART_LABEL_CHARS} chars"),
                            );
                        }
                    }
                    let mut series_map = BTreeMap::new();
                    if let Some(sm) = bobj.get("series").and_then(Value::as_object) {
                        for (k, v) in sm {
                            if char_len(k) > SLACK_CARD_MAX_CHART_LABEL_CHARS {
                                push_issue(
                                    &mut issues,
                                    &format!("{bpath}.series.{k}"),
                                    format!("series label exceeds {SLACK_CARD_MAX_CHART_LABEL_CHARS} chars"),
                                );
                            }
                            let vals: Vec<f64> = v
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .filter_map(Value::as_f64)
                                        .filter(|f| f.is_finite())
                                        .collect()
                                })
                                .unwrap_or_default();
                            series_map.insert(k.clone(), vals);
                        }
                    }
                    if series_map.is_empty() || series_map.len() > SLACK_CARD_MAX_CHART_SERIES {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.series"),
                            format!("chart series must be 1..={SLACK_CARD_MAX_CHART_SERIES}"),
                        );
                    }
                    blocks_out.push(SlackCardBlock::Chart {
                        kind,
                        title: ctitle,
                        categories: Some(cats),
                        series: Some(series_map),
                        segments: None,
                    });
                } else {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.kind"),
                        "chart kind must be pie, bar, line, or area",
                    );
                }
            }
            "image" => {
                let url = bobj
                    .get("url")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let alt = bobj.get("alt").and_then(Value::as_str).map(str::to_string);
                if !url.starts_with("https://") {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.url"),
                        "image URL must use public https://",
                    );
                } else if let Some(host) = extract_url_host(&url) {
                    if is_non_public_host(&host) {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.url"),
                            format!("SSRF blocked non-public image host '{host}'"),
                        );
                    }
                } else {
                    push_issue(&mut issues, &format!("{bpath}.url"), "malformed image URL");
                }
                blocks_out.push(SlackCardBlock::Image { url, alt });
            }
            "divider" => blocks_out.push(SlackCardBlock::Divider),
            "links" => {
                let mut links_out = Vec::new();
                let raw_links = bobj
                    .get("links")
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                if raw_links.is_empty() || raw_links.len() > SLACK_CARD_MAX_LINKS {
                    push_issue(
                        &mut issues,
                        &format!("{bpath}.links"),
                        format!("links count must be 1..={SLACK_CARD_MAX_LINKS}"),
                    );
                }
                for (li, lv) in raw_links.iter().enumerate() {
                    let lbl = lv.get("label").and_then(Value::as_str).unwrap_or("");
                    let url = lv.get("url").and_then(Value::as_str).unwrap_or("");
                    if lbl.trim().is_empty() {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.links[{li}].label"),
                            "link label required",
                        );
                    }
                    if !(url.starts_with("https://") || url.starts_with("http://")) {
                        push_issue(
                            &mut issues,
                            &format!("{bpath}.links[{li}].url"),
                            "link URL must be http:// or https://",
                        );
                    }
                    links_out.push(SlackCardLink {
                        label: lbl.to_string(),
                        url: url.to_string(),
                    });
                }
                blocks_out.push(SlackCardBlock::Links { links: links_out });
            }
            other => {
                push_issue(
                    &mut issues,
                    &format!("{bpath}.type"),
                    format!(
                        "unsupported block type '{other}' (no interactive buttons/inputs/canvases)"
                    ),
                );
            }
        }
    }

    if !issues.is_empty() {
        return Err(issues);
    }

    Ok(SlackCard {
        title,
        subtitle,
        fallback_text,
        blocks: blocks_out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn non_public_host_blocks_all_ssrf_ranges() {
        for bad in [
            "127.0.0.1",
            "10.0.0.5",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "100.64.0.1",
            "::1",
            "fc00::1",
            "fe80::1",
            "::ffff:127.0.0.1",
            "service.local",
            "metadata.google.internal",
            "box.corp",
            "printer.lan",
            "example.com",
            "api.example.org",
            "localhost",
            // All 9 canonical IPv4/IPv6 bypass forms from Wave 4 R1 review (M24)
            "2130706433",
            "0x7f.1",
            "127.1",
            "0177.0.0.1",
            "[64:ff9b::7f00:1]",
            "[::127.0.0.1]",
            "0.1.2.3",
            "240.0.0.1",
            "127.0.0.1%2e",
            "127.0.0.1.",
        ] {
            assert!(is_non_public_host(bad), "expected SSRF block for {bad}");
        }
        assert!(!is_non_public_host("cdn.slack-edge.com"));

        // L3: Reject non-string cells and inconsistent row widths
        let bad_tbl = json!({
            "title": "Table check",
            "blocks": [
                {"type": "table", "columns": ["A", "B"], "rows": [[1, "x"]]},
            ]
        });
        assert!(validate_slack_card(&bad_tbl).is_err());
        let uneven_tbl = json!({
            "title": "Table width",
            "blocks": [
                {"type": "table", "columns": ["A", "B"], "rows": [["only-one"]]},
            ]
        });
        assert!(validate_slack_card(&uneven_tbl).is_err());
    }

    #[test]
    fn slack_card_validator_enforces_limits_and_unicode_counts() {
        let valid = json!({
            "title": "상태 요약 🚀",
            "blocks": [
                {"type": "text", "text": "All systems green"},
                {"type": "fields", "fields": ["env: prod", "uptime: 99.9%"]},
                {"type": "table", "columns": ["Service", "Latency"], "rows": [["api", "12ms"]]},
                {"type": "chart", "kind": "pie", "segments": {"ok": 95, "err": 5}},
                {"type": "chart", "kind": "bar", "categories": ["M", "T"], "series": {"reqs": [10, 20]}},
                {"type": "image", "url": "https://cdn.slack-edge.com/demo.png", "alt": "chart"},
                {"type": "divider"},
                {"type": "links", "links": [{"label": "Docs", "url": "https://docs.github.com"}]}
            ]
        });
        assert!(validate_slack_card(&valid).is_ok());

        let bad = json!({
            "title": "가".repeat(151),
            "blocks": [
                {"type": "table", "columns": ["a"], "rows": [["1"]]},
                {"type": "table", "columns": ["a"], "rows": [["2"]]},
                {"type": "image", "url": "https://169.254.169.254/secret.png"},
                {"type": "button", "label": "click"},
                {"type": "links", "links": [{"label": "x", "url": "javascript:alert(1)"}]}
            ]
        });
        let errs = validate_slack_card(&bad).unwrap_err();
        assert!(errs.len() >= 4 && errs.len() <= SLACK_CARD_MAX_ISSUES);
    }
}
