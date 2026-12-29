//! Universal signed webhook engine runtime:
//! - Stores secrets strictly in `0600` `$JEO_BOT_HOME/webhook-secrets.json` (never printed by CLI/list API)
//! - Grace-window key rotation (`key_generation`, `previous_key_expires_at`, `--stop-now` advancing `epoch`)
//! - Shared rule matcher + `100 KiB` body cap (`413`) + rolling hour/daily caps
//! - Constant-time HMAC verification across all 6 adapters
//! - Scrubbed `0600` envelope files `<bot>/webhook-calls/call_*.json` + untrusted fencing
//! - Rattle `webhook_ledger_fsm` monotonic `epoch` fencing & exactly-once start grant transitions

use crate::{BotOrchestrator, BotsError};
use chrono::{DateTime, Duration as ChronoDuration, Utc};
use jeo_bot_policy::{
    can_grant_start, check_webhook_transition, evaluate_webhook_rule, fence_untrusted_webhook_text,
    is_epoch_fresh, is_webhook_body_allowed, parse_webhook_rule_json, parse_webhook_rule_spec,
    reject_spoofed_webhook_trigger_fields, scrub_webhook_envelope,
    verify_webhook_signature_with_rotation, WebhookRule, WebhookStartGrantDecision,
    WebhookTransitionDecision, WEBHOOK_HOOK_HOURLY_CAP,
};
use jeo_bot_store::{now_iso, random_hex, write_private_file};
use jeo_bot_types::{
    WebhookAdapter, WebhookCallRecord, WebhookCallState, WebhookHookRecord, WebhookHookState,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;

const REFUSAL_BURST_THRESHOLD: u32 = 5;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct WebhookSecretEntry {
    active_secret: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_secret: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    previous_expires_unix: Option<i64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct WebhookSecretsVault {
    #[serde(default)]
    hooks: BTreeMap<String, WebhookSecretEntry>,
}

#[derive(Debug, Clone)]
pub struct WebhookCreateRequest {
    pub bot_slug: String,
    pub name: String,
    pub adapter: WebhookAdapter,
    pub rule_spec: Option<String>,
    pub hourly_cap: Option<u32>,
    pub secret_override: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebhookIngestResult {
    pub status_code: u16,
    pub call_id: Option<String>,
    pub state: WebhookCallState,
    pub reason: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub envelope_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fenced_preview: Option<String>,
}

fn load_vault(home: &jeo_bot_store::BotHome) -> WebhookSecretsVault {
    let p = home.webhook_secrets_path();
    let Ok(raw) = fs::read_to_string(p) else {
        return WebhookSecretsVault::default();
    };
    serde_json::from_str(&raw).unwrap_or_default()
}

fn save_vault(home: &jeo_bot_store::BotHome, vault: &WebhookSecretsVault) -> Result<(), BotsError> {
    let bytes = serde_json::to_vec_pretty(vault)?;
    write_private_file(&home.webhook_secrets_path(), &bytes)?;
    Ok(())
}

fn parse_rule_any(raw: &str) -> Result<WebhookRule, BotsError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return Ok(WebhookRule::default());
    }
    if trimmed.starts_with('{') {
        parse_webhook_rule_json(trimmed).map_err(|e| BotsError::InvalidArg(e.to_string()))
    } else {
        parse_webhook_rule_spec(trimmed).map_err(|e| BotsError::InvalidArg(e.to_string()))
    }
}

impl BotOrchestrator {
    pub fn webhook_create(
        &self,
        req: &WebhookCreateRequest,
    ) -> Result<WebhookHookRecord, BotsError> {
        let _ = self.show_bot(&req.bot_slug)?;
        if req.name.trim().is_empty() {
            return Err(BotsError::InvalidArg("webhook name is required".into()));
        }
        let rule = parse_rule_any(req.rule_spec.as_deref().unwrap_or("{}"))?;
        let rule_json = serde_json::to_string(&rule)?;
        let hook_id = format!("wh_{}", random_hex(8).unwrap_or_else(|_| "00000000".into()));
        let secret = req
            .secret_override
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| {
                format!(
                    "whsec_{}",
                    random_hex(24).unwrap_or_else(|_| "fallback".into())
                )
            });
        let ts = now_iso();
        let hook = WebhookHookRecord {
            hook_id: hook_id.clone(),
            bot_slug: req.bot_slug.clone(),
            name: req.name.trim().to_string(),
            adapter: req.adapter,
            state: WebhookHookState::Live,
            rev: 1,
            epoch: 1,
            key_generation: 1,
            previous_key_expires_at: None,
            rule_json,
            hourly_cap: req
                .hourly_cap
                .unwrap_or(WEBHOOK_HOOK_HOURLY_CAP)
                .min(WEBHOOK_HOOK_HOURLY_CAP),
            refusal_burst_count: 0,
            last_notice: None,
            created_at: ts.clone(),
            updated_at: ts,
        };
        let mut vault = load_vault(&self.home);
        vault.hooks.insert(
            hook_id,
            WebhookSecretEntry {
                active_secret: secret,
                previous_secret: None,
                previous_expires_unix: None,
            },
        );
        save_vault(&self.home, &vault)?;
        let db = self.home.open_db()?;
        db.insert_webhook_hook(&hook)?;
        Ok(hook)
    }

    pub fn webhook_list(
        &self,
        bot_slug: Option<&str>,
    ) -> Result<Vec<WebhookHookRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_webhook_hooks(bot_slug)?)
    }

    pub fn webhook_update_rule(
        &self,
        hook_id: &str,
        rule_spec: &str,
    ) -> Result<WebhookHookRecord, BotsError> {
        let rule = parse_rule_any(rule_spec)?;
        let db = self.home.open_db()?;
        let mut hook = db
            .get_webhook_hook(hook_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("webhook '{hook_id}' not found")))?;
        // Rule update increments `rev` while keeping hook_id/URL stable.
        hook.rev = hook.rev.saturating_add(1);
        hook.rule_json = serde_json::to_string(&rule)?;
        hook.updated_at = now_iso();
        db.update_webhook_hook(&hook)?;
        Ok(hook)
    }

    pub fn webhook_rotate(
        &self,
        hook_id: &str,
        grace_secs: i64,
        stop_now: bool,
        new_secret_override: Option<&str>,
    ) -> Result<WebhookHookRecord, BotsError> {
        let db = self.home.open_db()?;
        let mut hook = db
            .get_webhook_hook(hook_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("webhook '{hook_id}' not found")))?;
        let mut vault = load_vault(&self.home);
        let prev = vault.hooks.get(hook_id).map(|e| e.active_secret.clone());
        let new_secret = new_secret_override
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| {
                format!(
                    "whsec_{}",
                    random_hex(24).unwrap_or_else(|_| "rotated".into())
                )
            });

        hook.key_generation = hook.key_generation.saturating_add(1);
        if stop_now {
            // `--stop-now` revokes previous key immediately and advances monotonic `epoch`.
            hook.epoch = hook.epoch.saturating_add(1);
            hook.previous_key_expires_at = None;
            vault.hooks.insert(
                hook_id.to_string(),
                WebhookSecretEntry {
                    active_secret: new_secret,
                    previous_secret: None,
                    previous_expires_unix: None,
                },
            );
        } else {
            let exp_dt = Utc::now() + ChronoDuration::seconds(grace_secs.clamp(0, 7 * 24 * 3600));
            hook.previous_key_expires_at =
                Some(exp_dt.to_rfc3339_opts(chrono::SecondsFormat::Secs, true));
            vault.hooks.insert(
                hook_id.to_string(),
                WebhookSecretEntry {
                    active_secret: new_secret,
                    previous_secret: prev,
                    previous_expires_unix: Some(exp_dt.timestamp()),
                },
            );
        }
        hook.updated_at = now_iso();
        save_vault(&self.home, &vault)?;
        db.update_webhook_hook(&hook)?;
        Ok(hook)
    }

    pub fn webhook_set_state(
        &self,
        hook_id: &str,
        next: WebhookHookState,
    ) -> Result<WebhookHookRecord, BotsError> {
        let db = self.home.open_db()?;
        let mut hook = db
            .get_webhook_hook(hook_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("webhook '{hook_id}' not found")))?;
        if matches!(next, WebhookHookState::Paused | WebhookHookState::Deleted) {
            hook.epoch = hook.epoch.saturating_add(1);
        }
        hook.state = next;
        hook.updated_at = now_iso();
        db.update_webhook_hook(&hook)?;
        Ok(hook)
    }

    pub fn webhook_calls(
        &self,
        hook_id: Option<&str>,
        limit: usize,
    ) -> Result<Vec<WebhookCallRecord>, BotsError> {
        let db = self.home.open_db()?;
        Ok(db.list_webhook_calls(hook_id, limit)?)
    }

    pub fn webhook_check(
        &self,
        rule_spec: &str,
        headers: &BTreeMap<String, String>,
        body: &Value,
    ) -> Result<Value, BotsError> {
        reject_spoofed_webhook_trigger_fields(body)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        let rule = parse_rule_any(rule_spec)?;
        let res = evaluate_webhook_rule(&rule, headers, body)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        Ok(serde_json::to_value(res)?)
    }

    /// Test helper / local ingress secret seed (never printed to CLI).
    pub fn webhook_test_only_read_secret_for_signing(&self, hook_id: &str) -> Option<String> {
        load_vault(&self.home)
            .hooks
            .get(hook_id)
            .map(|e| e.active_secret.clone())
    }

    pub fn webhook_ingest(
        &self,
        hook_id: &str,
        headers: &BTreeMap<String, String>,
        raw_body: &[u8],
        now_unix_secs: i64,
        delivery_epoch_override: Option<u64>,
    ) -> Result<WebhookIngestResult, BotsError> {
        if raw_body.len() > u32::MAX as usize || !is_webhook_body_allowed(raw_body.len() as u32) {
            return Ok(WebhookIngestResult {
                status_code: 413,
                call_id: None,
                state: WebhookCallState::Refused,
                reason: "payload_too_large_100kib".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        }
        let db = self.home.open_db()?;
        let Some(mut hook) = db.get_webhook_hook(hook_id)? else {
            return Ok(WebhookIngestResult {
                status_code: 404,
                call_id: None,
                state: WebhookCallState::Refused,
                reason: "hook_not_found".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        };
        if hook.state == WebhookHookState::Deleted {
            return Ok(WebhookIngestResult {
                status_code: 410,
                call_id: None,
                state: WebhookCallState::Refused,
                reason: "hook_deleted".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        }

        let delivery_epoch = delivery_epoch_override.unwrap_or(hook.epoch);
        let call_id = format!(
            "call_{}",
            random_hex(8).unwrap_or_else(|_| "00000000".into())
        );
        let ts = now_iso();

        // Epoch fencing: reject stale deliveries below hook's current monotonic epoch.
        if !is_epoch_fresh(delivery_epoch, hook.epoch) {
            let call = WebhookCallRecord {
                call_id: call_id.clone(),
                hook_id: hook.hook_id.clone(),
                bot_slug: hook.bot_slug.clone(),
                state: WebhookCallState::Refused,
                epoch: delivery_epoch,
                run_id: None,
                subject: None,
                envelope_path: None,
                reason: Some("stale_epoch".into()),
                received_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_webhook_call(&call)?;
            return Ok(WebhookIngestResult {
                status_code: 409,
                call_id: Some(call_id),
                state: WebhookCallState::Refused,
                reason: "stale_epoch".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        }

        let vault = load_vault(&self.home);
        let Some(secret_entry) = vault.hooks.get(hook_id) else {
            return Ok(WebhookIngestResult {
                status_code: 401,
                call_id: None,
                state: WebhookCallState::Refused,
                reason: "missing_hook_secret".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        };

        if let Err(sig_err) = verify_webhook_signature_with_rotation(
            hook.adapter,
            &secret_entry.active_secret,
            secret_entry.previous_secret.as_deref(),
            secret_entry.previous_expires_unix,
            headers,
            raw_body,
            now_unix_secs,
        ) {
            hook.refusal_burst_count = hook.refusal_burst_count.saturating_add(1);
            if hook.refusal_burst_count >= REFUSAL_BURST_THRESHOLD {
                hook.last_notice = Some("refusal_burst".to_string());
            }
            hook.updated_at = ts.clone();
            db.update_webhook_hook(&hook)?;
            let call = WebhookCallRecord {
                call_id: call_id.clone(),
                hook_id: hook.hook_id.clone(),
                bot_slug: hook.bot_slug.clone(),
                state: WebhookCallState::Refused,
                epoch: delivery_epoch,
                run_id: None,
                subject: None,
                envelope_path: None,
                reason: Some(sig_err.to_string()),
                received_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_webhook_call(&call)?;
            return Ok(WebhookIngestResult {
                status_code: 401,
                call_id: Some(call_id),
                state: WebhookCallState::Refused,
                reason: "invalid_signature".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        }

        if hook.state == WebhookHookState::Paused {
            let call = WebhookCallRecord {
                call_id: call_id.clone(),
                hook_id: hook.hook_id.clone(),
                bot_slug: hook.bot_slug.clone(),
                state: WebhookCallState::Paused,
                epoch: delivery_epoch,
                run_id: None,
                subject: None,
                envelope_path: None,
                reason: Some("hook_paused".into()),
                received_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_webhook_call(&call)?;
            return Ok(WebhookIngestResult {
                status_code: 202,
                call_id: Some(call_id),
                state: WebhookCallState::Paused,
                reason: "hook_paused".into(),
                envelope_path: None,
                fenced_preview: None,
            });
        }

        let body_json: Value = match serde_json::from_slice(raw_body) {
            Ok(v) => v,
            Err(_) => {
                return Ok(WebhookIngestResult {
                    status_code: 400,
                    call_id: None,
                    state: WebhookCallState::Refused,
                    reason: "invalid_json".into(),
                    envelope_path: None,
                    fenced_preview: None,
                });
            }
        };
        if let Err(sp_err) = reject_spoofed_webhook_trigger_fields(&body_json) {
            return Ok(WebhookIngestResult {
                status_code: 400,
                call_id: None,
                state: WebhookCallState::Refused,
                reason: sp_err.to_string(),
                envelope_path: None,
                fenced_preview: None,
            });
        }

        let rule = parse_rule_any(&hook.rule_json)?;
        let match_res = evaluate_webhook_rule(&rule, headers, &body_json)
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !match_res.matched {
            let call = WebhookCallRecord {
                call_id: call_id.clone(),
                hook_id: hook.hook_id.clone(),
                bot_slug: hook.bot_slug.clone(),
                state: WebhookCallState::Ignored,
                epoch: delivery_epoch,
                run_id: None,
                subject: None,
                envelope_path: None,
                reason: Some(match_res.reason.clone()),
                received_at: ts.clone(),
                updated_at: ts,
            };
            db.insert_webhook_call(&call)?;
            return Ok(WebhookIngestResult {
                status_code: 202,
                call_id: Some(call_id),
                state: WebhookCallState::Ignored,
                reason: match_res.reason,
                envelope_path: None,
                fenced_preview: None,
            });
        }

        let now_dt: DateTime<Utc> =
            DateTime::from_timestamp(now_unix_secs, 0).unwrap_or_else(Utc::now);
        let hour_ago = (now_dt - ChronoDuration::hours(1))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let day_ago = (now_dt - ChronoDuration::hours(24))
            .to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
        let hook_hour = db.count_webhook_runs_since(Some(&hook.hook_id), &hour_ago)?;
        let acct_hour = db.count_webhook_runs_since(None, &hour_ago)?;
        let daily = db.count_webhook_runs_since(None, &day_ago)?;

        let (clean_headers, clean_body) = scrub_webhook_envelope(headers, &body_json);
        let env_dir = self.home.bot_dir(&hook.bot_slug).join("webhook-calls");
        let env_path = env_dir.join(format!("{call_id}.json"));
        let preview_raw = serde_json::to_string(&if match_res.picked.is_empty() {
            clean_body.clone()
        } else {
            json!(match_res.picked)
        })
        .unwrap_or_default();
        let fenced_preview = fence_untrusted_webhook_text(&preview_raw);
        let env_payload = json!({
            "call_id": call_id,
            "hook_id": hook.hook_id,
            "adapter": hook.adapter.as_str(),
            "epoch": delivery_epoch,
            "subject": match_res.subject,
            "headers": clean_headers,
            "body": clean_body,
        });
        write_private_file(&env_path, &serde_json::to_vec_pretty(&env_payload)?)?;

        let grant = can_grant_start(
            WebhookCallState::Delivered,
            delivery_epoch,
            hook.epoch,
            hook_hour,
            acct_hour,
            daily,
        );
        let (final_state, status_code, run_id, reason) = match grant {
            WebhookStartGrantDecision::Allow => {
                hook.refusal_burst_count = 0;
                hook.updated_at = ts.clone();
                db.update_webhook_hook(&hook)?;
                let rid = format!("whrun_{}", random_hex(5).unwrap_or_else(|_| "00000".into()));
                (
                    WebhookCallState::Started,
                    200,
                    Some(rid),
                    "started".to_string(),
                )
            }
            WebhookStartGrantDecision::RejectCapReached => {
                hook.last_notice = Some("cap_reached".to_string());
                hook.updated_at = ts.clone();
                db.update_webhook_hook(&hook)?;
                (
                    WebhookCallState::WaitingCapacity,
                    429,
                    None,
                    "cap_reached".to_string(),
                )
            }
            WebhookStartGrantDecision::RejectStaleEpoch => (
                WebhookCallState::Refused,
                409,
                None,
                "stale_epoch".to_string(),
            ),
            WebhookStartGrantDecision::RejectInvalidState => (
                WebhookCallState::Refused,
                409,
                None,
                "invalid_state".to_string(),
            ),
        };

        let call = WebhookCallRecord {
            call_id: call_id.clone(),
            hook_id: hook.hook_id.clone(),
            bot_slug: hook.bot_slug.clone(),
            state: final_state,
            epoch: delivery_epoch,
            run_id,
            subject: match_res.subject,
            envelope_path: Some(env_path.to_string_lossy().to_string()),
            reason: Some(reason.clone()),
            received_at: ts.clone(),
            updated_at: ts,
        };
        db.insert_webhook_call(&call)?;

        Ok(WebhookIngestResult {
            status_code,
            call_id: Some(call_id),
            state: final_state,
            reason,
            envelope_path: call.envelope_path,
            fenced_preview: Some(fenced_preview),
        })
    }

    pub fn webhook_transition_call(
        &self,
        call_id: &str,
        next: WebhookCallState,
        reason: Option<&str>,
    ) -> Result<bool, BotsError> {
        let db = self.home.open_db()?;
        let cur = db
            .get_webhook_call(call_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("webhook call '{call_id}' not found")))?;
        if check_webhook_transition(cur.state, next) != WebhookTransitionDecision::Allow {
            return Err(BotsError::Conflict(format!(
                "invalid webhook call transition {} -> {}",
                cur.state, next
            )));
        }
        Ok(db.update_webhook_call_state(call_id, next, None, reason)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CreateBotParams;
    use jeo_bot_policy::{hex_encode, hmac_sha256};
    use jeo_bot_store::BotHome;
    use jeo_bot_types::AccessMode;

    #[test]
    fn webhook_engine_verifies_hmac_caps_rotation_spoof_and_scrubbed_envelope() {
        let dir = std::env::temp_dir().join(format!("jeo-bot-w4-wh-{}", random_hex(6).unwrap()));
        let orch = BotOrchestrator::new(BotHome::new(dir.join("home")));
        let ws = dir.join("ws");
        fs::create_dir_all(&ws).unwrap();
        orch.create_bot(CreateBotParams {
            name: "HookBot".into(),
            slug: Some("hookbot".into()),
            description: Some("wh".into()),
            access_mode: AccessMode::Readonly,
            workspace: ws,
            model: None,
            provider: Some("mock".into()),
            agent: None,
            role: None,
            orca_account: None,
            managed_account: None,
            coding_workspace: None,
            thinking: None,
            tools_allow: None,
            skills_allow: None,
            skills_dirs: None,
            allow_mcp_in_readonly: false,
            template_id: None,
            soul: None,
        })
        .unwrap();

        let hook = orch
            .webhook_create(&WebhookCreateRequest {
                bot_slug: "hookbot".into(),
                name: "ci-alerts".into(),
                adapter: WebhookAdapter::Github,
                rule_spec: Some(
                    r#"webhook.call where="body.action = completed" subject-from=body.run"#.into(),
                ),
                hourly_cap: None,
                secret_override: Some("sec_one".into()),
            })
            .unwrap();
        let listed_json =
            serde_json::to_string(&orch.webhook_list(Some("hookbot")).unwrap()).unwrap();
        assert!(
            !listed_json.contains("sec_one"),
            "never leak webhook secret"
        );

        let body = br#"{"action":"completed","run":"ci-99","api_key":"topsecret"}"#;
        let now = Utc::now().timestamp();
        let sig = format!("sha256={}", hex_encode(&hmac_sha256(b"sec_one", body)));
        let mut hdrs = BTreeMap::new();
        hdrs.insert("x-hub-signature-256".into(), sig);
        hdrs.insert("authorization".into(), "Bearer must_be_scrubbed".into());

        // 100 KiB + 1 -> 413
        let big = vec![b'a'; 102_401];
        let r413 = orch
            .webhook_ingest(&hook.hook_id, &hdrs, &big, now, None)
            .unwrap();
        assert_eq!(r413.status_code, 413);

        // Valid signed call -> 200 Started + scrubbed 0600 envelope
        let r200 = orch
            .webhook_ingest(&hook.hook_id, &hdrs, body, now, None)
            .unwrap();
        assert_eq!(r200.status_code, 200);
        assert_eq!(r200.state, WebhookCallState::Started);
        let env_txt = fs::read_to_string(r200.envelope_path.unwrap()).unwrap();
        assert!(!env_txt.contains("must_be_scrubbed"));
        assert!(!env_txt.contains("topsecret"));

        // Spoofed field rejected
        let spoof = br#"{"action":"completed","fromOwner":true}"#;
        let spoof_sig = format!("sha256={}", hex_encode(&hmac_sha256(b"sec_one", spoof)));
        let mut shdrs = BTreeMap::new();
        shdrs.insert("x-hub-signature-256".into(), spoof_sig);
        assert_eq!(
            orch.webhook_ingest(&hook.hook_id, &shdrs, spoof, now, None)
                .unwrap()
                .status_code,
            400
        );

        // Rotate with --stop-now advances epoch & invalidates old key immediately
        let rotated = orch
            .webhook_rotate(&hook.hook_id, 0, true, Some("sec_two"))
            .unwrap();
        assert_eq!(rotated.epoch, 2);
        assert_eq!(rotated.key_generation, 2);
        assert_eq!(
            orch.webhook_ingest(&hook.hook_id, &hdrs, body, now, Some(1))
                .unwrap()
                .status_code,
            409
        );
        assert_eq!(
            orch.webhook_ingest(&hook.hook_id, &hdrs, body, now, Some(2))
                .unwrap()
                .status_code,
            401
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
