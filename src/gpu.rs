//! How busy the graphics cards are, and with which programs.

use crate::group::Proc;
use crate::names::answer;
use crate::sensors::{degrees, thermometer};
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

/// A card that may sleep stays awake for a few seconds after each question, so it is only asked this often.
const LET_SLEEP: Duration = Duration::from_secs(10);
/// Bytes that have to come or go before NVIDIA is asked again who has them.
const MEMORY_STEP: u64 = 64 << 20;

/// What a card is doing, or all of them together.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Load {
    /// 0 to 100. Nothing when nobody can tell.
    pub percent: Option<f64>,
    /// Bytes in use and in total, of a card with its own memory. The others use the RAM.
    pub memory: Option<(u64, u64)>,
    /// In degrees Celsius.
    pub temp: Option<f64>,
    /// The same by process.
    pub percents: HashMap<i32, f64>,
    pub memories: HashMap<i32, u64>,
}

pub struct Graphics {
    cards: Vec<Card>,
    /// What each client of each card had used at the last look.
    counts: HashMap<usize, HashMap<u64, Engines>>,
    nvidia: Nvidia,
    start: Instant,
}

#[derive(Debug)]
struct Card {
    /// Of the device, in `/sys`.
    folder: PathBuf,
    /// Its names in `/dev/dri`.
    nodes: Vec<String>,
    thermometer: Option<PathBuf>,
    /// What it last said about itself, and when: how busy it is, and how hot.
    said: Option<(Instant, [Option<f64>; 2])>,
}

/// An open file that leads to a card.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Opening {
    start: u64,
    pid: i32,
    fd: i32,
    card: usize,
}

/// How much each part of a card worked so far, such as the one that draws and the one that plays video, and how much it
/// could have, both in time or both in cycles.
type Engines = HashMap<String, [u64; 2]>;

/// Whoever opened the card, as the kernel sees it.
#[derive(Debug, Clone)]
struct Client {
    id: u64,
    engines: Engines,
    /// Bytes of the card's own memory.
    memory: u64,
}

/// Cards with the driver by NVIDIA, which says nothing in `/proc` and `/sys`, so its own command is asked.
#[derive(Default)]
struct Nvidia {
    command: Vec<String>,
    /// Folders of the devices in `/sys`. None when the command does not work.
    cards: Vec<PathBuf>,
    asked: Option<Instant>,
    /// The last answer.
    loads: Vec<Load>,
    /// Bytes in use when it was last asked about programs.
    used: u64,
    /// It cannot tell the programs apart.
    nameless: bool,
}

impl Default for Graphics {
    fn default() -> Self {
        Self { cards: Vec::new(), counts: HashMap::new(), nvidia: Nvidia::default(), start: Instant::now() }
    }
}

impl Graphics {
    pub fn new() -> Self {
        let nvidia = Nvidia::new(Path::new("/sys/bus/pci/drivers/nvidia"));
        Self { cards: cards(Path::new("/sys/class/drm")), nvidia, ..Self::default() }
    }

    /// Where a process has a card open, once for each client. The kernel only shows this for the user's own processes.
    pub fn files(&self, proc: &Proc) -> Vec<Opening> {
        let mut seen = HashSet::new();
        let opening = |file: fs::DirEntry| {
            let target = fs::read_link(file.path()).ok()?;
            let node = target.to_str()?.strip_prefix("/dev/dri/")?;
            let card = self.cards.iter().position(|card| card.nodes.iter().any(|name| name == node))?;
            if !is_awake(&self.cards[card].folder) {
                return None;
            }
            let fd = file.file_name().to_str()?.parse().ok()?;
            let opening = Opening { start: proc.start, pid: proc.pid, fd, card };
            // Some drivers say nothing here, such as the one by NVIDIA.
            let client = opening.client(0).filter(|client| !client.engines.is_empty())?;
            seen.insert((card, client.id)).then_some(opening)
        };
        // Most machines without a screen have no card, and looking through all the open files takes time.
        let folder = if self.cards.is_empty() { None } else { fs::read_dir(format!("/proc/{}/fd", proc.pid)).ok() };
        folder.into_iter().flatten().flatten().filter_map(opening).collect()
    }

    pub fn look<'a>(&mut self, openings: impl Iterator<Item = &'a Opening>) -> Load {
        let now = self.start.elapsed().as_nanos() as u64;
        let mut by_card: Vec<Vec<&Opening>> = vec![Vec::new(); self.cards.len()];
        openings.for_each(|opening| by_card[opening.card].push(opening));
        let look_at = |(card, openings)| self.look_at(card, openings, now);
        let mut loads: Vec<Load> = by_card.into_iter().enumerate().map(look_at).collect();
        // A command takes longer than all the rest, so the first screen does not wait for it.
        if self.start.elapsed() >= Duration::from_secs(1) {
            loads.extend(self.nvidia.look());
        } else if !self.nvidia.cards.is_empty() {
            // It will have something to say, so the screen makes room for it.
            loads.push(Load { percent: Some(0.0), ..Load::default() });
        }
        sum_up(loads)
    }

    fn look_at(&mut self, index: usize, openings: Vec<&Opening>, now: u64) -> Load {
        let card = &mut self.cards[index];
        // Any question would wake it up, except the one about memory.
        if !is_awake(&card.folder) {
            let known = !openings.is_empty() || card.folder.join("gpu_busy_percent").exists();
            let memory = card.memory().map(|(_, total)| (0, total));
            return Load { percent: known.then_some(0.0), memory, ..Load::default() };
        }
        let ([busy, temp], memory) = (card.ask(), card.memory());
        let client = |opening: &Opening| Some(((opening.start, opening.pid), opening.client(now)?));
        let clients = holders(openings.into_iter().filter_map(client).collect());
        Load { memory, temp, ..self.count(index, clients, busy) }
    }

    /// `busy` is what the card says about itself.
    fn count(&mut self, card: usize, clients: Vec<(i32, Client)>, busy: Option<f64>) -> Load {
        let before = self.counts.insert(card, HashMap::new()).unwrap_or_default();
        let mut load = Load { percent: busy, ..Load::default() };
        let mut parts: HashMap<String, HashMap<i32, f64>> = HashMap::new();
        for (pid, Client { id, mut engines, memory }) in clients {
            *load.memories.entry(pid).or_default() += memory;
            for (engine, now) in &mut engines {
                // One that has just been opened has nothing to be compared with.
                let before = before.get(&id).and_then(|before| before.get(engine)).copied().unwrap_or(*now);
                // The kernel asks to stay with the larger one when a count goes back.
                *now = [now[0].max(before[0]), now[1].max(before[1])];
                let share = 100.0 * (now[0] - before[0]) as f64 / (now[1] - before[1]).max(1) as f64;
                *parts.entry(engine.clone()).or_default().entry(pid).or_default() += share;
            }
            self.counts.entry(card).or_default().insert(id, engines);
        }
        let used = |part: &HashMap<i32, f64>| part.values().sum::<f64>().min(100.0);
        if let Some(busiest) = parts.into_values().max_by(|a, b| used(a).total_cmp(&used(b))) {
            load.percent = Some(used(&busiest).max(busy.unwrap_or(0.0)));
            load.percents = busiest;
        }
        load
    }
}

impl Card {
    fn read(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.folder.join(file)).ok().map(|text| text.trim().to_string())
    }

    /// How busy it is, which only the AMD cards say, and how hot.
    fn ask(&mut self) -> [Option<f64>; 2] {
        if let Some((asked, said)) = self.said
            && asked.elapsed() < LET_SLEEP
            && self.read("power/control").is_some_and(|control| control == "auto")
        {
            return said;
        }
        let busy = self.read("gpu_busy_percent").and_then(|percent| percent.parse().ok());
        let said = [busy, self.thermometer.as_deref().and_then(degrees)];
        self.said = Some((Instant::now(), said));
        said
    }

    /// Bytes in use and in total. Only an AMD card with its own memory says who made it: for the others it is a piece of
    /// the RAM.
    fn memory(&self) -> Option<(u64, u64)> {
        self.read("mem_info_vram_vendor")?;
        let number = |file: &str| self.read(file)?.parse().ok();
        Some((number("mem_info_vram_used")?, number("mem_info_vram_total")?))
    }
}

impl Nvidia {
    /// `driver` is the folder in `/sys` with a link for each of its cards.
    fn new(driver: &Path) -> Self {
        let mut cards: Vec<PathBuf> =
            fs::read_dir(driver).into_iter().flatten().flatten().map(|card| card.path()).collect();
        cards.retain(|card| card.to_string_lossy().contains(':'));
        Self { command: vec!["nvidia-smi".into()], cards, ..Self::default() }
    }

    fn look(&mut self) -> Vec<Load> {
        if self.cards.is_empty() {
            return Vec::new();
        }
        if !self.cards.iter().any(|card| is_awake(card)) {
            // Nobody uses a card that sleeps, not even its memory.
            let idle = |memory: Option<(u64, u64)>| {
                let memory = memory.map(|(_, total)| (0, total));
                Load { percent: Some(0.0), memory, ..Load::default() }
            };
            let known = self.loads.iter().map(|load| idle(load.memory)).collect();
            self.loads = if self.loads.is_empty() { vec![idle(None)] } else { known };
            self.used = 0;
        } else if self.asked.is_none_or(|asked| asked.elapsed() >= LET_SLEEP) {
            self.asked = Some(Instant::now());
            self.ask();
        }
        self.loads.clone()
    }

    fn ask(&mut self) {
        let command = self.command.clone();
        let ask = |args: &[&str]| answer(Command::new("timeout").arg("1").args(&command).args(args));
        let cards = ask(&[
            "--query-gpu=utilization.gpu,memory.used,memory.total,temperature.gpu",
            "--format=csv,noheader,nounits",
        ]);
        let mut loads = cards.map(|cards| read_cards(&cards)).unwrap_or_default();
        if loads.is_empty() {
            *self = Self::default();
            return;
        }
        // Asking about programs takes three times as long, so only when there is something to explain.
        let used: u64 = loads.iter().filter_map(|load| load.memory).map(|(used, _)| used).sum();
        let busy = loads.iter().any(|load| load.percent.is_some_and(|percent| percent >= 10.0));
        if !self.nameless && (busy || used.abs_diff(self.used) >= MEMORY_STEP) {
            let programs = ask(&["pmon", "-c", "1", "-s", "um"]);
            self.nameless = programs.is_none();
            self.used = used;
            for (card, pid, percent, memory) in read_programs(&programs.unwrap_or_default()) {
                if let Some(load) = loads.get_mut(card) {
                    load.percents.insert(pid, percent);
                    load.memories.insert(pid, memory);
                }
            }
        } else {
            for (load, before) in loads.iter_mut().zip(&self.loads) {
                load.memories.clone_from(&before.memories);
            }
        }
        self.loads = loads;
    }
}

impl Opening {
    fn client(&self, now: u64) -> Option<Client> {
        read_client(&fs::read_to_string(format!("/proc/{}/fdinfo/{}", self.pid, self.fd)).ok()?, now)
    }
}

fn cards(root: &Path) -> Vec<Card> {
    let nodes = fs::read_dir(root).into_iter().flatten().flatten();
    let mut nodes: Vec<String> = nodes.filter_map(|node| node.file_name().into_string().ok()).collect();
    // The others are where a screen is plugged in, such as `card1-DP-1`.
    nodes.retain(|node| !node.contains('-'));
    nodes.sort();
    let mut cards: Vec<Card> = Vec::new();
    for node in nodes {
        let Ok(folder) = fs::canonicalize(root.join(&node).join("device")) else { continue };
        match cards.iter_mut().find(|card| card.folder == folder) {
            Some(card) => card.nodes.push(node),
            None => {
                let mut hwmon = fs::read_dir(folder.join("hwmon")).into_iter().flatten().flatten();
                let thermometer = hwmon.find_map(|chip| thermometer(&chip.path()));
                cards.push(Card { folder, nodes: vec![node], thermometer, said: None });
            }
        }
    }
    cards
}

fn is_awake(device: &Path) -> bool {
    let status = fs::read_to_string(device.join("power/runtime_status"));
    status.map_or(true, |status| status.trim() != "suspended")
}

/// Each client once, with the newest process that holds it: `systemd-logind` opens a card and hands it to the desktop.
fn holders(clients: Vec<((u64, i32), Client)>) -> Vec<(i32, Client)> {
    let mut held: HashMap<u64, ((u64, i32), Client)> = HashMap::new();
    for (process, client) in clients {
        if held.get(&client.id).is_none_or(|(other, _)| *other < process) {
            held.insert(client.id, (process, client));
        }
    }
    held.into_values().map(|((_, pid), client)| (pid, client)).collect()
}

/// The use of the busiest card, the memory of the one that has the least left, and the heat of the hottest one.
fn sum_up(loads: Vec<Load>) -> Load {
    let full = |load: &Load| load.memory.map(|(used, total)| used as f64 / total.max(1) as f64);
    let most = |of: &dyn Fn(&Load) -> Option<f64>| {
        let known = loads.iter().filter_map(|load| Some((load, of(load)?)));
        known.max_by(|a, b| a.1.total_cmp(&b.1)).map(|(load, _)| load.clone()).unwrap_or_default()
    };
    let (busiest, fullest) = (most(&|load| load.percent), most(&full));
    let temp = loads.iter().filter_map(|load| load.temp).max_by(f64::total_cmp);
    Load { memory: fullest.memory, memories: fullest.memories, temp, ..busiest }
}

/// Understands the part of `/proc/PID/fdinfo/FD` that every driver writes in the same way. `now` is in nanoseconds.
fn read_client(fdinfo: &str, now: u64) -> Option<Client> {
    let value = |line| {
        let (key, value) = str::strip_prefix(line, "drm-")?.split_once(':')?;
        let mut words = value.split_whitespace();
        let number: u64 = words.next()?.parse().ok()?;
        let unit = if words.next() == Some("KiB") { 1024 } else { 1 };
        Some((key, number.saturating_mul(unit)))
    };
    let values: HashMap<&str, u64> = fdinfo.lines().filter_map(value).collect();
    let get = |key: String| values.get(key.as_str()).copied();
    let engine = |(key, busy): (&&str, &u64)| {
        // Most count the time. The newest Intel cards count cycles, and say how many there were.
        let (name, all) = match key.strip_prefix("engine-") {
            Some(name) => (name, now),
            None => key.strip_prefix("cycles-").and_then(|name| Some((name, get(format!("total-cycles-{name}"))?)))?,
        };
        let capacity = get(format!("engine-capacity-{name}")).unwrap_or(1).max(1);
        (!name.starts_with("capacity-")).then(|| (name.to_string(), [*busy, all.saturating_mul(capacity)]))
    };
    Some(Client {
        id: *values.get("client-id")?,
        engines: values.iter().filter_map(engine).collect(),
        memory: values.get("memory-vram").copied().unwrap_or(0),
    })
}

/// One line for each card, such as `47, 1024, 6141, 50`: percent, MB in use and in total, and degrees. A card may not say
/// one of them.
fn read_cards(answer: &str) -> Vec<Load> {
    let card = |line: &str| {
        let mut numbers = line.split(',').map(|number| number.trim().parse::<u64>().ok());
        let (percent, used, total) = (numbers.next()?, numbers.next()?, numbers.next()?);
        let memory = used.zip(total).map(|(used, total)| (used << 20, total << 20));
        let temp = numbers.next().flatten().map(|temp| temp as f64);
        Some(Load { percent: percent.map(|percent| percent as f64), memory, temp, ..Load::default() })
    };
    answer.lines().filter_map(card).collect()
}

/// The number of the card, the PID, the percent and the bytes of each program. The first line names the columns, which
/// are not the same in every version.
fn read_programs(answer: &str) -> Vec<(usize, i32, f64, u64)> {
    let mut lines = answer.lines();
    let names: Vec<&str> = lines.next().unwrap_or("").trim_start_matches('#').split_whitespace().collect();
    let program = |line: &str| {
        let words: Vec<&str> = line.split_whitespace().collect();
        let word = |name: &str| words.get(names.iter().position(|wanted| *wanted == name)?).copied();
        // A `-` stands for nothing.
        let percent = word("sm")?.parse().unwrap_or(0.0);
        let mb: u64 = word("fb")?.parse().unwrap_or(0);
        Some((word("gpu")?.parse().ok()?, word("pid")?.parse().ok()?, percent, mb << 20))
    };
    lines.filter_map(program).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    const MB: u64 = 1 << 20;
    const SECOND: u64 = 1_000_000_000;

    const INTEL: &str = "pos:\t0\nflags:\t02104002\nmnt_id:\t718\nino:\t1135\ndrm-driver:\ti915\ndrm-client-id:\t54\n\
        drm-pdev:\t0000:00:02.0\ndrm-total-system0:\t307124 KiB\ndrm-resident-system0:\t295668 KiB\n\
        drm-engine-render:\t5590153190596 ns\ndrm-engine-copy:\t0 ns\ndrm-engine-video:\t700 ns\n\
        drm-engine-capacity-video:\t2\ndrm-engine-video-enhance:\t0 ns\n";
    const INTEL_XE: &str = "drm-driver:\txe\ndrm-client-id:\t12\ndrm-pdev:\t0000:03:00.0\ndrm-total-vram0:\t20480 KiB\n\
        drm-resident-vram0:\t10240 KiB\ndrm-cycles-rcs:\t28257900\ndrm-total-cycles-rcs:\t7655183225\n\
        drm-engine-capacity-ccs:\t4\ndrm-cycles-ccs:\t40\ndrm-total-cycles-ccs:\t1000\n";
    const AMD: &str = "drm-driver:\tamdgpu\ndrm-client-id:\t7\ndrm-pdev:\t0000:0b:00.0\npasid:\t32771\n\
        drm-memory-vram:\t2048 KiB\ndrm-memory-gtt: \t512 KiB\namd-memory-visible-vram:\t1024 KiB\n\
        drm-engine-gfx:\t900 ns\ndrm-engine-compute:\t5 ns\ndrm-engine-capacity-compute:\t4\n";

    #[test]
    fn what_the_kernel_says_of_one_opening_is_understood() {
        let engines = |all: &[(&str, u64, u64)]| {
            all.iter().map(|(name, busy, all)| (name.to_string(), [*busy, *all])).collect::<HashMap<_, _>>()
        };
        let intel = read_client(INTEL, 1000).unwrap();
        let wanted =
            [("render", 5_590_153_190_596, 1000), ("copy", 0, 1000), ("video", 700, 2000), ("video-enhance", 0, 1000)];
        assert_eq!((intel.id, intel.memory, intel.engines), (54, 0, engines(&wanted)), "its memory is the RAM");
        // Counts cycles instead of time, and says how many there were.
        let xe = read_client(INTEL_XE, 1000).unwrap();
        assert_eq!((xe.id, xe.engines), (12, engines(&[("rcs", 28_257_900, 7_655_183_225), ("ccs", 40, 4000)])));
        let amd = read_client(AMD, 1000).unwrap();
        assert_eq!(
            (amd.id, amd.memory, amd.engines),
            (7, 2 * MB, engines(&[("gfx", 900, 1000), ("compute", 5, 4000)]))
        );
        for other in ["", "pos:\t0\nflags:\t02\n", "drm-driver:\tnvidia-drm\n", "drm-client-id:\tx\n"] {
            assert!(read_client(other, 1000).is_none(), "{other}");
        }
    }

    /// A count by the kernel, with how long each engine worked so far, in seconds.
    fn client(id: u64, at: u64, render: f64, video: f64) -> Client {
        let ns = |seconds: f64| (seconds * SECOND as f64) as u64;
        let text = format!(
            "drm-client-id:\t{id}\ndrm-engine-render:\t{} ns\ndrm-engine-video:\t{} ns\n",
            ns(render),
            ns(video)
        );
        read_client(&text, at * SECOND).unwrap()
    }
    fn rounded(load: &Load) -> (Option<f64>, Vec<(i32, f64)>) {
        let mut percents: Vec<_> = load.percents.iter().map(|(pid, percent)| (*pid, percent.round())).collect();
        percents.retain(|(_, percent)| *percent > 0.0);
        percents.sort_by_key(|(pid, _)| *pid);
        (load.percent.map(f64::round), percents)
    }

    #[test]
    fn a_program_uses_its_share_of_the_busiest_part_of_the_card() {
        let mut graphics = Graphics::default();
        let first = graphics.count(0, vec![(60, client(1, 10, 100.0, 0.0)), (61, client(2, 10, 5.0, 5.0))], None);
        assert_eq!(rounded(&first), (Some(0.0), vec![]), "one count says nothing yet");
        let next = vec![(60, client(1, 12, 100.6, 0.0)), (61, client(2, 12, 5.2, 5.5)), (61, client(3, 12, 9.0, 9.0))];
        assert_eq!(rounded(&graphics.count(0, next, None)), (Some(40.0), vec![(60, 30.0), (61, 10.0)]));
        // Now the part that plays video is the one that has the most to do.
        let next = vec![(60, client(1, 14, 100.6, 0.0)), (61, client(2, 14, 5.4, 6.5)), (61, client(3, 14, 9.0, 9.2))];
        assert_eq!(rounded(&graphics.count(0, next, None)), (Some(60.0), vec![(61, 60.0)]));
    }

    #[test]
    fn a_count_that_goes_back_is_not_a_spike_when_it_catches_up() {
        let mut graphics = Graphics::default();
        let mut percent =
            |at: u64, render: f64| rounded(&graphics.count(0, vec![(60, client(1, at, render, 0.0))], None)).0.unwrap();
        let all = [(10, 5.0), (12, 6.0), (14, 1.0), (16, 6.0), (18, 6.5)].map(|(at, render)| percent(at, render));
        assert_eq!(all, [0.0, 50.0, 0.0, 0.0, 25.0], "the kernel asks to keep the larger one");
    }

    #[test]
    fn a_card_that_counts_for_everybody_knows_better() {
        let mut graphics = Graphics::default();
        let mut count = |at: u64, render: f64, busy: Option<f64>| {
            rounded(&graphics.count(0, vec![(60, client(1, at, render, 0.0))], busy))
        };
        count(10, 0.0, Some(7.0));
        assert_eq!(count(12, 0.4, Some(80.0)), (Some(80.0), vec![(60, 20.0)]), "a game of somebody else");
        assert_eq!(count(14, 1.4, Some(30.0)), (Some(50.0), vec![(60, 50.0)]), "it leaves the video part out");
        assert_eq!(rounded(&graphics.count(1, vec![], Some(3.0))), (Some(3.0), vec![]));
        assert_eq!(
            rounded(&graphics.count(1, vec![], None)),
            (None, vec![]),
            "nobody to be seen is not the same as idle"
        );
    }

    #[test]
    fn a_file_that_goes_from_hand_to_hand_counts_once_for_the_last_one() {
        // `systemd-logind` opens the card and hands it to the desktop.
        let clients = [((300, 70), client(1, 10, 1.0, 0.0)), ((100, 20), client(1, 10, 1.0, 0.0))];
        let backwards = clients.iter().rev().cloned().collect::<Vec<_>>();
        for clients in [clients.to_vec(), backwards] {
            let held: Vec<(i32, u64)> = holders(clients).into_iter().map(|(pid, client)| (pid, client.id)).collect();
            assert_eq!(held, [(70, 1)]);
        }
    }

    #[test]
    fn the_busiest_card_gives_the_use_and_the_fullest_one_the_memory() {
        let load = |percent: Option<f64>, memory: Option<(u64, u64)>, pid: i32| Load {
            percent,
            memory,
            temp: (pid != 60).then_some(f64::from(pid)),
            percents: HashMap::from([(pid, 5.0)]),
            memories: HashMap::from([(pid, 9)]),
        };
        let both =
            sum_up(vec![load(Some(13.0), None, 60), load(Some(2.0), Some((3, 8)), 61), load(None, Some((5, 100)), 62)]);
        assert_eq!((both.percent, both.memory), (Some(13.0), Some((3, 8))));
        assert_eq!((both.percents, both.memories), (HashMap::from([(60, 5.0)]), HashMap::from([(61, 9)])));
        assert_eq!(both.temp, Some(62.0), "the hottest of those that say it");
        assert_eq!(sum_up(vec![]), Load::default());
    }

    /// Folders and files as in `/sys/class/drm`, for one card.
    fn sys(test: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("telltop-gpu-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("pci/power")).unwrap();
        for node in ["card1", "renderD128", "card1-DP-1"] {
            fs::create_dir_all(root.join("drm").join(node)).unwrap();
        }
        symlink("../../pci", root.join("drm/card1/device")).unwrap();
        symlink("../../pci", root.join("drm/renderD128/device")).unwrap();
        symlink("../card1", root.join("drm/card1-DP-1/device")).unwrap();
        fs::write(root.join("drm/version"), "drm 1.1.0 20060810").unwrap();
        for (file, text) in files {
            let file = root.join("pci").join(file);
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, text).unwrap();
        }
        root
    }

    #[test]
    fn a_card_is_found_with_the_names_of_its_files() {
        let root = sys("found", &[]);
        let cards = cards(&root.join("drm"));
        assert_eq!(cards.len(), 1, "{cards:?}");
        assert_eq!(cards[0].nodes, ["card1", "renderD128"]);
        fs::remove_dir_all(root).unwrap();
        assert!(super::cards(Path::new("/there/is/none")).is_empty());
    }

    #[test]
    fn an_amd_card_says_how_busy_and_how_full_it_is() {
        let numbers = [("gpu_busy_percent", "37\n"), ("mem_info_vram_used", "300\n"), ("mem_info_vram_total", "800\n")];
        let look = |test: &str, more: &[(&str, &str)]| {
            let root = sys(test, &[&numbers[..], more].concat());
            let mut graphics = Graphics { cards: cards(&root.join("drm")), ..Default::default() };
            let load = graphics.look([].into_iter());
            fs::remove_dir_all(root).unwrap();
            (load.percent, load.memory)
        };
        let own = ("mem_info_vram_vendor", "samsung\n");
        assert_eq!(look("amd", &[own, ("power/runtime_status", "active\n")]), (Some(37.0), Some((300, 800))));
        assert_eq!(look("no-power-management", &[own]), (Some(37.0), Some((300, 800))));
        assert_eq!(look("integrated", &[]), (Some(37.0), None), "that is a piece of the RAM");
        assert_eq!(look("asleep", &[own, ("power/runtime_status", "suspended\n")]), (Some(0.0), Some((0, 800))));
        assert_eq!(look("no-numbers", &[("gpu_busy_percent", ""), ("mem_info_vram_total", "")]), (None, None));
    }

    #[test]
    fn a_card_with_a_thermometer_says_how_hot_it_is() {
        let look = |test: &str, files: &[(&str, &str)]| {
            let root = sys(test, files);
            let mut graphics = Graphics { cards: cards(&root.join("drm")), ..Default::default() };
            let temp = graphics.look([].into_iter()).temp;
            fs::remove_dir_all(root).unwrap();
            temp
        };
        let (edge, inside) = (("hwmon/hwmon3/temp1_input", "46000\n"), ("hwmon/hwmon3/temp2_input", "51000\n"));
        assert_eq!(look("warm", &[edge, inside]), Some(46.0), "the first one is the card itself");
        assert_eq!(look("asleep-and-warm", &[edge, ("power/runtime_status", "suspended\n")]), None);
        assert_eq!(look("only-fans", &[("hwmon/hwmon3/fan1_input", "900\n")]), None);
        assert_eq!(look("no-thermometer", &[]), None);
    }

    #[test]
    fn a_card_that_may_sleep_is_not_kept_awake() {
        let warm = ("hwmon/hwmon3/temp1_input", "46000\n");
        let root = sys("may-sleep", &[("gpu_busy_percent", "37\n"), ("power/control", "auto\n"), warm]);
        let mut graphics = Graphics { cards: cards(&root.join("drm")), ..Default::default() };
        let mut look = |busy: &str| {
            fs::write(root.join("pci/gpu_busy_percent"), busy).unwrap();
            fs::write(root.join("pci/hwmon/hwmon3/temp1_input"), busy.replace('\n', "000\n")).unwrap();
            let load = graphics.look([].into_iter());
            assert_eq!(load.temp, load.percent, "both are asked together");
            load.percent
        };
        assert_eq!((look("37\n"), look("90\n")), (Some(37.0), Some(37.0)), "each question keeps it awake for a while");
        fs::write(root.join("pci/power/control"), "on\n").unwrap();
        assert_eq!(look("90\n"), Some(90.0));
        fs::write(root.join("pci/power/control"), "auto\n").unwrap();
        assert_eq!(look("20\n"), Some(90.0));
        graphics.cards[0].said = Instant::now().checked_sub(LET_SLEEP).map(|asked| (asked, [Some(90.0); 2]));
        assert_eq!(graphics.look([].into_iter()).percent, Some(20.0));
        fs::remove_dir_all(root).unwrap();
    }

    const PROGRAMS: &str = "\
# gpu         pid   type     sm    mem    enc    dec    jpg    ofa     fb   ccpm    command \n\
# Idx           #    C/G      %      %      %      %      %      %     MB     MB    name    \n\
    0       4066     G      -      -      -      -      -      -      4      0    Xorg           \n\
    0       7000     C     41     12      -      -      -      -    980      0    python3        \n\
    1          -     -      -      -      -      -      -      -      -      -    -              \n";

    /// Two cards, and a command that answers with these files and writes down what it was asked.
    fn two_cards(test: &str, cards: &str, programs: &str) -> (PathBuf, Nvidia) {
        let root = std::env::temp_dir().join(format!("telltop-nvidia-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        for card in ["0000:01:00.0/power", "0000:02:00.0/power", "module"] {
            fs::create_dir_all(root.join(card)).unwrap();
        }
        let script = "cd \"$(dirname \"$0\")\"; echo $1 >> asked; case $1 in pmon) cat programs;; *) cat cards;; esac";
        for (file, text) in [("command", script), ("cards", cards), ("programs", programs)] {
            fs::write(root.join(file), text).unwrap();
        }
        let command = vec!["sh".to_string(), root.join("command").to_string_lossy().into_owned()];
        let nvidia = Nvidia { command, ..Nvidia::new(&root) };
        assert_eq!(nvidia.cards.len(), 2);
        (root, nvidia)
    }
    fn asked(root: &Path) -> usize {
        fs::read_to_string(root.join("asked")).map_or(0, |asked| asked.lines().count())
    }
    /// As if the last question had been long ago.
    fn later(nvidia: &mut Nvidia) -> Vec<Load> {
        nvidia.asked = Instant::now().checked_sub(LET_SLEEP);
        nvidia.look()
    }

    #[test]
    fn an_nvidia_card_says_how_busy_it_is_and_with_whom() {
        let (root, mut nvidia) = two_cards("busy", "47, 1024, 6141, 50\n[N/A], 2, 8192, [N/A]\n", PROGRAMS);
        let loads = nvidia.look();
        assert_eq!(loads.len(), 2);
        assert_eq!((loads[0].percent, loads[0].memory), (Some(47.0), Some((1024 * MB, 6141 * MB))));
        assert_eq!(loads[0].percents, HashMap::from([(4066, 0.0), (7000, 41.0)]));
        assert_eq!(loads[0].memories, HashMap::from([(4066, 4 * MB), (7000, 980 * MB)]));
        assert_eq!((loads[1].percent, loads[1].memory), (None, Some((2 * MB, 8192 * MB))), "it does not say the use");
        assert_eq!((loads[0].temp, loads[1].temp), (Some(50.0), None));
        assert_eq!((nvidia.look(), asked(&root)), (loads, 2), "the same for the next 10 s");
        fs::write(root.join("cards"), "0, 1020, 6141\n0, 2, 8192\n").unwrap();
        let loads = later(&mut nvidia);
        assert_eq!((loads[0].percent, loads[0].percents.len()), (Some(0.0), 0));
        assert_eq!((loads[0].memories[&7000], asked(&root)), (980 * MB, 3), "who has the memory is still the same");
        fs::write(root.join("cards"), "0, 956, 6141\n0, 2, 8192\n").unwrap();
        later(&mut nvidia);
        assert_eq!(asked(&root), 5, "somebody gave some of it back");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn an_nvidia_card_that_sleeps_is_left_alone() {
        let (root, mut nvidia) = two_cards("asleep", "47, 1024, 6141, 50\n0, 2, 8192, 41\n", PROGRAMS);
        let sleep = |state: &str| {
            for card in ["0000:01:00.0", "0000:02:00.0"] {
                fs::write(root.join(card).join("power/runtime_status"), state).unwrap();
            }
        };
        sleep("suspended\n");
        let idle = |memory| Load { percent: Some(0.0), memory, ..Load::default() };
        assert_eq!((later(&mut nvidia), asked(&root)), (vec![idle(None)], 0));
        sleep("active\n");
        assert_eq!((later(&mut nvidia)[0].percent, asked(&root)), (Some(47.0), 2));
        sleep("suspended\n");
        let loads = later(&mut nvidia);
        assert_eq!((loads, asked(&root)), (vec![idle(Some((0, 6141 * MB))), idle(Some((0, 8192 * MB)))], 2));
        fs::write(root.join("cards"), "0, 1024, 6141\n0, 2, 8192\n").unwrap();
        fs::write(root.join("0000:02:00.0/power/runtime_status"), "active\n").unwrap();
        assert_eq!(later(&mut nvidia)[0].memories[&7000], 980 * MB, "somebody new may have the same amount");
        assert_eq!(asked(&root), 4, "one of them is awake");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_command_that_does_not_work_is_not_tried_again() {
        for (test, cards) in [("nothing", ""), ("message", "No devices were found\n")] {
            let (root, mut nvidia) = two_cards(test, cards, PROGRAMS);
            assert_eq!((nvidia.look(), later(&mut nvidia), asked(&root)), (vec![], vec![], 1), "{test}");
            fs::remove_dir_all(root).unwrap();
        }
        let (root, mut nvidia) = two_cards("fails", "47, 1024, 6141\n", PROGRAMS);
        fs::remove_file(root.join("cards")).unwrap();
        assert_eq!((nvidia.look(), later(&mut nvidia), asked(&root)), (vec![], vec![], 1));
        fs::remove_dir_all(root).unwrap();
        // The other question, which some cards do not support, is given up alone.
        let (root, mut nvidia) = two_cards("no-programs", "47, 1024, 6141\n", "");
        fs::remove_file(root.join("programs")).unwrap();
        assert_eq!((nvidia.look()[0].percent, asked(&root)), (Some(47.0), 2));
        assert_eq!((later(&mut nvidia)[0].percent, asked(&root)), (Some(47.0), 3));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_card_that_was_not_asked_yet_is_already_there() {
        let (root, nvidia) = two_cards("not-yet", "47, 1024, 6141\n0, 2, 8192\n", PROGRAMS);
        let mut graphics = Graphics { nvidia, ..Default::default() };
        assert_eq!(
            (graphics.look([].into_iter()).percent, asked(&root)),
            (Some(0.0), 0),
            "the screen has a place for it"
        );
        graphics.start = Instant::now().checked_sub(Duration::from_secs(1)).unwrap();
        assert_eq!(graphics.look([].into_iter()).percent, Some(47.0));
        fs::remove_dir_all(root).unwrap();
        assert_eq!(Graphics::default().look([].into_iter()).percent, None, "there is none");
    }

    #[test]
    fn without_a_card_by_nvidia_nothing_is_asked() {
        let mut nvidia = Nvidia::new(Path::new("/there/is/none"));
        nvidia.command = vec!["false".into()];
        assert_eq!((nvidia.look(), nvidia.asked), (vec![], None));
    }

    #[test]
    fn a_process_without_a_card_has_no_files_of_one() {
        let graphics = Graphics::new();
        for pid in [std::process::id() as i32, i32::MAX] {
            assert_eq!(graphics.files(&Proc { pid, ..Default::default() }), []);
        }
    }
}
