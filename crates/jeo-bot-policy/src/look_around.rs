//! Code-enforced read-only Look-Around command, argument, and shell-syntax allowlist,
//! plus suggestion and schedule config bounds.

use jeo_bot_types::LookAroundConfig;
use thiserror::Error;

pub const LOOK_AROUND_MAX_FOCUS_CHARS: usize = 500;
pub const SUGGESTION_MAX_TITLE_CHARS: usize = 80;
pub const SUGGESTION_MAX_WHY_CHARS: usize = 400;
pub const SUGGESTION_MAX_ASK_CHARS: usize = 2000;
pub const SUGGESTION_MAX_PER_RUN: usize = 5;
pub const SUGGESTION_DEFAULT_SHOWN: usize = 3;

#[derive(Debug, Error, PartialEq, Eq)]
pub enum LookAroundPolicyError {
    #[error("look-around config invalid: {0}")]
    InvalidConfig(String),
    #[error("look-around command refused (shell syntax): {0}")]
    ForbiddenShellSyntax(String),
    #[error("look-around command refused (not read-only allowlisted): {0}")]
    DisallowedCommand(String),
    #[error("look-around suggestion invalid: {0}")]
    InvalidSuggestion(String),
}

pub fn validate_look_around_config(cfg: &LookAroundConfig) -> Result<(), LookAroundPolicyError> {
    if cfg.focus.chars().count() > LOOK_AROUND_MAX_FOCUS_CHARS {
        return Err(LookAroundPolicyError::InvalidConfig(format!(
            "focus exceeds max {LOOK_AROUND_MAX_FOCUS_CHARS} chars"
        )));
    }
    for cmd in &cfg.commands {
        let _ = validate_look_around_command(cmd)?;
    }
    Ok(())
}

pub fn validate_bot_suggestion(
    title: &str,
    why: &str,
    ask: &str,
) -> Result<(), LookAroundPolicyError> {
    if title.trim().is_empty() || title.chars().count() > SUGGESTION_MAX_TITLE_CHARS {
        return Err(LookAroundPolicyError::InvalidSuggestion(format!(
            "title must be 1..={SUGGESTION_MAX_TITLE_CHARS} chars"
        )));
    }
    if why.trim().is_empty() || why.chars().count() > SUGGESTION_MAX_WHY_CHARS {
        return Err(LookAroundPolicyError::InvalidSuggestion(format!(
            "why must be 1..={SUGGESTION_MAX_WHY_CHARS} chars"
        )));
    }
    if ask.trim().is_empty() || ask.chars().count() > SUGGESTION_MAX_ASK_CHARS {
        return Err(LookAroundPolicyError::InvalidSuggestion(format!(
            "ask must be 1..={SUGGESTION_MAX_ASK_CHARS} chars"
        )));
    }
    Ok(())
}

fn tokenize_strict_no_shell(raw: &str) -> Result<Vec<String>, LookAroundPolicyError> {
    if raw.trim().is_empty() {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "empty command".into(),
        ));
    }
    for ch in raw.chars() {
        if matches!(
            ch,
            '|' | '&' | ';' | '<' | '>' | '`' | '$' | '(' | ')' | '\\' | '\n' | '\r' | '\0'
        ) {
            return Err(LookAroundPolicyError::ForbiddenShellSyntax(format!(
                "forbidden metacharacter '{ch:?}'"
            )));
        }
    }
    let mut tokens = Vec::new();
    let mut cur = String::new();
    let mut quote: Option<char> = None;
    for ch in raw.chars() {
        match quote {
            Some(q) if ch == q => quote = None,
            Some(_) => cur.push(ch),
            None if ch == '\'' || ch == '"' => quote = Some(ch),
            None if ch.is_ascii_whitespace() => {
                if !cur.is_empty() {
                    tokens.push(std::mem::take(&mut cur));
                }
            }
            None => cur.push(ch),
        }
    }
    if quote.is_some() {
        return Err(LookAroundPolicyError::ForbiddenShellSyntax(
            "unterminated quote".into(),
        ));
    }
    if !cur.is_empty() {
        tokens.push(cur);
    }
    Ok(tokens)
}

fn flag_name(tok: &str) -> &str {
    tok.split_once('=').map(|(k, _)| k).unwrap_or(tok)
}

/// Strictly validates a Look-Around command against the code-enforced read-only allowlist.
/// Returns tokenized argv suitable for direct `Command::new(&argv[0]).args(&argv[1..])`
/// (never executed through `/bin/sh -c`).
pub fn validate_look_around_command(raw: &str) -> Result<Vec<String>, LookAroundPolicyError> {
    let argv = tokenize_strict_no_shell(raw)?;
    let Some(prog) = argv.first().map(String::as_str) else {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "empty command".into(),
        ));
    };
    if prog.trim().is_empty() {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "empty command".into(),
        ));
    }
    match prog {
        "jeo-bot" => validate_jeo_bot_readonly(&argv[1..])?,
        "gh" => validate_gh_readonly(&argv[1..])?,
        "git" => validate_git_readonly(&argv[1..])?,
        other => {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "program '{other}' not in read-only allowlist (allowed: jeo-bot, gh, git)"
            )));
        }
    }
    Ok(argv)
}

fn validate_jeo_bot_readonly(args: &[String]) -> Result<(), LookAroundPolicyError> {
    if args.len() < 2 {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "jeo-bot requires a read-only subcommand".into(),
        ));
    }
    for a in args {
        let f = flag_name(a);
        if matches!(
            f,
            "--join" | "--download" | "--out" | "--offer" | "--output" | "--write" | "--force"
        ) {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "jeo-bot flag '{f}' is refused in look-around"
            )));
        }
    }
    let sub1 = args[0].as_str();
    let sub2 = args[1].as_str();
    let allowed = matches!(
        (sub1, sub2),
        ("connector", "list" | "status")
            | ("bot", "list" | "show" | "chats")
            | ("item", "list" | "show")
            | ("worktree", "list" | "ps")
            | ("orch", "status" | "worker-list" | "mail")
            | ("automation", "list" | "show")
            | ("webhooks", "list" | "calls")
            | ("skills", "list" | "get")
            | ("memory", "list" | "search" | "stats" | "history")
    );
    if !allowed {
        return Err(LookAroundPolicyError::DisallowedCommand(format!(
            "jeo-bot {sub1} {sub2} is not read-only allowlisted"
        )));
    }
    Ok(())
}

fn validate_gh_repo_arg(val: &str) -> Result<(), LookAroundPolicyError> {
    let trimmed = val.trim();
    if trimmed.is_empty() {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "gh repo argument must not be empty".into(),
        ));
    }
    if trimmed.contains("://") {
        if !trimmed
            .to_ascii_lowercase()
            .starts_with("https://github.com/")
        {
            return Err(LookAroundPolicyError::DisallowedCommand(
                "gh repo URL strictly restricted to https://github.com/".into(),
            ));
        }
        return Ok(());
    }
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() >= 3 && !parts[0].eq_ignore_ascii_case("github.com") {
        return Err(LookAroundPolicyError::DisallowedCommand(format!(
            "gh repo host '{}' rejected (strictly github.com)",
            parts[0]
        )));
    }
    Ok(())
}

fn validate_gh_readonly(args: &[String]) -> Result<(), LookAroundPolicyError> {
    if args.len() < 2 {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "gh requires a read-only subcommand".into(),
        ));
    }
    let sub1 = args[0].as_str();
    let sub2 = args[1].as_str();
    let allowed = matches!(
        (sub1, sub2),
        ("pr", "view" | "list" | "checks" | "diff")
            | ("issue", "view" | "list")
            | ("run", "view" | "list")
    );
    if !allowed {
        return Err(LookAroundPolicyError::DisallowedCommand(format!(
            "gh {sub1} {sub2} is not read-only allowlisted"
        )));
    }
    let mut i = 2usize;
    while i < args.len() {
        let tok = args[i].as_str();
        let f = flag_name(tok);
        if matches!(
            f,
            "-X" | "-f"
                | "-F"
                | "--method"
                | "--input"
                | "--field"
                | "--raw-field"
                | "--web"
                | "-w"
        ) || (tok.starts_with("-X") && tok.len() > 2)
            || (tok.starts_with("-f") && tok.len() > 2)
            || (tok.starts_with("-F") && tok.len() > 2)
        {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "gh flag '{tok}' is blocked in look-around"
            )));
        }
        // Validate -R <val>, -R<val>, --repo <val>, and --repo=<val> strictly against github.com.
        if f == "-R" || f == "--repo" {
            let val = if let Some((_, v)) = tok.split_once('=') {
                v
            } else {
                i += 1;
                args.get(i).map(String::as_str).unwrap_or("")
            };
            validate_gh_repo_arg(val)?;
            i += 1;
            continue;
        }
        if tok.starts_with("-R") && tok.len() > 2 && !tok.starts_with("--") {
            validate_gh_repo_arg(&tok[2..])?;
            i += 1;
            continue;
        }
        // Split grouped short flags (e.g. `-cw`) so bundled `-w`/`-X`/`-f`/`-F`/`-R` cannot bypass.
        if tok.starts_with('-') && !tok.starts_with("--") && tok.len() > 2 {
            for (idx, ch) in tok[1..].char_indices() {
                if matches!(ch, 'X' | 'f' | 'F' | 'w') {
                    return Err(LookAroundPolicyError::DisallowedCommand(format!(
                        "gh flag '-{ch}' inside '{tok}' is blocked in look-around"
                    )));
                }
                if ch == 'R' {
                    let rem = &tok[1 + idx + ch.len_utf8()..];
                    let val = if !rem.is_empty() {
                        rem
                    } else {
                        i += 1;
                        args.get(i).map(String::as_str).unwrap_or("")
                    };
                    validate_gh_repo_arg(val)?;
                    break;
                }
            }
            i += 1;
            continue;
        }
        if f == "--hostname" {
            let val = if let Some((_, v)) = tok.split_once('=') {
                v
            } else {
                i += 1;
                args.get(i).map(String::as_str).unwrap_or("")
            };
            if !val.eq_ignore_ascii_case("github.com") {
                return Err(LookAroundPolicyError::DisallowedCommand(
                    "gh --hostname strictly restricted to github.com".into(),
                ));
            }
            i += 1;
            continue;
        }
        if tok.contains("://") && !tok.to_ascii_lowercase().starts_with("https://github.com/") {
            return Err(LookAroundPolicyError::DisallowedCommand(
                "gh URLs strictly restricted to https://github.com/".into(),
            ));
        }
        i += 1;
    }
    Ok(())
}

fn validate_git_readonly(args: &[String]) -> Result<(), LookAroundPolicyError> {
    if args.is_empty() {
        return Err(LookAroundPolicyError::DisallowedCommand(
            "git requires a read-only subcommand".into(),
        ));
    }
    // Reject top-level flags like `git -c core.pager=...` before subcommand.
    let sub = args[0].as_str();
    if !matches!(
        sub,
        "log" | "show" | "diff" | "status" | "branch" | "rev-parse" | "ls-files"
    ) {
        return Err(LookAroundPolicyError::DisallowedCommand(format!(
            "git {sub} is not read-only allowlisted"
        )));
    }
    for tok in &args[1..] {
        let f = flag_name(tok);
        if matches!(
            f,
            "-c" | "-o"
                | "--output"
                | "--exec"
                | "--ext-diff"
                | "--textconv"
                | "--no-index"
                | "--upload-pack"
                | "--config-env"
                | "--git-dir"
                | "--work-tree"
        ) || (tok.starts_with("-c") && tok.len() > 2 && !tok.starts_with("--"))
            || (tok.starts_with("-o") && tok.len() > 2 && !tok.starts_with("--"))
        {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "git flag '{tok}' is blocked in look-around"
            )));
        }
        if sub == "branch" {
            // Strictly allowlist read-only flags and reject ALL positional arguments (prevents branch creation).
            if !matches!(
                tok.as_str(),
                "-a" | "-r" | "--all" | "--remotes" | "--show-current"
            ) {
                return Err(LookAroundPolicyError::DisallowedCommand(format!(
                    "git branch argument '{tok}' is blocked in look-around (read-only flags only)"
                )));
            }
        }
        // Block git pathspec magic (e.g. `:(top)`, `:!`, `:/`, `:foo`).
        if tok.starts_with(':') {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "git pathspec magic '{tok}' is blocked in look-around"
            )));
        }
        // Block absolute paths and parent traversal segments outside the repository workspace.
        if !tok.starts_with('-') && (tok.starts_with('/') || tok.split('/').any(|seg| seg == ".."))
        {
            return Err(LookAroundPolicyError::DisallowedCommand(format!(
                "git path '{tok}' escapes repository workspace"
            )));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn look_around_enforces_strict_readonly_allowlist() {
        assert!(validate_look_around_command("jeo-bot item list --json").is_ok());
        assert!(validate_look_around_command("gh pr list --limit 5").is_ok());
        assert!(
            validate_look_around_command("gh pr view https://github.com/org/repo/pull/1").is_ok()
        );
        assert!(validate_look_around_command("git log -n 5 --oneline").is_ok());
        assert!(validate_look_around_command("git branch -a").is_ok());

        for bad in [
            "gh pr list | cat",
            "git status && rm -rf /",
            "git log > /tmp/out",
            "git log $(id)",
            "git -c core.pager=sh log",
            "git diff --ext-diff",
            "git diff --textconv",
            "git diff --output=/tmp/x",
            "git diff :(top)src",
            "git branch -D main",
            "gh pr view --web",
            "gh pr list -X POST",
            "gh pr list --field a=b",
            "gh pr view --hostname evil.test 1",
            "gh pr view https://evil.test/org/repo/pull/1",
            "jeo-bot bot rm alpha",
            "jeo-bot item list --out /tmp/a",
            "curl https://example.com",
            "rm -rf /tmp/x",
            "git branch evil-branch",
            "git branch --list",
            "git diff --no-index /etc/hosts /dev/null",
            "git diff /etc/hosts",
            "git show ../secret",
            "gh pr list -R evil.host/o/r",
            "gh pr list -Revil.host/o/r",
            "gh pr list --repo=evil.host/o/r",
            "gh pr list --repo evil.host/o/r",
            "gh pr view -cw 1",
            "\"\"",
            "''",
            "   ",
        ] {
            assert!(
                validate_look_around_command(bad).is_err(),
                "expected refusal for: {bad}"
            );
        }
    }
}
