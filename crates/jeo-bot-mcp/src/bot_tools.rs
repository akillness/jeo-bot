//! Dynamic per-bot MCP tool management (`bot tools list|add|rm|connect|revoke`)
//! with atomic `0600` persistence and SHA-256 tool-schema rug-pull pinning.

use crate::keychain_relay::{SecretKeychain, SecretRelayManager};
use crate::{
    assert_clean_mcp_url, load_bot_tools, probe_http_server_with_timeout,
    probe_stdio_server_with_timeout, validate_server_name, validate_tools_file,
    verify_pinned_tool_digests, McpError, McpToolDescriptor, MCP_PROBE_TIMEOUT,
};
use jeo_bot_policy::{canonical_url_origin, validate_bot_slug};
use jeo_bot_store::{ensure_private_dir, now_iso, write_private_file, BotHome};
use jeo_bot_types::{BotMcpToolRecord, McpServerConfig};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotToolsConnectResult {
    pub record: BotMcpToolRecord,
    pub tools: Vec<McpToolDescriptor>,
    pub pinned_count: usize,
    pub relay_grant_id: Option<String>,
    /// Masked preview only (never full opaque token unless caller handles it directly).
    pub relay_token_prefix: Option<String>,
}

fn save_bot_tools_atomic(
    home: &BotHome,
    slug: &str,
    file: &jeo_bot_types::McpToolsFile,
) -> Result<(), McpError> {
    validate_bot_slug(slug).map_err(|e| McpError::Policy(e.to_string()))?;
    validate_tools_file(file)?;
    let bot_dir = home.bot_dir(slug);
    ensure_private_dir(&bot_dir)?;
    let bytes = serde_json::to_vec_pretty(file)?;
    write_private_file(&bot_dir.join("tools.json"), &bytes)?;
    Ok(())
}

pub fn bot_tools_list(
    home: &BotHome,
    bot_slug: Option<&str>,
) -> Result<Vec<BotMcpToolRecord>, McpError> {
    if let Some(s) = bot_slug {
        validate_bot_slug(s).map_err(|e| McpError::Policy(e.to_string()))?;
    }
    let db = home.open_db()?;
    Ok(db.list_bot_mcp_tools(bot_slug)?)
}

#[derive(Debug, Clone)]
pub struct BotToolAddRequest {
    pub bot_slug: String,
    pub server_name: String,
    pub url: Option<String>,
    pub command: Option<String>,
    pub args: Vec<String>,
    pub tools_allow: Option<Vec<String>>,
    pub header_secret_refs: BTreeMap<String, String>,
    pub env_refs: BTreeMap<String, String>,
}

pub fn bot_tools_add(
    home: &BotHome,
    req: &BotToolAddRequest,
) -> Result<BotMcpToolRecord, McpError> {
    validate_bot_slug(&req.bot_slug).map_err(|e| McpError::Policy(e.to_string()))?;
    validate_server_name(&req.server_name)?;

    let (cfg, transport, target, pinned_origin) = match (&req.url, &req.command) {
        (Some(url), None) => {
            assert_clean_mcp_url(url, !req.header_secret_refs.is_empty())?;
            let origin = canonical_url_origin(url)
                .ok_or_else(|| McpError::Policy(format!("invalid URL '{url}'")))?;
            (
                McpServerConfig::Http {
                    enabled: true,
                    url: url.clone(),
                    header_secret_refs: req.header_secret_refs.clone(),
                    tools_allow: req.tools_allow.clone(),
                },
                "http".to_string(),
                url.clone(),
                Some(origin),
            )
        }
        (None, Some(cmd)) => (
            McpServerConfig::Stdio {
                enabled: true,
                command: cmd.clone(),
                args: req.args.clone(),
                env_refs: req.env_refs.clone(),
                secret_refs: BTreeMap::new(),
                tools_allow: req.tools_allow.clone(),
            },
            "stdio".to_string(),
            cmd.clone(),
            None,
        ),
        _ => {
            return Err(McpError::Policy(
                "specify exactly one of --url or --cmd".into(),
            ));
        }
    };

    let mut file = load_bot_tools(home, &req.bot_slug)?;
    file.servers.insert(req.server_name.clone(), cfg);
    save_bot_tools_atomic(home, &req.bot_slug, &file)?;

    let db = home.open_db()?;
    let existing = db.get_bot_mcp_tool(&req.bot_slug, &req.server_name)?;
    let rec = BotMcpToolRecord {
        bot_slug: req.bot_slug.clone(),
        server_name: req.server_name.clone(),
        transport,
        target,
        enabled: true,
        pinned_origin,
        tool_digests_json: existing
            .as_ref()
            .map(|e| e.tool_digests_json.clone())
            .unwrap_or_else(|| "{}".to_string()),
        revocation_generation: existing
            .as_ref()
            .map(|e| e.revocation_generation)
            .unwrap_or(0),
        updated_at: now_iso(),
    };
    db.upsert_bot_mcp_tool(&rec)?;
    Ok(rec)
}

pub fn bot_tools_rm<K: SecretKeychain>(
    home: &BotHome,
    keychain: K,
    bot_slug: &str,
    server_name: &str,
) -> Result<bool, McpError> {
    validate_bot_slug(bot_slug).map_err(|e| McpError::Policy(e.to_string()))?;
    validate_server_name(server_name)?;

    let relay = SecretRelayManager::new(home.clone(), keychain);
    let _ = relay.revoke_server(bot_slug, server_name);

    let mut file = load_bot_tools(home, bot_slug)?;
    let removed_file = file.servers.remove(server_name).is_some();
    save_bot_tools_atomic(home, bot_slug, &file)?;

    let db = home.open_db()?;
    let removed_db = db.delete_bot_mcp_tool(bot_slug, server_name)?;
    Ok(removed_file || removed_db)
}

pub fn bot_tools_connect<K: SecretKeychain>(
    home: &BotHome,
    keychain: K,
    bot_slug: &str,
    server_name: &str,
    secret_to_relay: Option<&str>,
    repin: bool,
) -> Result<BotToolsConnectResult, McpError> {
    validate_bot_slug(bot_slug).map_err(|e| McpError::Policy(e.to_string()))?;
    validate_server_name(server_name)?;

    let file = load_bot_tools(home, bot_slug)?;
    let server = file.servers.get(server_name).ok_or_else(|| {
        McpError::ServerNotFound(format!(
            "MCP server '{server_name}' not configured for bot '{bot_slug}'"
        ))
    })?;

    let observed = match server {
        McpServerConfig::Stdio {
            command,
            args,
            env_refs,
            tools_allow,
            ..
        } => probe_stdio_server_with_timeout(
            server_name,
            command,
            args,
            env_refs,
            tools_allow.as_deref(),
            MCP_PROBE_TIMEOUT,
        )?,
        McpServerConfig::Http {
            url,
            header_secret_refs,
            tools_allow,
            ..
        } => probe_http_server_with_timeout(
            server_name,
            url,
            header_secret_refs,
            tools_allow.as_deref(),
            MCP_PROBE_TIMEOUT,
        )?,
    };

    let db = home.open_db()?;
    let mut rec = db
        .get_bot_mcp_tool(bot_slug, server_name)?
        .unwrap_or_else(|| BotMcpToolRecord {
            bot_slug: bot_slug.to_string(),
            server_name: server_name.to_string(),
            transport: match server {
                McpServerConfig::Stdio { .. } => "stdio",
                McpServerConfig::Http { .. } => "http",
            }
            .to_string(),
            target: match server {
                McpServerConfig::Stdio { command, .. } => command.clone(),
                McpServerConfig::Http { url, .. } => url.clone(),
            },
            enabled: true,
            pinned_origin: match server {
                McpServerConfig::Stdio { .. } => None,
                McpServerConfig::Http { url, .. } => canonical_url_origin(url),
            },
            tool_digests_json: "{}".to_string(),
            revocation_generation: 0,
            updated_at: now_iso(),
        });
    drop(db);

    let existing_pins: BTreeMap<String, String> =
        serde_json::from_str(&rec.tool_digests_json).unwrap_or_default();
    if !repin && !existing_pins.is_empty() {
        verify_pinned_tool_digests(&existing_pins, &observed)?;
    }

    let mut next_pins = BTreeMap::new();
    for t in &observed {
        next_pins.insert(t.qualified_name.clone(), t.schema_sha256.clone());
    }
    rec.tool_digests_json = serde_json::to_string(&next_pins)?;
    rec.updated_at = now_iso();

    let db = home.open_db()?;
    db.upsert_bot_mcp_tool(&rec)?;
    drop(db);

    let mut relay_grant_id = None;
    let mut relay_token_prefix = None;
    if let (McpServerConfig::Http { url, .. }, Some(secret)) = (server, secret_to_relay) {
        let mgr = SecretRelayManager::new(home.clone(), keychain);
        let (tok, grant) = mgr.issue_grant(bot_slug, server_name, url, secret)?;
        relay_grant_id = Some(grant.grant_id);
        relay_token_prefix = Some(format!("{}…", &tok[..tok.len().min(18)]));
    }

    Ok(BotToolsConnectResult {
        record: rec,
        pinned_count: observed.len(),
        tools: observed,
        relay_grant_id,
        relay_token_prefix,
    })
}

pub fn bot_tools_revoke<K: SecretKeychain>(
    home: &BotHome,
    keychain: K,
    bot_slug: &str,
    server_name: &str,
) -> Result<u64, McpError> {
    validate_bot_slug(bot_slug).map_err(|e| McpError::Policy(e.to_string()))?;
    validate_server_name(server_name)?;
    let mgr = SecretRelayManager::new(home.clone(), keychain);
    mgr.revoke_server(bot_slug, server_name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keychain_relay::MockKeychain;
    use jeo_bot_store::random_hex;

    #[test]
    fn bot_tools_add_list_revoke_and_rm_persist_atomically() {
        let base = std::env::temp_dir().join(format!("jeo-btools-{}", random_hex(5).unwrap()));
        let home = BotHome::new(base.clone());
        home.init().unwrap();

        let rec = bot_tools_add(
            &home,
            &BotToolAddRequest {
                bot_slug: "alpha".into(),
                server_name: "docs".into(),
                url: Some("https://mcp.example.com/mcp".into()),
                command: None,
                args: vec![],
                tools_allow: Some(vec!["search".into()]),
                header_secret_refs: BTreeMap::new(),
                env_refs: BTreeMap::new(),
            },
        )
        .unwrap();
        assert_eq!(rec.transport, "http");
        assert_eq!(
            rec.pinned_origin.as_deref(),
            Some("https://mcp.example.com")
        );

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(home.bot_dir("alpha").join("tools.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777;
            assert_eq!(mode, 0o600);
        }

        assert_eq!(bot_tools_list(&home, Some("alpha")).unwrap().len(), 1);
        let gen = bot_tools_revoke(&home, MockKeychain::available(), "alpha", "docs").unwrap();
        assert_eq!(gen, 1);
        assert!(bot_tools_rm(&home, MockKeychain::available(), "alpha", "docs").unwrap());
        assert!(bot_tools_list(&home, Some("alpha")).unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&base);
    }
}
