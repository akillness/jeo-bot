//! Optional, disabled-by-default MCP bridge adapter for `open-ontologies`.
//! Returns `McpError::Unavailable` cleanly when unconfigured or disabled, pre-redacts
//! outbound ontology payloads, and preserves all SSRF, timeout, allowlist, and
//! schema-digest pinning invariants from `jeo-bot-mcp`.

use crate::{
    call_http_tool_with_timeout, call_stdio_tool_with_timeout, McpError, MCP_CALL_TIMEOUT,
};
use jeo_bot_policy::redact_secrets_and_pii;
use jeo_bot_types::McpServerConfig;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use std::time::Duration;

pub const OPEN_ONTOLOGIES_SERVER_NAME: &str = "open-ontologies";
pub const OPEN_ONTOLOGIES_ALLOWED_TOOLS: [&str; 6] = [
    "onto_lint",
    "onto_shacl",
    "onto_dl_check",
    "onto_conservative_check",
    "onto_drift",
    "onto_rollback",
];

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenOntologiesBridgeConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<McpServerConfig>,
    #[serde(default)]
    pub pinned_digests: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct OpenOntologiesBridge {
    config: OpenOntologiesBridgeConfig,
    timeout: Duration,
}

impl OpenOntologiesBridge {
    pub fn disabled() -> Self {
        Self {
            config: OpenOntologiesBridgeConfig::default(),
            timeout: MCP_CALL_TIMEOUT,
        }
    }

    pub fn new(config: OpenOntologiesBridgeConfig, timeout: Duration) -> Self {
        Self { config, timeout }
    }

    pub fn is_enabled(&self) -> bool {
        self.config.enabled && self.config.server.is_some()
    }

    pub fn call_op(&self, tool_name: &str, arguments: &Value) -> Result<Value, McpError> {
        if !self.config.enabled {
            return Err(McpError::Unavailable(
                "open-ontologies bridge is disabled".to_string(),
            ));
        }
        let Some(ref server) = self.config.server else {
            return Err(McpError::Unavailable(
                "open-ontologies bridge is not configured".to_string(),
            ));
        };
        if !OPEN_ONTOLOGIES_ALLOWED_TOOLS.contains(&tool_name) {
            return Err(McpError::Policy(format!(
                "tool '{tool_name}' is not in open-ontologies allowlist"
            )));
        }
        let redacted_args = redact_json_strings(arguments);
        let allowed_vec: Vec<String> = OPEN_ONTOLOGIES_ALLOWED_TOOLS
            .iter()
            .map(|s| (*s).to_string())
            .collect();
        let pinned = if self.config.pinned_digests.is_empty() {
            None
        } else {
            Some(&self.config.pinned_digests)
        };

        match server {
            McpServerConfig::Stdio {
                enabled,
                command,
                args,
                env_refs,
                tools_allow,
                ..
            } => {
                if !enabled {
                    return Err(McpError::Unavailable(
                        "open-ontologies stdio server is disabled".to_string(),
                    ));
                }
                let effective_allow = intersect_allowlist(&allowed_vec, tools_allow.as_deref());
                call_stdio_tool_with_timeout(
                    OPEN_ONTOLOGIES_SERVER_NAME,
                    command,
                    args,
                    env_refs,
                    tool_name,
                    &redacted_args,
                    Some(&effective_allow),
                    pinned,
                    self.timeout,
                )
            }
            McpServerConfig::Http {
                enabled,
                url,
                header_secret_refs,
                tools_allow,
            } => {
                if !enabled {
                    return Err(McpError::Unavailable(
                        "open-ontologies HTTP server is disabled".to_string(),
                    ));
                }
                let effective_allow = intersect_allowlist(&allowed_vec, tools_allow.as_deref());
                call_http_tool_with_timeout(
                    OPEN_ONTOLOGIES_SERVER_NAME,
                    url,
                    header_secret_refs,
                    tool_name,
                    &redacted_args,
                    Some(&effective_allow),
                    pinned,
                    self.timeout,
                )
            }
        }
    }

    pub fn onto_lint(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_lint", arguments)
    }

    pub fn onto_shacl(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_shacl", arguments)
    }

    pub fn onto_dl_check(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_dl_check", arguments)
    }

    pub fn onto_conservative_check(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_conservative_check", arguments)
    }

    pub fn onto_drift(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_drift", arguments)
    }

    pub fn onto_rollback(&self, arguments: &Value) -> Result<Value, McpError> {
        self.call_op("onto_rollback", arguments)
    }
}

fn intersect_allowlist(base: &[String], configured: Option<&[String]>) -> Vec<String> {
    match configured {
        None => base.to_vec(),
        Some(list) => base
            .iter()
            .filter(|t| list.iter().any(|c| c == *t))
            .cloned()
            .collect(),
    }
}

fn redact_json_strings(val: &Value) -> Value {
    match val {
        Value::String(s) => Value::String(redact_secrets_and_pii(s).text),
        Value::Array(arr) => Value::Array(arr.iter().map(redact_json_strings).collect()),
        Value::Object(map) => Value::Object(
            map.iter()
                .map(|(k, v)| (k.clone(), redact_json_strings(v)))
                .collect(),
        ),
        other => other.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::compute_tool_schema_sha256;
    use serde_json::json;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn open_ontologies_mock_mcp_bridge_tools_call_ssrf_timeout_rugpull_and_unconfigured() {
        // 1. Unconfigured / disabled bridge returns cleanly unavailable.
        let disabled = OpenOntologiesBridge::disabled();
        assert!(!disabled.is_enabled());
        assert!(matches!(
            disabled.onto_lint(&json!({"turtle": ""})),
            Err(McpError::Unavailable(_))
        ));

        // 2. SSRF URL is rejected before network I/O.
        let ssrf_bridge = OpenOntologiesBridge::new(
            OpenOntologiesBridgeConfig {
                enabled: true,
                server: Some(McpServerConfig::Http {
                    enabled: true,
                    url: "http://169.254.169.254/latest/meta-data/".to_string(),
                    header_secret_refs: BTreeMap::new(),
                    tools_allow: None,
                }),
                pinned_digests: BTreeMap::new(),
            },
            Duration::from_secs(1),
        );
        assert!(matches!(
            ssrf_bridge.onto_lint(&json!({})),
            Err(McpError::Policy(_))
        ));

        // 3. Disallowed tool is rejected by bridge allowlist.
        assert!(matches!(
            ssrf_bridge.call_op("onto_exec_shell", &json!({})),
            Err(McpError::Policy(_))
        ));

        // 4. Loopback mock HTTP MCP server: valid pinned tools/call + secret redaction + rug-pull + timeout.
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind mock mcp http");
        let addr = listener.local_addr().expect("local addr");
        let schema = json!({"type": "object"});
        let expected_pin = compute_tool_schema_sha256("onto_lint", "lint ontology", &schema);
        let saw_secret = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let saw_secret_bg = std::sync::Arc::clone(&saw_secret);

        let server = thread::spawn(move || {
            // Serve 6 requests: 3 for success (init, notif, list, call => 4), 2 for rugpull (init, notif, list => 3), 1 hang.
            for idx in 0..8 {
                let Ok((mut stream, _)) = listener.accept() else {
                    break;
                };
                let mut buf = Vec::new();
                let mut tmp = [0u8; 2048];
                let mut hdr_end = None;
                let mut clen = 0usize;
                loop {
                    match stream.read(&mut tmp) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => {
                            buf.extend_from_slice(&tmp[..n]);
                            if hdr_end.is_none() {
                                if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                                    hdr_end = Some(pos + 4);
                                    let hdr = String::from_utf8_lossy(&buf[..pos + 4]);
                                    for line in hdr.lines() {
                                        if let Some((k, v)) = line.split_once(':') {
                                            if k.trim().eq_ignore_ascii_case("content-length") {
                                                clen = v.trim().parse().unwrap_or(0);
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(he) = hdr_end {
                                if buf.len() >= he + clen {
                                    break;
                                }
                            }
                        }
                    }
                }
                let body_str = hdr_end
                    .map(|he| String::from_utf8_lossy(&buf[he..]).to_string())
                    .unwrap_or_default();
                if body_str.contains("SUPERSECRET999") {
                    saw_secret_bg.store(true, std::sync::atomic::Ordering::SeqCst);
                }
                if idx == 7 {
                    thread::sleep(Duration::from_millis(800));
                    break;
                }
                let resp_body = if body_str.contains("\"initialize\"") {
                    r#"{"jsonrpc":"2.0","id":1,"result":{"protocolVersion":"2024-11-05","capabilities":{}}}"#
                } else if body_str.contains("\"tools/list\"") {
                    r#"{"jsonrpc":"2.0","id":2,"result":{"tools":[{"name":"onto_lint","description":"lint ontology","inputSchema":{"type":"object"}}]}}"#
                } else if body_str.contains("\"tools/call\"") {
                    r#"{"jsonrpc":"2.0","id":3,"result":{"content":[{"type":"text","text":"lint-clean"}]}}"#
                } else {
                    ""
                };
                let http_resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{resp_body}",
                    resp_body.len()
                );
                let _ = stream.write_all(http_resp.as_bytes());
                let _ = stream.flush();
            }
        });

        let url = format!("http://{addr}/mcp");
        let mut pins = BTreeMap::new();
        pins.insert("onto_lint".to_string(), expected_pin);
        let ok_bridge = OpenOntologiesBridge::new(
            OpenOntologiesBridgeConfig {
                enabled: true,
                server: Some(McpServerConfig::Http {
                    enabled: true,
                    url: url.clone(),
                    header_secret_refs: BTreeMap::new(),
                    tools_allow: None,
                }),
                pinned_digests: pins,
            },
            Duration::from_secs(2),
        );
        let out = ok_bridge
            .onto_lint(&json!({"turtle": "sk-ant-api03-SUPERSECRET999"}))
            .expect("pinned onto_lint call ok");
        assert_eq!(out["result"]["content"][0]["text"], "lint-clean");
        assert!(
            !saw_secret.load(std::sync::atomic::Ordering::SeqCst),
            "outbound payload must be redacted before network I/O"
        );

        let mut bad_pins = BTreeMap::new();
        bad_pins.insert("onto_lint".to_string(), "f".repeat(64));
        let rug_bridge = OpenOntologiesBridge::new(
            OpenOntologiesBridgeConfig {
                enabled: true,
                server: Some(McpServerConfig::Http {
                    enabled: true,
                    url: url.clone(),
                    header_secret_refs: BTreeMap::new(),
                    tools_allow: None,
                }),
                pinned_digests: bad_pins,
            },
            Duration::from_secs(2),
        );
        assert!(matches!(
            rug_bridge.onto_lint(&json!({})),
            Err(McpError::RugPullDetected { .. })
        ));

        let timeout_bridge = OpenOntologiesBridge::new(
            OpenOntologiesBridgeConfig {
                enabled: true,
                server: Some(McpServerConfig::Http {
                    enabled: true,
                    url,
                    header_secret_refs: BTreeMap::new(),
                    tools_allow: None,
                }),
                pinned_digests: BTreeMap::new(),
            },
            Duration::from_millis(200),
        );
        assert!(matches!(
            timeout_bridge.onto_lint(&json!({})),
            Err(McpError::Timeout(_))
        ));

        let _ = server.join();
    }
}
