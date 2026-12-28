//! The question asked on the first start.

use crate::config::Provider;
use std::io::{BufRead, Write};

#[derive(Debug, PartialEq)]
pub enum Choice {
    Provider(Provider),
    /// Needs an address and a model, which are easier to write in the file.
    EditFile,
}

/// `installed` says which command line tools are on this machine.
pub fn ask(
    input: &mut impl BufRead,
    output: &mut impl Write,
    installed: impl Fn(&str) -> bool,
) -> std::io::Result<Choice> {
    let mut options = vec![("No AI, only the names this machine already has", Choice::Provider(Provider::Off))];
    if installed("claude") {
        options.push(("Claude Code, with the account you are signed in to", Choice::Provider(Provider::ClaudeCli)));
    }
    if installed("codex") {
        options.push(("Codex CLI, with the account you are signed in to", Choice::Provider(Provider::CodexCli)));
    }
    options.push(("Claude API, with ANTHROPIC_API_KEY", Choice::Provider(Provider::Anthropic)));
    options.push(("Another API: OpenRouter, OpenAI, Ollama…", Choice::EditFile));

    writeln!(output, "telltop can ask an AI to explain your programs in plain language.")?;
    writeln!(output, "It sends program names and how much they use, never arguments, documents or your user name.")?;
    writeln!(output, "To see exactly what would be sent: telltop --show-prompt\n")?;
    for (i, (text, _)) in options.iter().enumerate() {
        writeln!(output, "  {}  {text}", i + 1)?;
    }
    writeln!(output)?;
    loop {
        write!(output, "Your choice [1]: ")?;
        output.flush()?;
        let mut line = String::new();
        // End of input counts as Enter, or this would ask forever.
        input.read_line(&mut line)?;
        let picked = if line.trim().is_empty() { Some(1) } else { line.trim().parse::<usize>().ok() };
        if let Some(at) = picked.and_then(|n| n.checked_sub(1)).filter(|at| *at < options.len()) {
            return Ok(options.swap_remove(at).1);
        }
    }
}

/// People often run their system in English and still prefer to read in their own language.
pub fn ask_language(input: &mut impl BufRead, output: &mut impl Write, default: &str) -> std::io::Result<String> {
    write!(output, "Language of the explanations [{default}]: ")?;
    output.flush()?;
    let mut line = String::new();
    input.read_line(&mut line)?;
    Ok(if line.trim().is_empty() { default } else { line.trim() }.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn answer(typed: &str, installed: &[&str]) -> (Choice, String) {
        let mut output = Vec::new();
        let choice = ask(&mut typed.as_bytes(), &mut output, |tool| installed.contains(&tool)).unwrap();
        (choice, String::from_utf8(output).unwrap())
    }

    #[test]
    fn enter_and_end_of_input_leave_ai_off() {
        assert_eq!(answer("\n", &["claude"]).0, Choice::Provider(Provider::Off));
        assert_eq!(answer("", &["claude"]).0, Choice::Provider(Provider::Off));
    }

    #[test]
    fn only_tools_that_exist_are_offered() {
        let (choice, text) = answer("2\n", &["codex"]);
        assert_eq!(choice, Choice::Provider(Provider::CodexCli));
        assert!(text.contains("Codex CLI") && !text.contains("Claude Code"), "{text}");
        assert!(text.contains("--show-prompt"), "says how to see what is sent");
        assert_eq!(answer("2\n", &[]).0, Choice::Provider(Provider::Anthropic));
        assert_eq!(answer("3\n", &[]).0, Choice::EditFile);
    }

    #[test]
    fn a_wrong_answer_is_asked_again() {
        let (choice, text) = answer("9\nabc\n2\n", &["claude"]);
        assert_eq!(choice, Choice::Provider(Provider::ClaudeCli));
        assert_eq!(text.matches("Your choice").count(), 3);
    }

    #[test]
    fn the_system_language_is_only_a_suggestion() {
        let typed = |text: &str| ask_language(&mut text.as_bytes(), &mut Vec::new(), "en-US").unwrap();
        assert_eq!((typed("\n"), typed("")), ("en-US".into(), "en-US".into()));
        assert_eq!(typed(" pt-BR \n"), "pt-BR");
    }
}
