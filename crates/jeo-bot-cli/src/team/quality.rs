//! How well the picks work: the report and labelled sets of requests.

use super::words::{one_line, print_table, short};
use super::{print_json, text, CliResult};
use crate::{flag_value, has_flag, validate_flags};
use jeo_bot_bots::{BotOrchestrator, TeamEvalReport, TEAM_ROUTE_SETS};
use serde_json::{json, Value};

pub(super) fn report(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--json"], &[])?;
    let r = orch.team_route_report().map_err(text)?;
    if has_flag(args, "--json") {
        print_json(&json!(r));
        return Ok(());
    }
    if r.decisions == 0 && r.corrected == 0 && r.changed_picks == 0 {
        println!("Nothing recorded yet.");
        return Ok(());
    }
    let mut rows = vec![
        vec![
            format!("JEV was asked (last {} days)", r.days),
            r.decisions.to_string(),
        ],
        vec!["  same pick as the word rules".into(), r.agreed.to_string()],
        vec!["  no answer".into(), r.unavailable.to_string()],
    ];
    if let Some(ms) = r.p95_ms {
        rows.push(vec![
            "  95 of 100 answers within".into(),
            format!("{ms} ms"),
        ]);
    }
    rows.extend([
        vec![
            "Parts where JEV changed the pick".into(),
            r.changed_picks.to_string(),
        ],
        vec!["Parts you corrected".into(), r.corrected.to_string()],
        vec![
            "  word rules had been right".into(),
            format!("{} of {}", r.rules_right, r.corrected),
        ],
        vec![
            "  JEV had been right".into(),
            format!("{} of {}", r.jev_right, r.corrected_with_jev),
        ],
        vec![
            "  JEV right where they disagreed".into(),
            format!("{} of {}", r.jev_right_in_disagreement, r.disagreed),
        ],
    ]);
    print_table(&["HOW WELL THE PICKS WORK", ""], &rows);
    println!(
        "\nAgreeing is not being right. Only your corrections show who was right: `jbs team\n\
         correct <run> <item> <bot>`, or \"Should have been\" at a run in the Web UI."
    );
    if r.suggest_strict {
        println!("JEV was right often enough. You can switch it on fully: jbs team jev strict");
    }
    Ok(())
}

pub(super) fn eval(orch: &BotOrchestrator, args: &[String]) -> CliResult {
    validate_flags(args, &["--jev", "--json"], &["--file"])?;
    let use_jev = has_flag(args, "--jev");
    let sets: Vec<(String, String)> = match flag_value(args, "--file") {
        Some(path) => {
            let set = std::fs::read_to_string(&path)
                .map_err(|e| format!("cannot read the file for --file: {e}"))?;
            vec![("file".to_string(), set)]
        }
        None => TEAM_ROUTE_SETS
            .iter()
            .map(|(name, set)| (name.to_string(), set.to_string()))
            .collect(),
    };
    let mut results: Vec<(String, TeamEvalReport)> = Vec::new();
    for (name, set) in &sets {
        let result = orch.evaluate_team_routes(set, use_jev).map_err(text)?;
        results.push((name.clone(), result));
    }
    let cfg = orch.team_config().map_err(text)?;
    let mut strangers: Vec<&str> = sets
        .iter()
        .flat_map(|(_, set)| set.lines())
        .filter_map(|line| line.split_once('\t'))
        .flat_map(|(expected, _)| expected.split('|').map(str::trim))
        .filter(|e| !["host", "team"].contains(e) && cfg.worker(e).is_none())
        .collect();
    strangers.sort_unstable();
    strangers.dedup();

    if has_flag(args, "--json") {
        let list: Vec<Value> = results
            .iter()
            .map(|(name, r)| json!({ "set": name, "report": r }))
            .collect();
        print_json(&json!({ "jev": use_jev, "sets": list, "not_on_the_team": strangers }));
        return Ok(());
    }
    let mut head = vec!["SET", "REQUESTS", "RIGHT", "TO THE HOST", "WRONG"];
    if use_jev {
        head.extend(["JEV ASKED", "NO ANSWER", "HALF WITHIN", "95% WITHIN"]);
    }
    let ms = |v: Option<u64>| v.map_or("-".to_string(), |v| format!("{v} ms"));
    let rows: Vec<Vec<String>> = results
        .iter()
        .map(|(name, r)| {
            let mut row = vec![name.clone()];
            row.extend([r.total, r.right, r.to_host, r.wrong].map(|n| n.to_string()));
            if use_jev {
                row.extend([r.jev_asked, r.jev_unavailable].map(|n| n.to_string()));
                row.extend([ms(r.jev_p50_ms), ms(r.jev_p95_ms)]);
            }
            row
        })
        .collect();
    print_table(&head, &rows);
    let answered = |r: &TeamEvalReport| r.jev_asked > r.jev_unavailable;
    if use_jev && !results.iter().any(|(_, r)| answered(r)) {
        println!("\nJEV did not answer, so word rules decided everything.");
    }
    let misses: Vec<Vec<String>> = results
        .iter()
        .flat_map(|(name, r)| r.misses.iter().map(move |m| (name, m)))
        .map(|(name, m)| {
            vec![
                name.clone(),
                one_line(&m.expected),
                one_line(&m.got),
                short(&m.request, 70),
            ]
        })
        .collect();
    if !misses.is_empty() {
        println!();
        print_table(&["SET", "EXPECTED", "GOT", "REQUEST"], &misses);
    }
    if !strangers.is_empty() {
        println!(
            "\nThe set expects bots that are not on this team: {}. Their requests cannot be right.",
            one_line(&strangers.join(", "))
        );
    }
    Ok(())
}
