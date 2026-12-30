//! `jbs` as a separate process on a temp home, without any real sign-in.

use serde_json::Value;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Output};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Jbs {
    pub base: PathBuf,
}

impl Jbs {
    pub fn new(tag: &str) -> Self {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let base =
            std::env::temp_dir().join(format!("jbs-test-{tag}-{}-{nanos}", std::process::id()));
        fs::create_dir_all(base.join("project")).unwrap();
        // Signed-out stand-ins, found before any provider app of this machine.
        let bin = base.join("bin");
        fs::create_dir_all(&bin).unwrap();
        for app in [
            "agy", "claude", "codex", "gemini", "jeo", "opencode", "pi", "orca",
        ] {
            fs::write(bin.join(app), "#!/bin/sh\nexit 1\n").unwrap();
            fs::set_permissions(bin.join(app), fs::Permissions::from_mode(0o755)).unwrap();
        }
        Self { base }
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_jbs"));
        cmd.env_clear()
            .env("HOME", self.base.join("user"))
            .env("JEO_BOT_HOME", self.base.join("home"))
            .env("PATH", format!("{}/bin:/usr/bin:/bin", self.base.display()))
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

    pub fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }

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
