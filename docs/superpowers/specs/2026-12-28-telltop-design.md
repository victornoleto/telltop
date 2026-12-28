# telltop design

Approved 2026-12-28.

## Problem

btop's cards (CPU, threads, memory, disk) read well. Its process list does not: a desktop shows more than 500 rows of
`chrome`, `code` and `node` without saying which program that is, what it does, or whether it can be closed.

telltop keeps the cards and replaces the list with **programs that have a name and a plain-language explanation**, written
by a configurable AI, plus an action to close them.

**Success:** after five seconds on the screen, the user can name the three programs that weigh the most, say what they are,
and say what happens if they are closed.

## Facts that shaped the design

Measured on an Ubuntu 24.04 desktop with 543 processes.

| Finding | Consequence |
| --- | --- |
| cgroups alone sort 543 processes into 118 groups | AI only names and explains. Grouping and measuring is code |
| One browser: 5.8 GB as summed RSS, 2.5 GB as PSS | Use PSS. RSS counts shared memory once per process |
| One language server is half of the editor's memory | Every program shows its heaviest **part** |
| Reading PSS for 168 processes takes 131 ms | Read PSS within 2 ms per tick, and follow the change in RSS in between |
| `claude -p` with a JSON schema: 3.9 s | AI never runs in the draw loop, and answers are cached on disk |
| Chromium children keep all arguments in one `argv` string | Search the joined command line, not `argv` items |

## Screen

Interface in English. Explanations in the configured language.

- Top: CPU (history, threads, temperature), Memory (used, swap), Disk (usage, throughput).
- Bottom: Apps, with name, explanation, memory, CPU and weight.
- `Enter` opens the parts of a program (extensions, tabs, workers), then the processes with their PIDs.
- Weight is always a word plus a bar, never colour alone. High: 10% of RAM or 15% of CPU. Medium: 3% or 5%.
- CPU is smoothed over 5 s and the order freezes while the user is moving through the list.
- AI text shows up when it arrives. Until then the local name and description are shown.

## Architecture

Rust, `ratatui`, Linux only. Three threads joined by channels: collector (every 2 s), annotator (on demand), screen.

| File | Responsibility |
| --- | --- |
| `src/collect.rs` | Reads `/proc`, `/sys` and cgroups, returns a `Snapshot` |
| `src/group.rs` | Pure function: processes to programs to parts |
| `src/names.rs` | Local names: `.desktop` files, systemd descriptions, `docker ps` |
| `src/ai/` | Request, redaction, validation, cache and providers |
| `src/actions.rs` | Protected processes and termination |
| `src/ui/` | Cards, list, detail and dialogs |
| `src/config.rs`, `src/main.rs` | Configuration, arguments and main loop |

**Grouping**, first match wins: kernel threads, container, systemd service, terminal program (own pty, so a program
started in an editor's terminal is not the editor), desktop app (`app-*.scope`, merging scopes that share a root PID),
otherwise the parent's group. Parts come from `--type=`, the extension folder or the script name.

**Memory:** PSS for the user's own processes, cgroup `anon + shmem` for services and containers, `RssAnon + RssShmem` for
the rest.

## AI

| Use | When | Sends | Gets back |
| --- | --- | --- | --- |
| Explain | A program from 10 MB or 0.5% CPU is not cached: batches of 8, three at a time | Program identity | Name, sentence, effect of closing |
| Diagnose | The `a` key | Totals, memory and CPU pressure, 15 heaviest | Summary and up to 3 suggestions, each tied to a program |

- Cache: `~/.cache/telltop/apps.json`, keyed by identity, language and prompt version.
- On failure the footer shows a short notice and the monitor keeps working with local names.
- Providers: `off`, `claude-cli`, `codex-cli`, `anthropic`, `openai-compatible` (OpenRouter, OpenAI, Ollama).
- Config: `~/.config/telltop/config.toml`. It names the environment variable that holds a key, never the key.
- CLI providers receive the prompt on stdin, because arguments are visible to other users in `/proc`. Limit: 60 s.
- The published default is `off`. The first run asks which provider to use. Anthropic's terms do not let developers route
  requests through their users' subscriptions and do not address an open-source tool that calls an installed `claude`, so
  the README recommends an API key.

## Safety

- The AI never closes anything. It returns text and an id, and the id is checked against the current list.
- Protected in code: PID 1, kernel threads, the graphical session, dbus, systemd, telltop itself and its ancestors.
- Closing sends SIGTERM to the program's root processes. After 5 s it offers SIGKILL. It uses a pidfd and the start time,
  so a reused PID is never hit.
- Services, containers and other users' processes: telltop shows the command to run and does not run it.
- Only the executable, unit, app id and script path are sent, with the home folder as `~`. Never argument values,
  environment, user or host. `telltop --show-prompt` prints exactly what would be sent.
- Control characters are removed from process names and AI answers before they reach the terminal.

## Out of scope for v1

Free chat, network, GPU, macOS, themes, restarting services from the screen.

## Known limits

Browser tab titles are not in `/proc`, so a browser shows its process count, not its tabs.
