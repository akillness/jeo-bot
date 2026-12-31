//! How a bot is named on the command line: `jeo` or `@jeo`.

mod common;

use common::Jbs;

#[test]
fn a_bot_may_be_named_with_an_at_sign_everywhere() {
    let jbs = Jbs::new("names-at");
    jbs.sign_in_codex();
    jbs.ok(&["init"]);
    jbs.ok(&["create", "@secretary"]);
    jbs.ok(&["create", "ops"]);
    std::fs::write(
        jbs.base.join("home/bots/secretary/tools.json"),
        r#"{"version":1,"servers":{}}"#,
    )
    .unwrap();
    for line in [
        "show @secretary",
        "edit @secretary --description Notes",
        "ask @secretary hello --dry-run --mock-reply @secretary=Hi",
        "tasks submit @secretary hello --dry-run",
        "tasks list --bot @secretary",
        "memory add @secretary likes-tea",
        "memory list --bot @secretary",
        "memory search tea --bot @secretary",
        "memory stats @secretary",
        "memory compact @secretary",
        "mcp list @secretary",
        "mcp check @secretary",
        "schedule add --bot @secretary --every-ms 60000 --prompt Plan --name plan",
        "schedule list --bot=@secretary",
        "channel add news --kind slack --bot @secretary --webhook-env NEWS_URL",
        "room create both --members @secretary,ops",
        "team add @secretary",
        "team host @secretary",
        "evolve status --bot @secretary",
        "evolve cua-status --bot @secretary",
        "evolve kg stats --bot @secretary",
        "evolve kg ontology @secretary",
        "evolve kg search @secretary tea",
        "evolve skill list @secretary",
        "evolve code index @secretary",
        "evolve code search @secretary tea",
        "code hello --bot @secretary --dry-run --agent codex",
        "rm @ops",
    ] {
        jbs.ok(&line.split(' ').collect::<Vec<_>>());
    }
    // Two are too many, and `@` alone is no name.
    for name in ["@@secretary", "@"] {
        jbs.fails(&["ask", name, "hello", "--dry-run"]);
    }
    let answer = jbs.ok(&[
        "ask",
        "@secretary",
        "@ops?",
        "--dry-run",
        "--mock-reply",
        "secretary=Hi",
    ]);
    assert_eq!(answer, "Hi\n");
    let rooms = jbs.json(&["room", "list", "--json"]);
    assert_eq!(rooms["rooms"][0]["members"][0], "secretary");
}

#[test]
fn a_group_knows_its_members_by_both_names() {
    let jbs = Jbs::new("names-room");
    jbs.ok(&["init"]);
    for (slug, name) in [
        ("jeo", "제오"),
        ("bot", "번역 봇"),
        ("bot-2", "번역 봇"),
        ("x", "바깥"),
    ] {
        jbs.ok(&["create", slug, "--name", name]);
    }
    let room = jbs.json(&[
        "room",
        "create",
        "우리",
        "--members",
        "jeo,bot,bot-2",
        "--json",
    ]);
    let id = room["id"].as_str().unwrap();
    let post = |text: &str| {
        let mock = [
            "--mock-reply",
            "jeo=네, @번역 봇 말고 @bot-2 불러요",
            "--mock-reply",
            "bot-2=여기요",
        ];
        jbs.ok(&[&["room", "post", id, text, "--dry-run"][..], &mock].concat())
    };
    // The answer of a bot calls the next one by the same rule.
    let said = post("@제오 안녕?");
    assert!(
        said.contains(" jeo hop=1]: 네") && said.contains(" bot-2 hop=2]: 여기요"),
        "{said}"
    );
    assert!(!said.contains(" bot hop"), "{said}");
    let said = post("@번역 봇 안녕?");
    assert!(!said.contains("hop="), "{said}");
    let says = "@bot and @bot-2 have the name 번역 봇, so it called nobody. Use the short name.\n";
    assert!(said.ends_with(says), "{said}");
    // Somebody who is no member is not called, by neither name.
    for text in ["@바깥 안녕?", "@x hello", "안녕?"] {
        let said = post(text);
        assert!(
            !said.contains("hop=") && said.contains("No bot was called"),
            "{said}"
        );
    }
}

#[test]
fn an_unknown_template_stops_and_names_the_known_ones() {
    let jbs = Jbs::new("template-names");
    jbs.ok(&["init"]);
    let known = [
        "secretary",
        "coding-reviewer",
        "release-ops",
        "research-analyst",
        "triage-assistant",
    ];
    let soul = jbs.base.join("soul.md");
    std::fs::write(&soul, "You are Kim.").unwrap();
    let with_soul = ["--soul-file", soul.to_str().unwrap()];
    for more in [&[][..], &with_soul] {
        let create = ["create", "helper", "--template", "poet"];
        let said = jbs.fails(&[&create[..], more].concat());
        let names = format!("no template 'poet'. Choose one of: {}", known.join(", "));
        assert!(said.contains(&names), "{said}");
    }
    assert!(jbs.json(&["list", "--json"])["bots"]
        .as_array()
        .unwrap()
        .is_empty());
    for (number, name) in known.iter().enumerate() {
        let bot = format!("bot{number}");
        jbs.ok(&["create", &bot, "--template", name]);
    }
}
