//! Plain sentences and tables for `jbs team`. The sentences are fixed templates, the same as on
//! the Team page of the Web UI; no model writes them.

use crate::tui::render::written_text;
use jeo_bot_bots::{BotOrchestrator, NOT_ROUTED, NO_AI};
use jeo_bot_store::BOT_REMOVED;
use jeo_bot_types::{
    Acceptance, DelegationRun, DelegationState, GateDecision, JevRouteEvidence, JevRuntimeMode,
    RouteReason, TeamJevStatus, TeamRouteReport, TeamWorkerOverview, WorkerScore, WorkerState,
    HOST_TARGET,
};
use ratatui::text::Span;
use std::collections::BTreeMap;
use std::time::{SystemTime, UNIX_EPOCH};

/// Bot names by slug. Bots are always shown by name.
pub(super) struct Names(BTreeMap<String, String>);

impl Names {
    pub(super) fn load(orch: &BotOrchestrator) -> Self {
        let bots = orch.list_bots().unwrap_or_default();
        Self(bots.into_iter().map(|b| (b.slug, b.name)).collect())
    }

    /// `Ggamji (@ggamji)`, or `@slug` when the bot no longer exists.
    pub(super) fn bot(&self, slug: &str) -> String {
        let slug = one_line(slug);
        match self.0.get(&slug) {
            Some(name) => format!("{} (@{slug})", one_line(name)),
            None => format!("@{slug}"),
        }
    }

    /// The same for a stored pick, where `host` stands for the bot that led the run.
    pub(super) fn pick(&self, slug: &str, run: &DelegationRun) -> String {
        self.bot(if slug == HOST_TARGET {
            &run.host_slug
        } else {
            slug
        })
    }
}

/// The stored error of a part in words.
pub(super) fn problem(error: &str) -> &str {
    match error {
        BOT_REMOVED => "This bot no longer exists.",
        other => other,
    }
}

/// Untrusted text on one line.
pub(super) fn one_line(text: &str) -> String {
    let clean = written_text(text);
    clean.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn short(text: &str, max_chars: usize) -> String {
    let line = one_line(text);
    if line.chars().count() <= max_chars {
        return line;
    }
    let mut out: String = line.chars().take(max_chars.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Untrusted text of several lines, moved to the right.
pub(super) fn indented(text: &str, by: usize) -> String {
    let pad = " ".repeat(by);
    let clean = written_text(text.trim());
    let lines = clean.lines().map(|l| match l.trim_end() {
        "" => String::new(),
        line => format!("{pad}{line}"),
    });
    lines.collect::<Vec<_>>().join("\n")
}

pub(super) fn count(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// `head` and the bots behind it. A window breaks a long line anywhere, also inside a name, so
/// the line ends behind a bot before that. With 0 `columns`, for a script, it stays one line.
pub(super) fn bot_line(head: &str, bots: &[String], columns: u16) -> String {
    let (mut out, mut used) = (head.to_string(), Span::raw(head).width());
    for (i, bot) in bots.iter().enumerate() {
        let comma = if i + 1 < bots.len() { "," } else { "" };
        let width = Span::raw(bot).width() + comma.len();
        if columns > 0 && i > 0 && used + 1 + width > usize::from(columns) {
            out += "\n ";
            used = 1;
        }
        out += &format!(" {bot}{comma}");
        used += 1 + width;
    }
    out
}

/// Columns as wide as the terminal shows them; Hangul takes two cells.
pub(super) fn print_table(head: &[&str], rows: &[Vec<String>]) {
    let width = |s: &str| Span::raw(s).width();
    let mut widths: Vec<usize> = head.iter().map(|h| width(h)).collect();
    for row in rows {
        for (max, cell) in widths.iter_mut().zip(row) {
            *max = (*max).max(width(cell));
        }
    }
    let print = |cells: Vec<&str>| {
        let mut line = String::new();
        for (cell, max) in cells.iter().zip(&widths) {
            line.push_str(cell);
            line.push_str(&" ".repeat(max - width(cell) + 2));
        }
        println!("{}", line.trim_end());
    };
    print(head.to_vec());
    for row in rows {
        print(row.iter().map(String::as_str).collect());
    }
}

fn percent(p: f64) -> String {
    format!("{:.0}%", p * 100.0)
}

/// The words a pick was made for. The router ends its log line with them: matches 'a', 'b'.
fn matched_words(detail: &str) -> Option<&str> {
    let (_, words) = detail.split_once(" matches '")?;
    words
        .ends_with('\'')
        .then(|| &detail[detail.len() - words.len() - 1..])
}

fn target(name: &str) -> String {
    match name {
        "host" => "the host".to_string(),
        "team" => "the whole team".to_string(),
        other => one_line(other),
    }
}

/// Why `worker` was picked, in one or two sentences.
pub(super) fn why(route: &RouteReason, worker: &str, host: &str) -> String {
    let at = |slug: &str| format!("@{}", one_line(if slug == "host" { host } else { slug }));
    let bot = at(worker);
    let host_bot = at("host");
    let source = route.source.as_str();
    let to_host = source == "fallback_host";
    let words = matched_words(&route.detail).map(one_line);
    let mut out: Vec<String> = Vec::new();

    let cannot = |why_not: &str| {
        format!(
            "it cannot take work now ({}), so the host {host_bot} does it.",
            one_line(why_not)
        )
    };
    match asked_away(route).as_slice() {
        [] => {}
        [(asked, why_not)] => {
            return format!("You asked for {}, but {}", at(asked), cannot(why_not));
        }
        [first @ .., last] => {
            let one =
                |(slug, why_not): &(&str, &str)| format!("{} ({})", at(slug), one_line(why_not));
            return format!(
                "You asked for {} and {}, but they cannot take work now, so the host {host_bot} \
                 does it.",
                first.iter().map(one).collect::<Vec<_>>().join(", "),
                one(last)
            );
        }
    }
    if let Some(rule) = route.rule.as_deref().map(one_line) {
        // The router keeps no target here; its log line tells whether the rule names the host.
        out.push(if to_host && route.detail.starts_with("rule '") {
            format!("Your rule '{rule}' sends this to the host.")
        } else if to_host {
            format!("No bot in your rule '{rule}' could take it, so the host {host_bot} does it.")
        } else if let Some(pool) = &route.pool {
            format!("Your rule '{rule}' sends this to {}.", target(pool))
        } else if source == "rule" {
            format!("Your rule '{rule}' sends this to {bot}.")
        } else {
            format!("Your rule '{rule}' applies.")
        });
    }
    let changed = route.jev.as_ref().filter(|j| j.note == "changed_pick");
    match (source, &words) {
        // The rule is the whole reason.
        ("rule", _) => {}
        ("fallback_host", _) if route.rule.is_some() => {}
        ("fallback_host", _) => out.push(match changed {
            Some(jev) => format!(
                "JEV was {} sure that no bot fits, so the host {host_bot} does it.",
                percent(jev.p)
            ),
            None => match best_away(route) {
                Some(away) => format!("{} fits best, but {}", at(&away.slug), cannot(&away.reason)),
                None if route.detail.starts_with("no worker matches") => {
                    format!("No bot on the team fits, so the host {host_bot} does it.")
                }
                None => format!("No team bot could take it, so the host {host_bot} does it."),
            },
        }),
        ("mention", _) => out.push(format!("You asked for {bot}.")),
        ("skills", Some(words)) => out.push(format!("Picked {bot}: matches {words}.")),
        ("skills", None) => out.push(format!("Picked {bot}: its words fit best.")),
        ("profile", Some(words)) => {
            out.push(format!("Picked {bot}: its description matches {words}."));
        }
        ("profile", None) => out.push(format!("Picked {bot}: its description fits.")),
        ("plan", _) => out.push(format!("Picked {bot}: the host suggested it.")),
        ("host_pick", _) => out.push(format!("Picked {bot}: the host chose it.")),
        ("least_busy", _) => out.push(format!("{bot} was the least busy.")),
        ("round_robin", _) => out.push(format!("It was {bot}'s turn.")),
        ("least_bad", _) => out.push(format!(
            "Every bot that fits is resting. {bot} is back first."
        )),
        ("jev", _) => {
            let p = route.jev.as_ref().map_or(route.confidence, |j| j.p);
            out.push(format!("Picked {bot}: JEV was {} sure.", percent(p)));
            match route.baseline.as_deref() {
                Some("host") => out.push("Word rules found nobody.".to_string()),
                Some(other) if other != worker => {
                    out.push(format!("Word rules would have picked {}.", at(other)));
                }
                _ => {}
            }
        }
        _ => out.push(format!("Picked {bot}.")),
    }
    if source != "jev" {
        out.extend(route.jev.as_ref().and_then(|jev| jev_part(jev, &at)));
    }
    let tried: Vec<String> = route
        .candidates
        .iter()
        .filter(|c| c.reason == TRIED)
        .map(|c| at(&c.slug))
        .collect();
    if !tried.is_empty() {
        out.push(format!(
            "Moved from {}, which gave no answer.",
            tried.join(", ")
        ));
    }
    let flags = route.flags.iter().map(String::as_str);
    let flags = flags.filter(|f| *f != "rerouted" || tried.is_empty());
    out.extend(flags.filter_map(flag).map(String::from));
    out.join(" ")
}

/// How the router marks a bot that had this part before.
const TRIED: &str = "already tried";
/// From here on the words of a bot fit a request; see `GATE` in `worker_router/words.rs`.
const FIT_MIN: f64 = 0.3;

/// The bots the owner named and why each cannot work, when the host answers instead. The router
/// keeps them only in its log line: `@pixel: bot is paused, @tok: not on the team, so @jeo answers`.
fn asked_away(route: &RouteReason) -> Vec<(&str, &str)> {
    let named = route
        .detail
        .strip_prefix('@')
        .filter(|_| route.source == "fallback_host");
    let Some((named, _)) = named.and_then(|rest| rest.rsplit_once(", so @")) else {
        return Vec::new();
    };
    named
        .split(", @")
        .filter_map(|one| one.split_once(": "))
        .collect()
}

/// The bot whose words fit best, when it could not take the work.
fn best_away(route: &RouteReason) -> Option<&WorkerScore> {
    let best = route
        .candidates
        .iter()
        .reduce(|top, c| if c.score > top.score { c } else { top })?;
    (best.score >= FIT_MIN && !best.eligible && best.reason != TRIED).then_some(best)
}

fn jev_part(jev: &JevRouteEvidence, at: &dyn Fn(&str) -> String) -> Option<String> {
    let p = percent(jev.p);
    let pick = jev.pick.as_deref().filter(|p| *p != "none").map(at);
    Some(match (jev.note.as_str(), pick) {
        ("agreed", _) => format!("JEV agreed ({p})."),
        ("outvoted", Some(pick)) => format!("JEV preferred {pick} ({p}), which was not enough."),
        ("outvoted", None) => format!("JEV found that nobody fits ({p}), which was not enough."),
        ("unsure", _) => "JEV was not sure.".to_string(),
        ("not_available", Some(pick)) => {
            format!("JEV preferred {pick}, but it cannot take work now.")
        }
        ("watched", Some(pick)) => format!("JEV only watched. It would have picked {pick}."),
        ("unavailable", _) => "JEV did not answer, so word rules decided.".to_string(),
        _ => return None,
    })
}

fn flag(flag: &str) -> Option<&'static str> {
    Some(match flag {
        "rerouted" => "Another bot had it first.",
        "coding_as_text" => "It may not change files, so it answers in text.",
        "panic" => "Too many bots are resting, so rests were ignored.",
        "unknown_suggestion" => "The host named a bot that is not on the team.",
        "nobody" => "No bot may take it right now.",
        _ => return None,
    })
}

/// Why the host answers itself, passes the request on or plans team work.
pub(super) fn gate(gate: &GateDecision) -> String {
    let why = match gate.source.as_str() {
        "explicit" => "You started the team yourself.",
        "mention" => "You named a bot.",
        "small_talk" => "Small talk stays with the host.",
        "list" => "Every line of your list becomes one part.",
        "several_jobs" => "There is more than one job in it.",
        "one_job" => "It is one job.",
        "rule" => "One of your rules fits.",
        "nobody_matches" => "No bot on the team fits, so the host does it.",
        "jev" => "JEV found one job only.",
        "may_change_files" => "Files may have to change, so the host plans it first.",
        "limit" => "Too many runs are open, so the host answers alone.",
        _ => "",
    };
    format!("{why} {}", gate_parts(gate)).trim().to_string()
}

/// How sure JEV was that there is more than one job; empty when it was not asked.
pub(super) fn gate_parts(gate: &GateDecision) -> String {
    gate.parts.map_or(String::new(), |p| {
        format!("JEV: {} sure that these are several jobs.", percent(p))
    })
}

/// How well the words of a bot fit one request.
pub(super) fn fit(c: &WorkerScore) -> String {
    if c.score > 0.0 {
        percent(c.score)
    } else {
        "-".to_string()
    }
}

pub(super) fn jev_mode(mode: JevRuntimeMode) -> &'static str {
    match mode {
        JevRuntimeMode::Off => "off",
        JevRuntimeMode::Shadow => "watch",
        JevRuntimeMode::Advisory => "assist",
        JevRuntimeMode::Enforce => "strict",
    }
}

/// `log` holds what earlier commands and the Web UI stored; this process has asked nothing yet.
pub(super) fn jev_status(jev: &TeamJevStatus, log: &TeamRouteReport) -> String {
    let mut out = match (jev.mode, jev.effective) {
        (_, JevRuntimeMode::Off) => return "off, word rules are used".to_string(),
        (JevRuntimeMode::Enforce, JevRuntimeMode::Advisory) => {
            "strict (works like assist until this JEV model is calibrated)".to_string()
        }
        (mode, _) => jev_mode(mode).to_string(),
    };
    let (asked, silent, days) = (log.decisions, log.unavailable, log.days);
    out.push_str(&match (jev.reachable, jev.latency_ms) {
        (Some(true), Some(ms)) => format!(", working, {ms} ms"),
        (Some(true), None) => ", working".to_string(),
        (Some(false), _) => ", not reachable, so word rules are used".to_string(),
        (None, _) if asked == 0 => format!(", not asked in the last {days} days"),
        (None, _) if silent == 0 => format!(", asked {asked}x in the last {days} days"),
        (None, _) => {
            format!(", asked {asked}x in the last {days} days, {silent}x without an answer")
        }
    });
    out
}

/// What to do when the bots find no AI, by the reasons they are listed with.
pub(super) fn ai_help<'a>(
    orch: &BotOrchestrator,
    reasons: impl IntoIterator<Item = &'a str>,
) -> Option<String> {
    let reason = reasons
        .into_iter()
        .find(|r| [NO_AI, NOT_ROUTED].contains(r))?;
    Some(match orch.unused_ai().filter(|_| reason == NOT_ROUTED) {
        Some(name) => format!(
            "{name} is connected, but the router does not use it: jbs provider select {name}"
        ),
        None => "none connected, so no bot can answer yet: jbs login".to_string(),
    })
}

/// What a member can do right now.
pub(super) fn member_status(seen: &TeamWorkerOverview) -> String {
    let left = seen.health.as_ref().and_then(|h| {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
        let secs = h.until? - i64::try_from(now.as_secs()).ok()?;
        (secs > 0).then(|| match secs {
            0..=90 => format!(", {secs} s left"),
            _ => format!(", {} min left", secs.div_euclid(60) + 1),
        })
    });
    let resting = seen.health.as_ref().is_some_and(|h| {
        matches!(h.state, WorkerState::Resting | WorkerState::Cooling) && !seen.eligible
    });
    match left {
        Some(left) if resting => format!("{}{left}", one_line(&seen.reason)),
        _ => one_line(&seen.reason),
    }
}

/// `waiting`: the open runs that only the owner can move, see `waiting_runs`.
pub(super) fn run_state(run: &DelegationRun, waiting: &[String]) -> &'static str {
    match run.state {
        state if !state.is_terminal() && waiting.contains(&run.id) => "waiting for you",
        DelegationState::Planning => "planning",
        DelegationState::AwaitingApproval => "waiting for you",
        DelegationState::Running => "working",
        DelegationState::Synthesizing => "writing the answer",
        DelegationState::Done if run.partial => "partly done",
        DelegationState::Done => "done",
        DelegationState::Failed => "not finished",
        DelegationState::Cancelled => "cancelled",
    }
}

pub(super) fn item_state(state: &str) -> &str {
    match state {
        "queued" => "in line",
        "running" => "working",
        "needs_confirm" => "needs your OK",
        "needs_owner" => "needs your answer",
        "failed" => "not finished",
        other => other,
    }
}

pub(super) fn checks(acceptance: Acceptance) -> &'static str {
    match acceptance {
        Acceptance::Holds => "passed",
        Acceptance::DoesNotHold => "not passed",
        Acceptance::Unverified => "not checked",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn candidate(slug: &str, score: f64, reason: &str) -> WorkerScore {
        WorkerScore {
            slug: slug.into(),
            score,
            eligible: reason == "ready",
            reason: reason.into(),
        }
    }

    #[test]
    fn a_list_of_bots_is_never_broken_inside_a_name() {
        let bots = ["제오 (@jeo)", "Jaekkak (@jaekkak)", "Memo (@memo)"].map(String::from);
        let one = "On the team: 제오 (@jeo), Jaekkak (@jaekkak), Memo (@memo)";
        assert_eq!(bot_line("On the team:", &bots, 0), one);
        assert_eq!(bot_line("On the team:", &bots, 80), one);
        for columns in [30, 44, 45, 60] {
            let text = bot_line("On the team:", &bots, columns);
            let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
            assert_eq!(words, one, "nothing is lost");
            for line in text.lines() {
                assert!(
                    Span::raw(line).width() <= columns.into(),
                    "{columns}: {text}"
                );
                assert!(!line.ends_with(')') || line.ends_with("(@memo)"), "{text}");
            }
        }
        assert_eq!(bot_line("On the team:", &bots, 45).lines().count(), 2);
    }

    #[test]
    fn jev_that_was_asked_before_is_not_called_unasked() {
        let mut jev = TeamJevStatus {
            mode: JevRuntimeMode::Advisory,
            effective: JevRuntimeMode::Advisory,
            reachable: None,
            tier: None,
            latency_ms: None,
            busy: false,
            shed_count: 0,
            unreachable_count: 0,
        };
        let mut log = TeamRouteReport {
            days: 30,
            ..TeamRouteReport::default()
        };
        let said = jev_status(&jev, &log);
        assert_eq!(said, "assist, not asked in the last 30 days");
        log.decisions = 12;
        let said = jev_status(&jev, &log);
        assert_eq!(said, "assist, asked 12x in the last 30 days");
        log.unavailable = 3;
        let said = jev_status(&jev, &log);
        assert!(said.ends_with(", 3x without an answer"), "{said}");
        (jev.reachable, jev.latency_ms) = (Some(true), Some(41));
        assert_eq!(jev_status(&jev, &log), "assist, working, 41 ms");
    }

    fn to_host(detail: &str, candidates: Vec<WorkerScore>) -> RouteReason {
        RouteReason {
            source: "fallback_host".into(),
            detail: detail.into(),
            candidates,
            ..RouteReason::default()
        }
    }

    #[test]
    fn the_host_says_why_no_bot_took_it() {
        let nobody = to_host(
            "no worker matches, so @jeo answers",
            vec![candidate("tok", 0.0, "ready")],
        );
        assert_eq!(
            why(&nobody, "jeo", "jeo"),
            "No bot on the team fits, so the host @jeo does it."
        );
        let away = to_host(
            "no worker matches, so @jeo answers",
            vec![
                candidate("tok", 0.0, "ready"),
                candidate("pixel", 0.5, "bot is paused"),
            ],
        );
        assert_eq!(
            why(&away, "jeo", "jeo"),
            "@pixel fits best, but it cannot take work now (bot is paused), so the host @jeo does it."
        );
        let mut asked = to_host(
            "@pixel: bot is paused, so @jeo answers",
            vec![candidate("pixel", 0.5, "bot is paused")],
        );
        asked.flags.push("rerouted".into());
        assert_eq!(
            why(&asked, "jeo", "jeo"),
            "You asked for @pixel, but it cannot take work now (bot is paused), so the host @jeo \
             does it."
        );
    }

    #[test]
    fn every_bot_the_owner_named_keeps_its_own_reason() {
        let two = to_host(
            "@nubi: its login had trouble, waiting a little, @tok: switched off in the team, so \
             @jeo answers",
            Vec::new(),
        );
        assert_eq!(
            why(&two, "jeo", "jeo"),
            "You asked for @nubi (its login had trouble, waiting a little) and @tok (switched off \
             in the team), but they cannot take work now, so the host @jeo does it."
        );
        let three = to_host(
            "@nubi: bot is paused, @tok: not on the team, @memo: busy, so @jeo answers",
            Vec::new(),
        );
        assert_eq!(
            why(&three, "jeo", "jeo"),
            "You asked for @nubi (bot is paused), @tok (not on the team) and @memo (busy), but \
             they cannot take work now, so the host @jeo does it."
        );
    }

    #[test]
    fn a_moved_part_names_the_bots_that_had_it() {
        let moved = RouteReason {
            source: "skills".into(),
            detail: "@tok matches 'mail'".into(),
            candidates: vec![
                candidate("tok", 0.5, "ready"),
                candidate("nubi", 0.7, "already tried"),
            ],
            flags: vec!["rerouted".into()],
            ..RouteReason::default()
        };
        assert_eq!(
            why(&moved, "tok", "jeo"),
            "Picked @tok: matches 'mail'. Moved from @nubi, which gave no answer."
        );
    }
}
