//! Items FSM runtime, optimistic concurrency, close guard, multi-question
//! `NeedsYou` decision cards, and 3-day `Waiting` check-back sweep.

use crate::{BotOrchestrator, BotsError, MailSendRequest};
use chrono::{DateTime, Utc};
use jeo_bot_policy::{
    clamp_item_title, is_waiting_checkback_due, redact_secrets, validate_item_question_input,
    ItemPolicyError, WAITING_CHECKBACK_SECS,
};
use jeo_bot_store::{NewQuestionInput, StoreError};
use jeo_bot_types::{
    AgentMailKind, ItemCounts, ItemDetail, ItemLink, ItemRecord, ItemState, MailPriority,
};

#[derive(Debug, Clone)]
pub struct ItemQuestionDraft {
    pub prompt: String,
    pub options: Vec<String>,
    pub recommended: Option<u32>,
    pub multi: bool,
}

#[derive(Debug, Clone, Default)]
pub struct ItemSetRequest {
    pub item_id: u64,
    pub expected_version: Option<i64>,
    pub status: Option<ItemState>,
    pub comment: Option<String>,
    pub waiting_note: Option<String>,
    pub force: bool,
    pub reason: Option<String>,
    pub actor: String,
    pub questions: Vec<ItemQuestionDraft>,
}

#[derive(Debug, Clone)]
pub struct ItemAnswerInput {
    pub question_id: u64,
    pub selected_options: Vec<u32>,
    pub custom_text: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ItemAnswerResult {
    pub item: ItemRecord,
    pub all_answered: bool,
    pub mail_emitted: bool,
}

fn map_item_policy_err(err: ItemPolicyError) -> BotsError {
    match err {
        ItemPolicyError::VersionConflict { expected, actual } => BotsError::Conflict(
            serde_json::json!({
                "code": "version_conflict",
                "expected": expected,
                "actual": actual,
            })
            .to_string(),
        ),
        ItemPolicyError::CloseBlocked {
            active_workers,
            pending_waits,
            open_prs,
        } => BotsError::Conflict(
            serde_json::json!({
                "code": "close_blocked",
                "active_workers": active_workers,
                "pending_waits": pending_waits,
                "open_prs": open_prs,
                "message": "pass --force --reason '...' to override",
            })
            .to_string(),
        ),
        other => BotsError::InvalidArg(other.to_string()),
    }
}

impl BotOrchestrator {
    pub fn item_add(
        &self,
        bot_slug: &str,
        title: &str,
        status: ItemState,
        description: &str,
        done_means: &str,
        assignee: &str,
    ) -> Result<ItemRecord, BotsError> {
        let clean_title = clamp_item_title(&redact_secrets(title).text);
        if clean_title.is_empty() {
            return Err(BotsError::InvalidArg("item title must not be empty".into()));
        }
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({ "action": "add", "bot": bot_slug.trim(), "title": clean_title, "status": status.as_str() }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!("item add blocked: {reason}")));
        }
        let db = self.home.open_db()?;
        Ok(db.create_item(
            bot_slug.trim(),
            &clean_title,
            status,
            &redact_secrets(description).text,
            &redact_secrets(done_means).text,
            if assignee.trim().is_empty() {
                "bot"
            } else {
                assignee.trim()
            },
        )?)
    }

    pub fn item_list(
        &self,
        bot_slug: Option<&str>,
        status: Option<ItemState>,
        limit: usize,
    ) -> Result<(Vec<ItemRecord>, ItemCounts), BotsError> {
        let db = self.home.open_db()?;
        let items = db.list_items(bot_slug, status, limit)?;
        let counts = db.item_counts()?;
        Ok((items, counts))
    }

    pub fn item_show(&self, item_id: u64) -> Result<ItemDetail, BotsError> {
        let db = self.home.open_db()?;
        db.get_item_detail(item_id)?
            .ok_or_else(|| BotsError::InvalidArg(format!("item #{item_id} not found")))
    }

    pub fn item_set(&self, req: &ItemSetRequest) -> Result<ItemRecord, BotsError> {
        let mut validated_qs = Vec::with_capacity(req.questions.len());
        for q in &req.questions {
            let v = validate_item_question_input(&q.prompt, &q.options, q.recommended, q.multi)
                .map_err(map_item_policy_err)?;
            validated_qs.push(NewQuestionInput {
                prompt: v.prompt,
                options: v.options,
                recommended: v.recommended,
                multi: v.multi,
            });
        }
        let effective_status = if !validated_qs.is_empty() && req.status.is_none() {
            Some(ItemState::NeedsYou)
        } else {
            req.status
        };
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({ "action": "set", "item_id": req.item_id, "status": effective_status.map(|s| s.as_str()) }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!("item set blocked: {reason}")));
        }
        let db = self.home.open_db()?;
        // H1 + M10: route terminal status targets through the same atomic close guard inside the DB txn.
        let updated = db
            .update_item_atomic_guarded(
                req.item_id,
                req.expected_version,
                effective_status,
                req.waiting_note.as_deref(),
                None,
                req.force,
                req.reason.as_deref(),
                req.comment.as_deref(),
                if req.actor.trim().is_empty() {
                    "owner"
                } else {
                    req.actor.trim()
                },
                if validated_qs.is_empty() {
                    None
                } else {
                    Some(&validated_qs)
                },
            )
            .map_err(|e| match StoreError::from(e) {
                StoreError::Conflict(msg) => BotsError::Conflict(msg),
                other => BotsError::Store(other),
            })?;
        drop(db);
        if matches!(updated.status, ItemState::Done | ItemState::Canceled) {
            let _ = self.append_monthly_journal_entry(
                &updated.bot_slug,
                updated.id,
                updated.status.as_str(),
                None,
                &updated.title,
                req.reason.as_deref(),
            );
        }
        Ok(updated)
    }

    pub fn item_comment(
        &self,
        item_id: u64,
        actor: &str,
        message: &str,
    ) -> Result<ItemDetail, BotsError> {
        let clean = redact_secrets(message.trim()).text;
        if clean.is_empty() {
            return Err(BotsError::InvalidArg("comment must not be empty".into()));
        }
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({ "action": "comment", "item_id": item_id, "actor": actor }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "item comment blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        if db.get_item(item_id)?.is_none() {
            return Err(BotsError::InvalidArg(format!("item #{item_id} not found")));
        }
        db.append_item_event(item_id, "commented", actor, &clean, None)?;
        drop(db);
        self.item_show(item_id)
    }

    pub fn item_link(
        &self,
        item_id: u64,
        kind: &str,
        target: &str,
        label: Option<&str>,
        state: &str,
        actor: &str,
    ) -> Result<ItemLink, BotsError> {
        let k = kind.trim().to_ascii_lowercase();
        if !matches!(
            k.as_str(),
            "dispatch" | "pr" | "url" | "file" | "automation"
        ) {
            return Err(BotsError::InvalidArg(format!(
                "invalid link kind '{kind}' (expected: dispatch, pr, url, file, automation)"
            )));
        }
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({
                    "action": "link",
                    "item_id": item_id,
                    "kind": k,
                    "target": target.trim(),
                    "actor": actor,
                }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "item link blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        if db.get_item(item_id)?.is_none() {
            return Err(BotsError::InvalidArg(format!("item #{item_id} not found")));
        }
        Ok(db.add_item_link(item_id, &k, target.trim(), label, state.trim(), actor)?)
    }

    pub fn item_answer(
        &self,
        item_id: u64,
        answers: &[ItemAnswerInput],
        actor: &str,
    ) -> Result<ItemAnswerResult, BotsError> {
        if answers.is_empty() {
            return Err(BotsError::InvalidArg(
                "at least one answer is required".into(),
            ));
        }
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({
                    "action": "answer",
                    "item_id": item_id,
                    "actor": actor,
                    "answer_count": answers.len()
                }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "item answer blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        let batch: Vec<(u64, &[u32], Option<&str>)> = answers
            .iter()
            .map(|a| {
                (
                    a.question_id,
                    a.selected_options.as_slice(),
                    a.custom_text.as_deref(),
                )
            })
            .collect();
        let (item, all_answered) = db.record_item_question_answers_batch(item_id, &batch, actor)?;
        drop(db);

        let mut mail_emitted = false;
        if all_answered {
            let _ = self.orch_mail_send(&MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: None,
                item_id: Some(item.id),
                thread_id: Some(format!("item:{}", item.id)),
                reply_to_id: None,
                from_addr: actor.to_string(),
                to_addr: format!("bot:{}", item.bot_slug),
                kind: AgentMailKind::Decision,
                priority: MailPriority::High,
                subject: format!("Item #{} answered: {}", item.id, item.title),
                body: format!(
                    "All open decision questions on item #{} were answered. Status is now '{}'.",
                    item.id, item.status
                ),
                payload_json: None,
                chat: None,
            })?;
            mail_emitted = true;
        }
        Ok(ItemAnswerResult {
            item,
            all_answered,
            mail_emitted,
        })
    }

    pub fn item_close(
        &self,
        item_id: u64,
        target_state: ItemState,
        expected_version: Option<i64>,
        force: bool,
        reason: Option<&str>,
        actor: &str,
    ) -> Result<ItemRecord, BotsError> {
        if !matches!(target_state, ItemState::Done | ItemState::Canceled) {
            return Err(BotsError::InvalidArg(
                "item_close target must be Done or Canceled".into(),
            ));
        }
        let phost = jeo_bot_plugins::PluginHost::new(self.home.clone());
        let hk = phost
            .dispatch_hook(
                jeo_bot_types::PluginHookEvent::OnItemChange,
                serde_json::json!({ "action": "close", "item_id": item_id, "target_state": target_state.as_str(), "actor": actor }),
            )
            .map_err(|e| BotsError::InvalidArg(e.to_string()))?;
        if !hk.allowed {
            let reason = hk
                .outcomes
                .iter()
                .find_map(|o| o.reason.clone())
                .unwrap_or_else(|| "denied by plugin on_item_change hook".to_string());
            return Err(BotsError::InvalidArg(format!(
                "item close blocked: {reason}"
            )));
        }
        let db = self.home.open_db()?;
        // M10: blocker check executes inside the same BEGIN IMMEDIATE savepoint as the update.
        let updated = db
            .update_item_atomic_guarded(
                item_id,
                expected_version,
                Some(target_state),
                None,
                None,
                force,
                reason,
                None,
                actor,
                None,
            )
            .map_err(|e| match StoreError::from(e) {
                StoreError::Conflict(msg) => BotsError::Conflict(msg),
                other => BotsError::Store(other),
            })?;
        drop(db);
        let _ = self.append_monthly_journal_entry(
            &updated.bot_slug,
            updated.id,
            updated.status.as_str(),
            None,
            &updated.title,
            reason,
        );
        Ok(updated)
    }

    /// Sweeps `Waiting` items with no linked active wake past `WAITING_CHECKBACK_SECS` (3 days).
    pub fn sweep_waiting_checkbacks(&self, at: Option<DateTime<Utc>>) -> Result<usize, BotsError> {
        let now = at.unwrap_or_else(Utc::now);
        let db = self.home.open_db()?;
        let waiting_items = db.list_items(None, Some(ItemState::Waiting), 200)?;
        let mut sent = 0usize;
        for item in waiting_items {
            if item.waiting_checkback_sent_at.is_some() {
                continue;
            }
            let Some(ref since_raw) = item.waiting_since else {
                continue;
            };
            let Ok(since_dt) = DateTime::parse_from_rfc3339(since_raw) else {
                continue;
            };
            let elapsed = now
                .signed_duration_since(since_dt.with_timezone(&Utc))
                .num_seconds()
                .max(0) as u64;
            let has_wake = db.item_has_active_wake(item.id).unwrap_or(false);
            if !is_waiting_checkback_due(elapsed, has_wake) {
                continue;
            }
            let ts = now.to_rfc3339_opts(chrono::SecondsFormat::Millis, true);
            db.append_item_event(
                item.id,
                "waiting_checkback",
                "system:scheduler",
                &format!(
                    "3-day check-back triggered after {}s in Waiting without linked wake automation",
                    elapsed
                ),
                None,
            )?;
            db.mark_item_waiting_checkback_sent(item.id, &ts)?;
            drop(db);
            let _ = self.orch_mail_send(&MailSendRequest {
                run_id: None,
                task_id: None,
                dispatch_id: None,
                item_id: Some(item.id),
                thread_id: Some(format!("item:{}", item.id)),
                reply_to_id: None,
                from_addr: "system:scheduler".to_string(),
                to_addr: format!("bot:{}", item.bot_slug),
                kind: AgentMailKind::Status,
                priority: MailPriority::Normal,
                subject: format!("3-day check-back: item #{}", item.id),
                body: format!(
                    "Item #{} ({}) has been Waiting for >= {}s with no linked wake automation.",
                    item.id, item.title, WAITING_CHECKBACK_SECS
                ),
                payload_json: None,
                chat: None,
            });
            sent += 1;
            // Re-open db on next iteration.
            return Ok(sent + self.sweep_waiting_checkbacks(Some(now))?);
        }
        Ok(sent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;
    use jeo_bot_store::BotHome;
    use std::fs;

    #[test]
    fn items_lifecycle_version_conflict_close_guard_questions_and_checkback() {
        let base = std::env::temp_dir().join(format!(
            "jeo-items-rt-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&base).unwrap();
        let orch = BotOrchestrator::new(BotHome::new(base.clone()));

        let item = orch
            .item_add(
                "alpha",
                "Release Wave 1",
                ItemState::Planned,
                "desc",
                "green CI",
                "bot",
            )
            .unwrap();
        assert_eq!(item.version, 1);

        // Version conflict rejected
        let conflict = orch
            .item_set(&ItemSetRequest {
                item_id: item.id,
                expected_version: Some(99),
                status: Some(ItemState::Working),
                actor: "owner".into(),
                ..Default::default()
            })
            .unwrap_err();
        assert!(
            conflict.to_string().contains("version_conflict"),
            "{conflict}"
        );

        // Move to NeedsYou with batch 1, then replace with batch 2
        let needs = orch
            .item_set(&ItemSetRequest {
                item_id: item.id,
                expected_version: Some(1),
                status: Some(ItemState::NeedsYou),
                actor: "bot:alpha".into(),
                questions: vec![ItemQuestionDraft {
                    prompt: "Old question?".into(),
                    options: vec!["A".into(), "B".into()],
                    recommended: Some(1),
                    multi: false,
                }],
                ..Default::default()
            })
            .unwrap();
        assert_eq!(needs.status, ItemState::NeedsYou);
        assert_eq!(needs.version, 2);

        orch.item_set(&ItemSetRequest {
            item_id: item.id,
            expected_version: Some(2),
            actor: "bot:alpha".into(),
            questions: vec![ItemQuestionDraft {
                prompt: "Deploy strategy?".into(),
                options: vec!["Canary".into(), "BlueGreen".into()],
                recommended: Some(1),
                multi: false,
            }],
            ..Default::default()
        })
        .unwrap();

        let detail = orch.item_show(item.id).unwrap();
        let open_qs: Vec<_> = detail
            .questions
            .iter()
            .filter(|q| q.status == "open")
            .collect();
        assert_eq!(open_qs.len(), 1);
        assert_eq!(open_qs[0].prompt, "Deploy strategy?");

        // Answer question -> transitions back to Working and emits Decision mail
        let ans = orch
            .item_answer(
                item.id,
                &[ItemAnswerInput {
                    question_id: open_qs[0].id,
                    selected_options: vec![1],
                    custom_text: None,
                }],
                "owner",
            )
            .unwrap();
        assert!(ans.all_answered);
        assert!(ans.mail_emitted);
        assert_eq!(ans.item.status, ItemState::Working);

        let mail = orch.orch_mail_list(None, None, false, 10).unwrap();
        assert!(mail.iter().any(|m| m.kind == AgentMailKind::Decision));

        // Open PR blocks Done unless --force --reason (including via item_set — H1)
        orch.item_link(item.id, "pr", "org/repo#9", None, "open", "bot:alpha")
            .unwrap();
        let set_blocked = orch.item_set(&ItemSetRequest {
            item_id: item.id,
            status: Some(ItemState::Done),
            actor: "owner".into(),
            ..Default::default()
        });
        assert!(set_blocked
            .unwrap_err()
            .to_string()
            .contains("close_blocked"));
        assert!(orch
            .item_close(item.id, ItemState::Done, None, false, None, "owner")
            .is_err());

        // M1: upsert PR link to merged clears close guard
        let l1 = orch
            .item_link(item.id, "pr", "org/repo#9", None, "merged", "bot:alpha")
            .unwrap();
        assert_eq!(l1.state, "merged");
        let closed = orch
            .item_close(item.id, ItemState::Done, None, false, None, "owner")
            .unwrap();
        assert_eq!(closed.status, ItemState::Done);

        // M11: partial invalid answer batch rolls back atomically
        let b_item = orch
            .item_add(
                "alpha",
                "Batch atomicity",
                ItemState::Planned,
                "",
                "",
                "bot",
            )
            .unwrap();
        orch.item_set(&ItemSetRequest {
            item_id: b_item.id,
            status: Some(ItemState::NeedsYou),
            actor: "bot:alpha".into(),
            questions: vec![
                ItemQuestionDraft {
                    prompt: "First question?".into(),
                    options: vec!["Yes".into(), "No".into()],
                    recommended: Some(1),
                    multi: false,
                },
                ItemQuestionDraft {
                    prompt: "Second question?".into(),
                    options: vec!["A".into(), "B".into()],
                    recommended: Some(1),
                    multi: false,
                },
            ],
            ..Default::default()
        })
        .unwrap();
        let bq: Vec<_> = orch
            .item_show(b_item.id)
            .unwrap()
            .questions
            .into_iter()
            .filter(|q| q.status == "open")
            .collect();
        assert_eq!(bq.len(), 2);
        assert!(orch
            .item_answer(
                b_item.id,
                &[
                    ItemAnswerInput {
                        question_id: bq[0].id,
                        selected_options: vec![1],
                        custom_text: None,
                    },
                    ItemAnswerInput {
                        question_id: bq[1].id,
                        selected_options: vec![99],
                        custom_text: None,
                    },
                ],
                "owner",
            )
            .is_err());
        let after_fail = orch.item_show(b_item.id).unwrap();
        assert!(after_fail.answers.is_empty());
        assert_eq!(
            after_fail
                .questions
                .iter()
                .filter(|q| q.status == "open")
                .count(),
            2
        );

        // 3-day Waiting check-back
        let w_item = orch
            .item_add("alpha", "Wait item", ItemState::Waiting, "", "", "bot")
            .unwrap();
        let db = orch.home.open_db().unwrap();
        let four_days_ago = (Utc::now() - Duration::days(4)).to_rfc3339();
        db.set_item_waiting_since_for_test(w_item.id, &four_days_ago)
            .unwrap();
        drop(db);
        assert_eq!(orch.sweep_waiting_checkbacks(None).unwrap(), 1);
        assert_eq!(orch.sweep_waiting_checkbacks(None).unwrap(), 0);

        let _ = fs::remove_dir_all(&base);
    }
}
