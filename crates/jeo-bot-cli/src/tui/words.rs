//! The words of the terminal page for what JeoBts keeps as a code. They are the same words as on
//! the web page, so that nobody has to learn two names for one thing.

use super::state::TuiLang;
use jeo_bot_types::{DelegationTaskKind, TaskRecord, TaskState};
use std::borrow::Cow;

/// How a task stands. Without `room` a shorter word takes its place.
pub fn state_word(state: TaskState, lang: TuiLang, room: bool) -> &'static str {
    match (state, room) {
        (TaskState::Queued, true) => lang.pick("Waiting in line", "차례를 기다림"),
        (TaskState::Queued, false) => lang.pick("In line", "대기"),
        (TaskState::Running, _) => lang.pick("Working", "작업 중"),
        (TaskState::NeedsConfirm, true) => lang.pick("Waits for you", "확인할 일"),
        (TaskState::NeedsConfirm, false) => lang.pick("For you", "확인할 일"),
        (TaskState::Done, _) => lang.pick("Done", "완료"),
        (TaskState::Failed, _) => lang.pick("Failed", "실패"),
        (TaskState::Cancelled, _) => lang.pick("Stopped", "멈춤"),
    }
}

/// The title of a task. The host's own two tasks of a team run are named after the request, with
/// an English word in front of it.
pub fn title_word(task: &TaskRecord, lang: TuiLang) -> Cow<'_, str> {
    let kind = task.execution_options.delegation.as_ref().map(|d| d.kind);
    let (stored, shown) = match kind {
        Some(DelegationTaskKind::Plan) => ("Plan: ", "계획: "),
        Some(DelegationTaskKind::Synthesis) => ("Summary: ", "요약: "),
        _ => return Cow::from(&task.title),
    };
    match task.title.strip_prefix(stored) {
        Some(request) if lang == TuiLang::Ko => Cow::from(format!("{shown}{request}")),
        _ => Cow::from(&task.title),
    }
}

/// The step that a task is at. A step without a word of its own is shown as it is.
pub fn step_word(step: &str, lang: TuiLang) -> String {
    let word = match (lang, step) {
        (TuiLang::En, "assembling_prompt") => "preparing the request",
        (TuiLang::En, "calling_provider") => "asking the AI",
        (TuiLang::En, "finalizing") => "finishing",
        (TuiLang::En, other) => return other.replace('_', " "),
        (TuiLang::Ko, "queued") => "대기열에 등록",
        (TuiLang::Ko, "started") => "시작",
        (TuiLang::Ko, "running") => "실행 중",
        (TuiLang::Ko, "assembling_prompt") => "요청 준비",
        (TuiLang::Ko, "route_selected" | "routed") => "AI 선택",
        (TuiLang::Ko, "fallback") => "다른 AI로 전환",
        (TuiLang::Ko, "calling_provider") => "AI 호출",
        (TuiLang::Ko, "working") => "작업 중",
        (TuiLang::Ko, "finalizing") => "마무리",
        (TuiLang::Ko, "awaiting_confirm" | "needs_confirm") => "승인 대기",
        (TuiLang::Ko, "confirmed") => "승인됨",
        (TuiLang::Ko, "completed" | "done") => "완료",
        (TuiLang::Ko, "failed") => "실패",
        (TuiLang::Ko, "failure") => "실패 원인",
        (TuiLang::Ko, "cancelled") => "취소됨",
        (TuiLang::Ko, "recovered") => "복구됨",
        (TuiLang::Ko, other) => other,
    };
    word.to_string()
}

/// Whether an AI that JeoBts signs in to can be used.
pub fn agent_word(logged_in: bool, installed: bool, lang: TuiLang) -> &'static str {
    match (logged_in, installed) {
        (true, _) => lang.pick("Connected", "연결됨"),
        (false, true) => lang.pick("Sign-in needed", "로그인 필요"),
        (false, false) => lang.pick("Not installed", "설치 안 됨"),
    }
}

/// The same for an AI with a key or an address of its own.
pub fn provider_word(
    available: bool,
    configured: bool,
    local: bool,
    lang: TuiLang,
) -> &'static str {
    match (available, configured, local) {
        (true, _, _) => lang.pick("Connected", "연결됨"),
        (false, true, _) => lang.pick("Does not answer yet", "아직 응답 없음"),
        (false, false, true) => lang.pick("Not set up", "설정 안 함"),
        (false, false, false) => lang.pick("Needs a key", "키 필요"),
    }
}

/// How far the decisions of JEV count.
pub fn jev_mode_word(mode: &str, lang: TuiLang) -> &str {
    match mode {
        "off" => lang.pick("Off", "꺼짐"),
        "shadow" => lang.pick("Shadow", "관찰만"),
        "advisory" => lang.pick("Advisory", "의견만"),
        "enforce" => lang.pick("Enforce", "적용"),
        other => other,
    }
}
