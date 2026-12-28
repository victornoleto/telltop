//! `~/.config/telltop/config.toml`.

use serde::Deserialize;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Language of the explanations, such as `pt-BR`. The system's when empty.
    pub language: String,
    pub refresh_ms: u64,
    pub ai: Ai,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ai {
    pub provider: Provider,
    pub model: Option<String>,
    pub base_url: Option<String>,
    /// Name of the environment variable that holds the key.
    pub api_key_env: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    #[default]
    Off,
    ClaudeCli,
    CodexCli,
    Anthropic,
    OpenaiCompatible,
}

impl Default for Config {
    fn default() -> Self {
        Self { language: String::new(), refresh_ms: 2000, ai: Ai::default() }
    }
}

impl Config {
    pub fn refresh(&self) -> Duration {
        Duration::from_millis(self.refresh_ms)
    }
}

/// `None` when there is no file yet.
pub fn load(file: &Path) -> Result<Option<Config>, String> {
    let text = match fs::read_to_string(file) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("{}: {e}", file.display())),
    };
    let config: Config = toml::from_str(&text).map_err(|e| format!("{}: {e}", file.display()))?;
    config.check().map_err(|e| format!("{}: {e}", file.display()))?;
    Ok(Some(config))
}

impl Config {
    fn check(&self) -> Result<(), &'static str> {
        if self.refresh_ms < 500 {
            return Err("refresh_ms has to be 500 or more");
        }
        if self.ai.provider == Provider::OpenaiCompatible && (self.ai.base_url.is_none() || self.ai.model.is_none()) {
            return Err("the openai-compatible provider needs base_url and model");
        }
        let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"];
        if let (Some(url), Some(_)) = (&self.ai.base_url, &self.ai.api_key_env)
            && !url.starts_with("https://")
            && !local.iter().any(|host| url.strip_prefix(host).is_some_and(|rest| rest.starts_with([':', '/'])))
        {
            return Err("base_url has to start with https, or the key would travel in the open");
        }
        let is_name = |name: &String| name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
        if !self.ai.api_key_env.as_ref().is_none_or(is_name) {
            // Does not repeat the value: it may be a real key.
            return Err(
                "api_key_env is the name of an environment variable, such as OPENROUTER_API_KEY, not the key itself",
            );
        }
        Ok(())
    }
}

/// Writes a commented file for the chosen provider. Never touches an existing one.
pub fn create(file: &Path, provider: Provider, language: &str) -> Result<(), String> {
    let (name, model) = match provider {
        Provider::Off | Provider::OpenaiCompatible => ("off", "# model = \"\""),
        Provider::ClaudeCli => ("claude-cli", "model = \"claude-haiku-5-5\""),
        Provider::CodexCli => ("codex-cli", "# model = \"\"   # the default of the Codex CLI when absent"),
        Provider::Anthropic => ("anthropic", "model = \"claude-haiku-5-5\""),
    };
    // Quoted by the library, because the language is typed by hand.
    let language = toml::Value::from(language);
    let text = format!(
        r#"# telltop configuration

language = {language}   # language of the explanations
refresh_ms = 2000

[ai]
# off                local names only
# claude-cli         the Claude Code you are signed in to
# codex-cli          the Codex CLI you are signed in to
# anthropic          Claude API, with ANTHROPIC_API_KEY or `ant auth login`
# openai-compatible  OpenRouter, OpenAI, Ollama: needs base_url and model
provider = "{name}"
{model}
# base_url = "https://openrouter.ai/api/v1"
# api_key_env = "OPENROUTER_API_KEY"   # the name of the variable, never the key
"#
    );
    let write = || {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        fs::OpenOptions::new().write(true).create_new(true).open(file)?.write_all(text.as_bytes())
    };
    write().map_err(|e: std::io::Error| format!("{}: {e}", file.display()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telltop-config-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        dir.join("telltop/config.toml")
    }
    fn read(test: &str, text: &str) -> Result<Option<Config>, String> {
        let file = file(test);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, text).unwrap();
        load(&file)
    }

    #[test]
    fn a_missing_file_is_not_an_error_and_an_empty_one_is_all_defaults() {
        assert_eq!(load(&file("missing")), Ok(None));
        let config = read("empty", "").unwrap().unwrap();
        assert_eq!((config.ai.provider, config.refresh_ms), (Provider::Off, 2000), "AI is off unless chosen");
    }

    #[test]
    fn mistakes_are_reported_with_file_and_line() {
        for (text, wanted) in [
            ("[ai]\nprovider = \"chatgpt\"", "chatgpt"),
            ("[ai]\nprovder = \"off\"", "provder"),
            ("refresh_ms = 10", "refresh_ms"),
            ("[ai]\nprovider = \"openai-compatible\"", "model"),
            ("[ai]\nbase_url = \"http://ai.example.org/v1\"\napi_key_env = \"KEY\"", "https"),
            ("[ai]\napi_key_env = \"sk-ant-api03-abc\"", "api_key_env"),
        ] {
            let error = read("mistake", text).unwrap_err();
            assert!(error.contains("config.toml") && error.contains(wanted), "{text:?} gave {error}");
        }
    }

    #[test]
    fn a_server_on_this_machine_needs_no_encryption() {
        let text = "[ai]\nbase_url = \"http://localhost:11434/v1\"\napi_key_env = \"KEY\"";
        assert!(read("local", text).is_ok());
    }

    #[test]
    fn the_file_written_for_each_choice_can_be_read_back() {
        for provider in [Provider::Off, Provider::ClaudeCli, Provider::CodexCli, Provider::Anthropic] {
            let file = file(&format!("create-{provider:?}"));
            create(&file, provider, "pt-BR").unwrap();
            let config = load(&file).unwrap().unwrap();
            assert_eq!((config.ai.provider, config.language.as_str()), (provider, "pt-BR"));
        }
        let file = file("odd-language");
        create(&file, Provider::Off, "a\"\nb").unwrap();
        assert_eq!(load(&file).unwrap().unwrap().language, "a\"\nb", "typed text cannot break the file");
    }

    #[test]
    fn an_existing_file_is_never_overwritten() {
        let file = file("keep");
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(&file, "refresh_ms = 3000\n").unwrap();
        assert!(create(&file, Provider::Off, "en").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "refresh_ms = 3000\n");
    }
}
