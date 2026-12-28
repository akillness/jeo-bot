use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

pub const API_PROVIDER_NAMES: [&str; 7] = [
    "openai",
    "anthropic",
    "gemini",
    "openrouter",
    "ollama",
    "llama-cpp",
    "vllm",
];

pub fn is_local_api_provider(provider: &str) -> bool {
    matches!(provider, "ollama" | "llama-cpp" | "vllm")
}

pub fn provider_supports_api_key(provider: &str) -> bool {
    provider != "ollama"
}

pub fn provider_supports_keyless_local(provider: &str) -> bool {
    matches!(provider, "ollama" | "llama-cpp" | "vllm")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiAuthSource {
    StoredKey,
    EnvVar,
    Local,
}

impl ApiAuthSource {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::StoredKey => "stored_key",
            Self::EnvVar => "env_var",
            Self::Local => "local",
        }
    }
}

impl fmt::Display for ApiAuthSource {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl FromStr for ApiAuthSource {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "stored_key" | "stored-key" | "stored" => Ok(Self::StoredKey),
            "env_var" | "env-var" | "env" => Ok(Self::EnvVar),
            "local" => Ok(Self::Local),
            _ => Err("invalid api auth source (expected: stored_key, env_var, local)".to_string()),
        }
    }
}

const fn default_cred_enabled() -> bool {
    true
}

const fn default_credentials_version() -> u32 {
    1
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCredentialEntry {
    pub provider: String,
    pub auth_source: ApiAuthSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub default_model: String,
    #[serde(default = "default_cred_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub updated_at: String,
}

impl ProviderCredentialEntry {
    pub fn has_stored_key(&self) -> bool {
        self.api_key
            .as_deref()
            .is_some_and(|k| !k.trim().is_empty())
    }
}

impl fmt::Debug for ProviderCredentialEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let key_repr = if self.api_key.is_some() {
            "[REDACTED]"
        } else {
            "None"
        };
        f.debug_struct("ProviderCredentialEntry")
            .field("provider", &self.provider)
            .field("auth_source", &self.auth_source)
            .field("api_key", &key_repr)
            .field("api_key_env", &self.api_key_env)
            .field("base_url", &self.base_url)
            .field("default_model", &self.default_model)
            .field("enabled", &self.enabled)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProviderCredentialsFile {
    #[serde(default = "default_credentials_version")]
    pub version: u32,
    #[serde(default)]
    pub providers: BTreeMap<String, ProviderCredentialEntry>,
    #[serde(default)]
    pub updated_at: String,
}

impl Default for ProviderCredentialsFile {
    fn default() -> Self {
        Self {
            version: default_credentials_version(),
            providers: BTreeMap::new(),
            updated_at: String::new(),
        }
    }
}

impl fmt::Debug for ProviderCredentialsFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ProviderCredentialsFile")
            .field("version", &self.version)
            .field("providers", &self.providers)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Safe public status DTO for API/local providers.
/// Structurally contains ZERO `api_key` field.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ApiProviderStatus {
    pub provider: String,
    pub display_name: String,
    pub kind: String,
    pub configured: bool,
    pub auth_source: String,
    pub has_stored_key: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub api_key_env: Option<String>,
    pub env_key_present: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub base_url: Option<String>,
    pub default_base_url: String,
    pub default_model: String,
    pub enabled: bool,
    pub available: bool,
    #[serde(default)]
    pub supports_api_key: bool,
    #[serde(default)]
    pub supports_keyless_local: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability_reason: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
}

pub fn api_provider_display_name(provider: &str) -> &'static str {
    match provider {
        "openai" => "OpenAI API",
        "anthropic" => "Anthropic API",
        "gemini" => "Google Gemini API",
        "openrouter" => "OpenRouter API",
        "ollama" => "Ollama (Local)",
        "llama-cpp" => "llama.cpp Server",
        "vllm" => "vLLM Server",
        _ => "API Provider",
    }
}

pub fn api_provider_default_base_url(provider: &str) -> &'static str {
    match provider {
        "openai" => "https://api.openai.com/v1",
        "anthropic" => "https://api.anthropic.com",
        "gemini" => "https://generativelanguage.googleapis.com",
        "openrouter" => "https://openrouter.ai/api/v1",
        "ollama" => "http://127.0.0.1:11434",
        "llama-cpp" => "http://127.0.0.1:8080/v1",
        "vllm" => "http://127.0.0.1:8000/v1",
        _ => "",
    }
}

pub fn api_provider_default_model(provider: &str) -> &'static str {
    match provider {
        "openai" => "gpt-4o-mini",
        "anthropic" => "claude-sonnet-4-6",
        "gemini" => "gemini-2.5-flash",
        "openrouter" => "anthropic/claude-3.5-sonnet",
        "ollama" => "llama3.2",
        "llama-cpp" => "local-model",
        "vllm" => "default",
        _ => "default",
    }
}

pub fn curated_models_for_api_provider(provider: &str) -> &'static [&'static str] {
    match provider {
        "openai" => &["gpt-4o-mini", "gpt-4.1", "gpt-5", "o3-mini", "gpt-4o"],
        "anthropic" => &[
            "claude-sonnet-4-6",
            "claude-opus-4-6",
            "claude-sonnet-4-5",
            "claude-haiku-4-5",
        ],
        "gemini" => &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
        "openrouter" => &[
            "anthropic/claude-3.5-sonnet",
            "openai/gpt-4o-mini",
            "google/gemini-2.5-flash",
            "deepseek/deepseek-chat",
        ],
        "ollama" => &["llama3.2", "llama3.3", "qwen2.5-coder", "mistral"],
        "llama-cpp" => &["local-model", "qwen2.5-coder", "llama3.3", "deepseek-r1"],
        "vllm" => &[
            "default",
            "Qwen/Qwen2.5-Coder-32B-Instruct",
            "meta-llama/Llama-3.3-70B-Instruct",
            "deepseek-ai/DeepSeek-R1",
        ],
        _ => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credential_entry_and_file_debug_redact_api_key() {
        let secret = "sk-proj-SUPERSECRETKEY9876543210ABCDEF";
        let entry = ProviderCredentialEntry {
            provider: "openai".to_string(),
            auth_source: ApiAuthSource::StoredKey,
            api_key: Some(secret.to_string()),
            api_key_env: None,
            base_url: None,
            default_model: "gpt-4o-mini".to_string(),
            enabled: true,
            updated_at: "2026-12-28T00:00:00Z".to_string(),
        };
        assert!(entry.has_stored_key());
        let dbg_compact = format!("{entry:?}");
        let dbg_pretty = format!("{entry:#?}");
        assert!(dbg_compact.contains("[REDACTED]"));
        assert!(dbg_pretty.contains("[REDACTED]"));
        for needle in ["sk-proj", "SUPERSECRET", "9876543210", "ABCDEF"] {
            assert!(
                !dbg_compact.contains(needle),
                "leaked {needle} in compact debug"
            );
            assert!(
                !dbg_pretty.contains(needle),
                "leaked {needle} in pretty debug"
            );
        }

        let mut file = ProviderCredentialsFile::default();
        file.providers.insert("openai".to_string(), entry.clone());
        let fdbg = format!("{file:?}");
        let fdbg_pretty = format!("{file:#?}");
        assert!(fdbg.contains("[REDACTED]"));
        assert!(!fdbg.contains("SUPERSECRET"));
        assert!(!fdbg_pretty.contains("SUPERSECRET"));
        assert!(!fdbg.contains("sk-proj"));

        let json = serde_json::to_string(&file).expect("serialize");
        let back: ProviderCredentialsFile = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(back, file);

        let no_key = ProviderCredentialEntry {
            api_key: None,
            auth_source: ApiAuthSource::EnvVar,
            api_key_env: Some("OPENAI_API_KEY".to_string()),
            ..entry
        };
        assert!(!no_key.has_stored_key());
        assert!(format!("{no_key:?}").contains("None"));
        assert!(!format!("{no_key:?}").contains("[REDACTED]"));
    }

    #[test]
    fn api_auth_source_roundtrip_and_non_echo_error() {
        for src in [
            ApiAuthSource::StoredKey,
            ApiAuthSource::EnvVar,
            ApiAuthSource::Local,
        ] {
            assert_eq!(ApiAuthSource::from_str(src.as_str()).unwrap(), src);
            let ser = serde_json::to_string(&src).unwrap();
            let back: ApiAuthSource = serde_json::from_str(&ser).unwrap();
            assert_eq!(back, src);
        }
        let err = ApiAuthSource::from_str("sk-secret-value-12345").unwrap_err();
        assert!(!err.contains("sk-secret"));
    }

    #[test]
    fn llama_cpp_and_vllm_metadata_and_helpers() {
        assert_eq!(API_PROVIDER_NAMES.len(), 7);
        assert!(API_PROVIDER_NAMES.contains(&"llama-cpp"));
        assert!(API_PROVIDER_NAMES.contains(&"vllm"));

        assert!(is_local_api_provider("ollama"));
        assert!(is_local_api_provider("llama-cpp"));
        assert!(is_local_api_provider("vllm"));
        assert!(!is_local_api_provider("openai"));

        assert!(!provider_supports_api_key("ollama"));
        assert!(provider_supports_api_key("llama-cpp"));
        assert!(provider_supports_api_key("vllm"));
        assert!(provider_supports_api_key("openai"));

        assert!(provider_supports_keyless_local("ollama"));
        assert!(provider_supports_keyless_local("llama-cpp"));
        assert!(provider_supports_keyless_local("vllm"));
        assert!(!provider_supports_keyless_local("anthropic"));

        assert_eq!(api_provider_display_name("llama-cpp"), "llama.cpp Server");
        assert_eq!(api_provider_display_name("vllm"), "vLLM Server");
        assert_eq!(
            api_provider_default_base_url("llama-cpp"),
            "http://127.0.0.1:8080/v1"
        );
        assert_eq!(
            api_provider_default_base_url("vllm"),
            "http://127.0.0.1:8000/v1"
        );
        assert_eq!(api_provider_default_model("llama-cpp"), "local-model");
        assert_eq!(api_provider_default_model("vllm"), "default");
        assert!(curated_models_for_api_provider("llama-cpp").contains(&"qwen2.5-coder"));
        assert!(
            curated_models_for_api_provider("vllm").contains(&"Qwen/Qwen2.5-Coder-32B-Instruct")
        );
    }
}
