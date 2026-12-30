# Contributing

Bug reports and pull requests are welcome. For a new feature, open an issue first, so that we agree on it before you
write it.

```sh
cargo test                                  # starts real processes, and never a real AI. Needs script and ss
cargo clippy --all-targets -- -D warnings
cargo fmt
docs/pictures.sh                            # draws the pictures of the README again, after a change in the look
```

Code, comments, commits and documents are in English. The look is described in [DESIGN.md](DESIGN.md).

## How it works

Three threads joined by channels: one reads the machine every 2 seconds, one looks up names and asks the AI, one draws.
The screen never waits for the other two.

| File | |
| --- | --- |
| `src/collect.rs` | reads `/proc`, `/sys` and cgroups into a `Snapshot` |
| `src/group.rs` | turns processes into programs, and programs into parts |
| `src/names.rs` | names already on the machine: `.desktop` files, systemd descriptions, `docker ps` |
| `src/sockets.rs` | which program listens on which port, and which one uses the network |
| `src/disk.rs` | which program uses the disks |
| `src/gpu.rs` | how busy the graphics cards are, and with which programs |
| `src/sensors.rs` | how hot the processor and the disks are, and what is left in the battery |
| `src/catalog.rs` | what common programs are, and what is lost by closing them |
| `src/ai/` | what is sent, how the answer is checked, the cache, and the providers |
| `src/actions.rs` | what may be closed, and how |
| `src/ui/` | state in `mod.rs`, problems and who is behind them in `headline.rs`, drawing in `draw.rs` and `menu.rs`, colours in `theme.rs` |
| `src/text.rs` | every text on the screen, by language |
| `src/config.rs` | the configuration file, the providers and their lists of models |
| `src/update.rs` | whether there is a newer version, and who may put it in the place of this one |

**Grouping.** The first match wins: kernel threads, container, systemd service, terminal program, desktop app, and the
group of the parent otherwise. A program started in the terminal of an editor is not the editor. Opera and the apps
made with Electron call their scope Chromium, so there the name comes from the executable. Many desktops open everything
without a unit of systemd: there the session manager, the window manager and whatever they open are programs of their own.
`DESKTOPS` in `src/group.rs` lists them, and nothing on that list can be closed.

**Memory.** PSS for your own processes, because RSS counts shared memory once per process: a browser with 2.5 GB adds up
to 5.8 GB that way. Reading PSS is slow, so each reading spends up to 2 ms on it and follows RSS in between. The kernel
does not give the PSS of processes that lock themselves in, such as the tabs of a browser. There the shared memory of all
that have the same name and cgroup is counted once, as that of the one with the most. Services and containers use the
numbers of their cgroup. What a program has in swap is part of its number, because closing it frees that too. The kernel
has what `/proc/meminfo` says that it holds and cannot give back.

**Ports.** `ss` names the processes of the user. For all others it says in which cgroup a socket was opened, and that is
enough to find the service. Docker holds the ports of its containers, so `docker ps` says whose they are. Asking takes
about 35 ms, so it happens every 30 seconds, and with every reading while the filter is about ports.

**Network.** `ss` also says how much each TCP connection has moved. It is asked with every third reading, and only while
the network cards move more than 1 MB/s. When the connections add up to much more than went through the cards, some of it
never left the machine. Nothing says which part, so nobody is named.

**Disk.** `/proc/PID/io` for the processes of the user, and `io.stat` for services and containers, only from 10 MB/s on.
When a process ends, the kernel adds all that it moved to its parent. That is taken off again, or a shell would be blamed
for the copy that has just ended.

**Updates.** `releases/latest` on GitHub leads to an address with the newest version in it, and that address is the whole
answer. Installing runs `install.sh`, which is part of the program. `TELLTOP_RELEASES` points both at another place, to
try it without a release.

**Graphics card.** Intel and AMD cards say in `/proc/PID/fdinfo` for how long each program kept them working. For NVIDIA
there is `nvidia-smi`, asked every 10 seconds and never while the card sleeps, because a question wakes it up.

**Heat and battery.** `/sys/class/hwmon` has the thermometers, except the one of an NVIDIA card. A question wakes an SSD
up for a moment and would keep some hard disks from ever stopping, so SSDs are asked every 10 seconds and hard disks never.
Intel processors add up the milliseconds in which they ran slower to cool down, and the notice is about their share of the
time. What a battery gives is averaged over a minute before it is told as time.

A command that is asked again and again gets one second. If it fails, telltop does without it until the next start.

**Unused.** The times of `/dev/pts/N` are those of the last key that a program read there and of the last thing it wrote.
They only mean something for a program that waits for keys: one in front of its terminal, which hands over each key and not
whole lines.

## Rules that do not bend

- The AI returns text. Nothing in `src/ai/` can act on the machine.
- Argument values, environment, working folders, ports, network addresses, who opened a program, and user, home and host
  names never leave the machine. Tests check it.
- Text from processes and from the AI goes through `clean` before it reaches the terminal.
- A signal goes to a process pinned by PID and start time, never to a PID alone.

## Adding a program

`src/catalog.rs` explains common programs without any AI. `telltop --show-prompt` lists what it does not know on your
machine, with the name to use as an id. When the program belongs to a family, one line is enough:

```rust
    Entry { ids: &["mousepad"], name: "Mousepad", ..TEXT_EDITOR },
```

Otherwise write what it is, in up to 34 characters, and what happens when it closes, in up to 100, in the three languages.
Say what people notice, such as `The open conversations stop`, and not how it works. A program that takes the session
along also goes into `VITAL` in `src/actions.rs` or into `DESKTOPS` in `src/group.rs`. The tests check all of it.

## Adding a language

Copy one of the `Text` blocks in `src/text.rs`, translate it and add it to `Text::ALL`. The compiler finds what is
missing, and a test finds what does not fit a small screen. The catalogue takes one more field with its texts.

## Changelog and releases

What people notice gets a line in [CHANGELOG.md](CHANGELOG.md), under `Unreleased`, in the words of the screen. An item
stays on one line, however long, because the page of the version keeps the line breaks.

For a release, `Unreleased` becomes a number and a date, `Cargo.toml` gets the same number, and `main` gets the tag, for
example `v0.4.0`. The workflow then builds the files, makes the page of the version from its part of the changelog and
sends the version to [crates.io](https://crates.io/crates/telltop). `docs/packages.sh` makes the packages. It takes any
build of telltop and no root, so you can try it with `target/debug/telltop`.

## Models

Lists of models get old. They are in `Provider::models` in `src/config.rs`, the small and cheap one first.
