//! `[assistant]` section: optional built-in assistant (crate `termira-assistant`).
//!
//! Off by default. The API key is never part of the configuration: only the name of an
//! environment variable is.

/// Kind of server the assistant talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AssistantProvider {
    /// Ollama native API.
    #[default]
    Ollama,
    /// OpenAI-compatible API (local server or gateway).
    OpenAiCompatible,
}

termira_toml::toml_enum!(AssistantProvider { Ollama = "ollama", OpenAiCompatible = "openai-compatible" });

/// Assistant settings.
#[derive(Debug, Clone, PartialEq)]
pub struct Assistant {
    /// Master switch (false by default).
    pub enabled: bool,
    /// `ollama` or `openai-compatible`.
    pub provider: AssistantProvider,
    /// `http://` or `https://` URL of the server (https is verified against the system roots).
    pub endpoint: String,
    pub model: String,
    /// Name of the environment variable holding the key (empty: no key).
    pub api_key_env: String,
    pub max_lines: u32,
    pub timeout_secs: u32,
}

impl Default for Assistant {
    fn default() -> Self {
        Assistant {
            enabled: false,
            provider: AssistantProvider::Ollama,
            endpoint: "http://127.0.0.1:11434".into(),
            model: String::new(),
            api_key_env: String::new(),
            max_lines: 80,
            timeout_secs: 60,
        }
    }
}

impl Assistant {
    /// Check the values (the network and the environment are not touched).
    pub fn check(&self) -> Result<(), String> {
        if !(1..=2000).contains(&self.max_lines) {
            return Err("assistant.max_lines must be between 1 and 2000".into());
        }
        if !(1..=600).contains(&self.timeout_secs) {
            return Err("assistant.timeout_secs must be between 1 and 600".into());
        }
        if !self.api_key_env.is_empty() && !self.api_key_env.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return Err("assistant.api_key_env is the NAME of an environment variable, not the key itself".into());
        }
        Ok(())
    }
}

termira_toml::toml_struct_default!(Assistant {
    enabled: bool, provider: AssistantProvider, endpoint: String, model: String, api_key_env: String, max_lines: u32, timeout_secs: u32,
});

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    #[test]
    fn off_by_default() {
        assert!(!Config::default().assistant.enabled);
        assert!(Assistant::default().check().is_ok());
    }

    #[test]
    fn parses_and_validates() {
        let c = Config::parse("[assistant]\nenabled = true\nmodel = \"llama3.2\"\n").unwrap();
        assert!(c.assistant.enabled);
        assert_eq!(c.assistant.endpoint, "http://127.0.0.1:11434");
        assert!(Config::parse("[assistant]\nprovider = \"gpt\"\n").is_err());
        assert!(Config::parse("[assistant]\napi_key = \"sk-x\"\n").is_err(), "no key field exists");
        let pasted = Config::parse("[assistant]\napi_key_env = \"sk-abc123\"\n").unwrap();
        assert!(pasted.validate().is_err(), "a pasted key is refused");
        assert!(Config::parse("[assistant]\napi_key_env = \"MY_KEY\"\n").unwrap().validate().is_ok());
    }
}
