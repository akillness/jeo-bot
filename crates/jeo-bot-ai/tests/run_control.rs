//! A cancelled or timed out CLI run leaves no process behind.
#![cfg(unix)]

use jeo_bot_ai::{
    AgentBinaryOverrides, AgentLoginManager, AiError, AiRouter, CancelToken, ChatRequest,
    CliCodingRequest, ProviderKind, RunControl,
};
use jeo_bot_types::{CliAgentKind, ThinkingLevel};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

struct FakeCli {
    dir: PathBuf,
    bin: String,
}

impl FakeCli {
    /// A CLI that starts a child which ignores SIGTERM, writes both PIDs, and then hangs.
    fn hanging(name: &str) -> Self {
        Self::with_child(name, "(trap '' TERM; exec sleep 147) &")
    }

    /// A CLI that runs `start_child`, writes both PIDs, and then hangs.
    fn with_child(name: &str, start_child: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "jeo-bot-run-control-{name}-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let bin = dir.join("agent");
        let pids = dir.join("pids");
        fs::write(
            &bin,
            format!(
                "#!/bin/sh\n{start_child}\necho \"$$ $!\" > '{0}.tmp'\nmv '{0}.tmp' '{0}'\nwait\n",
                pids.display()
            ),
        )
        .unwrap();
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
        Self {
            bin: bin.to_string_lossy().into_owned(),
            dir,
        }
    }

    fn pids(&self) -> Vec<String> {
        let end = Instant::now() + Duration::from_secs(60);
        loop {
            if let Ok(raw) = fs::read_to_string(self.dir.join("pids")) {
                return raw.split_whitespace().map(str::to_string).collect();
            }
            assert!(Instant::now() < end, "the fake CLI did not start");
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn manager(&self, agent: CliAgentKind) -> AgentLoginManager {
        AgentLoginManager::new(AgentBinaryOverrides::default().with_bin(agent, &self.bin))
    }

    fn assert_no_process_left(&self) {
        for pid in self.pids() {
            // The group got SIGKILL; init may need a moment to reap the grandchild.
            let end = Instant::now() + Duration::from_secs(30);
            while is_alive(&pid) {
                assert!(Instant::now() < end, "process {pid} is still running");
                thread::sleep(Duration::from_millis(20));
            }
        }
    }
}

impl Drop for FakeCli {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn is_alive(pid: &str) -> bool {
    Command::new("/bin/kill")
        .args(["-0", pid])
        .output()
        .is_ok_and(|o| o.status.success())
}

fn coding_request(workspace: &Path, control: RunControl) -> CliCodingRequest {
    CliCodingRequest {
        model: None,
        workspace: workspace.to_path_buf(),
        system_prompt: String::new(),
        user_prompt: "fix it".into(),
        thinking: ThinkingLevel::Auto,
        timeout_secs: 600,
        claude_config_dir: None,
        profile_dir: None,
        control,
    }
}

/// Run `call` on a thread, cancel it once the CLI is up, and return how long it took to stop.
fn cancel_when_running<T: Send + 'static>(
    cli: &FakeCli,
    token: &CancelToken,
    call: impl FnOnce() -> Result<T, AiError> + Send + 'static,
) -> (Duration, Option<AiError>) {
    let run = thread::spawn(call);
    cli.pids();
    let start = Instant::now();
    token.cancel();
    let err = run.join().unwrap().err();
    (start.elapsed(), err)
}

#[test]
fn cancel_stops_every_chat_adapter_and_its_process_group() {
    for agent in [
        CliAgentKind::Agy,
        CliAgentKind::Codex,
        CliAgentKind::Jeo,
        CliAgentKind::Gemini,
        CliAgentKind::Pi,
    ] {
        let cli = FakeCli::hanging(agent.as_str());
        let token = CancelToken::new();
        let req = ChatRequest {
            user_prompt: "hello".into(),
            timeout_secs: Some(600),
            control: RunControl::new(token.clone(), None),
            ..ChatRequest::default()
        };
        let mgr = cli.manager(agent);
        let (took, err) = cancel_when_running(&cli, &token, move || mgr.execute_chat(agent, &req));
        assert!(
            matches!(err, Some(AiError::Cancelled { .. })),
            "{agent}: {err:?}"
        );
        assert!(took < Duration::from_secs(30), "{agent}: {took:?}");
        cli.assert_no_process_left();
    }

    let cli = FakeCli::hanging("claude-chat");
    let token = CancelToken::new();
    let req = ChatRequest {
        user_prompt: "hello".into(),
        provider: Some(ProviderKind::ClaudeCli),
        timeout_secs: Some(600),
        control: RunControl::new(token.clone(), None),
        ..ChatRequest::default()
    };
    let ai = AiRouter::with_claude_bin(&cli.bin);
    let (took, err) = cancel_when_running(&cli, &token, move || ai.complete(&req));
    assert!(matches!(err, Some(AiError::Cancelled { .. })), "{err:?}");
    assert!(took < Duration::from_secs(30), "{took:?}");
    cli.assert_no_process_left();
}

#[test]
fn cancel_stops_every_coding_adapter_and_its_process_group() {
    for agent in [
        CliAgentKind::Agy,
        CliAgentKind::Claude,
        CliAgentKind::Codex,
        CliAgentKind::Jeo,
        CliAgentKind::Gemini,
        CliAgentKind::OpenCode,
        CliAgentKind::Pi,
    ] {
        let cli = FakeCli::hanging(agent.as_str());
        let token = CancelToken::new();
        let req = coding_request(&cli.dir, RunControl::new(token.clone(), None));
        let mgr = cli.manager(agent);
        let (took, err) =
            cancel_when_running(&cli, &token, move || mgr.execute_coding(agent, &req));
        assert!(
            matches!(err, Some(AiError::Cancelled { .. })),
            "{agent}: {err:?}"
        );
        assert!(took < Duration::from_secs(30), "{agent}: {took:?}");
        cli.assert_no_process_left();
    }
}

#[test]
fn run_deadline_is_shorter_than_the_call_timeout() {
    let cli = FakeCli::hanging("deadline");
    // Long enough for the fake CLI to start on a busy machine.
    let control = RunControl::new(
        CancelToken::new(),
        Some(Instant::now() + Duration::from_secs(3)),
    );
    let start = Instant::now();
    let err = cli
        .manager(CliAgentKind::Pi)
        .execute_coding(CliAgentKind::Pi, &coding_request(&cli.dir, control))
        .unwrap_err();
    assert!(matches!(err, AiError::Timeout { .. }), "{err}");
    assert!(start.elapsed() < Duration::from_secs(30));
    cli.assert_no_process_left();
}

#[test]
fn a_run_cancelled_before_it_starts_spawns_nothing() {
    let cli = FakeCli::hanging("early");
    let token = CancelToken::new();
    token.cancel();
    let err = cli
        .manager(CliAgentKind::Pi)
        .execute_coding(
            CliAgentKind::Pi,
            &coding_request(&cli.dir, RunControl::new(token, None)),
        )
        .unwrap_err();
    assert!(matches!(err, AiError::Cancelled { .. }), "{err}");
    thread::sleep(Duration::from_millis(100));
    assert!(!cli.dir.join("pids").exists());
}

#[test]
fn cancel_also_stops_a_tool_process_that_left_the_process_group() {
    // Agents start shell commands in a group or session of their own.
    let cli = FakeCli::with_child("own-group", "set -m; sleep 147 & set +m");
    let token = CancelToken::new();
    let req = coding_request(&cli.dir, RunControl::new(token.clone(), None));
    let mgr = cli.manager(CliAgentKind::Pi);
    let (_, err) = cancel_when_running(&cli, &token, move || {
        mgr.execute_coding(CliAgentKind::Pi, &req)
    });
    assert!(matches!(err, Some(AiError::Cancelled { .. })), "{err:?}");
    cli.assert_no_process_left();
}
