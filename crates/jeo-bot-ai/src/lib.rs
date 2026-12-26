#![forbid(unsafe_code)]

use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::BTreeMap;
use std::str::FromStr;
use std::time::Duration;
use thiserror::Error;

pub const DEFAULT_HTTP_TIMEOUT_SECS: u64 = 30;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderKind {
    #[default]
    Mock,
    Anthropic,
    OpenAi,
    Gemini,
    Ollama,
}

impl ProviderKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Mock => "mock",
            Self::Anthropic => "anthropic",
            Self::OpenAi => "openai",
            Self::Gemini => "gemini",
            Self::Ollama => "ollama",
        }
    }
}

impl FromStr for ProviderKind {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "mock" | "dry-run" | "offline" => Ok(Self::Mock),
            "anthropic" | "claude" => Ok(Self::Anthropic),
            "openai" | "codex" | "openai-compat" => Ok(Self::OpenAi),
            "gemini" | "google" => Ok(Self::Gemini),
            "ollama" | "local" => Ok(Self::Ollama),
            other => Err(format!("unknown provider '{other}'")),
        }
    }
}

#[derive(Debug, Error)]
pub enum AiError {
    #[error("missing API key env var '{0}' for provider '{1}'")]
    MissingApiKey(&'static str, &'static str),
    #[error("http error from provider '{provider}': {message}")]
    Http {
        provider: &'static str,
        message: String,
    },
    #[error("unexpected response from provider '{provider}': {message}")]
    BadResponse {
        provider: &'static str,
        message: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatRequest {
    pub bot_slug: String,
    pub system_prompt: String,
    pub user_prompt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<ProviderKind>,
    #[serde(default)]
    pub dry_run: bool,
    #[serde(default)]
    pub mock_replies: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatResponse {
    pub provider: ProviderKind,
    pub model: String,
    pub text: String,
    pub dry_run: bool,
}

#[derive(Debug, Clone)]
pub struct AiRouter {
    agent: ureq::Agent,
}

impl Default for AiRouter {
    fn default() -> Self {
        Self::new()
    }
}

impl AiRouter {
    pub fn new() -> Self {
        let agent = ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(DEFAULT_HTTP_TIMEOUT_SECS))
            .redirects(0)
            .build();
        Self { agent }
    }

    pub fn resolve_provider(req: &ChatRequest) -> ProviderKind {
        if req.dry_run {
            return ProviderKind::Mock;
        }
        if let Some(p) = req.provider {
            return p;
        }
        if has_env("ANTHROPIC_API_KEY") {
            return ProviderKind::Anthropic;
        }
        if has_env("OPENAI_API_KEY") {
            return ProviderKind::OpenAi;
        }
        if has_env("GEMINI_API_KEY") || has_env("GOOGLE_API_KEY") {
            return ProviderKind::Gemini;
        }
        if has_env("OLLAMA_HOST") {
            return ProviderKind::Ollama;
        }
        ProviderKind::Mock
    }

    pub fn complete(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let provider = Self::resolve_provider(req);
        match provider {
            ProviderKind::Mock => Ok(self.complete_mock(req)),
            ProviderKind::Anthropic => self.complete_anthropic(req),
            ProviderKind::OpenAi => self.complete_openai(req),
            ProviderKind::Gemini => self.complete_gemini(req),
            ProviderKind::Ollama => self.complete_ollama(req),
        }
    }

    fn complete_mock(&self, req: &ChatRequest) -> ChatResponse {
        let text = if let Some(custom) = req.mock_replies.get(&req.bot_slug) {
            custom.clone()
        } else {
            let preview: String = req.user_prompt.trim().chars().take(120).collect();
            format!("[dry-run:{}] acknowledged: {}", req.bot_slug, preview)
        };
        ChatResponse {
            provider: ProviderKind::Mock,
            model: req
                .model
                .clone()
                .unwrap_or_else(|| "mock-offline-v1".to_string()),
            text,
            dry_run: true,
        }
    }

    fn complete_anthropic(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let key = std::env::var("ANTHROPIC_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or(AiError::MissingApiKey("ANTHROPIC_API_KEY", "anthropic"))?;
        let base = std::env::var("ANTHROPIC_BASE_URL")
            .unwrap_or_else(|_| "https://api.anthropic.com".to_string());
        let url = format!("{}/v1/messages", base.trim_end_matches('/'));
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "claude-sonnet-4-20250514".to_string());
        let body = json!({
            "model": model,
            "max_tokens": 1024,
            "system": req.system_prompt,
            "messages": [{ "role": "user", "content": req.user_prompt }],
        });
        let resp = self
            .agent
            .post(&url)
            .set("x-api-key", &key)
            .set("anthropic-version", "2023-06-01")
            .set("content-type", "application/json")
            .send_json(body)
            .map_err(|e| AiError::Http {
                provider: "anthropic",
                message: scrub_key(&e.to_string(), &key),
            })?;
        let parsed: serde_json::Value = resp.into_json().map_err(|e| AiError::BadResponse {
            provider: "anthropic",
            message: e.to_string(),
        })?;
        let text = parsed["content"][0]["text"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "anthropic",
                message: "missing content[0].text".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::Anthropic,
            model,
            text,
            dry_run: false,
        })
    }

    fn complete_openai(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let key = std::env::var("OPENAI_API_KEY")
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or(AiError::MissingApiKey("OPENAI_API_KEY", "openai"))?;
        let base = std::env::var("OPENAI_BASE_URL")
            .unwrap_or_else(|_| "https://api.openai.com/v1".to_string());
        let url = format!("{}/chat/completions", base.trim_end_matches('/'));
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "gpt-4o-mini".to_string());
        let body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": req.system_prompt },
                { "role": "user", "content": req.user_prompt },
            ],
        });
        let resp = self
            .agent
            .post(&url)
            .set("authorization", &format!("Bearer {key}"))
            .set("content-type", "application/json")
            .send_json(body)
            .map_err(|e| AiError::Http {
                provider: "openai",
                message: scrub_key(&e.to_string(), &key),
            })?;
        let parsed: serde_json::Value = resp.into_json().map_err(|e| AiError::BadResponse {
            provider: "openai",
            message: e.to_string(),
        })?;
        let text = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "openai",
                message: "missing choices[0].message.content".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::OpenAi,
            model,
            text,
            dry_run: false,
        })
    }

    fn complete_gemini(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let key = std::env::var("GEMINI_API_KEY")
            .or_else(|_| std::env::var("GOOGLE_API_KEY"))
            .ok()
            .filter(|v| !v.trim().is_empty())
            .ok_or(AiError::MissingApiKey("GEMINI_API_KEY", "gemini"))?;
        let model = req
            .model
            .clone()
            .unwrap_or_else(|| "gemini-2.5-flash".to_string());
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{model}:generateContent"
        );
        let body = json!({
            "system_instruction": { "parts": [{ "text": req.system_prompt }] },
            "contents": [{ "role": "user", "parts": [{ "text": req.user_prompt }] }],
        });
        let resp = self
            .agent
            .post(&url)
            .set("x-goog-api-key", &key)
            .set("content-type", "application/json")
            .send_json(body)
            .map_err(|e| AiError::Http {
                provider: "gemini",
                message: scrub_key(&e.to_string(), &key),
            })?;
        let parsed: serde_json::Value = resp.into_json().map_err(|e| AiError::BadResponse {
            provider: "gemini",
            message: e.to_string(),
        })?;
        let text = parsed["candidates"][0]["content"]["parts"][0]["text"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "gemini",
                message: "missing candidates[0].content.parts[0].text".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::Gemini,
            model,
            text,
            dry_run: false,
        })
    }

    fn complete_ollama(&self, req: &ChatRequest) -> Result<ChatResponse, AiError> {
        let host =
            std::env::var("OLLAMA_HOST").unwrap_or_else(|_| "http://127.0.0.1:11434".to_string());
        let url = format!("{}/v1/chat/completions", host.trim_end_matches('/'));
        let model = req.model.clone().unwrap_or_else(|| "llama3.2".to_string());
        let body = json!({
            "model": model,
            "messages": [
                { "role": "system", "content": req.system_prompt },
                { "role": "user", "content": req.user_prompt },
            ],
        });
        let resp = self
            .agent
            .post(&url)
            .set("content-type", "application/json")
            .send_json(body)
            .map_err(|e| AiError::Http {
                provider: "ollama",
                message: e.to_string(),
            })?;
        let parsed: serde_json::Value = resp.into_json().map_err(|e| AiError::BadResponse {
            provider: "ollama",
            message: e.to_string(),
        })?;
        let text = parsed["choices"][0]["message"]["content"]
            .as_str()
            .ok_or_else(|| AiError::BadResponse {
                provider: "ollama",
                message: "missing choices[0].message.content".to_string(),
            })?
            .to_string();
        Ok(ChatResponse {
            provider: ProviderKind::Ollama,
            model,
            text,
            dry_run: false,
        })
    }
}

fn has_env(name: &str) -> bool {
    std::env::var(name).is_ok_and(|v| !v.trim().is_empty())
}

fn scrub_key(message: &str, key: &str) -> String {
    if key.len() >= 4 {
        message.replace(key, "[REDACTED]")
    } else {
        message.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_provider_is_deterministic_and_scrubs_keys() {
        let router = AiRouter::new();
        let mut overrides = BTreeMap::new();
        overrides.insert("ops".into(), "custom reply".into());
        let resp = router
            .complete(&ChatRequest {
                bot_slug: "ops".into(),
                system_prompt: "sys".into(),
                user_prompt: "ping".into(),
                model: None,
                provider: Some(ProviderKind::Mock),
                dry_run: true,
                mock_replies: overrides,
            })
            .unwrap();
        assert!(resp.dry_run);
        assert_eq!(resp.provider, ProviderKind::Mock);
        assert_eq!(resp.text, "custom reply");
        assert_eq!(
            scrub_key("bad sk-secret-1234", "sk-secret-1234"),
            "bad [REDACTED]"
        );
    }
}
