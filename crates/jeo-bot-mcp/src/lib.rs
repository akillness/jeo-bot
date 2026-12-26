#![forbid(unsafe_code)]

use jeo_bot_policy::{
    assert_no_raw_bot_secrets, is_env_key_allowed, is_exact_loopback_host, is_forbidden_env_key,
    is_mcp_allowed, parse_http_url_host, redact_secrets, validate_bot_slug,
};
use jeo_bot_store::BotHome;
use jeo_bot_types::{BotConfig, McpServerConfig, McpToolsFile};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::process::{Child, Command, Stdio};
use thiserror::Error;

pub const MCP_PROTOCOL_VERSION: &str = "2024-11-05";
pub const MAX_MCP_FRAME_BYTES: usize = 4 * 1024 * 1024;
pub const MAX_MCP_HEADER_BYTES: usize = 16 * 1024;
pub const SENSITIVE_QUERY_KEYS: &[&str] = &[
    "token",
    "api_key",
    "apikey",
    "key",
    "secret",
    "password",
    "access_token",
    "auth",
    "authorization",
    "cookie",
    "bearer",
];

const RESERVED_DEST_ENV_KEYS: &[&str] = &[
    "PATH",
    "HOME",
    "TMPDIR",
    "LANG",
    "TERM",
    "SHELL",
    "LD_AUDIT",
    "LD_DEBUG",
    "DYLD_FALLBACK_LIBRARY_PATH",
    "BASH_ENV",
    "PYTHONSTARTUP",
    "PYTHONPATH",
    "NODE_PATH",
    "HTTP_PROXY",
    "HTTPS_PROXY",
    "SSL_CERT_FILE",
    "CLAUDE_CONFIG_DIR",
];

#[derive(Debug, Error)]
pub enum McpError {
    #[error("policy rejected MCP config: {0}")]
    Policy(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("store error: {0}")]
    Store(#[from] jeo_bot_store::StoreError),
    #[error("protocol error: {0}")]
    Protocol(String),
    #[error("server not found: {0}")]
    ServerNotFound(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpToolDescriptor {
    pub qualified_name: String,
    pub server: String,
    pub remote_name: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct McpServerSummary {
    pub name: String,
    pub transport: String,
    pub enabled: bool,
    pub allowed_for_bot: bool,
    pub tools_allow: Option<Vec<String>>,
}

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

pub fn validate_server_name(name: &str) -> Result<(), McpError> {
    let bytes = name.as_bytes();
    if bytes.is_empty() || bytes.len() > 32 || !bytes[0].is_ascii_alphanumeric() {
        return Err(McpError::Policy(format!(
            "invalid MCP server name '{name}'"
        )));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || *b == b'_' || *b == b'-')
    {
        return Err(McpError::Policy(format!(
            "MCP server name '{name}' must match ^[a-z0-9][a-z0-9_-]{{0,31}}$"
        )));
    }
    Ok(())
}

pub fn validate_cred_id(cred_id: &str) -> Result<(), McpError> {
    let bytes = cred_id.as_bytes();
    if bytes.is_empty() || bytes.len() > 64 || !bytes[0].is_ascii_alphanumeric() {
        return Err(McpError::Policy(format!(
            "invalid credential id '{cred_id}'"
        )));
    }
    if !bytes
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || matches!(*b, b'.' | b'_' | b'-'))
    {
        return Err(McpError::Policy(format!(
            "invalid characters in credential id '{cred_id}'"
        )));
    }
    Ok(())
}

pub fn assert_clean_mcp_url(url: &str, has_secret_headers: bool) -> Result<(), McpError> {
    let Some((scheme, host, _has_query)) = parse_http_url_host(url) else {
        return Err(McpError::Policy(format!(
            "MCP URL must be a valid http:// or https:// URL without userinfo: '{url}'"
        )));
    };
    if has_secret_headers && scheme != "https" && !is_exact_loopback_host(&host) {
        return Err(McpError::Policy(
            "non-loopback MCP server with secret headers requires https://".to_string(),
        ));
    }
    if let Some((_, query)) = url.split_once('?') {
        let query_only = query.split('#').next().unwrap_or(query);
        for pair in query_only.split('&') {
            if let Some((k, _)) = pair.split_once('=') {
                let kl = k.to_ascii_lowercase();
                if SENSITIVE_QUERY_KEYS.contains(&kl.as_str()) {
                    return Err(McpError::Policy(format!(
                        "sensitive query parameter '{k}' forbidden in MCP URL"
                    )));
                }
            }
        }
    }
    Ok(())
}

pub fn validate_tools_file(file: &McpToolsFile) -> Result<(), McpError> {
    let raw = serde_json::to_value(file)?;
    assert_no_raw_bot_secrets(&raw).map_err(|e| McpError::Policy(e.to_string()))?;
    for (name, server) in &file.servers {
        validate_server_name(name)?;
        match server {
            McpServerConfig::Stdio {
                command,
                args,
                env_refs,
                secret_refs,
                ..
            } => {
                if command.trim().is_empty() {
                    return Err(McpError::Policy(format!(
                        "stdio MCP server '{name}' has empty command"
                    )));
                }
                for arg in args {
                    let report = redact_secrets(arg);
                    if report.redacted_lines > 0 || report.scrubbed_urls > 0 {
                        return Err(McpError::Policy(format!(
                            "stdio MCP server '{name}' args look like they contain a secret"
                        )));
                    }
                }
                for (dest, src) in env_refs {
                    let dest_upper = dest.to_ascii_uppercase();
                    if dest.is_empty()
                        || dest.contains('=')
                        || dest.contains('\0')
                        || is_forbidden_env_key(dest)
                        || RESERVED_DEST_ENV_KEYS.contains(&dest_upper.as_str())
                        || !is_env_key_allowed(src)
                    {
                        return Err(McpError::Policy(format!(
                            "stdio MCP server '{name}' env_refs entry '{dest} <- {src}' is forbidden"
                        )));
                    }
                }
                for cred_id in secret_refs.values() {
                    validate_cred_id(cred_id)?;
                }
            }
            McpServerConfig::Http {
                url,
                header_secret_refs,
                ..
            } => {
                assert_clean_mcp_url(url, !header_secret_refs.is_empty())?;
                for cred_id in header_secret_refs.values() {
                    validate_cred_id(cred_id)?;
                }
            }
        }
    }
    Ok(())
}

pub fn load_bot_tools(home: &BotHome, slug: &str) -> Result<McpToolsFile, McpError> {
    validate_bot_slug(slug).map_err(|e| McpError::Policy(e.to_string()))?;
    let bot_dir = home.bot_dir(slug);
    if bot_dir.exists() && fs::symlink_metadata(&bot_dir)?.file_type().is_symlink() {
        return Err(McpError::Policy(
            "bot directory must not be a symlink".to_string(),
        ));
    }
    let path = bot_dir.join("tools.json");
    if !path.exists() {
        return Ok(McpToolsFile::default());
    }
    let meta = fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.file_type().is_file() {
        return Err(McpError::Policy(
            "tools.json must be a regular file (symlinks forbidden)".to_string(),
        ));
    }
    let raw = fs::read_to_string(path)?;
    let value: Value = serde_json::from_str(&raw)?;
    assert_no_raw_bot_secrets(&value).map_err(|e| McpError::Policy(e.to_string()))?;
    let file: McpToolsFile = serde_json::from_value(value)?;
    validate_tools_file(&file)?;
    Ok(file)
}

pub fn list_bot_mcp_summaries(
    home: &BotHome,
    bot: &BotConfig,
) -> Result<Vec<McpServerSummary>, McpError> {
    let file = load_bot_tools(home, &bot.slug)?;
    let allowed_for_bot = is_mcp_allowed(bot.access_mode, bot.paused, bot.allow_mcp_in_readonly);
    let mut out = Vec::new();
    for (name, cfg) in file.servers {
        match cfg {
            McpServerConfig::Stdio {
                enabled,
                tools_allow,
                ..
            } => out.push(McpServerSummary {
                name,
                transport: "stdio".to_string(),
                enabled,
                allowed_for_bot,
                tools_allow,
            }),
            McpServerConfig::Http {
                enabled,
                tools_allow,
                ..
            } => out.push(McpServerSummary {
                name,
                transport: "http".to_string(),
                enabled,
                allowed_for_bot,
                tools_allow,
            }),
        }
    }
    Ok(out)
}

pub fn qualify_mcp_tool(server: &str, remote_name: &str) -> String {
    let clean: String = remote_name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("mcp__{server}__{clean}")
}

pub fn filter_tools_allowlist(
    server: &str,
    tools: Vec<McpToolDescriptor>,
    allow: Option<&[String]>,
) -> Vec<McpToolDescriptor> {
    let Some(list) = allow else {
        return tools;
    };
    tools
        .into_iter()
        .filter(|t| {
            t.server == server
                && list
                    .iter()
                    .any(|a| a == &t.remote_name || a == &t.qualified_name)
        })
        .collect()
}

pub fn build_mcp_stdio_env(env_refs: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for key in ["PATH", "HOME", "TMPDIR", "LANG", "TERM"] {
        if let Ok(val) = std::env::var(key) {
            out.insert(key.to_string(), val);
        }
    }
    for (dest, src) in env_refs {
        let dest_upper = dest.to_ascii_uppercase();
        if is_forbidden_env_key(dest)
            || RESERVED_DEST_ENV_KEYS.contains(&dest_upper.as_str())
            || !is_env_key_allowed(src)
        {
            continue;
        }
        if let Ok(val) = std::env::var(src) {
            out.insert(dest.clone(), val);
        }
    }
    out
}

pub fn encode_ndjson_frame(value: &Value) -> Result<Vec<u8>, McpError> {
    let mut line = serde_json::to_vec(value)?;
    line.push(b'\n');
    if line.len() > MAX_MCP_FRAME_BYTES {
        return Err(McpError::Protocol("frame exceeds 4 MiB cap".to_string()));
    }
    Ok(line)
}

fn read_bounded_line<R: BufRead>(
    reader: &mut R,
    max_bytes: usize,
) -> Result<Option<String>, McpError> {
    let mut buf = Vec::new();
    let n = reader
        .take((max_bytes as u64) + 1)
        .read_until(b'\n', &mut buf)?;
    if n == 0 {
        return Ok(None);
    }
    if buf.len() > max_bytes {
        return Err(McpError::Protocol(
            "line exceeds maximum frame cap".to_string(),
        ));
    }
    String::from_utf8(buf)
        .map(Some)
        .map_err(|_| McpError::Protocol("non-UTF8 JSON-RPC frame".to_string()))
}

pub fn read_jsonrpc_frame<R: BufRead>(reader: &mut R) -> Result<Option<Value>, McpError> {
    loop {
        let Some(line) = read_bounded_line(reader, MAX_MCP_FRAME_BYTES)? else {
            return Ok(None);
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(len_str) = trimmed
            .get(..15)
            .filter(|p| p.eq_ignore_ascii_case("content-length:"))
            .and_then(|_| trimmed.get(15..))
        {
            if line.len() > MAX_MCP_HEADER_BYTES {
                return Err(McpError::Protocol("headers exceed 16 KiB cap".to_string()));
            }
            let content_len: usize = len_str
                .trim()
                .parse()
                .map_err(|_| McpError::Protocol("invalid Content-Length header".to_string()))?;
            if content_len > MAX_MCP_FRAME_BYTES {
                return Err(McpError::Protocol("frame exceeds 4 MiB cap".to_string()));
            }
            let mut hdr_bytes = line.len();
            loop {
                let Some(hdr) = read_bounded_line(reader, MAX_MCP_HEADER_BYTES)? else {
                    break;
                };
                hdr_bytes += hdr.len();
                if hdr_bytes > MAX_MCP_HEADER_BYTES {
                    return Err(McpError::Protocol("headers exceed 16 KiB cap".to_string()));
                }
                if hdr.trim().is_empty() {
                    break;
                }
            }
            let mut buf = vec![0u8; content_len];
            reader.read_exact(&mut buf)?;
            return Ok(Some(serde_json::from_slice(&buf)?));
        }
        return Ok(Some(serde_json::from_str(trimmed)?));
    }
}

/// Probe a configured stdio MCP server via JSON-RPC 2.0 `initialize` + `tools/list`.
pub fn probe_stdio_server(
    server_name: &str,
    command: &str,
    args: &[String],
    env_refs: &BTreeMap<String, String>,
    tools_allow: Option<&[String]>,
) -> Result<Vec<McpToolDescriptor>, McpError> {
    let mut servers = BTreeMap::new();
    servers.insert(
        server_name.to_string(),
        McpServerConfig::Stdio {
            enabled: true,
            command: command.to_string(),
            args: args.to_vec(),
            env_refs: env_refs.clone(),
            secret_refs: BTreeMap::new(),
            tools_allow: tools_allow.map(|a| a.to_vec()),
        },
    );
    validate_tools_file(&McpToolsFile {
        version: 1,
        servers,
    })?;

    let env = build_mcp_stdio_env(env_refs);
    let mut child = ChildGuard(
        Command::new(command)
            .args(args)
            .env_clear()
            .envs(env)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?,
    );

    let mut stdin = child
        .0
        .stdin
        .take()
        .ok_or_else(|| McpError::Protocol("failed to open stdio stdin".to_string()))?;
    let stdout = child
        .0
        .stdout
        .take()
        .ok_or_else(|| McpError::Protocol("failed to open stdio stdout".to_string()))?;
    let mut reader = BufReader::new(stdout);

    let init = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "initialize",
        "params": {
            "protocolVersion": MCP_PROTOCOL_VERSION,
            "capabilities": {},
            "clientInfo": { "name": "jeo-bot", "version": env!("CARGO_PKG_VERSION") }
        }
    });
    stdin.write_all(&encode_ndjson_frame(&init)?)?;
    stdin.flush()?;
    let _init_resp = read_jsonrpc_frame(&mut reader)?
        .ok_or_else(|| McpError::Protocol("server closed during initialize".to_string()))?;

    let list_req = json!({
        "jsonrpc": "2.0",
        "id": 2,
        "method": "tools/list",
        "params": {}
    });
    stdin.write_all(&encode_ndjson_frame(&list_req)?)?;
    stdin.flush()?;
    let list_resp = read_jsonrpc_frame(&mut reader)?
        .ok_or_else(|| McpError::Protocol("server closed during tools/list".to_string()))?;

    let mut descriptors = Vec::new();
    if let Some(arr) = list_resp["result"]["tools"].as_array() {
        for item in arr {
            if let Some(remote_name) = item["name"].as_str() {
                descriptors.push(McpToolDescriptor {
                    qualified_name: qualify_mcp_tool(server_name, remote_name),
                    server: server_name.to_string(),
                    remote_name: remote_name.to_string(),
                    description: item["description"].as_str().unwrap_or("").to_string(),
                });
            }
        }
    }
    Ok(filter_tools_allowlist(
        server_name,
        descriptors,
        tools_allow,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_urls_env_refs_and_forbids_secrets_in_tools_json() {
        assert!(assert_clean_mcp_url("https://mcp.example.com/rpc", true).is_ok());
        assert!(assert_clean_mcp_url("http://127.0.0.1:9000/mcp", true).is_ok());
        assert!(assert_clean_mcp_url("http://localhost.attacker.com/mcp", true).is_err());
        assert!(assert_clean_mcp_url("http://127.0.0.1.nip.io/mcp", true).is_err());
        assert!(assert_clean_mcp_url("http://mcp.example.com/rpc", true).is_err());
        assert!(assert_clean_mcp_url("https://user:pass@mcp.example.com", false).is_err());
        assert!(assert_clean_mcp_url("https://mcp.example.com?api_key=123", false).is_err());

        let mut bad_env_refs = BTreeMap::new();
        bad_env_refs.insert("DUMP".into(), "AWS_SECRET_ACCESS_KEY".into());
        let mut servers = BTreeMap::new();
        servers.insert(
            "docs".into(),
            McpServerConfig::Stdio {
                enabled: true,
                command: "echo".into(),
                args: vec!["ok".into()],
                env_refs: bad_env_refs,
                secret_refs: BTreeMap::new(),
                tools_allow: Some(vec!["search".into()]),
            },
        );
        assert!(validate_tools_file(&McpToolsFile {
            version: 1,
            servers
        })
        .is_err());
    }

    #[test]
    fn parses_content_length_and_ndjson_frames_and_filters_allowlist() {
        let mut ndjson = std::io::Cursor::new(b"\n\n{\"jsonrpc\":\"2.0\",\"id\":1}\n");
        assert_eq!(read_jsonrpc_frame(&mut ndjson).unwrap().unwrap()["id"], 1);

        let body = b"{\"jsonrpc\":\"2.0\",\"id\":2}";
        let framed = format!(
            "Content-Length: {}\r\n\r\n{}",
            body.len(),
            std::str::from_utf8(body).unwrap()
        );
        let mut lsp = std::io::Cursor::new(framed.into_bytes());
        assert_eq!(read_jsonrpc_frame(&mut lsp).unwrap().unwrap()["id"], 2);

        let tools = vec![
            McpToolDescriptor {
                qualified_name: qualify_mcp_tool("docs", "search"),
                server: "docs".into(),
                remote_name: "search".into(),
                description: "s".into(),
            },
            McpToolDescriptor {
                qualified_name: qualify_mcp_tool("docs", "delete"),
                server: "docs".into(),
                remote_name: "delete".into(),
                description: "d".into(),
            },
        ];
        let kept = filter_tools_allowlist("docs", tools, Some(&["search".into()]));
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].qualified_name, "mcp__docs__search");
    }
}
