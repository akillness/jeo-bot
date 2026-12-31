//! D3: Host-side redacted OTel JSONL `telemetry-proxy` sink & export (`jeo-bot telemetry`).

use crate::{BotOrchestrator, BotsError};
use jeo_bot_policy::{redact_secrets, redact_secrets_and_pii};
use jeo_bot_store::{ensure_private_dir, now_iso, NewActivityEvent};
use jeo_bot_types::TelemetryStatus;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;

pub const TELEMETRY_DIR_NAME: &str = "telemetry";
pub const TELEMETRY_SINK_FILE: &str = "otel.jsonl";
pub const TELEMETRY_MAX_ATTR_CHARS: usize = 2048;

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        s.chars().take(max).collect()
    }
}

impl BotOrchestrator {
    pub fn telemetry_sink_path(&self) -> PathBuf {
        self.home
            .root
            .join(TELEMETRY_DIR_NAME)
            .join(TELEMETRY_SINK_FILE)
    }

    /// Appends a secret/PII-redacted structured event to both the hash-chained `activity_log`
    /// and `$JEO_BOT_HOME/telemetry/otel.jsonl` (mode `0600` in `0700` dir, symlink-refused).
    #[allow(clippy::too_many_arguments)]
    pub fn telemetry_emit(
        &self,
        source: &str,
        event_name: &str,
        severity: &str,
        space_slug: Option<&str>,
        bot_slug: Option<&str>,
        message: &str,
        attrs: &Value,
    ) -> Result<Value, BotsError> {
        let clean_source = redact_secrets(source.trim()).text;
        let clean_name = redact_secrets(event_name.trim()).text;
        let clean_sev = match severity.trim().to_ascii_uppercase().as_str() {
            "DEBUG" | "INFO" | "WARN" | "ERROR" => severity.trim().to_ascii_uppercase(),
            _ => "INFO".to_string(),
        };
        let clean_msg = truncate_chars(
            &redact_secrets_and_pii(message).text,
            TELEMETRY_MAX_ATTR_CHARS,
        );
        let clean_attrs_str = truncate_chars(
            &redact_secrets_and_pii(&attrs.to_string()).text,
            TELEMETRY_MAX_ATTR_CHARS,
        );
        let clean_attrs = serde_json::from_str::<Value>(&clean_attrs_str)
            .unwrap_or_else(|_| json!({ "raw": clean_attrs_str }));
        let ts = now_iso();
        let time_unix_nano = chrono::Utc::now()
            .timestamp_nanos_opt()
            .unwrap_or(0)
            .to_string();

        let dir = self.home.root.join(TELEMETRY_DIR_NAME);
        if dir.exists() || fs::symlink_metadata(&dir).is_ok() {
            let meta = fs::symlink_metadata(&dir)?;
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(BotsError::InvalidArg(
                    "telemetry directory must not be a symlink".into(),
                ));
            }
        } else {
            ensure_private_dir(&dir)?;
        }
        let sink = dir.join(TELEMETRY_SINK_FILE);
        if sink.exists() || fs::symlink_metadata(&sink).is_ok() {
            let meta = fs::symlink_metadata(&sink)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(BotsError::InvalidArg(
                    "telemetry sink must be a regular non-symlink file".into(),
                ));
            }
        }

        let rec = json!({
            "timeUnixNano": time_unix_nano,
            "timestamp": ts,
            "severityText": clean_sev,
            "event": clean_name,
            "source": clean_source,
            "space_slug": space_slug,
            "bot_slug": bot_slug,
            "body": clean_msg,
            "attributes": clean_attrs,
        });
        let mut line = serde_json::to_string(&rec)?;
        line.push('\n');

        let mut opts = OpenOptions::new();
        opts.create(true).append(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            opts.mode(0o600);
        }
        let mut f = opts.open(&sink)?;
        f.write_all(line.as_bytes())?;
        f.flush()?;

        if let Ok(db) = self.home.open_db() {
            let _ = db.append_activity_log(&NewActivityEvent {
                space_slug: space_slug.map(|s| s.to_string()),
                bot_slug: bot_slug.map(|s| s.to_string()),
                actor: clean_source,
                category: "telemetry".to_string(),
                action: clean_name,
                provenance_tier: "system_internal".to_string(),
                safety_verdict: "allow".to_string(),
                summary: clean_msg,
                receipt_hash: None,
            });
        }
        Ok(rec)
    }

    pub fn telemetry_status(&self) -> Result<TelemetryStatus, BotsError> {
        let sink = self.telemetry_sink_path();
        let (sink_exists, sink_bytes, sink_lines) = if sink.is_file() {
            let meta = fs::symlink_metadata(&sink)?;
            if meta.file_type().is_symlink() {
                return Err(BotsError::InvalidArg(
                    "telemetry sink must not be a symlink".into(),
                ));
            }
            let txt = fs::read_to_string(&sink).unwrap_or_default();
            let lines = txt.lines().filter(|l| !l.trim().is_empty()).count();
            (true, meta.len(), lines)
        } else {
            (false, 0, 0)
        };
        let activity_entries = self
            .home
            .open_db()
            .and_then(|db| db.list_activity_log(None, None, None, 10_000))
            .map(|v| v.len() as u64)
            .unwrap_or(0);
        Ok(TelemetryStatus {
            sink_path: sink.to_string_lossy().to_string(),
            sink_exists,
            sink_bytes,
            sink_lines,
            activity_entries,
            redaction_enabled: true,
        })
    }

    pub fn telemetry_tail(&self, limit: usize) -> Result<Vec<Value>, BotsError> {
        let cap = limit.clamp(1, 500);
        let sink = self.telemetry_sink_path();
        let mut records: Vec<Value> = Vec::new();
        if sink.is_file() {
            let meta = fs::symlink_metadata(&sink)?;
            if !meta.file_type().is_symlink() {
                let raw = fs::read_to_string(&sink)?;
                for line in raw.lines().filter(|l| !l.trim().is_empty()) {
                    if let Ok(v) = serde_json::from_str::<Value>(line) {
                        records.push(v);
                    }
                }
            }
        }
        if records.is_empty() {
            if let Ok(db) = self.home.open_db() {
                for e in db.list_activity_log(None, None, None, cap)? {
                    records.push(json!({
                        "timestamp": e.created_at,
                        "severityText": "INFO",
                        "event": format!("{}.{}", e.category, e.action),
                        "source": e.actor,
                        "space_slug": e.space_slug,
                        "bot_slug": e.bot_slug,
                        "body": e.summary,
                        "entry_hash": e.entry_hash,
                    }));
                }
            }
        }
        if records.len() > cap {
            records = records.split_off(records.len() - cap);
        }
        Ok(records)
    }

    pub fn telemetry_export(&self, format: &str, limit: usize) -> Result<String, BotsError> {
        let records = self.telemetry_tail(limit)?;
        match format.trim().to_ascii_lowercase().as_str() {
            "jsonl" => {
                let mut out = String::new();
                for r in records {
                    out.push_str(&serde_json::to_string(&r)?);
                    out.push('\n');
                }
                Ok(out)
            }
            "otel-json" | "otel" | "otlp" => {
                let log_records: Vec<Value> = records
                    .into_iter()
                    .map(|r| {
                        let ts = r
                            .get("timeUnixNano")
                            .and_then(Value::as_str)
                            .unwrap_or("0")
                            .to_string();
                        let sev = r
                            .get("severityText")
                            .and_then(Value::as_str)
                            .unwrap_or("INFO")
                            .to_string();
                        let body = r
                            .get("body")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        let event_name = r
                            .get("event")
                            .and_then(Value::as_str)
                            .unwrap_or("jeo.event")
                            .to_string();
                        json!({
                            "timeUnixNano": ts,
                            "severityText": sev,
                            "body": { "stringValue": body },
                            "attributes": [
                                { "key": "event.name", "value": { "stringValue": event_name } },
                                { "key": "source", "value": { "stringValue": r.get("source").and_then(Value::as_str).unwrap_or("host") } },
                            ],
                        })
                    })
                    .collect();
                let payload = json!({
                    "resourceLogs": [{
                        "resource": {
                            "attributes": [
                                { "key": "service.name", "value": { "stringValue": "jeo-bot" } },
                                { "key": "jeo.redacted", "value": { "boolValue": true } },
                            ]
                        },
                        "scopeLogs": [{
                            "scope": { "name": "jeo-bot-telemetry-proxy", "version": "1.0" },
                            "logRecords": log_records,
                        }]
                    }]
                });
                Ok(serde_json::to_string_pretty(&payload)?)
            }
            other => Err(BotsError::InvalidArg(format!(
                "unsupported telemetry format '{other}' (expected: otel-json, jsonl)"
            ))),
        }
    }
}
