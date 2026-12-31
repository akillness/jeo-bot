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
    "mobile",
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
    for step in [
        "jbs login",
        "jbs team templates install --all",
        "jbs ui",
        "jbs mobile",
    ] {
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
fn the_setup_works_after_the_sign_in_that_it_asks_for() {
    for start in ["setup --yes", "setup --dry-run", "router init"] {
        let jbs = Jbs::new("sign-in");
        jbs.let_codex_sign_in();
        let args = |line: &str| -> Vec<String> { line.split(' ').map(str::to_string).collect() };
        let run = |line: &str| {
            let out = jbs.command(&[]).args(args(line)).output().unwrap();
            let said = [out.stdout, out.stderr].concat();
            (out.status.success(), String::from_utf8(said).unwrap())
        };
        let (_, said) = run(&format!("{start} --skip-ollama-probe"));
        let hint = said.split('`').find(|t| t.starts_with("jbs auth login "));
        let hint = hint.unwrap_or_else(|| panic!("{start}: {said}"));
        // `jbs auth login <claude|codex|...> --option` with one of them chosen.
        let (login, options) = hint.split_once(" <").unwrap();
        let options = options.split_once('>').unwrap().1;
        let login = format!("{login} codex{options}");
        let (ok, said) = run(login.strip_prefix("jbs ").unwrap());
        assert!(ok, "{login}: {said}");
        let again = start.replace("--dry-run", "--yes");
        let (ok, said) = run(&format!("{again} --skip-ollama-probe"));
        assert!(ok, "{login}, then {again}: {said}");
        let routes = jbs.json(&["router", "show", "--json"])["routes"].clone();
        assert_eq!(routes[0]["provider"], "codex-cli", "{routes}");

        // A second setup would overwrite the routes, and says what else can be done.
        let (ok, said) = run("setup --yes --skip-ollama-probe");
        assert!(!ok && said.contains("--force"), "{said}");
        assert!(
            said.contains("jbs create <name> --provider router"),
            "{said}"
        );
    }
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
    for args in [&["mobile", "off", "-h"][..], &["help", "mobile"]] {
        assert!(jbs.ok(args).contains("--no-wait"), "{args:?}");
    }
    let korean = jbs.ok(&["mobile", "--korean", "--help"]);
    assert!(korean.contains("휴대폰에서 JeoBts 쓰기"), "{korean}");
    assert!(jbs.fails(&["mobile", "on"]).contains("usage: jbs mobile"));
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
fn the_command_that_creates_the_first_bot_works_after_any_sign_in() {
    for login in ["auth login codex", "auth login codex --no-sync"] {
        for (start, slug) in [("chat", "secretary"), ("chat --bot ops", "ops")] {
            let jbs = Jbs::new("first-bot");
            jbs.let_codex_sign_in();
            let words = |line: &str| line.split(' ').map(str::to_string).collect::<Vec<_>>();
            let signed_in = jbs.command(&[]).args(words(login)).output().unwrap();
            assert!(signed_in.status.success());
            let out = jbs.command(&[]).args(words(start)).output().unwrap();
            let said = String::from_utf8([out.stdout, out.stderr].concat()).unwrap();
            let shown = said
                .split('`')
                .find(|t| ["jbs create", "jbs setup"].iter().any(|c| t.starts_with(c)));
            let shown = shown.unwrap_or_else(|| panic!("{login}, {start}: {said}"));
            let mut create = words(shown.strip_prefix("jbs ").unwrap());
            if create[0] == "setup" {
                // The terminal is asked for a name; its suggestion is the same one.
                create.extend(words("--yes --skip-ollama-probe"));
                if !shown.contains("--default-bot") {
                    create.extend(words("--default-bot secretary"));
                }
            }
            let out = jbs.command(&[]).args(&create).output().unwrap();
            let err = String::from_utf8(out.stderr).unwrap();
            assert!(out.status.success(), "{login}, {start}, {shown}: {err}");
            assert_eq!(jbs.json(&["show", slug])["provider"], "router", "{shown}");
        }
    }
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

#[test]
fn a_name_without_latin_letters_gets_the_next_free_slug() {
    let jbs = Jbs::new("slugs");
    let said = jbs.ok(&["create", "내 비서"]);
    assert!(said.starts_with("Created bot @bot '내 비서' ("), "{said}");
    let said = jbs.ok(&["bot", "new", "번역 봇"]);
    assert!(said.starts_with("Created bot @bot-2 '번역 봇' ("), "{said}");
    let setup = "setup --yes --force --skip-ollama-probe --providers openai --default-bot";
    let setup = |name: &str| {
        let args: Vec<&str> = setup.split(' ').chain([name]).collect();
        jbs.ok(&args)
    };
    let said = setup("여행 도우미");
    assert!(
        said.contains("Default bot created: @bot-3 '여행 도우미' ("),
        "{said}"
    );
    assert!(said.contains("jbs ask bot-3 "), "{said}");
    // A name that is known by now means that bot.
    for name in ["여행 도우미", "@bot-3"] {
        let said = setup(name);
        assert!(said.contains("Existing bot kept: @bot-3 "), "{said}");
    }

    // A slug means the bot with that slug, also when another bot goes by that name.
    jbs.ok(&["create", "jarvis", "--name", "Secretary"]);
    let said = setup("Secretary");
    assert!(said.contains("Existing bot kept: @jarvis "), "{said}");
    let said = setup("secretary");
    assert!(said.contains("Default bot created: @secretary ("), "{said}");

    // Folders are brought in once, whatever their names are.
    let folders = [
        ("요약 봇", "요약 봇"),
        ("메모 봇", "메모"),
        ("메모 봇", "메모 (사본)"),
    ];
    for (name, from) in folders {
        let folder = jbs.base.join("user/.jeo/bots").join(from);
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("bot.json"), format!("{{\"name\":\"{name}\"}}")).unwrap();
    }
    let said = jbs.ok(&["import"]);
    for part in [
        "3 imported",
        "@bot-4 '",
        "@bot-5 '",
        "@bot-6 '",
        "'요약 봇'",
        "'메모 봇'",
    ] {
        assert!(said.contains(part), "{part}: {said}");
    }
    assert!(jbs.ok(&["import"]).contains(" 0 imported"));

    // A slug that was typed is taken or not.
    jbs.ok(&["create", "ops"]);
    for args in [
        &["create", "ops"][..],
        &["create", "@ops"],
        &["create", "새 봇", "--slug", "bot"],
        &["create", "bot", "--name", "새 봇"],
    ] {
        assert!(jbs.fails(args).contains("already exists"), "{args:?}");
    }
    assert_eq!(jbs.json(&["show", "bot"])["name"], "내 비서");
    assert_eq!(jbs.json(&["create", "Ops!", "--json"])["slug"], "ops-2");
}

#[test]
fn bots_created_by_several_processes_at_once_stay_apart() {
    let jbs = Jbs::new("slug-race");
    jbs.ok(&["init"]);
    // No letter or digit that a slug can hold, so all of them start from the same one.
    let names = ["하나", "둘", "셋", "넷", "다섯", "여섯"];
    let started: Vec<_> = names
        .iter()
        .map(|name| {
            let mut cmd = jbs.command(&["create", name]);
            cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
            cmd.spawn().unwrap()
        })
        .collect();
    let mut slugs = std::collections::BTreeSet::new();
    for (name, child) in names.iter().zip(started) {
        let out = child.wait_with_output().unwrap();
        let (said, err) = (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        );
        assert!(out.status.success(), "{name}: {err}");
        let slug = said.split(['@', ' ']).nth(3).unwrap();
        assert!(slug.starts_with("bot"), "{said}");
        assert_eq!(jbs.json(&["show", slug])["name"], *name, "{said}");
        slugs.insert(slug.to_string());
    }
    assert_eq!(slugs.len(), names.len(), "{slugs:?}");
}

/// `jbs help | head -1`: the reader has seen enough, which is no error of `jbs`.
#[test]
fn a_reader_that_closes_the_pipe_ends_the_command_quietly() {
    let jbs = Jbs::new("closed-pipe");
    jbs.ok(&["init"]);
    for args in [
        &["help"][..],
        &["list"],
        &["tasks", "list"],
        &["schedule", "list", "--json"],
        &["provider", "list"],
    ] {
        let mut child = jbs
            .command(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        drop(child.stdout.take());
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success() && stderr.is_empty(),
            "{args:?}: {stderr}"
        );
    }
}
