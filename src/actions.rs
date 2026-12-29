//! Closing programs: what may be closed, and how. Nothing here runs without the user's confirmation.

use crate::group::{App, DESKTOPS, Kind, Proc, container_id};
use crate::text::{Text, fill};
use rustix::io::Errno;
use rustix::process::{Pid, PidfdFlags, Signal, pidfd_open, pidfd_send_signal};
use std::collections::HashSet;

/// A process pinned by its start time, because the kernel reuses PIDs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Target {
    pub pid: i32,
    pub start: u64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verdict {
    /// Signal these first, `all` is what has to be gone in the end.
    Allowed { first: Vec<Target>, all: Vec<Target> },
    /// Never offered.
    Protected(Reason),
    /// Needs rights or tools telltop does not use on its own. The user can run these.
    Commands(Vec<String>),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    System,
    Session,
    RunsTelltop,
}

/// The user and process running telltop.
#[derive(Debug, Clone, Copy)]
pub struct Me {
    pub pid: i32,
    pub uid: u32,
}

/// Without these, or one of `DESKTOPS`, the session or the machine goes down. Names are cut at 15 characters, as the kernel
/// does.
pub const VITAL: [&str; 27] = [
    "systemd",
    "(sd-pam)",
    "systemd-logind",
    "dbus-daemon",
    "dbus-broker",
    "dbus-broker-lau",
    "Xorg",
    "Xwayland",
    "gnome-shell",
    "gnome-session-b",
    "gdm",
    "gdm3",
    "gdm-session-wor",
    "gdm-x-session",
    "gdm-wayland-ses",
    "kwin_wayland",
    "kwin_x11",
    "plasmashell",
    "ksmserver",
    // These two may start Plasma through systemd, which leaves nothing below them.
    "startplasma-way",
    "startplasma-x11",
    "sddm",
    "lightdm",
    "lxdm-binary",
    "greetd",
    "ly",
    "ly-dm",
];

/// Judges closing a whole app, or only the process `pid` in it. `name` is the container name when there is one.
pub fn verdict(app: &App, pid: Option<i32>, procs: &[Proc], name: &str, me: Me) -> Verdict {
    let all: Vec<&Proc> =
        procs.iter().filter(|p| pid.map_or_else(|| app.pids.contains(&p.pid), |pid| p.pid == pid)).collect();

    if app.kind == Kind::Kernel || all.iter().any(|p| p.pid == 1) {
        return Verdict::Protected(Reason::System);
    }
    let mine = ancestors(me.pid, procs);
    if all.iter().any(|p| mine.contains(&p.pid)) {
        return Verdict::Protected(Reason::RunsTelltop);
    }
    // A container may have a whole system in it, which is not this one.
    if app.kind != Kind::Container {
        let vital = vital(procs);
        if all.iter().any(|p| vital.contains(&p.pid)) {
            return Verdict::Protected(Reason::Session);
        }
    }

    let both = |tool: &str, what: &str| {
        Verdict::Commands(vec![format!("{tool} restart {what}"), format!("{tool} stop {what}")])
    };
    match (app.kind, app.id.split_once(':')) {
        (Kind::Container, _) => return both("docker", &quote(name)),
        (Kind::Service, Some(("user-service", unit))) if pid.is_none() => {
            return both("systemctl --user", &quote(unit));
        }
        (Kind::Service, Some((_, unit))) if pid.is_none() => return both("sudo systemctl", &quote(unit)),
        _ => {}
    }
    let first: Vec<&Proc> = all.iter().copied().filter(|p| pid.is_some() || app.roots.contains(&p.pid)).collect();
    if me.uid != 0 && all.iter().any(|p| p.uid != me.uid) {
        let pids: Vec<String> = first.iter().map(|p| p.pid.to_string()).collect();
        return Verdict::Commands(vec![format!("sudo kill {}", pids.join(" "))]);
    }
    let targets = |procs: Vec<&Proc>| procs.into_iter().map(|p| Target { pid: p.pid, start: p.start }).collect();
    Verdict::Allowed { first: targets(first), all: targets(all) }
}

/// What the session needs, and whatever it was started by: `xinit` takes the desktop along when it ends.
fn vital(procs: &[Proc]) -> HashSet<i32> {
    let named = |p: &&Proc| VITAL.contains(&p.comm.as_str()) || DESKTOPS.contains(&p.comm.as_str());
    let here = procs.iter().filter(|p| container_id(&p.cgroup).is_none());
    here.filter(named).flat_map(|p| ancestors(p.pid, procs)).collect()
}

/// `pid` itself and everything above it.
fn ancestors(pid: i32, procs: &[Proc]) -> HashSet<i32> {
    let mut found = HashSet::new();
    let mut next = Some(pid);
    while let Some(pid) = next.filter(|pid| found.insert(*pid)) {
        next = procs.iter().find(|p| p.pid == pid).map(|p| p.ppid);
    }
    found
}

/// The command is meant to be pasted into a shell.
fn quote(name: &str) -> String {
    let plain = |c: char| c.is_ascii_alphanumeric() || "-_.@:".contains(c);
    if name.chars().all(plain) { name.to_string() } else { format!("'{}'", name.replace('\'', r"'\''")) }
}

/// Asks the processes to end, or forces them. Returns how many were reached: those already gone do not count.
pub fn signal(targets: &[Target], force: bool, text: &Text) -> Result<usize, String> {
    let signal = if force { Signal::KILL } else { Signal::TERM };
    let mut reached = 0;
    let mut refused = None;
    for target in targets {
        // The descriptor pins one process. Checking the start time afterwards proves that it is the right one.
        let Some(fd) = Pid::from_raw(target.pid).and_then(|pid| pidfd_open(pid, PidfdFlags::empty()).ok()) else {
            continue;
        };
        let start = procfs::process::Process::new(target.pid).and_then(|p| p.stat()).map(|s| s.starttime);
        if start.ok() != Some(target.start) {
            continue;
        }
        match pidfd_send_signal(&fd, signal) {
            Ok(()) => reached += 1,
            Err(Errno::SRCH) => {}
            Err(Errno::PERM) => refused = Some(fill(text.not_allowed, &[&target.pid.to_string()])),
            Err(error) => refused = Some(format!("{}: {error}", target.pid)),
        }
    }
    refused.map_or(Ok(reached), Err)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::group::group;
    use std::os::unix::process::ExitStatusExt;
    use std::process::{Child, Command, Stdio};
    use std::time::Duration;

    const ME: Me = Me { pid: 500, uid: 1000 };
    const APP: &str = "/user.slice/user-1000.slice/user@1000.service/app.slice/";

    fn p(pid: i32, ppid: i32, uid: u32, comm: &str, cgroup: &str) -> Proc {
        Proc {
            pid,
            ppid,
            uid,
            start: pid as u64 * 10,
            comm: comm.into(),
            args: vec![comm.into()],
            cgroup: cgroup.into(),
            ..Default::default()
        }
    }
    fn machine() -> Vec<Proc> {
        vec![
            p(1, 0, 0, "systemd", "/init.scope"),
            p(2, 0, 0, "kthreadd", "/"),
            p(90, 1, 1000, "systemd", "/user.slice/user-1000.slice/user@1000.service/init.scope"),
            p(
                100,
                90,
                1000,
                "gnome-shell",
                "/user.slice/user-1000.slice/user@1000.service/session.slice/org.gnome.Shell@x11.service",
            ),
            p(200, 100, 1000, "browser", &format!("{APP}app-browser-200.scope")),
            p(201, 200, 1000, "browser", &format!("{APP}app-browser-200.scope")),
            p(202, 201, 1000, "browser", &format!("{APP}app-browser-200.scope")),
            p(300, 1, 33, "nginx", "/system.slice/nginx.service"),
            p(
                310,
                100,
                1000,
                "indexer",
                "/user.slice/user-1000.slice/user@1000.service/background.slice/indexer.service",
            ),
            p(320, 1, 0, "postgres", &format!("/system.slice/docker-{}.scope", "ab".repeat(32))),
            p(400, 100, 1000, "terminal", &format!("{APP}app-terminal-400.scope")),
            p(410, 400, 1000, "bash", &format!("{APP}app-terminal-400.scope")),
            p(500, 410, 1000, "telltop", &format!("{APP}app-terminal-400.scope")),
            p(600, 90, 0, "roottool", &format!("{APP}run-1.scope")),
        ]
    }
    fn judge(member: i32, only: Option<i32>, me: Me) -> Verdict {
        judge_in(&machine(), member, only, me)
    }
    fn judge_in(procs: &[Proc], member: i32, only: Option<i32>, me: Me) -> Verdict {
        let apps = group(procs, &Default::default());
        let app = apps.iter().find(|a| a.pids.contains(&member)).unwrap();
        verdict(app, only, procs, "shop-db", me)
    }
    fn target(pid: i32) -> Target {
        Target { pid, start: pid as u64 * 10 }
    }

    #[test]
    fn a_program_is_closed_from_its_root() {
        let want = Verdict::Allowed { first: vec![target(200)], all: vec![target(200), target(201), target(202)] };
        assert_eq!(judge(200, None, ME), want);
    }

    #[test]
    fn one_process_can_be_closed_alone() {
        assert_eq!(judge(200, Some(202), ME), Verdict::Allowed { first: vec![target(202)], all: vec![target(202)] });
    }

    #[test]
    fn what_keeps_the_machine_and_the_session_alive_is_protected() {
        for (pid, what) in [
            (1, "init"),
            (2, "kernel"),
            (90, "user manager"),
            (100, "desktop"),
            (500, "telltop"),
            (400, "its terminal"),
        ] {
            for only in [None, Some(pid)] {
                assert!(matches!(judge(pid, only, ME), Verdict::Protected(_)), "{what} {only:?}");
            }
            let root = Me { uid: 0, ..ME };
            assert!(matches!(judge(pid, None, root), Verdict::Protected(_)), "{what} as root");
        }
        assert!(matches!(judge(400, Some(410), ME), Verdict::Protected(_)), "the shell telltop was started from");
    }

    /// `startx`, typed on a text screen: nothing here has a unit of systemd.
    #[test]
    fn a_light_desktop_is_protected_with_all_that_it_was_started_by() {
        let session =
            |pid, ppid, uid, comm: &str| p(pid, ppid, uid, comm, "/user.slice/user-1000.slice/session-2.scope");
        let mut procs = machine();
        procs.extend([
            session(700, 1, 0, "login"),
            session(701, 700, 1000, "bash"),
            session(702, 701, 1000, "startx"),
            session(703, 702, 1000, "xinit"),
            session(704, 703, 1000, "Xorg"),
            session(710, 703, 1000, "i3"),
            session(720, 710, 1000, "i3bar"),
            session(730, 710, 1000, "dunst"),
        ]);
        let session = Verdict::Protected(Reason::Session);
        for pid in [700, 701, 702, 703, 704, 710] {
            for only in [None, Some(pid)] {
                assert_eq!(judge_in(&procs, pid, only, ME), session, "{pid} {only:?}");
            }
        }
        for pid in [720, 730] {
            assert!(matches!(judge_in(&procs, pid, None, ME), Verdict::Allowed { .. }), "{pid} can be started again");
        }
    }

    #[test]
    fn a_system_inside_a_container_is_not_the_session() {
        let id = "cd".repeat(32);
        let mut procs = machine();
        procs.extend([
            p(800, 1, 0, "containerd-shim", "/system.slice/containerd.service"),
            p(801, 800, 0, "systemd", &format!("/system.slice/docker-{id}.scope/init.scope")),
            p(802, 801, 0, "dbus-daemon", &format!("/system.slice/docker-{id}.scope/system.slice/dbus.service")),
        ]);
        let commands = |pid| match judge_in(&procs, pid, None, ME) {
            Verdict::Commands(commands) => commands,
            other => panic!("{other:?}"),
        };
        assert_eq!(commands(801), ["docker restart shop-db", "docker stop shop-db"]);
        assert_eq!(commands(800), ["sudo systemctl restart containerd", "sudo systemctl stop containerd"]);
    }

    #[test]
    fn services_containers_and_other_users_get_a_command_instead() {
        let commands = |verdict| match verdict {
            Verdict::Commands(c) => c,
            other => panic!("{other:?}"),
        };
        assert_eq!(commands(judge(300, None, ME)), ["sudo systemctl restart nginx", "sudo systemctl stop nginx"]);
        assert_eq!(
            commands(judge(310, None, ME)),
            ["systemctl --user restart indexer", "systemctl --user stop indexer"]
        );
        assert_eq!(commands(judge(320, None, ME)), ["docker restart shop-db", "docker stop shop-db"]);
        assert_eq!(commands(judge(600, None, ME)), ["sudo kill 600"]);
        assert_eq!(commands(judge(300, Some(300), ME)), ["sudo kill 300"]);
    }

    /// Ends with the test, also when the test fails.
    struct Kid(Child);
    impl Drop for Kid {
        fn drop(&mut self) {
            _ = self.0.kill();
            _ = self.0.wait();
        }
    }

    #[test]
    fn a_strange_name_cannot_become_a_second_command() {
        assert_eq!(quote("postgresql@18-main"), "postgresql@18-main");
        assert_eq!(quote("a; rm -rf ~"), "'a; rm -rf ~'");
        assert_eq!(quote("it's"), r"'it'\''s'");
    }

    fn spawn(script: &str) -> (Kid, Target) {
        let mut command = Command::new("sh");
        command.args(["-c", script]).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
        let child = Kid(command.spawn().unwrap());
        std::thread::sleep(Duration::from_millis(80));
        let pid = child.0.id() as i32;
        let start = procfs::process::Process::new(pid).unwrap().stat().unwrap().starttime;
        (child, Target { pid, start })
    }

    #[test]
    fn a_normal_process_ends_when_asked() {
        let (mut child, target) = spawn("exec sleep 30");
        assert_eq!(signal(&[target], false, Text::of("en")), Ok(1));
        assert_eq!(child.0.wait().unwrap().signal(), Some(15));
    }

    #[test]
    fn a_stubborn_process_only_ends_when_forced() {
        let (mut child, target) = spawn("trap '' TERM; while :; do sleep 0.05; done");
        assert_eq!(signal(&[target], false, Text::of("en")), Ok(1));
        std::thread::sleep(Duration::from_millis(150));
        assert!(child.0.try_wait().unwrap().is_none(), "survives the polite request");
        assert_eq!(signal(&[target], true, Text::of("en")), Ok(1));
        assert_eq!(child.0.wait().unwrap().signal(), Some(9));
    }

    #[test]
    fn a_reused_pid_is_left_alone() {
        let (mut child, target) = spawn("exec sleep 30");
        let earlier = Target { start: target.start - 1, ..target };
        assert_eq!(signal(&[earlier], true, Text::of("en")), Ok(0));
        assert!(child.0.try_wait().unwrap().is_none(), "the process that has the PID now keeps running");
        child.0.kill().unwrap();
        child.0.wait().unwrap();
        assert_eq!(signal(&[target], true, Text::of("en")), Ok(0), "already gone is not an error");
    }

    #[test]
    fn a_refusal_from_the_kernel_is_reported() {
        // PID 1 belongs to root. As root this test would really signal it, so it does not run there.
        if rustix::process::getuid().is_root() {
            return;
        }
        let start = procfs::process::Process::new(1).unwrap().stat().unwrap().starttime;
        assert!(signal(&[Target { pid: 1, start }], false, Text::of("en")).unwrap_err().contains("not allowed"));
    }
}
