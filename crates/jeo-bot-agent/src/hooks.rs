//! Turn lifecycle hooks (`PrePrompt`, `PreTool`, `PostTool`, `PostTurn`, `PostCompact`):
//! `EpisodicTurnHook`, `AutoCompactMemoryHook`, and `SkillOutcomeHook` (strictly separating
//! `SkillFailureKind::Quality` from `SkillFailureKind::Infra`).

use jeo_bot_kg::KgDb;
use jeo_bot_policy::SkillFailureKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TurnHookPhase {
    PrePrompt,
    PreTool,
    PostTool,
    PostTurn,
    PostCompact,
}

pub struct TurnHookEvent<'a> {
    pub phase: TurnHookPhase,
    pub bot_slug: &'a str,
    pub session_id: &'a str,
    pub role: &'a str,
    pub text: &'a str,
    pub selected_skills: &'a [String],
    pub succeeded: bool,
    pub error_text: Option<&'a str>,
    pub latency_ms: u64,
    pub tokens_injected: u32,
    pub tokens_saved: u32,
}

pub trait TurnHook: Send + Sync {
    fn name(&self) -> &'static str;
    /// Hooks are fail-open for telemetry/episodic persistence; errors are swallowed cleanly
    /// at the pipeline boundary so they never disrupt interactive turns.
    fn on_event(&self, kg: &KgDb, event: &TurnHookEvent<'_>);
}

#[derive(Default)]
pub struct HookPipeline {
    hooks: Vec<Box<dyn TurnHook>>,
}

impl HookPipeline {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_defaults() -> Self {
        let mut pipe = Self::new();
        pipe.register(Box::new(EpisodicTurnHook));
        pipe.register(Box::new(SkillOutcomeHook));
        pipe.register(Box::new(AutoCompactMemoryHook));
        pipe
    }

    pub fn register(&mut self, hook: Box<dyn TurnHook>) {
        self.hooks.push(hook);
    }

    pub fn run(&self, kg: &KgDb, event: &TurnHookEvent<'_>) {
        for hook in &self.hooks {
            hook.on_event(kg, event);
        }
    }
}

/// Persists redacted turn text into `kg.db` `episodic_turns` (trigger-only `episodic_fts`).
pub struct EpisodicTurnHook;

impl TurnHook for EpisodicTurnHook {
    fn name(&self) -> &'static str {
        "episodic_turn"
    }

    fn on_event(&self, kg: &KgDb, event: &TurnHookEvent<'_>) {
        if !matches!(event.phase, TurnHookPhase::PostTurn) || event.text.trim().is_empty() {
            return;
        }
        let _ = kg.record_episodic_turn(event.bot_slug, event.session_id, event.role, event.text);
    }
}

/// Classifies an error string strictly as `Infra` (HTTP 429/5xx, timeout, SQLITE_BUSY,
/// circuit open) vs `Quality` so transient outages never penalize healthy skills.
pub fn classify_skill_failure_kind(error_text: &str) -> SkillFailureKind {
    let lower = error_text.to_ascii_lowercase();
    if lower.contains("429")
        || lower.contains("500")
        || lower.contains("502")
        || lower.contains("503")
        || lower.contains("504")
        || lower.contains("timeout")
        || lower.contains("timed out")
        || lower.contains("sqlite_busy")
        || lower.contains("database is locked")
        || lower.contains("circuit open")
        || lower.contains("bulkhead")
        || lower.contains("rate limit")
    {
        SkillFailureKind::Infra
    } else {
        SkillFailureKind::Quality
    }
}

/// Records skill telemetry into `kg.db` `skill_usage_events` and `skill_usage_rollup`.
pub struct SkillOutcomeHook;

impl TurnHook for SkillOutcomeHook {
    fn name(&self) -> &'static str {
        "skill_outcome"
    }

    fn on_event(&self, kg: &KgDb, event: &TurnHookEvent<'_>) {
        if !matches!(event.phase, TurnHookPhase::PostTurn) {
            return;
        }
        let failure_kind = if event.succeeded {
            None
        } else {
            Some(
                event
                    .error_text
                    .map(classify_skill_failure_kind)
                    .unwrap_or(SkillFailureKind::Quality),
            )
        };
        for skill in event.selected_skills {
            let _ = kg.record_skill_outcome(
                event.bot_slug,
                skill,
                event.succeeded,
                failure_kind,
                1.0,
                event.tokens_injected,
                event.tokens_saved,
                event.latency_ms,
            );
        }
    }
}

/// Records compaction episodes into `kg.db` after `memory_compact`.
pub struct AutoCompactMemoryHook;

impl TurnHook for AutoCompactMemoryHook {
    fn name(&self) -> &'static str {
        "auto_compact_memory"
    }

    fn on_event(&self, kg: &KgDb, event: &TurnHookEvent<'_>) {
        if !matches!(event.phase, TurnHookPhase::PostCompact) {
            return;
        }
        let _ = kg.record_episodic_turn(event.bot_slug, event.session_id, "compaction", event.text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_infra_vs_quality_failures_strictly() {
        assert_eq!(
            classify_skill_failure_kind("HTTP 503 Service Unavailable"),
            SkillFailureKind::Infra
        );
        assert_eq!(
            classify_skill_failure_kind("HTTP 429 rate limit exceeded"),
            SkillFailureKind::Infra
        );
        assert_eq!(
            classify_skill_failure_kind("SQLITE_BUSY: database is locked"),
            SkillFailureKind::Infra
        );
        assert_eq!(
            classify_skill_failure_kind("request timed out after 5s"),
            SkillFailureKind::Infra
        );
        assert_eq!(
            classify_skill_failure_kind("output violated rubric constraint"),
            SkillFailureKind::Quality
        );
    }
}
