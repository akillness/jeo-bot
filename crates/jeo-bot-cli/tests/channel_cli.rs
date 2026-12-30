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
            .env("PATH", "/usr/bin:/bin")
            .current_dir(self.0.join("project"))
            .args(args.split(' '))
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), stderr)
    }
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
