//! Stop what an agent started, also outside its own process group.
//!
//! Agents run shell commands in a process group or session of their own, so a signal to the
//! group of the agent does not reach them: a cancelled agent would be gone while its last
//! command goes on changing files.

use std::collections::BTreeSet;
use std::process::{Command, Stdio};

#[cfg_attr(windows, allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
struct Process {
    pid: u32,
    parent: u32,
    /// Tells a process from a later one with the same PID.
    started: String,
}

/// The processes below an agent at one moment.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) struct ProcessTree {
    root: u32,
    below: Vec<Process>,
}

#[cfg_attr(windows, allow(dead_code))]
impl ProcessTree {
    pub fn of(root: u32) -> Self {
        Self {
            root,
            below: below(root, &list()),
        }
    }

    /// The members of the tree that still run, plus what the agent started since.
    pub fn still_running(&self) -> Vec<u32> {
        let now = list();
        let mut pids: BTreeSet<u32> = below(self.root, &now).iter().map(|p| p.pid).collect();
        for old in &self.below {
            if now
                .iter()
                .any(|p| p.pid == old.pid && p.started == old.started)
            {
                pids.insert(old.pid);
            }
        }
        pids.into_iter().collect()
    }
}

#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn kill_all(kill_bin: &str, pids: &[u32]) {
    if pids.is_empty() {
        return;
    }
    let _ = Command::new(kill_bin)
        .args(["-s", "KILL"])
        .args(pids.iter().map(u32::to_string))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg(any(windows, test))]
pub(crate) fn taskkill_args(pid: u32) -> [String; 4] {
    [
        "/T".to_string(),
        "/F".to_string(),
        "/PID".to_string(),
        pid.to_string(),
    ]
}

#[cfg(windows)]
pub(crate) fn kill_tree_windows(pid: u32) {
    if pid == 0 {
        return;
    }
    let _ = Command::new("taskkill")
        .args(taskkill_args(pid))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

#[cfg_attr(windows, allow(dead_code))]
fn below(root: u32, all: &[Process]) -> Vec<Process> {
    let mut found: Vec<Process> = Vec::new();
    let mut parents = BTreeSet::from([root]);
    loop {
        let more: Vec<&Process> = all
            .iter()
            .filter(|p| parents.contains(&p.parent) && !parents.contains(&p.pid))
            .collect();
        if more.is_empty() {
            return found;
        }
        for p in more {
            parents.insert(p.pid);
            found.push(p.clone());
        }
    }
}

/// Every process of this machine. Empty when `ps` is missing or does not know these columns;
/// then only the process group of the agent is stopped.
#[cfg_attr(windows, allow(dead_code))]
fn list() -> Vec<Process> {
    let out = Command::new("ps")
        .env("LC_ALL", "C")
        .args(["-A", "-o", "pid=", "-o", "ppid=", "-o", "lstart="])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(out) if out.status.success() => parse(&String::from_utf8_lossy(&out.stdout)),
        _ => Vec::new(),
    }
}

#[cfg_attr(windows, allow(dead_code))]
fn parse(text: &str) -> Vec<Process> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            let pid = words.next()?.parse().ok()?;
            let parent = words.next()?.parse().ok()?;
            let started = words.collect::<Vec<_>>().join(" ");
            Some(Process {
                pid,
                parent,
                started,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_processes_below_the_agent_are_found() {
        let all = parse(
            "    1     0 Wed Dec 30 10:00:00 2026\n\
             ignored line\n\
             \x20  50     1 Wed Dec 30 10:00:01 2026\n\
             \x20  61    60 Wed Dec 30 10:00:03 2026\n\
             \x20  60    50 Wed Dec 30 10:00:02 2026\n\
             \x20  70     1 Wed Dec 30 10:00:04 2026\n",
        );
        assert_eq!(all.len(), 5);
        let pids: Vec<u32> = below(50, &all).iter().map(|p| p.pid).collect();
        assert_eq!(pids, [60, 61]);
        assert!(below(70, &all).is_empty());
    }

    #[test]
    fn windows_taskkill_args_target_full_tree_forcefully() {
        assert_eq!(taskkill_args(4242), ["/T", "/F", "/PID", "4242"]);
    }
}
