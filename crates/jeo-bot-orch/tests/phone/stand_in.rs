//! A stand-in for `tailscale`, for the tests of this crate and of `jbs mobile`. The test program
//! copies itself to a file with this name. It keeps its settings in `state.json` next to itself
//! and notes every call in `calls.txt`.

use serde_json::{json, Value};
use std::io::Write;
use std::path::Path;
use std::time::Duration;

pub const PROGRAM: &str = if cfg!(windows) {
    "tailscale.exe"
} else {
    "tailscale"
};
pub const NAME: &str = "my-mac.example.ts.net";
pub const LOGIN_LINK: &str = "https://login.tailscale.com/f/serve?node=nExample1";

pub fn append(file: &Path, text: &str) {
    let mut options = std::fs::OpenOptions::new();
    let mut file = options.create(true).append(true).open(file).unwrap();
    file.write_all(text.as_bytes()).unwrap();
}

/// Lives on and shows it, as long as nobody ends it.
fn beat(dir: &Path, chatter: bool) -> ! {
    for _ in 0..3000 {
        append(&dir.join("beat.txt"), ".");
        if chatter {
            println!("still waiting");
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::process::exit(1)
}

/// Prints after a while until nobody listens any more, and leaves a note then.
fn talk(dir: &Path) -> ! {
    std::thread::sleep(Duration::from_millis(500));
    for _ in 0..3000 {
        if std::io::stdout().write_all(b"still here\n").is_err() {
            append(&dir.join("unheard.txt"), ".");
            std::process::exit(1)
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::process::exit(1)
}

/// What a command does instead of its work, if `state.json` says so.
#[allow(clippy::zombie_processes)] // "stray" is there to be left behind
fn misbehave(dir: &Path, how: &Value) {
    match how.as_str() {
        None => {}
        Some("wait") => beat(dir, false),
        Some("slow") => std::thread::sleep(Duration::from_millis(1500)),
        Some("chatter") => beat(dir, true),
        // Like the script in /usr/local/bin on macOS: the work is in a second program.
        Some("child") => {
            let me = std::env::current_exe().unwrap();
            let _ = std::process::Command::new(me).arg("beat").status();
        }
        // The second program is out of reach: it is in a group of its own and keeps the pipes.
        #[cfg(unix)]
        Some("stray") => {
            use std::os::unix::process::CommandExt;
            let mut other = std::process::Command::new(std::env::current_exe().unwrap());
            other.arg("talk").process_group(0).spawn().unwrap();
        }
        Some("flood") => {
            let mut out = std::io::stdout().lock();
            while out.write_all(b"y\n").is_ok() {}
            std::process::exit(1)
        }
        Some("one line") => {
            let mut out = std::io::stdout().lock();
            while out.write_all(&[b'y'; 4096]).is_ok() {}
            beat(dir, false)
        }
        Some("complaints") => {
            let mut out = std::io::stderr().lock();
            while out.write_all(&[b'y'; 4096]).is_ok() {}
            beat(dir, false)
        }
        Some("nothing") => std::process::exit(0),
        Some(text) => {
            print!("{text}");
            std::process::exit(0)
        }
    }
}

pub fn stand_in(dir: &Path) -> ! {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    match args[..] {
        ["beat"] => beat(dir, false),
        ["talk"] => talk(dir),
        _ => {}
    }
    let file = dir.join("state.json");
    let mut s: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    let clean = std::env::vars_os().all(|(name, value)| {
        !format!("{name:?}{value:?}").contains("SECRET") && name != "JEO_BOT_TAILSCALE"
    }) && std::env::var("TAILSCALE_BE_CLI").is_ok_and(|v| v == "1")
        && std::env::current_dir().unwrap().canonicalize().unwrap() == dir.canonicalize().unwrap();
    let mark = if clean { "clean" } else { "DIRTY" };
    append(
        &dir.join("calls.txt"),
        &format!("{mark} {}\n", args.join(" ")),
    );

    let fail = |text: &str| -> ! {
        eprintln!("{text}");
        std::process::exit(1)
    };
    if let Some(text) = s["refuses"].as_str() {
        fail(text)
    }
    // The computer gets another name just before the address is made.
    if args.contains(&"--bg") && !s["renamed"].is_null() {
        s["status"] = s["renamed"].take();
    }
    let host = s["status"]["Self"]["DNSName"].as_str().unwrap_or_default();
    let host = host.trim_end_matches('.').to_string();
    match args.as_slice() {
        ["status", "--json"] => {
            misbehave(dir, &s["on_status"]);
            print!("{}", s["status"]);
        }
        ["serve", "status", "--json"] => {
            misbehave(dir, &s["on_serve_status"]);
            print!("{}", s["serve"]);
            if s["added"] == true && s["hiccup"].take() == true {
                std::fs::write(&file, s.to_string()).unwrap();
                fail("no answer just now");
            }
            // The owner changes the settings right after JeoBts has looked at its new entry.
            if s["added"] == true && !s["then"].is_null() {
                s["serve"] = s["then"].take();
                std::fs::write(&file, s.to_string()).unwrap();
            }
        }
        ["serve", "--bg", https, target] => {
            let https_on = s["status"]["CertDomains"]
                .as_array()
                .is_some_and(|d| !d.is_empty());
            if !https_on && s["old_version"] != true {
                append(&dir.join("beat.txt"), ".");
                let link = s["link"].as_str().unwrap_or(LOGIN_LINK);
                println!("\nServe is not enabled on your tailnet.\nTo enable, visit:\n\n         {link}\n");
                if s["link_ends"] == true {
                    std::process::exit(0);
                }
                beat(dir, false); // the real one waits for the web page
            }
            if s["operator"] == false {
                fail("Access denied: serve config denied\n\nTo not require root, use 'sudo tailscale set --operator=$USER' once.");
            }
            misbehave(dir, &s["on_add"]);
            let port = https.strip_prefix("--https=").unwrap();
            let target = s["other_target"].as_str().unwrap_or(target).to_string();
            let place = format!("{host}:{port}");
            s["serve"]["TCP"][port] = json!({ "HTTPS": true });
            s["serve"]["Web"][&place]["Handlers"]["/"] = json!({ "Proxy": target });
            remove(&mut s["serve"], "AllowFunnel", &place);
            // Somebody else changes something at the same moment.
            for part in ["TCP", "Web", "AllowFunnel"] {
                for (key, value) in s["meanwhile"][part]
                    .as_object()
                    .cloned()
                    .unwrap_or_default()
                {
                    s["serve"][part][key] = value;
                }
            }
            if let Some(path) = s["overwrites"]["file"].as_str() {
                std::fs::write(path, s["overwrites"]["text"].as_str().unwrap()).unwrap();
            }
            s["added"] = json!(true);
            std::fs::write(&file, s.to_string()).unwrap();
            if let Some(text) = s["warns"].as_str() {
                eprintln!("{text}");
            }
            println!("Available within your tailnet:\n\nhttps://{host}/\n|-- proxy {target}\n\nServe started and running in the background.");
        }
        ["serve", https, "--set-path=/", "off"] => {
            misbehave(dir, &s["on_off"]);
            let port = https.strip_prefix("--https=").unwrap().to_string();
            let place = format!("{host}:{port}");
            let handlers = &mut s["serve"]["Web"][&place]["Handlers"];
            match handlers.as_object_mut().map(|h| (h.remove("/"), h.len())) {
                Some((Some(_), 0)) => {
                    for (part, key) in [("Web", &place), ("TCP", &port), ("AllowFunnel", &place)] {
                        remove(&mut s["serve"], part, key);
                    }
                }
                Some((Some(_), _)) => {}
                _ => fail("error: failed to remove web serve: handler does not exist"),
            }
            std::fs::write(&file, s.to_string()).unwrap();
        }
        other => fail(&format!("the stand-in does not know {other:?}")),
    }
    std::process::exit(0)
}

/// Like Tailscale: an empty part disappears.
pub fn remove(serve: &mut Value, part: &str, key: &str) {
    if let Some(entries) = serve[part].as_object_mut() {
        entries.remove(key);
    }
    if serve[part].as_object().is_none_or(|e| e.is_empty()) {
        serve.as_object_mut().unwrap().remove(part);
    }
}

// ---------------------------------------------------------------------------
// What `state.json` can hold
// ---------------------------------------------------------------------------

pub fn status_json() -> Value {
    json!({
        "Version": "1.102.2-t0abc",
        "BackendState": "Running",
        "CertDomains": [NAME],
        "Self": { "DNSName": "my-mac.example.ts.net.", "UserID": 7, "OS": "macOS", "TailscaleIPs": ["192.0.2.7"] },
        "User": { "7": { "LoginName": "Owner@example.com" } },
        "Peer": {
            "a": { "OS": "iOS", "Online": true, "UserID": 7 },
            "b": { "OS": "windows", "Online": true, "UserID": 7 },
            "c": { "OS": "android", "Online": false, "UserID": 7 },
        },
    })
}

pub fn state(serve: Value) -> Value {
    json!({ "status": status_json(), "serve": serve })
}

pub fn https_off() -> Value {
    let mut s = state(json!({}));
    s["status"]["CertDomains"] = json!(null);
    s
}

pub fn web(port: u16, path: &str, target: &str) -> Value {
    json!({
        "TCP": { port.to_string(): { "HTTPS": true } },
        "Web": { format!("{NAME}:{port}"): { "Handlers": { path: { "Proxy": target } } } },
    })
}
