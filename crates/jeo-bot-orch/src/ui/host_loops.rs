//! Background work of a live `jbs ui`: due schedules, and channel listeners that were running
//! before a restart. Both switches live in `hosting.json` and are off by default. While phone
//! access is on, it also looks now and then whether the address still fits.

use super::*;
use jeo_bot_store::write_private_file;

const TICK: Duration = Duration::from_secs(20);
const LISTENERS_FILE: &str = "listeners.json";

static LISTENERS_LOCK: Mutex<()> = Mutex::new(());

/// Ends soon after `ui_state.shutdown`, unless a job is still running.
pub(super) fn spawn(home: BotHome, ui_state: Arc<UiServerState>) -> Option<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("jbs-host-loops".to_string())
        .spawn(move || {
            if hosting_config(&home).resume_channels {
                resume_listeners(&home, &ui_state);
            }
            let mut last = Instant::now();
            while !ui_state.shutdown.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(250));
                if last.elapsed() < TICK {
                    continue;
                }
                last = Instant::now();
                enqueue_due_schedules(&home, &ui_state);
                phone::look_again(&home, &ui_state, Instant::now());
            }
        })
        .ok()
}

fn hosting_config(home: &BotHome) -> jeo_bot_types::HostingConfigFile {
    home.load_hosting_config()
        .ok()
        .flatten()
        .unwrap_or_default()
}

/// Read the switch every time, so turning it on or off needs no restart.
/// Strictly enqueue-only on `jbs-host-loops`: executes on `ui_state.automation_exec`.
pub(super) fn enqueue_due_schedules(home: &BotHome, ui_state: &Arc<UiServerState>) -> bool {
    if !hosting_config(home).run_schedules {
        return false;
    }
    if ui_state
        .schedule_tick_in_flight
        .swap(true, Ordering::AcqRel)
    {
        return false;
    }
    let home_bg = home.clone();
    let ui_bg = Arc::clone(ui_state);
    let queued = ui_state.automation_exec.try_enqueue(move || {
        struct ResetFlag<'a>(&'a AtomicBool);
        impl Drop for ResetFlag<'_> {
            fn drop(&mut self) {
                self.0.store(false, Ordering::Release);
            }
        }
        let _reset = ResetFlag(&ui_bg.schedule_tick_in_flight);
        let _ = run_due_schedules(&home_bg, &ui_bg);
    });
    if !queued {
        ui_state
            .schedule_tick_in_flight
            .store(false, Ordering::Release);
        return false;
    }
    true
}

/// Synchronous schedule tick helper (used by `AutomationExecutor` workers and tests).
pub(super) fn run_due_schedules(home: &BotHome, ui_state: &UiServerState) -> usize {
    if !hosting_config(home).run_schedules {
        return 0;
    }
    match make_orch(home, ui_state).schedule_tick(&AskOptions::default(), None) {
        Ok(report) => report.ran,
        Err(e) => {
            eprintln!(
                "Schedules: {}",
                sanitize_agent_text(&redact_secrets(&e.to_string()).text)
            );
            0
        }
    }
}

pub(super) fn read_listeners(home: &BotHome) -> BTreeMap<String, u64> {
    std::fs::read(home.root.join(LISTENERS_FILE))
        .ok()
        .and_then(|raw| serde_json::from_slice(&raw).ok())
        .unwrap_or_default()
}

/// Record a listener the owner started (`Some(interval)`) or stopped (`None`).
pub(super) fn remember_listener(home: &BotHome, name: &str, interval_secs: Option<u64>) {
    let _guard = LISTENERS_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    let mut listeners = read_listeners(home);
    let changed = match interval_secs {
        Some(secs) => listeners.insert(name.to_string(), secs) != Some(secs),
        None => listeners.remove(name).is_some(),
    };
    if changed {
        if let Ok(raw) = serde_json::to_vec_pretty(&listeners) {
            let _ = write_private_file(&home.root.join(LISTENERS_FILE), &raw);
        }
    }
}

pub(super) fn resume_listeners(home: &BotHome, ui_state: &UiServerState) {
    for (name, interval_secs) in read_listeners(home) {
        if validate_channel_name(&name).is_err() || !is_valid_channel_poll_interval(interval_secs) {
            continue;
        }
        match start_channel_listener(home, ui_state, &name, interval_secs, false) {
            Ok(_) => eprintln!("Listening to channel '{name}' again."),
            Err((_, _, msg)) => eprintln!(
                "Could not resume channel '{name}': {}",
                sanitize_agent_text(&redact_secrets(&msg).text)
            ),
        }
    }
}
