//! Background in-daemon scheduler ticking Wave 1 automations, legacy schedules,
//! 3-day Waiting check-backs, and worker liveness sweeps with clean graceful shutdown.

use jeo_bot_bots::{AskOptions, BotOrchestrator};
use jeo_bot_store::BotHome;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

pub const DEFAULT_SCHEDULER_TICK_SECS: u64 = 5;

pub struct DaemonScheduler {
    shutdown: Arc<AtomicBool>,
    handle: Option<JoinHandle<()>>,
}

impl DaemonScheduler {
    pub fn start(
        home: BotHome,
        tick_interval: Duration,
        dry_run: bool,
        external_shutdown: Arc<AtomicBool>,
    ) -> Self {
        let local_shutdown = Arc::new(AtomicBool::new(false));
        let stop_local = Arc::clone(&local_shutdown);
        let stop_ext = Arc::clone(&external_shutdown);
        let effective_interval = tick_interval.max(Duration::from_millis(100));

        let handle = thread::Builder::new()
            .name("jeo-daemon-scheduler".to_string())
            .spawn(move || {
                let orch = BotOrchestrator::new(home);
                let ask_opts = AskOptions {
                    dry_run,
                    ..Default::default()
                };
                let mut next_tick = Instant::now();
                loop {
                    if stop_local.load(Ordering::Relaxed) || stop_ext.load(Ordering::Relaxed) {
                        break;
                    }
                    let now = Instant::now();
                    if now >= next_tick {
                        let _ = orch.automation_tick(&ask_opts, None);
                        let _ = orch.schedule_tick(&ask_opts, None);
                        let _ = orch.sweep_waiting_checkbacks(None);
                        let _ = orch.sweep_worker_liveness();
                        next_tick = Instant::now() + effective_interval;
                    }
                    thread::sleep(Duration::from_millis(50));
                }
            })
            .ok();

        Self {
            shutdown: local_shutdown,
            handle,
        }
    }

    pub fn shutdown_and_join(mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for DaemonScheduler {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Relaxed);
        if let Some(h) = self.handle.take() {
            let _ = h.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jeo_bot_bots::AutomationCreateRequest;
    use std::fs;

    #[test]
    fn daemon_scheduler_ticks_and_shuts_down_gracefully() {
        let base = std::env::temp_dir().join(format!(
            "jeo-daemon-sched-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        let home = BotHome::new(base.clone());
        let orch = BotOrchestrator::new(home.clone());
        let rule = orch
            .automation_create(&AutomationCreateRequest {
                bot_slug: "alpha".into(),
                name: "tick-test".into(),
                prompt: "ping".into(),
                cron_expr: None,
                every_ms: Some(1_000),
                precheck_cmd: None,
                precheck_timeout_secs: None,
                on_spec: None,
                once: false,
                by_iso: None,
                for_dur: None,
                item_id: None,
                worktree_id: None,
            })
            .unwrap();

        let ext_stop = Arc::new(AtomicBool::new(false));
        let sched = DaemonScheduler::start(home, Duration::from_millis(120), true, ext_stop);
        thread::sleep(Duration::from_millis(320));
        sched.shutdown_and_join();

        let (after, runs) = orch.automation_show(&rule.id).unwrap();
        assert!(
            after.run_count >= 1,
            "expected scheduler to fire rule at least once"
        );
        assert!(!runs.is_empty());

        let _ = fs::remove_dir_all(&base);
    }
}
