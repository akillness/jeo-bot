//! What `jbs mobile` says, in English and Korean. The sentences about a state are those of the
//! page, with a command where the page has a button.

use jeo_bot_policy::strip_ansi_bidi_and_controls;
use jeo_bot_store::local_time;
use ratatui::text::Span;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Lang {
    En,
    Ko,
}

impl Lang {
    pub(super) fn of<T>(self, en: T, ko: T) -> T {
        match self {
            Self::En => en,
            Self::Ko => ko,
        }
    }
}

/// A text of an answer on one line, without anything that moves the cursor.
pub(super) fn text(value: &Value) -> String {
    let text = match value {
        Value::String(text) => text.clone(),
        Value::Null => String::new(),
        other => other.to_string(),
    };
    strip_ansi_bidi_and_controls(&text)
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// `text` in lines of at most `width` columns, broken at spaces. A word is never cut: half an
/// address cannot be copied. A line that starts with a space is a command and stays whole; what
/// stands behind it in a second column goes below it.
pub(super) fn fold(text: &str, width: usize) -> String {
    let columns = |text: &str| Span::raw(text).width();
    let fill = |line: &str, indent: &str| {
        let (mut rows, mut row) = (String::new(), indent.to_string());
        for word in line.split(' ') {
            let is_first = row.len() == indent.len();
            if !is_first && columns(&row) + 1 + columns(word) > width {
                rows += row.trim_end();
                rows.push('\n');
                row = indent.to_string();
            } else if !is_first {
                row.push(' ');
            }
            row += word;
        }
        rows + &row
    };
    let lines = text.split('\n').map(|line| {
        if columns(line) <= width {
            return line.to_string();
        }
        if !line.starts_with(' ') {
            return fill(line, "");
        }
        let start = line.len() - line.trim_start().len();
        match line[start..].split_once("   ") {
            Some((command, about)) => {
                let about = fill(about.trim_start(), "      ");
                format!("{}{command}\n{about}", &line[..start])
            }
            None => line.to_string(),
        }
    });
    lines.collect::<Vec<_>>().join("\n")
}

/// What stands in the way: title, text and the one next step.
pub(super) fn problem(lang: Lang, status: &Value) -> String {
    let get = |key: &str| text(&status[key]);
    let state = get("state");
    let (name, port, other) = (get("name"), get("port"), get("other"));
    let (old_name, old_port) = (get("old_name"), get("old_port"));
    let message = get("message");
    let is_linux_step = !status["command"].is_null();
    let run_this = lang.of("Run this on this computer:", "이 컴퓨터에서 실행하세요:");
    let mut command = get("command");

    let (title, body): (String, String) = match state.as_str() {
        "not_installed" => lang.of(
            (
                "Tailscale is missing on this computer".into(),
                "Tailscale connects your own devices privately. Install it here and on your phone, and sign in with the same account on both.".into(),
            ),
            (
                "이 컴퓨터에 Tailscale이 없습니다".into(),
                "Tailscale은 내 기기끼리만 안전하게 이어 주는 앱입니다. 이 컴퓨터와 휴대폰에 설치하고 같은 계정으로 로그인하세요.".into(),
            ),
        ),
        "too_old" => {
            let version = get("version");
            lang.of(
                (
                    "Tailscale is too old".into(),
                    format!("JeoBts needs version 1.52 or newer. This computer has {version}."),
                ),
                (
                    "Tailscale 버전이 낮습니다".into(),
                    format!("1.52 이상이 필요합니다. 이 컴퓨터의 버전은 {version}입니다."),
                ),
            )
        }
        "not_running" => lang.of(
            (
                "Tailscale is not running".into(),
                match is_linux_step {
                    true => run_this.into(),
                    false => "Open the Tailscale app on this computer.".into(),
                },
            ),
            (
                "Tailscale이 실행 중이 아닙니다".into(),
                match is_linux_step {
                    true => run_this.into(),
                    false => "이 컴퓨터에서 Tailscale 앱을 여세요.".into(),
                },
            ),
        ),
        "off" => lang.of(
            (
                "Tailscale is switched off".into(),
                match is_linux_step {
                    true => run_this.into(),
                    false => "Switch it on in the Tailscale menu of this computer.".into(),
                },
            ),
            (
                "Tailscale이 꺼져 있습니다".into(),
                match is_linux_step {
                    true => run_this.into(),
                    false => "이 컴퓨터의 Tailscale 메뉴에서 켜세요.".into(),
                },
            ),
        ),
        "signed_out" => lang.of(
            (
                "Nobody is signed in to Tailscale".into(),
                "Sign in on this computer. Use the same account on your phone.".into(),
            ),
            (
                "Tailscale에 로그인되어 있지 않습니다".into(),
                "이 컴퓨터에서 로그인하세요. 휴대폰에서도 같은 계정을 쓰세요.".into(),
            ),
        ),
        "needs_approval" => lang.of(
            (
                "This computer waits for approval".into(),
                "An admin of your Tailscale network has to approve it, in the list of computers:".into(),
            ),
            (
                "이 컴퓨터는 승인을 기다리고 있습니다".into(),
                "Tailscale 네트워크의 관리자가 컴퓨터 목록에서 승인해야 합니다:".into(),
            ),
        ),
        "other_user" => lang.of(
            (
                "Another Windows user is using Tailscale".into(),
                "Sign that user out of Tailscale.".into(),
            ),
            (
                "다른 Windows 사용자가 Tailscale을 쓰고 있습니다".into(),
                "그 사용자를 Tailscale에서 로그아웃하세요.".into(),
            ),
        ),
        "https_off" => lang.of(
            (
                "One click at Tailscale is missing".into(),
                "Your network does not allow secure addresses yet. Open this page and agree. You need this only once, and only an owner or admin of the network can do it. You can switch off \"Funnel\" there: JeoBts never uses it.".into(),
            ),
            (
                "Tailscale에서 한 번만 허용하면 됩니다".into(),
                "아직 이 네트워크에서 보안 주소를 쓸 수 없습니다. 이 페이지를 열고 동의하세요. 한 번만 하면 되고, 네트워크의 소유자나 관리자만 할 수 있습니다. 그 페이지의 'Funnel'은 꺼도 됩니다. JeoBts는 쓰지 않습니다.".into(),
            ),
        ),
        "no_permission" => lang.of(
            (
                "Tailscale does not listen to this user".into(),
                "Run this once on this computer. After that, this user can manage Tailscale here without a password.".into(),
            ),
            (
                "이 사용자는 Tailscale을 바꿀 수 없습니다".into(),
                "이 컴퓨터에서 한 번 실행하세요. 이후 이 사용자는 비밀번호 없이 이 컴퓨터의 Tailscale을 관리할 수 있습니다.".into(),
            ),
        ),
        "no_port" => lang.of(
            (
                "No free port".into(),
                "The ports 443, 8443, 9443 and 10443 are all in use. Free one of them, or type an address yourself on the page of JeoBts, under \"Other ways to connect\".".into(),
            ),
            (
                "빈 포트가 없습니다".into(),
                "443, 8443, 9443, 10443번 포트를 모두 쓰고 있습니다. 하나를 비우거나, JeoBts 페이지의 '다른 연결 방법'에서 주소를 직접 입력하세요.".into(),
            ),
        ),
        "other_address" => lang.of(
            (
                "JeoBts already has an address".into(),
                format!("It is {other}. JeoBts can have only one. If you change it, the devices that use it have to connect again."),
            ),
            (
                "이미 저장된 주소가 있습니다".into(),
                format!("현재 주소는 {other}입니다. 주소는 하나만 쓸 수 있습니다. 바꾸면 그 주소를 쓰던 기기는 다시 연결해야 합니다."),
            ),
        ),
        "fixed" => lang.of(
            (
                "The address was set at the start".into(),
                format!("JeoBts was started with `--public-origin {other}`. Start it without that to use `jbs mobile`."),
            ),
            (
                "시작할 때 주소가 정해졌습니다".into(),
                format!("JeoBts가 `--public-origin {other}`로 시작되었습니다. `jbs mobile`을 쓰려면 그 옵션 없이 다시 시작하세요."),
            ),
        ),
        "working" => lang.of(
            (
                "Tailscale is still busy".into(),
                "It has not said how things stand yet.".into(),
            ),
            (
                "Tailscale이 아직 준비 중입니다".into(),
                "아직 상태를 알려 주지 않았습니다.".into(),
            ),
        ),
        "address_changed" => lang.of(
            (
                "This computer has a new name".into(),
                format!("It was {old_name}. Now it is {name}. Your phones have to scan a new code."),
            ),
            (
                "이 컴퓨터의 이름이 바뀌었습니다".into(),
                format!("이전 이름은 {old_name}, 지금은 {name}입니다. 휴대폰에서 새 코드를 스캔해야 합니다."),
            ),
        ),
        "account_changed" => lang.of(
            (
                "Tailscale uses another account now".into(),
                "Phones with the earlier account are refused.".into(),
            ),
            (
                "Tailscale 계정이 바뀌었습니다".into(),
                "이전 계정의 휴대폰은 들어올 수 없습니다.".into(),
            ),
        ),
        "port_moved" => lang.of(
            (
                "JeoBts moved to another port".into(),
                format!("The address of the phone still leads to port {old_port}."),
            ),
            (
                "JeoBts의 포트가 바뀌었습니다".into(),
                format!("휴대폰 주소가 아직 {old_port}번 포트로 연결됩니다."),
            ),
        ),
        "other_window" => {
            command = format!("jbs mobile --port {old_port}{}", lang.of("", " --korean"));
            lang.of(
                (
                    "Phones use the other JeoBts window".into(),
                    format!("It runs on port {old_port}. Ask that one:"),
                ),
                (
                    "휴대폰은 다른 JeoBts 창에 연결됩니다".into(),
                    format!("{old_port}번 포트에서 실행 중입니다. 그쪽에 물어보세요:"),
                ),
            )
        }
        "gone" => lang.of(
            (
                "The address was removed from Tailscale".into(),
                "Your phones cannot open JeoBts now.".into(),
            ),
            (
                "Tailscale에서 주소가 삭제되었습니다".into(),
                "지금은 휴대폰에서 JeoBts를 열 수 없습니다.".into(),
            ),
        ),
        "funnel_on" | "unsafe_forward" => {
            let step = match (status["in_terminal"] == true, command.is_empty()) {
                (true, _) => lang.of(
                    " It was started in a terminal window and ends when you close that window.",
                    " 터미널 창에서 시작한 설정이라 그 창을 닫으면 사라집니다.",
                ),
                (_, false) => lang.of(" Run this first:", " 먼저 실행하세요:"),
                (_, true) => "",
            };
            let (title, body) = if state == "funnel_on" {
                lang.of(
                    (
                        "This address is open to the whole internet",
                        format!("Tailscale Funnel is on for port {port}. JeoBts turns those visitors away."),
                    ),
                    (
                        "이 주소가 인터넷 전체에 열려 있습니다",
                        format!("{port}번 포트에 Tailscale Funnel이 켜져 있습니다. JeoBts는 그런 방문자를 막고 있습니다."),
                    ),
                )
            } else {
                lang.of(
                    (
                        "Tailscale hides who is visiting",
                        format!("Port {port} passes raw data to JeoBts. Visitors then look like this computer."),
                    ),
                    (
                        "누가 접속하는지 알 수 없는 설정입니다",
                        format!("{port}번 포트가 데이터를 그대로 JeoBts에 넘깁니다. 그러면 방문자가 이 컴퓨터로 보입니다."),
                    ),
                )
            };
            (title.into(), format!("{body}{step}"))
        }
        "timeout" => lang.of(
            (
                "That did not work".into(),
                "Tailscale did not answer in time.".into(),
            ),
            (
                "실패했습니다".into(),
                "Tailscale이 제때 응답하지 않았습니다.".into(),
            ),
        ),
        // Also what is left as it was, although JeoBts tried.
        _ if message.is_empty() => lang.of(
            ("That did not work".into(), "Tailscale gave no reason.".into()),
            ("실패했습니다".into(), "Tailscale이 이유를 알려 주지 않았습니다.".into()),
        ),
        _ => lang.of(
            ("That did not work".into(), format!("Tailscale said: \"{message}\"")),
            ("실패했습니다".into(), format!("Tailscale의 응답: \"{message}\"")),
        ),
    };
    let mut lines = format!("{title}\n{body}");
    for step in [command, get("link")] {
        if !step.is_empty() {
            lines.push_str(&format!("\n\n  {step}"));
        }
    }
    lines
}

/// The last line behind a problem that stopped the command.
pub(super) fn again(lang: Lang, status: &Value) -> &'static str {
    let has_step = !status["command"].is_null() || status["in_terminal"] == true;
    match status["state"].as_str().unwrap_or_default() {
        "fixed" | "other_window" => "",
        "failed" | "timeout" | "working" | "ready" => lang.of(
            "Run this command again to try once more.",
            "이 명령을 다시 실행하면 한 번 더 시도합니다.",
        ),
        "gone" | "address_changed" | "account_changed" | "port_moved" | "funnel_on"
            if !has_step =>
        {
            lang.of(
                "Run this command again to repair it.",
                "이 명령을 다시 실행하면 고칩니다.",
            )
        }
        _ => lang.of(
            "Then run this command again.",
            "그런 다음 이 명령을 다시 실행하세요.",
        ),
    }
}

pub(super) fn public_name(lang: Lang, name: &str) -> String {
    lang.of(
        format!("The name {name} is written into a public list, like the name of every secure website. It cannot be taken back. Nobody can open JeoBts with it."),
        format!("모든 보안 웹사이트처럼 {name} 이름이 공개 목록에 기록됩니다. 되돌릴 수 없습니다. 이 이름만으로는 아무도 JeoBts를 열 수 없습니다."),
    )
}

pub(super) fn adopted(lang: Lang, name: &str) -> String {
    lang.of(
        format!("Tailscale already leads to JeoBts at {name}. Nothing changes there, and connected devices stay connected."),
        format!("Tailscale이 이미 {name} 주소로 JeoBts에 연결되어 있습니다. 설정은 바뀌지 않고, 연결된 기기도 그대로입니다."),
    )
}

pub(super) fn everybody_sees_the_page(lang: Lang) -> &'static str {
    lang.of(
        "Every device in your Tailscale network can open the sign-in page. Only a device with your code gets in.",
        "Tailscale 네트워크의 모든 기기가 로그인 화면을 열 수 있습니다. 코드를 받은 기기만 들어올 수 있습니다.",
    )
}

pub(super) fn busy_port(lang: Lang, status: &Value) -> Option<String> {
    let (busy, port) = (text(&status["busy_port"]), text(&status["port"]));
    (status["note"] == "port_busy" && !busy.is_empty()).then(|| {
        lang.of(
            format!("Port {busy} belongs to something else on this computer. JeoBts leaves it alone and uses {port}."),
            format!("{busy}번 포트는 이 컴퓨터의 다른 프로그램이 쓰고 있습니다. JeoBts는 그대로 두고 {port}번을 씁니다."),
        )
    })
}

pub(super) fn how_to_start(lang: Lang) -> &'static str {
    lang.of(
        "Start it with one of these, then run this command again:

  jbs service install    in the background, also after a restart of the computer
  jbs ui                 in a terminal window that stays open",
        "둘 중 하나로 시작한 다음 이 명령을 다시 실행하세요:

  jbs service install    백그라운드에서, 컴퓨터를 다시 켜도 계속 실행
  jbs ui                 열어 둔 터미널 창에서 실행",
    )
}

/// `iPhone, last used today 09:12`
pub(super) fn device(lang: Lang, device: &Value) -> String {
    let label = text(&device["label"]);
    let Some(at) = device["last_seen_at"].as_str().and_then(local_time) else {
        return label;
    };
    let day = match at.days_ago {
        0 => lang.of("today", "오늘"),
        1 => lang.of("yesterday", "어제"),
        _ => &at.day,
    };
    let clock = &at.clock;
    lang.of(
        format!("{label}, last used {day} {clock}"),
        format!("{label}, 마지막 사용 {day} {clock}"),
    )
}

pub(super) fn devices_stay(lang: Lang, devices: usize) -> Option<String> {
    let en = match devices {
        0 => return None,
        1 => {
            "1 device stays in the list; it works again when you switch on the same address.".into()
        }
        n => format!(
            "{n} devices stay in the list; they work again when you switch on the same address."
        ),
    };
    let ko = format!(
        "기기 {devices}대는 목록에 남아 있으며, 같은 주소를 다시 켜면 그대로 쓸 수 있습니다."
    );
    Some(lang.of(en, ko))
}

pub(super) fn help(lang: Lang) -> &'static str {
    lang.of(
        "jbs mobile — Use JeoBts on your phone

USAGE:
  jbs mobile [start]   Switch phone access on and show a QR code for the phone
  jbs mobile status    Is it on, at which address, and which devices use it
  jbs mobile off       Shut the phones out; also while JeoBts is not running

You need Tailscale on this computer and on the phone, with the same account:
https://tailscale.com/download
Your bots and files stay on this computer.

OPTIONS:
  --yes                Agree that the name of this computer goes into the public
                       list of secure websites; needed where nobody can answer
  --no-wait            Show the code and end, without waiting for the phone
  --plain              No colours, as with NO_COLOR; some phones read the QR
                       code then only on a dark background
  --json               For scripts: the state as JSON, and after `start` also
                       `code` and `url` (the link with the code). Asks nothing
                       and does not wait. If no JeoBts answers there is no JSON,
                       only the reason on stderr
  --korean             Texts in Korean
  --port <n>           Port of JeoBts, if it is not found without that
  --token-file <path>  The token that JeoBts was started with, if it is your own
  --token-env <VAR>    The same, from an environment variable

EXIT CODE:
  0  done
  1  something is left to do; the text says what",
        "jbs mobile — 휴대폰에서 JeoBts 쓰기

사용법:
  jbs mobile [start]   휴대폰 접속을 켜고 QR 코드를 보여 줍니다
  jbs mobile status    켜져 있는지, 주소와 연결된 기기를 보여 줍니다
  jbs mobile off       휴대폰 접속을 끊습니다. JeoBts가 꺼져 있어도 됩니다

이 컴퓨터와 휴대폰에 Tailscale을 설치하고 같은 계정으로 로그인해야 합니다:
https://tailscale.com/download
봇과 파일은 이 컴퓨터에 그대로 있습니다.

옵션:
  --yes                이 컴퓨터의 이름이 보안 웹사이트의 공개 목록에 기록되는
                       데 동의합니다. 질문에 답할 수 없는 곳에서 필요합니다
  --no-wait            코드만 보여 주고 휴대폰을 기다리지 않습니다
  --plain              NO_COLOR처럼 색을 쓰지 않습니다. 배경이 밝으면 QR 코드를
                       못 읽는 휴대폰이 있습니다
  --json               스크립트용: 상태를 JSON으로 출력하고, start 뒤에는 code와
                       url(코드가 담긴 링크)을 더합니다. 질문하지 않고
                       기다리지도 않습니다. 응답하는 JeoBts가 없으면 JSON 없이
                       이유만 stderr에 나옵니다
  --korean             한국어로 표시
  --port <n>           JeoBts를 찾지 못할 때 쓰는 포트 번호
  --token-file <path>  JeoBts를 직접 정한 토큰으로 시작했을 때 그 토큰 파일
  --token-env <VAR>    같은 토큰을 환경 변수에서 읽기

종료 코드:
  0  완료
  1  아직 할 일이 있음. 무엇인지는 화면에 나옵니다",
    )
}
