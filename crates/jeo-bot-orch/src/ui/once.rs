//! One tap, one message. When the connection is cut just after a message arrived, the browser sends
//! the same request once more by itself, and two bots would work on it. So the page gives every message
//! an id of its own, and a request with an id that is known gets the answer of the first one.

use super::reader::UiStream;
use super::UiAuthKind;
use jeo_bot_policy::sha256_hex;
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

const HEADER: &str = "x-jeo-once";
const KEPT_FOR: Duration = Duration::from_secs(10 * 60);
const MOST_KEPT: usize = 100;
const LONGEST_WAIT: Duration = Duration::from_secs(60);

pub(super) struct Answer {
    pub(super) status: u16,
    pub(super) reason: String,
    pub(super) body: Vec<u8>,
}

struct Seen {
    since: Instant,
    /// `None` while the first request is still being worked on.
    answer: Option<Arc<Answer>>,
}

#[derive(Default)]
pub(crate) struct Once {
    seen: Mutex<BTreeMap<String, Seen>>,
    answered: Condvar,
}

pub(super) enum Turn<'a> {
    /// Nobody asked this before. The answer is kept when this is dropped.
    First(#[allow(dead_code)] FirstTurn<'a>),
    Again(Arc<Answer>),
    /// The first request got no answer, or none in time. Nobody can say whether the message is there.
    Unknown,
}

pub(super) struct FirstTurn<'a> {
    once: &'a Once,
    stream: &'a UiStream<'a>,
    key: String,
}

/// The id of a request that makes something new, together with who sends it and where to.
pub(super) fn key(
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    who: &UiAuthKind,
) -> Option<String> {
    let rest = path.strip_prefix("/api/ui/")?;
    let makes_new = matches!(rest, "tasks" | "code" | "team/run" | "sessions" | "rooms")
        || (rest.starts_with("rooms/") && rest.ends_with("/post"))
        || (rest.starts_with("sessions/") && rest.ends_with("/dispatch"));
    let id = headers.get(HEADER)?;
    if method != "POST" || !makes_new || id.is_empty() || id.len() > 64 {
        return None;
    }
    let who = match who {
        UiAuthKind::Bearer => "",
        UiAuthKind::Cookie(session) => session,
        UiAuthKind::Device(device) => &device.id,
    };
    Some(sha256_hex(format!("{who}\n{path}\n{id}").as_bytes()))
}

impl Once {
    fn lock(&self) -> MutexGuard<'_, BTreeMap<String, Seen>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(super) fn turn<'a>(&'a self, key: String, stream: &'a UiStream<'a>) -> Turn<'a> {
        let mut seen = self.lock();
        seen.retain(|_, s| s.answer.is_none() || s.since.elapsed() < KEPT_FOR);
        if !seen.contains_key(&key) {
            if seen.len() >= MOST_KEPT {
                let answered = seen.iter().filter(|(_, s)| s.answer.is_some());
                let oldest = answered.min_by_key(|(_, s)| s.since);
                if let Some(oldest) = oldest.map(|(k, _)| k.clone()) {
                    seen.remove(&oldest);
                }
            }
            let new = Seen {
                since: Instant::now(),
                answer: None,
            };
            seen.insert(key.clone(), new);
            stream.keep_answer();
            return Turn::First(FirstTurn {
                once: self,
                stream,
                key,
            });
        }
        let working =
            |seen: &mut BTreeMap<String, Seen>| seen.get(&key).is_some_and(|s| s.answer.is_none());
        let (seen, _) = self
            .answered
            .wait_timeout_while(seen, LONGEST_WAIT, working)
            .unwrap_or_else(|e| e.into_inner());
        match seen.get(&key).and_then(|s| s.answer.clone()) {
            Some(answer) => Turn::Again(answer),
            None => Turn::Unknown,
        }
    }
}

impl Drop for FirstTurn<'_> {
    fn drop(&mut self) {
        let mut seen = self.once.lock();
        match self.stream.take_answer() {
            Some(answer) => {
                if let Some(s) = seen.get_mut(&self.key) {
                    s.answer = Some(Arc::new(answer));
                }
            }
            None => {
                seen.remove(&self.key);
            }
        }
        self.once.answered.notify_all();
    }
}
