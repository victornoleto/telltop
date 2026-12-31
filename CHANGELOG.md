# Changelog

What changed in each version of telltop, newest first. The format follows [Keep a Changelog](https://keepachangelog.com), and each version has [a page of its own](https://github.com/victornoleto/telltop/releases) with the same text and a picture.

## [Unreleased]

## [0.7.0] - 2026-12-30

Sorts by any column, and tells the programs built on Chromium apart.

### Added

- **Sort by any column, both ways.** Click on its name above the list to sort by it, and again to turn the order around. `m` and `c` do the same for memory and CPU. ([#8](https://github.com/victornoleto/telltop/issues/8))

### Fixed

- **VS Code, Opera and other programs built on Chromium have their own row again.** They were counted together as one program called `Chromium`, and closing it would have closed all of them.
- The memory of a browser could show as several times what it was, when the kernel does not say how much of the shared memory belongs to each tab.

## [0.6.0] - 2026-12-29

Tells you about its own new versions, comes as a package, and knows the light desktops.

### Added

- **Tells you about a new version, and updates itself.** Once a day, on opening, it asks GitHub which version is the newest, and asks you once about each one: `Enter` installs it and can open it right away. The options can make it install by itself or never look, and `telltop --update` does it from the command line. ([#5](https://github.com/victornoleto/telltop/issues/5))
- **Packages.** Every version comes with a `.deb` for Debian and Ubuntu, a `.rpm` for Fedora and a package for Arch Linux, on x86_64 and ARM64. They tell you about a new version too, and leave the update to you.
- **Light desktops, program by program.** With Xfce, LXQt, LXDE, MATE, Cinnamon, Sway, i3 and others, the panel, the window manager and whatever you opened were counted as one program, the login screen or the session. Each has its own row now.
- **More than 130 more programs explained without AI.** The parts of these desktops, and what people add to them: panels, docks, notifications, launchers, wallpapers and screen locks.

### Changed

- **The four cards read the same way.** The title is the name and how hot it is, and each percentage stands beside its own bar. How many GB of memory there are is now on the lower border.
- **Dialogs stand out.** What is behind them fades, and their text has more room.
- In Portuguese and Spanish, how often the list refreshes is called `Intervalo` in the options now, so that nobody takes it for the update of telltop.

### Fixed

- Closing what a light desktop was started by would have ended the session, and nothing said so. telltop refuses it now, as it does for the larger ones.
- What the message bus starts, such as the GNOME file manager, no longer counts as part of `D-Bus`.
- On a small terminal, a computer with many threads could have a busy one that did not show.
- On a narrow terminal, a message on the border of the list was cut short. It has more room now.

## [0.5.0] - 2026-12-29

Says how hot it gets, what is left in the battery, and each problem on the card it is about.

### Added

- **A card for the graphics card.** From 110 columns on it has its own: how busy it is, with whom, its history and how full its memory is. On a narrower screen it stays beside the CPU and in the memory card.
- **How hot the graphics card is.** NVIDIA, AMD and the Intel cards with a thermometer. One that sleeps is not woken up to ask.
- **How hot the disk is.** The hottest SSD, beside the name of its card. Hard disks are left out: the question can keep some of them from ever stopping.
- **When heat slows the CPU down.** From a quarter of the time on, its card says `CPU slowed by heat`, and the diagnosis knows it too. Only Intel processors count that time.
- **The battery, while the machine runs on it.** How full it is and about how long it lasts, on the card of the CPU. Two batteries count as one, and that of a mouse does not count.

### Changed

- **The sentence on top is gone.** What it said is now on the card it is about. A problem is a few words on the lower border of its card, as in `Low on memory`, and the whole border lights up. Who keeps the CPU, the graphics card, a disk or the network busy stands on the border too. The list gains a row, and `telltop --once` still opens with the sentence.

### Fixed

- In a terminal with 60 columns, the title of the memory was cut.

## [0.4.0] - 2026-12-29

Says who keeps the machine busy: the graphics card, a disk or the network.

### Added

- **The first row names who is behind it.** While something is busy, it says so: `GPU: ffmpeg, 77%. Network: curl, 3.0 MB/s.` A program is named when it accounts for at least half. When nobody can tell, the speed shows and the name does not. Works without root, and in `telltop --once` too.
- **Network.** Its speed shows on the border of the disk card. Who uses it is asked only while more than 1 MB/s goes through.
- **Disk.** Who uses it is named from 10 MB/s on: programs, services and containers. A slow disk comes with a name too.
- **Graphics card.** Its use shows beside the CPU, and its memory is one more bar in the memory card. Intel, AMD and NVIDIA. An NVIDIA card that sleeps is left asleep. AMD follows what the kernel documents and is not checked on a real card yet.
- **Also uses.** The detail of a program says what else it takes: `Also uses: GPU 1%, 116 MB of video memory, disk 37.8 MB/s, network 2.9 MB/s.`
- **On crates.io.** With Rust, `cargo install --locked telltop` builds it. This is the first version there.

### Changed

- The diagnosis by AI gets these numbers as well. The addresses that programs connect to are never sent.
- telltop takes 0.9% of one CPU thread instead of 0.6%, and 1.5% while it looks for who uses the network.

### Fixed

- A line could break between a number and its unit.
- In a terminal with 60 columns, the unit of the disk speed was cut in half.

## [0.3.0] - 2026-12-28

Says since when a program runs, where it was opened and on which ports it listens.

### Added

- **Running for 6h 12min.** The detail of a program says how long it has been running, and in which terminal or editor it was typed.
- **Unused for 5h.** A program that waits for keys in a terminal says so when nothing was typed or shown there for an hour or more, on its row and for each folder. Servers, tunnels and windows started in a terminal are left out, because people use those without typing there.
- **Who is on port 3000?** Filter by `:3000`, or only by `:` to see everything that listens. It finds services and containers too, without root. The detail of a program lists its ports.

### Changed

- The diagnosis by AI gets these times too, and the same numbers as the list. Ports, folders and who opened a program are never sent.

### Fixed

- A folder with a very long name pushed the CPU and the weight off the row.

## [0.2.0] - 2026-12-28

Memory that adds up, and explanations without AI.

### Added

- **The first row says how the machine is doing:** all good, low on memory, a slow disk or a full CPU. When memory or CPU is short, it names the program that uses the most.
- **320 common programs come explained**, in English, Portuguese and Spanish, with what you lose if you close them. The AI is asked only about the others.
- **Sessions by folder.** A terminal program that runs in several folders shows how much each one uses. The folders are never sent to the AI.
- **Light programs share one row.** `Enter` lists them.

### Changed

- **Memory includes swap.** A program that was moved to swap no longer looks small: from 40% on its row says how much, as in `63% in swap`. The kernel shows what it really holds.
- A script takes the name of the package it belongs to, instead of the name of its file.

### Fixed

- Programs installed with Flatpak were not recognised.
- The dialog that closes a program could say twice that unsaved work may be lost.

## [0.1.0] - 2026-12-28

The first version.

### Added

- **Programs, not processes.** Thirty Chrome processes are one line. Open it to see what is inside: tabs, extensions, helpers, and every process with its PID.
- **Honest memory.** Shared memory is counted once.
- **Explained by AI, if you want.** Works with Claude Code, Codex CLI, the Claude API, OpenRouter, OpenAI or a local Ollama. It is off until you choose one.
- **Closes programs safely.** It says what you lose, asks first, and refuses what would take your session down.
- **Three languages and eight themes.** English, português and español. No theme says anything by colour alone.

[Unreleased]: https://github.com/victornoleto/telltop/compare/v0.7.0...main
[0.7.0]: https://github.com/victornoleto/telltop/compare/v0.6.0...v0.7.0
[0.6.0]: https://github.com/victornoleto/telltop/compare/v0.5.0...v0.6.0
[0.5.0]: https://github.com/victornoleto/telltop/compare/v0.4.0...v0.5.0
[0.4.0]: https://github.com/victornoleto/telltop/compare/v0.3.0...v0.4.0
[0.3.0]: https://github.com/victornoleto/telltop/compare/v0.2.0...v0.3.0
[0.2.0]: https://github.com/victornoleto/telltop/compare/v0.1.0...v0.2.0
[0.1.0]: https://github.com/victornoleto/telltop/commits/v0.1.0
