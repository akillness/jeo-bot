//! `jbs mobile`: phone access from the terminal.
//!
//! It asks the running JeoBts through the routes that the page uses, so what is allowed and what
//! happens in Tailscale is decided in one place. Only `off` also works without a server.

mod client;
mod words;

pub(crate) use client::{who_answers, Who};

use crate::host::Service;
use crate::{flag_value, has_flag, host, positionals, validate_flags};
use client::{page_status, request, Reply};
use jeo_bot_orch::home_proof::has_key;
use jeo_bot_orch::tailscale::{close, Left, Own, PhoneState, Tailscale, DOWNLOAD_PAGE, NO_PROGRAM};
use jeo_bot_orch::{qr, ui_token_path, ui_token_ports, DEFAULT_PORT, DEFAULT_UI_PORT};
use jeo_bot_store::{now_iso, BotHome};
use jeo_bot_types::HostingConfigFile;
use serde_json::{json, Value};
use std::collections::BTreeSet;
use std::ffi::OsString;
use std::io::{self, BufRead, IsTerminal, Write};
use std::time::{Duration, Instant};
use words::{fold, text, Lang};

const USAGE: &str = "usage: jbs mobile [start|status|off] [--port N] [--token-file <path> | --token-env <VAR>] [--yes] [--no-wait] [--plain] [--korean] [--json]";

const STATUS: &str = "/api/ui/hosting/phone";
const START: &str = "/api/ui/hosting/phone/start";
const STOP: &str = "/api/ui/hosting/phone/stop";
const HOSTING: &str = "/api/ui/hosting";
const PAIR_CODE: &str = "/api/ui/hosting/pair-code";

/// JeoBts itself waits for Tailscale while it answers.
const ASK_LIMIT: Duration = Duration::from_secs(20);
const STOP_LIMIT: Duration = Duration::from_secs(45);
/// How long `start` may take, with all looks before and after the command.
const WORK_LIMIT: Duration = Duration::from_secs(60);
/// How long to wait for somebody else who changes phone access right now.
const BUSY_LIMIT: Duration = Duration::from_secs(30);
/// JeoBts takes 120 requests in a minute, from the page and from here together.
const WORK_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 10 } else { 1000 });
const PHONE_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 30 } else { 3000 });
/// When a phone that does not come gets a hint.
const HINT_AFTER: Duration = Duration::from_secs(45);
/// After so many looks in a row something is wrong for good: JeoBts has ended, or Tailscale does
/// not lead to it any more.
const MAX_MISSED: u32 = 3;
/// Light modules on both sides of the QR code.
const QR_EDGE: usize = 8;
/// Lines longer than this are hard to read, however wide the window is.
const MAX_LINE: usize = 88;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Start,
    Status,
    Off,
}

struct Wish {
    action: Action,
    port: Option<u16>,
    token: Option<String>,
    yes: bool,
    no_wait: bool,
    json: bool,
    lang: Lang,
    /// What the owner gave to find this JeoBts, for the next command to copy.
    given: String,
}

impl Wish {
    fn read(args: &[String], lang: Lang) -> Result<Self, String> {
        validate_flags(
            args,
            &["--yes", "--no-wait", "--plain", "--korean", "--json"],
            &["--port", "--token-file", "--token-env"],
        )?;
        let words = positionals(args);
        let action = match words.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [] | ["start"] => Action::Start,
            ["status"] => Action::Status,
            ["off"] => Action::Off,
            _ => return Err(USAGE.to_string()),
        };
        let token = host::token_from_args(args, host::read_token)?;
        if token
            .as_ref()
            .is_some_and(|t| t.contains(char::is_whitespace))
        {
            return Err("the token must be one word on one line".to_string());
        }
        let mut given = String::new();
        for option in ["--port", "--token-file", "--token-env"] {
            if let Some(value) = flag_value(args, option) {
                given += &format!(" {option} {}", quoted(&value));
            }
        }
        if lang == Lang::Ko {
            given += " --korean";
        }
        Ok(Self {
            action,
            port: host::port_from_args(args)?,
            token,
            yes: has_flag(args, "--yes"),
            no_wait: has_flag(args, "--no-wait"),
            json: has_flag(args, "--json"),
            lang,
            given,
        })
    }
}

/// The terminal, or what stands in for it.
struct Screen<'a> {
    input: &'a mut dyn BufRead,
    out: &'a mut dyn Write,
    /// A person sees the questions and types the answers. Text from a pipe is no answer.
    is_terminal: bool,
    has_colours: bool,
    /// Columns and rows, if it is a window.
    size: Option<(usize, usize)>,
}

/// A value as a shell takes it back.
fn quoted(value: &str) -> String {
    let is_plain = |c: char| c.is_alphanumeric() || "/._-".contains(c);
    if value.chars().all(is_plain) {
        value.to_string()
    } else if cfg!(windows) {
        format!("\"{value}\"")
    } else {
        format!("'{}'", value.replace('\'', r"'\''"))
    }
}

/// Lines for a window. Without one they stay whole, so that a script finds what it looks for.
fn fitted(text: &str, size: Option<(usize, usize)>) -> String {
    match size {
        Some((columns, _)) => fold(text, columns.min(MAX_LINE)),
        None => text.to_string(),
    }
}

impl Screen<'_> {
    fn say(&mut self, text: &str) -> io::Result<()> {
        writeln!(self.out, "{}", fitted(text, self.size))
    }

    fn agrees(&mut self, question: &str, default: bool) -> io::Result<bool> {
        let choice = if default { "[Y/n]" } else { "[y/N]" };
        let question = fitted(&format!("{question} {choice}"), self.size);
        write!(self.out, "{question} ")?;
        Ok(match self.answer()?.as_deref() {
            Some("") => default,
            Some("y" | "yes" | "예" | "네") => true,
            _ => false,
        })
    }

    /// Is there room for a QR code, and a line below it?
    fn fits(&self, picture: &[String]) -> bool {
        let modules = picture.len() + QR_EDGE;
        !picture.is_empty()
            && self
                .size
                .is_none_or(|(columns, rows)| columns >= modules && rows > modules.div_ceil(2))
    }

    fn draw(&mut self, picture: &[String]) -> io::Result<()> {
        let code = qr::terminal(picture, self.has_colours);
        write!(self.out, "\n{code}")
    }

    /// The next line, or `None` if there is no more. A key that was only half deleted leaves
    /// bytes that are no text; that is no reason to break off.
    fn answer(&mut self) -> io::Result<Option<String>> {
        self.out.flush()?;
        let mut line = Vec::new();
        if self.input.read_until(b'\n', &mut line)? == 0 {
            writeln!(self.out)?;
            return Ok(None);
        }
        let line = String::from_utf8_lossy(&line);
        Ok(Some(line.trim().to_lowercase()))
    }
}

/// Why the command ends before everything is done.
enum Halt {
    /// Says what is left to do.
    Say(String),
    /// The same, because JeoBts could not be asked. `off` does not need it.
    Unasked(String),
    Io(io::Error),
}

impl From<io::Error> for Halt {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

type Done<T = ()> = Result<T, Halt>;

/// No JeoBts with a page was found.
struct Absent {
    /// Where it belongs, and who is there instead.
    port: u16,
    who: Who,
    /// The first port where it may be all the same: who listens there did not show who it is.
    unsure: Option<u16>,
}

/// What `off` knows about the JeoBts on the port after it did the work without it.
enum Rest {
    /// None of ours is there.
    Nobody,
    /// It could not be asked. The text says what that means.
    Unasked(String),
    /// It lets phones in whatever is saved. The text says where.
    StaysOpen(String),
}

fn lang(args: &[String]) -> Lang {
    match has_flag(args, "--korean") {
        true => Lang::Ko,
        false => Lang::En,
    }
}

pub(crate) fn help(args: &[String]) -> &'static str {
    words::help(lang(args))
}

pub(crate) fn handle_mobile(home: &BotHome, args: &[String]) -> Result<(), String> {
    let wish = Wish::read(args, lang(args))?;
    let (stdin, stdout) = (io::stdin(), io::stdout());
    let shows = stdout.is_terminal();
    let env = std::env::var_os;
    let window = |shows: bool| match crossterm::terminal::size() {
        Ok((columns, rows)) if shows && columns > 0 && rows > 0 => {
            Some((columns.into(), rows.into()))
        }
        _ => None,
    };
    let mut screen = Screen {
        is_terminal: stdin.is_terminal() && shows,
        has_colours: shows
            && !has_flag(args, "--plain")
            && takes_colours(env("NO_COLOR"), env("TERM"))
            && knows_colours(),
        size: window(shows),
        input: &mut stdin.lock(),
        out: &mut stdout.lock(),
    };
    let start_service = |port: u16| {
        let args = ["install", "--port", &port.to_string()].map(str::to_string);
        host::handle_service(home, &args)
    };
    let job = Job {
        home,
        wish: &wish,
        service: host::installed_service(home),
        start_service: &start_service,
    };
    match job.run(&mut screen) {
        Ok(()) => Ok(()),
        Err(Halt::Io(e)) => Err(e.to_string()),
        Err(Halt::Say(text) | Halt::Unasked(text)) => {
            let size = window(io::stderr().is_terminal());
            eprintln!("{}", fitted(&text, size));
            Err(String::new())
        }
    }
}

/// Not if the owner wants none (no-color.org), and not where the codes for them show as text.
fn takes_colours(no_color: Option<OsString>, term: Option<OsString>) -> bool {
    let is_unwanted = no_color.is_some_and(|value| !value.is_empty());
    !is_unwanted && term.is_none_or(|term| term != "dumb")
}

/// An old window on Windows shows the codes for colours as text.
#[cfg(windows)]
fn knows_colours() -> bool {
    crossterm::ansi_support::supports_ansi()
}

#[cfg(not(windows))]
fn knows_colours() -> bool {
    true
}

/// Phone access is on. A saved address of another tunnel is no phone access of ours.
fn is_on(config: &HostingConfigFile) -> bool {
    config.phone.is_some() || leads_to_tailscale(config.public_origin.as_deref())
}

/// Somebody who followed the guide of JeoBts 0.0.4 ran `tailscale serve` and saved the address by
/// hand.
fn leads_to_tailscale(origin: Option<&str>) -> bool {
    let host = origin.and_then(|o| o.strip_prefix("https://"));
    let name = host.and_then(|h| h.split(':').next());
    name.is_some_and(|name| name.ends_with(".ts.net"))
}

struct Job<'a> {
    home: &'a BotHome,
    wish: &'a Wish,
    service: Service,
    /// Does what `jbs service install` does.
    start_service: &'a dyn Fn(u16) -> Result<(), String>,
}

impl Job<'_> {
    fn run(&self, screen: &mut Screen<'_>) -> Done {
        match self.wish.action {
            Action::Start => self.start(screen),
            Action::Status => self.status(screen),
            Action::Off => self.off(screen),
        }
    }

    fn lang(&self) -> Lang {
        self.wish.lang
    }

    fn halt<T>(&self, en: impl Into<String>, ko: impl Into<String>) -> Done<T> {
        Err(Halt::Say(self.lang().of(en.into(), ko.into())))
    }

    fn unasked<T>(&self, en: impl Into<String>, ko: impl Into<String>) -> Done<T> {
        Err(Halt::Unasked(self.lang().of(en.into(), ko.into())))
    }

    /// For a person. A script gets one JSON and nothing else.
    fn tell(&self, screen: &mut Screen<'_>, en: &str, ko: &str) -> Done {
        if !self.wish.json {
            screen.say(self.lang().of(en, ko))?;
        }
        Ok(())
    }

    fn show(&self, screen: &mut Screen<'_>, text: &str) -> Done {
        self.tell(screen, text, text)
    }

    fn give_json(&self, screen: &mut Screen<'_>, status: &Value) -> Done {
        if self.wish.json {
            let mut status = status.clone();
            if let Some(status) = status.as_object_mut() {
                status.remove("csrf_token");
            }
            let status = serde_json::to_string_pretty(&status).unwrap_or_default();
            writeln!(screen.out, "{status}")?;
        }
        Ok(())
    }

    /// The command to run next, with the same way to this JeoBts.
    fn next(&self) -> String {
        format!("jbs mobile{}", self.wish.given)
    }

    /// Waits for a Tailscale that is just starting, or for somebody else who is at work.
    fn once_settled(
        &self,
        screen: &mut Screen<'_>,
        server: &Server<'_>,
        now: Value,
    ) -> Done<Value> {
        if now["state"] == "working" {
            self.tell(
                screen,
                "Tailscale is still busy. Waiting for it ...",
                "Tailscale이 아직 준비 중입니다. 기다리는 중 ...",
            )?;
            screen.out.flush()?;
        }
        server.settled(now)
    }

    /// Ends the command, because the owner has to do something first.
    fn stuck<T>(&self, screen: &mut Screen<'_>, status: &Value) -> Done<T> {
        self.give_json(screen, status)?;
        let mut says = words::problem(self.lang(), status);
        let again = words::again(self.lang(), status);
        if !again.is_empty() {
            says.push_str(&format!("\n\n{again}"));
        }
        Err(Halt::Say(says))
    }

    // -----------------------------------------------------------------------
    // Which JeoBts
    // -----------------------------------------------------------------------

    fn saved_port(&self) -> Option<u16> {
        let config = self.home.load_hosting_config().ok()??;
        config.phone.map(|phone| phone.local_port)
    }

    fn service_port(&self) -> Option<u16> {
        match self.service {
            Service::Ours(port) => port,
            Service::OfAnotherHome | Service::Missing => None,
        }
    }

    /// Where JeoBts belongs. A file `ui-<port>.token` does not count: that `jbs ui` may be long
    /// gone, and nobody wants a service on its port.
    fn own_port(&self) -> u16 {
        let port = self.wish.port.or_else(|| self.saved_port());
        port.or_else(|| self.service_port())
            .unwrap_or(DEFAULT_UI_PORT)
    }

    /// Where JeoBts may listen, the most likely place first.
    fn ports(&self) -> Vec<u16> {
        if let Some(port) = self.wish.port {
            return vec![port];
        }
        let mut ports: Vec<u16> = self.saved_port().into_iter().collect();
        ports.extend(self.service_port());
        // A plain `jbs ui` puts its port into the name of the file with its token.
        ports.extend(ui_token_ports(self.home));
        ports.extend([DEFAULT_UI_PORT, DEFAULT_PORT]);
        let mut seen = BTreeSet::new();
        ports.retain(|port| seen.insert(*port));
        ports
    }

    /// Only the JeoBts of this home gets its token. Who gives a token has named the server too.
    fn who(&self, port: u16) -> Who {
        let must_prove = self.wish.token.is_none();
        who_answers(port, must_prove.then_some(self.home))
    }

    /// The JeoBts with a page, or who answers instead where it belongs.
    fn find(&self) -> Result<u16, Absent> {
        self.find_on(self.ports())
    }

    fn find_on(&self, ports: Vec<u16>) -> Result<u16, Absent> {
        let own_port = self.own_port();
        let (mut instead, mut unsure) = (Who::Nobody, None);
        for port in ports {
            let mut who = self.who(port);
            if who == Who::JeoBts {
                match page_status(port) {
                    Some(200) => return Ok(port),
                    // `jbs serve` without `--ui` knows no such path and asks for its token.
                    Some(401 | 404) => {}
                    _ => who = Who::Silent,
                }
            }
            if port == own_port {
                instead = who;
            }
            if matches!(who, Who::Older | Who::Silent) {
                unsure.get_or_insert(port);
            }
        }
        Err(Absent {
            port: own_port,
            who: instead,
            unsure,
        })
    }

    /// Why the own JeoBts cannot prove that it is one, if that is so.
    fn broken_key(&self) -> Option<String> {
        let path = self.home.token_path();
        let there = std::fs::symlink_metadata(&path);
        if has_key(self.home) || there.is_err_and(|e| e.kind() == io::ErrorKind::NotFound) {
            return None;
        }
        let shown = path.display();
        Some(host::read_token(&path).err().unwrap_or_else(|| {
            self.lang().of(
                format!("The token in {shown} has fewer than 32 characters. That is too short to recognise your JeoBts by it. If JeoBts was started with that file, add --token-file with its path here."),
                format!("{shown} 파일의 토큰이 32자보다 짧아서 내 JeoBts인지 확인할 수 없습니다. JeoBts를 이 파일로 시작했다면 여기에도 --token-file과 경로를 붙이세요."),
            )
        }))
    }

    /// A file with a token cannot be used.
    fn broken_file<T>(&self, why: &str) -> Done<T> {
        self.unasked(
            format!("{why}\nIf that does not help, delete the file and start JeoBts again: it makes a new one."),
            format!("{why}\n해결되지 않으면 그 파일을 지우고 JeoBts를 다시 시작하세요. 새 파일이 만들어집니다."),
        )
    }

    fn not_here<T>(&self, port: u16, who: Who) -> Done<T> {
        let start = words::how_to_start(self.lang());
        if let Some(why) = self.broken_key().filter(|_| who == Who::Older) {
            return self.broken_file(&why);
        }
        match who {
            Who::Another => self.halt(
                format!("Port {port} belongs to another program, or to the JeoBts of another folder. It got no token.\nIf JeoBts runs on another port, add it: --port <n>\nIf it does not run, start it on a free port: jbs service install --port <n>"),
                format!("{port}번 포트에서는 다른 프로그램이나 다른 폴더의 JeoBts가 실행 중입니다. 토큰은 보내지 않았습니다.\nJeoBts가 다른 포트에서 실행 중이면 포트를 지정하세요: --port <n>\n실행 중이 아니면 빈 포트에서 시작하세요: jbs service install --port <n>"),
            ),
            Who::Older => self.halt(
                format!("The program on port {port} calls itself JeoBts, but it cannot show that it is yours. It got no token.\nIf it is your JeoBts, it is older than this command. Start it again: with `jbs service install` if it runs in the background, else end it and run `jbs ui`.\nIf not, start your own on a free port: jbs service install --port <n>"),
                format!("{port}번 포트의 프로그램은 JeoBts라고 하지만 내 것인지 확인할 수 없습니다. 토큰은 보내지 않았습니다.\n내 JeoBts라면 이 명령보다 오래된 버전입니다. 다시 시작하세요. 백그라운드에서 실행 중이면 `jbs service install`, 아니면 종료한 다음 `jbs ui`입니다.\n내 것이 아니면 빈 포트에서 시작하세요: jbs service install --port <n>"),
            ),
            Who::Silent => self.halt(
                format!("Something listens on port {port}, but it does not answer. If it is JeoBts, it is just ending or very busy: try again in a moment."),
                format!("{port}번 포트에서 응답이 없습니다. JeoBts라면 종료 중이거나 매우 바쁜 상태입니다. 잠시 후 다시 시도하세요."),
            ),
            Who::JeoBts => self.halt(
                format!("The JeoBts on port {port} runs without its page, and phones need the page.\nStart it with `jbs serve --ui`, or use `jbs ui`."),
                format!("{port}번 포트의 JeoBts는 웹 페이지 없이 실행 중입니다. 휴대폰에서는 웹 페이지가 필요합니다.\n`jbs serve --ui`로 시작하거나 `jbs ui`를 쓰세요."),
            ),
            // There is only one service, and installing it here would end the other.
            Who::Nobody if self.service == Service::OfAnotherHome => {
                let folder = self.home.root.display();
                self.halt(
                    format!("JeoBts is not running for {folder}. The background service of this computer belongs to another folder. Start this JeoBts in a terminal window that stays open, then run this command again:\n\n  jbs ui"),
                    format!("{folder} 폴더의 JeoBts가 실행 중이 아닙니다. 이 컴퓨터의 백그라운드 서비스는 다른 폴더의 것입니다. 열어 둘 터미널 창에서 시작한 다음 이 명령을 다시 실행하세요:\n\n  jbs ui"),
                )
            }
            Who::Nobody => self.halt(
                format!("JeoBts is not running. {start}"),
                format!("JeoBts가 실행 중이 아닙니다. {start}"),
            ),
        }
    }

    /// The port of a JeoBts that runs. In a terminal the owner may start one.
    fn find_or_start(&self, screen: &mut Screen<'_>) -> Done<u16> {
        let Absent { port, who, .. } = match self.find() {
            Ok(port) => return Ok(port),
            Err(absent) => absent,
        };
        let is_taken = self.service == Service::OfAnotherHome;
        if who != Who::Nobody || !self.asks(screen) || is_taken {
            return self.not_here(port, who);
        }
        let question = self.lang().of(
            "JeoBts is not running. Start it in the background now?",
            "JeoBts가 실행 중이 아닙니다. 지금 백그라운드에서 시작할까요?",
        );
        if !screen.agrees(question, true)? {
            return Err(Halt::Say(words::how_to_start(self.lang()).to_string()));
        }
        // A service that is installed already keeps its port.
        let port = self.wish.port.or(self.service_port()).unwrap_or(port);
        (self.start_service)(port).map_err(Halt::Say)?;
        self.show(screen, "")?;
        Ok(port)
    }

    fn asks(&self, screen: &Screen<'_>) -> bool {
        screen.is_terminal && !self.wish.json
    }

    /// The first answer about phone access also shows which token is the right one.
    fn sign_in(&self, port: u16) -> Done<(Server<'_>, Value)> {
        // One of the two files is enough: a plain `jbs ui` does not care about the other.
        let mut broken = None;
        let tokens = match &self.wish.token {
            Some(token) => vec![token.clone()],
            None => [self.home.token_path(), ui_token_path(self.home, port)]
                .iter()
                .filter(|path| path.exists())
                .filter_map(|path| match host::read_token(path) {
                    Ok(token) => Some(token),
                    Err(why) => {
                        broken.get_or_insert(why);
                        None
                    }
                })
                .collect(),
        };
        for token in tokens {
            let mut server = Server {
                job: self,
                port,
                token,
                csrf: String::new(),
            };
            let reply = server.send("GET", STATUS, None, ASK_LIMIT)?;
            if reply.status != 401 {
                let status = server.accept(reply)?;
                server.csrf = text(&status["csrf_token"]);
                return Ok((server, status));
            }
        }
        if self.wish.token.is_some() {
            return self.unasked(
                format!("The JeoBts on port {port} does not accept this token. It needs the one that it was started with."),
                format!("{port}번 포트의 JeoBts가 이 토큰을 받지 않습니다. JeoBts를 시작할 때 쓴 토큰이 필요합니다."),
            );
        }
        if let Some(why) = broken {
            return self.broken_file(&why);
        }
        self.unasked(
            "This JeoBts was started with a token of its own. Add the same --token-file or --token-env here.\nIf you gave it none, end it and start it again.",
            "이 JeoBts는 직접 정한 토큰으로 시작되었습니다. 여기에도 같은 --token-file 또는 --token-env를 붙이세요.\n토큰을 정한 적이 없으면 종료한 다음 다시 시작하세요.",
        )
    }

    // -----------------------------------------------------------------------
    // start
    // -----------------------------------------------------------------------

    fn start(&self, screen: &mut Screen<'_>) -> Done {
        let port = self.find_or_start(screen)?;
        let (server, status) = self.sign_in(port)?;
        let mut status = self.once_settled(screen, &server, status)?;
        // The name or the address can change while the owner reads the question.
        for _ in 0..3 {
            if status["state"] == "on" {
                break;
            }
            if !may_start(&status) {
                return self.stuck(screen, &status);
            }
            let Some(replace) = self.agree(screen, &status)? else {
                // The owner keeps the address of another tunnel. The code works there too.
                return self.connect_phone(screen, &server, &status);
            };
            let wish = json!({ "name": status["name"], "replace": replace });
            let reply = server.send("POST", START, Some(&wish), ASK_LIMIT)?;
            let is_outdated = ["name_changed", "address_exists", "phone_busy"]
                .iter()
                .any(|error| reply.body["error"] == *error);
            if is_outdated {
                std::thread::sleep(WORK_PAUSE);
                let now = server.accept(server.send("GET", STATUS, None, ASK_LIMIT)?)?;
                status = self.once_settled(screen, &server, now)?;
                continue;
            }
            let at_work = server.accept(reply)?;
            if status["adopt"] != true {
                self.tell(
                    screen,
                    "Making the address... This takes a few seconds.",
                    "주소를 만드는 중... 몇 초 걸립니다.",
                )?;
            }
            status = server.settled(at_work)?;
            break;
        }
        if status["state"] != "on" {
            return self.stuck(screen, &status);
        }
        self.connect_phone(screen, &server, &status)
    }

    /// Says what will happen, and asks where that cannot be taken back. Gives the address to
    /// replace, or `None` if the owner keeps that one.
    fn agree(&self, screen: &mut Screen<'_>, status: &Value) -> Done<Option<Value>> {
        let lang = self.lang();
        let other = status["other"].clone();
        let state = status["state"].as_str().unwrap_or_default();
        let name = text(&status["name"]);

        // `--yes` is about the public list only: these two decide who can still get in.
        let question = if other.is_string() {
            Some(lang.of("Change it to Tailscale?", "Tailscale로 바꿀까요?"))
        } else if state == "account_changed" {
            Some(lang.of("Use this account?", "이 계정을 쓸까요?"))
        } else {
            None
        };
        if let Some(question) = question {
            let mut about = status.clone();
            if other.is_string() {
                // `https_off` and a failure keep the other address too.
                about["state"] = json!("other_address");
            }
            let says = words::problem(lang, &about);
            if !self.asks(screen) {
                self.give_json(screen, status)?;
                let next = self.next();
                return self.halt(
                    format!("{says}\n\nTo decide, run this in a terminal: {next}"),
                    format!("{says}\n\n터미널에서 실행해 결정하세요: {next}"),
                );
            }
            self.show(screen, &says)?;
            let agreed = screen.agrees(question, false)?;
            self.show(screen, "")?;
            if !agreed && other.is_string() {
                return Ok(None);
            }
            if !agreed {
                return self.unchanged();
            }
        } else if matches!(
            state,
            "address_changed" | "port_moved" | "gone" | "funnel_on"
        ) {
            self.show(screen, &words::problem(lang, status))?;
            self.show(screen, "")?;
        }

        if status["adopt"] == true {
            self.show(screen, &words::adopted(lang, &name))?;
            return Ok(Some(other));
        }
        // The name of these is in the list already.
        if matches!(
            state,
            "account_changed" | "port_moved" | "gone" | "funnel_on"
        ) {
            return Ok(Some(other));
        }
        if status["only_me_possible"] == false {
            self.show(screen, words::everybody_sees_the_page(lang))?;
        }
        let says = words::public_name(lang, &name);
        if !self.wish.yes && !self.asks(screen) {
            self.give_json(screen, status)?;
            return self.halt(
                format!("{says}\n\nAdd --yes to agree to that."),
                format!("{says}\n\n동의하면 --yes를 붙여 다시 실행하세요."),
            );
        }
        self.show(screen, &says)?;
        if !self.wish.yes && !screen.agrees(lang.of("Continue?", "계속할까요?"), false)? {
            return self.unchanged();
        }
        Ok(Some(other))
    }

    fn unchanged<T>(&self) -> Done<T> {
        self.halt("Nothing was changed.", "아무것도 바꾸지 않았습니다.")
    }

    /// Shows a code, and waits until a device has used it.
    fn connect_phone(&self, screen: &mut Screen<'_>, server: &Server<'_>, status: &Value) -> Done {
        let lang = self.lang();
        let is_ours = status["state"] == "on";
        if is_ours && !status["install_qr"].is_null() {
            self.get_tailscale(screen, &status["install_qr"])?;
        }
        let known: Vec<Value> = server.devices()?.iter().map(|d| d["id"].clone()).collect();
        let code = server.accept(server.send("POST", PAIR_CODE, Some(&json!({})), ASK_LIMIT)?)?;
        let ends = Instant::now()
            + Duration::from_secs(code["expires_in_secs"].as_u64().unwrap_or_default());
        if self.wish.json {
            let mut status = status.clone();
            status["code"] = code["code"].clone();
            status["url"] = code["url"].clone();
            return self.give_json(screen, &status);
        }

        self.show(screen, "")?;
        if let Some(note) = words::busy_port(lang, status) {
            self.show(screen, &note)?;
        }
        let address = text(&status[if is_ours { "url" } else { "other" }]);
        let minutes = code["expires_in_secs"].as_u64().unwrap_or_default() / 60;
        let (typed, link) = (text(&code["code"]), text(&code["url"]));
        self.show(
            screen,
            &lang.of(
                format!("Address:  {address}\nCode:     {typed}   (valid for {minutes} minutes, works once)"),
                format!("주소:  {address}\n코드:  {typed}   ({minutes}분 동안 유효, 한 번만 사용)"),
            ),
        )?;
        let tailscale = match (is_ours, status["only_me"] == true) {
            (false, _) => "",
            (_, true) => lang.of(
                " Tailscale must be on there, with the same account.",
                " 휴대폰에서 같은 계정의 Tailscale이 켜져 있어야 합니다.",
            ),
            (_, false) => lang.of(
                " Tailscale must be on there.",
                " 휴대폰에서 Tailscale이 켜져 있어야 합니다.",
            ),
        };
        let picture = picture(&code["qr"]);
        let fits = screen.fits(&picture);
        let how = match fits {
            true => lang.of(
                format!("\nScan the code with the camera of your phone.{tailscale}"),
                format!("\n휴대폰 카메라로 코드를 스캔하세요.{tailscale}"),
            ),
            false => lang.of(
                format!("Link:     {link}\n\nOpen the link on your phone.{tailscale}"),
                format!("링크:  {link}\n\n휴대폰에서 링크를 여세요.{tailscale}"),
            ),
        };
        self.show(screen, &how)?;
        // A very long address has no picture at all.
        if !fits && !picture.is_empty() {
            self.tell(
                screen,
                "A larger window also shows a QR code.",
                "창을 키우면 QR 코드도 나옵니다.",
            )?;
        }
        if is_ours && status["phones"] != 0 && status["phones_online"] == 0 {
            self.tell(
                screen,
                "Tailscale is switched off on your phone. Open the Tailscale app there and switch it on.",
                "휴대폰의 Tailscale이 꺼져 있습니다. 휴대폰에서 Tailscale 앱을 열고 켜세요.",
            )?;
        }
        // The last thing: whatever comes above it moves out of a small window first.
        if fits {
            screen.draw(&picture)?;
        }
        if self.wish.no_wait {
            return Ok(());
        }
        self.tell(
            screen,
            "Waiting for your phone ...  (Ctrl+C stops the waiting, not the phone access)",
            "휴대폰을 기다리는 중 ...  (Ctrl+C를 눌러도 기다리기만 끝나고 휴대폰 접속은 그대로입니다)",
        )?;
        screen.out.flush()?;
        let status = self.wait_for_phone(screen, server, &known, ends, is_ours)?;
        let label = text(&status["newest_device"]["label"]);
        self.show(
            screen,
            &lang.of(format!("Connected: {label}"), format!("연결됨: {label}")),
        )?;
        if status["running_as_service"] == false {
            // On another port the address would lead nowhere.
            let install = format!("jbs service install --port {}", server.port);
            self.show(
                screen,
                &lang.of(
                    format!("JeoBts stops when you close its terminal window. To keep it running, end it there and run: {install}"),
                    format!("JeoBts의 터미널 창을 닫으면 JeoBts도 꺼집니다. 계속 켜 두려면 그 창에서 끝낸 다음 실행하세요: {install}"),
                ),
            )?;
        }
        Ok(())
    }

    /// No phone is in the network yet, so the link with the code could not be opened there.
    fn get_tailscale(&self, screen: &mut Screen<'_>, qr: &Value) -> Done {
        self.tell(
            screen,
            "\nNow Tailscale on your phone\nInstall Tailscale there and sign in with the same account as on this computer:",
            "\n이제 휴대폰에 Tailscale을 설치하세요\n휴대폰에 Tailscale을 설치하고 이 컴퓨터와 같은 계정으로 로그인하세요:",
        )?;
        self.show(screen, &format!("\n  {DOWNLOAD_PAGE}"))?;
        if self.wish.no_wait || !self.asks(screen) {
            return Ok(());
        }
        let picture = picture(qr);
        let fits = screen.fits(&picture);
        if fits {
            screen.draw(&picture)?;
        }
        let press = self.lang().of(
            "Press Enter when the phone is ready.",
            "휴대폰 준비가 끝나면 Enter를 누르세요.",
        );
        write!(screen.out, "{} ", fitted(press, screen.size))?;
        screen.answer()?;
        // A camera that sees two codes may take the wrong one, so this one moves out of the window.
        if let Some((_, rows)) = screen.size.filter(|_| fits) {
            write!(screen.out, "{}", "\n".repeat(rows))?;
        }
        Ok(())
    }

    fn wait_for_phone(
        &self,
        screen: &mut Screen<'_>,
        server: &Server<'_>,
        known: &[Value],
        ends: Instant,
        is_ours: bool,
    ) -> Done<Value> {
        let hint_at = Instant::now() + HINT_AFTER;
        let mut has_hint = false;
        let (mut missed, mut troubled) = (0, 0);
        loop {
            // The last look is after the end: the phone may have come in between.
            let is_last = Instant::now() >= ends;
            match server.send("GET", STATUS, None, ASK_LIMIT) {
                Ok(reply) if reply.status == 200 => {
                    missed = 0;
                    let status = reply.body;
                    let newest = &status["newest_device"]["id"];
                    if newest.is_string() && !known.contains(newest) {
                        return Ok(status);
                    }
                    if status["state"] == "ready" {
                        return self.halt(
                            "Phone access was switched off meanwhile.",
                            "그 사이에 휴대폰 접속이 꺼졌습니다.",
                        );
                    }
                    // An address of another tunnel does not need Tailscale.
                    let is_well =
                        !is_ours || status["state"] == "on" || status["state"] == "working";
                    troubled = if is_well { 0 } else { troubled + 1 };
                    if troubled >= MAX_MISSED {
                        self.show(screen, "")?;
                        return self.stuck(screen, &status);
                    }
                }
                // Another JeoBts is there now, with another token and without this code.
                Ok(reply) if reply.status == 401 => missed += 1,
                // Too much to do right now.
                Ok(_) => {}
                Err(_) if self.who(server.port) == Who::JeoBts => {}
                Err(_) => missed += 1,
            }
            if missed >= MAX_MISSED {
                return self.halt(
                    "JeoBts has ended, and this code with it. Start JeoBts and run this command again.",
                    "JeoBts가 종료되어 이 코드도 쓸 수 없습니다. JeoBts를 시작한 다음 이 명령을 다시 실행하세요.",
                );
            }
            if is_last {
                return self.halt(
                    "The code is over and no phone has come. For a new one, run this command again.",
                    "코드가 만료될 때까지 연결된 휴대폰이 없습니다. 새 코드를 받으려면 이 명령을 다시 실행하세요.",
                );
            }
            if !has_hint && Instant::now() >= hint_at {
                has_hint = true;
                self.tell(
                    screen,
                    "Does the page not open? Check that Tailscale is on, on the phone, with the same account. The very first time can take a minute.",
                    "페이지가 열리지 않나요? 휴대폰에서 Tailscale이 켜져 있고 같은 계정인지 확인하세요. 맨 처음에는 1분쯤 걸릴 수 있습니다.",
                )?;
            }
            std::thread::sleep(PHONE_PAUSE.min(ends.saturating_duration_since(Instant::now())));
        }
    }

    // -----------------------------------------------------------------------
    // status
    // -----------------------------------------------------------------------

    fn status(&self, screen: &mut Screen<'_>) -> Done {
        let lang = self.lang();
        let port = match self.find() {
            Ok(port) => port,
            Err(Absent {
                port,
                who: Who::Nobody,
                ..
            }) => {
                let saved = self.home.load_hosting_config().ok().flatten();
                if saved.is_some_and(|config| is_on(&config)) {
                    self.tell(
                        screen,
                        "Phone access: on, but no phone gets in right now",
                        "휴대폰 접속: 켜짐. 하지만 지금은 휴대폰에서 열 수 없습니다",
                    )?;
                }
                return self.not_here(port, Who::Nobody);
            }
            Err(Absent { port, who, .. }) => return self.not_here(port, who),
        };
        let (server, status) = self.sign_in(port)?;
        let status = self.once_settled(screen, &server, status)?;
        let hosting = server.accept(server.send("GET", HOSTING, None, ASK_LIMIT)?)?;
        self.give_json(screen, &status)?;

        let state = status["state"].as_str().unwrap_or_default();
        let by_jeobts = !hosting["config"]["phone"].is_null();
        let address = hosting["public_origin"].as_str();
        let is_on = by_jeobts || leads_to_tailscale(address);
        let needs_step = !matches!(state, "on" | "ready" | "other_address" | "fixed");
        let (en, ko) = match (is_on, address.is_some(), needs_step) {
            (true, _, true) => ("on, but something is wrong", "켜짐, 하지만 문제가 있습니다"),
            (true, ..) => ("on", "켜짐"),
            (_, true, _) => (
                "on, but not through Tailscale",
                "켜짐, Tailscale이 아닌 주소",
            ),
            _ => ("off", "꺼짐"),
        };
        self.tell(
            screen,
            &format!("Phone access: {en}"),
            &format!("휴대폰 접속: {ko}"),
        )?;
        if let Some(address) = address {
            let address = text(&json!(address));
            self.show(
                screen,
                &lang.of(
                    format!("Address:      {address}"),
                    format!("주소: {address}"),
                ),
            )?;
        }
        if is_on {
            let (en, ko) = match status["only_me"] == true {
                true => ("yes", "예"),
                false => ("no", "아니요"),
            };
            self.tell(
                screen,
                &format!("Only my Tailscale account: {en}"),
                &format!("내 Tailscale 계정만: {ko}"),
            )?;
        }
        let devices = hosting["devices"].as_array().cloned().unwrap_or_default();
        let devices: Vec<String> = devices.iter().map(|d| words::device(lang, d)).collect();
        if !devices.is_empty() {
            self.show(
                screen,
                &lang.of(
                    format!("Devices:      {}", devices.join("\n              ")),
                    format!("기기: {}", devices.join("\n      ")),
                ),
            )?;
        }
        if needs_step {
            let mut says = words::problem(lang, &status);
            let passes = matches!(state, "failed" | "timeout" | "working");
            let (what, action) = match (is_on, may_start(&status)) {
                (true, true) => (lang.of("To repair it:", "고치려면:"), ""),
                (_, false) if passes => (lang.of("To look again:", "다시 확인하려면:"), " status"),
                (_, true) if passes => (lang.of("To try again:", "다시 시도하려면:"), ""),
                // The phones get in again as soon as that is done.
                (true, false) => ("", ""),
                (false, _) => (
                    lang.of("After that, switch it on:", "그런 다음 켜려면:"),
                    "",
                ),
            };
            if !what.is_empty() {
                let next = format!("jbs mobile{action}{}", self.wish.given);
                says.push_str(&format!("\n\n{what} {next}"));
            }
            let gap = if self.wish.json { "" } else { "\n" };
            return Err(Halt::Say(format!("{gap}{says}")));
        }
        let next = self.next();
        if !is_on && address.is_none() {
            self.tell(
                screen,
                &format!("To switch it on: {next}"),
                &format!("켜려면: {next}"),
            )?;
        } else if devices.is_empty() && state == "fixed" {
            // `jbs mobile` itself does nothing with an address of `--public-origin`.
            self.tell(
                screen,
                "No device is connected yet. To connect one, make a code on the page of JeoBts, under \"Other ways to connect\".",
                "아직 연결된 기기가 없습니다. JeoBts 페이지의 '다른 연결 방법'에서 코드를 만들어 연결하세요.",
            )?;
        } else if devices.is_empty() {
            self.tell(
                screen,
                &format!("No device is connected yet. To connect one: {next}"),
                &format!("아직 연결된 기기가 없습니다. 연결하려면: {next}"),
            )?;
        }
        Ok(())
    }

    // -----------------------------------------------------------------------
    // off
    // -----------------------------------------------------------------------

    fn off(&self, screen: &mut Screen<'_>) -> Done {
        let (port, rest) = match self.find() {
            Ok(port) => match self.off_by_server(screen, port) {
                Ok(None) => return Ok(()),
                Ok(Some(address)) => (port, Rest::StaysOpen(self.stays_open(&address))),
                Err(Halt::Unasked(_)) => (port, Rest::Unasked(self.doubt(port))),
                Err(halt) => return Err(halt),
            },
            // Whoever answers there instead: phones must not reach that program either.
            Err(Absent { port, unsure, .. }) => (
                port,
                unsure.map_or(Rest::Nobody, |unsure| Rest::Unasked(self.doubt(unsure))),
            ),
        };
        self.off_without_server(screen, port, rest)
    }

    /// Gives an address of `--public-origin`: JeoBts keeps that one whatever it is asked, so
    /// nothing is done yet.
    fn off_by_server(&self, screen: &mut Screen<'_>, port: u16) -> Done<Option<String>> {
        let (server, status) = self.sign_in(port)?;
        let hosting = server.accept(server.send("GET", HOSTING, None, ASK_LIMIT)?)?;
        let origin = hosting["public_origin"].as_str();
        let phone = &hosting["config"]["phone"];
        if hosting["public_origin_source"] == "flag" {
            return Ok(Some(text(&hosting["public_origin"])));
        }
        if phone.is_null() && !leads_to_tailscale(origin) {
            let mut status = status;
            if status["adopt"] == true {
                self.look_again(&mut status, port);
            }
            status["left"] = json!(false);
            self.give_json(screen, &status)?;
            return self.off_already(screen, origin, &status).map(|()| None);
        }
        let made_at = phone["host"]
            .as_str()
            .filter(|_| phone["made_here"] == true);
        if screen.is_terminal {
            // A Tailscale that hangs takes a while.
            self.tell(
                screen,
                "Switching phone access off ...",
                "휴대폰 접속을 끄는 중 ...",
            )?;
        }
        let end = Instant::now() + BUSY_LIMIT;
        let answer = loop {
            let reply = server.send("POST", STOP, Some(&json!({})), STOP_LIMIT)?;
            if reply.body["error"] != "phone_busy" || Instant::now() >= end {
                break server.accept(reply)?;
            }
            std::thread::sleep(WORK_PAUSE);
        };
        self.give_json(screen, &answer)?;
        self.say_off(screen, &Rest::Nobody)?;
        let said = |key: &str| answer[key].as_str().map(str::to_string);
        let left = (answer["left"] == true).then(|| Left {
            command: said("command"),
            message: said("message"),
        });
        let devices = answer["devices"].as_u64().unwrap_or_default();
        self.say_what_stays(screen, left, made_at, devices as usize)?;
        Ok(None)
    }

    /// JeoBts reuses an answer of Tailscale for a moment, so an entry that it speaks of can be
    /// gone already. Its word stays if Tailscale does not answer here.
    fn look_again(&self, status: &mut Value, port: u16) {
        let config = self.home.load_hosting_config().ok().flatten();
        let now = Tailscale::from_env().status(&Own {
            home: self.home,
            port,
            config: &config.unwrap_or_default(),
            fixed: None,
        });
        if now.state != PhoneState::Ready {
            return;
        }
        if let (Some(status), Value::Object(now)) = (status.as_object_mut(), json!(now)) {
            status.extend(now);
        }
    }

    /// The same three steps as in the server. One that runs after all looks at the settings
    /// before it lets the next phone in.
    fn off_without_server(&self, screen: &mut Screen<'_>, port: u16, rest: Rest) -> Done {
        let broken = |e: jeo_bot_store::StoreError| {
            let says = self.broken_settings(&e.to_string());
            Halt::Say(self.lang().of(
                format!("Phone access could NOT be switched off. {says}"),
                format!("휴대폰 접속을 끄지 못했습니다. {says}"),
            ))
        };
        let config = self.home.load_hosting_config().map_err(broken)?;
        let config = config.unwrap_or_default();
        let is_on = is_on(&config);
        let block = match is_on {
            true => close(self.home).map_err(broken)?,
            false => None,
        };
        if is_on {
            self.say_off(screen, &rest)?;
            screen.out.flush()?;
        }
        let tailscale = Tailscale::from_env();
        let left = match is_on {
            true => tailscale.remove(block.as_ref(), port),
            false => None,
        };
        let devices = self.devices();
        let mut status = Value::Null;
        if self.wish.json || !is_on {
            let now = self.home.load_hosting_config().map_err(broken)?;
            let own = Own {
                home: self.home,
                port,
                config: &now.unwrap_or_default(),
                fixed: None,
            };
            status = json!(tailscale.status(&own));
            if let Some(left) = &left {
                status["command"] = json!(left.command);
                status["message"] = json!(left.message);
            }
            if let (Value::Null, Rest::Unasked(says) | Rest::StaysOpen(says)) =
                (&status["message"], &rest)
            {
                status["message"] = json!(says);
            }
            status["left"] = json!(left.is_some());
            status["devices"] = json!(devices);
            self.give_json(screen, &status)?;
        }
        let done = if is_on {
            let made = block.as_ref().filter(|block| block.made_here);
            let made_at = made.map(|block| block.host.as_str());
            self.say_what_stays(screen, left, made_at, devices)
        } else {
            let done = self.off_already(screen, config.public_origin.as_deref(), &status);
            if let Rest::Unasked(says) = &rest {
                self.show(screen, says)?;
            }
            done
        };
        match (rest, done) {
            (Rest::StaysOpen(says), Ok(())) => Err(Halt::Say(says)),
            (Rest::StaysOpen(says), Err(Halt::Say(more))) => {
                Err(Halt::Say(format!("{more}\n\n{says}")))
            }
            (_, done) => done,
        }
    }

    /// `hosting.json` cannot be read or saved.
    fn broken_settings(&self, why: &str) -> String {
        let file = self.home.hosting_config_path();
        let (file, why) = (file.display(), text(&json!(why)));
        self.lang().of(
            format!("JeoBts cannot read or save its settings in {file} ({why}).\nRepair that file or delete it, then run this command again. Without it phone access is off."),
            format!("JeoBts가 {file} 설정 파일을 읽거나 저장할 수 없습니다 ({why}).\n그 파일을 고치거나 지운 다음 이 명령을 다시 실행하세요. 파일이 없으면 휴대폰 접속은 꺼진 상태입니다."),
        )
    }

    /// How many devices are paired.
    fn devices(&self) -> usize {
        let Ok(devices) = self.home.open_db().and_then(|db| db.list_paired_devices()) else {
            return 0;
        };
        let now = now_iso();
        let is_valid = |d: &&_| {
            let d: &jeo_bot_types::PairedDevice = d;
            d.revoked_at.is_none() && d.expires_at > now
        };
        devices.iter().filter(is_valid).count()
    }

    fn off_already(&self, screen: &mut Screen<'_>, other: Option<&str>, status: &Value) -> Done {
        match other.map(|other| text(&json!(other))) {
            None => self.tell(
                screen,
                "Phone access is off already.",
                "휴대폰 접속은 이미 꺼져 있습니다.",
            )?,
            Some(other) => self.tell(
                screen,
            &format!("Phone access with Tailscale is off already.\nThe address {other} stays: it does not lead through Tailscale. You can remove it on the page of JeoBts, under \"Other ways to connect\"."),
            &format!("Tailscale을 통한 휴대폰 접속은 이미 꺼져 있습니다.\n{other} 주소는 Tailscale 주소가 아니라서 그대로 둡니다. JeoBts 페이지의 '다른 연결 방법'에서 지울 수 있습니다."),
            )?,
        }
        // Without a saved phone access nobody can tell whether JeoBts made this one.
        let port = status["port"].as_u64().filter(|_| status["adopt"] == true);
        let Some(port) = port else {
            return Ok(());
        };
        let command = format!("tailscale serve --https={port} --set-path=/ off");
        self.tell(
            screen,
            &format!("Tailscale still has an entry that leads to JeoBts. JeoBts does not know who made it, so it stays. To remove it:\n\n  {command}"),
            &format!("Tailscale에 JeoBts로 이어지는 설정이 남아 있습니다. 누가 만들었는지 알 수 없어 그대로 둡니다. 지우려면:\n\n  {command}"),
        )
    }

    /// The settings are changed, but the program on `port` could not be asked.
    fn doubt(&self, port: u16) -> String {
        self.lang().of(
            format!("The program on port {port} could not be asked. If it is your JeoBts, it follows this by itself. But if it is older than this command or was started with --public-origin, phones still get in there until you end it."),
            format!("{port}번 포트의 프로그램에는 직접 요청하지 못했습니다. 내 JeoBts라면 바뀐 설정을 스스로 따릅니다. 다만 이 명령보다 오래된 버전이거나 --public-origin으로 시작했다면 종료할 때까지 휴대폰에서 계속 들어올 수 있습니다."),
        )
    }

    fn stays_open(&self, address: &str) -> String {
        self.lang().of(
            format!("But JeoBts was started with `--public-origin {address}`, so it lets phones in at that address until you end it. Start it again without that."),
            format!("하지만 JeoBts가 `--public-origin {address}`로 시작되어, 종료할 때까지 이 주소로 오는 휴대폰을 계속 받습니다. 종료한 다음 그 옵션 없이 다시 시작하세요."),
        )
    }

    fn say_off(&self, screen: &mut Screen<'_>, rest: &Rest) -> Done {
        match rest {
            Rest::Nobody => self.tell(
                screen,
                "Phone access is off. Phones are shut out now.",
                "휴대폰 접속을 껐습니다. 이제 휴대폰에서 들어올 수 없습니다.",
            ),
            Rest::Unasked(says) => {
                self.tell(screen, "Phone access is off.", "휴대폰 접속을 껐습니다.")?;
                self.show(screen, says)
            }
            // What is still open comes last, with the exit code 1.
            Rest::StaysOpen(_) => self.tell(
                screen,
                "The saved phone access is off.",
                "저장된 휴대폰 접속을 껐습니다.",
            ),
        }
    }

    /// `left` is still in Tailscale. `made_at`: JeoBts had made an entry for this name.
    fn say_what_stays(
        &self,
        screen: &mut Screen<'_>,
        left: Option<Left>,
        made_at: Option<&str>,
        devices: usize,
    ) -> Done {
        let lang = self.lang();
        let failure = match left.map(|left| (left.command, left.message)) {
            Some((None, _)) => {
                let name = made_at.unwrap_or_default();
                self.tell(
                    screen,
                    &format!("Tailscale: the entry of JeoBts stays under {name}, an old name of this computer. It leads nowhere now. Only `tailscale serve reset` removes it, together with all your other entries."),
                    &format!("Tailscale: JeoBts가 만든 설정이 이 컴퓨터의 예전 이름 {name} 아래에 남아 있습니다. 지금은 어디로도 이어지지 않습니다. 지우는 방법은 `tailscale serve reset`뿐이며, 다른 설정도 모두 지워집니다."),
                )?;
                None
            }
            Some((Some(command), None)) => {
                self.tell(
                    screen,
                    &format!("Tailscale: the entry was made by hand, so it stays. To remove it:\n\n  {command}\n"),
                    &format!("Tailscale: 직접 만든 설정이라 그대로 둡니다. 지우려면:\n\n  {command}\n"),
                )?;
                None
            }
            Some((Some(command), Some(why))) => {
                let (command, why) = (text(&json!(command)), text(&json!(why)));
                let why = match why.as_str() {
                    NO_PROGRAM => lang.of(NO_PROGRAM, "Tailscale 프로그램을 찾지 못했습니다"),
                    why => why,
                };
                Some(lang.of(
                    format!("Tailscale: JeoBts could not remove its entry ({why}). To remove it yourself:\n\n  {command}"),
                    format!("Tailscale: JeoBts가 만든 설정을 지우지 못했습니다 ({why}). 직접 지우려면:\n\n  {command}"),
                ))
            }
            None if made_at.is_some() => {
                self.tell(
                    screen,
                    "Tailscale: the entry of JeoBts was removed.",
                    "Tailscale: JeoBts가 만든 설정을 지웠습니다.",
                )?;
                None
            }
            None => None,
        };
        if let Some(stay) = words::devices_stay(lang, devices) {
            self.show(screen, &stay)?;
        }
        match failure {
            Some(failure) => Err(Halt::Say(failure)),
            None => Ok(()),
        }
    }
}

/// The rows of a QR code; none if the text is too long for one.
fn picture(rows: &Value) -> Vec<String> {
    serde_json::from_value(rows.clone()).unwrap_or_default()
}

/// `start` can do something about this state.
fn may_start(status: &Value) -> bool {
    let is_repair = status["command"].is_null() && status["in_terminal"] != true;
    match status["state"].as_str().unwrap_or_default() {
        "ready" | "https_off" | "other_address" | "address_changed" | "account_changed"
        | "port_moved" | "gone" | "failed" | "timeout" | "no_permission" => {
            status["name"].is_string()
        }
        "funnel_on" => is_repair && status["name"].is_string(),
        _ => false,
    }
}

/// The running JeoBts, with a token that it accepts.
struct Server<'a> {
    job: &'a Job<'a>,
    port: u16,
    token: String,
    csrf: String,
}

impl Server<'_> {
    fn send(&self, method: &str, path: &str, body: Option<&Value>, limit: Duration) -> Done<Reply> {
        let gone = || {
            self.job.unasked(
                format!("JeoBts on port {} does not answer any more.", self.port),
                format!("{}번 포트의 JeoBts가 더 이상 응답하지 않습니다.", self.port),
            )
        };
        let late = || {
            self.job.unasked(
                "JeoBts did not answer in time. Try again in a moment.",
                "JeoBts가 제때 응답하지 않았습니다. 잠시 후 다시 시도하세요.",
            )
        };
        // JeoBts may have ended since the last request, and another program has its port now.
        if self.job.wish.token.is_none() {
            match self.job.who(self.port) {
                Who::JeoBts => {}
                Who::Silent => return late(),
                Who::Older | Who::Another | Who::Nobody => return gone(),
            }
        }
        let bearer = format!("Bearer {}", self.token);
        let headers = [
            ("Authorization", bearer.as_str()),
            ("X-Jeo-Csrf-Token", self.csrf.as_str()),
        ];
        use io::ErrorKind::{TimedOut, WouldBlock};
        match request(self.port, method, path, &headers, body, limit) {
            Ok(reply) => Ok(reply),
            Err(e) if matches!(e.kind(), TimedOut | WouldBlock) => late(),
            Err(_) => gone(),
        }
    }

    /// The JSON of a good answer, or why JeoBts refused.
    fn accept(&self, reply: Reply) -> Done<Value> {
        if (200..300).contains(&reply.status) {
            return Ok(reply.body);
        }
        let (en, ko) = match reply.body["error"].as_str().unwrap_or_default() {
            "phone_busy" => (
                "Phone access is being changed right now. Try again in a moment.".into(),
                "휴대폰 접속 설정을 바꾸는 중입니다. 잠시 후 다시 시도하세요.".into(),
            ),
            "not_on_local_address" => (
                "Tailscale leads to 127.0.0.1. Start JeoBts without --host to use it on a phone.".into(),
                "Tailscale은 127.0.0.1로 연결됩니다. 휴대폰에서 쓰려면 --host 없이 JeoBts를 시작하세요.".into(),
            ),
            "invalid_hosting_config" | "hosting_store_error" => {
                let why = reply.body["message"].as_str().unwrap_or_default();
                let says = self.job.broken_settings(why);
                (format!("Nothing was changed. {says}"), format!("아무것도 바뀌지 않았습니다. {says}"))
            }
            _ if reply.status == 429 => return self.job.unasked(
                "JeoBts gets too many requests right now. Try again in a minute.",
                "지금 JeoBts에 요청이 너무 많습니다. 1분 뒤에 다시 시도하세요.",
            ),
            _ if reply.status == 404 => return self.job.unasked(
                "The JeoBts that is running is older than this command. Start it again: with `jbs service install` if it runs in the background, else `jbs ui`.",
                "실행 중인 JeoBts가 이 명령보다 오래된 버전입니다. 다시 시작하세요. 백그라운드에서 실행 중이면 `jbs service install`, 아니면 `jbs ui`입니다.",
            ),
            error => {
                let said = match reply.body["message"].as_str() {
                    Some(message) => text(&json!(message)),
                    None => text(&json!(format!("{} {error}", reply.status))),
                };
                return self.job.unasked(
                    format!("JeoBts refused: {said}"),
                    format!("JeoBts가 거절했습니다: {said}"),
                );
            }
        };
        self.job.halt::<Value>(en, ko)
    }

    /// Waits until JeoBts, or Tailscale, has done what it is at.
    fn settled(&self, mut status: Value) -> Done<Value> {
        let end = Instant::now() + WORK_LIMIT;
        while status["state"] == "working" && Instant::now() < end {
            std::thread::sleep(WORK_PAUSE);
            status = self.accept(self.send("GET", STATUS, None, ASK_LIMIT)?)?;
        }
        Ok(status)
    }

    /// The paired devices, the newest first.
    fn devices(&self) -> Done<Vec<Value>> {
        let hosting = self.accept(self.send("GET", HOSTING, None, ASK_LIMIT)?)?;
        Ok(hosting["devices"].as_array().cloned().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests;
