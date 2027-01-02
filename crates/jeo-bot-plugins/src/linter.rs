//! Static security linter for plugin manifests, scripts, and install docs.
//! Blocks pipe-to-shell execution, reverse shells, traversal sequences, raw secret leaks,
//! and Layer-1 prompt-injection Deny verdicts.

use jeo_bot_policy::{screen_layer1, scrub_skill_doc_secrets};
use jeo_bot_types::{SafetySource, SafetyVerdict};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLintFinding {
    pub rule: String,
    pub severity: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginLintResult {
    pub clean: bool,
    pub findings: Vec<PluginLintFinding>,
}

fn contains_pipe_to_shell(lower: &str, downloader: &str) -> bool {
    let mut start = 0;
    while let Some(idx) = lower[start..].find(downloader) {
        let abs = start + idx;
        let line_end = lower[abs..]
            .find('\n')
            .map(|o| abs + o)
            .unwrap_or(lower.len());
        let line = &lower[abs..line_end];
        if let Some(pipe_idx) = line.find('|') {
            let rhs = line[pipe_idx + 1..].trim_start();
            for shell in ["sh", "bash", "zsh", "dash", "pwsh", "powershell", "cmd"] {
                if rhs == shell
                    || rhs.starts_with(&format!("{shell} "))
                    || rhs.starts_with(&format!("/bin/{shell}"))
                    || rhs.starts_with(&format!("/usr/bin/{shell}"))
                {
                    return true;
                }
            }
        }
        start = abs + downloader.len();
    }
    false
}

pub fn lint_plugin_content(label: &str, content: &str) -> PluginLintResult {
    let mut findings = Vec::new();
    let lower = content.to_ascii_lowercase();

    if contains_pipe_to_shell(&lower, "curl") {
        findings.push(PluginLintFinding {
            rule: "pipe_to_shell_curl".to_string(),
            severity: "deny".to_string(),
            message: format!("{label}: refuses curl piped to shell"),
        });
    }
    if contains_pipe_to_shell(&lower, "wget") {
        findings.push(PluginLintFinding {
            rule: "pipe_to_shell_wget".to_string(),
            severity: "deny".to_string(),
            message: format!("{label}: refuses wget piped to shell"),
        });
    }
    for (needle, rule, msg) in [
        ("iex (", "powershell_iex", "refuses PowerShell IEX cradle"),
        (
            "invoke-expression",
            "powershell_invoke_expression",
            "refuses Invoke-Expression cradle",
        ),
        (
            "/dev/tcp/",
            "reverse_shell_dev_tcp",
            "refuses /dev/tcp reverse shell",
        ),
        ("nc -e ", "reverse_shell_nc", "refuses netcat -e execution"),
        (
            "../",
            "path_traversal_posix",
            "refuses parent path traversal '../'",
        ),
        (
            "..\\",
            "path_traversal_win",
            "refuses parent path traversal '..\\'",
        ),
    ] {
        if lower.contains(needle) {
            findings.push(PluginLintFinding {
                rule: rule.to_string(),
                severity: "deny".to_string(),
                message: format!("{label}: {msg}"),
            });
        }
    }

    // Secret leak check reuses R7-L1-fixed scrubber (does not trigger on ordinary prose/tables).
    let scrubbed = scrub_skill_doc_secrets(content);
    if scrubbed != content {
        findings.push(PluginLintFinding {
            rule: "raw_secret_leak".to_string(),
            severity: "deny".to_string(),
            message: format!("{label}: raw secret or token detected in plugin payload"),
        });
    }

    let screen = screen_layer1(content, SafetySource::SkillInstallDoc, None);
    if screen.verdict == SafetyVerdict::Deny {
        findings.push(PluginLintFinding {
            rule: "prompt_injection_deny".to_string(),
            severity: "deny".to_string(),
            message: format!("{label}: prompt-injection screen denied payload"),
        });
    }

    PluginLintResult {
        clean: findings.is_empty(),
        findings,
    }
}
