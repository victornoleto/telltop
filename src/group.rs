//! Turns a flat process list into the programs a person would recognise.

use std::collections::{HashMap, HashSet};

/// One process, as read from `/proc`.
#[derive(Debug, Clone, Default)]
pub struct Proc {
    pub pid: i32,
    pub ppid: i32,
    /// Start time in clock ticks. Together with `pid` it identifies a process for good.
    pub start: u64,
    /// Seconds since it started.
    pub age: u64,
    pub uid: u32,
    /// Raw `tty_nr` from `/proc/<pid>/stat`, 0 when there is none.
    pub tty: i32,
    /// Seconds since anything was typed or shown in its terminal, or since it started when that is less. Only for a
    /// program that waits for keys there.
    pub unused: Option<u64>,
    pub comm: String,
    pub exe: Option<String>,
    pub args: Vec<String>,
    /// The folder it works in. Stays on this machine.
    pub cwd: Option<String>,
    pub cgroup: String,
    /// Share of the whole machine, 0 to 100.
    pub cpu: f64,
    /// Bytes, in RAM and in swap.
    pub mem: u64,
    /// The part of `mem` that is in swap.
    pub swap: u64,
    pub uses: Uses,
}

/// What a program uses besides memory and CPU. The first two are only known while the machine is busy with them.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Uses {
    /// Bytes per second over the network, both ways together.
    pub net: f64,
    /// Bytes per second read from and written to the disks.
    pub disk: f64,
    /// Share of the busiest graphics card, 0 to 100.
    pub gpu: f64,
    /// Bytes of a graphics card with its own memory.
    pub gpu_mem: u64,
}

/// What the kernel says about cgroups as a whole.
#[derive(Debug, Clone, Default)]
pub struct Cgroups {
    /// Bytes in RAM and in swap of each service and container. They replace the sum over its processes, which is wrong
    /// when those belong to another user and share memory.
    pub mem: HashMap<String, (u64, u64)>,
    /// Bytes per second over connections whose process telltop cannot see.
    pub net: HashMap<String, f64>,
    /// Bytes per second read and written by each service and container.
    pub disk: HashMap<String, f64>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Kind {
    Kernel,
    Container,
    Service,
    Desktop,
    #[default]
    Program,
}

#[derive(Debug, Clone, Default)]
pub struct App {
    /// Stable across restarts, such as `desktop:org.gnome.Nautilus` or `service:nginx`.
    pub id: String,
    pub kind: Kind,
    pub pids: Vec<i32>,
    /// Processes whose parent is outside the app.
    pub roots: Vec<i32>,
    /// The ids of the apps in which the user typed this one, the one with the most sessions first.
    pub openers: Vec<String>,
    /// Seconds since the oldest process started.
    pub age: u64,
    /// Seconds since anything was typed or shown in any of its terminals, when it was left alone.
    pub unused: Option<u64>,
    pub cpu: f64,
    /// Bytes, in RAM and in swap.
    pub mem: u64,
    /// The part of `mem` that is in swap.
    pub swap: u64,
    pub uses: Uses,
    /// Heaviest first.
    pub parts: Vec<Part>,
}

#[derive(Debug, Clone, Default)]
pub struct Part {
    pub key: String,
    pub pids: Vec<i32>,
    /// As in `App`, for the sessions in a folder.
    pub unused: Option<u64>,
    pub cpu: f64,
    pub mem: u64,
}

impl Part {
    /// The folder of a session, which stays on this machine.
    pub fn folder(&self) -> Option<&str> {
        self.key.strip_prefix("folder:")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Weight {
    Low,
    Medium,
    High,
}

/// Percent of the machine from which a program weighs a lot.
pub const HIGH_CPU: f64 = 15.0;
/// Percent of the machine from which its CPU is busy enough to say who uses it.
pub const BUSY_CPU: f64 = 25.0;
/// Bytes per second from which the network is busy enough to ask who uses it.
pub const BUSY_NET: f64 = (1 << 20) as f64;
/// The same for the disks.
pub const BUSY_DISK: f64 = 10.0 * (1 << 20) as f64;
/// The same for a graphics card, in percent.
pub const BUSY_GPU: f64 = 25.0;
/// Percent of the machine below which a program is doing next to nothing.
const AT_REST: f64 = 0.5;
/// Seconds without anything typed or shown from which a program was left alone.
const LEFT_ALONE: u64 = 3600;

impl App {
    /// How much this app weighs on a machine with `mem_total` bytes, by whichever of memory and CPU is worse.
    pub fn weight(&self, mem_total: u64) -> Weight {
        let mem = 100.0 * self.mem as f64 / mem_total.max(1) as f64;
        if mem >= 10.0 || self.cpu >= HIGH_CPU {
            Weight::High
        } else if mem >= 3.0 || self.cpu >= 5.0 {
            Weight::Medium
        } else {
            Weight::Low
        }
    }

    /// Too little to explain anything about the machine. A card names whoever has half of a busy resource.
    pub fn is_light(&self) -> bool {
        let Uses { net, disk, gpu, .. } = self.uses;
        let busy = net >= BUSY_NET / 2.0 || disk >= BUSY_DISK / 2.0 || gpu >= BUSY_GPU / 2.0;
        self.mem < 10 << 20 && self.cpu < AT_REST && !busy
    }

    /// 0 to 100.
    pub fn swap_share(&self) -> f64 {
        100.0 * self.swap as f64 / self.mem.max(1) as f64
    }
}

const SHELLS: [&str; 6] = ["bash", "zsh", "fish", "sh", "dash", "ksh"];
const DISPLAY_SERVERS: [&str; 2] = ["Xorg", "Xwayland"];
/// Session managers, window managers and compositors that open programs without giving them a unit of systemd. The
/// desktop is not one program there: each of these is one, and so is whatever it opens. Without them the session goes
/// down, or its windows cannot be used. Names are cut at 15 characters, as the kernel does.
pub const DESKTOPS: [&str; 37] = [
    "xfce4-session",
    "lxqt-session",
    "lxsession",
    "mate-session",
    "cinnamon-sessio",
    "budgie-session-",
    "cosmic-session",
    "icewm-session",
    // Debian has these for whichever the user prefers.
    "x-session-manag",
    "x-window-manag",
    "xfwm4",
    "marco",
    "metacity",
    "cinnamon",
    "budgie-wm",
    "enlightenment",
    "openbox",
    "fluxbox",
    "icewm",
    "jwm",
    "i3",
    "bspwm",
    "awesome",
    "qtile",
    "herbstluftwm",
    "dwm",
    "xmonad",
    "xmonad-x86_64-l",
    "sway",
    "Hyprland",
    "hyprland",
    "labwc",
    "river",
    "wayfire",
    "niri",
    "cosmic-comp",
    "weston",
];

/// The name that Chromium gives to the scope it opens for itself. What is built on it, such as Opera and the apps made
/// with Electron, does the same under the same name.
const CHROMIUM: &str = "org.chromium.Chromium";

pub fn group(procs: &[Proc], cgroups: &Cgroups) -> Vec<App> {
    let by_pid: HashMap<i32, &Proc> = procs.iter().map(|p| (p.pid, p)).collect();
    let desktop = desktop_ids(procs, &by_pid);

    let mut id_of: HashMap<i32, String> = HashMap::with_capacity(procs.len());
    for proc in procs {
        // Climb until something says which app this is, then label the whole path.
        let mut path = vec![proc];
        let id = loop {
            let current = path[path.len() - 1];
            if let Some(id) = id_of.get(&current.pid) {
                break id.clone();
            }
            let parent = by_pid.get(&current.ppid).copied();
            if let Some(id) = own_id(current, parent, &desktop, procs) {
                break id;
            }
            match parent {
                Some(parent) if !path.iter().any(|p| p.pid == parent.pid) => path.push(parent),
                _ => break program_id(current, procs),
            }
        };
        for p in path {
            id_of.insert(p.pid, id.clone());
        }
    }

    let mut members: HashMap<&str, Vec<&Proc>> = HashMap::new();
    for proc in procs {
        members.entry(&id_of[&proc.pid]).or_default().push(proc);
    }
    let mut apps: Vec<App> = members
        .into_iter()
        .map(|(id, members)| {
            let roots: Vec<&Proc> =
                members.iter().copied().filter(|p| id_of.get(&p.ppid).is_none_or(|parent| parent != id)).collect();
            // A parent loop has no outside parent, so fall back to the first process.
            let roots = if roots.is_empty() { vec![members[0]] } else { roots };
            let (mem, swap) = memory(&members, &cgroups.mem);
            App {
                id: id.to_string(),
                kind: kind_of(id),
                cpu: members.iter().map(|p| p.cpu).sum(),
                mem,
                swap,
                uses: uses(&members, cgroups),
                parts: parts(kind_of(id), &members, &roots),
                pids: sorted(members.iter().map(|p| p.pid)),
                roots: sorted(roots.iter().map(|p| p.pid)),
                openers: if kind_of(id) == Kind::Program { openers(&roots, &by_pid, &id_of) } else { Vec::new() },
                age: members.iter().map(|p| p.age).max().unwrap_or(0),
                unused: unused(&roots, members.iter().map(|p| p.cpu).sum()),
            }
        })
        .collect();
    for (cgroup, speed) in &cgroups.net {
        // Of those that telltop cannot look into, not even the executable is known.
        let mut hidden = procs.iter().filter(|p| p.exe.is_none() && p.cgroup == *cgroup).map(|p| &id_of[&p.pid]);
        // With two programs of root in the same terminal it could be either.
        if let Some(id) = hidden.next()
            && hidden.all(|other| other == id)
            && let Some(app) = apps.iter_mut().find(|app| app.id == *id)
        {
            app.uses.net += speed;
        }
    }
    apps.sort_by(|a, b| b.mem.cmp(&a.mem).then_with(|| a.id.cmp(&b.id)));
    apps
}

/// Only for what the user typed in a terminal. A menu entry is always opened by the desktop, a service by systemd and a
/// container by its engine, which says nothing.
fn openers(roots: &[&Proc], by_pid: &HashMap<i32, &Proc>, id_of: &HashMap<i32, String>) -> Vec<String> {
    let mut sessions: HashMap<&str, usize> = HashMap::new();
    for root in roots {
        let Some(parent) = by_pid.get(&root.ppid).filter(|parent| parent.comm != "systemd") else { continue };
        if starts_in_terminal(root, Some(parent)) {
            *sessions.entry(&id_of[&parent.pid]).or_default() += 1;
        }
    }
    let mut openers: Vec<(&str, usize)> = sessions.into_iter().collect();
    openers.sort_unstable_by_key(|(id, count)| (std::cmp::Reverse(*count), *id));
    openers.into_iter().map(|(id, _)| id.to_string()).collect()
}

/// Seconds since anything was typed or shown in these sessions, when they were left alone and nothing is going on in them.
fn unused(sessions: &[&Proc], cpu: f64) -> Option<u64> {
    let last: Option<Vec<u64>> = sessions.iter().map(|p| p.unused).collect();
    last?.into_iter().min().filter(|last| *last >= LEFT_ALONE && cpu < AT_REST)
}

fn sorted(pids: impl Iterator<Item = i32>) -> Vec<i32> {
    let mut pids: Vec<i32> = pids.collect();
    pids.sort_unstable();
    pids
}

fn kind_of(id: &str) -> Kind {
    match id.split(':').next() {
        Some("kernel") => Kind::Kernel,
        Some("container") => Kind::Container,
        Some("service" | "user-service") => Kind::Service,
        Some("desktop") => Kind::Desktop,
        _ => Kind::Program,
    }
}

/// Bytes in RAM and swap together, and in swap alone.
fn memory(members: &[&Proc], cgroup_mem: &HashMap<String, (u64, u64)>) -> (u64, u64) {
    let mut by_cgroup: HashMap<&str, (u64, u64)> = HashMap::new();
    for p in members {
        let sum = by_cgroup.entry(&p.cgroup).or_default();
        *sum = (sum.0 + p.mem, sum.1 + p.swap);
    }
    let whole = |cgroup: &str| cgroup_mem.get(cgroup).map(|(ram, swap)| (ram + swap, *swap));
    by_cgroup
        .into_iter()
        .map(|(cgroup, sum)| whole(cgroup).unwrap_or(sum))
        .fold((0, 0), |all, one| (all.0 + one.0, all.1 + one.1))
}

fn uses(members: &[&Proc], cgroups: &Cgroups) -> Uses {
    let whole: HashSet<&str> = members.iter().map(|p| p.cgroup.as_str()).collect();
    let whole: f64 = whole.into_iter().filter_map(|cgroup| cgroups.disk.get(cgroup)).sum();
    let sum = |of: fn(&Uses) -> f64| members.iter().map(|p| of(&p.uses)).sum::<f64>();
    Uses {
        net: sum(|uses| uses.net),
        disk: sum(|uses| uses.disk) + whole,
        gpu: sum(|uses| uses.gpu),
        gpu_mem: members.iter().map(|p| p.uses.gpu_mem).sum(),
    }
}

/// The app a process starts, or `None` when it belongs to whatever its parent belongs to.
fn own_id(p: &Proc, parent: Option<&Proc>, desktop: &HashMap<&str, String>, procs: &[Proc]) -> Option<String> {
    if p.pid == 2 || p.ppid == 2 {
        return Some("kernel".into());
    }
    if let Some(id) = container_id(&p.cgroup) {
        return Some(format!("container:{id}"));
    }
    if let Some(unit) = system_service(&p.cgroup) {
        return Some(format!("service:{unit}"));
    }
    let of_a_desktop = |p: &Proc| DESKTOPS.contains(&p.comm.as_str());
    if DISPLAY_SERVERS.contains(&p.comm.as_str()) || of_a_desktop(p) || starts_in_terminal(p, parent) {
        return Some(program_id(p, procs));
    }
    let leaf = leaf(&p.cgroup);
    if parent.is_none_or(|parent| self::leaf(&parent.cgroup) != leaf) {
        if let Some(id) = desktop.get(leaf)
            // Both scopes of a split app map to the same id, and then the parent decides.
            && parent.and_then(|parent| desktop.get(self::leaf(&parent.cgroup))) != Some(id)
        {
            return Some(format!("desktop:{id}"));
        }
        if let Some(unit) = leaf.strip_suffix(".service")
            // The message bus opens programs inside its own unit.
            && (unit != "dbus" || p.comm == "dbus-daemon")
        {
            return Some(format!("user-service:{unit}"));
        }
    }
    match parent {
        Some(parent) if parent.pid != 1 && parent.comm != "systemd" && !of_a_desktop(parent) => None,
        _ => Some(program_id(p, procs)),
    }
}

/// A shell that waits for the one command it was given has the name of what it runs, taken from the process: the text of
/// the command may have a password in it.
fn program_id(p: &Proc, procs: &[Proc]) -> String {
    let one_command = SHELLS.contains(&p.comm.as_str())
        // A list or a loop runs something else each time.
        && matches!(&p.args[..], [_, flag, command] if flag == "-c" && !command.contains([';', '&', '|', '\n']));
    let mut children = if one_command { procs } else { &[] }.iter().filter(|child| child.ppid == p.pid);
    let named = children.next().filter(|_| children.next().is_none()).unwrap_or(p);
    format!("program:{}", program_name(named))
}

/// A program the user typed: it sits on a pseudo terminal, and its parent is the shell or a different terminal.
fn starts_in_terminal(p: &Proc, parent: Option<&Proc>) -> bool {
    let on_pty = (136..=143).contains(&(p.tty >> 8 & 0xfff));
    on_pty && !is_prompt(p) && parent.is_none_or(|parent| parent.tty != p.tty || is_prompt(parent))
}

/// A shell waiting for commands, as opposed to a shell running a script.
fn is_prompt(p: &Proc) -> bool {
    if !SHELLS.contains(&p.comm.as_str()) {
        return false;
    }
    let mut args = p.args.iter().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--init-file" | "--rcfile" => _ = args.next(),
            "-c" => return false,
            flag if flag.starts_with('-') || flag.is_empty() => {}
            _ => return false,
        }
    }
    true
}

pub fn leaf(cgroup: &str) -> &str {
    cgroup.rsplit('/').next().unwrap_or("")
}

/// Short id when the cgroup belongs to a Docker, Podman or Kubernetes container.
pub fn container_id(cgroup: &str) -> Option<&str> {
    cgroup
        .split(['/', '-', '.', ':'])
        .rfind(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(|s| &s[..12])
}

/// Unit name as systemd spells it, escapes included, so that `systemctl` accepts it.
pub fn system_service(cgroup: &str) -> Option<&str> {
    let path = cgroup.strip_prefix("/system.slice/")?;
    path.split('/').rev().find_map(|s| s.strip_suffix(".service"))
}

/// Maps a cgroup leaf to a desktop app id. Launchers may split one app over two scopes with different names and the
/// same root PID (`app-com.google.Chrome-6153.scope`, `app-gnome-google\x2dchrome-6153.scope`): the root's name wins.
fn desktop_ids<'a>(procs: &'a [Proc], by_pid: &HashMap<i32, &'a Proc>) -> HashMap<&'a str, String> {
    let mut ids: HashMap<&str, String> = HashMap::new();
    for p in procs {
        let leaf = leaf(&p.cgroup);
        if ids.contains_key(leaf) {
            continue;
        }
        let Some((mut id, root)) = parse_desktop(leaf) else { continue };
        if let Some(root) = root.and_then(|pid| by_pid.get(&pid))
            && let Some((root_id, _)) = parse_desktop(self::leaf(&root.cgroup))
        {
            id = if root_id == CHROMIUM { built_on_chromium(root, procs) } else { root_id };
        }
        ids.insert(leaf, id);
    }
    ids
}

/// Which program it is that called its scope Chromium, by the first process in it.
fn built_on_chromium(root: &Proc, procs: &[Proc]) -> String {
    let name = program_name(root);
    if name == "chrome" || name.starts_with("chromium") {
        return CHROMIUM.into();
    }
    if !name.starts_with("electron") {
        return name;
    }
    // The Electron of the system runs any app, and only the scope of the menu entry says which.
    let mut scopes = procs.iter().filter_map(|p| parse_desktop(leaf(&p.cgroup)));
    scopes.find(|(id, pid)| *pid == Some(root.pid) && id != CHROMIUM).map_or(name, |(id, _)| id)
}

/// `app[-<opened by>]-<id>-<random>.scope`, or with `@<random>.service` at the end.
fn parse_desktop(leaf: &str) -> Option<(String, Option<i32>)> {
    let name = leaf.strip_prefix("app-")?;
    let (by, name) = name
        .split_once('-')
        .filter(|(by, _)| ["gnome", "flatpak"].contains(by) || DESKTOPS.contains(by))
        .unwrap_or(("", name));
    if let Some(scope) = name.strip_suffix(".scope") {
        let (id, random) = scope.rsplit_once('-')?;
        // Most put the PID of the first process there. The number of Flatpak is really a random one.
        return Some((unescape(id), random.parse().ok().filter(|_| by != "flatpak")));
    }
    let (id, _) = name.strip_suffix(".service")?.split_once('@')?;
    Some((unescape(id), None))
}

/// Undoes systemd's `\x2d` escapes.
fn unescape(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name;
    while let Some(at) = rest.find("\\x") {
        out.push_str(&rest[..at]);
        match rest.get(at + 2..at + 4).and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
            Some(byte) => {
                out.push(byte as char);
                rest = &rest[at + 4..];
            }
            None => {
                out.push_str("\\x");
                rest = &rest[at + 2..];
            }
        }
    }
    out + rest
}

fn basename(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn is_interpreter(name: &str) -> bool {
    let stem = name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    SHELLS.contains(&name) || ["python", "node", "nodejs", "php", "ruby", "perl", "java", "bun", "deno"].contains(&stem)
}

/// Some programs overwrite their arguments with one long string, so a single item is split on spaces.
fn words(p: &Proc) -> Vec<&str> {
    let args: Vec<&str> = p.args.iter().map(String::as_str).filter(|a| !a.is_empty()).collect();
    if args.len() == 1 { args[0].split_whitespace().collect() } else { args }
}

/// What a person would call the program: the script rather than the interpreter that runs it.
pub fn program_name(p: &Proc) -> String {
    let words = words(p);
    let argv0 = words.first().map(|w| basename(w).trim_start_matches('-').trim_end_matches(':')).unwrap_or("");
    let exe = p.exe.as_deref().map(|e| basename(e.strip_suffix(" (deleted)").unwrap_or(e))).unwrap_or("");
    // Self-updating programs install as `versions/2.1.358`.
    let base = [exe, argv0, p.comm.as_str()]
        .into_iter()
        .find(|name| !name.is_empty() && !name.starts_with(|c: char| c.is_ascii_digit()))
        .unwrap_or(&p.comm);

    if base == "sudo" {
        return after_flags(&words, &["-u", "-g"]).map_or(base, basename).to_string();
    }
    if !is_interpreter(base) {
        return base.to_string();
    }
    if !argv0.is_empty() && argv0 != base && !is_interpreter(argv0) {
        return argv0.to_string();
    }
    for (i, word) in words.iter().enumerate().skip(1) {
        match *word {
            "-c" | "-e" => break,
            "-m" => return words.get(i + 1).unwrap_or(&base).to_string(),
            flag if flag.starts_with('-') => {}
            script => return script_name(script),
        }
    }
    base.to_string()
}

fn after_flags<'a>(words: &[&'a str], with_value: &[&str]) -> Option<&'a str> {
    let mut rest = words.iter().skip(1);
    while let Some(word) = rest.next() {
        if with_value.contains(word) {
            rest.next();
        } else if !word.starts_with('-') {
            return Some(word);
        }
    }
    None
}

/// `index.js` says nothing, so use the package it is in, or the closest folder that says something.
fn script_name(path: &str) -> String {
    if let Some(package) = package_name(path) {
        return package.to_string();
    }
    const GENERIC: [&str; 9] = ["index", "main", "server", "app", "cli", "__main__", "start", "run", "server.bundle"];
    const FOLDERS: [&str; 8] = ["dist", "src", "bin", "build", "lib", "out", "node", "server"];
    let name = basename(path);
    let stem = name.rsplit_once('.').map_or(name, |(stem, _)| stem);
    if GENERIC.contains(&stem) {
        let folders: Vec<&str> = path.split('/').collect();
        let folder = (0..folders.len() - 1)
            .rev()
            // The name of a home folder is a person, not a program.
            .take_while(|i| *i == 0 || folders[i - 1] != "home")
            .map(|i| folders[i])
            .find(|dir| !FOLDERS.contains(dir));
        if let Some(folder) = folder.filter(|dir| !dir.is_empty() && *dir != "." && *dir != "..") {
            return folder.to_string();
        }
    }
    name.to_string()
}

/// `…/node_modules/@playwright/mcp/cli.js` gives `@playwright/mcp`. A link such as `.bin/vite` has the name of the tool.
fn package_name(path: &str) -> Option<&str> {
    let (_, inside) = path.rsplit_once("node_modules/")?;
    let (end, _) = inside.match_indices('/').nth(usize::from(inside.starts_with('@')))?;
    Some(&inside[..end]).filter(|name| !name.starts_with('.'))
}

/// The folder that each process works for, when a program runs in more than one: the folder of the root above it.
fn folders<'a>(members: &[&'a Proc], roots: &[&'a Proc]) -> HashMap<i32, &'a str> {
    let known: HashMap<i32, &str> = roots.iter().filter_map(|p| Some((p.pid, p.cwd.as_deref()?))).collect();
    if known.len() < roots.len() || known.values().all(|folder| *folder == known[&roots[0].pid]) {
        return HashMap::new();
    }
    let parents: HashMap<i32, i32> = members.iter().map(|p| (p.pid, p.ppid)).collect();
    let root = |pid: i32| {
        // No more steps than there are processes, in case of a parent loop.
        std::iter::successors(Some(pid), |pid| parents.get(pid).copied())
            .take(members.len())
            .find_map(|p| known.get(&p))
    };
    members.iter().filter_map(|p| Some((p.pid, *root(p.pid)?))).collect()
}

fn parts(kind: Kind, members: &[&Proc], roots: &[&Proc]) -> Vec<Part> {
    let root_name = program_name(roots[0]);
    let folders = if kind == Kind::Program { folders(members, roots) } else { HashMap::new() };
    let mut parts: HashMap<String, Part> = HashMap::new();
    for p in members {
        let key = match folders.get(&p.pid) {
            Some(folder) => format!("folder:{folder}"),
            // The threads of the kernel share its memory, which is counted on one of them.
            None if kind == Kind::Kernel || roots.iter().any(|r| r.pid == p.pid) => "main".into(),
            None => part_key(p, roots[0], &root_name),
        };
        let part = parts.entry(key.clone()).or_insert_with(|| Part { key, ..Default::default() });
        part.pids.push(p.pid);
        part.cpu += p.cpu;
        part.mem += p.mem;
    }
    let mut parts: Vec<Part> = parts.into_values().collect();
    for part in parts.iter_mut().filter(|part| part.folder().is_some()) {
        let sessions: Vec<&Proc> = roots.iter().copied().filter(|root| part.pids.contains(&root.pid)).collect();
        part.unused = unused(&sessions, part.cpu);
    }
    parts.sort_by(|a, b| b.mem.cmp(&a.mem).then_with(|| a.key.cmp(&b.key)));
    parts
}

fn part_key(p: &Proc, root: &Proc, root_name: &str) -> String {
    let words: Vec<&str> = p.args.iter().flat_map(|a| a.split_whitespace()).collect();
    let flag = |name: &str| words.iter().find_map(|w| w.strip_prefix(name));

    if let Some(kind) = flag("--type=") {
        return match kind {
            "renderer" if words.contains(&"--extension-process") => "extension",
            "renderer" => "window",
            "gpu-process" => "graphics",
            "utility" if flag("--utility-sub-type=").is_some_and(|t| t.starts_with("network")) => "network",
            "utility" => "background",
            "zygote" | "crashpad-handler" | "broker" => "helper",
            other => other,
        }
        .into();
    }
    if p.comm.starts_with("chrome_crashpad") {
        return "helper".into();
    }
    if let Some(name) = words.iter().find_map(|w| extension_name(w)) {
        return format!("extension:{name}");
    }
    // An Electron app running one of its own scripts. Other file arguments may be the user's documents.
    if p.exe.is_some() && p.exe == root.exe {
        let own_folder = p.exe.as_deref().and_then(|e| e.rsplit_once('/')).map_or("", |(dir, _)| dir);
        if let Some(script) = after_flags(&words, &[])
            && !own_folder.is_empty()
            && script.starts_with(own_folder)
        {
            return script_name(script);
        }
    }
    let name = program_name(p);
    if name == root_name { "main".into() } else { name }
}

/// `…/extensions/ms-python.vscode-pylance-2026.4.1/…` gives `ms-python.vscode-pylance`.
fn extension_name(path: &str) -> Option<&str> {
    let folder = path.split_once("/extensions/")?.1.split('/').next()?;
    let version = folder.match_indices('-').map(|(i, _)| i).find(|i| {
        let rest = &folder[i + 1..];
        let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
        digits > 0 && rest[digits..].starts_with('.')
    })?;
    Some(&folder[..version]).filter(|name| name.contains('.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    const APP: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/";
    const SESSION: &str = "/user.slice/user-1000.slice/session-3.scope";
    const PTS1: i32 = 136 << 8 | 1;
    const PTS2: i32 = 136 << 8 | 2;
    const MB: u64 = 1 << 20;

    fn p(pid: i32, ppid: i32, comm: &str, args: &[&str], cgroup: &str) -> Proc {
        Proc {
            pid,
            ppid,
            comm: comm.into(),
            exe: args.first().filter(|a| a.starts_with('/')).map(|a| a.split(' ').next().unwrap().into()),
            args: args.iter().map(|a| a.to_string()).collect(),
            cgroup: cgroup.into(),
            mem: MB,
            ..Default::default()
        }
    }
    fn tty(mut proc: Proc, tty: i32) -> Proc {
        proc.tty = tty;
        proc
    }
    fn mem(mut proc: Proc, mb: u64) -> Proc {
        proc.mem = mb * MB;
        proc
    }
    fn base() -> Vec<Proc> {
        vec![
            p(1, 0, "systemd", &["/sbin/init"], "/init.scope"),
            p(2, 0, "kthreadd", &[], "/"),
            p(50, 2, "kworker/0:1", &[], "/"),
            p(
                900,
                1,
                "systemd",
                &["/usr/lib/systemd/systemd", "--user"],
                &format!("{}init.scope", APP.replace("app.slice/", "")),
            ),
            p(
                1000,
                900,
                "gnome-shell",
                &["/usr/bin/gnome-shell"],
                "/user.slice/user-1000.slice/user@1000.service/session.slice/org.gnome.Shell@x11.service",
            ),
        ]
    }
    fn run(extra: Vec<Proc>) -> Vec<App> {
        let mut procs = base();
        procs.extend(extra);
        let apps = group(&procs, &Cgroups::default());
        // Holds for every scenario: each process belongs to exactly one app.
        let mut seen: Vec<i32> = apps.iter().flat_map(|a| a.pids.clone()).collect();
        seen.sort();
        let mut all: Vec<i32> = procs.iter().map(|p| p.pid).collect();
        all.sort();
        assert_eq!(seen, all, "every process in exactly one app");
        apps
    }
    fn app_of(apps: &[App], pid: i32) -> &App {
        apps.iter().find(|a| a.pids.contains(&pid)).unwrap()
    }

    #[test]
    fn a_connection_without_a_process_belongs_to_the_only_program_it_can_be_from() {
        let terminal = format!("{APP}vte-spawn-1.scope");
        let of_root = |pid, ppid, name: &str| tty(p(pid, ppid, name, &[name], &terminal), PTS1);
        let typed = |pid, ppid, name: &str| Proc { exe: Some(format!("/usr/bin/{name}")), ..of_root(pid, ppid, name) };
        let service = "/system.slice/backup.service";
        let using = |net: &[(&str, f64)], more: Vec<Proc>| {
            let mut procs = base();
            procs.extend([typed(60, 900, "bash"), typed(61, 60, "vite"), p(70, 1, "backup", &[], service)]);
            procs.extend(more);
            let net = net.iter().map(|(cgroup, speed)| (cgroup.to_string(), *speed)).collect();
            let apps = group(&procs, &Cgroups { net, ..Default::default() });
            apps.into_iter().filter(|a| a.uses.net > 0.0).map(|a| (a.id, a.uses.net)).collect::<Vec<_>>()
        };
        let sudo = Proc { args: vec!["sudo".into(), "apt".into(), "upgrade".into()], ..of_root(80, 60, "sudo") };
        let apt = vec![sudo, of_root(81, 80, "apt"), of_root(82, 81, "https")];
        assert_eq!(using(&[(&terminal, 5.0), (service, 3.0)], apt.clone()).len(), 2);
        assert_eq!(using(&[(&terminal, 5.0)], apt.clone()), [("program:apt".into(), 5.0)]);
        assert_eq!(using(&[(service, 3.0)], vec![]), [("service:backup".into(), 3.0)]);
        let two = [apt, vec![of_root(90, 60, "tcpdump")]].concat();
        assert_eq!(using(&[(&terminal, 5.0)], two), [], "it could be either");
        assert_eq!(using(&[(&terminal, 5.0)], vec![]), [], "none of the ones that telltop can look into");
    }

    #[test]
    fn a_program_uses_what_its_processes_use() {
        let net = |proc: Proc, net: f64| {
            let uses = Uses { net, disk: 2.0 * net, gpu: 3.0 * net, gpu_mem: MB };
            Proc { uses, ..proc }
        };
        let scope = format!("{APP}app-org.web.Browser-61.scope");
        let apps = run(vec![
            net(p(61, 1000, "browser", &["/usr/bin/browser"], &scope), 1.0),
            net(p(62, 61, "browser", &["/usr/bin/browser", "--type=utility"], &scope), 2.5),
        ]);
        assert_eq!(app_of(&apps, 61).uses, Uses { net: 3.5, disk: 7.0, gpu: 10.5, gpu_mem: 2 * MB });
    }

    #[test]
    fn a_small_program_that_keeps_the_machine_busy_is_not_light() {
        let app = |net: f64, disk: f64, gpu: f64| {
            let uses = Uses { net: net * MB as f64, disk: disk * MB as f64, gpu, gpu_mem: 0 };
            App { mem: MB, uses, ..Default::default() }
        };
        assert!(app(0.0, 0.0, 0.0).is_light() && app(0.4, 4.9, 12.4).is_light());
        for busy in [app(0.5, 0.0, 0.0), app(0.0, 5.0, 0.0), app(0.0, 0.0, 12.5)] {
            assert!(!busy.is_light(), "a card may name it: {:?}", busy.uses);
        }
    }

    #[test]
    fn a_service_and_a_container_use_the_disk_as_a_whole() {
        let unit = "/system.slice/backup.service";
        let id = "4d9a82ddc130ef977e86bd99dfb7e3e0ea6e1f01f053db6a1ed6346430aa3837";
        let container = format!("/system.slice/docker-{id}.scope");
        let mut procs = base();
        procs.extend([p(70, 1, "backup", &[], unit), p(71, 70, "gzip", &[], unit)]);
        // The user may look into this one, which does not make it another program.
        procs.push(p(80, 1, "node", &["/usr/bin/node", "crawler.js"], &container));
        let disk =
            HashMap::from([(unit.to_string(), 5.0), (container, 3.0), ("/system.slice/gone.service".into(), 9.0)]);
        let apps = group(&procs, &Cgroups { disk, ..Default::default() });
        assert_eq!((app_of(&apps, 71).uses.disk, app_of(&apps, 80).uses.disk), (5.0, 3.0));
        assert_eq!(apps.iter().map(|app| app.uses.disk).sum::<f64>(), 8.0);
    }

    #[test]
    fn kernel_threads_are_one_app() {
        let apps = run(vec![]);
        assert_eq!(app_of(&apps, 2).id, "kernel");
        assert_eq!(app_of(&apps, 50).id, "kernel");
        assert_eq!(app_of(&apps, 50).kind, Kind::Kernel);
        assert_eq!(app_of(&apps, 50).parts.len(), 1, "they share its memory, so there is nothing to tell apart");
    }

    #[test]
    fn browser_split_over_two_scopes_is_one_app() {
        let apps = run(vec![
            p(6153, 1000, "chrome", &["/opt/google/chrome/chrome"], &format!("{APP}app-com.google.Chrome-6153.scope")),
            p(
                6175,
                6153,
                "chrome",
                &["/opt/google/chrome/chrome --type=zygote"],
                &format!("{APP}app-gnome-google\\x2dchrome-6153.scope"),
            ),
            p(
                6200,
                6175,
                "chrome",
                &["/opt/google/chrome/chrome --type=renderer --lang=en"],
                &format!("{APP}app-gnome-google\\x2dchrome-6153.scope"),
            ),
        ]);
        let chrome = app_of(&apps, 6153);
        assert_eq!(chrome.id, "desktop:com.google.Chrome");
        assert_eq!(chrome.kind, Kind::Desktop);
        assert_eq!(chrome.pids.len(), 3);
        assert_eq!(chrome.roots, vec![6153]);
    }

    #[test]
    fn what_is_built_on_chromium_is_not_chromium() {
        // Each of them opens a scope with the name of Chromium for its first process.
        let scope = |pid: i32| format!("{APP}app-org.chromium.Chromium-{pid}.scope");
        let menu = |name: &str, pid: i32| format!("{APP}app-gnome-{name}-{pid}.scope");
        let (code, opera) = ("/usr/share/code/code", "/usr/lib/opera-stable/opera");
        let apps = run(vec![
            p(100, 1000, "code", &[code], &scope(100)),
            p(101, 100, "code", &["/usr/share/code/code --type=zygote"], &menu("code", 100)),
            p(102, 100, "ffmpeg", &["/usr/bin/ffmpeg"], &scope(100)),
            p(200, 1000, "opera", &[opera], &scope(200)),
            p(201, 200, "opera", &["/usr/lib/opera-stable/opera --type=zygote"], &menu("opera", 200)),
            // Opened from a terminal, so that no other scope says what it is.
            p(300, 900, "slack", &["/usr/lib/slack/slack"], &scope(300)),
            // Runs with the Electron of the system, which has the name of no program.
            p(400, 1000, "electron39", &["/usr/lib/electron39/electron39", "/usr/lib/notes.asar"], &scope(400)),
            p(401, 400, "electron39", &["/usr/lib/electron39/electron39"], &menu("org.example.Notes", 400)),
            p(500, 1000, "chromium", &["/usr/lib/chromium/chromium"], &scope(500)),
            p(600, 1000, "chrome", &["/home/ana/chrome-linux/chrome"], &scope(600)),
        ]);
        let app = |pid| (app_of(&apps, pid).id.as_str(), app_of(&apps, pid).pids.as_slice());
        assert_eq!(app(100), ("desktop:code", &[100, 101, 102][..]));
        assert_eq!(app(200), ("desktop:opera", &[200, 201][..]));
        assert_eq!(app(300), ("desktop:slack", &[300][..]));
        assert_eq!(app(400), ("desktop:org.example.Notes", &[400, 401][..]));
        assert_eq!(app(500), ("desktop:org.chromium.Chromium", &[500, 600][..]), "the browser itself");
    }

    #[test]
    fn two_windows_of_the_same_app_are_one_app() {
        let apps = run(vec![
            p(70, 1000, "gedit", &["/usr/bin/gedit"], &format!("{APP}app-gnome-org.gnome.gedit-70.scope")),
            p(80, 1000, "gedit", &["/usr/bin/gedit"], &format!("{APP}app-gnome-org.gnome.gedit-80.scope")),
        ]);
        assert_eq!(app_of(&apps, 70).pids, vec![70, 80]);
        assert_eq!(app_of(&apps, 70).roots, vec![70, 80]);
    }

    #[test]
    fn a_flatpak_app_has_the_id_of_its_menu_entry() {
        // The number is a random one, and may be too big for a PID.
        for number in [80, 4034519513_u32] {
            let own = format!("{APP}app-flatpak-org.telegram.desktop-{number}.scope");
            let apps = run(vec![
                p(70, 1000, "bwrap", &["/usr/bin/bwrap"], &own),
                p(80, 1000, "gedit", &["/usr/bin/gedit"], &format!("{APP}app-gnome-org.gnome.gedit-80.scope")),
            ]);
            assert_eq!(app_of(&apps, 70).id, "desktop:org.telegram.desktop", "{number}");
        }
    }

    #[test]
    fn program_in_the_editor_terminal_is_not_the_editor() {
        let scope = format!("{APP}app-com.example.Editor-100.scope");
        let apps = run(vec![
            p(100, 1000, "code", &["/usr/share/code/code"], &scope),
            tty(p(101, 100, "bash", &["/usr/bin/bash", "--init-file", "/usr/share/code/shell.sh"], &scope), PTS1),
            tty(p(102, 101, "claude", &["claude", "--continue"], &scope), PTS1),
            tty(p(103, 102, "python3", &["/usr/bin/python3", "/home/ana/mcp/server.py"], &scope), PTS1),
            p(104, 102, "node", &["/usr/bin/node", "/home/ana/x/index.js"], &scope),
        ]);
        assert_eq!(app_of(&apps, 101).id, "desktop:com.example.Editor");
        let claude = app_of(&apps, 102);
        assert_eq!(claude.id, "program:claude");
        assert_eq!(claude.pids, vec![102, 103, 104]);
    }

    #[test]
    fn the_same_terminal_program_twice_is_one_app() {
        let apps = run(vec![
            p(200, 900, "tmux: server", &["tmux"], &format!("{APP}run-1.scope")),
            tty(p(201, 200, "bash", &["-bash"], &format!("{APP}tmux-spawn-1.scope")), PTS1),
            tty(p(202, 201, "claude", &["claude"], &format!("{APP}run-r1.scope")), PTS1),
            tty(p(211, 200, "bash", &["-bash"], &format!("{APP}tmux-spawn-2.scope")), PTS2),
            tty(p(212, 211, "claude", &["claude"], &format!("{APP}run-r2.scope")), PTS2),
        ]);
        assert_eq!(app_of(&apps, 202).pids, vec![202, 212]);
        assert_eq!(app_of(&apps, 201).id, "program:tmux");
    }

    #[test]
    fn what_the_user_types_was_opened_by_the_app_with_the_terminal() {
        let editor = format!("{APP}app-com.example.Editor-100.scope");
        let terminal = format!("{APP}app-org.example.Terminal-110.scope");
        let session = |pid, shell, scope: &str, tty_nr| {
            // The shell, with a program that got a scope of its own.
            let own = format!("{APP}run-{pid}.scope");
            [
                tty(p(shell, if scope == editor { 100 } else { 110 }, "bash", &["bash"], scope), tty_nr),
                tty(p(pid, shell, "claude", &["claude"], &own), tty_nr),
            ]
        };
        let mut procs = vec![
            p(100, 1000, "code", &["/usr/share/code/code"], &editor),
            p(110, 1000, "terminal", &["/usr/bin/terminal"], &terminal),
        ];
        procs.extend(session(120, 115, &terminal, PTS1));
        assert_eq!(app_of(&run(procs.clone()), 120).openers, ["desktop:org.example.Terminal"]);
        procs.extend(session(121, 116, &editor, PTS2));
        procs.extend(session(122, 117, &editor, PTS2 + 1));
        let apps = run(procs);
        let openers = ["desktop:com.example.Editor", "desktop:org.example.Terminal"];
        assert_eq!(app_of(&apps, 120).openers, openers, "the one with the most sessions first");
        assert!(app_of(&apps, 100).openers.is_empty(), "everything on the menu is opened by the same shell");
    }

    #[test]
    fn what_nobody_typed_has_no_opener() {
        let id = "4d9a82ddc130ef977e86bd99dfb7e3e0ea6e1f01f053db6a1ed6346430aa3837";
        let session = "/user.slice/user-1000.slice/session-3.scope";
        let apps = run(vec![
            p(400, 1, "containerd-shim", &["/usr/bin/containerd-shim-runc-v2"], "/system.slice/containerd.service"),
            // `docker run -it`: the terminal is inside the container.
            tty(p(401, 400, "app", &["app"], &format!("/system.slice/docker-{id}.scope")), PTS1),
            p(500, 1, "gdm3", &["/usr/sbin/gdm3"], "/system.slice/gdm.service"),
            tty(p(502, 500, "Xorg", &["/usr/lib/xorg/Xorg", "vt2"], session), 4 << 8 | 2),
            // `systemd-run --pty`
            tty(p(600, 900, "tool", &["/usr/bin/tool"], &format!("{APP}run-9.scope")), PTS2),
        ]);
        for app in &apps {
            assert!(app.openers.is_empty(), "{}: {:?}", app.id, app.openers);
        }
    }

    #[test]
    fn a_program_is_as_old_as_its_oldest_process() {
        let scope = format!("{APP}run-1.scope");
        let aged = |pid, age| Proc { age, ..p(pid, 900, "tool", &["tool"], &scope) };
        assert_eq!(app_of(&run(vec![aged(700, 60), aged(701, 7200), aged(702, 5)]), 700).age, 7200);
    }

    #[test]
    fn a_dev_server_started_by_npm_stays_with_npm() {
        let scope = format!("{APP}vte-spawn-1.scope");
        let apps = run(vec![
            tty(p(300, 1000, "bash", &["bash"], &scope), PTS1),
            tty(p(301, 300, "npm run dev", &["npm run dev"], &scope), PTS1),
            tty(p(302, 301, "sh", &["sh", "-c", "vite --port 3000"], &scope), PTS1),
            tty(p(303, 302, "node", &["node", "/srv/app/node_modules/.bin/vite", "--port", "3000"], &scope), PTS1),
        ]);
        assert_eq!(app_of(&apps, 301).id, "program:npm");
        assert_eq!(app_of(&apps, 301).pids, vec![301, 302, 303]);
    }

    #[test]
    fn containers_are_separate_from_each_other_and_from_docker() {
        let a = "4d9a82ddc130ef977e86bd99dfb7e3e0ea6e1f01f053db6a1ed6346430aa3837";
        let b = "8710e080b4b1bdf91a4f6d1c33ba5f22c56666aa0c04bace6449d304d5a2de94";
        let apps = run(vec![
            p(400, 1, "containerd-shim", &["/usr/bin/containerd-shim-runc-v2"], "/system.slice/containerd.service"),
            p(401, 400, "tini", &["/tini", "--", "app"], &format!("/system.slice/docker-{a}.scope")),
            p(402, 401, "app", &["app"], &format!("/system.slice/docker-{a}.scope")),
            p(403, 400, "postgres", &["postgres"], &format!("/docker/{b}")),
        ]);
        assert_eq!(app_of(&apps, 401).id, "container:4d9a82ddc130");
        assert_eq!(app_of(&apps, 401).pids, vec![401, 402]);
        assert_eq!(app_of(&apps, 403).id, "container:8710e080b4b1");
        assert_eq!(app_of(&apps, 403).kind, Kind::Container);
        assert_eq!(app_of(&apps, 400).id, "service:containerd");
    }

    #[test]
    fn display_server_is_not_hidden_inside_the_login_manager() {
        let apps = run(vec![
            p(500, 1, "gdm3", &["/usr/sbin/gdm3"], "/system.slice/gdm.service"),
            p(501, 500, "gdm-session-wor", &["gdm-session-worker"], "/user.slice/user-1000.slice/session-3.scope"),
            tty(
                p(502, 501, "Xorg", &["/usr/lib/xorg/Xorg", "vt2"], "/user.slice/user-1000.slice/session-3.scope"),
                4 << 8 | 2,
            ),
        ]);
        assert_eq!(app_of(&apps, 501).id, "service:gdm");
        assert_eq!(app_of(&apps, 502).id, "program:Xorg");
    }

    /// Desktops that leave systemd out of it have everything in the scope of the session, below the login screen.
    fn light_desktop(started: Vec<Proc>) -> Vec<App> {
        let mut procs = vec![
            p(500, 1, "lightdm", &["/usr/sbin/lightdm"], "/system.slice/lightdm.service"),
            p(501, 500, "lightdm", &["lightdm", "--session-child", "12", "19"], SESSION),
        ];
        procs.extend(started);
        run(procs)
    }
    fn ids<const N: usize>(apps: &[App], pids: [i32; N]) -> [&str; N] {
        pids.map(|pid| app_of(apps, pid).id.as_str())
    }

    #[test]
    fn a_light_desktop_is_not_hidden_inside_the_login_manager() {
        let plugin = "/usr/lib/xfce4/panel/wrapper-2.0";
        let apps = light_desktop(vec![
            p(510, 501, "xfce4-session", &["/usr/bin/xfce4-session"], SESSION),
            p(520, 510, "xfwm4", &["/usr/bin/xfwm4"], SESSION),
            p(530, 510, "xfce4-panel", &["/usr/bin/xfce4-panel"], SESSION),
            p(531, 530, "panel-6-systray", &[plugin, "/usr/lib/xfce4/panel/plugins/libsystray.so", "6"], SESSION),
            p(540, 510, "Thunar", &["/usr/bin/thunar", "--daemon"], SESSION),
            p(550, 1, "firefox", &["/usr/lib/firefox/firefox"], SESSION),
        ]);
        assert_eq!(
            ids(&apps, [501, 510, 520, 530, 531, 540, 550]),
            [
                "service:lightdm",
                "program:xfce4-session",
                "program:xfwm4",
                "program:xfce4-panel",
                "program:xfce4-panel",
                "program:thunar",
                "program:firefox"
            ]
        );
    }

    #[test]
    fn what_a_window_manager_opens_is_not_a_part_of_it() {
        // The first name is cut at 15 characters, the second keeps what it opens as its children.
        for (comm, exe) in [("cinnamon-sessio", "cinnamon-session-binary"), ("dwm", "dwm")] {
            let apps = light_desktop(vec![
                p(510, 501, comm, &[&format!("/usr/bin/{exe}")], SESSION),
                p(520, 510, "firefox", &["/usr/lib/firefox/firefox"], SESSION),
                p(521, 520, "Web Content", &["/usr/lib/firefox/firefox", "-contentproc"], SESSION),
            ]);
            let manager = format!("program:{exe}");
            assert_eq!(ids(&apps, [510, 520, 521]), [&manager, "program:firefox", "program:firefox"]);
        }
    }

    #[test]
    fn a_compositor_has_its_name_also_when_systemd_starts_it() {
        let unit = "/user.slice/user-1000.slice/user@1000.service/session.slice/wayland-wm@hyprland.desktop.service";
        let apps = run(vec![
            p(70, 900, "Hyprland", &["/usr/bin/Hyprland"], unit),
            p(71, 70, "waybar", &["/usr/bin/waybar"], unit),
        ]);
        assert_eq!(ids(&apps, [70, 71]), ["program:Hyprland", "program:waybar"]);
    }

    #[test]
    fn a_shell_that_runs_one_command_has_the_name_of_what_runs() {
        let shell = |pid, command: &str| p(pid, 510, "sh", &["/bin/sh", "-c", command], SESSION);
        let apps = light_desktop(vec![
            p(510, 501, "i3", &["i3"], SESSION),
            shell(520, "TOKEN=abc nm-applet --indicator"),
            p(521, 520, "nm-applet", &["nm-applet", "--indicator"], SESSION),
            // What a loop runs changes all the time, and so would its name.
            shell(530, "while true; do sleep 60; done"),
            p(531, 530, "sleep", &["sleep", "60"], SESSION),
            shell(540, "redshift | logger"),
            p(541, 540, "redshift", &["redshift"], SESSION),
            p(542, 540, "logger", &["logger"], SESSION),
        ]);
        let tray = "program:nm-applet";
        assert_eq!(ids(&apps, [520, 521, 530, 531, 541]), [tray, tray, "program:sh", "program:sh", "program:sh"]);
    }

    #[test]
    fn what_the_message_bus_opens_is_not_a_part_of_it() {
        let bus = "/user.slice/user-1000.slice/user@1000.service/session.slice/dbus.service";
        let apps = run(vec![
            p(60, 900, "dbus-daemon", &["/usr/bin/dbus-daemon", "--session"], bus),
            p(61, 900, "nautilus", &["/usr/bin/nautilus", "--gapplication-service"], bus),
            p(62, 61, "thumbnailer", &["/usr/bin/thumbnailer"], bus),
        ]);
        assert_eq!(ids(&apps, [60, 61, 62]), ["user-service:dbus", "program:nautilus", "program:nautilus"]);
    }

    #[test]
    fn a_system_without_systemd_does_not_have_everything_in_one_program() {
        let init = p(1, 0, "init", &["/sbin/init"], "/");
        let apps = group(
            &[init, p(60, 1, "sshd", &["/usr/sbin/sshd"], "/"), p(61, 1, "firefox", &["/usr/bin/firefox"], "/1")],
            &Cgroups::default(),
        );
        assert_eq!(ids(&apps, [1, 60, 61]), ["program:init", "program:sshd", "program:firefox"]);
    }

    #[test]
    fn the_name_of_the_desktop_is_not_a_part_of_the_name_of_an_app() {
        // uwsm: `app-<desktop>-<app>-<random>.scope`, and the same with `@` for a service.
        for unit in [
            "app-Hyprland-org.example.Editor-1f0c22d8.scope",
            "app-sway-org.example.Editor-12345678.scope",
            "app-Hyprland-org.example.Editor@1f0c22d8.service",
            "app-org.example.Editor-1f0c22d8.scope",
        ] {
            let apps = run(vec![p(70, 900, "editor", &["/usr/bin/editor"], &format!("{APP}{unit}"))]);
            assert_eq!(app_of(&apps, 70).id, "desktop:org.example.Editor", "{unit}");
        }
    }

    #[test]
    fn background_programs_are_named_after_what_they_run() {
        // args, comm, expected program name
        let cases: &[(&[&str], &str, &str)] = &[
            (&["/usr/bin/python3", "-u", "/usr/bin/update-manager", "--no-update"], "update-manager", "update-manager"),
            (&["/usr/bin/python3", "-m", "http.server", "8000"], "python3", "http.server"),
            (&["/usr/bin/node", "/srv/app/node_modules/.bin/vite"], "node", "vite"),
            (&["/usr/bin/java", "-Xmx1g", "-jar", "/opt/tool.jar"], "java", "tool.jar"),
            (&["/usr/bin/python3"], "python3", "python3"),
            (&["bash", "/home/ana/bin/backup.sh"], "bash", "backup.sh"),
            (&["sudo", "-u", "postgres", "psql"], "sudo", "psql"),
            (&["nginx: worker process", ""], "nginx", "nginx"),
            (&["/usr/bin/node", "/srv/billing/dist/index.js"], "node", "billing"),
            (&["/usr/bin/python3", "/home/ana/main.py"], "python3", "main.py"),
            // A package says more than the script inside it.
            (&["/usr/bin/node", "/srv/x/node_modules/playwright-core/lib/cliDaemon.js"], "node", "playwright-core"),
            (&["/usr/bin/node", "/srv/x/node_modules/@playwright/mcp/cli.js", "--isolated"], "node", "@playwright/mcp"),
            (&["/usr/bin/node", "/srv/x/node_modules/a/node_modules/b/x.js"], "node", "b"),
            (&["/usr/bin/node", "node_modules/tool.js"], "node", "tool.js"),
        ];
        for (args, comm, want) in cases {
            let apps = run(vec![p(600, 900, comm, args, &format!("{APP}run-9.scope"))]);
            assert_eq!(app_of(&apps, 600).id, format!("program:{want}"), "{args:?}");
        }
        // The real file is a version number, so the command name is the better answer.
        let mut versioned = p(601, 900, "claude", &["claude"], &format!("{APP}run-9.scope"));
        versioned.exe = Some("/home/ana/.local/share/claude/versions/2.1.358".into());
        assert_eq!(app_of(&run(vec![versioned]), 601).id, "program:claude");
        // Updated on disk while running.
        let mut deleted = p(602, 900, "tool", &["/usr/bin/tool"], &format!("{APP}run-9.scope"));
        deleted.exe = Some("/usr/bin/tool (deleted)".into());
        assert_eq!(app_of(&run(vec![deleted]), 602).id, "program:tool");
    }

    #[test]
    fn parts_tell_what_weighs_inside_an_app() {
        let scope = format!("{APP}app-com.example.Editor-100.scope");
        let code = "/usr/share/code/code";
        let apps = run(vec![
            mem(p(100, 1000, "code", &[code], &scope), 200),
            mem(p(110, 100, "code", &["/usr/share/code/code --type=renderer --user-data-dir=/x"], &scope), 400),
            mem(p(111, 100, "code", &["/usr/share/code/code --type=renderer --extension-process"], &scope), 30),
            mem(
                p(
                    120,
                    100,
                    "code",
                    &[code, "/home/ana/.vscode/extensions/ms-python.vscode-pylance-2026.4.1/dist/server.bundle.js"],
                    &scope,
                ),
                1800,
            ),
            mem(
                p(
                    130,
                    100,
                    "code",
                    &[code, "/usr/share/code/resources/app/extensions/node_modules/typescript/lib/tsserver.js"],
                    &scope,
                ),
                100,
            ),
            mem(
                p(
                    131,
                    100,
                    "code",
                    &[code, "/usr/share/code/resources/app/extensions/node_modules/typescript/lib/tsserver.js"],
                    &scope,
                ),
                50,
            ),
        ]);
        let editor = app_of(&apps, 100);
        assert_eq!(editor.mem, 2580 * MB);
        let parts: Vec<(&str, u64)> = editor.parts.iter().map(|p| (p.key.as_str(), p.mem / MB)).collect();
        assert_eq!(
            parts,
            [
                ("extension:ms-python.vscode-pylance", 1800),
                ("window", 400),
                ("main", 200),
                ("typescript", 150),
                ("extension", 30)
            ]
        );
    }

    #[test]
    fn a_program_that_runs_in_several_folders_has_a_part_for_each() {
        let scope = format!("{APP}run-1.scope");
        let within = |folder: &str, proc: Proc| Proc { cwd: Some(folder.into()), ..proc };
        let session = |pid, tty_nr, folder: &str, mb| {
            within(folder, mem(tty(p(pid, 900, "claude", &["claude"], &scope), tty_nr), mb))
        };
        // Started by the first session, and works somewhere else.
        let helper = within("/", mem(p(210, 200, "node", &["node", "/srv/tool.js"], &scope), 900));
        let parts = |procs: Vec<Proc>| -> Vec<(String, u64, Vec<i32>)> {
            let apps = run(procs);
            app_of(&apps, 200).parts.iter().map(|p| (p.key.clone(), p.mem / MB, p.pids.clone())).collect()
        };
        let several = vec![
            session(200, PTS1, "~/work/site", 200),
            helper.clone(),
            session(220, PTS2, "~/work/app", 300),
            session(230, PTS2, "~/work/app", 50),
        ];
        assert_eq!(
            parts(several),
            [("folder:~/work/site".into(), 1100, vec![200, 210]), ("folder:~/work/app".into(), 350, vec![220, 230])]
        );

        let usual = [("tool.js".into(), 900, vec![210]), ("main".into(), 500, vec![200, 220])];
        let same = vec![session(200, PTS1, "~/work", 200), helper.clone(), session(220, PTS2, "~/work", 300)];
        assert_eq!(parts(same), usual, "one folder says nothing new");
        let mut hidden = session(220, PTS2, "", 300);
        hidden.cwd = None;
        assert_eq!(parts(vec![session(200, PTS1, "~/work", 200), helper, hidden]), usual, "a session of another user");

        let window =
            |pid| p(pid, 1000, "gedit", &["/usr/bin/gedit"], &format!("{APP}app-gnome-org.gnome.gedit-{pid}.scope"));
        let apps = run(vec![within("~/a", window(70)), within("~/b", window(80))]);
        assert_eq!(app_of(&apps, 70).parts[0].key, "main", "people do not start menu entries in a folder");
    }

    #[test]
    fn a_session_left_alone_for_an_hour_says_so() {
        let scope = format!("{APP}run-1.scope");
        let session = |pid, folder: &str, unused| Proc {
            cwd: Some(folder.into()),
            unused,
            ..tty(p(pid, 900, "claude", &["claude"], &scope), PTS1)
        };
        let busy = |proc: Proc, cpu| Proc { cpu, ..proc };
        let unused = |procs: Vec<Proc>| app_of(&run(procs), 200).unused;
        assert_eq!(unused(vec![session(200, "~/a", Some(3599))]), None);
        assert_eq!(unused(vec![busy(session(200, "~/a", Some(3600)), 0.4)]), Some(3600));
        assert_eq!(unused(vec![busy(session(200, "~/a", Some(3600)), 0.5)]), None, "it works on its own");
        let two = |other| vec![session(200, "~/a", Some(9000)), session(201, "~/a", other)];
        assert_eq!(unused(two(Some(4000))), Some(4000), "the last one that was used");
        assert_eq!(unused(two(None)), None, "one of them does not wait for keys");

        let mut procs: Vec<Proc> = [(200, "~/a", 18_000), (210, "~/b", 18_000), (220, "~/c", 60)]
            .map(|(pid, folder, last)| session(pid, folder, Some(last)))
            .into();
        procs.push(busy(p(211, 210, "node", &["node", "/srv/tool.js"], &scope), 0.5));
        let apps = run(procs);
        let mut parts: Vec<_> = app_of(&apps, 200).parts.iter().map(|p| (p.key.as_str(), p.unused)).collect();
        parts.sort_unstable();
        assert_eq!(parts, [("folder:~/a", Some(18_000)), ("folder:~/b", None), ("folder:~/c", None)]);
    }

    #[test]
    fn weight_follows_the_worse_of_memory_and_cpu() {
        let app = |mem, cpu| App { cpu, mem, ..Default::default() };
        for (mem, cpu, want) in [
            (100, 15.0, Weight::High),
            (100, 0.0, Weight::High),
            (99, 14.9, Weight::Medium),
            (0, 5.0, Weight::Medium),
            (30, 0.0, Weight::Medium),
            (29, 4.9, Weight::Low),
        ] {
            assert_eq!(app(mem, cpu).weight(1000), want, "mem {mem}/1000 cpu {cpu}");
        }
    }

    #[test]
    fn unreadable_service_memory_comes_from_its_cgroup() {
        let mut procs = base();
        let unit = "/system.slice/system-postgresql.slice/postgresql@18-main.service";
        procs.push(p(700, 1, "postgres", &["postgres"], unit));
        procs.push(p(701, 700, "postgres", &["postgres: checkpointer"], unit));
        let mem = HashMap::from([(unit.to_string(), (60 * MB, 24 * MB))]);
        let apps = group(&procs, &Cgroups { mem, ..Default::default() });
        assert_eq!(app_of(&apps, 700).id, "service:postgresql@18-main");
        assert_eq!((app_of(&apps, 700).mem, app_of(&apps, 700).swap), (84 * MB, 24 * MB));
    }

    #[test]
    fn a_program_knows_how_much_of_its_memory_is_in_swap() {
        let scope = format!("{APP}run-1.scope");
        let swapped = |pid, mb, swap| Proc { swap: swap * MB, ..mem(p(pid, 900, "tool", &["tool"], &scope), mb) };
        let apps = run(vec![swapped(700, 100, 60), swapped(701, 60, 20)]);
        let tool = app_of(&apps, 700);
        assert_eq!((tool.mem, tool.swap), (160 * MB, 80 * MB), "the total already has the swap in it");
        assert_eq!(tool.swap_share(), 50.0);
        assert_eq!(app_of(&apps, 1).swap_share(), 0.0);
    }

    #[test]
    fn orphans_and_ppid_loops_do_not_hang_or_disappear() {
        let mut a = p(800, 801, "a", &["/usr/bin/a"], "/user.slice/session-1.scope");
        a.ppid = 801;
        let b = p(801, 800, "b", &["/usr/bin/b"], "/user.slice/session-1.scope");
        let orphan = p(810, 99999, "lost", &["/usr/bin/lost"], "/user.slice/session-1.scope");
        let apps = run(vec![a, b, orphan]);
        assert_eq!(app_of(&apps, 810).id, "program:lost");
    }
}
