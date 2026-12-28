//! Models reached through a command line tool the user already signed in to.

use super::{UNREADABLE, one_line, parse_json};
use rustix::process::{Pid, Signal, kill_process_group};
use serde_json::Value;
use std::fs;
use std::io::{ErrorKind, Read, Write};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, channel};
use std::thread;
use std::time::{Duration, Instant};

/// Runs Claude Code without tools, settings or saved session: it only turns text into text.
pub fn claude(program: &str, model: &str, system: &str, prompt: &str, schema: &Value, dir: &Path, timeout: Duration) -> Result<Value, String> {
    let mut command = Command::new(program);
    command
        .args(["-p", "--safe-mode", "--tools", "", "--no-session-persistence", "--output-format", "json"])
        .args(["--model", model, "--effort", "low", "--system-prompt", system, "--json-schema", &schema.to_string()]);
    let done = run(&mut command, prompt, dir, timeout)?;
    let Ok(answer) = serde_json::from_str::<Value>(&done.stdout) else { return Err(done.complaint()) };
    if answer["is_error"].as_bool() == Some(true) {
        return Err(one_line(answer["result"].as_str().unwrap_or("Claude Code reported an error")));
    }
    if answer["structured_output"].is_object() {
        return Ok(answer["structured_output"].clone());
    }
    parse_json(answer["result"].as_str().unwrap_or_default()).map_err(|_| "Claude Code gave no answer in the expected format".into())
}

/// Runs `codex exec` in a read-only sandbox. It takes the schema and leaves the answer in files.
pub fn codex(program: &str, model: Option<&str>, prompt: &str, schema: &Value, dir: &Path, timeout: Duration) -> Result<Value, String> {
    let file = |name: &str| dir.join(format!("codex-{}-{name}.json", std::process::id()));
    let (schema_file, answer_file) = (file("schema"), file("answer"));
    fs::create_dir_all(dir).and_then(|()| fs::write(&schema_file, schema.to_string())).map_err(|e| format!("{}: {e}", dir.display()))?;
    let mut command = Command::new(program);
    command
        .args(["exec", "--ephemeral", "--skip-git-repo-check", "--sandbox", "read-only", "--color", "never"])
        .args(model.map(|m| ["--model", m]).into_iter().flatten())
        .arg("--output-schema")
        .arg(&schema_file)
        .arg("-o")
        .arg(&answer_file)
        .arg("-");
    let done = run(&mut command, prompt, dir, timeout);
    let answer = fs::read_to_string(&answer_file).unwrap_or_default();
    _ = fs::remove_file(&schema_file);
    _ = fs::remove_file(&answer_file);
    let done = done?;
    if !done.ok || answer.trim().is_empty() {
        return Err(done.complaint());
    }
    parse_json(&answer)
}

struct Done {
    ok: bool,
    stdout: String,
    stderr: String,
}

impl Done {
    /// The last thing a failing tool said is usually the reason.
    fn complaint(&self) -> String {
        let last = |text: &str| text.lines().rev().find(|l| !l.trim().is_empty()).map(one_line);
        last(&self.stderr).or_else(|| last(&self.stdout)).unwrap_or_else(|| UNREADABLE.into())
    }
}

fn run(command: &mut Command, input: &str, dir: &Path, timeout: Duration) -> Result<Done, String> {
    let program = command.get_program().to_string_lossy().into_owned();
    fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    // Its own folder, so that no project instructions are picked up, and its own group, so that children end with it.
    let child = command.current_dir(dir).process_group(0).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn();
    let mut child = child.map_err(|e| match e.kind() {
        ErrorKind::NotFound => format!("{program} was not found"),
        _ => format!("{program}: {e}"),
    })?;
    let (mut stdin, input) = (child.stdin.take().expect("piped"), input.to_string());
    // On its own thread: a tool that never reads would block the write forever.
    thread::spawn(move || stdin.write_all(input.as_bytes()));
    let stdout = collect(child.stdout.take().expect("piped"));
    let stderr = collect(child.stderr.take().expect("piped"));

    let end = Instant::now() + timeout;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break Some(status),
            Ok(None) if Instant::now() < end => thread::sleep(Duration::from_millis(30)),
            _ => break None,
        }
    };
    let Some(status) = status else {
        if let Some(group) = Pid::from_raw(child.id() as i32) {
            _ = kill_process_group(group, Signal::KILL);
        }
        _ = child.wait();
        return Err(format!("{program} took too long to answer"));
    };
    // A child left behind may hold the pipe open, so do not wait for its end forever.
    let text = |rx: Receiver<String>| rx.recv_timeout(Duration::from_secs(1)).unwrap_or_default();
    Ok(Done { ok: status.success(), stdout: text(stdout), stderr: text(stderr) })
}

fn collect(mut pipe: impl Read + Send + 'static) -> Receiver<String> {
    let (tx, rx) = channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        _ = pipe.read_to_end(&mut bytes);
        tx.send(String::from_utf8_lossy(&bytes).into_owned())
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::os::unix::fs::PermissionsExt;
    use std::path::PathBuf;
    use std::time::Instant;

    /// A stand-in for the real tool: a script that sees the same arguments and stdin.
    fn tool(name: &str, script: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("telltop-cli-{}-{name}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tool");
        fs::write(&path, format!("#!/bin/bash\n{script}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }
    fn ask(name: &str, script: &str) -> Result<Value, String> {
        let tool = tool(name, script);
        claude(tool.to_str().unwrap(), "some-model", "SYS", "the prompt", &json!({"type": "object"}), &work(), Duration::from_secs(5))
    }
    fn work() -> PathBuf {
        std::env::temp_dir().join(format!("telltop-cli-{}-work", std::process::id()))
    }

    #[test]
    fn claude_answer_comes_from_the_structured_field() {
        let answer = ask("ok", r#"cat >/dev/null; echo '{"is_error":false,"result":"x","structured_output":{"programs":[]}}'"#);
        assert_eq!(answer, Ok(json!({"programs": []})));
    }

    #[test]
    fn the_prompt_goes_through_stdin_and_never_through_arguments() {
        // Arguments are visible to every user of the machine.
        let script = r#"in=$(cat); [[ "$*" == *"the prompt"* ]] && exit 9
            printf '{"is_error":false,"structured_output":{"stdin":"%s","tools_off":%s}}' "$in" "$([[ "$*" == *'--tools  '* ]] && echo true || echo false)""#;
        assert_eq!(ask("stdin", script), Ok(json!({"stdin": "the prompt", "tools_off": true})));
    }

    #[test]
    fn failures_become_one_readable_line() {
        let limit = ask("limit", r#"cat >/dev/null; echo '{"is_error":true,"result":"You have hit your limit\nresets 5pm"}'; exit 1"#);
        assert_eq!(limit, Err("You have hit your limit resets 5pm".into()));
        let noise = ask("noise", "cat >/dev/null; echo 'not json'; echo 'please run /login' >&2; exit 1");
        assert_eq!(noise, Err("please run /login".into()));
        let empty = ask("empty", r#"cat >/dev/null; echo '{"is_error":false,"result":"Sure, here it is"}'"#);
        assert!(empty.unwrap_err().contains("no answer in the expected format"));
        let missing = claude("/nonexistent/claude", "m", "s", "p", &json!({}), &work(), Duration::from_secs(1));
        assert!(missing.unwrap_err().contains("not found"));
    }

    #[test]
    fn a_tool_that_hangs_is_stopped_with_its_children() {
        let marker = format!("30.{}", std::process::id());
        let tool = tool("hang", &format!("sleep {marker} & sleep {marker}"));
        let start = Instant::now();
        let answer = claude(tool.to_str().unwrap(), "m", "s", "p", &json!({}), &work(), Duration::from_millis(300));
        assert!(answer.unwrap_err().contains("took too long"));
        assert!(start.elapsed() < Duration::from_secs(3));
        std::thread::sleep(Duration::from_millis(100));
        let left = std::process::Command::new("pgrep").args(["-f", &format!("^sleep {marker}$")]).output().unwrap();
        assert!(left.stdout.is_empty(), "children are still running");
    }

    #[test]
    fn codex_answer_comes_from_the_output_file() {
        let script = r#"while [[ $# -gt 0 ]]; do case $1 in -o) out=$2; shift;; --output-schema) schema=$2; shift;; esac; shift; done
            [[ $(cat "$schema") == '{"type":"object"}' ]] || exit 3; echo "log line"; printf '{"got":"%s"}' "$(cat)" > "$out""#;
        let tool = tool("codex", script);
        let dir = tool.parent().unwrap().join("work");
        let ask = || codex(tool.to_str().unwrap(), None, "hello", &json!({"type": "object"}), &dir, Duration::from_secs(5));
        assert_eq!(ask(), Ok(json!({"got": "hello"})));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0, "no files left behind");
    }
}
