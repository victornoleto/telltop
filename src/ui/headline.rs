//! What holds the machine back, and which program to name for it, from numbers alone.

use super::{Reading, size, speed};
use crate::collect::Snapshot;
use crate::group::{App, BUSY_CPU, BUSY_DISK, BUSY_GPU, BUSY_NET, Kind};
use crate::text::{Text, fill};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Fine,
    Memory,
    Disk,
    Cpu,
    Heat,
}

/// What a program can use so much of that its name explains the machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Resource {
    Memory,
    Cpu,
    Gpu,
    Disk,
    Network,
}

/// The program to name for a resource, and how much of it it uses. Nobody when it is not busy or when many share it.
pub fn who(reading: &Reading, what: Resource) -> Option<(&App, String)> {
    let Reading { snapshot: s, apps } = reading;
    let state = state(s);
    // How much is in use, from where on that is busy, and what a program has of it.
    let (in_use, busy, by): (f64, f64, fn(&App) -> f64) = match what {
        // How much of these two each program uses is known, so there is always one that uses the most.
        Resource::Memory if state == State::Memory => (0.0, 0.0, |app| app.mem as f64),
        Resource::Memory => return None,
        Resource::Cpu if state == State::Cpu => (0.0, 0.0, |app| app.cpu),
        Resource::Cpu => (s.cpu, BUSY_CPU, |app| app.cpu),
        Resource::Gpu => (s.gpu.unwrap_or(0.0), BUSY_GPU, |app| app.uses.gpu),
        // A slow disk may move very little.
        Resource::Disk => (s.disk, if state == State::Disk { 0.0 } else { BUSY_DISK }, |app| app.uses.disk),
        Resource::Network => (s.net, BUSY_NET, |app| app.uses.net),
    };
    // The kernel cannot be closed, so its name would not help with memory.
    let named = apps.iter().filter(|app| what != Resource::Memory || app.kind != Kind::Kernel);
    let most = named.max_by(|a, b| by(a).total_cmp(&by(b)))?;
    let its = by(most);
    let number = match what {
        Resource::Memory => size(most.mem),
        Resource::Cpu | Resource::Gpu => format!("{its:.0}%"),
        Resource::Disk | Resource::Network => speed(its),
    };
    (in_use >= busy && its > 0.0 && its >= in_use / 2.0).then_some((most, number))
}

/// The same as the cards say, in one line for `--once`. `name` gives what people call a program.
pub fn headline(reading: &Reading, name: impl Fn(&App) -> String, t: &Text) -> String {
    let s = &reading.snapshot;
    let named = |what| who(reading, what).map(|(app, number)| (name(app), number));
    let most = |what| named(what).map(|(name, number)| fill(t.uses_most, &[&name, &number]));
    let (lead, rest) = match state(s) {
        State::Memory => (t.memory_short, most(Resource::Memory).unwrap_or_default()),
        State::Cpu => (t.cpu_full, most(Resource::Cpu).unwrap_or_default()),
        // Without a name when it is somebody else's, or when nothing moves at all.
        State::Disk => (t.disk_slow, most(Resource::Disk).unwrap_or(t.disk_wait.into())),
        state @ (State::Fine | State::Heat) => {
            let left = fill(t.memory_left, &[&size(s.mem_total.saturating_sub(s.mem_used))]);
            let resources = [
                ("CPU", Resource::Cpu),
                ("GPU", Resource::Gpu),
                (t.disk, Resource::Disk),
                (t.network, Resource::Network),
            ];
            let busy = resources.into_iter().filter_map(|(what, resource)| {
                let (name, number) = named(resource)?;
                Some(format!(" {what}: {name}, {number}."))
            });
            let lead = if state == State::Heat { t.cpu_hot } else { t.fine };
            (lead, busy.fold(left, |said, more| said + &more))
        }
    };
    format!("{lead}. {rest}")
}

/// One problem at a time, the worst first: a machine short of memory also has a slow disk and a busy CPU. A full swap or a
/// busy CPU is not one while no program waits for it.
pub fn state(s: &Snapshot) -> State {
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
    } else if s.heat >= 25.0 {
        State::Heat
    } else {
        State::Fine
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::app;
    use super::*;
    use crate::group::Uses;

    const GB: u64 = 1 << 30;
    const MB: f64 = 1048576.0;

    /// 100 GB of memory, with this much of it free, and a swap of 10 GB that nobody uses.
    fn free(gb: u64) -> Snapshot {
        Snapshot { mem_total: 100 * GB, mem_used: (100 - gb) * GB, swap_total: 10 * GB, ..Default::default() }
    }
    fn named(snapshot: Snapshot, apps: &[App], what: Resource) -> Option<String> {
        let reading = Reading { snapshot, apps: apps.to_vec() };
        who(&reading, what).map(|(app, number)| format!("{} {number}", app.id.trim_start_matches("program:")))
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
            ("a CPU slowed by heat", Snapshot { heat: 25.0, ..free(60) }, State::Heat),
            ("a warm CPU", Snapshot { heat: 24.9, temp: Some(99.0), ..free(60) }, State::Fine),
            ("full and hot", Snapshot { cpu: 99.0, cpu_pressure: 99.0, heat: 99.0, ..free(60) }, State::Cpu),
            (
                "everything",
                Snapshot { cpu: 99.0, cpu_pressure: 99.0, io_pressure: 99.0, mem_pressure: 99.0, ..free(3) },
                State::Memory,
            ),
            ("disk and CPU", Snapshot { cpu: 99.0, cpu_pressure: 99.0, io_pressure: 99.0, ..free(60) }, State::Disk),
        ];
        for (what, snapshot, wanted) in cases {
            assert_eq!(state(&snapshot), wanted, "{what}");
        }
    }

    #[test]
    fn a_problem_names_who_uses_the_most() {
        let mut kernel = app("kernel", 90_000, 1.0);
        kernel.kind = Kind::Kernel;
        let mut apps = vec![kernel, app("program:Browser", 3072, 2.0), app("program:Compiler", 900, 34.4)];
        let short = Snapshot { swap_total: 0, ..free(3) };
        assert_eq!(named(short, &apps, Resource::Memory).unwrap(), "Browser 3.0 GB", "the kernel cannot be closed");
        assert_eq!(named(free(60), &apps, Resource::Memory), None, "there is enough for everybody");
        let full = Snapshot { cpu: 97.0, cpu_pressure: 60.0, ..free(60) };
        assert_eq!(named(full, &apps, Resource::Cpu).unwrap(), "Compiler 34%", "also when many share it");

        let mut slow = |disk: f64, by: f64| {
            apps[2].uses.disk = by * MB;
            named(Snapshot { io_pressure: 60.0, disk: disk * MB, ..free(60) }, &apps, Resource::Disk)
        };
        assert_eq!(slow(3.0, 1.5).unwrap(), "Compiler 1.5 MB/s", "it may move very little");
        assert_eq!(slow(3.0, 1.4), None, "most of it is somebody else's");
        assert_eq!(slow(0.0, 0.0), None, "nothing moves at all");
    }

    #[test]
    fn what_is_busy_has_a_name_only_when_one_program_explains_it() {
        let uses = Uses { net: 2.6 * MB, disk: 60.0 * MB, gpu: 40.4, gpu_mem: 0 };
        let apps = [app("program:Many", 9, 1.0), App { uses, ..app("program:One", 9, 20.0) }];
        let calm = || free(60);
        let cpu = |cpu| (Resource::Cpu, Snapshot { cpu, ..calm() });
        let gpu = |gpu| (Resource::Gpu, Snapshot { gpu: Some(gpu), ..calm() });
        let disk = |mb: f64| (Resource::Disk, Snapshot { disk: mb * MB, ..calm() });
        let net = |mb: f64| (Resource::Network, Snapshot { net: mb * MB, ..calm() });
        for ((what, snapshot), wanted) in [
            (cpu(40.0), Some("One 20%")),
            (gpu(80.0), Some("One 40%")),
            (disk(120.0), Some("One 60.0 MB/s")),
            (net(5.2), Some("One 2.6 MB/s")),
            // Most of it is somebody else's.
            (cpu(41.0), None),
            (gpu(81.0), None),
            (disk(121.0), None),
            (net(5.3), None),
            // Not busy.
            (cpu(24.9), None),
            (gpu(24.9), None),
            (disk(9.9), None),
            (net(0.9), None),
            ((Resource::Gpu, calm()), None),
        ] {
            assert_eq!(named(snapshot, &apps, what).as_deref(), wanted, "{what:?}");
        }
        let unknown = [app("program:Video", 9, 1.0)];
        let (what, snapshot) = net(5.0);
        assert_eq!(named(snapshot, &unknown, what), None, "a video over QUIC, which nobody can be told by");
    }

    #[test]
    fn one_line_says_what_the_cards_say() {
        let uses = Uses { net: 2.6 * MB, gpu: 40.4, ..Default::default() };
        let apps = [app("program:Compiler", 900, 30.0), App { uses, ..app("program:Browser", 3072, 2.0) }];
        let say = |snapshot: Snapshot, apps: &[App]| {
            let name = |app: &App| app.id.trim_start_matches("program:").into();
            headline(&Reading { snapshot, apps: apps.to_vec() }, name, Text::of("en"))
        };
        assert_eq!(say(free(60), &apps), "All good. 60.0 GB of memory left.");
        assert_eq!(
            say(Snapshot { cpu: 40.0, gpu: Some(50.0), net: 3.0 * MB, ..free(60) }, &apps),
            "All good. 60.0 GB of memory left. CPU: Compiler, 30%. GPU: Browser, 40%. Network: Browser, 2.6 MB/s."
        );
        assert_eq!(say(Snapshot { swap_total: 0, ..free(3) }, &apps), "Low on memory. Browser uses the most, 3.0 GB.");
        let slow = Snapshot { io_pressure: 60.0, ..free(60) };
        assert_eq!(say(slow, &apps), "Slow disk. Programs are waiting for it.");
        assert_eq!(
            say(Snapshot { cpu: 40.0, heat: 60.0, ..free(60) }, &apps),
            "CPU slowed by heat. 60.0 GB of memory left. CPU: Compiler, 30%."
        );
    }
}
