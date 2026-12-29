use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::str::FromStr;

pub const API_PROVIDER_NAMES: [&str; 10] = [
    "openai",
    "anthropic",
    "gemini",
    "openrouter",
    "deepseek",
    "ollama",
    "lmstudio",
    "llama-cpp",
    "vllm",
    "openai-compat",
];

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
    pub allow_local: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub key_origin: Option<String>,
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
            .field("allow_local", &self.allow_local)
            .field("key_origin", &self.key_origin)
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub availability_reason: Option<String>,
    #[serde(default)]
    pub models: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated_at: Option<String>,
    #[serde(default)]
    pub allow_local: bool,
    #[serde(default)]
    pub key_origin_bound: bool,
}

/// Declarative single source of truth for all supported API and local providers (STD-L2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ApiProviderSpec {
    pub name: &'static str,
    pub display_name: &'static str,
    pub default_base_url: &'static str,
    pub default_model: &'static str,
    pub default_api_key_env: Option<&'static str>,
    pub base_url_env: Option<&'static str>,
    pub supports_local: bool,
    pub keyless_local_default: bool,
    pub strict_pinned_origin: bool,
    pub supports_tools_and_images: bool,
    pub curated_models: &'static [&'static str],
}

pub const API_PROVIDER_CATALOG: &[ApiProviderSpec] = &[
    ApiProviderSpec {
        name: "openai",
        display_name: "OpenAI API",
        default_base_url: "https://api.openai.com/v1",
        default_model: "gpt-4o-mini",
        default_api_key_env: Some("OPENAI_API_KEY"),
        base_url_env: Some("OPENAI_BASE_URL"),
        supports_local: false,
        keyless_local_default: false,
        strict_pinned_origin: true,
        supports_tools_and_images: true,
        curated_models: &["gpt-4o-mini", "gpt-4.1", "gpt-5", "o3-mini", "gpt-4o"],
    },
    ApiProviderSpec {
        name: "anthropic",
        display_name: "Anthropic API",
        default_base_url: "https://api.anthropic.com",
        default_model: "claude-sonnet-4-6",
        default_api_key_env: Some("ANTHROPIC_API_KEY"),
        base_url_env: Some("ANTHROPIC_BASE_URL"),
        supports_local: false,
        keyless_local_default: false,
        strict_pinned_origin: true,
        supports_tools_and_images: true,
        curated_models: &[
            "claude-sonnet-4-6",
            "claude-opus-4-6",
            "claude-sonnet-4-5",
            "claude-haiku-4-5",
        ],
    },
    ApiProviderSpec {
        name: "gemini",
        display_name: "Google Gemini API",
        default_base_url: "https://generativelanguage.googleapis.com",
        default_model: "gemini-2.5-flash",
        default_api_key_env: Some("GEMINI_API_KEY"),
        base_url_env: None,
        supports_local: false,
        keyless_local_default: false,
        strict_pinned_origin: true,
        supports_tools_and_images: false,
        curated_models: &["gemini-2.5-flash", "gemini-2.5-pro", "gemini-2.0-flash"],
    },
    ApiProviderSpec {
        name: "openrouter",
        display_name: "OpenRouter API",
        default_base_url: "https://openrouter.ai/api/v1",
        default_model: "anthropic/claude-3.5-sonnet",
        default_api_key_env: Some("OPENROUTER_API_KEY"),
        base_url_env: None,
        supports_local: false,
        keyless_local_default: false,
        strict_pinned_origin: true,
        supports_tools_and_images: true,
        curated_models: &[
            "anthropic/claude-3.5-sonnet",
            "openai/gpt-4o-mini",
            "google/gemini-2.5-flash",
            "deepseek/deepseek-chat",
        ],
    },
    ApiProviderSpec {
        name: "deepseek",
        display_name: "DeepSeek API",
        default_base_url: "https://api.deepseek.com",
        default_model: "deepseek-chat",
        default_api_key_env: Some("DEEPSEEK_API_KEY"),
        base_url_env: Some("DEEPSEEK_BASE_URL"),
        supports_local: false,
        keyless_local_default: false,
        strict_pinned_origin: true,
        supports_tools_and_images: true,
        curated_models: &["deepseek-chat", "deepseek-reasoner"],
    },
    ApiProviderSpec {
        name: "ollama",
        display_name: "Ollama (Local)",
        default_base_url: "http://127.0.0.1:11434",
        default_model: "llama3.2",
        default_api_key_env: None,
        base_url_env: Some("OLLAMA_HOST"),
        supports_local: true,
        keyless_local_default: true,
        strict_pinned_origin: false,
        supports_tools_and_images: false,
        curated_models: &["llama3.2", "llama3.3", "qwen2.5-coder", "mistral"],
    },
    ApiProviderSpec {
        name: "lmstudio",
        display_name: "LM Studio (Local)",
        default_base_url: "http://127.0.0.1:1234/v1",
        default_model: "local-model",
        default_api_key_env: Some("LM_STUDIO_API_KEY"),
        base_url_env: Some("LM_STUDIO_BASE_URL"),
        supports_local: true,
        keyless_local_default: true,
        strict_pinned_origin: false,
        supports_tools_and_images: true,
        curated_models: &["local-model"],
    },
    ApiProviderSpec {
        name: "llama-cpp",
        display_name: "llama.cpp Server",
        default_base_url: "http://127.0.0.1:8080/v1",
        default_model: "default",
        default_api_key_env: Some("LLAMA_CPP_API_KEY"),
        base_url_env: Some("LLAMA_CPP_BASE_URL"),
        supports_local: true,
        keyless_local_default: false,
        strict_pinned_origin: false,
        supports_tools_and_images: true,
        curated_models: &["default"],
    },
    ApiProviderSpec {
        name: "vllm",
        display_name: "vLLM Server",
        default_base_url: "http://127.0.0.1:8000/v1",
        default_model: "default",
        default_api_key_env: Some("VLLM_API_KEY"),
        base_url_env: Some("VLLM_BASE_URL"),
        supports_local: true,
        keyless_local_default: false,
        strict_pinned_origin: false,
        supports_tools_and_images: true,
        curated_models: &["default"],
    },
    ApiProviderSpec {
        name: "openai-compat",
        display_name: "OpenAI-Compatible",
        default_base_url: "",
        default_model: "default",
        default_api_key_env: Some("OPENAI_COMPAT_API_KEY"),
        base_url_env: Some("OPENAI_COMPAT_BASE_URL"),
        supports_local: true,
        keyless_local_default: false,
        strict_pinned_origin: false,
        supports_tools_and_images: true,
        curated_models: &["default"],
    },
];

pub fn api_provider_spec(provider: &str) -> Option<&'static ApiProviderSpec> {
    let norm = match provider.trim().to_ascii_lowercase().as_str() {
        "llama-server" | "llamacpp" => "llama-cpp".to_string(),
        "lm-studio" | "lm_studio" => "lmstudio".to_string(),
        other => other.to_string(),
    };
    API_PROVIDER_CATALOG.iter().find(|s| s.name == norm)
}

pub fn api_provider_display_name(provider: &str) -> &'static str {
    api_provider_spec(provider)
        .map(|s| s.display_name)
        .unwrap_or("API Provider")
}

pub fn api_provider_default_base_url(provider: &str) -> &'static str {
    api_provider_spec(provider)
        .map(|s| s.default_base_url)
        .unwrap_or("")
}

pub fn api_provider_default_model(provider: &str) -> &'static str {
    api_provider_spec(provider)
        .map(|s| s.default_model)
        .unwrap_or("default")
}

pub fn curated_models_for_api_provider(provider: &str) -> &'static [&'static str] {
    api_provider_spec(provider)
        .map(|s| s.curated_models)
        .unwrap_or(&[])
}

pub fn api_provider_supports_local(provider: &str) -> bool {
    api_provider_spec(provider).is_some_and(|s| s.supports_local)
}

pub fn api_provider_is_keyless_local(provider: &str) -> bool {
    api_provider_spec(provider).is_some_and(|s| s.keyless_local_default)
}

pub fn api_provider_is_strict_pinned(provider: &str) -> bool {
    api_provider_spec(provider).is_some_and(|s| s.strict_pinned_origin)
}

pub fn api_provider_supports_tools_and_images(provider: &str) -> bool {
    api_provider_spec(provider).is_some_and(|s| s.supports_tools_and_images)
}

pub fn api_provider_default_key_env(provider: &str) -> Option<&'static str> {
    api_provider_spec(provider).and_then(|s| s.default_api_key_env)
}

pub fn api_provider_base_url_env(provider: &str) -> Option<&'static str> {
    api_provider_spec(provider).and_then(|s| s.base_url_env)
}

pub fn api_provider_is_openai_compat_wire(provider: &str) -> bool {
    matches!(
        api_provider_spec(provider).map(|s| s.name),
        Some(
            "openai"
                | "openrouter"
                | "deepseek"
                | "lmstudio"
                | "llama-cpp"
                | "vllm"
                | "openai-compat"
        )
    )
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
            allow_local: false,
            key_origin: Some("https://api.openai.com".to_string()),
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
}
