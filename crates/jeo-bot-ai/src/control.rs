//! Stopping a running provider call: owner cancellation and the per-ask deadline.
//!
//! A [`CancelToken`] is made by whoever starts a run (the task executor, a room turn, the
//! team coordinator) and travels inside `AskOptions` -> `ChatRequest` / `CliCodingRequest`
//! down to the code that waits for the provider:
//!
//! * CLI agents: the wait loop polls the token, stops the whole process group and reaps the
//!   child before it returns, so a cancelled run has no process left when the caller gets
//!   [`AiError::Cancelled`].
//! * HTTP providers: the request runs on a helper thread, and the caller stops waiting as
//!   soon as the token is set. `ureq` cannot interrupt a blocked read, so the helper thread
//!   ends at its next read or at the request timeout. Its result is dropped.

use crate::{map_ureq_err, scrub_key, AiError};
use jeo_bot_policy::redact_secrets;
use std::io::Read;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::thread;
use std::time::{Duration, Instant};

const HTTP_POLL_INTERVAL: Duration = Duration::from_millis(25);
const MAX_HTTP_BODY_BYTES: usize = 32 * 1024 * 1024;

/// A flag that stops a run. Clones share the flag, and it cannot be reset.
#[derive(Debug, Clone, Default)]
pub struct CancelToken {
    flag: Arc<AtomicBool>,
    /// CLI agents that run under this token or a token made from it.
    agents: Arc<AtomicUsize>,
    parents: Arc<[CancelToken]>,
}

/// Counts one agent process for a token and all its parents, until it is dropped.
pub(crate) struct AgentCount<'a>(&'a CancelToken);

impl Drop for AgentCount<'_> {
    fn drop(&mut self) {
        self.0.count_agents(|n| n.fetch_sub(1, Ordering::SeqCst));
    }
}

impl CancelToken {
    pub fn new() -> Self {
        Self::default()
    }

    /// A token that is cancelled together with `self`, but can also be cancelled alone.
    ///
    /// Give every run of a group its own child: cancelling the group stops them all, and
    /// cancelling one run leaves its siblings alone.
    pub fn child(&self) -> Self {
        Self {
            parents: Arc::new([self.clone()]),
            ..Self::default()
        }
    }

    /// A token that is cancelled together with `self` or with `other`, for a run that two
    /// sides may stop: its own caller, and the host that is shutting down.
    pub fn or(&self, other: &Self) -> Self {
        Self {
            parents: Arc::new([self.clone(), other.clone()]),
            ..Self::default()
        }
    }

    /// Ask the run to stop. Returns at once; the run itself reports when it has stopped.
    pub fn cancel(&self) {
        self.flag.store(true, Ordering::SeqCst);
    }

    pub fn is_cancelled(&self) -> bool {
        self.flag.load(Ordering::SeqCst) || self.parents.iter().any(Self::is_cancelled)
    }

    /// Whether an agent process still runs under this token. After [`Self::cancel`], a host
    /// that is about to exit waits until there is none.
    pub fn has_agents(&self) -> bool {
        self.agents.load(Ordering::SeqCst) > 0
    }

    pub(crate) fn agent_started(&self) -> AgentCount<'_> {
        self.count_agents(|n| n.fetch_add(1, Ordering::SeqCst));
        AgentCount(self)
    }

    fn count_agents(&self, change: fn(&AtomicUsize) -> usize) {
        change(&self.agents);
        for parent in self.parents.iter() {
            parent.count_agents(change);
        }
    }
}

/// What may end a provider call before it finishes: a cancel token and a deadline that
/// covers every attempt of the call (router hops, account failover, CLI flag retries).
#[derive(Debug, Clone, Default)]
pub struct RunControl {
    pub cancel: CancelToken,
    pub deadline: Option<Instant>,
}

impl RunControl {
    pub fn new(cancel: CancelToken, deadline: Option<Instant>) -> Self {
        Self { cancel, deadline }
    }

    /// Time left until the deadline; `None` when there is no deadline.
    pub fn remaining(&self) -> Option<Duration> {
        self.deadline
            .map(|d| d.saturating_duration_since(Instant::now()))
    }

    /// `timeout`, shortened to the time that is left.
    pub fn clamp(&self, timeout: Duration) -> Duration {
        self.remaining().map_or(timeout, |left| left.min(timeout))
    }

    /// `timeout_secs`, shortened to the time that is left (at least one second).
    pub fn clamp_secs(&self, timeout_secs: u64) -> u64 {
        self.remaining().map_or(timeout_secs, |left| {
            timeout_secs.min(ceil_secs(left)).max(1)
        })
    }

    /// Fail when the run was cancelled or its deadline has passed.
    pub fn check(&self, provider: &'static str) -> Result<(), AiError> {
        if self.cancel.is_cancelled() {
            return Err(AiError::Cancelled { provider });
        }
        if self.remaining().is_some_and(|left| left.is_zero()) {
            return Err(AiError::Timeout {
                provider,
                timeout_secs: 0,
            });
        }
        Ok(())
    }
}

/// Limits of one provider call.
#[derive(Clone, Copy)]
pub(crate) struct RunLimits<'a> {
    pub timeout: Duration,
    pub control: &'a RunControl,
}

impl<'a> RunLimits<'a> {
    pub fn new(timeout_secs: u64, control: &'a RunControl) -> Self {
        Self {
            timeout: control.clamp(Duration::from_secs(timeout_secs)),
            control,
        }
    }

    pub fn timeout_secs(&self) -> u64 {
        ceil_secs(self.timeout)
    }
}

fn ceil_secs(d: Duration) -> u64 {
    d.as_secs() + u64::from(d.subsec_nanos() > 0)
}

/// Send a JSON request and parse the JSON answer, giving up when `limits` say so.
pub(crate) fn send_json_controlled(
    provider: &'static str,
    request: ureq::Request,
    body: serde_json::Value,
    key: Option<&str>,
    limits: RunLimits<'_>,
) -> Result<serde_json::Value, AiError> {
    let control = limits.control;
    control.check(provider)?;
    let deadline = Instant::now() + limits.timeout;
    let timeout_secs = limits.timeout_secs();
    let (tx, rx) = mpsc::channel();
    let cancel = control.cancel.clone();
    let owned_key = key.map(str::to_string);
    thread::spawn(move || {
        let out = send_json_blocking(
            provider,
            request,
            body,
            owned_key.as_deref(),
            timeout_secs,
            &cancel,
        );
        let _ = tx.send(out);
    });
    loop {
        match rx.recv_timeout(HTTP_POLL_INTERVAL) {
            Ok(out) => return out,
            Err(mpsc::RecvTimeoutError::Timeout) => {
                if control.cancel.is_cancelled() {
                    return Err(AiError::Cancelled { provider });
                }
                if Instant::now() >= deadline {
                    return Err(AiError::Timeout {
                        provider,
                        timeout_secs,
                    });
                }
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                return Err(AiError::Http {
                    provider,
                    message: "the request thread ended without an answer".to_string(),
                })
            }
        }
    }
}

fn send_json_blocking(
    provider: &'static str,
    request: ureq::Request,
    body: serde_json::Value,
    key: Option<&str>,
    timeout_secs: u64,
    cancel: &CancelToken,
) -> Result<serde_json::Value, AiError> {
    let bad_response = |raw: String| AiError::BadResponse {
        provider,
        message: redact_secrets(&match key {
            Some(k) => scrub_key(&raw, k),
            None => raw,
        })
        .text,
    };
    let resp = jeo_bot_types::http_call(|| request.send_json(body))
        .map_err(|e| map_ureq_err(provider, e, key, Some(timeout_secs)))?;
    let mut reader = resp.into_reader();
    let mut bytes = Vec::new();
    let mut chunk = [0u8; 16 * 1024];
    loop {
        if cancel.is_cancelled() {
            return Err(AiError::Cancelled { provider });
        }
        match reader.read(&mut chunk) {
            Ok(0) => break,
            Ok(n) => {
                bytes.extend_from_slice(&chunk[..n]);
                if bytes.len() > MAX_HTTP_BODY_BYTES {
                    return Err(bad_response(format!(
                        "response body is larger than {MAX_HTTP_BODY_BYTES} bytes"
                    )));
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(e) if e.kind() == std::io::ErrorKind::TimedOut => {
                return Err(AiError::Timeout {
                    provider,
                    timeout_secs,
                })
            }
            Err(e) => return Err(bad_response(e.to_string())),
        }
    }
    serde_json::from_slice(&bytes).map_err(|e| bad_response(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn a_child_stops_with_its_parent_but_not_the_other_way_round() {
        let group = CancelToken::new();
        let (first, second) = (group.child(), group.child());
        first.cancel();
        assert!(first.is_cancelled());
        assert!(!second.is_cancelled() && !group.is_cancelled());
        let (caller, host) = (CancelToken::new(), CancelToken::new());
        let (one, two) = (caller.or(&host), caller.or(&host));
        host.cancel();
        assert!(one.is_cancelled() && two.is_cancelled() && !caller.is_cancelled());
        assert!(!caller.or(&group).child().is_cancelled());
        group.cancel();
        assert!(second.is_cancelled());
        assert!(caller.or(&group).child().is_cancelled());

        let run = caller.or(&host);
        let counted = run.agent_started();
        assert!(host.has_agents() && caller.has_agents() && !group.has_agents());
        drop(counted);
        assert!(!host.has_agents() && !caller.has_agents());
    }

    #[test]
    fn clones_share_the_flag_and_limits_never_grow() {
        let token = CancelToken::new();
        let control = RunControl::new(
            token.clone(),
            Some(Instant::now() + Duration::from_millis(1500)),
        );
        assert!(control.check("x").is_ok());
        assert_eq!(control.clamp_secs(600), 2);
        assert_eq!(control.clamp_secs(1), 1);
        assert!(control.clamp(Duration::from_secs(600)) <= Duration::from_millis(1500));
        token.cancel();
        assert!(control.cancel.is_cancelled());
        assert!(matches!(
            control.check("x"),
            Err(AiError::Cancelled { provider: "x" })
        ));

        let free = RunControl::default();
        assert_eq!(free.clamp_secs(600), 600);
        let late = RunControl::new(CancelToken::new(), Some(Instant::now()));
        assert!(matches!(late.check("x"), Err(AiError::Timeout { .. })));
    }

    /// A server that accepts and never answers.
    fn silent_server() -> (String, thread::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", listener.local_addr().unwrap());
        let server = thread::spawn(move || {
            if let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0u8; 1024];
                while matches!(stream.read(&mut buf), Ok(n) if n > 0) {}
            }
        });
        (url, server)
    }

    #[test]
    fn http_call_stops_waiting_on_cancel_and_on_deadline() {
        let stops = |cancel_it: bool| {
            let (url, server) = silent_server();
            // The server keeps the line open until this time is over, and the test waits for it.
            let agent = ureq::AgentBuilder::new()
                .timeout(Duration::from_secs(15))
                .build();
            let token = CancelToken::new();
            let deadline = (!cancel_it).then(|| Instant::now() + Duration::from_millis(300));
            let control = RunControl::new(token.clone(), deadline);
            let canceller = thread::spawn(move || {
                thread::sleep(Duration::from_millis(200));
                if cancel_it {
                    token.cancel();
                }
            });
            let start = Instant::now();
            let err = send_json_controlled(
                "openai",
                agent.post(&url),
                serde_json::json!({}),
                None,
                RunLimits::new(600, &control),
            )
            .unwrap_err();
            assert!(start.elapsed() < Duration::from_secs(10), "{err}");
            if cancel_it {
                assert!(matches!(err, AiError::Cancelled { .. }), "{err}");
            } else {
                assert!(matches!(err, AiError::Timeout { .. }), "{err}");
            }
            canceller.join().unwrap();
            server.join().unwrap();
        };
        thread::scope(|both| {
            both.spawn(|| stops(true));
            both.spawn(|| stops(false));
        });
    }
}
