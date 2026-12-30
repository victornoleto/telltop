//! Reads the state of the machine from `/proc`, `/sys` and cgroups.

use crate::disk::{self, Activity, Who};
use crate::gpu::{Graphics, Opening};
use crate::group::{Cgroups, Proc, Uses, container_id, system_service};
use crate::sensors::{Battery, Sensors};
use crate::sockets::Traffic;
use procfs::net::{DeviceStatus, dev_status};
use procfs::process::Stat;
use procfs::{Current, CurrentSI, DiskStat, FromRead};
use rustix::fs::{Mode, OFlags};
use rustix::termios::{LocalModes, tcgetattr};
use rustix::time::{ClockId, clock_gettime};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::Read;
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::{Duration, Instant};

/// Command line, executable, folder and cgroup rarely change, so each process is asked again once every this many samples.
const FACTS_ROTATION: u64 = 30;
/// A new process may still call exec or be moved to its own cgroup, so it is asked every time for this many samples.
const YOUNG: u64 = 3;
const CGROUP_ROTATION: u64 = 5;
/// A program that is doing something may open a graphics card at any moment, so it is asked more often.
const BUSY_ROTATION: u64 = 5;
/// Time spent per sample on measuring memory again. The kernel walks every page of a process to answer, which for a
/// whole desktop takes over 100 ms.
const MEMORY_BUDGET: Duration = Duration::from_millis(2);
const CPU_SMOOTHING_SECS: f64 = 5.0;
/// Next to nothing for this long means that it is over, and not a pause: the kernel writes to a disk every 5 s.
const OVER_SECS: f64 = 6.0;

#[derive(Debug, Clone, Default)]
pub struct Snapshot {
    pub procs: Vec<Proc>,
    pub cgroups: Cgroups,
    /// 0 to 100.
    pub cpu: f64,
    pub cores: Vec<f64>,
    pub temp: Option<f64>,
    pub mem_total: u64,
    pub mem_used: u64,
    pub swap_total: u64,
    pub swap_used: u64,
    pub disks: Vec<Disk>,
    /// Bytes per second since the last reading.
    pub disk_read: f64,
    pub disk_write: f64,
    pub net_in: f64,
    pub net_out: f64,
    /// Both ways together, averaged like the CPU. This is what the use of a program is compared with.
    pub disk: f64,
    pub net: f64,
    /// Percent of the busiest graphics card. Nothing without one that says it.
    pub gpu: Option<f64>,
    /// Bytes in use and in total of the fullest graphics card with its own memory.
    pub gpu_mem: Option<(u64, u64)>,
    /// Of the hottest graphics card. Nothing while it sleeps, or without a thermometer.
    pub gpu_temp: Option<f64>,
    /// Of the hottest disk that does not turn.
    pub disk_temp: Option<f64>,
    /// While the machine runs on it.
    pub battery: Option<Battery>,
    /// Share of the time in which some task waited for the resource, 0 to 100. The worse of the last 10 s and the last
    /// minute, so that a problem shows at once and does not come and go.
    pub cpu_pressure: f32,
    pub mem_pressure: f32,
    pub io_pressure: f32,
    /// Share of the time in which the processor ran slower to cool down, 0 to 100, averaged like the CPU.
    pub heat: f64,
}

impl Snapshot {
    /// Programs wait for it a quarter of the time.
    pub fn disk_is_slow(&self) -> bool {
        self.io_pressure >= 25.0
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Disk {
    pub mount: String,
    pub total: u64,
    pub used: u64,
}

#[derive(Default)]
struct Known {
    proc: Proc,
    ticks: u64,
    /// False until one full interval has been observed.
    has_cpu: bool,
    memory: Measured,
    /// Resident pages now.
    rss: u64,
    /// Where it has a graphics card open.
    graphics: Vec<Opening>,
    first_seen: u64,
    seen: u64,
}

/// Memory of a process, as last measured.
#[derive(Debug, Clone, Copy, Default)]
struct Measured {
    ram: u64,
    swap: u64,
    /// Shared memory that is not in `ram`, because the kernel does not say how much of it is the share of this process.
    shared: u64,
    /// Resident pages at that moment.
    rss: u64,
    /// Sample in which it was taken, 0 for never.
    at: u64,
}

impl Measured {
    /// What a process gains or loses is almost always its own memory, so the change in resident size, which is free to
    /// read, keeps the measure current.
    fn now(&self, rss: u64) -> u64 {
        let page = procfs::page_size();
        let ram = (self.ram + rss.saturating_sub(self.rss) * page).saturating_sub(self.rss.saturating_sub(rss) * page);
        ram + self.swap
    }
    /// Changed enough for the estimate to deserve a check.
    fn is_off(&self, rss: u64) -> bool {
        rss.abs_diff(self.rss) > self.rss / 10
    }
}

pub struct Collector {
    known: HashMap<(i32, u64), Known>,
    cgroups: Cgroups,
    sample: u64,
    last: Option<Instant>,
    cores: Vec<(u64, u64)>,
    disk: Flow,
    activity: Activity,
    net: Flow,
    traffic: Traffic,
    graphics: Graphics,
    sensors: Sensors,
    home: String,
}

/// The bytes that came in and went out so far, of the disks or of the network.
#[derive(Default)]
struct Flow {
    bytes: (u64, u64),
    average: Option<(f64, f64)>,
    /// Seconds with next to nothing, compared with the average.
    quiet: f64,
}

/// Bytes per second, in and out.
#[derive(Debug, Default, PartialEq)]
struct Speed {
    now: (f64, f64),
    /// Like the CPU.
    average: (f64, f64),
}

impl Flow {
    fn next(&mut self, now: (u64, u64), elapsed: Option<f64>) -> Speed {
        let before = std::mem::replace(&mut self.bytes, now);
        // The first reading has nothing to be compared with.
        let Some(elapsed) = elapsed else { return Speed::default() };
        let speed = |before: u64, now: u64| now.saturating_sub(before) as f64 / elapsed.max(0.001);
        let now = (speed(before.0, now.0), speed(before.1, now.1));
        let average = |before: (f64, f64)| (smooth(before.0, now.0, elapsed), smooth(before.1, now.1, elapsed));
        let mut average = self.average.map_or(now, average);
        self.quiet = if now.0 + now.1 < (average.0 + average.1) / 10.0 { self.quiet + elapsed } else { 0.0 };
        if self.quiet >= OVER_SECS {
            average = now;
        }
        self.average = Some(average);
        Speed { now, average }
    }
}

impl Collector {
    pub fn new() -> Self {
        Self {
            known: HashMap::new(),
            cgroups: Cgroups::default(),
            sample: 0,
            last: None,
            cores: Vec::new(),
            disk: Flow::default(),
            activity: Activity::default(),
            net: Flow::default(),
            traffic: Traffic::default(),
            graphics: Graphics::new(),
            sensors: Sensors::new(Path::new("/sys")),
            home: std::env::var("HOME").unwrap_or_default(),
        }
    }

    pub fn sample(&mut self) -> Snapshot {
        let elapsed = self.last.map(|last| last.elapsed().as_secs_f64());
        self.last = Some(Instant::now());
        self.sample += 1;

        let (temp, heat) = (self.sensors.cpu(), self.sensors.heat(elapsed));
        let (disk_temp, battery) = self.sensors.disk_and_battery();
        let mut snapshot = Snapshot { temp, disk_temp, battery, heat, disks: disks(), ..Default::default() };
        self.read_cpu(&mut snapshot);
        let disks = whole_disks(procfs::diskstats().unwrap_or_default());
        let disk = self.disk.next(disk_bytes(&disks), elapsed);
        (snapshot.disk_read, snapshot.disk_write) = disk.now;
        snapshot.disk = disk.average.0 + disk.average.1;
        let net = self.net.next(network_bytes(), elapsed);
        (snapshot.net_in, snapshot.net_out) = net.now;
        snapshot.net = net.average.0 + net.average.1;
        // Absent on kernels built without pressure information.
        let waited = |some: procfs::PressureRecord| some.avg10.max(some.avg60);
        snapshot.cpu_pressure = procfs::CpuPressure::current().map_or(0.0, |p| waited(p.some));
        snapshot.mem_pressure = procfs::MemoryPressure::current().map_or(0.0, |p| waited(p.some));
        snapshot.io_pressure = procfs::IoPressure::current().map_or(0.0, |p| waited(p.some));
        self.read_procs(elapsed, snapshot.cores.len().max(1));
        self.read_cgroups();
        self.traffic.follow(snapshot.net, || {
            let (received, sent) = network_bytes();
            received + sent
        });
        if self.activity.is_due(snapshot.disk, snapshot.disk_is_slow()) {
            let numbers: Vec<String> = disks.iter().map(|disk| format!("{}:{}", disk.major, disk.minor)).collect();
            let count = disk::count_all(self.known.values().map(|k| &k.proc), self.cgroups.mem.keys(), &numbers);
            self.activity.add(count, disk.average.into(), elapsed.unwrap_or(0.0));
        }
        let load = self.graphics.look(self.known.values().flat_map(|k| &k.graphics));
        (snapshot.gpu, snapshot.gpu_mem, snapshot.gpu_temp) = (load.percent, load.memory, load.temp);
        for Known { proc, .. } in self.known.values_mut() {
            let who = Who::Process(proc.pid, proc.start);
            let (before, gpu) = (proc.uses.gpu, load.percents.get(&proc.pid).copied().unwrap_or(0.0));
            proc.uses = Uses {
                net: self.traffic.by_process.get(&proc.pid).copied().unwrap_or(0.0),
                disk: self.activity.speeds.get(&who).copied().unwrap_or(0.0),
                gpu: if before < 0.5 { gpu } else { smooth(before, gpu, elapsed.unwrap_or(0.0)) },
                gpu_mem: load.memories.get(&proc.pid).copied().unwrap_or(0),
            };
        }
        self.cgroups.net.clone_from(&self.traffic.by_cgroup);
        self.cgroups.disk = self.activity.by_cgroup();
        snapshot.procs = self.known.values().map(|k| k.proc.clone()).collect();
        snapshot.procs.sort_unstable_by_key(|p| p.pid);
        snapshot.cgroups = self.cgroups.clone();

        if let Ok(mem) = procfs::Meminfo::current() {
            snapshot.mem_total = mem.mem_total;
            snapshot.mem_used = mem.mem_total.saturating_sub(mem.mem_available.unwrap_or(mem.mem_free));
            snapshot.swap_total = mem.swap_total;
            snapshot.swap_used = mem.swap_total.saturating_sub(mem.swap_free);
            // The kernel is not a process, so its memory goes to the parent of its threads.
            if let Some(kthreadd) = snapshot.procs.iter_mut().find(|p| p.pid == 2 && p.comm == "kthreadd") {
                kthreadd.mem = kernel_memory(&mem);
            }
        }
        snapshot
    }

    fn read_procs(&mut self, elapsed: Option<f64>, cores: usize) {
        let Ok(all) = fs::read_dir("/proc") else { return };
        let hz = procfs::ticks_per_second() as f64;
        // In an LXC container `/proc/uptime` counts from the start of the container, and the start of a process does not.
        let uptime = clock_gettime(ClockId::Boottime).tv_sec as f64;
        for pid in all.flatten().filter_map(|entry| entry.file_name().to_str()?.parse::<i32>().ok()) {
            // A process may exit between the listing and any read below: skip it, it is gone.
            let Some(stat) = read_stat(pid) else { continue };
            // Already ended, only waiting for its parent to notice.
            if stat.state == 'Z' || stat.state == 'X' {
                continue;
            }
            let ticks = stat.utime + stat.stime;
            let key = (pid, stat.starttime);
            let turn = (pid as u64 + self.sample).is_multiple_of(FACTS_ROTATION);
            let known = self.known.entry(key).or_insert_with(|| Known {
                proc: Proc { pid, start: stat.starttime, uid: owner(pid), ..Default::default() },
                // Seen at start-up: its past CPU time is not recent use.
                ticks: if elapsed.is_none() { ticks } else { 0 },
                has_cpu: false,
                memory: Measured::default(),
                rss: 0,
                graphics: Vec::new(),
                first_seen: self.sample,
                seen: 0,
            });
            known.seen = self.sample;
            known.rss = stat.rss;
            let proc = &mut known.proc;

            // A process that calls exec keeps its PID and start time but becomes another program.
            let ask = turn || proc.comm != stat.comm || self.sample - known.first_seen < YOUNG;
            if ask || proc.cpu >= 1.0 && (pid as u64 + self.sample).is_multiple_of(BUSY_ROTATION) {
                known.graphics = self.graphics.files(proc);
            }
            if ask {
                proc.args = read_args(pid);
                // The kernel only shows these two for the user's own processes.
                let link =
                    |name| Some(fs::read_link(format!("/proc/{pid}/{name}")).ok()?.to_string_lossy().into_owned());
                proc.exe = link("exe");
                proc.cwd = link("cwd").map(|folder| short_path(&folder, &self.home));
                proc.cgroup = read_cgroup(pid);
            }
            proc.ppid = stat.ppid;
            proc.tty = stat.tty_nr;
            // Below zero for one that has just started, and then this gives 0.
            proc.age = (uptime - stat.starttime as f64 / hz) as u64;
            proc.unused = quiet_for(pid, &stat).map(|ago| ago.min(proc.age));
            proc.comm = stat.comm;
            if let Some(elapsed) = elapsed {
                let used = ticks.saturating_sub(known.ticks) as f64 / hz;
                let now = 100.0 * used / (elapsed.max(0.001) * cores as f64);
                proc.cpu = if known.has_cpu { smooth(proc.cpu, now, elapsed) } else { now };
                known.has_cpu = true;
            }
            known.ticks = ticks;
        }
        let sample = self.sample;
        self.known.retain(|_, k| k.seen == sample);
        self.measure_memory();
    }

    /// New processes always, then those whose size changed, then the oldest measures, while time lasts.
    fn measure_memory(&mut self) {
        let start = Instant::now();
        let mut queue: Vec<&mut Known> = self.known.values_mut().collect();
        queue.sort_unstable_by_key(|k| (k.memory.at != 0, !k.memory.is_off(k.rss), k.memory.at));
        for known in queue {
            if known.memory.at == 0 || start.elapsed() < MEMORY_BUDGET {
                known.memory = Measured { rss: known.rss, at: self.sample, ..read_memory(known.proc.pid) };
            }
            known.proc.mem = known.memory.now(known.rss);
            known.proc.swap = known.memory.swap;
        }
        share(self.known.values_mut());
    }

    fn read_cgroups(&mut self) {
        let owned: HashSet<&str> = self
            .known
            .values()
            .map(|k| k.proc.cgroup.as_str())
            .filter(|cgroup| container_id(cgroup).is_some() || system_service(cgroup).is_some())
            .collect();
        self.cgroups.mem.retain(|cgroup, _| owned.contains(cgroup.as_str()));
        for (i, cgroup) in owned.into_iter().enumerate() {
            let turn = (i as u64 + self.sample).is_multiple_of(CGROUP_ROTATION);
            let read = |file: &str| fs::read_to_string(format!("/sys/fs/cgroup{cgroup}/{file}"));
            if (turn || !self.cgroups.mem.contains_key(cgroup))
                && let Ok(stat) = read("memory.stat")
            {
                // Absent when the system does not account for swap.
                let swap = read("memory.swap.current").ok().and_then(|bytes| bytes.trim().parse().ok()).unwrap_or(0);
                self.cgroups.mem.insert(cgroup.to_string(), (cgroup_memory(&stat), swap));
            }
        }
    }

    fn read_cpu(&mut self, snapshot: &mut Snapshot) {
        let Ok(stats) = procfs::KernelStats::current() else { return };
        let now: Vec<(u64, u64)> = stats
            .cpu_time
            .iter()
            .map(|c| {
                let idle = c.idle + c.iowait.unwrap_or(0);
                let busy =
                    c.user + c.nice + c.system + c.irq.unwrap_or(0) + c.softirq.unwrap_or(0) + c.steal.unwrap_or(0);
                (busy, busy + idle)
            })
            .collect();
        snapshot.cores = busy_percent(&self.cores, &now);
        snapshot.cpu = snapshot.cores.iter().sum::<f64>() / snapshot.cores.len().max(1) as f64;
        self.cores = now;
    }
}

/// Partitions and device-mapper volumes would count the same bytes again.
fn whole_disks(mut all: Vec<DiskStat>) -> Vec<DiskStat> {
    all.retain(|DiskStat { name, .. }| {
        !["loop", "ram", "zram", "dm-", "md", "sr"].iter().any(|p| name.starts_with(p))
            && fs::exists(format!("/sys/block/{name}")).unwrap_or(false)
    });
    all
}

/// Bytes read and written.
fn disk_bytes(disks: &[DiskStat]) -> (u64, u64) {
    disks.iter().fold((0, 0), |(r, w), d| (r + d.sectors_read * 512, w + d.sectors_written * 512))
}

fn network_bytes() -> (u64, u64) {
    let real = |name: &str| fs::exists(format!("/sys/class/net/{name}/device")).unwrap_or(false);
    card_bytes(&dev_status().unwrap_or_default(), real)
}

/// Bytes received and sent by the network cards. What goes through a bridge or a tunnel either stays on this machine or
/// goes through a card as well. A container has no card, only a virtual one that leads outside.
fn card_bytes(all: &HashMap<String, DeviceStatus>, real: impl Fn(&str) -> bool) -> (u64, u64) {
    let sum = |wanted: &dyn Fn(&str) -> bool| {
        let wanted = all.values().filter(|card| wanted(&card.name));
        wanted.fold((0, 0), |(r, s), card| (r + card.recv_bytes, s + card.sent_bytes))
    };
    if all.keys().any(|name| real(name)) { sum(&real) } else { sum(&|name| name != "lo") }
}

/// Exponential average that forgets at the same pace whatever the sampling interval.
pub fn smooth(before: f64, now: f64, elapsed: f64) -> f64 {
    let weight = 1.0 - (-elapsed / CPU_SMOOTHING_SECS).exp();
    before + weight * (now - before)
}

fn busy_percent(before: &[(u64, u64)], now: &[(u64, u64)]) -> Vec<f64> {
    now.iter()
        .enumerate()
        .map(|(i, (busy, total))| {
            // No earlier reading (start-up, or a core that came online): report idle instead of the average since boot.
            let Some((busy0, total0)) = before.get(i) else { return 0.0 };
            let total = total.saturating_sub(*total0);
            if total == 0 { 0.0 } else { (100.0 * busy.saturating_sub(*busy0) as f64 / total as f64).min(100.0) }
        })
        .collect()
}

/// This runs for every process in every sample, so it is one open and one read. `fs::read` and `procfs::Process` need
/// twice as many calls.
fn read_stat(pid: i32) -> Option<Stat> {
    // Far more than the 52 numbers and the 16 characters of the name can take.
    let mut buffer = [0; 2048];
    let n = File::open(format!("/proc/{pid}/stat")).ok()?.read(&mut buffer).ok()?;
    Stat::from_read(&buffer[..n]).ok()
}

/// Seconds since anything was typed or shown in the terminal of a program that waits for keys there. Nothing for a server,
/// a tunnel or a window that was started in a terminal: people use those without a single key.
fn quiet_for(pid: i32, stat: &Stat) -> Option<u64> {
    // The major number of the pseudo terminals. The other one is their name.
    let (136, terminal) = stat.tty_nr() else { return None };
    // Keys only get to the programs in front.
    if stat.pgrp != stat.tpgid {
        return None;
    }
    // The way through its own root finds the right one also in a sandbox, which has terminals of its own with the same
    // numbers.
    let terminal = format!("/proc/{pid}/root/dev/pts/{terminal}");
    let flags = OFlags::RDONLY | OFlags::NOCTTY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    let terminal = File::from(rustix::fs::open(terminal, flags, Mode::empty()).ok()?);
    if tcgetattr(&terminal).ok()?.local_modes.contains(LocalModes::ICANON) {
        return None;
    }
    let times = terminal.metadata().ok()?;
    let last = times.accessed().ok()?.max(times.modified().ok()?);
    Some(last.elapsed().map_or(0, |ago| ago.as_secs()))
}

/// A process that already ended counts as root's: the safe side, because telltop never signals those.
fn owner(pid: i32) -> u32 {
    fs::metadata(format!("/proc/{pid}")).map_or(0, |m| m.uid())
}

fn read_args(pid: i32) -> Vec<String> {
    let bytes = fs::read(format!("/proc/{pid}/cmdline")).unwrap_or_default();
    let args = bytes.split(|b| *b == 0).map(|arg| String::from_utf8_lossy(arg).into_owned());
    let mut args: Vec<String> = args.collect();
    // The list ends with a separator.
    if args.last().is_some_and(String::is_empty) {
        args.pop();
    }
    args
}

/// The home folder as `~`, the way a shell shows it.
fn short_path(path: &str, home: &str) -> String {
    match path.strip_prefix(home) {
        Some(rest) if !home.is_empty() && (rest.is_empty() || rest.starts_with('/')) => format!("~{rest}"),
        _ => path.into(),
    }
}

fn read_cgroup(pid: i32) -> String {
    let text = fs::read_to_string(format!("/proc/{pid}/cgroup")).unwrap_or_default();
    text.lines().find_map(|line| line.strip_prefix("0::")).unwrap_or("").to_string()
}

/// The kernel only shows PSS for the user's own processes, and not for those that lock themselves in, as the tabs of a
/// browser do.
fn read_memory(pid: i32) -> Measured {
    let rollup = fs::read_to_string(format!("/proc/{pid}/smaps_rollup")).unwrap_or_default();
    if let Some((ram, swap)) = rollup_memory(&rollup) {
        return Measured { ram, swap, ..Default::default() };
    }
    let Ok(status) = procfs::process::Process::new(pid).and_then(|p| p.status()) else { return Measured::default() };
    let kb = |field: Option<u64>| field.unwrap_or(0) * 1024;
    Measured { ram: kb(status.rssanon), swap: kb(status.vmswap), shared: kb(status.rssshmem), ..Default::default() }
}

/// Counts the shared memory of the processes without PSS. Those of one program mostly share the same, so all of them
/// together get as much as the one with the most, each in proportion to what it has.
fn share<'a>(known: impl Iterator<Item = &'a mut Known>) {
    let mut known: Vec<&mut Known> = known.filter(|k| k.memory.shared > 0).collect();
    known.sort_unstable_by(|a, b| (&a.proc.cgroup, &a.proc.comm).cmp(&(&b.proc.cgroup, &b.proc.comm)));
    for same in known.chunk_by_mut(|a, b| a.proc.cgroup == b.proc.cgroup && a.proc.comm == b.proc.comm) {
        let all: u64 = same.iter().map(|k| k.memory.shared).sum();
        let most = same.iter().map(|k| k.memory.shared).max().unwrap_or(0);
        for k in same {
            k.proc.mem += (k.memory.shared as f64 * most as f64 / all as f64) as u64;
        }
    }
}

/// PSS splits shared memory fairly, in RAM and in swap. Read by hand, because the typed parser builds a map of every
/// field for these two numbers.
fn rollup_memory(rollup: &str) -> Option<(u64, u64)> {
    let bytes = |name: &str| {
        let kb = rollup.lines().find_map(|line| line.strip_prefix(name))?.split_whitespace().next()?;
        kb.parse::<u64>().ok().map(|kb| kb * 1024)
    };
    Some((bytes("Pss:")?, bytes("SwapPss:").unwrap_or(0)))
}

/// What the kernel holds for itself, without the caches that it gives back when a program needs the room.
fn kernel_memory(mem: &procfs::Meminfo) -> u64 {
    [mem.s_unreclaim, mem.kernel_stack, mem.page_tables, mem.secondary_page_tables, mem.per_cpu].iter().flatten().sum()
}

fn cgroup_memory(stat: &str) -> u64 {
    stat.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| matches!(*key, "anon" | "shmem"))
        .filter_map(|(_, value)| value.trim().parse::<u64>().ok())
        .sum()
}

fn disks() -> Vec<Disk> {
    // Local filesystems only: asking a network mount for its size can block for minutes.
    const LOCAL: [&str; 6] = ["ext4", "ext3", "xfs", "btrfs", "f2fs", "zfs"];
    let Ok(mounts) = procfs::mounts() else { return Vec::new() };
    let mut seen = HashSet::new();
    mounts
        .into_iter()
        .filter(|m| LOCAL.contains(&m.fs_vfstype.as_str()) && !m.fs_spec.starts_with("/dev/loop"))
        .filter(|m| !m.fs_file.starts_with("/boot") && seen.insert(m.fs_spec.clone()))
        .filter_map(|m| {
            let fs = rustix::fs::statvfs(&m.fs_file).ok()?;
            let total = fs.f_blocks * fs.f_frsize;
            Some(Disk { mount: m.fs_file, total, used: total - fs.f_bfree * fs.f_frsize })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use procfs::net::InterfaceDeviceStatus;
    use rustix::process::{Pid, Signal, kill_process};
    use std::process::{Command, Stdio};
    use std::time::Duration;

    #[test]
    fn core_use_is_the_change_between_two_readings() {
        assert_eq!(busy_percent(&[(100, 1000), (0, 500)], &[(150, 1100), (0, 500)]), [50.0, 0.0]);
        assert_eq!(busy_percent(&[], &[(900, 1000)]), [0.0], "first reading is not the average since boot");
        assert_eq!(busy_percent(&[(500, 1000)], &[(400, 1100)]), [0.0], "a counter that goes back is not a spike");
    }

    #[test]
    fn a_short_spike_is_softened_but_steady_use_gets_through() {
        assert!(smooth(0.0, 100.0, 2.0) < 40.0);
        let steady = (0..10).fold(0.0, |cpu, _| smooth(cpu, 100.0, 2.0));
        assert!(steady > 95.0);
        let (one_step, two_steps) = (smooth(0.0, 100.0, 2.0), smooth(smooth(0.0, 100.0, 1.0), 100.0, 1.0));
        assert!((one_step - two_steps).abs() < 1e-9, "same result whatever the interval");
    }

    #[test]
    fn a_speed_needs_two_readings_and_a_counter_that_goes_back_is_not_a_spike() {
        let mut flow = Flow::default();
        assert_eq!(flow.next((9000, 900), None), Speed::default(), "nothing to compare with");
        let first = flow.next((11_000, 1000), Some(2.0));
        assert_eq!(first, Speed { now: (1000.0, 50.0), average: (1000.0, 50.0) }, "the first one counts as it is");
        let still = flow.next((11_000, 1000), Some(2.0));
        assert_eq!(still.now, (0.0, 0.0));
        assert!(still.average.0 > 500.0 && still.average.0 < 900.0, "a pause does not end it at once: {still:?}");
        assert!(still.average.1 > 25.0 && still.average.1 < 45.0, "{still:?}");
        // A card that is unplugged takes its count with it.
        assert_eq!(flow.next((10, 1200), Some(2.0)).now.0, 0.0);
        assert_eq!(flow.next((2010, 1200), Some(2.0)).now.0, 1000.0);
    }

    #[test]
    fn what_has_stopped_is_soon_forgotten_and_what_comes_in_bursts_is_not() {
        let averages = |all: &[u64]| {
            let mut flow = Flow::default();
            flow.next((0, 0), None);
            all.iter().map(|now| flow.next((*now, 0), Some(2.0)).average.0.round()).collect::<Vec<_>>()
        };
        assert_eq!(averages(&[200, 200, 200, 200, 200]), [100.0, 67.0, 45.0, 0.0, 0.0], "a copy that ended");
        // The kernel writes what waits in memory every 5 s.
        let bursts = averages(&[500, 500, 1000, 1000, 1000, 1500, 1500, 2000, 2000, 2000, 2500]);
        assert!(bursts.iter().all(|average| *average > 60.0), "{bursts:?}");
    }

    #[test]
    fn only_what_goes_through_a_network_card_counts() {
        let all = "Inter-|   Receive    |  Transmit\n face |bytes packets errs|bytes packets errs\n\
                lo: 9000 1 0 0 0 0 0 0 9000 1 0 0 0 0 0 0\n\
             wlan0: 100 1 0 0 0 0 0 0 20 1 0 0 0 0 0 0\n\
            enx0c1: 300 1 0 0 0 0 0 0 40 1 0 0 0 0 0 0\n\
           docker0: 5000 1 0 0 0 0 0 0 6000 1 0 0 0 0 0 0\n";
        let all = InterfaceDeviceStatus::from_read(all.as_bytes()).unwrap().0;
        assert_eq!(card_bytes(&all, |name| ["wlan0", "enx0c1"].contains(&name)), (400, 60), "one or more at a time");
        assert_eq!(card_bytes(&all, |_| false), (5400, 6060), "a container only has virtual ones");
        assert_eq!(card_bytes(&HashMap::new(), |_| true), (0, 0));
    }

    #[test]
    fn cgroup_memory_leaves_the_page_cache_out() {
        assert_eq!(cgroup_memory("anon 1000\nfile 9000\nshmem 200\nanon_thp 5\n"), 1200);
        assert_eq!(cgroup_memory(""), 0);
    }

    #[test]
    fn the_kernel_counts_what_only_it_can_use() {
        let needed = "MemTotal: 9 kB\nMemFree: 9 kB\nBuffers: 9 kB\nCached: 9 kB\nSwapCached: 9 kB\nActive: 9 kB\n\
            Inactive: 9 kB\nSwapTotal: 9 kB\nSwapFree: 9 kB\nDirty: 9 kB\nWriteback: 9 kB\nMapped: 9 kB\nSlab: 9 kB\n\
            Committed_AS: 9 kB\nVmallocTotal: 9 kB\nVmallocUsed: 70 kB\nVmallocChunk: 0 kB\nSReclaimable: 9000 kB\n";
        let kernel = |text: &str| kernel_memory(&procfs::Meminfo::from_read(text.as_bytes()).unwrap());
        let own = "SUnreclaim: 500 kB\nKernelStack: 60 kB\nPageTables: 200 kB\nSecPageTables: 20 kB\nPercpu: 30 kB\n";
        assert_eq!(kernel(&format!("{needed}{own}")), 810 << 10, "caches are given back when a program needs them");
        assert_eq!(kernel(needed), 0, "an old kernel that does not say");
    }

    #[test]
    fn the_memory_of_the_kernel_is_with_the_parent_of_its_threads() {
        let snapshot = Collector::new().sample();
        // Inside a container, process 2 can be anything.
        if let Some(kthreadd) = snapshot.procs.iter().find(|p| p.pid == 2 && p.comm == "kthreadd") {
            assert!(kthreadd.mem > 10 << 20, "{}", kthreadd.mem);
        }
    }

    #[test]
    fn the_home_folder_is_a_tilde() {
        assert_eq!(short_path("/home/ana", "/home/ana"), "~");
        assert_eq!(short_path("/home/ana/work", "/home/ana"), "~/work");
        assert_eq!(short_path("/home/anabel/work", "/home/ana"), "/home/anabel/work");
        assert_eq!(short_path("/srv/x", ""), "/srv/x", "no HOME");
    }

    #[test]
    fn a_child_appears_with_its_facts_and_disappears_when_it_ends() {
        let mut collector = Collector::new();
        collector.sample();
        let mut child = Command::new("sleep").arg("30").current_dir("/usr").stdin(Stdio::null()).spawn().unwrap();
        std::thread::sleep(Duration::from_millis(100));
        let snapshot = collector.sample();
        let pid = child.id() as i32;
        let seen = snapshot.procs.iter().find(|p| p.pid == pid).expect("child is listed").clone();
        assert_eq!((seen.comm.as_str(), seen.ppid), ("sleep", std::process::id() as i32));
        assert_eq!(seen.args, ["sleep", "30"]);
        assert_eq!(seen.cwd.as_deref(), Some("/usr"));
        let first = snapshot.procs.iter().find(|p| p.pid == 1).expect("the first process is always there");
        assert!(seen.age < 5 && first.age > 5, "{} {}", seen.age, first.age);
        assert!(snapshot.procs.iter().all(|p| p.age <= first.age), "nothing is older than the first process");
        assert!(seen.mem > 0 && seen.mem < 10 << 20, "a sleep uses little memory: {}", seen.mem);

        child.kill().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert!(
            !collector.sample().procs.iter().any(|p| p.pid == pid),
            "an ended process waiting for its parent is not listed"
        );
        child.wait().unwrap();
    }

    #[test]
    fn only_a_program_that_waits_for_keys_can_be_unused() {
        // `script` opens a terminal, where nothing was typed or shown for five hours.
        let quiet = "touch -d '5 hours ago' $(tty)";
        let cases = [
            ("61", format!("stty -icanon; {quiet}; exec sleep 61")),
            ("62", format!("stty icanon; {quiet}; exec sleep 62")),
            ("63", format!("stty -icanon; {quiet}; set -m; sleep 63 & wait")),
            ("64", "stty -icanon; touch -a -d '5 hours ago' $(tty); exec sleep 64".into()),
            ("65", "stty -icanon; touch -m -d '5 hours ago' $(tty); exec sleep 65".into()),
        ];
        let mut terminals = cases.each_ref().map(|(_, inside)| {
            let mut script = Command::new("script");
            script.args(["-qc", inside, "/dev/null"]).stdin(Stdio::null()).stdout(Stdio::null()).spawn().unwrap()
        });
        std::thread::sleep(Duration::from_secs(1));
        let snapshot = Collector::new().sample();
        let last = cases.each_ref().map(|(seconds, _)| {
            let sleep = snapshot.procs.iter().find(|p| p.args == ["sleep", seconds]).expect("runs in its terminal");
            assert!(sleep.unused.is_none_or(|ago| ago < 5), "not before it started: {:?}", sleep.unused);
            let last = quiet_for(sleep.pid, &read_stat(sleep.pid).unwrap());
            // Ends its terminal too. The other way around, the one in the background would stay.
            kill_process(Pid::from_raw(sleep.pid).unwrap(), Signal::KILL).unwrap();
            last
        });
        for terminal in &mut terminals {
            terminal.wait().unwrap();
        }
        assert!(last[0].is_some_and(|ago| (18_000..18_010).contains(&ago)), "{last:?}");
        assert_eq!(last[1], None, "reads whole lines, if anything, as a server does");
        assert_eq!(last[2], None, "in the background, where no key gets to it");
        assert!(last[3].is_some_and(|ago| ago < 60), "it wrote something: {last:?}");
        assert!(last[4].is_some_and(|ago| ago < 60), "somebody typed: {last:?}");
        assert_eq!(snapshot.procs.iter().find(|p| p.pid == 1).unwrap().unused, None, "has no terminal");
    }

    #[test]
    fn a_busy_process_shows_its_share_of_the_whole_machine() {
        let mut collector = Collector::new();
        let mut child = Command::new("sh")
            .args(["-c", "while :; do :; done"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(Duration::from_millis(50));
        let cores = collector.sample().cores.len() as f64;
        // Long enough for the 10 ms kernel clock ticks to be a small error.
        std::thread::sleep(Duration::from_millis(800));
        let snapshot = collector.sample();
        child.kill().unwrap();
        child.wait().unwrap();
        let cpu = snapshot.procs.iter().find(|p| p.pid == child.id() as i32).unwrap().cpu;
        // The first interval has nothing to be averaged with, so it shows the real use.
        let full = 100.0 / cores;
        assert!(cpu > 0.5 * full && cpu < 1.1 * full, "cpu {cpu}, one core is {full}");
    }

    #[test]
    fn machine_totals_are_plausible() {
        let mut collector = Collector::new();
        let s = collector.sample();
        assert!(s.mem_used > 0 && s.mem_used < s.mem_total);
        assert!(!s.cores.is_empty() && s.procs.len() > 1);
        assert!(s.disks.iter().all(|d| d.used <= d.total));
    }

    #[test]
    fn memory_follows_resident_size_between_measurements() {
        let page = procfs::page_size();
        let m = Measured { ram: 100 * page, swap: 30 * page, rss: 400, at: 1, shared: 0 };
        assert_eq!(m.now(400), 130 * page);
        assert_eq!(m.now(450), 180 * page, "what a process adds is almost always its own");
        assert_eq!(m.now(350), 80 * page);
        assert_eq!(m.now(10), 30 * page, "what is in swap does not go away with the rest");
        assert!(m.is_off(450) && !m.is_off(401));
    }

    #[test]
    fn swap_is_read_next_to_the_memory_in_use() {
        let rollup = "55e0-7ffe ---p 00000000 00:00 0   [rollup]\nRss:     900 kB\nPss:     100 kB\nPss_Anon:  70 kB\n\
            Swap:     90 kB\nSwapPss:  40 kB\n";
        assert_eq!(rollup_memory(rollup), Some((100 << 10, 40 << 10)));
        assert_eq!(rollup_memory("Pss:     100 kB\n"), Some((100 << 10, 0)), "a kernel built without swap");
        assert_eq!(rollup_memory("Rss:     900 kB\n"), None);
    }

    #[test]
    fn memory_that_locked_processes_share_is_counted_once() {
        const MB: u64 = 1 << 20;
        let process = |cgroup: &str, comm: &str, own: u64, shared: u64| Known {
            proc: Proc { cgroup: cgroup.into(), comm: comm.into(), mem: own * MB, ..Default::default() },
            memory: Measured { ram: own * MB, shared: shared * MB, ..Default::default() },
            ..Default::default()
        };
        let mut all = [
            process("/browser", "browser", 100, 800),
            process("/terminal", "backup", 10, 50),
            process("/browser", "browser", 200, 800),
            process("/browser", "browser", 30, 400),
            process("/browser", "browser", 70, 0),
            process("/terminal", "tcpdump", 10, 60),
        ];
        share(all.iter_mut());
        let mem = all.each_ref().map(|k| k.proc.mem / MB);
        assert_eq!(
            mem,
            [420, 60, 520, 190, 70, 70],
            "800 MB once for the browser, and a lone process has all of its own"
        );
    }

    #[test]
    fn a_process_that_grows_is_seen_growing() {
        let mut c = Collector::new();
        let me = std::process::id() as i32;
        let mine = |s: Snapshot| s.procs.iter().find(|p| p.pid == me).unwrap().mem;
        let before = mine(c.sample());
        let block = vec![1u8; 64 << 20];
        let after = mine(c.sample());
        assert!(after >= before + (block.len() as u64 * 9 / 10), "{before} then {after}");
    }

    #[test]
    fn what_is_read_by_hand_matches_the_library() {
        let me = procfs::process::Process::myself().unwrap();
        let (mine, theirs) = (read_stat(me.pid).unwrap(), me.stat().unwrap());
        assert_eq!(
            (mine.comm, mine.ppid, mine.starttime, mine.tty_nr),
            (theirs.comm, theirs.ppid, theirs.starttime, theirs.tty_nr)
        );
        assert_eq!(read_args(me.pid), me.cmdline().unwrap());
        assert_eq!(owner(me.pid), me.uid().unwrap());
        assert!(read_args(2).is_empty(), "kernel threads have none");
        assert!(read_stat(-5).is_none());
    }
}
