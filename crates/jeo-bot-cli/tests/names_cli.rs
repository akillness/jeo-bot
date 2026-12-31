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
