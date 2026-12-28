//! Which program listens on which port of this machine.

use crate::group::{Proc, leaf};
use crate::names::run;
use crate::ui::Reading;
use std::collections::{BTreeSet, HashMap};
use std::process::Command;

/// Ports in order, by app id. `published` has the ports that lead to each container. Runs `ss`, so keep it off the
/// screen thread.
pub fn ports(reading: &Reading, published: &HashMap<String, Vec<u16>>) -> HashMap<String, Vec<u16>> {
    by_app(&run(Command::new("timeout").args(["2", "ss", "-ltnpH", "--cgroup"])), reading, published)
}

fn by_app(listening: &str, reading: &Reading, published: &HashMap<String, Vec<u16>>) -> HashMap<String, Vec<u16>> {
    let procs: HashMap<i32, &Proc> = reading.snapshot.procs.iter().map(|p| (p.pid, p)).collect();
    let ids: HashMap<i32, &str> =
        reading.apps.iter().flat_map(|app| app.pids.iter().map(|pid| (*pid, app.id.as_str()))).collect();
    let mut found: HashMap<&str, BTreeSet<u16>> = HashMap::new();
    for (id, ports) in published {
        found.entry(id).or_default().extend(ports);
    }
    for (port, pids, cgroup) in listening.lines().filter_map(read_line) {
        let mut holders: Vec<&Proc> = pids.iter().filter_map(|pid| procs.get(pid).copied()).collect();
        // `ss` names the processes that telltop can look into. Of the others, not even the executable is known here.
        if pids.is_empty() && !cgroup.is_empty() {
            holders.extend(procs.values().filter(|p| p.exe.is_none() && p.cgroup == cgroup));
        }
        // systemd keeps the socket that it opened for somebody else.
        if holders.iter().any(|p| p.comm != "systemd") {
            holders.retain(|p| p.comm != "systemd");
        }
        let mut owners: Vec<&str> = holders.iter().filter_map(|p| ids.get(&p.pid).copied()).collect();
        // Nothing runs in `ssh.socket`. It is there for `ssh.service`, which may start only with the first visitor.
        if owners.is_empty()
            && let Some(unit) = leaf(cgroup).strip_suffix(".socket")
        {
            let service = format!("service:{unit}");
            let service = reading.apps.iter().find(|app| app.id == service).map(|app| app.id.as_str());
            owners.extend(service.or(ids.get(&1).copied()));
        }
        for id in owners {
            // Docker listens in the name of its containers.
            if !id.ends_with("service:docker") || !published.values().flatten().any(|taken| *taken == port) {
                found.entry(id).or_default().insert(port);
            }
        }
    }
    found.into_iter().map(|(id, ports)| (id.to_string(), ports.into_iter().collect())).collect()
}

/// Port, processes and cgroup of a line such as
/// `LISTEN 0 511 127.0.0.1:3000 0.0.0.0:* users:(("node",pid=70,fd=42)) cgroup:/user.slice/vte-spawn-1.scope`.
fn read_line(line: &str) -> Option<(u16, Vec<i32>, &str)> {
    let port = line.split_whitespace().nth(3)?.rsplit(':').next()?.parse().ok()?;
    let pids = line.split("pid=").skip(1).filter_map(|rest| rest.split(',').next()?.parse().ok()).collect();
    // Without systemd everything is in the root cgroup, which says nothing.
    let cgroup = line.rsplit_once(" cgroup:").map_or("", |(_, path)| path.trim_end()).trim_end_matches('/');
    Some((port, pids, cgroup))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{Collector, Snapshot};
    use crate::group::{Proc, group};
    use std::net::TcpListener;

    fn read(snapshot: Snapshot) -> Reading {
        let apps = group(&snapshot.procs, &snapshot.cgroup_mem);
        Reading { snapshot, apps }
    }

    /// A machine with a bit of everything: services, a container, and a terminal with programs of the user and of root.
    fn machine() -> Reading {
        let terminal = "/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-1.scope";
        let proc = |pid, ppid, name: &str, cgroup: &str| Proc {
            pid,
            ppid,
            comm: name.into(),
            args: vec![name.into()],
            cgroup: cgroup.into(),
            ..Default::default()
        };
        let of_root = |pid, ppid, name| Proc { tty: 136 << 8 | 1, ..proc(pid, ppid, name, terminal) };
        let typed = |pid, ppid, name| Proc { exe: Some(format!("/usr/bin/{name}")), ..of_root(pid, ppid, name) };
        let id = "4d9a82ddc130ef977e86bd99dfb7e3e0ea6e1f01f053db6a1ed6346430aa3837";
        let procs = vec![
            proc(1, 0, "systemd", "/init.scope"),
            proc(2, 0, "kthreadd", "/"),
            proc(3, 1, "ended", ""),
            proc(20, 1, "sshd", "/system.slice/ssh.service"),
            proc(30, 1, "dockerd", "/system.slice/docker.service"),
            proc(40, 1, "postgres", "/system.slice/system-postgresql.slice/postgresql@18-main.service"),
            proc(41, 40, "postgres", "/system.slice/system-postgresql.slice/postgresql@18-main.service"),
            proc(50, 1, "postgres", &format!("/system.slice/docker-{id}.scope")),
            typed(60, 1, "bash"),
            typed(61, 60, "vite"),
            typed(62, 61, "esbuild"),
            of_root(63, 60, "caddy"),
        ];
        read(Snapshot { procs, ..Default::default() })
    }

    fn found(listening: &str) -> Vec<(String, Vec<u16>)> {
        let published = HashMap::from([("container:4d9a82ddc130".to_string(), vec![55432])]);
        let mut found: Vec<_> = by_app(listening, &machine(), &published).into_iter().collect();
        found.sort_unstable();
        found
    }
    /// `users` as `ss` prints it, empty when the process belongs to somebody else.
    fn line(address: &str, users: &str, cgroup: &str) -> String {
        format!("LISTEN 0      4096     {address}      0.0.0.0:* {users} cgroup:{cgroup}      \n")
    }
    fn is(id: &str, ports: &[u16]) -> (String, Vec<u16>) {
        (id.into(), ports.into())
    }

    #[test]
    fn a_service_is_found_by_the_cgroup_that_opened_the_port() {
        let postgres = "/system.slice/system-postgresql.slice/postgresql@18-main.service";
        let listening = [
            line("0.0.0.0:5432", "", postgres),
            line("[::]:5432", "", postgres),
            line("127.0.0.1%lo:5431", "", postgres),
        ];
        assert_eq!(
            found(&listening.concat()),
            [is("container:4d9a82ddc130", &[55432]), is("service:postgresql@18-main", &[5431, 5432])],
            "the same port on IPv4 and IPv6 counts once"
        );
    }

    #[test]
    fn a_port_that_systemd_opened_belongs_to_the_service_behind_it() {
        let listening = [
            line("*:22", "", "/system.slice/ssh.socket"),
            // Starts with the first visitor.
            line("*:9090", "", "/system.slice/cockpit.socket"),
            // As root sees it.
            line("*:23", "users:((\"sshd\",pid=20,fd=3),(\"systemd\",pid=1,fd=99))", "/system.slice/remote.socket"),
        ];
        let found = found(&listening.concat());
        assert!(found.contains(&is("service:ssh", &[22, 23])), "{found:?}");
        assert!(found.contains(&is("program:systemd", &[9090])), "{found:?}");
    }

    #[test]
    fn a_port_that_docker_holds_for_a_container_belongs_to_the_container() {
        let listening = [
            line("127.0.0.1:55432", "", "/system.slice/docker.service"),
            line("127.0.0.1:2375", "", "/system.slice/docker.service"),
        ];
        assert_eq!(found(&listening.concat()), [is("container:4d9a82ddc130", &[55432]), is("service:docker", &[2375])]);
        assert_eq!(found(""), [is("container:4d9a82ddc130", &[55432])], "Docker may do without a socket");
    }

    #[test]
    fn programs_in_the_same_terminal_are_told_apart() {
        let terminal = "/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-1.scope";
        let listening = [
            line("127.0.0.1:5173", "users:((\"node (vite)\",pid=61,fd=42),(\"esbuild\",pid=62,fd=42))", terminal),
            line("127.0.0.1:4000", "users:((\"gone\",pid=999,fd=3))", terminal),
            // `sudo caddy run`: nobody but root sees the process, so it is not one of the user's.
            line("0.0.0.0:80", "", terminal),
        ];
        let found = found(&listening.concat());
        assert_eq!(
            found,
            [is("container:4d9a82ddc130", &[55432]), is("program:caddy", &[80]), is("program:vite", &[5173]),]
        );
    }

    #[test]
    fn what_cannot_be_read_is_left_out() {
        let odd = "\nLISTEN\nLISTEN 0 5 nonsense 0.0.0.0:*\nLISTEN 0 5 0.0.0.0:99999 0.0.0.0:* cgroup:/system.slice/ssh.service\n\
            LISTEN 0 5 0.0.0.0:81 0.0.0.0:*\nLISTEN 0 5 0.0.0.0:82 0.0.0.0:* cgroup:unreachable:1f\n\
            LISTEN 0 5 0.0.0.0:83 0.0.0.0:* cgroup:/\n";
        assert_eq!(found(odd), [is("container:4d9a82ddc130", &[55432])]);
    }

    #[test]
    fn a_server_that_just_started_is_found() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let reading = read(Collector::new().sample());
        let me = std::process::id() as i32;
        let mine = reading.apps.iter().find(|app| app.pids.contains(&me)).unwrap().id.clone();
        let ports = ports(&reading, &HashMap::new());
        assert!(ports.get(&mine).is_some_and(|ports| ports.contains(&port)), "{port} in {mine}: {ports:?}");
    }
}
