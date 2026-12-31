//! Phone access through Tailscale, for the page and for `jbs mobile`: how things stand, `start`
//! and `stop`. Only the owner at this computer gets here.
//!
//! `crate::tailscale` knows Tailscale. This file does one job at a time, remembers how the last
//! one ended, and adds what only the server knows.

use super::*;
use crate::tailscale::{close, Ask, Own, PhoneState, PhoneStatus, Tailscale, DOWNLOAD_PAGE};
use jeo_bot_store::write_private_file;
use jeo_bot_types::{HostingConfigFile, PhoneAccess};
use std::sync::MutexGuard;

pub(super) const STATUS: &str = "/api/ui/hosting/phone";
pub(super) const START: &str = "/api/ui/hosting/phone/start";
pub(super) const STOP: &str = "/api/ui/hosting/phone/stop";

/// How long a failure is shown after the last time somebody asked. An open page asks every
/// 3 seconds, so the failure is gone soon after the page was closed.
const FAILURE_KEPT: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Desk {
    /// `start` or `stop` is at work.
    is_busy: bool,
    /// The last known state.
    last: Option<PhoneStatus>,
    /// How the last `start` ended, if only the next one can change that, and when somebody asked
    /// for it.
    failure: Option<(Instant, PhoneStatus)>,
}

/// Phone access of this server.
pub(crate) struct Phone {
    tailscale: Tailscale,
    desk: Mutex<Desk>,
    starter: Mutex<Option<thread::JoinHandle<()>>>,
}

impl Phone {
    pub(super) fn from_env() -> Self {
        Self {
            tailscale: Tailscale::from_env(),
            desk: Mutex::default(),
            starter: Mutex::default(),
        }
    }

    fn desk(&self) -> MutexGuard<'_, Desk> {
        self.desk.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Should the owner look at phone access? From memory; nothing is started for it.
    pub(super) fn needs_look(&self) -> bool {
        let desk = self.desk();
        desk.last.as_ref().is_some_and(|s| s.state.needs_look())
    }

    /// The owner changed something by hand, so what went wrong before does not count any more.
    pub(super) fn forget(&self, config: &HostingConfigFile) {
        let mut desk = self.desk();
        desk.failure = None;
        // A job at work says itself how things stand when it is done.
        if config.phone.is_none() && !desk.is_busy {
            desk.last = None;
        }
    }

    /// The server ends: no command takes much longer now.
    pub(crate) fn end_soon(&self) {
        self.tailscale.end_soon();
    }

    /// Waits for a `start` that is still at work. Without that, an address could stay in Tailscale
    /// that was never saved.
    pub(crate) fn finish(&self) {
        let starter = self
            .starter
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take();
        if let Some(starter) = starter {
            let _ = starter.join();
        }
    }
}

/// While it lives, no other job begins.
pub(super) struct Job(Arc<UiServerState>);

impl Job {
    fn begin(ui_state: &Arc<UiServerState>) -> Result<Self, Refusal> {
        let mut desk = ui_state.phone.desk();
        if desk.is_busy {
            return Err(Refusal::busy());
        }
        desk.is_busy = true;
        desk.failure = None;
        Ok(Self(Arc::clone(ui_state)))
    }
}

impl Drop for Job {
    fn drop(&mut self) {
        self.0.phone.desk().is_busy = false;
    }
}

/// Why a request changes nothing.
pub(super) enum Refusal {
    Store(StoreError),
    Because(u16, Value),
}

impl From<StoreError> for Refusal {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl Refusal {
    fn conflict(error: &str, message: &str) -> Self {
        Self::Because(409, json!({ "error": error, "message": message }))
    }

    fn busy() -> Self {
        Self::conflict(
            "phone_busy",
            "Phone access is being changed right now. Try again in a moment.",
        )
    }

    pub(super) fn not_here() -> Self {
        let message = "Phone access is managed on the computer that runs JeoBts: open the local address there and sign in with the token.";
        let error = json!({ "error": "owner_session_required", "message": message });
        Self::Because(403, error)
    }
}

/// Status code and JSON.
type Answer = Result<(u16, Value), Refusal>;

pub(super) fn write(
    stream: &UiStream,
    answer: Answer,
    server_token: &str,
) -> Result<(), std::io::Error> {
    let (status, payload) = match answer {
        Ok(answer) => answer,
        Err(Refusal::Because(status, error)) => (status, error),
        Err(Refusal::Store(e)) => return hosting::respond_store_error(stream, &e, server_token),
    };
    let reason = match status {
        200 => "OK",
        202 => "Accepted",
        400 => "Bad Request",
        403 => "Forbidden",
        409 => "Conflict",
        _ => "Internal Server Error",
    };
    let body = scrubbed(&payload, server_token).to_string();
    let json = "application/json; charset=utf-8";
    write_ui_bytes(stream, status, reason, json, body.as_bytes(), &[])
}

/// The scrubber cuts off what stands behind the `?` of a link, and without that the page of
/// Tailscale does not know which computer it is about. `crate::tailscale` has checked the link.
pub(super) fn scrubbed(payload: &Value, server_token: &str) -> Value {
    let mut clean = sanitize_and_redact_json(payload, Some(server_token));
    if let Some(link) = payload.get("link") {
        clean["link"] = link.clone();
    }
    clean
}

pub(super) fn answer(
    home: &BotHome,
    ui_state: &Arc<UiServerState>,
    path: &str,
    body: &[u8],
    csrf: Option<String>,
) -> Answer {
    match path {
        START => start(home, ui_state, body),
        STOP => stop(home, ui_state),
        _ => {
            let mut payload = payload(home, current(home, ui_state)?)?;
            if let Some(csrf) = csrf {
                payload["csrf_token"] = json!(csrf);
            }
            Ok((200, payload))
        }
    }
}

fn payload(home: &BotHome, status: PhoneStatus) -> Result<Value, StoreError> {
    let devices = hosting::valid_devices(home)?;
    let mut payload = json!(status);
    payload["devices"] = json!(devices.len());
    payload["newest_device"] = match devices.first() {
        Some(device) => json!({ "id": device.id, "label": device.label }),
        None => Value::Null,
    };
    payload["running_as_service"] = json!(crate::service::is_running_as_service());
    // No phone could open the pairing link yet, so it gets the page to install Tailscale from.
    let needs_tailscale =
        status.state == PhoneState::On && status.phones == 0 && devices.is_empty();
    payload["install_qr"] = json!(needs_tailscale
        .then(|| crate::qr::rows(DOWNLOAD_PAGE))
        .flatten());
    Ok(payload)
}

fn load(home: &BotHome) -> Result<HostingConfigFile, StoreError> {
    Ok(home.load_hosting_config()?.unwrap_or_default())
}

/// Asks Tailscale. This waits for a job that is at work.
fn look(home: &BotHome, ui_state: &UiServerState, config: &HostingConfigFile) -> PhoneStatus {
    let status = ui_state.phone.tailscale.status(&Own {
        home,
        port: ui_state.bound_addr.port(),
        config,
        fixed: ui_state.hosting.public.flag(),
    });
    ui_state.phone.desk().last = Some(status.clone());
    status
}

fn at_work(status: PhoneStatus) -> PhoneStatus {
    PhoneStatus {
        state: PhoneState::Working,
        command: None,
        link: None,
        message: None,
        ..status
    }
}

fn current(home: &BotHome, ui_state: &UiServerState) -> Result<PhoneStatus, StoreError> {
    {
        let mut desk = ui_state.phone.desk();
        if let Some(last) = desk.last.clone().filter(|_| desk.is_busy) {
            return Ok(at_work(last));
        }
        desk.failure = desk
            .failure
            .take()
            .filter(|(asked_at, _)| asked_at.elapsed() < FAILURE_KEPT)
            .map(|(_, status)| (Instant::now(), status));
        if let Some((_, status)) = &desk.failure {
            return Ok(status.clone());
        }
    }
    let config = load(home)?;
    let status = look(home, ui_state, &config);
    // A job may have changed the settings while this waited for its turn.
    let now = load(home)?;
    if now == config {
        return Ok(status);
    }
    Ok(look(home, ui_state, &now))
}

/// Tailscale leads to `127.0.0.1`. If this server does not listen there, another program could.
fn listens_on_local_address(ip: IpAddr) -> bool {
    ip == Ipv4Addr::LOCALHOST || ip == Ipv4Addr::UNSPECIFIED
}

/// Answers as soon as it is clear that the owner saw the right name; the rest takes seconds.
fn start(home: &BotHome, ui_state: &Arc<UiServerState>, body: &[u8]) -> Answer {
    let parsed = parse_json_object(body).unwrap_or(Value::Null);
    let text = |key: &str| match &parsed[key] {
        Value::Null => Some(None),
        Value::String(s) => Some(Some(s.trim().to_string()).filter(|s| !s.is_empty())),
        _ => None,
    };
    let (Some(Some(name)), Some(replace)) = (text("name"), text("replace")) else {
        let error = json!({ "error": "invalid_json_body" });
        return Err(Refusal::Because(400, error));
    };
    if !listens_on_local_address(ui_state.bound_addr.ip()) {
        return Err(Refusal::conflict(
            "not_on_local_address",
            "Tailscale leads to 127.0.0.1. Start JeoBts without --host to use it on a phone.",
        ));
    }

    let job = Job::begin(ui_state)?;
    let status = look(home, ui_state, &load(home)?);
    if let Some(error) = status.objection(&name, replace.as_deref()) {
        let message = match error {
            "name_changed" => "This computer has another name in Tailscale now.",
            _ => "Another address is saved already.",
        };
        return Err(Refusal::Because(
            409,
            json!({
                "error": error,
                "message": message,
                "name": status.name,
                "other": status.other,
            }),
        ));
    }
    let has_devices = !hosting::valid_devices(home)?.is_empty();
    let payload = payload(home, at_work(status))?;

    let home = home.clone();
    let starter = thread::Builder::new()
        .name("jbs-phone-start".to_string())
        .spawn(move || switch_on(&home, &job.0, &name, replace.as_deref(), has_devices))
        .map_err(StoreError::Io)?;
    *ui_state
        .phone
        .starter
        .lock()
        .unwrap_or_else(|e| e.into_inner()) = Some(starter);
    Ok((202, payload))
}

fn switch_on(
    home: &BotHome,
    ui_state: &UiServerState,
    name: &str,
    replace: Option<&str>,
    has_devices: bool,
) {
    let public = &ui_state.hosting.public;
    let done = ui_state.phone.tailscale.start(
        home,
        &Ask {
            port: ui_state.bound_addr.port(),
            fixed: public.flag(),
            name,
            replace,
            has_devices,
        },
    );
    // Only now does a phone get in.
    public.follow(home);
    match done {
        Ok(config) => {
            look(home, ui_state, &config);
        }
        Err(status) => {
            let mut desk = ui_state.phone.desk();
            // Every other state shows itself again when Tailscale is asked.
            let is_failure = matches!(
                status.state,
                PhoneState::Failed | PhoneState::Timeout | PhoneState::NoPermission
            );
            desk.failure = is_failure.then(|| (Instant::now(), (*status).clone()));
            desk.last = Some(*status);
        }
    }
}

fn stop(home: &BotHome, ui_state: &Arc<UiServerState>) -> Answer {
    let _job = Job::begin(ui_state)?;
    refuse_if_fixed(ui_state, load(home)?.phone.as_ref())?;
    let public = &ui_state.hosting.public;
    let block = close(home)?;
    // From here on nobody gets in, whatever Tailscale does, and open live connections end.
    public.follow(home);
    let phone = &ui_state.phone;
    let left = phone
        .tailscale
        .remove(block.as_ref(), ui_state.bound_addr.port());
    let mut status = look(home, ui_state, &load(home)?);
    let stays = left.is_some();
    if let Some(left) = left {
        status.command = Some(left.command);
        status.message = left.message;
    }
    let mut payload = payload(home, status)?;
    payload["left"] = json!(stays);
    Ok((200, payload))
}

/// `--public-origin` keeps its address open, whatever is saved.
fn refuse_if_fixed(ui_state: &UiServerState, saved: Option<&PhoneAccess>) -> Result<(), Refusal> {
    match ui_state.hosting.public.flag() {
        Some(flag) if saved.is_none_or(|phone| phone.origin() == flag) => Err(Refusal::conflict(
            "address_fixed",
            "JeoBts was started with --public-origin, so this address stays open until you start it without that.",
        )),
        _ => Ok(()),
    }
}

/// Before `origin` is saved by hand: if that ends phone access, no `start` or `stop` gets in
/// between while the job lives.
pub(super) fn before_other_address(
    home: &BotHome,
    ui_state: &Arc<UiServerState>,
    origin: Option<&str>,
) -> Result<Option<Job>, Refusal> {
    let saved = load(home)?.phone;
    let Some(phone) = saved.filter(|phone| Some(phone.origin().as_str()) != origin) else {
        return Ok(None);
    };
    refuse_if_fixed(ui_state, Some(&phone))?;
    Job::begin(ui_state).map(Some)
}

/// Another address is saved instead of the one of `phone`: what JeoBts made for that one in
/// Tailscale goes, as in `stop`. An error only tells what is left there.
pub(super) fn after_other_address(
    ui_state: &UiServerState,
    phone: &PhoneAccess,
) -> Result<(), Refusal> {
    let own = phone.made_here.then_some(phone);
    let port = ui_state.bound_addr.port();
    let Some(left) = own.and_then(|own| ui_state.phone.tailscale.remove(Some(own), port)) else {
        return Ok(());
    };
    let why = left
        .message
        .unwrap_or_else(|| "somebody has changed it since".to_string());
    let message = format!(
        "The address is saved, and phone access through Tailscale is off. But the entry that JeoBts made in Tailscale is still there ({why}). To remove it yourself: {}",
        left.command
    );
    let error = json!({ "error": "phone_entry_left", "message": message, "command": left.command });
    Err(Refusal::Because(409, error))
}

/// Before "only my account" is switched `on`: the account that this computer has now. `None` if
/// that does not matter.
pub(super) fn account_for(
    home: &BotHome,
    ui_state: &UiServerState,
    on: bool,
) -> Result<Option<String>, Refusal> {
    if ui_state.phone.desk().is_busy {
        return Err(Refusal::busy());
    }
    let config = load(home)?;
    let Some(phone) = &config.phone else {
        return Err(Refusal::conflict(
            "phone_access_off",
            "Phone access with Tailscale is not switched on.",
        ));
    };
    if !on || phone.only_me {
        return Ok(None);
    }
    look(home, ui_state, &config);
    // Without an account to compare with, every phone would be shut out.
    let owner = ui_state.phone.tailscale.owner();
    owner.map(Some).ok_or_else(|| {
        Refusal::conflict(
            "only_me_not_possible",
            "Tailscale names no account for this computer right now.",
        )
    })
}

/// Reads the state once in the background, for the mark in the list of chats. Without a saved
/// phone access nothing is started.
pub(crate) fn look_at_start(home: &BotHome, ui_state: &Arc<UiServerState>) {
    let Some(config) = load(home).ok().filter(|c| c.phone.is_some()) else {
        return;
    };
    let (home, ui_state) = (home.clone(), Arc::clone(ui_state));
    let _ = thread::Builder::new()
        .name("jbs-phone-look".to_string())
        .spawn(move || look(&home, &ui_state, &config));
}

// ---------------------------------------------------------------------------
// The token of a plain `jbs ui`
// ---------------------------------------------------------------------------

/// Where a server that made its own token leaves it for `jbs mobile`.
pub fn ui_token_path(home: &BotHome, port: u16) -> PathBuf {
    home.root.join(format!("ui-{port}.token"))
}

/// Only the owner can read it. A file that a crash leaves behind opens nothing: no other server
/// takes this token.
pub(super) struct TokenFile {
    path: PathBuf,
    token: String,
}

impl TokenFile {
    pub(super) fn write(home: &BotHome, port: u16, token: &str) -> Option<Self> {
        let path = ui_token_path(home, port);
        if let Err(e) = write_private_file(&path, token.as_bytes()) {
            eprintln!(
                "`jbs mobile` will need --token-env: cannot write {}: {}",
                path.display(),
                sanitize_agent_text(&e.to_string())
            );
            return None;
        }
        Some(Self {
            path,
            token: token.to_string(),
        })
    }
}

impl Drop for TokenFile {
    fn drop(&mut self) {
        // The next server on this port may have written its own already.
        if std::fs::read_to_string(&self.path).is_ok_and(|token| token == self.token) {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}
