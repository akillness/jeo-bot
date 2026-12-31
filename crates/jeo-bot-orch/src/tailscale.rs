//! Phone access with `tailscale serve`: finding the command, running it, and working out from
//! its answers how things stand. `PhoneState` and the fields of `PhoneStatus` go to the page as
//! they are.
//!
//! Four rules hold for all of it:
//! - Only full paths are started, and only with the four commands in `look`, `add` and `take_out`.
//! - An entry in Tailscale that JeoBts did not make is never changed or removed.
//! - What Tailscale shows afterwards counts, never an exit code.
//! - No name of another device and no account name leaves this file.

use crate::home_proof::{is_home_proof, question};
use crate::service::{default_path_dirs, is_trusted_dir, safe_path_env};
use jeo_bot_policy::{sha256_hex, strip_ansi_bidi_and_controls, validate_hosting_config};
use jeo_bot_store::{is_test_program, random_hex, BotHome, StoreError};
use jeo_bot_types::{
    https_origin, sanitize_agent_text, HostingConfigFile, PhoneAccess, PHONE_HTTPS_PORTS,
};
use serde::Serialize;
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, PipeReader, Read, Write};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::{mpsc, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

/// Names the program with a full path. Then only this one is used, also when it is missing.
const PROGRAM_ENV: &str = "JEO_BOT_TAILSCALE";
/// The only settings of this process that the command gets to see.
const PASSED_ON: [&str; 22] = [
    "HOME",
    "USER",
    "LOGNAME",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "TMPDIR",
    "USERPROFILE",
    "USERNAME",
    "USERDOMAIN",
    "HOMEDRIVE",
    "HOMEPATH",
    "APPDATA",
    "LOCALAPPDATA",
    "TEMP",
    "TMP",
    "SystemRoot",
    "SystemDrive",
    "windir",
    "ProgramData",
    "ProgramFiles",
    "ProgramW6432",
];

const READ_LIMIT: Duration = Duration::from_secs(5);
const ADD_LIMIT: Duration = Duration::from_secs(20);
const REMOVE_LIMIT: Duration = Duration::from_secs(15);
/// When JeoBts ends: how long a command that is at work may take, and how much longer the looks at
/// what it did. Together it is less than `STOP_GRACE`.
const LAST_LIMIT: Duration = Duration::from_secs(5);
const LAST_LOOKS: Duration = Duration::from_secs(2);
/// How long the rest of the output may take after the program has ended.
const DRAIN_LIMIT: Duration = Duration::from_secs(2);
/// JeoBts writes this behind the output of a program, so that nobody reads on for ever.
const OUTPUT_END: &[u8] = b"\0end of output\0\n";
const MAX_OUTPUT: u64 = 8 * 1024 * 1024;
/// How long an answer is reused for `status`.
const REUSE: Duration = Duration::from_secs(2);
const LINK_KEPT: Duration = Duration::from_secs(15 * 60);
const PROBE_LIMIT: Duration = Duration::from_millis(300);
/// How long another JeoBts on this computer may take for its answer.
const HEALTH_LIMIT: Duration = Duration::from_secs(2);
const MAX_MESSAGE_CHARS: usize = 200;
const MAX_LINK_CHARS: usize = 400;
/// The first version with `serve --bg`.
const OLDEST_VERSION: (u32, u32) = (1, 52);

/// Where Tailscale is installed from, on this computer and on the phone.
pub const DOWNLOAD_PAGE: &str = "https://tailscale.com/download";
const LOGIN_SITE: &str = "https://login.tailscale.com/";
const MACHINES_PAGE: &str = "https://login.tailscale.com/admin/machines";
const HTTPS_PAGE: &str = "https://login.tailscale.com/admin/dns";
/// The two signed webhooks. Slack and Discord call them from the internet.
const WEBHOOKS: [&str; 2] = [
    "v1/channels/slack/events",
    "v1/channels/discord/interactions",
];

// ---------------------------------------------------------------------------
// States
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Os {
    MacOs,
    Linux,
    Windows,
}

impl Os {
    pub fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// How things stand. Each state has one text and one next step on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PhoneState {
    NotInstalled,
    TooOld,
    /// The command cannot reach the Tailscale service.
    NotRunning,
    Off,
    SignedOut,
    NeedsApproval,
    /// Windows: somebody else who is signed in to this computer uses Tailscale.
    OtherUser,
    /// Everything is there and nothing is switched on.
    Ready,
    /// The network does not allow secure addresses yet; `link` leads to the page for it.
    HttpsOff,
    NoPermission,
    NoPort,
    /// Another address was saved by hand.
    OtherAddress,
    /// Started with `--public-origin` and another address.
    Fixed,
    Working,
    On,
    AddressChanged,
    AccountChanged,
    PortMoved,
    /// Another JeoBts of the same home answers on the saved port.
    OtherWindow,
    Gone,
    FunnelOn,
    /// Raw forwarding: visitors look like this computer.
    UnsafeForward,
    Failed,
    Timeout,
}

impl PhoneState {
    /// Something changed after phone access was switched on, and the owner should know.
    pub const fn needs_look(self) -> bool {
        matches!(
            self,
            Self::FunnelOn
                | Self::UnsafeForward
                | Self::AddressChanged
                | Self::AccountChanged
                | Self::Gone
        )
    }

    /// Tailscale cannot say yet whether the address still fits.
    pub const fn is_not_ready(self) -> bool {
        matches!(
            self,
            Self::NotInstalled
                | Self::NotRunning
                | Self::Working
                | Self::Off
                | Self::SignedOut
                | Self::NeedsApproval
                | Self::OtherUser
                | Self::Failed
                | Self::Timeout
        )
    }

    /// The states that `start` can do something about. For `funnel_on` it depends.
    const fn can_start(self) -> bool {
        matches!(
            self,
            Self::Ready
                | Self::HttpsOff
                | Self::OtherAddress
                | Self::AddressChanged
                | Self::AccountChanged
                | Self::PortMoved
                | Self::Gone
        )
    }

    /// The command to copy and the page to open that belong to the state itself.
    fn next_step(self, os: Os) -> (Option<&'static str>, Option<&'static str>) {
        match self {
            Self::NotInstalled | Self::TooOld => (None, Some(DOWNLOAD_PAGE)),
            Self::NeedsApproval => (None, Some(MACHINES_PAGE)),
            Self::NotRunning if os == Os::Linux => (Some("sudo systemctl start tailscaled"), None),
            Self::Off | Self::SignedOut if os == Os::Linux => (Some("sudo tailscale up"), None),
            Self::NoPermission => (Some("sudo tailscale set --operator=$USER"), None),
            _ => (None, None),
        }
    }
}

/// The answer of `GET /api/ui/hosting/phone`, without what only the server knows.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PhoneStatus {
    pub state: PhoneState,
    /// This computer in Tailscale.
    pub name: Option<String>,
    /// The address in use, or the one that `start` would make.
    pub url: Option<String>,
    pub port: Option<u16>,
    /// `port_busy`: `busy_port` belongs to something else, so `port` is another one.
    pub note: Option<&'static str>,
    pub busy_port: Option<u16>,
    /// An entry that leads to JeoBts is there already, so `start` runs no command.
    pub adopt: bool,
    pub old_name: Option<String>,
    pub old_port: Option<u16>,
    /// The other address of `other_address` and `fixed`. `https_off` keeps it.
    pub other: Option<String>,
    pub platform: Os,
    pub version: Option<String>,
    /// For the owner to copy into a terminal.
    pub command: Option<String>,
    /// `funnel_on` and `unsafe_forward`: the entry was made without `--bg`. No command removes it;
    /// it ends when the terminal that it runs in is closed.
    pub in_terminal: bool,
    pub link: Option<String>,
    /// What Tailscale said, cleaned, for `failed`.
    pub message: Option<String>,
    pub made_here: bool,
    pub only_me: bool,
    pub only_me_possible: bool,
    pub phones: usize,
    pub phones_online: usize,
}

impl PhoneStatus {
    fn new(os: Os, block: Option<&PhoneAccess>) -> Self {
        Self {
            state: PhoneState::NotInstalled,
            name: None,
            url: None,
            port: None,
            note: None,
            busy_port: None,
            adopt: false,
            old_name: None,
            old_port: None,
            other: None,
            platform: os,
            version: None,
            command: None,
            in_terminal: false,
            link: None,
            message: None,
            made_here: block.is_some_and(|b| b.made_here),
            only_me: block.is_some_and(|b| b.only_me),
            only_me_possible: false,
            phones: 0,
            phones_online: 0,
        }
    }

    /// Sets the state, with the command and the page that belong to it unless there is a better
    /// one already.
    fn into_state(mut self, state: PhoneState) -> Self {
        let (command, link) = state.next_step(self.platform);
        self.state = state;
        self.command = self.command.or(command.map(str::to_string));
        self.link = self.link.or(link.map(str::to_string));
        self
    }

    fn failed(self, message: Option<String>) -> Self {
        Self { message, ..self }.into_state(PhoneState::Failed)
    }

    fn at(&mut self, name: &str, port: u16) {
        self.port = Some(port);
        self.url = Some(https_origin(name, port));
    }

    /// Why `start` would not do what the owner asked for: the name is another one than the page
    /// showed, or another address is saved and the owner did not say to replace that one.
    pub fn objection(&self, name: &str, replace: Option<&str>) -> Option<&'static str> {
        if self.name.as_deref().is_some_and(|now| now != name) {
            Some("name_changed")
        } else if self.state.can_start() && self.other.is_some() && self.other.as_deref() != replace
        {
            Some("address_exists")
        } else {
            None
        }
    }
}

// ---------------------------------------------------------------------------
// Where the command is
// ---------------------------------------------------------------------------

/// Full paths in the order they are tried. On macOS the app comes before `PATH`: the command
/// there is a script that starts the app and leaves it running when the script is ended.
fn places(
    os: Os,
    home: Option<&Path>,
    program_files: &[PathBuf],
    path: &[PathBuf],
) -> Vec<PathBuf> {
    const APP: &str = "Applications/Tailscale.app/Contents/MacOS/Tailscale";
    let dirs: &[&str] = match os {
        Os::MacOs => &["/opt/homebrew/bin", "/usr/local/bin"],
        Os::Linux => &[
            "/usr/bin",
            "/usr/local/bin",
            "/usr/sbin",
            "/snap/bin",
            "/run/current-system/sw/bin",
        ],
        Os::Windows => &[],
    };
    let mut found: Vec<PathBuf> = match os {
        Os::MacOs => [Some(Path::new("/")), home]
            .into_iter()
            .flatten()
            .map(|dir| dir.join(APP))
            .collect(),
        Os::Linux => Vec::new(),
        Os::Windows => program_files
            .iter()
            .map(|dir| dir.join("Tailscale").join("tailscale.exe"))
            .collect(),
    };
    let name = match os {
        Os::Windows => "tailscale.exe",
        _ => "tailscale",
    };
    let dirs = path.iter().cloned().chain(dirs.iter().map(PathBuf::from));
    found.extend(dirs.map(|dir| dir.join(name)));
    let mut seen = BTreeSet::new();
    found.retain(|place| place.is_absolute() && seen.insert(place.clone()));
    found
}

/// Not everybody can put another program there: neither in this folder nor in one that a link
/// leads to.
fn is_in_trusted_dirs(program: &Path) -> bool {
    let mut place = program.to_path_buf();
    // As many links as a system follows.
    for _ in 0..40 {
        let Some(dir) = place.parent().filter(|dir| is_trusted_dir(dir)) else {
            return false;
        };
        match std::fs::read_link(&place) {
            Ok(to) => place = dir.join(to),
            Err(_) => return true,
        }
    }
    false
}

/// A program file that not everybody can replace. Never a `.cmd` or `.bat`: those run in a shell.
fn may_start(program: &Path, os: Os) -> bool {
    // A test only starts what it made itself, never the Tailscale of the person who runs it.
    if cfg!(test) || is_test_program() {
        let real = |path: &Path| std::fs::canonicalize(path).ok();
        let temp = real(&std::env::temp_dir());
        if !real(program).is_some_and(|p| temp.is_some_and(|temp| p.starts_with(temp))) {
            return false;
        }
    }
    let Ok(meta) = std::fs::metadata(program) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        if mode & 0o002 != 0 || mode & 0o111 == 0 {
            return false;
        }
    }
    let is_exe = || {
        program
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    };
    program.is_absolute()
        && meta.is_file()
        && is_in_trusted_dirs(program)
        && (os != Os::Windows || is_exe())
}

// ---------------------------------------------------------------------------
// Running it
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct Ran {
    ok: bool,
    timed_out: bool,
    out: String,
    err: String,
    link: Option<String>,
}

impl Ran {
    fn take(&mut self, (is_err, line): (bool, String)) {
        if is_err {
            self.err.push_str(&line);
        } else {
            self.link = self.link.take().or_else(|| find_link(&line));
            self.out.push_str(&line);
        }
    }
}

/// A link to the site of Tailscale itself. Every other host is ignored.
fn find_link(line: &str) -> Option<String> {
    let start = line.find(LOGIN_SITE)?;
    let link: String = line[start..]
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || "/:?=&._%-~".contains(*c))
        .take(MAX_LINK_CHARS)
        .collect();
    (link.len() > LOGIN_SITE.len()).then_some(link)
}

/// Runs a command until it ends, its limit is reached, or, with `stop_at_link`, it has printed a
/// link. Whatever the reason, nothing of it is left running. It does not run on after `last`, if
/// that is set meanwhile.
fn run(
    program: &Path,
    args: &[&str],
    env: &BTreeMap<&'static str, OsString>,
    limit: Duration,
    stop_at_link: bool,
    last: impl Fn() -> Option<Instant>,
) -> std::io::Result<Ran> {
    let mut cmd = Command::new(program);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW
        cmd.creation_flags(0x0800_0000);
    }
    let (out, mut out_end) = std::io::pipe()?;
    let (err, mut err_end) = std::io::pipe()?;
    cmd.args(args)
        .env_clear()
        .envs(env)
        .stdin(Stdio::null())
        .stdout(out_end.try_clone()?)
        .stderr(err_end.try_clone()?);
    if let Some(dir) = program.parent() {
        cmd.current_dir(dir);
    }
    let mut child = cmd.spawn()?;
    // It holds the ends of the pipes that the program got.
    drop(cmd);
    // A program that prints faster than this reads has to wait.
    let (tx, rx) = mpsc::sync_channel(256);
    read_lines(out, false, tx.clone());
    read_lines(err, true, tx);

    let end = Instant::now() + limit;
    let mut ran = Ran::default();
    let mut has_ended = false;
    loop {
        let end = last().map_or(end, |last| end.min(last));
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            ran.timed_out = true;
            break;
        }
        match rx.recv_timeout(left.min(Duration::from_millis(10))) {
            Ok(line) => {
                ran.take(line);
                if stop_at_link && ran.link.is_some() {
                    break;
                }
                continue;
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            // It printed more than is read.
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                std::thread::sleep(left.min(Duration::from_millis(10)));
            }
        }
        match child.try_wait() {
            Ok(None) => {}
            Ok(Some(status)) => {
                ran.ok = status.success();
                has_ended = true;
                break;
            }
            Err(_) => break,
        }
    }
    // Something that it started may live on, and hold the pipes too.
    #[cfg(unix)]
    {
        let _ = Command::new("/bin/kill")
            .args(["-s", "KILL", "--", &format!("-{}", child.id())])
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    let _ = child.kill();
    let _ = child.wait();
    // In a thread of its own, because a full pipe makes the writer wait.
    std::thread::spawn(move || {
        let _ = out_end.write_all(OUTPUT_END);
        let _ = err_end.write_all(OUTPUT_END);
    });
    if has_ended {
        let end = Instant::now() + DRAIN_LIMIT;
        while let Ok(line) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
            ran.take(line);
        }
    }
    Ok(ran)
}

/// Reads in a thread of its own, up to `OUTPUT_END` or as long as somebody takes the lines. So it
/// ends even if a program that nobody could end keeps the pipe open.
fn read_lines(pipe: PipeReader, is_err: bool, tx: mpsc::SyncSender<(bool, String)>) {
    std::thread::spawn(move || {
        let mut lines = BufReader::new(pipe.take(MAX_OUTPUT));
        let mut raw = Vec::new();
        while lines.read_until(b'\n', &mut raw).is_ok_and(|n| n > 0) {
            let last = raw.strip_suffix(OUTPUT_END);
            let line = String::from_utf8_lossy(last.unwrap_or(&raw)).into_owned();
            if tx.send((is_err, line)).is_err() || last.is_some() {
                return;
            }
            raw.clear();
        }
    });
}

/// The first line that says something, short and without private details.
fn clean(text: &str) -> Option<String> {
    let mut lines = text
        .lines()
        .map(|line| {
            let start: String = line.chars().take(10 * MAX_MESSAGE_CHARS).collect();
            strip_ansi_bidi_and_controls(&start).trim().to_string()
        })
        .filter(|line| !line.is_empty());
    // It warns when the command and the service have different versions.
    let is_warning = |line: &String| line.starts_with("Warning:");
    let first = lines.next()?;
    let line = match is_warning(&first) {
        true => lines.find(|line| !is_warning(line)).unwrap_or(first),
        false => first,
    };
    let line = sanitize_agent_text(&line);
    Some(line.chars().take(MAX_MESSAGE_CHARS).collect())
}

// ---------------------------------------------------------------------------
// What it says. Its format may change, so every field may be missing.
// ---------------------------------------------------------------------------

/// `tailscale status --json`.
#[derive(Debug, Clone, PartialEq)]
struct Net {
    state: String,
    version: Option<String>,
    /// Empty if it is not there or cannot be the host of an address.
    name: String,
    ips: Vec<IpAddr>,
    /// Tailscale gets certificates for `name`.
    https: bool,
    /// `account_key` of the account; not there for a computer with a tag.
    owner: Option<String>,
    phones: usize,
    phones_online: usize,
}

/// How an account name is saved and compared. `None` for a name with other letters than ASCII:
/// Tailscale sends that in a coded form.
pub(crate) fn account_key(login: &str) -> Option<String> {
    let login = login.trim();
    (!login.is_empty() && login.is_ascii())
        .then(|| sha256_hex(login.to_ascii_lowercase().as_bytes())[..32].to_string())
}

fn read_net(raw: &str) -> Option<Net> {
    let v: Value = serde_json::from_str(raw).ok()?;
    let me = &v["Self"];
    let name = me["DNSName"].as_str().unwrap_or_default();
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    // The rules of `hosting.json`, before anything is made that could not be saved.
    let can_be_saved = |name: &String| {
        let public_origin = Some(https_origin(name, PHONE_HTTPS_PORTS[0]));
        validate_hosting_config(&HostingConfigFile {
            public_origin,
            ..HostingConfigFile::default()
        })
        .is_ok()
    };
    let tagged = me["Tags"].as_array().is_some_and(|t| !t.is_empty());
    let login = v["User"][me["UserID"].to_string()]["LoginName"].as_str();
    let version: String = v["Version"]
        .as_str()
        .unwrap_or_default()
        .chars()
        .take_while(|c| c.is_ascii_digit() || *c == '.')
        .take(20)
        .collect();
    let phones: Vec<&Value> = v["Peer"]
        .as_object()
        .into_iter()
        .flat_map(|peers| peers.values())
        // Not the devices that other people share with this network.
        .filter(|p| matches!(p["OS"].as_str(), Some("iOS" | "android")) && p["ShareeNode"] != true)
        .collect();
    let certificate = |d: &Value| d.as_str().is_some_and(|d| d.eq_ignore_ascii_case(&name));
    Some(Net {
        state: v["BackendState"].as_str()?.to_string(),
        version: Some(version).filter(|v| !v.is_empty()),
        ips: me["TailscaleIPs"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|ip| ip.as_str()?.parse().ok())
            .take(2)
            .collect(),
        https: !name.is_empty()
            && v["CertDomains"]
                .as_array()
                .is_some_and(|d| d.iter().any(certificate)),
        owner: login
            .filter(|l| !tagged && *l != "tagged-devices")
            .and_then(account_key),
        phones: phones.len(),
        phones_online: phones.iter().filter(|p| p["Online"] == true).count(),
        name: Some(name).filter(can_be_saved).unwrap_or_default(),
    })
}

impl Net {
    fn is_running(&self) -> bool {
        self.state == "Running"
    }

    /// A version that cannot be read counts as new.
    fn is_too_old(&self) -> bool {
        let mut parts = self.version.as_deref().unwrap_or_default().split('.');
        let mut part = || parts.next()?.parse::<u32>().ok();
        matches!((part(), part()), (Some(major), Some(minor)) if (major, minor) < OLDEST_VERSION)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Layer {
    /// Made with `--bg`; stays until somebody removes it.
    Permanent,
    /// Made without `--bg`; ends with its terminal.
    Terminal,
    /// A service of the network with an address of its own, by its name.
    Service(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Https,
    /// Passes on raw data, with or without TLS in front.
    Raw {
        tls: bool,
    },
    Other,
}

/// Everything that one layer of the settings has on one port.
#[derive(Debug, Clone, PartialEq)]
struct Entry {
    port: u16,
    layer: Layer,
    kind: Kind,
    /// Path and target. Only a target of `Proxy` or of raw forwarding is an address.
    targets: Vec<(String, String)>,
    /// The same under an earlier name of this computer. Tailscale never uses them again, and its
    /// command cannot remove them.
    leftovers: Vec<(String, String)>,
    funnel: bool,
}

/// `tailscale serve status --json`, together with the name it was read for.
#[derive(Debug, Clone)]
struct Serve {
    name: String,
    raw: Value,
    entries: Vec<Entry>,
}

fn items(v: &Value) -> impl Iterator<Item = (&String, &Value)> + Clone {
    v.as_object().into_iter().flatten()
}

/// No answer at all is not "nothing is set": then the ports of the owner would look free.
fn read_serve(raw: &str, name: &str) -> Option<Serve> {
    let raw: Value = match raw.trim() {
        "null" => json!({}),
        text => serde_json::from_str(text).ok()?,
    };
    raw.as_object()?;
    let mut entries = read_layer(&raw, Layer::Permanent, name)?;
    for (_, session) in items(&raw["Foreground"]) {
        entries.extend(read_layer(session, Layer::Terminal, name)?);
    }
    for (service, settings) in items(&raw["Services"]) {
        entries.extend(read_layer(settings, Layer::Service(service.clone()), name)?);
    }
    Some(Serve {
        name: name.to_string(),
        raw,
        entries,
    })
}

fn read_layer(settings: &Value, layer: Layer, name: &str) -> Option<Vec<Entry>> {
    // "name:port"
    let split = |place: &str| {
        let (host, port) = place.rsplit_once(':')?;
        Some((host.eq_ignore_ascii_case(name), port.parse::<u16>().ok()?))
    };
    let mut ports = BTreeSet::new();
    for (port, _) in items(&settings["TCP"]) {
        ports.insert(port.parse().ok()?);
    }
    let funnels = items(&settings["AllowFunnel"]).filter(|(_, on)| **on == true);
    for (place, _) in items(&settings["Web"]).chain(funnels.clone()) {
        ports.insert(split(place)?.1);
    }
    let read = |port: u16| {
        let tcp = &settings["TCP"][port.to_string()];
        let mut entry = Entry {
            port,
            layer: layer.clone(),
            kind: Kind::Other,
            targets: Vec::new(),
            leftovers: Vec::new(),
            funnel: funnels
                .clone()
                .any(|(place, _)| split(place) == Some((true, port))),
        };
        if let Some(target) = tcp["TCPForward"].as_str() {
            entry.kind = Kind::Raw {
                tls: tcp["TerminateTLS"].as_str().is_some_and(|t| !t.is_empty()),
            };
            entry.targets.push((String::new(), target.to_string()));
        } else if tcp["HTTPS"] == true {
            entry.kind = Kind::Https;
        }
        for (place, web) in items(&settings["Web"]) {
            let into = match split(place) {
                Some((true, p)) if p == port => &mut entry.targets,
                Some((false, p)) if p == port => &mut entry.leftovers,
                _ => continue,
            };
            for (path, handler) in items(&web["Handlers"]) {
                let target = handler["Proxy"].as_str().unwrap_or("not an address");
                into.push((path.clone(), target.to_string()));
            }
        }
        entry
    };
    Some(ports.into_iter().map(read).collect())
}

/// Does `target` lead to `port` of this computer? With the path behind it.
fn local_target(target: &str, port: u16) -> Option<&str> {
    let rest = ["http://", "tcp://"]
        .iter()
        .find_map(|scheme| target.strip_prefix(scheme))
        .unwrap_or(target);
    let (place, path) = rest.split_once('/').unwrap_or((rest, ""));
    let (host, found) = place.rsplit_once(':')?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let is_local = host.is_empty()
        || host.eq_ignore_ascii_case("localhost")
        || host
            .parse::<IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    (is_local && found.parse() == Ok(port)).then_some(path)
}

impl Entry {
    /// Exactly what JeoBts writes: https, permanent, and only "/" to this port.
    fn is_ours(&self, port: u16) -> bool {
        let [(path, to)] = &self.targets[..] else {
            return false;
        };
        self.layer == Layer::Permanent
            && self.kind == Kind::Https
            && path == "/"
            && local_target(to, port) == Some("")
    }

    fn reaches(&self, port: u16) -> bool {
        self.targets
            .iter()
            .any(|(_, to)| local_target(to, port).is_some())
    }

    /// Lets the whole internet at the page of JeoBts, not only at its webhooks.
    fn opens_page(&self, port: u16) -> bool {
        let is_page = |path: &str| !WEBHOOKS.contains(&path.trim_end_matches('/'));
        let mut paths = self.targets.iter().filter_map(|t| local_target(&t.1, port));
        self.funnel && paths.any(is_page)
    }

    /// Nothing but what an earlier name of this computer left behind, and it led to JeoBts.
    fn is_leftover(&self, ports: &[u16]) -> bool {
        let ours = |to: &str| ports.iter().any(|p| local_target(to, *p).is_some());
        self.targets.is_empty()
            && !self.leftovers.is_empty()
            && self
                .leftovers
                .iter()
                .all(|(path, to)| path == "/" && ours(to))
    }
}

impl Serve {
    /// All settings except what this computer has on `port`.
    fn without(&self, port: u16) -> Value {
        let mut rest = self.raw.clone();
        let place = format!("{}:{port}", self.name);
        for (part, key) in [
            ("TCP", port.to_string()),
            ("Web", place.clone()),
            ("AllowFunnel", place),
        ] {
            let Some(settings) = rest.as_object_mut() else {
                break;
            };
            if let Some(Value::Object(entries)) = settings.get_mut(part) {
                entries.retain(|k, _| !k.eq_ignore_ascii_case(&key));
                if entries.is_empty() {
                    settings.remove(part);
                }
            }
        }
        rest
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Trouble {
    Timeout,
    Said(Option<String>),
}

impl Trouble {
    fn of(ran: &Ran) -> Self {
        if ran.timed_out {
            Self::Timeout
        } else {
            Self::Said(clean(&ran.err))
        }
    }

    fn message(&self) -> String {
        match self {
            Self::Said(Some(text)) => text.clone(),
            Self::Said(None) => "no usable answer".to_string(),
            Self::Timeout => "no answer in time".to_string(),
        }
    }
}

/// One round of questions.
#[derive(Debug, Clone)]
struct Seen {
    program: Option<PathBuf>,
    net: Result<Net, Trouble>,
    /// Only asked for while Tailscale is running.
    serve: Result<Serve, Trouble>,
}

impl Seen {
    fn entries(&self) -> &[Entry] {
        self.serve.as_ref().map_or(&[], |s| &s.entries[..])
    }
}

// ---------------------------------------------------------------------------
// Which state that is
// ---------------------------------------------------------------------------

/// `svc:` and a host name without dots. Anything else has no place in a command to copy.
fn is_service_name(name: &str) -> bool {
    let is_part = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    name.strip_prefix("svc:")
        .is_some_and(|rest| !rest.is_empty() && rest.bytes().all(is_part))
}

/// What JeoBts knows about its own address.
#[derive(Debug, Clone, Copy)]
pub struct Own<'a> {
    pub home: &'a BotHome,
    /// Where JeoBts listens on this computer.
    pub port: u16,
    pub config: &'a HostingConfigFile,
    /// `--public-origin`.
    pub fixed: Option<&'a str>,
}

/// What is asked only when it matters.
struct Around<'a> {
    /// The page where HTTPS can be allowed, if one was found lately.
    link: Option<&'a str>,
    /// Does something answer on this port at the Tailscale address of this computer?
    answers: &'a dyn Fn(u16) -> bool,
    /// Does a JeoBts of the same home answer on this local port?
    jeobts_at: &'a dyn Fn(u16) -> bool,
}

struct Plan {
    port: u16,
    adopt: bool,
}

/// Is a port free for JeoBts? A port with settings of the owner never is, and neither is one with
/// a program of the owner on it: Tailscale would hide that from the network.
fn is_free(port: u16, entries: &[Entry], own: &Own<'_>, around: &Around<'_>) -> bool {
    let mut ours = vec![own.port];
    ours.extend(own.config.phone.as_ref().map(|b| b.local_port));
    let mut there = entries
        .iter()
        .filter(|e| e.port == port && !matches!(e.layer, Layer::Service(_)))
        .peekable();
    if there.peek().is_none() {
        return !(around.answers)(port);
    }
    // Tailscale itself answers there.
    there.all(|e| e.is_leftover(&ours))
}

/// The port that `start` would use.
fn plan(name: &str, entries: &[Entry], own: &Own<'_>, around: &Around<'_>) -> Option<Plan> {
    let block = own.config.phone.as_ref();
    let is_own_old = |b: &&PhoneAccess| {
        let mut there = entries.iter().filter(|e| e.port == b.https_port);
        b.made_here
            && b.host == name
            && b.local_port != own.port
            && there.any(|e| e.is_ours(b.local_port))
    };
    // The phones keep their address.
    if let Some(b) = block.filter(is_own_old) {
        return Some(Plan {
            port: b.https_port,
            adopt: false,
        });
    }
    let saved = own.config.public_origin.as_deref();
    let ours = entries
        .iter()
        .filter(|e| e.is_ours(own.port) && PHONE_HTTPS_PORTS.contains(&e.port));
    // An entry that leads here is used as it is, the one with the saved address first.
    if let Some(entry) = ours.min_by_key(|e| Some(&*https_origin(name, e.port)) != saved) {
        return Some(Plan {
            port: entry.port,
            adopt: true,
        });
    }
    // The saved port first.
    let port = block
        .map(|b| b.https_port)
        .into_iter()
        .chain(PHONE_HTTPS_PORTS)
        .find(|port| is_free(*port, entries, own, around))?;
    Some(Plan { port, adopt: false })
}

/// The same input always gives the same state.
fn decide(seen: &Seen, own: &Own<'_>, os: Os, around: &Around<'_>) -> PhoneStatus {
    let mut status = PhoneStatus::new(os, own.config.phone.as_ref());
    let mut state = work_out(&mut status, seen, own, around);
    // The owner pressed the button already, whatever for, and only has to agree on that page.
    let https = seen.net.as_ref().is_ok_and(|net| net.https);
    if let Some(link) = around.link.filter(|_| state.can_start() && !https) {
        if !status.adopt {
            status.link = Some(link.to_string());
            state = PhoneState::HttpsOff;
        }
    }
    status.into_state(state)
}

/// From top to bottom, the first match wins. Fills in the details on the way.
fn work_out(s: &mut PhoneStatus, seen: &Seen, own: &Own<'_>, around: &Around<'_>) -> PhoneState {
    if seen.program.is_none() {
        return PhoneState::NotInstalled;
    }
    let net = match &seen.net {
        Ok(net) => net,
        // Windows refuses the question itself then.
        Err(Trouble::Said(Some(text))) if text.contains("already in use") => {
            return PhoneState::OtherUser;
        }
        Err(_) => return PhoneState::NotRunning,
    };
    s.version = net.version.clone();
    s.phones = net.phones;
    s.phones_online = net.phones_online;
    s.only_me_possible = net.owner.is_some();
    match net.state.as_str() {
        "Running" => {}
        "Starting" => return PhoneState::Working,
        "Stopped" => return PhoneState::Off,
        "NeedsLogin" => return PhoneState::SignedOut,
        "NeedsMachineAuth" => return PhoneState::NeedsApproval,
        "InUseOtherUser" => return PhoneState::OtherUser,
        _ => return PhoneState::NotRunning,
    }
    if net.is_too_old() {
        return PhoneState::TooOld;
    }
    let entries = match &seen.serve {
        Ok(serve) => &serve.entries,
        Err(Trouble::Timeout) => return PhoneState::Timeout,
        Err(trouble) => {
            s.message = Some(trouble.message());
            return PhoneState::Failed;
        }
    };
    let name = net.name.as_str();
    s.name = Some(name.to_string());

    let mut leading_here = entries.iter().filter(|e| e.reaches(own.port));
    let block = own.config.phone.as_ref();
    for entry in leading_here.clone() {
        let Kind::Raw { tls } = entry.kind else {
            continue;
        };
        let service = match &entry.layer {
            Layer::Service(name) => Some(name)
                .filter(|name| is_service_name(name))
                .map(|name| format!("--service={name} ")),
            Layer::Permanent => Some(String::new()),
            Layer::Terminal => None,
        };
        let kind = if tls { "tls-terminated-tcp" } else { "tcp" };
        s.port = Some(entry.port);
        s.in_terminal = entry.layer == Layer::Terminal;
        s.command =
            service.map(|service| format!("tailscale serve {service}--{kind}={} off", entry.port));
        return PhoneState::UnsafeForward;
    }
    if let Some(entry) = leading_here.find(|e| e.opens_page(own.port)) {
        s.at(name, entry.port);
        s.made_here = entry.is_ours(own.port)
            && block.is_some_and(|b| b.made_here && b.origin() == https_origin(name, entry.port));
        s.in_terminal = entry.layer == Layer::Terminal;
        if !s.made_here && !s.in_terminal {
            s.command = Some(format!("tailscale funnel --https={} off", entry.port));
        }
        return PhoneState::FunnelOn;
    }

    if let Some(fixed) = own.fixed {
        let same = |e: &&Entry| e.is_ours(own.port) && https_origin(name, e.port) == fixed;
        if let Some(entry) = entries.iter().find(same) {
            s.at(name, entry.port);
            return PhoneState::On;
        }
        s.other = Some(fixed.to_string());
        return PhoneState::Fixed;
    }

    let plan = plan(name, entries, own, around);
    if let Some(plan) = &plan {
        s.at(name, plan.port);
        s.adopt = plan.adopt;
        let first = PHONE_HTTPS_PORTS[0];
        if plan.port != first && !is_free(first, entries, own, around) {
            s.note = Some("port_busy");
            s.busy_port = Some(first);
        }
    }

    if let Some(block) = block {
        let leads_to = |port: u16| {
            entries
                .iter()
                .any(|e| e.port == block.https_port && e.is_ours(port))
        };
        if block.host != name {
            s.old_name = Some(block.host.clone());
            return PhoneState::AddressChanged;
        }
        if block.only_me && net.owner.as_ref().is_some_and(|o| *o != block.owner) {
            return PhoneState::AccountChanged;
        }
        if leads_to(own.port) {
            s.adopt = false;
            return PhoneState::On;
        }
        if leads_to(block.local_port) {
            s.old_port = Some(block.local_port);
            if (around.jeobts_at)(block.local_port) {
                s.link = Some(format!("http://127.0.0.1:{}", block.local_port));
                return PhoneState::OtherWindow;
            }
            return PhoneState::PortMoved;
        }
        return PhoneState::Gone;
    }
    // An address that `start` would make anyway is no other one.
    if let Some(saved) = own.config.public_origin.as_ref() {
        if s.url.as_ref() != Some(saved) {
            s.other = Some(saved.clone());
            return PhoneState::OtherAddress;
        }
    }
    match plan {
        Some(_) => PhoneState::Ready,
        None => PhoneState::NoPort,
    }
}

// ---------------------------------------------------------------------------
// On and off
// ---------------------------------------------------------------------------

/// What `start` needs to know from the owner and the server.
#[derive(Debug, Clone, Copy)]
pub struct Ask<'a> {
    /// Where JeoBts listens on this computer.
    pub port: u16,
    /// `--public-origin`.
    pub fixed: Option<&'a str>,
    /// The name that the page showed in the line about the public list.
    pub name: &'a str,
    /// The saved address that the owner wants to replace.
    pub replace: Option<&'a str>,
    /// Devices are paired already. They may belong to other accounts, so an entry made by hand is
    /// then taken over without `only_me`.
    pub has_devices: bool,
}

/// An entry that stays in Tailscale after phone access was switched off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Left {
    /// Removes it. `None`: it stands under an earlier name of this computer. It leads nowhere
    /// then, and Tailscale has no command that removes only that one.
    pub command: Option<String>,
    /// Why JeoBts could not remove an entry of its own. `None`: it was made by hand.
    pub message: Option<String>,
}

/// The one reason in `Left` that is not in the words of Tailscale.
pub const NO_PROGRAM: &str = "the Tailscale program was not found";

#[derive(Default)]
struct Memory {
    seen: Option<(Instant, Seen)>,
    link: Option<(Instant, String)>,
}

/// The `tailscale` command of this computer. Keep one for the whole program: it does one thing at
/// a time, and it remembers the last answer and the last link.
pub struct Tailscale {
    os: Os,
    places: Vec<PathBuf>,
    env: BTreeMap<&'static str, OsString>,
    limit: Duration,
    answers: fn(IpAddr, u16) -> bool,
    memory: Mutex<Memory>,
    /// Set when this program ends.
    last: OnceLock<Instant>,
}

impl Tailscale {
    pub fn from_env() -> Self {
        Self::new(Os::current(), |name| std::env::var_os(name))
    }

    /// `var` gives the settings of the environment.
    pub fn new(os: Os, var: impl Fn(&str) -> Option<OsString>) -> Self {
        let dir = |name: &str| var(name).map(PathBuf::from);
        let places = match dir(PROGRAM_ENV) {
            Some(only) => vec![only],
            None => {
                let program_files: Vec<PathBuf> = ["ProgramW6432", "ProgramFiles"]
                    .into_iter()
                    .filter_map(dir)
                    .collect();
                let path = var("PATH").unwrap_or_default();
                let path: Vec<PathBuf> = std::env::split_paths(&path).collect();
                places(os, dir("HOME").as_deref(), &program_files, &path)
            }
        };
        let mut env: BTreeMap<&'static str, OsString> = PASSED_ON
            .into_iter()
            .filter_map(|name| Some((name, var(name)?)))
            .collect();
        let path = safe_path_env(var("PATH"), default_path_dirs());
        env.insert("PATH", path.into());
        // Without it, the program of the macOS app may think that it is to open a window.
        env.insert("TAILSCALE_BE_CLI", "1".into());
        Self {
            os,
            places,
            env,
            limit: ADD_LIMIT,
            answers: something_answers,
            memory: Mutex::default(),
            last: OnceLock::new(),
        }
    }

    /// JeoBts ends soon. A command that hangs must not live on without it: it could make the
    /// address much later, when nobody expects it any more.
    pub(crate) fn end_soon(&self) {
        let _ = self.last.set(Instant::now() + LAST_LIMIT);
    }

    /// For tests: no command runs longer than `limit`, and `answers` stands in for the network.
    pub fn for_tests(self, limit: Duration, answers: fn(IpAddr, u16) -> bool) -> Self {
        Self {
            limit,
            answers,
            ..self
        }
    }

    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn run(
        &self,
        program: &Path,
        args: &[&str],
        limit: Duration,
        stop_at_link: bool,
    ) -> std::io::Result<Ran> {
        run(
            program,
            args,
            &self.env,
            limit.min(self.limit),
            stop_at_link,
            || {
                let more = if stop_at_link {
                    Duration::ZERO
                } else {
                    LAST_LOOKS
                };
                self.last.get().map(|last| *last + more)
            },
        )
    }

    fn ask<T>(
        &self,
        program: &Path,
        args: &[&str],
        read: impl Fn(&str) -> Option<T>,
    ) -> Result<T, Trouble> {
        let ran = self
            .run(program, args, READ_LIMIT, false)
            .map_err(|e| Trouble::Said(clean(&e.to_string())))?;
        if ran.ok {
            if let Some(answer) = read(&ran.out) {
                return Ok(answer);
            }
        }
        Err(Trouble::of(&ran))
    }

    /// Asks Tailscale. The first program that is running wins, else the first that answers.
    fn look(&self, memory: &mut Memory) -> Seen {
        let mut seen = Seen {
            program: None,
            net: Err(Trouble::Said(None)),
            serve: Err(Trouble::Said(Some(
                "Tailscale is not connected".to_string(),
            ))),
        };
        for program in self.places.iter().filter(|p| may_start(p, self.os)) {
            let net = self.ask(program, &["status", "--json"], read_net);
            let running = net.as_ref().is_ok_and(Net::is_running);
            if running || seen.program.is_none() || (net.is_ok() && seen.net.is_err()) {
                seen.program = Some(program.clone());
                seen.net = net;
            }
            if running {
                break;
            }
        }
        if let (Some(program), Ok(net)) = (&seen.program, &seen.net) {
            if net.is_running() && !net.is_too_old() {
                seen.serve = if net.name.is_empty() {
                    Err(Trouble::Said(Some("no name for this computer".to_string())))
                } else {
                    let read = |raw: &str| read_serve(raw, &net.name);
                    self.ask(program, &["serve", "status", "--json"], read)
                };
            }
        }
        memory.seen = Some((Instant::now(), seen.clone()));
        seen
    }

    fn judge(&self, memory: &Memory, seen: &Seen, own: &Own<'_>) -> PhoneStatus {
        let ips = seen.net.as_ref().map_or(&[][..], |n| &n.ips[..]);
        let around = Around {
            link: memory
                .link
                .as_ref()
                .filter(|(at, _)| at.elapsed() < LINK_KEPT)
                .map(|(_, link)| link.as_str()),
            answers: &|port| ips.iter().any(|ip| (self.answers)(*ip, port)),
            jeobts_at: &|port| jeobts_answers(own.home, port),
        };
        decide(seen, own, self.os, &around)
    }

    /// How things stand. An answer of Tailscale is reused for 2 seconds. While `start` or `remove`
    /// is at work, this waits for it.
    pub fn status(&self, own: &Own<'_>) -> PhoneStatus {
        let mut memory = self.memory();
        let known = memory
            .seen
            .as_ref()
            .filter(|(at, _)| at.elapsed() < REUSE)
            .map(|(_, seen)| seen.clone());
        let seen = known.unwrap_or_else(|| self.look(&mut memory));
        self.judge(&memory, &seen, own)
    }

    /// The account of this computer in the form of `hosting.json`, from the last answer.
    pub(crate) fn owner(&self) -> Option<String> {
        let memory = self.memory();
        let (_, seen) = memory.seen.as_ref()?;
        seen.net.as_ref().ok()?.owner.clone()
    }

    /// Switches phone access on, or repairs it, and saves the address in `hosting.json`. The
    /// caller lets phones in only after that. An error is the state to show.
    pub fn start(
        &self,
        home: &BotHome,
        ask: &Ask<'_>,
    ) -> Result<HostingConfigFile, Box<PhoneStatus>> {
        let mut memory = self.memory();
        let failed = |status: PhoneStatus, e: StoreError| {
            // An error about its content does not name the file.
            let message = clean(&format!("hosting.json: {e}"));
            Box::new(PhoneStatus::failed(status, message))
        };
        let config = home
            .load_hosting_config()
            .map_err(|e| failed(PhoneStatus::new(self.os, None), e))?
            .unwrap_or_default();
        let own = Own {
            home,
            port: ask.port,
            config: &config,
            fixed: ask.fixed,
        };
        let before = self.look(&mut memory);
        let status = self.judge(&memory, &before, &own);
        let may_go_on = match status.state {
            PhoneState::On => return Ok(config),
            // A Funnel that the owner switched on by hand is up to the owner.
            PhoneState::FunnelOn => status.made_here,
            state => state.can_start(),
        };
        if !may_go_on || status.objection(ask.name, ask.replace).is_some() {
            return Err(Box::new(status));
        }
        let (Some(name), Some(https_port)) = (status.name.clone(), status.port) else {
            return Err(Box::new(status.into_state(PhoneState::NoPort)));
        };

        let block = config.phone.as_ref();
        let owner = before.net.as_ref().ok().and_then(|n| n.owner.clone());
        let same = block.filter(|b| b.host == name && b.https_port == https_port);
        let access = PhoneAccess {
            host: name,
            https_port,
            local_port: ask.port,
            made_here: !status.adopt || same.is_some_and(|b| b.made_here),
            only_me: owner.is_some()
                && block.map_or(!(status.adopt && ask.has_devices), |b| b.only_me),
            owner: owner.unwrap_or_default(),
        };
        let mut is_new = false;
        if !status.adopt {
            is_new = match self.add(&mut memory, &before, https_port, ask.port) {
                Ok(is_new) => is_new,
                Err((state, message)) => {
                    let link = memory.link.as_ref().map(|(_, link)| link.clone());
                    let status = PhoneStatus {
                        message,
                        link: link.filter(|_| state == PhoneState::HttpsOff),
                        ..status
                    };
                    return Err(Box::new(status.into_state(state)));
                }
            };
        }
        let saved = home.update_hosting_config(|now| {
            if now.public_origin != config.public_origin || now.phone != config.phone {
                return Err(StoreError::Conflict(
                    "the address changed in another window; try again".to_string(),
                ));
            }
            now.public_origin = Some(access.origin());
            now.phone = Some(access.clone());
            Ok(true)
        });
        saved.map_err(|e| {
            if is_new {
                self.undo(&mut memory, &access);
            }
            failed(status, e)
        })
    }

    /// Writes the entry and looks if it is there. `Ok(true)`: the port had none before.
    fn add(
        &self,
        memory: &mut Memory,
        before: &Seen,
        https_port: u16,
        port: u16,
    ) -> Result<bool, (PhoneState, Option<String>)> {
        let is_new = !before
            .entries()
            .iter()
            .any(|e| e.port == https_port && !e.targets.is_empty());
        let args = [
            "serve",
            "--bg",
            &format!("--https={https_port}"),
            &format!("http://127.0.0.1:{port}"),
        ];
        let program = before.program.as_deref().unwrap_or(Path::new(""));
        let ran = self
            .run(program, &args, ADD_LIMIT, true)
            .map_err(|e| (PhoneState::Failed, clean(&e.to_string())))?;
        if let Some(link) = ran.link {
            memory.link = Some((Instant::now(), link));
            return Err((PhoneState::HttpsOff, None));
        }

        let mut after = self.look(memory);
        if after.serve.is_err() {
            // Nobody can say then what is there now, so ask once more.
            after = self.look(memory);
        }
        let entry = after
            .entries()
            .iter()
            .find(|e| e.port == https_port && e.is_ours(port));
        let https = after.net.as_ref().map_or(true, |n| n.https);
        let name = |seen: &Seen| seen.serve.as_ref().ok().map(|s| s.name.clone());
        let rest = |seen: &Seen| seen.serve.as_ref().ok().map(|s| s.without(https_port));
        let untouched = name(before) == name(&after) && rest(before) == rest(&after);
        if https && untouched && entry.is_some_and(|e| !e.funnel) {
            return Ok(is_new);
        }
        if entry.is_some() && is_new {
            self.take_out(&after, https_port);
            memory.seen = None;
        }
        let said = ran.err.to_ascii_lowercase();
        let is_refusal = |text: &&str| said.contains(*text);
        if self.os != Os::Windows
            && ["access denied", "permission denied"]
                .iter()
                .any(is_refusal)
        {
            return Err((PhoneState::NoPermission, None));
        }
        if !https {
            memory.link = Some((Instant::now(), HTTPS_PAGE.to_string()));
            return Err((PhoneState::HttpsOff, None));
        }
        let message = match &after.serve {
            Err(trouble) => trouble.message(),
            Ok(_) if ran.timed_out => return Err((PhoneState::Timeout, None)),
            Ok(_) if !untouched => "its settings were changed at the same moment".to_string(),
            Ok(_) => clean(&ran.err).unwrap_or_else(|| "the address is not there".to_string()),
        };
        Err((PhoneState::Failed, Some(message)))
    }

    /// Takes back an entry that `add` made, unless somebody has changed it since.
    fn undo(&self, memory: &mut Memory, made: &PhoneAccess) {
        let now = self.look(memory);
        let is_same = now.serve.as_ref().is_ok_and(|s| s.name == made.host);
        let mut entries = now.entries().iter();
        if is_same && entries.any(|e| e.port == made.https_port && e.is_ours(made.local_port)) {
            self.take_out(&now, made.https_port);
            memory.seen = None;
        }
    }

    /// Removes "/" on this port and nothing else. Only for an entry that JeoBts made.
    fn take_out(&self, seen: &Seen, https_port: u16) -> Option<Ran> {
        let flag = format!("--https={https_port}");
        let args = ["serve", &flag, "--set-path=/", "off"];
        self.run(seen.program.as_deref()?, &args, REMOVE_LIMIT, false)
            .ok()
    }

    /// The second half of switching off, after `close`: removes the entry of JeoBts from
    /// Tailscale. One that was made by hand stays, and so does one that somebody changed since.
    /// `block` is what `close` gave back, `port` is where JeoBts listens.
    pub fn remove(&self, block: Option<&PhoneAccess>, port: u16) -> Option<Left> {
        let mut memory = self.memory();
        let local_port = block.map_or(port, |b| b.local_port);
        let is_here = |to: &str| [local_port, port].map(|p| local_target(to, p)) != [None; 2];
        let left = |https_port: u16, message: Option<String>| {
            let command = Some(format!(
                "tailscale serve --https={https_port} --set-path=/ off"
            ));
            Some(Left { command, message })
        };
        let seen = self.look(&mut memory);
        let (Ok(net), Ok(serve)) = (&seen.net, &seen.serve) else {
            // An entry made by hand is there or not; only one of JeoBts is sure to be there.
            let block = block.filter(|b| b.made_here)?;
            let trouble = seen.net.as_ref().err().or(seen.serve.as_ref().err());
            let message = match seen.program {
                None => Some(NO_PROGRAM.to_string()),
                Some(_) => trouble.map(Trouble::message),
            };
            return left(block.https_port, message);
        };
        let leads_here = |e: &&Entry| {
            let root = e.targets.iter().find(|(path, _)| path == "/");
            e.layer == Layer::Permanent
                && e.kind == Kind::Https
                && block.is_none_or(|b| b.https_port == e.port)
                && root.is_some_and(|(_, to)| is_here(to))
        };
        let Some(entry) = serve.entries.iter().find(leads_here) else {
            let is_old = |e: &Entry| {
                e.leftovers
                    .iter()
                    .any(|(path, to)| path == "/" && is_here(to))
            };
            let mut old = serve.entries.iter().filter(|e| is_old(e));
            let block = block.filter(|b| b.made_here && b.host != net.name)?;
            return old.any(|e| e.port == block.https_port).then(|| Left {
                command: None,
                message: Some(format!("it belongs to the old name {}", block.host)),
            });
        };
        let https_port = entry.port;
        let is_own = block.is_some_and(|b| b.made_here && b.host == net.name);
        if !is_own || !entry.is_ours(local_port) {
            return left(https_port, None);
        }
        let ran = self.take_out(&seen, https_port);
        let after = self.look(&mut memory);
        if after.serve.is_ok() && !after.entries().iter().any(|e| leads_here(&e)) {
            return None;
        }
        let said = ran.map_or(Trouble::Said(None), |ran| Trouble::of(&ran));
        left(https_port, Some(said.message()))
    }
}

/// The first half of switching off: forgets the public address, so that no phone gets in any
/// more. The caller takes it out of its memory too and then calls `remove` with the block that
/// was saved.
pub fn close(home: &BotHome) -> Result<Option<PhoneAccess>, StoreError> {
    let mut block = None;
    home.update_hosting_config(|config| {
        block = config.phone.take();
        Ok(config.public_origin.take().is_some() || block.is_some())
    })?;
    Ok(block)
}

pub(crate) fn something_answers(ip: IpAddr, port: u16) -> bool {
    TcpStream::connect_timeout(&SocketAddr::new(ip, port), PROBE_LIMIT).is_ok()
}

/// Only the JeoBts of `home` can prove that it is one. The owner is sent to its page, so the name
/// alone is not enough.
fn jeobts_answers(home: &BotHome, port: u16) -> bool {
    let Ok(nonce) = random_hex(32) else {
        return false;
    };
    let path = question(&nonce);
    let end = Instant::now() + HEALTH_LIMIT;
    let ask = || -> std::io::Result<Vec<u8>> {
        let place = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let mut stream = TcpStream::connect_timeout(&place, PROBE_LIMIT)?;
        stream.set_write_timeout(Some(HEALTH_LIMIT))?;
        let request = format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\n\r\n");
        stream.write_all(request.as_bytes())?;
        let mut reply = Vec::new();
        let mut part = [0; 1024];
        while reply.len() < 4096 {
            // No time left is an error too.
            let left = end.saturating_duration_since(Instant::now());
            stream.set_read_timeout(Some(left))?;
            match stream.read(&mut part)? {
                0 => break,
                n => reply.extend_from_slice(&part[..n]),
            }
        }
        Ok(reply)
    };
    ask().is_ok_and(|reply| {
        let reply = String::from_utf8_lossy(&reply);
        let body = reply.split_once("\r\n\r\n").map_or("", |(_, body)| body);
        let says: Value = serde_json::from_str(body).unwrap_or_default();
        let proof = says["proof"].as_str().unwrap_or_default();
        is_home_proof(home, port, &nonce, proof)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "my-mac.example.ts.net";
    const PORT: u16 = 4789;

    fn status_json() -> Value {
        json!({
            "Version": "1.102.2-t0abc",
            "BackendState": "Running",
            "CertDomains": [NAME],
            "Self": { "DNSName": "my-mac.example.ts.net.", "UserID": 7, "OS": "macOS" },
            "User": { "7": { "LoginName": "Owner@example.com" } },
            "Peer": {
                "a": { "OS": "iOS", "Online": true, "UserID": 7 },
                "b": { "OS": "windows", "Online": true, "UserID": 7 },
                "c": { "OS": "android", "Online": false, "UserID": 7 },
                "d": { "OS": "iOS", "Online": true, "UserID": 8, "ShareeNode": true },
            },
        })
    }

    /// "/" on `port` leads to `target`.
    fn web(name: &str, port: u16, target: &str) -> Value {
        json!({
            "TCP": { port.to_string(): { "HTTPS": true } },
            "Web": { format!("{name}:{port}"): { "Handlers": { "/": { "Proxy": target } } } },
        })
    }

    fn mine(port: u16) -> Value {
        web(NAME, port, "http://127.0.0.1:4789")
    }

    fn block() -> PhoneAccess {
        PhoneAccess {
            host: NAME.into(),
            https_port: 443,
            local_port: PORT,
            made_here: true,
            only_me: true,
            owner: account_key("owner@example.com").unwrap(),
        }
    }

    struct Case {
        status: Value,
        serve: Value,
        config: HostingConfigFile,
        fixed: Option<&'static str>,
        link: Option<&'static str>,
        /// Ports where a program of the owner answers.
        busy: &'static [u16],
        jeobts_at: Option<u16>,
        os: Os,
    }

    impl Case {
        fn new(serve: Value) -> Self {
            Self {
                status: status_json(),
                serve,
                config: HostingConfigFile::default(),
                fixed: None,
                link: None,
                busy: &[],
                jeobts_at: None,
                os: Os::MacOs,
            }
        }

        fn saved(serve: Value, change: impl Fn(&mut PhoneAccess)) -> Self {
            let mut block = block();
            change(&mut block);
            let config = HostingConfigFile {
                public_origin: Some(block.origin()),
                phone: Some(block),
                ..HostingConfigFile::default()
            };
            Self {
                config,
                ..Self::new(serve)
            }
        }

        fn by_hand(serve: Value, origin: &str) -> Self {
            let mut case = Self::new(serve);
            case.config.public_origin = Some(origin.into());
            case
        }

        fn net(self, path: &str, value: Value) -> Self {
            let mut status = self.status.clone();
            *status.pointer_mut(path).unwrap() = value;
            Self { status, ..self }
        }

        fn seen(&self) -> Seen {
            let net = read_net(&self.status.to_string()).ok_or(Trouble::Said(None));
            let name = net.as_ref().map(|n| n.name.clone()).unwrap_or_default();
            Seen {
                program: Some("/x/tailscale".into()),
                net,
                serve: read_serve(&self.serve.to_string(), &name).ok_or(Trouble::Said(None)),
            }
        }

        fn judge(&self, seen: &Seen) -> PhoneStatus {
            let own = Own {
                home: &BotHome::new(PathBuf::new()),
                port: PORT,
                config: &self.config,
                fixed: self.fixed,
            };
            let around = Around {
                link: self.link,
                answers: &|port| self.busy.contains(&port),
                jeobts_at: &|port| self.jeobts_at == Some(port),
            };
            decide(seen, &own, self.os, &around)
        }

        #[track_caller]
        fn gives(self, state: PhoneState) -> PhoneStatus {
            let status = self.judge(&self.seen());
            assert_eq!(status.state, state, "{status:?}");
            status
        }
    }

    #[test]
    fn a_state_of_tailscale_itself_comes_first() {
        use PhoneState::*;
        for (state, expected, linux) in [
            ("Starting", Working, None),
            ("Stopped", Off, Some("sudo tailscale up")),
            ("NeedsLogin", SignedOut, Some("sudo tailscale up")),
            ("NeedsMachineAuth", NeedsApproval, None),
            ("InUseOtherUser", OtherUser, None),
            (
                "NoState",
                NotRunning,
                Some("sudo systemctl start tailscaled"),
            ),
            (
                "Something new",
                NotRunning,
                Some("sudo systemctl start tailscaled"),
            ),
        ] {
            for os in [Os::MacOs, Os::Linux, Os::Windows] {
                // Even while an entry leads here and an address is saved.
                let mut case = Case::saved(mine(443), |_| {}).net("/BackendState", json!(state));
                case.os = os;
                let status = case.gives(expected);
                let linux = linux.filter(|_| os == Os::Linux);
                assert_eq!(status.command.as_deref(), linux, "{state}");
            }
        }
        let status = Case::new(json!({})).net("/BackendState", json!("NeedsMachineAuth"));
        let status = status.gives(NeedsApproval);
        assert_eq!(status.link.as_deref(), Some(MACHINES_PAGE));

        let status = Case::new(json!({}))
            .net("/Version", json!("1.50.1"))
            .gives(TooOld);
        assert_eq!(status.version.as_deref(), Some("1.50.1"));
        assert_eq!(status.link.as_deref(), Some(DOWNLOAD_PAGE));
        for new in [
            json!("1.52.0"),
            json!("2.0"),
            json!("built today"),
            json!(null),
        ] {
            Case::new(json!({})).net("/Version", new).gives(Ready);
        }
    }

    #[test]
    fn a_program_that_does_not_answer_has_a_state_too() {
        let case = Case::new(json!({}));
        let silent = Seen {
            net: Err(Trouble::Timeout),
            ..case.seen()
        };
        assert_eq!(case.judge(&silent).state, PhoneState::NotRunning);
        let said = "Tailscale already in use by PC\\somebody, pid 12";
        let other = Seen {
            net: Err(Trouble::Said(Some(said.into()))),
            ..silent.clone()
        };
        let status = case.judge(&other);
        assert_eq!(status.state, PhoneState::OtherUser);
        assert_eq!(status.message, None, "no name of another user");
        let none = Seen {
            program: None,
            ..silent
        };
        let status = case.judge(&none);
        assert_eq!(status.state, PhoneState::NotInstalled);
        assert_eq!(status.link.as_deref(), Some(DOWNLOAD_PAGE));

        let mut seen = case.seen();
        seen.serve = Err(Trouble::Timeout);
        assert_eq!(case.judge(&seen).state, PhoneState::Timeout);
        seen.serve = Err(Trouble::Said(None));
        let status = case.judge(&seen);
        assert_eq!(status.state, PhoneState::Failed);
        assert_eq!(status.message.as_deref(), Some("no usable answer"));
    }

    #[test]
    fn raw_forwarding_and_funnel_are_reported_before_anything_else() {
        let raw = |entry: Value| json!({ "TCP": { "8443": entry } });
        for (serve, command) in [
            (
                raw(json!({ "TCPForward": "127.0.0.1:4789" })),
                Some("tailscale serve --tcp=8443 off"),
            ),
            (
                raw(json!({ "TCPForward": "localhost:4789", "TerminateTLS": NAME })),
                Some("tailscale serve --tls-terminated-tcp=8443 off"),
            ),
            // "off" only finds permanent entries.
            (
                json!({ "Foreground": { "s1": raw(json!({ "TCPForward": "127.0.0.1:4789" })) } }),
                None,
            ),
            (
                json!({ "Services": { "svc:bots": raw(json!({ "TCPForward": "127.0.0.1:4789" })) } }),
                Some("tailscale serve --service=svc:bots --tcp=8443 off"),
            ),
        ] {
            let mut case = Case::saved(serve, |_| {});
            case.fixed = Some("https://bots.example.com");
            let status = case.gives(PhoneState::UnsafeForward);
            assert_eq!(status.port, Some(8443));
            assert_eq!(status.command.as_deref(), command);
            assert_eq!(status.in_terminal, command.is_none());
        }
        // Raw forwarding to something else is none of our business.
        Case::new(raw(json!({ "TCPForward": "127.0.0.1:5432" }))).gives(PhoneState::Ready);

        let mut funnel = mine(443);
        funnel["AllowFunnel"] = json!({ "my-mac.example.ts.net:443": true });
        let own = Case::saved(funnel.clone(), |_| {}).gives(PhoneState::FunnelOn);
        assert!(own.made_here && own.command.is_none() && !own.in_terminal);
        let terminal = Case::new(json!({ "Foreground": { "s1": funnel } }));
        let terminal = terminal.gives(PhoneState::FunnelOn);
        assert!(terminal.in_terminal && terminal.command.is_none() && !terminal.made_here);
        for case in [
            Case::new(funnel.clone()),
            Case::saved(funnel.clone(), |b| b.made_here = false),
            Case::saved(funnel.clone(), |b| b.https_port = 8443),
        ] {
            let by_hand = case.gives(PhoneState::FunnelOn);
            assert!(!by_hand.made_here);
            assert_eq!(
                by_hand.command.as_deref(),
                Some("tailscale funnel --https=443 off")
            );
        }
        funnel["AllowFunnel"] = json!({ "my-mac.example.ts.net:443": false });
        Case::saved(funnel, |_| {}).gives(PhoneState::On);
    }

    #[test]
    fn nothing_is_switched_on_yet() {
        let status = Case::new(json!({})).gives(PhoneState::Ready);
        assert_eq!(status.name.as_deref(), Some(NAME));
        assert_eq!(status.url.as_deref(), Some("https://my-mac.example.ts.net"));
        assert_eq!(
            (status.port, status.note, status.adopt),
            (Some(443), None, false)
        );
        assert_eq!((status.phones, status.phones_online), (2, 1));
        assert!(status.only_me_possible && !status.only_me && !status.made_here);

        let mut https_off = Case::new(json!({})).net("/CertDomains", json!(null));
        https_off.link = Some("https://login.tailscale.com/f/serve?node=n1");
        let status = https_off.gives(PhoneState::HttpsOff);
        assert_eq!(
            status.link.as_deref(),
            Some("https://login.tailscale.com/f/serve?node=n1")
        );
        Case::new(json!({}))
            .net("/CertDomains", json!(["other.example.ts.net"]))
            .gives(PhoneState::Ready);
        // Somebody agreed on that page.
        let mut https_on = Case::new(json!({}));
        https_on.link = Some("https://login.tailscale.com/f/serve?node=n1");
        assert_eq!(https_on.gives(PhoneState::Ready).link, None);
    }

    #[test]
    fn the_ports_of_the_owner_are_left_alone() {
        let blog = json!({
            "TCP": { "443": { "HTTPS": true } },
            "Web": { "my-mac.example.ts.net:443": { "Handlers": { "/blog": { "Proxy": "http://127.0.0.1:3000" } } } },
        });
        // JeoBts itself, but not as the whole address.
        let app = json!({
            "TCP": { "443": { "HTTPS": true } },
            "Web": { "my-mac.example.ts.net:443": { "Handlers": { "/app": { "Proxy": "http://127.0.0.1:4789" } } } },
        });
        let mut with_blog = mine(443);
        with_blog["Web"]["my-mac.example.ts.net:443"]["Handlers"]["/blog"] =
            json!({ "Proxy": "http://127.0.0.1:3000" });
        for serve in [
            blog,
            app,
            with_blog,
            json!({ "Foreground": { "s1": mine(443) } }),
            json!({ "TCP": { "443": { "TCPForward": "127.0.0.1:22" } } }),
            json!({ "TCP": { "443": { "HTTP": true } } }),
            json!({ "AllowFunnel": { "my-mac.example.ts.net:443": true } }),
            web(NAME, 443, "http://192.0.2.1:4789"),
            web(NAME, 443, "https+insecure://127.0.0.1:4789"),
            web(NAME, 443, "http://127.0.0.1:4789/app"),
            web("old-name.example.ts.net", 443, "http://127.0.0.1:3000"),
        ] {
            let status = Case::new(serve.clone()).gives(PhoneState::Ready);
            assert_eq!((status.port, status.adopt), (Some(8443), false), "{serve}");
            assert_eq!(
                (status.note, status.busy_port),
                (Some("port_busy"), Some(443))
            );
        }
        let mut program = Case::new(json!({}));
        program.busy = &[443, 8443];
        let status = program.gives(PhoneState::Ready);
        assert_eq!((status.port, status.busy_port), (Some(9443), Some(443)));
        let mut full = Case::new(json!({}));
        full.busy = &PHONE_HTTPS_PORTS;
        assert_eq!(full.gives(PhoneState::NoPort).port, None);
        // A service of the network has an address of its own, and a rest of an earlier name of
        // this computer that led here is no obstacle. Tailscale itself answers on that port.
        let mut rest = Case::new(web("old-name.example.ts.net", 443, "http://127.0.0.1:4789"));
        rest.busy = &[443];
        for free in [
            rest,
            Case::new(json!({ "Services": { "svc:blog": mine(443) } })),
        ] {
            assert_eq!(free.gives(PhoneState::Ready).port, Some(443));
        }
    }

    #[test]
    fn an_entry_made_by_hand_is_taken_over() {
        for target in [
            "http://127.0.0.1:4789",
            "http://localhost:4789/",
            "http://[::1]:4789",
        ] {
            let serve = web(NAME, 8443, target);
            let origin = "https://my-mac.example.ts.net:8443";
            for case in [
                Case::new(serve.clone()),
                Case::by_hand(serve.clone(), origin),
            ] {
                let status = case.gives(PhoneState::Ready);
                assert_eq!((status.port, status.adopt), (Some(8443), true), "{target}");
                assert_eq!(status.url.as_deref(), Some(origin));
            }
        }
        // The saved address decides between two of them.
        let mut two = mine(443);
        two["TCP"]["8443"] = json!({ "HTTPS": true });
        two["Web"]["my-mac.example.ts.net:8443"] =
            mine(8443)["Web"]["my-mac.example.ts.net:8443"].clone();
        let case = Case::by_hand(two, "https://my-mac.example.ts.net:8443");
        assert_eq!(case.gives(PhoneState::Ready).port, Some(8443));
    }

    #[test]
    fn another_address_is_never_replaced_silently() {
        let tunnel = "https://bots.example.com";
        for serve in [json!({}), mine(443)] {
            let status = Case::by_hand(serve, tunnel).gives(PhoneState::OtherAddress);
            assert_eq!(status.other.as_deref(), Some(tunnel));
            assert_eq!(status.port, Some(443), "where a change would lead");
            assert_eq!(status.objection(NAME, None), Some("address_exists"));
            assert_eq!(
                status.objection(NAME, Some("https://x.example.com")),
                Some("address_exists")
            );
            assert_eq!(status.objection(NAME, Some(tunnel)), None);
            assert_eq!(
                status.objection("old-name.example.ts.net", Some(tunnel)),
                Some("name_changed")
            );
        }
        // After `tailscale serve reset` the saved address is still the right one.
        let own = "https://my-mac.example.ts.net";
        Case::by_hand(json!({}), own).gives(PhoneState::Ready);
        // But not if another server of the owner answers there.
        let mut caddy = Case::by_hand(json!({}), own);
        caddy.busy = &[443];
        caddy.gives(PhoneState::OtherAddress);

        for (serve, fixed, state) in [
            (mine(443), tunnel, PhoneState::Fixed),
            (json!({}), own, PhoneState::Fixed),
            (mine(443), own, PhoneState::On),
        ] {
            let mut case = Case::by_hand(serve, own);
            case.fixed = Some(fixed);
            let status = case.gives(state);
            let other = Some(fixed).filter(|_| state == PhoneState::Fixed);
            assert_eq!(status.other.as_deref(), other);
        }
    }

    #[test]
    fn a_change_after_switching_on_is_noticed() {
        use PhoneState::*;
        let on = Case::saved(mine(443), |_| {}).gives(On);
        assert_eq!(on.url.as_deref(), Some("https://my-mac.example.ts.net"));
        assert!(on.made_here && on.only_me && !on.adopt && on.note.is_none());
        let mut busy = Case::saved(mine(8443), |b| b.https_port = 8443);
        busy.busy = &[443];
        let status = busy.gives(On);
        assert_eq!((status.port, status.busy_port), (Some(8443), Some(443)));

        let status = Case::saved(json!({}), |_| {}).gives(Gone);
        assert_eq!(status.port, Some(443), "the phones keep their address");
        let stolen = Case::saved(web(NAME, 443, "http://127.0.0.1:3000"), |_| {}).gives(Gone);
        assert_eq!(stolen.port, Some(8443));
        // Gone wins over no HTTPS: the link comes when the owner presses the button.
        Case::saved(json!({}), |_| {})
            .net("/CertDomains", json!([]))
            .gives(Gone);

        let old = "old-name.example.ts.net";
        let rest = web(old, 443, "http://127.0.0.1:4789");
        let status = Case::saved(rest, |b| b.host = old.into()).gives(AddressChanged);
        assert_eq!(status.old_name.as_deref(), Some(old));
        assert_eq!(
            (status.name.as_deref(), status.port),
            (Some(NAME), Some(443))
        );

        let user = "/User/7/LoginName";
        let other = json!("somebody@example.com");
        Case::saved(mine(443), |_| {})
            .net(user, other.clone())
            .gives(AccountChanged);
        Case::saved(mine(443), |b| b.only_me = false)
            .net(user, other)
            .gives(On);
        Case::saved(mine(443), |_| {})
            .net(user, json!(" OWNER@example.com "))
            .gives(On);

        let moved = || Case::saved(mine(443), |b| b.local_port = PORT);
        let elsewhere = || {
            let mut case = moved();
            case.serve = web(NAME, 443, "http://127.0.0.1:4800");
            case.config.phone.as_mut().unwrap().local_port = 4800;
            case
        };
        let status = elsewhere().gives(PortMoved);
        assert_eq!((status.old_port, status.port), (Some(4800), Some(443)));
        let mut window = elsewhere();
        window.jeobts_at = Some(4800);
        let status = window.gives(OtherWindow);
        assert_eq!(status.link.as_deref(), Some("http://127.0.0.1:4800"));
        // An entry made by hand is not written over, so another port is taken.
        let mut by_hand = elsewhere();
        by_hand.config.phone.as_mut().unwrap().made_here = false;
        assert_eq!(by_hand.gives(PortMoved).port, Some(8443));

        let look: Vec<PhoneState> = [On, Gone, AddressChanged, AccountChanged, PortMoved]
            .into_iter()
            .chain([OtherWindow, FunnelOn, UnsafeForward, Ready, Failed])
            .filter(|s| s.needs_look())
            .collect();
        assert_eq!(
            look,
            [
                Gone,
                AddressChanged,
                AccountChanged,
                FunnelOn,
                UnsafeForward
            ]
        );
    }

    #[test]
    fn an_account_is_only_known_by_its_hash() {
        let key = account_key("owner@example.com").unwrap();
        assert_eq!(key.len(), 32);
        assert_eq!(account_key(" Owner@Example.com "), Some(key.clone()));
        assert_eq!(key, sha256_hex(b"owner@example.com")[..32]);
        assert_eq!(account_key("  "), None);
        assert_eq!(account_key("주인@example.com"), None);

        for (path, value) in [
            ("/User/7/LoginName", json!("주인@example.com")),
            ("/User/7/LoginName", json!("tagged-devices")),
            ("/User", json!({})),
            ("/Self/UserID", json!(null)),
        ] {
            let status = Case::new(json!({}))
                .net(path, value)
                .gives(PhoneState::Ready);
            assert!(!status.only_me_possible, "{path}");
        }
        let mut tagged = Case::new(json!({}));
        tagged.status["Self"]["Tags"] = json!(["tag:server"]);
        assert!(!tagged.gives(PhoneState::Ready).only_me_possible);
    }

    #[test]
    fn missing_fields_and_nonsense_never_crash() {
        for bad in [
            "",
            "{",
            "[]",
            "null",
            "\"x\"",
            "{}",
            r#"{"BackendState":5}"#,
        ] {
            assert_eq!(read_net(bad), None, "{bad}");
        }
        for path in ["/Self", "/User", "/Peer", "/CertDomains", "/Version"] {
            for value in [json!(null), json!([]), json!("x"), json!(5)] {
                let status = Case::new(json!({})).net(path, value).status;
                assert!(read_net(&status.to_string()).is_some(), "{path}");
            }
        }
        for odd in ["bad name.ts.net", "<b>.ts.net", "이름.ts.net"] {
            let status = Case::new(json!({})).net("/Self/DNSName", json!(odd)).status;
            assert_eq!(read_net(&status.to_string()).unwrap().name, "");
        }
        for empty in ["null\n", "{}", r#"{"TCP":null,"Web":{}}"#] {
            assert!(
                read_serve(empty, NAME).unwrap().entries.is_empty(),
                "{empty}"
            );
        }
        for bad in [
            "",
            " \n",
            "{",
            "[]",
            "5",
            r#"{"TCP":{"x":{}}}"#,
            r#"{"Web":{"no-port":{}}}"#,
        ] {
            assert!(read_serve(bad, NAME).is_none(), "{bad}");
        }
    }

    #[test]
    fn only_a_link_of_tailscale_is_shown() {
        let good = "https://login.tailscale.com/f/serve?node=nExample1";
        assert_eq!(
            find_link(&format!("         {good}\n")).as_deref(),
            Some(good)
        );
        assert_eq!(
            find_link(&format!("{good}\x1b[0m<b>")).as_deref(),
            Some(good)
        );
        let long = format!("{LOGIN_SITE}{}", "a".repeat(1000));
        assert_eq!(find_link(&long).unwrap().len(), MAX_LINK_CHARS);
        for bad in [
            "https://login.tailscale.com.example.com/f/serve",
            "https://login.tailscale.com@example.com/",
            "http://login.tailscale.com/f/serve",
            "https://example.com/?https:login.tailscale.com/",
            "https://login.tailscale.com/",
            "https://login.tailscale.com/ f/serve",
        ] {
            assert_eq!(find_link(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_message_is_one_short_clean_line() {
        let text = "\nWarning: client version \"1.80\" != tailscaled server version \"1.82\"\n\
                    error: \x1b[1mno\x07 for owner@example.com\nmore\n";
        let message = clean(text).unwrap();
        assert!(message.starts_with("error: no for"), "{message}");
        assert!(!message.contains("owner@"), "{message}");
        assert_eq!(clean("Warning: old\n").as_deref(), Some("Warning: old"));
        assert_eq!(clean(&"x".repeat(999)).unwrap().len(), MAX_MESSAGE_CHARS);
        assert_eq!(clean(" \n\n"), None);
        // Nothing that a terminal acts on, that turns the text round or that nobody sees.
        let odd = "\x1b[0m\n\x1b]0;title\x07no\u{202e} way\u{200b}\u{9b}2J\r\n";
        assert_eq!(clean(odd).as_deref(), Some("no way"));
        let endless = "owner@example.com ".repeat(400_000);
        assert_eq!(clean(&endless).unwrap().len(), MAX_MESSAGE_CHARS);
    }

    #[test]
    fn only_full_paths_are_tried_and_the_app_comes_first() {
        let relative = ["", ".", "bin", "../bin"].map(PathBuf::from);
        let app = "Applications/Tailscale.app/Contents/MacOS/Tailscale";
        if cfg!(unix) {
            let mut path = relative.to_vec();
            path.extend(["/x/bin".into(), "/usr/local/bin".into()]);
            let show = |os, files: &[PathBuf]| -> Vec<String> {
                places(os, Some(Path::new("/home/me")), files, &path)
                    .iter()
                    .map(|p| p.to_string_lossy().into_owned())
                    .collect()
            };
            assert_eq!(
                show(Os::MacOs, &[]),
                [
                    &format!("/{app}"),
                    &format!("/home/me/{app}"),
                    "/x/bin/tailscale",
                    "/usr/local/bin/tailscale",
                    "/opt/homebrew/bin/tailscale",
                ]
            );
            assert_eq!(
                show(Os::Linux, &[])[..3],
                [
                    "/x/bin/tailscale",
                    "/usr/local/bin/tailscale",
                    "/usr/bin/tailscale"
                ]
            );
            assert_eq!(
                show(Os::Windows, &["/pf".into(), "/pf".into(), "pf".into()]),
                [
                    "/pf/Tailscale/tailscale.exe",
                    "/x/bin/tailscale.exe",
                    "/usr/local/bin/tailscale.exe",
                ]
            );
        }
        for os in [Os::MacOs, Os::Linux, Os::Windows] {
            let found = places(os, Some(Path::new("me")), &relative, &relative);
            assert!(found.iter().all(|p| p.is_absolute()), "{found:?}");
        }
    }

    #[test]
    fn a_test_never_starts_a_program_it_did_not_make() {
        for os in [Os::MacOs, Os::Linux] {
            let home = std::env::var_os("HOME").map(PathBuf::from);
            let mut found = places(os, home.as_deref(), &[], &[]);
            found.push("/bin/ls".into());
            assert!(!found.iter().any(|p| may_start(p, os)), "{found:?}");
        }
    }

    #[test]
    fn a_probe_tells_an_open_port_from_a_closed_one() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let here = IpAddr::from(Ipv4Addr::LOCALHOST);
        assert!(something_answers(here, port));
        // Nobody listens at the other end of a connection, and while it is open no other test can
        // get that port.
        let client = std::net::TcpStream::connect((here, port)).unwrap();
        assert!(!something_answers(
            here,
            client.local_addr().unwrap().port()
        ));
    }

    #[test]
    fn a_funnel_for_the_webhooks_alone_is_no_danger() {
        let funnel = |handlers: Value| {
            json!({
                "TCP": { "443": { "HTTPS": true } },
                "Web": { "my-mac.example.ts.net:443": { "Handlers": handlers } },
                "AllowFunnel": { "my-mac.example.ts.net:443": true },
            })
        };
        let slack = "/v1/channels/slack/events";
        let discord = "/v1/channels/discord/interactions";
        let to = |path: &str| json!({ "Proxy": format!("http://127.0.0.1:4789{path}") });
        let hooks = json!({ slack: to(slack), discord: to(discord) });
        let status = Case::new(funnel(hooks.clone())).gives(PhoneState::Ready);
        assert_eq!((status.port, status.busy_port), (Some(8443), Some(443)));
        for handlers in [
            json!({ "/": to("") }),
            json!({ slack: to("") }),
            json!({ slack: to(slack), "/v1": to("/v1") }),
        ] {
            Case::new(funnel(handlers)).gives(PhoneState::FunnelOn);
        }
        // The page is on another port, and all is well.
        let mut both = funnel(hooks);
        both["TCP"]["8443"] = json!({ "HTTPS": true });
        both["Web"]["my-mac.example.ts.net:8443"] =
            mine(8443)["Web"]["my-mac.example.ts.net:8443"].clone();
        Case::saved(both, |b| b.https_port = 8443).gives(PhoneState::On);
    }

    /// The page asks again every 3 seconds. The link must not go away while somebody agrees on
    /// the page behind it, whatever `start` was pressed for.
    #[test]
    fn the_link_stays_until_https_is_on() {
        let link = "https://login.tailscale.com/f/serve?node=n1";
        let old = "old-name.example.ts.net";
        for case in [
            Case::new(json!({})),
            Case::by_hand(json!({}), "https://bots.example.com"),
            Case::saved(json!({}), |_| {}),
            Case::saved(json!({}), |b| b.host = old.into()),
        ] {
            let mut off = case.net("/CertDomains", json!([]));
            assert_ne!(off.judge(&off.seen()).state, PhoneState::HttpsOff);
            off.link = Some(link);
            let status = off.judge(&off.seen());
            assert_eq!(status.state, PhoneState::HttpsOff, "{status:?}");
            assert_eq!(status.link.as_deref(), Some(link));
            // The other address is still not replaced without a word.
            let objection = status.other.as_ref().map(|_| "address_exists");
            assert_eq!(status.objection(NAME, None), objection);
            assert_eq!(status.objection(NAME, status.other.as_deref()), None);
        }
    }

    #[test]
    fn a_repair_keeps_the_address_of_the_phones() {
        let mut two = web(NAME, 443, "http://127.0.0.1:4800");
        two["TCP"]["8443"] = json!({ "HTTPS": true });
        two["Web"]["my-mac.example.ts.net:8443"] =
            mine(8443)["Web"]["my-mac.example.ts.net:8443"].clone();
        let status = Case::saved(two, |b| b.local_port = 4800).gives(PhoneState::PortMoved);
        assert_eq!((status.port, status.adopt), (Some(443), false));
    }

    #[test]
    fn a_name_that_cannot_be_saved_is_no_name() {
        let long = format!("{}.example.ts.net", "a.".repeat(200));
        for odd in ["a..b.ts.net", "-x.ts.net", "192.0.2.1", "localhost", &long] {
            let status = Case::new(json!({})).net("/Self/DNSName", json!(odd)).status;
            assert_eq!(read_net(&status.to_string()).unwrap().name, "", "{odd}");
        }
    }

    #[test]
    fn an_odd_service_name_is_not_put_into_a_command() {
        let raw = json!({ "TCP": { "8443": { "TCPForward": "127.0.0.1:4789" } } });
        for odd in [
            "svc:a; rm -rf ~",
            "svc:<b>",
            "svc:\u{1b}[2J",
            "svc:$(x)",
            "",
        ] {
            let status =
                Case::new(json!({ "Services": { odd: raw } })).gives(PhoneState::UnsafeForward);
            assert_eq!(status.command, None, "{odd:?}");
        }
    }

    #[test]
    fn a_slow_neighbour_does_not_hold_up_the_answer() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            while stream.write_all(b"x").is_ok() {
                std::thread::sleep(Duration::from_millis(100));
            }
        });
        let start = Instant::now();
        let home = BotHome::new(std::env::temp_dir().join("jbs-no-such-home"));
        assert!(!jeobts_answers(&home, port));
        assert!(start.elapsed() < HEALTH_LIMIT * 2, "{:?}", start.elapsed());
    }
}
