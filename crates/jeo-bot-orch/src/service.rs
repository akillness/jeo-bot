//! `jbs ui` as a background service of the signed-in user: launchd agent on macOS, systemd
//! user unit on Linux, logon task on Windows.
//!
//! This module only renders files and commands; the CLI writes and runs them. The unit starts
//! the native binary, so it needs neither Node nor a shell profile. It contains paths but never
//! a secret: the token stays in `daemon.token` and channel secrets in `service.env`.

use crate::DEFAULT_UI_PORT;
use jeo_bot_store::BotHome;
use serde_json::{json, Value};
use std::ffi::OsString;
use std::path::{Path, PathBuf};

pub const LAUNCHD_LABEL: &str = "com.jeobts.host";
pub const SYSTEMD_UNIT: &str = "jeobts.service";
pub const WINDOWS_TASK: &str = "JeoBts";
/// Set in the unit, so the running process knows it is the service.
pub const SERVICE_ENV_MARKER: &str = "JEO_BOT_SERVICE";
/// Optional `NAME=value` lines (0600) for channel secrets that only exist as variables.
pub const SERVICE_ENV_FILE: &str = "service.env";
const LOG_FILE: &str = "host.log";
/// Longer than the server's own stop bound: `STOP_GRACE` for requests and again for tasks, and
/// `STOP_KILL_WAIT` after each of them and for a scheduled job.
const STOP_TIMEOUT_SECS: u32 = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServicePlatform {
    Launchd,
    Systemd,
    WindowsTask,
}

impl ServicePlatform {
    pub fn current() -> Option<Self> {
        if cfg!(target_os = "macos") {
            Some(Self::Launchd)
        } else if cfg!(target_os = "linux") {
            Some(Self::Systemd)
        } else if cfg!(windows) {
            Some(Self::WindowsTask)
        } else {
            None
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Launchd => "launchd",
            Self::Systemd => "systemd",
            Self::WindowsTask => "windows-task",
        }
    }
}

/// Everything the unit depends on. No field may hold a secret.
#[derive(Debug, Clone)]
pub struct ServiceSpec {
    pub platform: ServicePlatform,
    /// The native `jbs` binary, not the npm wrapper.
    pub exe: PathBuf,
    /// `JEO_BOT_HOME`.
    pub bot_home: PathBuf,
    /// Home directory of the user the service belongs to.
    pub user_home: PathBuf,
    /// `XDG_CONFIG_HOME`, when set (systemd only).
    pub config_home: Option<PathBuf>,
    pub port: u16,
    pub path_env: String,
    /// Numeric user id (launchd only).
    pub uid: String,
    /// `DOMAIN\user` (Windows only).
    pub windows_user: String,
}

/// One command to run, and whether a failure stops the rest.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServiceCommand {
    pub argv: Vec<String>,
    pub may_fail: bool,
}

fn must(argv: &[&str]) -> ServiceCommand {
    ServiceCommand {
        argv: argv.iter().map(|s| s.to_string()).collect(),
        may_fail: false,
    }
}

fn may(argv: &[&str]) -> ServiceCommand {
    ServiceCommand {
        may_fail: true,
        ..must(argv)
    }
}

pub fn log_path(bot_home: &Path) -> PathBuf {
    bot_home.join("logs").join(LOG_FILE)
}

impl ServiceSpec {
    /// Paths go into line-based files, so a line break in one could add settings to the unit.
    pub fn validate(&self) -> Result<(), String> {
        let texts = [
            text(&self.exe),
            text(&self.bot_home),
            text(&self.user_home),
            self.config_home.as_deref().map(text).unwrap_or_default(),
            self.path_env.clone(),
            self.uid.clone(),
            self.windows_user.clone(),
        ];
        if texts.iter().any(|t| t.chars().any(char::is_control)) {
            return Err("a path for the service contains a control character".to_string());
        }
        if self.platform == ServicePlatform::WindowsTask && texts.iter().any(|t| t.contains('"')) {
            return Err("a path for the service contains a quote".to_string());
        }
        Ok(())
    }

    /// The file that registers the service; its existence means "installed".
    pub fn unit_path(&self) -> PathBuf {
        match self.platform {
            ServicePlatform::Launchd => self
                .user_home
                .join("Library/LaunchAgents")
                .join(format!("{LAUNCHD_LABEL}.plist")),
            ServicePlatform::Systemd => self
                .config_home
                .clone()
                .filter(|p| p.is_absolute())
                .unwrap_or_else(|| self.user_home.join(".config"))
                .join("systemd/user")
                .join(SYSTEMD_UNIT),
            ServicePlatform::WindowsTask => self.bot_home.join("service").join("JeoBts.xml"),
        }
    }

    fn windows_script_path(&self) -> PathBuf {
        self.bot_home.join("service").join("JeoBts.cmd")
    }

    fn arguments(&self) -> Vec<String> {
        vec![
            "ui".to_string(),
            "--port".to_string(),
            self.port.to_string(),
            "--token-file".to_string(),
            text(&self.bot_home.join("daemon.token")),
        ]
    }

    fn environment(&self) -> [(&'static str, String); 3] {
        [
            ("JEO_BOT_HOME", text(&self.bot_home)),
            (SERVICE_ENV_MARKER, "1".to_string()),
            ("PATH", self.path_env.clone()),
        ]
    }

    /// Files to write, unit file first.
    pub fn files(&self) -> Vec<(PathBuf, Vec<u8>)> {
        match self.platform {
            ServicePlatform::Launchd => vec![(self.unit_path(), self.plist().into_bytes())],
            ServicePlatform::Systemd => vec![(self.unit_path(), self.systemd_unit().into_bytes())],
            ServicePlatform::WindowsTask => vec![
                (self.unit_path(), utf16_with_bom(&self.windows_task_xml())),
                (
                    self.windows_script_path(),
                    self.windows_script().into_bytes(),
                ),
            ],
        }
    }

    fn plist(&self) -> String {
        let string = |s: &str| format!("<string>{}</string>", xml_escape(s));
        let args: String = std::iter::once(text(&self.exe))
            .chain(self.arguments())
            .map(|a| format!("    {}\n", string(&a)))
            .collect();
        let env: String = self
            .environment()
            .iter()
            .map(|(k, v)| format!("    <key>{k}</key>\n    {}\n", string(v)))
            .collect();
        let log = string(&text(&log_path(&self.bot_home)));
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<!-- Written by "jbs service install". Contains no secrets. -->
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LAUNCHD_LABEL}</string>
  <key>ProgramArguments</key>
  <array>
{args}  </array>
  <key>EnvironmentVariables</key>
  <dict>
{env}  </dict>
  <key>WorkingDirectory</key>
  {home}
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <dict>
    <key>SuccessfulExit</key>
    <false/>
  </dict>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>ExitTimeOut</key>
  <integer>{STOP_TIMEOUT_SECS}</integer>
  <key>Umask</key>
  <integer>63</integer>
  <key>StandardOutPath</key>
  {log}
  <key>StandardErrorPath</key>
  {log}
</dict>
</plist>
"#,
            home = string(&text(&self.bot_home)),
        )
    }

    fn systemd_unit(&self) -> String {
        // The program path is not subject to `$` expansion, the arguments are.
        let exec: String = std::iter::once(systemd_quote(&text(&self.exe)))
            .chain(
                self.arguments()
                    .iter()
                    .map(|a| systemd_quote(a).replace('$', "$$")),
            )
            .collect::<Vec<_>>()
            .join(" ");
        let env: String = self
            .environment()
            .iter()
            .map(|(k, v)| format!("Environment={}\n", systemd_quote(&format!("{k}={v}"))))
            .collect();
        let home = text(&self.bot_home).replace('%', "%%");
        let log = text(&log_path(&self.bot_home)).replace('%', "%%");
        format!(
            r#"# Written by "jbs service install". Contains no secrets.
[Unit]
Description=JeoBts host

[Service]
Type=exec
ExecStart={exec}
{env}WorkingDirectory={home}
Restart=on-failure
RestartSec=10
TimeoutStopSec={STOP_TIMEOUT_SECS}
KillMode=mixed
UMask=0077
StandardOutput=append:{log}
StandardError=append:{log}

[Install]
WantedBy=default.target
"#
        )
    }

    /// `schtasks /SC ONLOGON` without XML needs an administrator, limits the run to 72 hours
    /// and stops on battery power; a logon trigger for this one user has none of that.
    fn windows_task_xml(&self) -> String {
        let user = xml_escape(&self.windows_user);
        let script = xml_escape(&text(&self.windows_script_path()));
        format!(
            r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>JeoBts host</Description>
  </RegistrationInfo>
  <Triggers>
    <LogonTrigger>
      <Enabled>true</Enabled>
      <UserId>{user}</UserId>
    </LogonTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <RestartOnFailure>
      <Interval>PT1M</Interval>
      <Count>10</Count>
    </RestartOnFailure>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>cmd.exe</Command>
      <Arguments>/d /c ""{script}""</Arguments>
    </Exec>
  </Actions>
</Task>
"#
        )
        .replace('\n', "\r\n")
    }

    fn windows_script(&self) -> String {
        let quoted = |s: &str| format!("\"{}\"", s.replace('%', "%%"));
        let env: String = self
            .environment()
            .iter()
            .map(|(k, v)| format!("set {}\n", quoted(&format!("{k}={v}"))))
            .collect();
        let args: Vec<String> = self.arguments().iter().map(|a| quoted(a)).collect();
        let log_file = log_path(&self.bot_home);
        let log_dir = log_file
            .parent()
            .map(text)
            .unwrap_or_else(|| text(&self.bot_home));
        format!(
            "@echo off\nrem Written by \"jbs service install\". Contains no secrets.\n\
             chcp 65001 >nul\ntitle JeoBts host\n\
             set \"logdir={log_dir_esc}\"\n\
             if not exist \"%logdir%\" mkdir \"%logdir%\"\n\
             {env}{exe} {args} >> {log} 2>&1\n\
             exit /b %ERRORLEVEL%\n",
            log_dir_esc = log_dir.replace('%', "%%"),
            exe = quoted(&text(&self.exe)),
            args = args.join(" "),
            log = quoted(&text(&log_file)),
        )
        .replace('\n', "\r\n")
    }

    /// Does the text of an installed unit start this very binary?
    pub fn names_this_binary(&self, unit: &str) -> bool {
        let exe = text(&self.exe);
        unit.contains(&match self.platform {
            ServicePlatform::Launchd => format!("<string>{}</string>", xml_escape(&exe)),
            ServicePlatform::Systemd => systemd_quote(&exe),
            ServicePlatform::WindowsTask => format!("\"{}\"", exe.replace('%', "%%")),
        })
    }

    /// Is an installed unit for this very home?
    pub fn names_this_home(&self, unit: &str) -> bool {
        let home = text(&self.bot_home);
        unit.contains(&match self.platform {
            ServicePlatform::Launchd => format!("<string>{}</string>", xml_escape(&home)),
            ServicePlatform::Systemd => systemd_quote(&format!("JEO_BOT_HOME={home}")),
            ServicePlatform::WindowsTask => {
                format!("\"JEO_BOT_HOME={}\"", home.replace('%', "%%"))
            }
        })
    }

    fn launchd_target(&self) -> String {
        format!("gui/{}/{LAUNCHD_LABEL}", self.uid)
    }

    /// Commands after the files are written. Safe to repeat: an older service is replaced.
    pub fn install_commands(&self) -> Vec<ServiceCommand> {
        let unit = text(&self.unit_path());
        match self.platform {
            ServicePlatform::Launchd => {
                let target = self.launchd_target();
                vec![
                    may(&["launchctl", "bootout", &target]),
                    may(&["launchctl", "enable", &target]),
                    must(&[
                        "launchctl",
                        "bootstrap",
                        &format!("gui/{}", self.uid),
                        &unit,
                    ]),
                ]
            }
            ServicePlatform::Systemd => vec![
                must(&["systemctl", "--user", "daemon-reload"]),
                must(&["systemctl", "--user", "enable", SYSTEMD_UNIT]),
                must(&["systemctl", "--user", "restart", SYSTEMD_UNIT]),
            ],
            ServicePlatform::WindowsTask => vec![
                may(&["schtasks", "/End", "/TN", WINDOWS_TASK]),
                must(&[
                    "schtasks",
                    "/Create",
                    "/TN",
                    WINDOWS_TASK,
                    "/XML",
                    &unit,
                    "/F",
                ]),
                must(&["schtasks", "/Run", "/TN", WINDOWS_TASK]),
            ],
        }
    }

    /// Commands before the files are removed.
    pub fn uninstall_commands(&self) -> Vec<ServiceCommand> {
        match self.platform {
            ServicePlatform::Launchd => {
                vec![may(&["launchctl", "bootout", &self.launchd_target()])]
            }
            ServicePlatform::Systemd => vec![may(&[
                "systemctl",
                "--user",
                "disable",
                "--now",
                SYSTEMD_UNIT,
            ])],
            ServicePlatform::WindowsTask => vec![
                may(&["schtasks", "/End", "/TN", WINDOWS_TASK]),
                may(&["schtasks", "/Delete", "/TN", WINDOWS_TASK, "/F"]),
            ],
        }
    }

    pub fn start_commands(&self) -> Vec<ServiceCommand> {
        vec![match self.platform {
            ServicePlatform::Launchd => must(&["launchctl", "kickstart", &self.launchd_target()]),
            ServicePlatform::Systemd => must(&["systemctl", "--user", "start", SYSTEMD_UNIT]),
            ServicePlatform::WindowsTask => must(&["schtasks", "/Run", "/TN", WINDOWS_TASK]),
        }]
    }

    /// Stops until the next login (or `start`); the service stays installed.
    pub fn stop_commands(&self) -> Vec<ServiceCommand> {
        vec![match self.platform {
            ServicePlatform::Launchd => {
                must(&["launchctl", "kill", "SIGTERM", &self.launchd_target()])
            }
            ServicePlatform::Systemd => must(&["systemctl", "--user", "stop", SYSTEMD_UNIT]),
            ServicePlatform::WindowsTask => must(&["schtasks", "/End", "/TN", WINDOWS_TASK]),
        }]
    }

    pub fn status_command(&self) -> ServiceCommand {
        match self.platform {
            ServicePlatform::Launchd => may(&["launchctl", "print", &self.launchd_target()]),
            ServicePlatform::Systemd => may(&["systemctl", "--user", "is-active", SYSTEMD_UNIT]),
            ServicePlatform::WindowsTask => {
                may(&["schtasks", "/Query", "/TN", WINDOWS_TASK, "/FO", "LIST"])
            }
        }
    }
}

fn text(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

fn xml_escape(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// A double-quoted word with C escapes; `%` starts a specifier in every unit setting.
fn systemd_quote(raw: &str) -> String {
    format!(
        "\"{}\"",
        raw.replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('%', "%%")
    )
}

fn utf16_with_bom(raw: &str) -> Vec<u8> {
    std::iter::once(0xFEFF)
        .chain(raw.encode_utf16())
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// `PATH` for the service: what the installing shell has, minus entries that depend on the
/// current folder, do not exist, or could be changed by any user, plus the system folders.
pub fn safe_path_env(raw: Option<OsString>, defaults: &[&str]) -> String {
    let raw = raw.unwrap_or_default();
    let mut dirs: Vec<PathBuf> = Vec::new();
    for dir in std::env::split_paths(&raw).chain(defaults.iter().map(PathBuf::from)) {
        let clean = !text(&dir).chars().any(|c| c.is_control() || c == '"');
        if dir.is_absolute() && clean && is_trusted_dir(&dir) && !dirs.contains(&dir) {
            dirs.push(dir);
        }
    }
    std::env::join_paths(dirs)
        .map(|joined| joined.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Resolve Windows system folders from `%SystemRoot%` instead of hardcoding `C:\Windows`.
pub fn resolve_windows_system_dirs(system_root: Option<&str>) -> Vec<String> {
    let root = system_root
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("C:\\Windows")
        .trim_end_matches('\\');
    vec![format!("{root}\\System32"), root.to_string()]
}

/// System folders of the platform this binary was built for.
pub fn default_path_dirs() -> &'static [&'static str] {
    if cfg!(windows) {
        &["%SystemRoot%\\System32", "%SystemRoot%"]
    } else if cfg!(target_os = "macos") {
        &[
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/bin",
            "/usr/sbin",
            "/sbin",
        ]
    } else {
        &["/usr/local/bin", "/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    }
}

/// A folder that not every user of this computer can write to.
pub(crate) fn is_trusted_dir(dir: &Path) -> bool {
    let Ok(meta) = std::fs::metadata(dir) else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o002 != 0 {
            return false;
        }
    }
    meta.is_dir()
}

pub fn is_running_as_service() -> bool {
    std::env::var_os(SERVICE_ENV_MARKER).is_some_and(|v| v == "1")
}

/// What the Web UI shows about the service, without starting a process.
pub(crate) fn status_json(home: &BotHome, port: u16) -> Value {
    let Some(platform) = ServicePlatform::current() else {
        return json!({ "supported": false });
    };
    let user_home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default();
    let spec = ServiceSpec {
        platform,
        exe: PathBuf::new(),
        bot_home: home.root.clone(),
        user_home,
        config_home: std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        port,
        path_env: String::new(),
        uid: String::new(),
        windows_user: String::new(),
    };
    let install = if port == DEFAULT_UI_PORT {
        "jbs service install".to_string()
    } else {
        format!("jbs service install --port {port}")
    };
    json!({
        "supported": true,
        "platform": platform.as_str(),
        "installed": spec.unit_path().is_file(),
        "running_as_service": is_running_as_service(),
        "install_command": install,
        "start_command": "jbs service start",
        "status_command": "jbs service status",
        "logs_command": "jbs service logs",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(platform: ServicePlatform) -> ServiceSpec {
        ServiceSpec {
            platform,
            exe: "/opt/제오 봇/50% & <b>/jbs".into(),
            bot_home: "/Users/홍 길동/my $HOME \"q\"/.jeo-bot".into(),
            user_home: "/Users/홍 길동".into(),
            config_home: None,
            port: 4790,
            path_env: "/usr/bin:/opt/도구 bin".into(),
            uid: "501".into(),
            windows_user: "PC\\홍길동".into(),
        }
    }

    fn windows_spec() -> ServiceSpec {
        ServiceSpec {
            exe: "C:\\Program Files\\JeoBts 100%\\jbs.exe".into(),
            bot_home: "C:\\Users\\홍 길동\\.jeo-bot".into(),
            user_home: "C:\\Users\\홍 길동".into(),
            path_env: "C:\\Windows\\System32;C:\\도구 & bin".into(),
            ..spec(ServicePlatform::WindowsTask)
        }
    }

    fn unit_text(spec: &ServiceSpec) -> String {
        String::from_utf8(spec.files().remove(0).1).unwrap()
    }

    #[test]
    fn launchd_plist_keeps_paths_intact() {
        let spec = spec(ServicePlatform::Launchd);
        assert_eq!(
            spec.unit_path(),
            PathBuf::from("/Users/홍 길동/Library/LaunchAgents/com.jeobts.host.plist")
        );
        let plist = unit_text(&spec);
        assert!(plist.contains("<string>/opt/제오 봇/50% &amp; &lt;b&gt;/jbs</string>"));
        assert!(plist.contains(
            "<string>/Users/홍 길동/my $HOME &quot;q&quot;/.jeo-bot/daemon.token</string>"
        ));
        assert!(plist.contains("<string>ui</string>"));
        assert!(plist.contains("<string>4790</string>"));
        assert!(plist.contains("<string>/usr/bin:/opt/도구 bin</string>"));
        assert!(plist.contains("/.jeo-bot/logs/host.log</string>"));

        // The real parser on macOS, in a folder with a space in its name.
        #[cfg(target_os = "macos")]
        {
            let dir = std::env::temp_dir().join(format!(
                "jeo bot plist {}",
                jeo_bot_store::random_hex(6).unwrap()
            ));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("t.plist");
            std::fs::write(&file, &plist).unwrap();
            let run = |args: &[&str]| {
                let out = std::process::Command::new("/usr/bin/plutil")
                    .args(args)
                    .arg(&file)
                    .output()
                    .unwrap();
                assert!(out.status.success(), "{out:?}");
                String::from_utf8(out.stdout).unwrap()
            };
            run(&["-lint"]);
            let raw = |key: &str| {
                run(&["-extract", key, "raw", "-o", "-"])
                    .trim_end()
                    .to_string()
            };
            assert_eq!(raw("ProgramArguments.0"), text(&spec.exe));
            assert_eq!(
                raw("ProgramArguments.5"),
                text(&spec.bot_home.join("daemon.token"))
            );
            assert_eq!(
                raw("EnvironmentVariables.JEO_BOT_HOME"),
                text(&spec.bot_home)
            );
            let _ = std::fs::remove_dir_all(dir);
        }
    }

    #[test]
    fn systemd_unit_escapes_specifiers_quotes_and_variables() {
        let spec = spec(ServicePlatform::Systemd);
        assert_eq!(
            spec.unit_path(),
            PathBuf::from("/Users/홍 길동/.config/systemd/user/jeobts.service")
        );
        let unit = unit_text(&spec);
        assert!(
            unit.contains(
                r#"ExecStart="/opt/제오 봇/50%% & <b>/jbs" "ui" "--port" "4790" "--token-file" "/Users/홍 길동/my $$HOME \"q\"/.jeo-bot/daemon.token""#
            ),
            "{unit}"
        );
        assert!(
            unit.contains(r#"Environment="JEO_BOT_HOME=/Users/홍 길동/my $HOME \"q\"/.jeo-bot""#)
        );
        assert!(unit.contains(
            "StandardOutput=append:/Users/홍 길동/my $HOME \"q\"/.jeo-bot/logs/host.log\n"
        ));
        assert!(unit.contains("Restart=on-failure\n"));
        let custom = ServiceSpec {
            config_home: Some("/cfg dir".into()),
            ..spec
        };
        assert_eq!(
            custom.unit_path(),
            PathBuf::from("/cfg dir/systemd/user/jeobts.service")
        );
    }

    #[test]
    fn windows_task_runs_a_utf8_script_at_logon() {
        let spec = windows_spec();
        let files = spec.files();
        assert_eq!(files.len(), 2);
        assert_eq!(&files[0].1[..2], &[0xFF, 0xFE], "UTF-16LE byte order mark");
        let units: Vec<u16> = files[0].1[2..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let xml = String::from_utf16(&units).unwrap();
        assert!(xml.contains("<LogonTrigger>"));
        assert!(xml.contains("<UserId>PC\\홍길동</UserId>"));
        assert!(xml.contains("<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>"));
        assert!(xml.contains("JeoBts.cmd\"\"</Arguments>"), "{xml}");
        let script = String::from_utf8(files[1].1.clone()).unwrap();
        assert!(script.contains("chcp 65001 >nul\r\n"));
        assert!(script.contains("if not exist \"%logdir%\" mkdir \"%logdir%\"\r\n"));
        assert!(script.contains("set \"JEO_BOT_HOME=C:\\Users\\홍 길동\\.jeo-bot\"\r\n"));
        assert!(script.contains("set \"PATH=C:\\Windows\\System32;C:\\도구 & bin\"\r\n"));
        assert_eq!(
            resolve_windows_system_dirs(Some("D:\\WINNT")),
            vec!["D:\\WINNT\\System32", "D:\\WINNT"]
        );
        assert!(script.contains(
            "\"C:\\Program Files\\JeoBts 100%%\\jbs.exe\" \"ui\" \"--port\" \"4790\" \"--token-file\""
        ));
        assert!(script.contains("host.log\" 2>&1\r\n"));
        assert!(!script.replace("\r\n", "").contains('\n'));
    }

    #[test]
    fn a_unit_says_which_binary_and_which_home_it_is_for() {
        for platform in [
            ServicePlatform::Launchd,
            ServicePlatform::Systemd,
            ServicePlatform::WindowsTask,
        ] {
            let ours = spec(platform);
            let unit = String::from_utf8(ours.files().pop().unwrap().1).unwrap();
            assert!(ours.names_this_binary(&unit) && ours.names_this_home(&unit));
            let mut other = spec(platform);
            other.exe = "/opt/jbs".into();
            // A folder above that one, and one next to it with a longer name.
            for home in [
                "/Users/홍 길동/my $HOME \"q\"",
                "/Users/홍 길동/my $HOME \"q\"/.jeo-bot-2",
            ] {
                other.bot_home = home.into();
                assert!(!other.names_this_binary(&unit) && !other.names_this_home(&unit));
            }
        }
    }

    #[test]
    fn line_breaks_in_paths_are_refused() {
        for platform in [
            ServicePlatform::Launchd,
            ServicePlatform::Systemd,
            ServicePlatform::WindowsTask,
        ] {
            let mut bad = windows_spec();
            bad.platform = platform;
            assert!(bad.validate().is_ok());
            bad.bot_home = "/home/a\nExecStartPre=/bin/evil".into();
            assert!(bad.validate().is_err());
        }
    }

    #[test]
    fn commands_never_contain_the_token() {
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-service-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let home = BotHome::new(base.clone());
        home.init().unwrap();
        let token = crate::load_or_create_token(&home, None).unwrap();
        for platform in [
            ServicePlatform::Launchd,
            ServicePlatform::Systemd,
            ServicePlatform::WindowsTask,
        ] {
            let mut s = spec(platform);
            s.bot_home = home.root.clone();
            let mut all = String::new();
            for (_, body) in s.files() {
                all.push_str(&String::from_utf8_lossy(&body).replace('\0', ""));
            }
            for cmd in s
                .install_commands()
                .into_iter()
                .chain(s.uninstall_commands())
                .chain(s.start_commands())
                .chain(s.stop_commands())
                .chain([s.status_command()])
            {
                all.push_str(&cmd.argv.join(" "));
            }
            assert!(!all.contains(&token), "{platform:?}");
            assert!(all.contains("daemon.token"));
        }
        let _ = std::fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn service_path_drops_relative_missing_and_world_writable_folders() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!(
            "jeo-bot-path-{}",
            jeo_bot_store::random_hex(6).unwrap()
        ));
        let good = base.join("good 도구");
        let open = base.join("open");
        for dir in [&good, &open] {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        std::fs::set_permissions(&open, std::fs::Permissions::from_mode(0o777)).unwrap();
        let raw = format!(
            ".::bin:{g}:{o}:{b}/missing:{g}",
            g = good.display(),
            o = open.display(),
            b = base.display()
        );
        assert_eq!(
            safe_path_env(Some(raw.into()), &["/usr/bin"]),
            format!("{}:/usr/bin", good.display())
        );
        let _ = std::fs::remove_dir_all(base);
    }
}
