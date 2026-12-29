//! The questions of the first start.

use crate::config::{Ai, Config, Provider};
use crate::text::{Text, fill};
use std::io::{BufRead, Result, Write};

/// `system` is the language of the machine, and `installed` says which command line tools are on it.
pub fn ask(
    input: &mut impl BufRead,
    output: &mut impl Write,
    system: &str,
    installed: impl Fn(&str) -> bool,
) -> Result<Config> {
    // Each in its own language, because this question is what decides the language.
    let mut languages: Vec<(String, String)> = Text::ALL.map(|t| (t.language.into(), t.tag.into())).to_vec();
    let mut usual = Text::ALL.iter().position(|t| t.tag == Text::of(system).tag).unwrap_or(0);
    if Text::of(system).tag == "en" && !system.to_lowercase().starts_with("en") {
        languages.push((format!("English, with explanations in {system}"), system.into()));
        usual = languages.len() - 1;
    }
    let language = choose(input, output, "Language", languages, usual)?;

    let t = Text::of(&language);
    writeln!(output, "\n{}\n{}\n{}\n{}\n", t.setup_intro, t.setup_sent, t.setup_show, t.setup_update)?;
    let mut providers = vec![(t.setup_off.to_string(), Provider::Off)];
    for provider in Provider::ALL {
        let name = provider.title();
        let text = match (provider, provider.command()) {
            (_, Some(tool)) if installed(tool) => fill(t.setup_account, &[name]),
            (Provider::Anthropic, _) => fill(t.setup_key, &[name, "ANTHROPIC_API_KEY"]),
            (Provider::Openrouter | Provider::Openai, _) => {
                fill(t.setup_key, &[name, provider.api_key_env().unwrap_or_default()])
            }
            (Provider::Ollama, _) => fill(t.setup_local, &[name]),
            _ => continue,
        };
        providers.push((text, provider));
    }
    let provider = choose(input, output, t.setup_choice, providers, 0)?;
    writeln!(output, "\n{}", t.setup_later)?;

    let mut config = Config { language, ..Default::default() };
    config.ai = Ai { provider, model: config.models(provider).into_iter().next() };
    Ok(config)
}

/// Asks for a number until it gets one of the list. Enter takes the usual one.
fn choose<T>(
    input: &mut impl BufRead,
    output: &mut impl Write,
    question: &str,
    mut options: Vec<(String, T)>,
    usual: usize,
) -> Result<T> {
    for (i, (text, _)) in options.iter().enumerate() {
        writeln!(output, "  {}  {text}", i + 1)?;
    }
    writeln!(output)?;
    loop {
        write!(output, "{question} [{}]: ", usual + 1)?;
        output.flush()?;
        let mut line = String::new();
        // End of input counts as Enter, or this would ask forever.
        input.read_line(&mut line)?;
        let picked = if line.trim().is_empty() { Some(usual + 1) } else { line.trim().parse::<usize>().ok() };
        if let Some(at) = picked.and_then(|n| n.checked_sub(1)).filter(|at| *at < options.len()) {
            return Ok(options.swap_remove(at).1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(typed: &str, system: &str, installed: &[&str]) -> (Config, String) {
        let mut output = Vec::new();
        let config = ask(&mut typed.as_bytes(), &mut output, system, |tool| installed.contains(&tool)).unwrap();
        (config, String::from_utf8(output).unwrap())
    }

    #[test]
    fn enter_and_end_of_input_leave_ai_off_in_the_language_of_the_machine() {
        for typed in ["\n\n", ""] {
            let (config, text) = answer(typed, "pt-BR", &["claude"]);
            assert_eq!((config.ai.provider, config.language.as_str()), (Provider::Off, "pt-BR"));
            assert!(text.contains("Sua escolha [1]") && text.contains("--show-prompt"), "{text}");
            assert!(text.contains("GitHub"), "everything that leaves the machine:\n{text}");
        }
        assert_eq!(answer("", "es-MX", &[]).0.language, "es");
        assert_eq!(answer("", "en-US", &[]).0.language, "en");
    }

    #[test]
    fn a_language_telltop_does_not_speak_is_kept_for_the_explanations() {
        let (config, text) = answer("", "fr-CA", &[]);
        assert_eq!(config.language, "fr-CA");
        assert!(text.contains("explanations in fr-CA") && text.contains("Your choice"), "{text}");
        assert_eq!(answer("3\n", "fr-CA", &[]).0.language, "es");
    }

    #[test]
    fn only_tools_that_exist_are_offered() {
        let (config, text) = answer("1\n2\n", "en", &["codex"]);
        assert_eq!((config.ai.provider, config.ai.model.as_deref()), (Provider::CodexCli, Some("gpt-6-luna")));
        assert!(text.contains("Codex CLI") && !text.contains("Claude Code"), "{text}");
        let (config, text) = answer("1\n5\n", "en", &[]);
        assert_eq!(config.ai.provider, Provider::Ollama);
        assert!(text.contains("OPENROUTER_API_KEY") && !text.contains("Custom"), "{text}");
    }

    #[test]
    fn a_wrong_answer_is_asked_again() {
        let (config, text) = answer("1\n9\nabc\n0\n2\n", "en", &["claude"]);
        assert_eq!(config.ai.provider, Provider::ClaudeCli);
        assert_eq!(text.matches("Your choice").count(), 4);
    }
}
