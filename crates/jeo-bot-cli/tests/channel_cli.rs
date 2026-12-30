//! Channels whose bot cannot answer strangers: `jbs` says so while they are set up. Run as a
//! separate process on a temp home. The token variable stays unset, so nothing is sent.

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

struct Jbs(PathBuf);

impl Drop for Jbs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

impl Jbs {
    fn new() -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let base = std::env::temp_dir().join(format!("jbs-ch-{}-{nanos}", std::process::id()));
        fs::create_dir_all(base.join("project")).unwrap();
        Self(base)
    }

    /// Whether it worked, and what it wrote to stderr.
    fn run(&self, args: &str) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_jbs"))
            .env_clear()
            .env("HOME", self.0.join("user"))
            .env("JEO_BOT_HOME", self.0.join("home"))
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.0.join("bin").display()),
            )
            .current_dir(self.0.join("project"))
            .args(args.split(' '))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), stderr)
    }
}

/// A `claude` that is signed in and writes down that it was started.
#[cfg(unix)]
fn sign_in_claude(jbs: &Jbs) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let log = jbs.0.join("claude.log");
    let bin = jbs.0.join("bin/claude");
    fs::create_dir_all(bin.parent().unwrap()).unwrap();
    let script = format!(
        "#!/bin/sh\necho \"$@\" >> '{}'\ncase \"$1\" in auth) echo '{{\"loggedIn\":true}}';; *) echo '2.0.0';; esac\n",
        log.display()
    );
    fs::write(&bin, script).unwrap();
    fs::set_permissions(&bin, fs::Permissions::from_mode(0o755)).unwrap();
    log
}

#[cfg(unix)]
#[test]
fn a_webhook_that_needs_a_fixed_ai_is_not_called_a_missing_ai() {
    let jbs = Jbs::new();
    let log = sign_in_claude(&jbs);
    assert!(jbs.run("create jeo").0);
    let add = "channel add hook --kind slack --bot jeo --token-env NO_SUCH_TOKEN --signing-secret-env NO_SUCH_SECRET --channel-id C777777";
    let (ok, stderr) = jbs.run(add);
    assert!(ok, "{stderr}");
    assert!(stderr.contains("webhook"), "{stderr}");
    assert!(stderr.contains("jbs edit jeo --agent claude"), "{stderr}");
    assert!(!stderr.contains("no AI is connected"), "{stderr}");
    // `listen` polls, and polling finds the signed-in agent by itself.
    let (_, stderr) = jbs.run("channel listen hook --once");
    assert!(stderr.contains("NO_SUCH_TOKEN"), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");

    // A bot that serves no channel is not looked at, and no agent is started for it.
    assert!(jbs.run("create nubi").0);
    fs::write(&log, "").unwrap();
    assert!(jbs.run("edit nubi --name Nubi").0);
    assert_eq!(fs::read_to_string(&log).unwrap(), "");

    let fixed = jbs.run("edit jeo --agent claude");
    assert!(fixed.0 && !fixed.1.contains("warning"), "{fixed:?}");
}

#[test]
fn a_channel_that_only_sends_gives_no_warning() {
    let jbs = Jbs::new();
    assert!(jbs.run("create ops --provider codex-cli").0);
    let add = "channel add brief --kind slack --bot ops --webhook-env NO_SUCH_WEBHOOK";
    let added = jbs.run(add);
    assert!(added.0 && !added.1.contains("warning"), "{added:?}");
    let edited = jbs.run("edit ops --name Ops");
    assert!(edited.0 && !edited.1.contains("warning"), "{edited:?}");
}

#[test]
fn a_bot_that_may_not_answer_strangers_is_named_during_the_setup() {
    let jbs = Jbs::new();
    assert!(jbs.run("create ops --provider codex-cli").0);
    let wrong = |(_, stderr): &(bool, String)| {
        stderr.contains("warning: @ops cannot answer in channel 'news'")
            && stderr.contains("claude, pi, jeo and API providers")
            && stderr.contains("jbs edit ops --agent claude")
    };

    // The channel is saved all the same.
    let add =
        "channel add news --kind slack --bot ops --token-env NO_SUCH_TOKEN --channel-id C777777";
    let added = jbs.run(add);
    assert!(added.0 && wrong(&added), "{added:?}");

    // Listening starts, warns, and only then misses its token.
    let listen = jbs.run("channel listen news --once");
    assert!(!listen.0 && wrong(&listen), "{listen:?}");
    assert!(listen.1.contains("NO_SUCH_TOKEN"), "{listen:?}");
    // A dry run asks no AI.
    assert!(!wrong(&jbs.run("channel listen news --once --dry-run")));

    let fixed = jbs.run("edit ops --agent claude");
    assert!(fixed.0 && !fixed.1.contains("warning"), "{fixed:?}");
    let broken = jbs.run("edit ops --agent codex");
    assert!(broken.0 && wrong(&broken), "{broken:?}");
}
