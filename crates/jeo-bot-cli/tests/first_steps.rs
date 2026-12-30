//! What a newcomer types first: help, a bare `jbs`, a pasted list, `init` and `setup`.

mod common;

use common::Jbs;
use std::io::Write;
use std::process::Stdio;

/// Every command that `jbs` knows, with its aliases.
const COMMANDS: &[&str] = &[
    "tui",
    "chat",
    "tasks",
    "doctor",
    "init",
    "setup",
    "auth",
    "agents",
    "login",
    "logout",
    "provider",
    "providers",
    "account",
    "accounts",
    "code",
    "router",
    "bot",
    "create",
    "list",
    "show",
    "edit",
    "rm",
    "remove",
    "ask",
    "team",
    "room",
    "channel",
    "schedule",
    "memory",
    "mcp",
    "evolve",
    "orch",
    "ui",
    "serve",
    "service",
    "proxy-key",
    "import",
    "policy",
];

/// Type `lines` into a command that reads its input line by line.
fn typed(jbs: &Jbs, args: &[&str], lines: &str) -> String {
    let mut child = jbs
        .command(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(lines.as_bytes()).unwrap();
    drop(stdin);
    let out = child.wait_with_output().unwrap();
    String::from_utf8(out.stdout).unwrap()
}

#[test]
fn init_says_what_to_do_next() {
    let jbs = Jbs::new("init");
    let said = jbs.ok(&["init"]);
    for step in ["jbs login", "jbs team templates install --all", "jbs ui"] {
        assert!(said.contains(step), "{step}: {said}");
    }
    let json = jbs.json(&["init", "--json"]);
    assert_eq!(json["ok"], true);
    // The commands work in this order; without an AI the wizard asks nothing.
    jbs.ok(&["team", "templates", "install", "--all"]);
    jbs.ok(&["team", "enable"]);
    let err = jbs.fails(&["setup", "--yes", "--skip-ollama-probe"]);
    assert!(err.contains("jbs auth login"), "{err}");
}

#[test]
fn every_command_has_help() {
    let jbs = Jbs::new("help");
    let all = jbs.ok(&["--help"]);
    assert!(!all.contains("Verified"), "{all}");
    for cmd in COMMANDS {
        for args in [&[*cmd, "--help"][..], &[*cmd, "-h"], &["help", *cmd]] {
            let help = jbs.ok(args);
            assert!(help.contains("jbs "), "{args:?}: {help}");
            assert!(help.lines().count() < 60, "{args:?} prints everything");
        }
    }
    // Also behind a sub-command, but not for the value of an option or the text after `--`.
    assert!(jbs.ok(&["tasks", "submit", "-h"]).contains("jbs tasks"));
    let service = jbs.ok(&["service", "install", "--help"]);
    assert!(service.contains("jbs service install|"), "{service}");
    assert!(!jbs.base.join("home").exists(), "help writes nothing");
    assert!(jbs
        .fails(&["nonsense", "--help"])
        .contains("unknown command"));
    let named = jbs.json(&["create", "shy", "--description", "-h", "--json"]);
    assert_eq!(named["description"], "-h");
}

#[test]
fn a_pasted_list_is_text() {
    let jbs = Jbs::new("list");
    jbs.ok(&["team", "templates", "install", "--all"]);
    jbs.ok(&["team", "enable"]);
    let list = "- buy milk\n- research the tides";
    let heading = "--- plan\nresearch the tides";

    for text in [list, heading, "-research the tides"] {
        let said = jbs.ok(&["ask", "nubi", text, "--dry-run"]);
        assert!(said.contains(text.lines().next().unwrap()), "{said}");
        let run = jbs.json(&["team", "run", text, "--dry-run", "--json"]);
        assert_eq!(run["run"]["request"], text);
        jbs.ok(&["team", "route", text]);
        let task = jbs.json(&["tasks", "submit", "nubi", text, "--dry-run", "--json"]);
        assert_eq!(task["prompt"], text, "{task}");
    }
    let room = jbs.json(&["room", "create", "r", "--members", "nubi,memo", "--json"]);
    let id = room["id"].as_str().unwrap();
    let posted = jbs.ok(&["room", "post", id, list, "--dry-run", "--json"]);
    assert!(posted.contains("- buy milk"), "{posted}");

    // `--` ends the options; a real typo is still an error.
    let said = jbs.ok(&["ask", "nubi", "--dry-run", "--", "--json", "-x"]);
    assert!(
        said.contains("[dry-run:nubi]") && said.contains("--json -x"),
        "{said}"
    );
    for typo in ["--dryrun", "-x", "--dryrun=not now"] {
        assert!(jbs
            .fails(&["ask", "nubi", "hi", typo])
            .contains("unknown option"));
    }
}

#[test]
fn a_bare_start_opens_the_host_of_the_team() {
    let jbs = Jbs::new("bare");
    for args in [&[][..], &["chat"]] {
        let said = typed(&jbs, args, "hello\n");
        assert!(said.contains("There is no bot yet"), "{said}");
        assert!(said.contains("jbs setup") && said.contains("jbs team templates install"));
    }
    jbs.ok(&["create", "secretary"]);
    assert!(typed(&jbs, &[], "/quit\n").contains("@secretary"));
    jbs.ok(&["team", "templates", "install", "--all"]);
    assert!(typed(&jbs, &[], "/quit\n").contains("@jeo"));
    assert!(typed(&jbs, &["chat"], "/quit\n").contains("[@jeo |"));
    assert!(typed(&jbs, &["chat", "--bot", "memo"], "/quit\n").contains("[@memo |"));
    let gone = jbs.fails(&["chat", "--bot", "nobody"]);
    assert!(gone.contains("'@nobody' not found"), "{gone}");
}

#[test]
fn a_chat_gives_sample_text_only_when_asked() {
    let jbs = Jbs::new("chat");
    jbs.ok(&["create", "nubi"]);
    let ask = "when is high tide?\n/quit\n";
    let sample = typed(&jbs, &["chat", "--dry-run"], ask);
    let first = sample.lines().next().unwrap();
    assert!(
        first.starts_with("Test chat with @nubi") && first.contains("sample text"),
        "{sample}"
    );
    assert!(sample.contains("[dry-run:nubi]"), "{sample}");

    // Without an AI there is no answer, and with one a real answer.
    for (signed_in, args) in [
        (false, &["chat"][..]),
        (false, &["chat", "--live"]),
        (true, &["chat"]),
    ] {
        if signed_in {
            jbs.sign_in_codex();
        }
        let said = typed(&jbs, args, ask);
        assert!(said.starts_with("Chatting live with @nubi"), "{said}");
        assert!(!said.contains("dry-run"), "{said}");
        assert_eq!(said.contains("High at noon."), signed_in, "{said}");
    }
}
