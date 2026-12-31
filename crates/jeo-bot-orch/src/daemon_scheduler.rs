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
        Self::start_with_executor(home, tick_interval, dry_run, external_shutdown, None)
    }

    pub fn start_with_executor(
        home: BotHome,
        tick_interval: Duration,
        dry_run: bool,
        external_shutdown: Arc<AtomicBool>,
        executor: Option<Arc<jeo_bot_bots::TaskExecutor>>,
    ) -> Self {
        let local_shutdown = Arc::new(AtomicBool::new(false));
        let stop_local = Arc::clone(&local_shutdown);
        let stop_ext = Arc::clone(&external_shutdown);
        let effective_interval = tick_interval.max(Duration::from_millis(100));

        let outbox_in_flight = Arc::new(AtomicBool::new(false));
        let look_around_in_flight = Arc::new(AtomicBool::new(false));

        struct InFlightReset(Arc<AtomicBool>);
        impl Drop for InFlightReset {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }

        let handle = thread::Builder::new()
            .name("jeo-daemon-scheduler".to_string())
            .spawn(move || {
                let orch = BotOrchestrator::new(home.clone());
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
                        // Wave 4 Pass 2/3: real webhook sync/drain (H1), nightly Memory Tidy-Up (H11),
                        // and non-blocking offloaded outbox drain + look-around execution (L-N10).
                        let _ = orch.webhook_sync_and_drain_calls(executor.as_deref(), dry_run);
                        let _ = orch.memory_tidy_up_tick_now(dry_run);
                        if outbox_in_flight
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                        {
                            let guard = InFlightReset(Arc::clone(&outbox_in_flight));
                            let home_bg = home.clone();
                            let _ = thread::Builder::new()
                                .name("jeo-outbox-drain".to_string())
                                .spawn(move || {
                                    let _guard = guard;
                                    let bg_orch = BotOrchestrator::new(home_bg);
                                    let _ = bg_orch.drain_connector_outbox(20, dry_run);
                                });
                        }
                        if look_around_in_flight
                            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
                            .is_ok()
                        {
                            let guard = InFlightReset(Arc::clone(&look_around_in_flight));
                            let home_bg = home.clone();
                            let _ = thread::Builder::new()
                                .name("jeo-look-around-tick".to_string())
                                .spawn(move || {
                                    let _guard = guard;
                                    let bg_orch = BotOrchestrator::new(home_bg);
                                    let _ = bg_orch.look_around_tick_now(dry_run);
                                });
                        }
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
        let home_dir = base.join("home");
        fs::create_dir_all(&home_dir).unwrap();
        let home = BotHome::new(home_dir);
        let orch = BotOrchestrator::new(home.clone());
        let ws = base.join("ws");
        fs::create_dir_all(&ws).unwrap();
        orch.create_bot(jeo_bot_bots::CreateBotParams {
            name: "alpha".into(),
            slug: Some("alpha".into()),
            description: None,
            access_mode: jeo_bot_types::AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            template_id: None,
            soul: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
        })
        .unwrap();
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
                chat_target: None,
                results_to: None,
            })
            .unwrap();

        // C1: dry-run scheduler must NOT mutate run_count or record runs
        let dry_stop = Arc::new(AtomicBool::new(false));
        let dry_sched =
            DaemonScheduler::start(home.clone(), Duration::from_millis(120), true, dry_stop);
        thread::sleep(Duration::from_millis(260));
        dry_sched.shutdown_and_join();
        assert_eq!(orch.automation_show(&rule.id).unwrap().0.run_count, 0);

        // Live scheduler fires and records runs, then joins cleanly on shutdown
        let ext_stop = Arc::new(AtomicBool::new(false));
        let sched = DaemonScheduler::start(home, Duration::from_millis(120), false, ext_stop);
        thread::sleep(Duration::from_millis(320));
        sched.shutdown_and_join();

        let (after, runs) = orch.automation_show(&rule.id).unwrap();
        assert!(
            after.run_count >= 1,
            "expected live scheduler to fire rule at least once"
        );
        assert!(!runs.is_empty());

        let _ = fs::remove_dir_all(&base);
    }
}
