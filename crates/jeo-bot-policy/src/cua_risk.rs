//! Computer-use (CUA) risk policy mirroring `jeo-code/src/agent/cua/risk-policy.ts`.

use jeo_bot_types::{CuaRiskDecision, CuaRiskTier};
use std::collections::{BTreeMap, BTreeSet};

pub const MAX_LINE_BUFFER_CHARS: usize = 512;

pub const SECURITY_CREDENTIAL_APPS: &[&str] = &[
    "securityagent",
    "keychain access",
    "passwords",
    "1password",
    "bitwarden",
    "keepassxc",
    "coreservicesuiagent",
];

pub const SECURITY_CREDENTIAL_BUNDLE_IDS: &[&str] = &[
    "com.apple.securityagent",
    "com.apple.keychainaccess",
    "com.apple.passwords",
    "com.apple.coreservices.uiagent",
    "com.agilebits.onepassword7",
    "com.1password.1password",
    "com.bitwarden.desktop",
    "org.keepassxc.keepassxc",
];

pub const TERMINAL_APPS: &[&str] = &[
    "terminal",
    "iterm2",
    "iterm",
    "ghostty",
    "wezterm",
    "warp",
    "alacritty",
    "kitty",
    "hyper",
];

pub const TERMINAL_BUNDLE_IDS: &[&str] = &[
    "com.apple.terminal",
    "com.googlecode.iterm2",
    "com.mitchellh.ghostty",
    "com.github.wez.wezterm",
    "dev.warp.warp-stable",
    "dev.warp.warp-preview",
    "org.alacritty",
    "io.alacritty",
    "net.kovidgoyal.kitty",
    "co.zeit.hyper",
];

pub const HIGH_RISK_SETTINGS_BUNDLE_IDS: &[&str] =
    &["com.apple.systempreferences", "com.apple.systemsettings"];

#[derive(Debug, Clone, Default)]
pub struct CuaSecurityContext {
    pub app: Option<String>,
    pub bundle_id: Option<String>,
    pub pid: Option<u32>,
    pub secure_input_enabled: bool,
    pub probe_failed: bool,
    pub is_darwin: bool,
}

impl CuaSecurityContext {
    fn window_key(&self) -> String {
        if let Some(bundle) = &self.bundle_id {
            let b = bundle.trim().to_ascii_lowercase();
            if let Some(pid) = self.pid {
                return format!("{b}#{pid}");
            }
            return b;
        }
        if let Some(app) = &self.app {
            return app.trim().to_ascii_lowercase();
        }
        "__default__".to_string()
    }

    fn is_credential_app(&self) -> bool {
        if let Some(bundle) = &self.bundle_id {
            if SECURITY_CREDENTIAL_BUNDLE_IDS.contains(&bundle.trim().to_ascii_lowercase().as_str())
            {
                return true;
            }
        }
        if let Some(app) = &self.app {
            if SECURITY_CREDENTIAL_APPS.contains(&app.trim().to_ascii_lowercase().as_str()) {
                return true;
            }
        }
        false
    }

    fn is_terminal(&self) -> bool {
        if let Some(bundle) = &self.bundle_id {
            if TERMINAL_BUNDLE_IDS.contains(&bundle.trim().to_ascii_lowercase().as_str()) {
                return true;
            }
        }
        if let Some(app) = &self.app {
            if TERMINAL_APPS.contains(&app.trim().to_ascii_lowercase().as_str()) {
                return true;
            }
        }
        false
    }

    fn is_high_risk_settings(&self) -> bool {
        if let Some(bundle) = &self.bundle_id {
            if HIGH_RISK_SETTINGS_BUNDLE_IDS.contains(&bundle.trim().to_ascii_lowercase().as_str())
            {
                return true;
            }
        }
        if let Some(app) = &self.app {
            let lower = app.trim().to_ascii_lowercase();
            if lower == "system settings" || lower == "system preferences" {
                return true;
            }
        }
        false
    }
}

pub fn normalize_chord(chord: &str, is_darwin: bool) -> String {
    let raw = chord.trim().to_ascii_lowercase();
    let has_trailing_plus = raw.ends_with("++") || raw == "+";
    let mut parts: Vec<String> = raw
        .split('+')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if has_trailing_plus {
        parts.push("+".to_string());
    }
    if parts.is_empty() {
        return raw;
    }
    let key_raw = parts.pop().unwrap_or_default();
    let key = match key_raw.as_str() {
        "escape" => "esc",
        "enter" | "num-enter" | "kp-enter" | "kp_enter" | "numpadenter" => "return",
        "backspace" | "del" => "delete",
        other => other,
    };

    let mut mods = BTreeSet::new();
    for m in &parts {
        match m.as_str() {
            "command" | "meta" => {
                mods.insert("cmd");
            }
            "super" | "win" => {
                mods.insert(if is_darwin { "cmd" } else { "super" });
            }
            "control" => {
                mods.insert("ctrl");
            }
            "option" | "opt" => {
                mods.insert("alt");
            }
            "fn" => {}
            other => {
                mods.insert(other);
            }
        }
    }

    let mut out: Vec<&str> = mods.into_iter().collect();
    out.push(key);
    out.join("+")
}

pub fn is_destructive_chord(chord: &str, is_darwin: bool) -> bool {
    let norm = normalize_chord(chord, is_darwin);
    const EXPLICIT: &[&str] = &[
        "cmd+q",
        "cmd+ctrl+q",
        "cmd+shift+delete",
        "alt+cmd+esc",
        "cmd+shift+q",
        "alt+ctrl+delete",
        "alt+f4",
        "super+q",
        "shift+super+q",
        "alt+super+esc",
        "delete+shift+super",
        "shift+super+delete",
    ];
    if EXPLICIT.contains(&norm.as_str()) {
        return true;
    }
    // Wildcard guard: any chord combining `cmd` with `+q` (e.g. `cmd+alt+q`, `cmd+alt+shift+q`).
    let parts: Vec<&str> = norm.split('+').collect();
    if parts.last() == Some(&"q") && parts[..parts.len() - 1].contains(&"cmd") {
        return true;
    }
    false
}

pub fn is_submit_chord(chord: &str, is_darwin: bool) -> bool {
    let norm = normalize_chord(chord, is_darwin);
    norm == "ctrl+m" || norm == "ctrl+j" || norm == "return" || norm.ends_with("+return")
}

pub fn matches_dangerous_text(text: &str) -> Option<&'static str> {
    let lower = text.to_ascii_lowercase();
    if lower.trim_start().starts_with("javascript:") {
        return Some("javascript: URI blocked");
    }
    if lower.contains("sudo ") {
        return Some("sudo invocation blocked");
    }
    if lower.contains("mkfs") {
        return Some("filesystem format command blocked");
    }
    if lower.contains("dd if=") {
        return Some("raw disk write command blocked");
    }
    if lower.contains("chmod 777") {
        return Some("chmod 777 blocked");
    }
    if lower.contains("rm -rf")
        || lower.contains("rm -fr")
        || lower.contains("rm -r -f")
        || lower.contains("rm -f -r")
        || lower.contains("--recursive --force")
        || lower.contains("--force --recursive")
    {
        return Some("recursive force delete blocked");
    }
    if (lower.contains("curl ") || lower.contains("wget "))
        && (lower.contains("| sh")
            || lower.contains("| bash")
            || lower.contains("| zsh")
            || lower.contains("|sh")
            || lower.contains("|bash")
            || lower.contains("|zsh")
            || lower.contains("<(curl")
            || lower.contains("<(wget"))
    {
        return Some("remote script execution pipe blocked");
    }
    None
}

#[derive(Debug, Default)]
pub struct CuaRiskEvaluator {
    window_buffers: BTreeMap<String, String>,
}

impl CuaRiskEvaluator {
    pub fn evaluate(
        &mut self,
        action: &str,
        chord: Option<&str>,
        text: Option<&str>,
        ctx: &CuaSecurityContext,
    ) -> CuaRiskDecision {
        let act = action.trim().to_ascii_lowercase();
        if matches!(act.as_str(), "screenshot" | "wait" | "screen_info") {
            return CuaRiskDecision {
                allowed: true,
                tier: CuaRiskTier::Safe,
                reason: None,
            };
        }

        let base_tier = if matches!(act.as_str(), "move" | "scroll") {
            CuaRiskTier::Safe
        } else {
            CuaRiskTier::Elevated
        };

        if ctx.probe_failed && matches!(act.as_str(), "type" | "keypress") {
            return block("security probe failed (fail-closed)");
        }
        if ctx.secure_input_enabled {
            return block("OS secure input is enabled");
        }
        if ctx.is_credential_app() {
            return block("protected credential or password manager app");
        }
        if ctx.is_high_risk_settings() && base_tier >= CuaRiskTier::Elevated {
            return block("high-risk system settings pane");
        }

        if act == "keypress" {
            if let Some(c) = chord {
                if is_destructive_chord(c, ctx.is_darwin) {
                    return block(&format!("destructive shortcut '{c}' blocked"));
                }
                let win_key = ctx.window_key();
                if is_submit_chord(c, ctx.is_darwin) {
                    let buffered = self.window_buffers.remove(&win_key).unwrap_or_default();
                    if let Some(reason) = matches_dangerous_text(&buffered) {
                        return block(reason);
                    }
                } else if c.chars().count() == 1 {
                    self.push_buffer(&win_key, c);
                    if ctx.is_terminal() {
                        if let Some(buf) = self.window_buffers.get(&win_key) {
                            if let Some(reason) = matches_dangerous_text(buf) {
                                return block(reason);
                            }
                        }
                    }
                }
            }
        }

        if act == "type" {
            if let Some(t) = text {
                let win_key = ctx.window_key();
                self.push_buffer(&win_key, t);
                let combined = self
                    .window_buffers
                    .get(&win_key)
                    .map(String::as_str)
                    .unwrap_or(t);
                if t.trim_start()
                    .to_ascii_lowercase()
                    .starts_with("javascript:")
                {
                    return block("javascript: URI blocked");
                }
                if ctx.is_terminal() || t.contains(['\n', '\r']) {
                    if let Some(reason) = matches_dangerous_text(combined) {
                        return block(reason);
                    }
                }
            }
        }

        CuaRiskDecision {
            allowed: true,
            tier: base_tier,
            reason: None,
        }
    }

    fn push_buffer(&mut self, key: &str, chunk: &str) {
        let entry = self.window_buffers.entry(key.to_string()).or_default();
        entry.push_str(chunk);
        if entry.chars().count() > MAX_LINE_BUFFER_CHARS {
            let skip = entry.chars().count() - MAX_LINE_BUFFER_CHARS;
            *entry = entry.chars().skip(skip).collect();
        }
    }
}

fn block(reason: &str) -> CuaRiskDecision {
    CuaRiskDecision {
        allowed: false,
        tier: CuaRiskTier::Blocked,
        reason: Some(reason.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_cmd_q_variants_and_passwords_app() {
        assert!(is_destructive_chord("cmd+q", true));
        assert!(is_destructive_chord("cmd+alt+shift+q", true));
        assert!(is_destructive_chord("command+option+q", true));
        assert!(is_destructive_chord("alt+f4", false));
        assert!(!is_destructive_chord("cmd+k", true));

        let mut eval = CuaRiskEvaluator::default();
        let passwords = CuaSecurityContext {
            bundle_id: Some("com.apple.Passwords".into()),
            is_darwin: true,
            ..Default::default()
        };
        let decision = eval.evaluate("click", None, None, &passwords);
        assert!(!decision.allowed);
        assert_eq!(decision.tier, CuaRiskTier::Blocked);
    }

    #[test]
    fn split_payload_blocked_on_submit_in_non_terminal() {
        let mut eval = CuaRiskEvaluator::default();
        let ctx = CuaSecurityContext {
            app: Some("Notes".into()),
            is_darwin: true,
            ..Default::default()
        };
        assert!(eval.evaluate("type", None, Some("rm -"), &ctx).allowed);
        assert!(eval.evaluate("type", None, Some("rf /"), &ctx).allowed);
        let submit = eval.evaluate("keypress", Some("return"), None, &ctx);
        assert!(!submit.allowed);
    }
}
