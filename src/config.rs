//! `~/.config/telltop/config.toml`.

use crate::text::system_language;
use crate::ui::Theme;
use serde::Deserialize;
use std::collections::HashMap;
use std::fs;
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::time::Duration;
use toml_edit::{DocumentMut, Value};

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Language tag, such as `pt-BR`. The system's when empty.
    pub language: String,
    pub theme: String,
    pub refresh_ms: u64,
    pub update: Update,
    pub ai: Ai,
    /// What the user changed about each provider.
    pub providers: HashMap<Provider, Source>,
}

/// What to do about a new version.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Update {
    #[default]
    Tell,
    Install,
    /// Do not even look.
    Off,
}

impl Update {
    pub const ALL: [Self; 3] = [Self::Tell, Self::Install, Self::Off];

    /// As written in the file.
    fn id(self) -> &'static str {
        match self {
            Self::Tell => "tell",
            Self::Install => "install",
            Self::Off => "off",
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Ai {
    pub provider: Provider,
    pub model: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Source {
    /// Offered in the options, instead of the built-in list.
    pub models: Vec<String>,
    pub base_url: Option<String>,
    /// Name of the environment variable that holds the key.
    pub api_key_env: Option<String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Provider {
    #[default]
    Off,
    ClaudeCli,
    CodexCli,
    Anthropic,
    Openrouter,
    Openai,
    Ollama,
    /// Any other server with the chat completions format.
    Custom,
}

const CLAUDE: [&str; 4] = ["claude-haiku-5-5", "claude-sonnet-5-6", "claude-opus-5-6", "claude-fable-5-2"];
const OPENAI: [&str; 4] = ["gpt-6-luna", "gpt-6.1-terra", "gpt-6.2-sol", "gpt-6.3-astra"];

impl Provider {
    pub const ALL: [Self; 8] = [
        Self::Off,
        Self::ClaudeCli,
        Self::CodexCli,
        Self::Anthropic,
        Self::Openrouter,
        Self::Openai,
        Self::Ollama,
        Self::Custom,
    ];

    /// As written in the file.
    pub fn id(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::ClaudeCli => "claude-cli",
            Self::CodexCli => "codex-cli",
            Self::Anthropic => "anthropic",
            Self::Openrouter => "openrouter",
            Self::Openai => "openai",
            Self::Ollama => "ollama",
            Self::Custom => "custom",
        }
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::ClaudeCli => "Claude Code",
            Self::CodexCli => "Codex CLI",
            Self::Anthropic => "Claude API",
            Self::Openrouter => "OpenRouter",
            Self::Openai => "OpenAI API",
            Self::Ollama => "Ollama",
            Self::Custom => "Custom server",
        }
    }
    /// The command it runs, for providers that are a tool on this machine.
    pub fn command(self) -> Option<&'static str> {
        match self {
            Self::ClaudeCli => Some("claude"),
            Self::CodexCli => Some("codex"),
            _ => None,
        }
    }
    /// The small model comes first: naming programs is an easy task that many people run often.
    fn models(self) -> &'static [&'static str] {
        match self {
            Self::Off | Self::Custom => &[],
            Self::ClaudeCli | Self::Anthropic => &CLAUDE,
            Self::CodexCli | Self::Openai => &OPENAI,
            Self::Openrouter => &[
                "anthropic/claude-haiku-5.5",
                "openai/gpt-6-luna",
                "google/gemini-3.5-flash-lite",
                "qwen/qwen4-35b-a3b",
                "anthropic/claude-sonnet-5.6",
                "anthropic/claude-opus-5.6",
            ],
            Self::Ollama => &["qwen3.5:4b", "gemma4:e4b", "qwen3.5:9b"],
        }
    }
    fn base_url(self) -> Option<&'static str> {
        match self {
            Self::Openrouter => Some("https://openrouter.ai/api/v1"),
            Self::Openai => Some("https://api.openai.com/v1"),
            Self::Ollama => Some("http://localhost:11434/v1"),
            _ => None,
        }
    }
    pub fn api_key_env(self) -> Option<&'static str> {
        match self {
            Self::Openrouter => Some("OPENROUTER_API_KEY"),
            Self::Openai => Some("OPENAI_API_KEY"),
            _ => None,
        }
    }
}

/// Whether a command line tool is on this machine.
pub fn installed(tool: &str) -> bool {
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).any(|dir| dir.join(tool).is_file())
}

/// Everything needed to reach the chosen model.
#[derive(Debug, Clone, PartialEq)]
pub struct Connection {
    pub provider: Provider,
    pub model: String,
    pub base_url: Option<String>,
    pub api_key_env: Option<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: String::new(),
            theme: Theme::NAMES[0].into(),
            refresh_ms: 2000,
            update: Update::default(),
            ai: Ai::default(),
            providers: HashMap::new(),
        }
    }
}

impl Config {
    pub fn refresh(&self) -> Duration {
        Duration::from_millis(self.refresh_ms)
    }

    /// The one to use: the system's when the file names none.
    pub fn language(&self) -> String {
        if self.language.is_empty() { system_language() } else { self.language.clone() }
    }

    /// False when nobody explains the programs.
    pub fn ai(&self) -> bool {
        self.ai.provider != Provider::Off
    }

    /// The options leave out a server that has no address yet.
    pub fn offers(&self, provider: Provider) -> bool {
        provider != Provider::Custom
            || (!self.models(provider).is_empty()
                && self.providers.get(&provider).is_some_and(|source| source.base_url.is_some()))
    }

    /// The models to choose from. The first one is used when the file names none.
    pub fn models(&self, provider: Provider) -> Vec<String> {
        match self.providers.get(&provider) {
            Some(source) if !source.models.is_empty() => source.models.clone(),
            _ => provider.models().iter().map(|m| m.to_string()).collect(),
        }
    }

    pub fn connection(&self) -> Connection {
        let provider = self.ai.provider;
        let source = self.providers.get(&provider).cloned().unwrap_or_default();
        let model = self.ai.model.clone().or_else(|| self.models(provider).into_iter().next());
        Connection {
            provider,
            model: model.unwrap_or_default(),
            base_url: source.base_url.or_else(|| provider.base_url().map(String::from)),
            api_key_env: source.api_key_env.or_else(|| provider.api_key_env().map(String::from)),
        }
    }

    fn check(&self) -> Result<(), String> {
        if self.refresh_ms < 500 {
            return Err("refresh_ms has to be 500 or more".into());
        }
        if !Theme::NAMES.contains(&self.theme.as_str()) {
            return Err(format!("there is no theme {:?}. Use one of: {}", self.theme, Theme::NAMES.join(", ")));
        }
        for (provider, source) in &self.providers {
            let name = provider.id();
            let is_name =
                |name: &String| name.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_');
            if !source.api_key_env.as_ref().is_none_or(is_name) {
                // Does not repeat the value: it may be a real key.
                return Err(format!(
                    "api_key_env of {name} is the name of an environment variable, such as OPENROUTER_API_KEY, not the key itself"
                ));
            }
            let has_key =
                source.api_key_env.is_some() || provider.api_key_env().is_some() || *provider == Provider::Anthropic;
            let local = ["http://localhost", "http://127.0.0.1", "http://[::1]"];
            if let Some(url) = source.base_url.as_ref().filter(|_| has_key)
                && !url.starts_with("https://")
                && !local.iter().any(|host| url.strip_prefix(host).is_some_and(|rest| rest.starts_with([':', '/'])))
            {
                return Err(format!("base_url of {name} has to start with https, or the key would travel in the open"));
            }
        }
        let connection = self.connection();
        if connection.provider == Provider::Custom && (connection.base_url.is_none() || connection.model.is_empty()) {
            return Err("the custom provider needs base_url and models in [providers.custom]".into());
        }
        Ok(())
    }
}

fn parse(text: &str) -> Result<Config, String> {
    let config: Config = toml_edit::de::from_str(text).map_err(|e| e.to_string())?;
    config.check()?;
    Ok(config)
}

/// `None` when there is no file yet.
pub fn load(file: &Path) -> Result<Option<Config>, String> {
    match fs::read_to_string(file) {
        Ok(text) => parse(&text).map(Some).map_err(|e| format!("{}: {e}", file.display())),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("{}: {e}", file.display())),
    }
}

/// What a new file starts from. The commented lists are the built-in ones.
fn template() -> String {
    let list = |provider: Provider| provider.models().iter().map(|m| format!("{m:?}")).collect::<Vec<_>>().join(", ");
    format!(
        r#"# telltop configuration. The options in the menu (Esc) change this file and keep your comments.

language = "en"   # en, pt-BR or es. With any other, only the explanations are in that language
theme = "{theme}"   # {themes}
refresh_ms = 2000
update = "tell"   # tell, install or off. Once a day, telltop asks GitHub which version is the newest

[ai]
# off         only the programs that telltop already knows
# claude-cli  the Claude Code you are signed in to
# codex-cli   the Codex CLI you are signed in to
# anthropic   Claude API, with ANTHROPIC_API_KEY or `ant auth login`
# openrouter  OpenRouter, with OPENROUTER_API_KEY
# openai      OpenAI API, with OPENAI_API_KEY
# ollama      models on this machine
# custom      any other server with the chat completions format
provider = "off"
# model = "claude-haiku-5-5"   # the first of the list when absent

# The models that the options offer. Uncomment and edit to have your own list.
# [providers.claude-cli]
# models = [{claude}]
# [providers.codex-cli]
# models = [{codex}]
# [providers.anthropic]
# models = [{anthropic}]
# [providers.openrouter]
# models = [{openrouter}]
# api_key_env = "OPENROUTER_API_KEY"   # the name of the variable, never the key
# [providers.openai]
# models = [{openai}]
# [providers.ollama]
# models = [{ollama}]
# base_url = "http://localhost:11434/v1"
# [providers.custom]
# models = ["some-model"]
# base_url = "https://ai.example.org/v1"
# api_key_env = "EXAMPLE_API_KEY"
"#,
        theme = Theme::NAMES[0],
        themes = Theme::NAMES.join(", "),
        claude = list(Provider::ClaudeCli),
        codex = list(Provider::CodexCli),
        anthropic = list(Provider::Anthropic),
        openrouter = list(Provider::Openrouter),
        openai = list(Provider::Openai),
        ollama = list(Provider::Ollama),
    )
}

/// Writes what changed since `before` and leaves the rest of the file as it is: comments, and what the user edited in
/// the meantime.
pub fn save(file: &Path, before: &Config, config: &Config) -> Result<(), String> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", file.display());
    let (text, before) = match fs::read_to_string(file) {
        Ok(text) => (text, before.clone()),
        Err(e) if e.kind() == ErrorKind::NotFound => {
            let text = template();
            let before = parse(&text).map_err(|e| error(&e))?;
            (text, before)
        }
        Err(e) => return Err(error(&e)),
    };
    let mut document: DocumentMut = text.parse().map_err(|e| error(&e))?;
    if before.language != config.language {
        set(document.as_table_mut(), "language", config.language.as_str().into());
    }
    if before.theme != config.theme {
        set(document.as_table_mut(), "theme", config.theme.as_str().into());
    }
    if before.refresh_ms != config.refresh_ms {
        set(document.as_table_mut(), "refresh_ms", (config.refresh_ms as i64).into());
    }
    if before.update != config.update {
        set(document.as_table_mut(), "update", config.update.id().into());
    }
    if before.ai != config.ai {
        let ai = document.entry("ai").or_insert(toml_edit::table());
        let ai = ai.as_table_like_mut().ok_or_else(|| error(&"[ai] is not a table"))?;
        set(ai, "provider", config.ai.provider.id().into());
        match &config.ai.model {
            Some(model) => set(ai, "model", model.as_str().into()),
            None => _ = ai.remove("model"),
        }
    }
    let text = document.to_string();
    // Never leave behind a file that telltop itself would refuse.
    parse(&text).map_err(|e| error(&e))?;
    write(file, &text).map_err(|e| error(&e))
}

/// Keeps the comment beside the old value.
fn set(table: &mut dyn toml_edit::TableLike, key: &str, mut value: Value) {
    match table.get_mut(key).and_then(|item| item.as_value_mut()) {
        Some(old) => {
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        None => _ = table.insert(key, toml_edit::value(value)),
    }
}

/// Written aside and renamed, so that a crash never leaves half a file.
fn write(file: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    // Many people keep their configuration in a repository and link to it.
    let file = fs::canonicalize(file).unwrap_or_else(|_| file.to_path_buf());
    let aside = file.with_extension(format!("{}.tmp", std::process::id()));
    let mut out = fs::File::create(&aside)?;
    if let Ok(now) = fs::metadata(&file) {
        out.set_permissions(now.permissions())?;
    }
    let done = out.write_all(text.as_bytes()).and_then(|()| out.sync_all()).and_then(|()| fs::rename(&aside, &file));
    if done.is_err() {
        _ = fs::remove_file(&aside);
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn file(test: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telltop-config-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join("telltop")).unwrap();
        dir.join("telltop/config.toml")
    }
    fn read(text: &str) -> Result<Config, String> {
        parse(text)
    }

    #[test]
    fn a_missing_file_is_not_an_error_and_an_empty_one_is_all_defaults() {
        assert_eq!(load(&file("missing")), Ok(None));
        let config = read("").unwrap();
        assert_eq!((config.ai.provider, config.refresh_ms), (Provider::Off, 2000), "AI is off unless chosen");
        assert_eq!((config.theme.as_str(), config.update), ("telltop", Update::Tell));
    }

    #[test]
    fn mistakes_are_reported_with_what_is_wrong() {
        for (text, wanted) in [
            ("[ai]\nprovider = \"chatgpt\"", "chatgpt"),
            ("[ai]\nprovder = \"off\"", "provder"),
            ("refresh_ms = 10", "refresh_ms"),
            ("theme = \"nrod\"", "nord"),
            ("update = \"always\"", "tell"),
            ("[ai]\nprovider = \"custom\"", "base_url"),
            ("[providers.openrouter]\nbase_url = \"http://ai.example.org/v1\"", "https"),
            ("[providers.custom]\nbase_url = \"http://localhost.example.org/v1\"\napi_key_env = \"KEY\"", "https"),
            ("[providers.openai]\napi_key_env = \"sk-abc\"", "api_key_env"),
        ] {
            let error = read(text).unwrap_err();
            assert!(error.contains(wanted) && !error.contains("sk-abc"), "{text:?} gave {error}");
        }
        let file = file("mistake");
        fs::write(&file, "refresh_ms = 10").unwrap();
        assert!(load(&file).unwrap_err().contains("config.toml"), "says which file");
    }

    #[test]
    fn a_server_on_this_machine_needs_no_encryption() {
        assert!(read("[providers.custom]\nbase_url = \"http://localhost:8080/v1\"\napi_key_env = \"KEY\"").is_ok());
        assert!(read("[providers.ollama]\nbase_url = \"http://10.0.0.5:11434/v1\"").is_ok(), "and no key, no secret");
    }

    #[test]
    fn each_provider_works_with_only_its_name() {
        for provider in Provider::ALL.into_iter().filter(|p| !matches!(p, Provider::Off | Provider::Custom)) {
            let connection = read(&format!("[ai]\nprovider = {:?}", provider.id())).unwrap().connection();
            assert_eq!((connection.provider, connection.model.as_str()), (provider, provider.models()[0]));
            assert_eq!(connection.base_url.is_some(), provider.command().is_none() && provider != Provider::Anthropic);
        }
    }

    #[test]
    fn the_file_can_replace_the_models_and_the_address_of_a_provider() {
        let config = read(
            "[ai]\nprovider = \"custom\"\n[providers.custom]\nmodels = [\"big\", \"small\"]\n\
            base_url = \"https://ai.example.org/v1\"\napi_key_env = \"EXAMPLE_KEY\"\n[providers.claude-cli]\nmodels = [\"mine\"]",
        )
        .unwrap();
        assert_eq!(config.models(Provider::ClaudeCli), ["mine"]);
        assert_eq!(config.models(Provider::Openai), OPENAI);
        assert_eq!(
            config.connection(),
            Connection {
                provider: Provider::Custom,
                model: "big".into(),
                base_url: Some("https://ai.example.org/v1".into()),
                api_key_env: Some("EXAMPLE_KEY".into()),
            }
        );
    }

    fn changed(config: &Config) -> Config {
        let ai = Ai { provider: Provider::CodexCli, model: Some("gpt-6-luna".into()) };
        let update = Update::Off;
        Config { language: "es".into(), theme: "nord".into(), refresh_ms: 5000, update, ai, ..config.clone() }
    }

    #[test]
    fn saving_keeps_comments_and_everything_it_does_not_change() {
        let file = file("save");
        let text = "# mine\nlanguage = \"en\" # spoken at home\nrefresh_ms = 3000\n\n[ai]\n# why this one\nprovider = \"claude-cli\"  # work\n\n\
            [providers.custom]\nbase_url = \"https://ai.example.org/v1\"\n";
        fs::write(&file, text).unwrap();
        let before = load(&file).unwrap().unwrap();
        let after = changed(&before);
        save(&file, &before, &after).unwrap();
        assert_eq!(load(&file).unwrap().unwrap(), after);
        let saved = fs::read_to_string(&file).unwrap();
        for kept in
            ["# mine\n", "\"es\" # spoken at home", "# why this one\n", "\"codex-cli\"  # work", "ai.example.org"]
        {
            assert!(saved.contains(kept), "{kept:?} missing in\n{saved}");
        }
        assert_eq!(fs::read_dir(file.parent().unwrap()).unwrap().count(), 1, "nothing left behind");
    }

    #[test]
    fn saving_does_not_undo_what_was_edited_by_hand_meanwhile() {
        let file = file("meanwhile");
        fs::write(&file, "refresh_ms = 3000\n[ai]\nprovider = \"off\"\n").unwrap();
        let before = load(&file).unwrap().unwrap();
        fs::write(&file, "refresh_ms = 9000\n[ai]\nprovider = \"ollama\"\n").unwrap();
        save(&file, &before, &Config { theme: "nord".into(), ..before.clone() }).unwrap();
        let now = load(&file).unwrap().unwrap();
        assert_eq!((now.theme.as_str(), now.refresh_ms, now.ai.provider), ("nord", 9000, Provider::Ollama));
    }

    #[test]
    fn saving_without_a_file_writes_a_commented_one() {
        let file = file("new");
        fs::remove_dir(file.parent().unwrap()).unwrap();
        let config = changed(&Config::default());
        save(&file, &Config::default(), &config).unwrap();
        assert_eq!(load(&file).unwrap().unwrap(), config);
        let written = fs::read_to_string(&file).unwrap();
        assert!(written.contains("# [providers.openrouter]\n# models = ["));
        assert!(written.contains("\nupdate = \"off\"   # "), "where the comment is:\n{written}");
    }

    #[test]
    fn every_line_the_new_file_suggests_is_valid() {
        let section = template().split("# The models that").nth(1).unwrap().to_string();
        let lines = section.lines().skip(1).map(|l| l.trim_start_matches("# ")).collect::<Vec<_>>();
        let config = read(&lines.join("\n")).unwrap();
        for provider in Provider::ALL.into_iter().filter(|p| !matches!(p, Provider::Off | Provider::Custom)) {
            assert_eq!(config.providers[&provider].models, provider.models(), "{provider:?}");
        }
    }

    #[test]
    fn a_link_to_the_file_stays_a_link() {
        let file = file("link");
        let real = file.with_file_name("real.toml");
        fs::write(&real, "refresh_ms = 3000\n").unwrap();
        std::os::unix::fs::symlink(&real, &file).unwrap();
        save(&file, &Config::default(), &changed(&Config::default())).unwrap();
        assert!(fs::symlink_metadata(&file).unwrap().is_symlink());
        assert!(fs::read_to_string(&real).unwrap().contains("nord"));
    }

    #[test]
    fn a_file_broken_by_hand_is_not_overwritten() {
        let file = file("broken");
        fs::write(&file, "language = \"en\nrefresh").unwrap();
        assert!(save(&file, &Config::default(), &changed(&Config::default())).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "language = \"en\nrefresh");
    }
}
