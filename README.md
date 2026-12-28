# telltop

A system monitor for Linux that says what your programs are, in plain language.

Other monitors list hundreds of processes called `node`, `python3` or `chrome`. telltop groups them into the programs you
know, says what each one does, how much it weighs and what you lose by closing it.

![telltop showing CPU, memory and disk on top, and a list of programs with a plain explanation for each](docs/screenshot.png)

- **Programs, not processes.** Thirty Chrome processes are one line. Open it to see what is inside: tabs, extensions,
  helpers, and every process with its PID.
- **Honest memory.** Shared memory is counted once, so the numbers add up to what closing a program would give back.
- **Explained by AI, if you want.** Works with Claude Code, Codex CLI, the Claude API, OpenRouter, OpenAI or a local
  Ollama. It is off until you choose one, and telltop is useful without it.
- **Light.** 7 MB of memory and half a percent of one CPU thread, with 540 processes and a refresh every 2 seconds.

Press `a` to ask how the machine is doing:

![A diagnosis: the machine is fine, VS Code weighs the most, and restarting it would free memory](docs/diagnosis.png)

## Install

```sh
cargo install telltop
```

It needs Linux with cgroup v2 (any current distribution with systemd) and Rust 1.94 or newer to build.

## Use

```sh
telltop                 # the first start asks which AI to use, if any
telltop --once          # print the list and exit
telltop --show-prompt   # print exactly what would be sent to the AI, without sending it
```

| Key | |
| --- | --- |
| `↑` `↓` | move, also with the mouse wheel |
| `Enter` | open the program |
| `a` | ask the AI how the machine is doing |
| `k` | close the program, or the process picked inside it |
| `/` | filter by name or explanation |
| `m` `c` | sort by memory or CPU |
| `?` | help |
| `q` | quit |

## AI

The configuration is in `~/.config/telltop/config.toml`:

```toml
language = "pt-BR"   # language of the explanations
refresh_ms = 2000

[ai]
provider = "openai-compatible"
base_url = "https://openrouter.ai/api/v1"
model = "anthropic/claude-haiku-5.5"
api_key_env = "OPENROUTER_API_KEY"   # the name of the variable, never the key
```

| `provider` | Uses | Needs |
| --- | --- | --- |
| `off` | names and descriptions already on your machine | nothing |
| `anthropic` | Claude API | `ANTHROPIC_API_KEY`, or a login with the [`ant` CLI](https://platform.claude.com/docs/en/cli-sdks-libraries/cli/quickstart) |
| `openai-compatible` | OpenRouter, OpenAI, Ollama and others | `base_url`, `model` and usually `api_key_env` |
| `claude-cli` | the `claude` command installed on your machine | being signed in to it |
| `codex-cli` | the `codex` command installed on your machine | being signed in to it |

An API key is the recommended way. The two CLI providers run a tool you installed, under your own account, limits and
terms of use: check that those terms allow it.

Explanations are kept in `~/.cache/telltop/apps.json`, so each program is asked about once.

### What is sent

Names of programs, services, container images, extensions and scripts, the path of programs installed by the system, and,
for a diagnosis, how much each one uses. **Never** command line arguments, environment variables, container names, window
titles or your user, home folder and machine names. `telltop --show-prompt` prints all of it.

A script is known by its file or folder name, so the name of a project can be sent when it is running on its own.

## Safety

- The AI only writes text. It cannot close anything: `k` always asks you first.
- The desktop session, system processes and whatever telltop runs inside of cannot be closed from it.
- Services, containers and other users' processes are not touched: telltop shows the command for you to run.
- Closing asks politely first. Forcing is offered only when a program is still running after 5 seconds.

## Limits

- Linux only.
- Browser tabs have no title outside the browser, so they are counted and not named.
- Memory of other users' processes is an estimate, because the kernel hides the exact figure.

## Development

`cargo test` runs everything. Tests use real processes that they start themselves, and never a real AI. The look is
described in [DESIGN.md](DESIGN.md).

## License

[MIT](LICENSE)
