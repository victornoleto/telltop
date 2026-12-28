//! One sentence on how the machine is doing, from numbers alone.

use super::format::speed;
use super::{Reading, fit, size};
use crate::collect::Snapshot;
use crate::group::{App, BUSY_DISK, BUSY_GPU, BUSY_NET, Kind};
use crate::text::{Text, fill};
use ratatui::text::Span;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Fine,
    Memory,
    Disk,
    Cpu,
}

#[derive(Debug, PartialEq)]
pub struct Headline {
    pub state: State,
    /// Such as `All good.`
    pub lead: &'static str,
    pub rest: String,
}

/// Something that a program can keep busy.
struct Resource {
    name: &'static str,
    in_use: f64,
    /// From here on it is worth a word.
    busy: f64,
    by: fn(&App) -> f64,
    number: fn(f64) -> String,
}

/// `name` gives what people call a program.
pub fn headline(reading: &Reading, name: impl Fn(&App) -> String, t: &Text, width: usize) -> Headline {
    let s = &reading.snapshot;
    let state = state(s);
    if s.mem_total == 0 {
        return Headline { state, lead: "", rest: String::new() };
    }
    let lead = match state {
        State::Fine => t.fine,
        State::Memory => t.memory_short,
        State::Disk => t.disk_slow,
        State::Cpu => t.cpu_full,
    };
    let columns = |text: &str| Span::raw(text).width();
    let left = width.saturating_sub(columns(lead) + 1);
    let most = |app: Option<&App>, value: fn(&App) -> String| {
        let Some(app) = app else { return String::new() };
        // A long name is cut, so that the number stays.
        let around = columns(&fill(t.uses_most, &["", &value(app)]));
        fill(t.uses_most, &[&fit(&name(app), left.saturating_sub(around)), &value(app)])
    };
    let cpu = |app: &App| format!("{:.0}%", app.cpu);
    let busiest = reading.apps.iter().max_by(|a, b| a.cpu.total_cmp(&b.cpu));
    let rest = match state {
        // The kernel cannot be closed, so its name would not help.
        State::Memory => {
            most(reading.apps.iter().filter(|app| app.kind != Kind::Kernel).max_by_key(|app| app.mem), |app| {
                size(app.mem)
            })
        }
        State::Cpu => most(busiest, cpu),
        // Without a name when it is somebody else's, or when nothing moves at all.
        State::Disk => match explains(&reading.apps, s.disk, |app| app.uses.disk) {
            Some(app) => most(Some(app), |app| speed(app.uses.disk)),
            None => t.disk_wait.into(),
        },
        State::Fine => {
            let percent = |percent: f64| format!("{percent:.0}%");
            let gpu = s.gpu.unwrap_or(0.0);
            let resources = [
                Resource { name: "CPU", in_use: s.cpu, busy: 25.0, by: |app| app.cpu, number: percent },
                Resource { name: "GPU", in_use: gpu, busy: BUSY_GPU, by: |app| app.uses.gpu, number: percent },
                Resource { name: t.disk, in_use: s.disk, busy: BUSY_DISK, by: |app| app.uses.disk, number: speed },
                Resource { name: t.network, in_use: s.net, busy: BUSY_NET, by: |app| app.uses.net, number: speed },
            ];
            let mut said = fill(t.memory_left, &[&size(s.mem_total.saturating_sub(s.mem_used))]);
            for Resource { name: what, in_use, busy, by, number } in resources {
                if let Some(app) = explains(&reading.apps, in_use, by).filter(|_| in_use >= busy) {
                    let longer = format!("{said} {what}: {}, {}.", name(app), number(by(app)));
                    said = if columns(&longer) <= left { longer } else { said };
                }
            }
            said
        }
    };
    Headline { state, lead, rest }
}

/// Only a program that is at least half of it is worth a name.
fn explains(apps: &[App], in_use: f64, by: fn(&App) -> f64) -> Option<&App> {
    let most = apps.iter().max_by(|a, b| by(a).total_cmp(&by(b)));
    most.filter(|app| by(app) > 0.0 && by(app) >= in_use / 2.0)
}

/// The worst comes first, because a machine short of memory also has a slow disk and a busy CPU.
fn state(s: &Snapshot) -> State {
    let percent = |part: u64, all: u64| 100.0 * part as f64 / all.max(1) as f64;
    let free = 100.0 - percent(s.mem_used, s.mem_total);
    let swap_is_over = s.swap_total == 0 || percent(s.swap_used, s.swap_total) >= 95.0;
    // A container can wait at its own limit while the machine has plenty, so waiting alone is not enough.
    if (free < 20.0 && s.mem_pressure >= 10.0) || (free < 5.0 && swap_is_over) {
        State::Memory
    } else if s.disk_is_slow() {
        State::Disk
    } else if s.cpu >= 80.0 && s.cpu_pressure >= 25.0 {
        State::Cpu
    } else {
        State::Fine
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;

    const GB: u64 = 1 << 30;
    const MB: f64 = 1048576.0;

    /// 100 GB of memory, with this much of it free, and a swap of 10 GB that nobody uses.
    fn free(gb: u64) -> Snapshot {
        Snapshot { mem_total: 100 * GB, mem_used: (100 - gb) * GB, swap_total: 10 * GB, ..Default::default() }
    }
    fn say(snapshot: Snapshot, apps: Vec<App>, tag: &str, width: usize) -> Headline {
        let name = |app: &App| app.id.split_once(':').map_or(app.id.clone(), |(_, name)| name.into());
        headline(&Reading { snapshot, apps }, name, Text::of(tag), width)
    }

    #[test]
    fn the_worst_problem_leads_and_what_does_not_hurt_is_fine() {
        let swap = |used: u64| Snapshot { swap_used: used * GB / 10, ..free(4) };
        let cases = [
            ("nothing", free(60), State::Fine),
            ("programs wait for memory", Snapshot { mem_pressure: 10.0, ..free(19) }, State::Memory),
            ("a short wait", Snapshot { mem_pressure: 9.9, ..free(19) }, State::Fine),
            ("a container at its own limit", Snapshot { mem_pressure: 90.0, ..free(20) }, State::Fine),
            ("little memory, with room in swap", swap(94), State::Fine),
            ("little memory and a full swap", swap(95), State::Memory),
            ("little memory and no swap", Snapshot { swap_total: 0, ..free(4) }, State::Memory),
            ("enough memory and no swap", Snapshot { swap_total: 0, ..free(5) }, State::Fine),
            ("enough memory and a full swap", Snapshot { swap_used: 10 * GB, ..free(55) }, State::Fine),
            ("programs wait for the disk", Snapshot { io_pressure: 25.0, ..free(60) }, State::Disk),
            ("the disk works", Snapshot { io_pressure: 24.9, ..free(60) }, State::Fine),
            ("programs wait for the CPU", Snapshot { cpu: 80.0, cpu_pressure: 25.0, ..free(60) }, State::Cpu),
            ("a busy CPU with room", Snapshot { cpu: 99.0, cpu_pressure: 24.9, ..free(60) }, State::Fine),
            ("a wait in one core", Snapshot { cpu: 79.9, cpu_pressure: 99.0, ..free(60) }, State::Fine),
            (
                "everything",
                Snapshot { cpu: 99.0, cpu_pressure: 99.0, io_pressure: 99.0, mem_pressure: 99.0, ..free(3) },
                State::Memory,
            ),
            ("disk and CPU", Snapshot { cpu: 99.0, cpu_pressure: 99.0, io_pressure: 99.0, ..free(60) }, State::Disk),
        ];
        for (what, snapshot, wanted) in cases {
            assert_eq!(say(snapshot, vec![], "en", 57).state, wanted, "{what}");
        }
    }

    #[test]
    fn a_problem_names_who_uses_the_most() {
        let mut kernel = app("kernel", 90_000, 1.0);
        kernel.kind = Kind::Kernel;
        let apps = || vec![kernel.clone(), app("program:Browser", 3072, 2.0), app("program:Compiler", 900, 84.4)];
        let short = say(Snapshot { swap_total: 0, ..free(3) }, apps(), "en", 57);
        assert_eq!((short.lead, short.rest.as_str()), ("Low on memory.", "Browser uses the most, 3.0 GB."));
        let full = say(Snapshot { cpu: 97.0, cpu_pressure: 60.0, ..free(60) }, apps(), "en", 57);
        assert_eq!((full.lead, full.rest.as_str()), ("The CPU is full.", "Compiler uses the most, 84%."));
        let slow = |by: f64| {
            let mut apps = apps();
            apps[2].uses.disk = by * MB;
            let snapshot = Snapshot { io_pressure: 60.0, disk: 3.0 * MB, ..free(60) };
            let said = say(snapshot, apps, "en", 57);
            assert_eq!(said.lead, "The disk is slow.");
            said.rest
        };
        assert_eq!(slow(1.5), "Compiler uses the most, 1.5 MB/s.");
        assert_eq!(slow(1.4), "Programs are waiting for it.", "most of it is somebody else's");
        let stuck = say(Snapshot { io_pressure: 60.0, ..free(60) }, apps(), "en", 57);
        assert_eq!(stuck.rest, "Programs are waiting for it.", "nothing moves at all");
        assert_eq!(say(Snapshot { swap_total: 0, ..free(3) }, vec![], "en", 57).rest, "", "nobody to name");
    }

    #[test]
    fn a_busy_cpu_has_a_name_only_when_one_program_explains_it() {
        let rest = |cpu: f64, by: f64, width: usize| {
            say(
                Snapshot { cpu, ..free(60) },
                vec![app("program:x", 9, 1.0), app("program:Compiler", 9, by)],
                "en",
                width,
            )
            .rest
        };
        assert_eq!(rest(40.0, 20.0, 57), "60.0 GB of memory left. CPU: Compiler, 20%.");
        assert_eq!(rest(40.0, 19.0, 57), "60.0 GB of memory left.", "many programs share it");
        assert_eq!(rest(24.0, 24.0, 57), "60.0 GB of memory left.", "not busy");
        assert_eq!(rest(40.0, 20.0, 50), "60.0 GB of memory left.", "no room for the whole sentence");
    }

    #[test]
    fn a_busy_network_has_a_name_only_when_one_program_explains_it() {
        let rest = |net: f64, by: f64, width: usize| {
            let mut downloads = app("program:Browser", 9, 1.0);
            downloads.uses.net = by * MB;
            let snapshot = Snapshot { net: net * MB, cpu: 40.0, ..free(60) };
            say(snapshot, vec![app("program:Compiler", 9, 30.0), downloads], "en", width).rest
        };
        let (memory, cpu) = ("60.0 GB of memory left.", "CPU: Compiler, 30%.");
        assert_eq!(rest(5.0, 2.6, 90), format!("{memory} {cpu} Network: Browser, 2.6 MB/s."));
        assert_eq!(rest(5.0, 2.4, 90), format!("{memory} {cpu}"), "most of it is somebody else's");
        assert_eq!(rest(0.9, 0.9, 90), format!("{memory} {cpu}"), "not busy");
        assert_eq!(rest(5.0, 0.0, 90), format!("{memory} {cpu}"), "a video over QUIC, which nobody can be told by");
        assert_eq!(rest(5.0, 2.6, 80), format!("{memory} {cpu}"), "no room for the third sentence");
    }

    #[test]
    fn a_busy_disk_has_a_name_too() {
        let mut backup = app("program:Backup", 9, 1.0);
        backup.uses.disk = 60.0 * MB;
        let rest = |disk: f64| say(Snapshot { disk: disk * MB, ..free(60) }, vec![backup.clone()], "en", 90).rest;
        assert_eq!(rest(120.0), "60.0 GB of memory left. Disk: Backup, 60.0 MB/s.");
        assert_eq!(rest(121.0), "60.0 GB of memory left.");
        assert_eq!(rest(9.9), "60.0 GB of memory left.", "not busy");
    }

    #[test]
    fn a_busy_graphics_card_comes_after_the_cpu() {
        let mut game = app("program:Game", 9, 20.0);
        game.uses.gpu = 40.4;
        let rest =
            |gpu: Option<f64>, cpu: f64| say(Snapshot { gpu, cpu, ..free(60) }, vec![game.clone()], "en", 90).rest;
        assert_eq!(rest(Some(80.0), 30.0), "60.0 GB of memory left. CPU: Game, 20%. GPU: Game, 40%.");
        assert_eq!(rest(Some(81.0), 9.0), "60.0 GB of memory left.", "most of it is somebody else's");
        assert_eq!(rest(Some(24.0), 9.0), "60.0 GB of memory left.", "not busy");
        assert_eq!(rest(None, 9.0), "60.0 GB of memory left.");
    }

    #[test]
    fn a_long_name_is_cut_and_the_number_stays() {
        for tag in ["en", "pt-BR", "es"] {
            let apps = vec![app("program:A very long name of a program", 4300, 84.0)];
            for (snapshot, number) in [
                (Snapshot { swap_total: 0, ..free(3) }, "4.2 GB."),
                (Snapshot { cpu: 97.0, cpu_pressure: 60.0, ..free(60) }, "84%."),
            ] {
                let said = say(snapshot, apps.clone(), tag, 57);
                let line = format!("{} {}", said.lead, said.rest);
                assert!(line.ends_with(number) && line.contains("A very long") && line.contains('…'), "{line}");
                assert!(line.chars().count() <= 57, "{line}");
            }
        }
    }

    #[test]
    fn nothing_is_said_before_the_first_reading() {
        let said = say(Snapshot::default(), vec![], "en", 57);
        assert_eq!((said.lead, said.rest.as_str()), ("", ""));
    }
}
