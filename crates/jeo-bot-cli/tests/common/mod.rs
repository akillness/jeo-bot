//! `jbs` as a separate process on a temp home, without any real sign-in.

use serde_json::Value;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};

pub struct Jbs {
    pub base: PathBuf,
}

impl Jbs {
    pub fn new(tag: &str) -> Self {
        let id = jeo_bot_store::random_hex(6).unwrap();
        let base = std::env::temp_dir().join(format!("jbs-test-{tag}-{id}"));
        fs::create_dir_all(base.join("project")).unwrap();
        fs::create_dir_all(base.join("bin")).unwrap();
        let jbs = Self { base };
        // Signed-out stand-ins, found before any provider app of this machine.
        for app in [
            "agy", "claude", "codex", "gemini", "jeo", "opencode", "pi", "orca",
        ] {
            jbs.stand_in(app, "exit 1");
        }
        jbs
    }

    fn stand_in(&self, app: &str, script: &str) {
        let path = self.base.join("bin").join(app);
        fs::write(&path, format!("#!/bin/sh\n{script}\n")).unwrap();
        #[cfg(unix)]
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    /// From now on the owner is signed in to Codex, which answers "High at noon.".
    #[allow(dead_code)] // not every test file needs it
    pub fn sign_in_codex(&self) {
        self.stand_in(
            "codex",
            r#"[ "$1" = login ] && echo 'Logged in using ChatGPT' && exit 0
[ "$1" = --version ] && echo 'codex 1.0' && exit 0
cat > /dev/null
while [ $# -gt 0 ]; do [ "$1" = -o ] && echo 'High at noon.' > "$2"; shift; done"#,
        );
    }

    /// From now on the owner is signed in to Codex, which writes `changed.txt` in its folder.
    #[allow(dead_code)] // not every test file needs it
    pub fn let_codex_change_files(&self) {
        self.stand_in(
            "codex",
            r#"[ "$1" = login ] && echo 'Logged in using ChatGPT' && exit 0
[ "$1" = --version ] && echo 'codex 1.0' && exit 0
cat > /dev/null
while [ $# -gt 0 ]; do
  [ "$1" = -C ] && echo changed > "$2/changed.txt"
  [ "$1" = -o ] && echo 'Changed.' > "$2"
  shift
done"#,
        );
    }

    /// From now on `codex login` signs the owner in.
    #[allow(dead_code)] // not every test file needs it
    pub fn let_codex_sign_in(&self) {
        let done = self.base.join("signed-in").display().to_string();
        let script = format!(
            r#"[ "$1" = --version ] && echo 'codex 1.0' && exit 0
[ "$2" = status ] && [ -e "{done}" ] && echo 'Logged in using ChatGPT' && exit 0
[ "$2" = status ] && exit 1
[ "$1" = login ] && touch "{done}" && exit 0
exit 1"#
        );
        self.stand_in("codex", &script);
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_jbs"));
        cmd.env_clear()
            .env("HOME", self.base.join("user"))
            .env("JEO_BOT_HOME", self.base.join("home"))
            .env("PATH", format!("{}/bin:/usr/bin:/bin", self.base.display()))
            // Never the Tailscale of the person who runs this.
            .env("JEO_BOT_TAILSCALE", self.base.join("no-tailscale"))
            .current_dir(self.base.join("project"))
            .args(args);
        cmd
    }

    pub fn output(&self, args: &[&str]) -> Output {
        self.command(args).output().expect("run jbs")
    }

    pub fn ok(&self, args: &[&str]) -> String {
        let out = self.output(args);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{args:?}: {stderr}");
        String::from_utf8(out.stdout).unwrap()
    }

    #[allow(dead_code)]
    pub fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }

    #[allow(dead_code)]
    pub fn fails(&self, args: &[&str]) -> String {
        let out = self.output(args);
        assert!(!out.status.success(), "{args:?} should fail");
        String::from_utf8(out.stderr).unwrap()
    }
}

impl Drop for Jbs {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.base);
    }
}
