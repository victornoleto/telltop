//! Which program listens on which port of this machine, and which one uses the network.

use crate::group::{BUSY_NET, Proc, leaf};
use crate::names::{answer, run};
use crate::ui::Reading;
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::net::{IpAddr, Ipv4Addr};
use std::process::Command;
use std::time::Instant;

/// Readings of the machine from one count of the connections to the next.
const COUNT_EVERY: u32 = 3;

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
    for Socket { local, pids, cgroup, .. } in listening.lines().filter_map(read_line) {
        let Some(port) = local.rsplit(':').next().and_then(|port| port.parse().ok()) else { continue };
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

/// Follows what each program moves over the network, in bytes per second. The kernel only counts it for TCP, so nobody
/// is named for a call or for a video over QUIC.
#[derive(Default)]
pub struct Traffic {
    pub by_process: HashMap<i32, f64>,
    /// What moves over connections whose process telltop cannot see.
    pub by_cgroup: HashMap<String, f64>,
    last: Option<Count>,
    /// Readings to let pass before the next count.
    wait: u32,
    /// The command is missing, too old or takes too long.
    off: bool,
}

/// What everything has moved so far.
struct Count {
    at: Instant,
    through_cards: u64,
    by_connection: HashMap<String, u64>,
}

impl Traffic {
    /// `speed` is what the network cards move now, and `through_cards` counts all that they have moved.
    pub fn follow(&mut self, speed: f64, through_cards: impl Fn() -> u64) {
        if !self.is_due(speed) {
            return;
        }
        let Some(listing) = connections() else {
            *self = Self { off: true, ..Self::default() };
            return;
        };
        // A download comes in bursts, so what the two are compared by has to be read at the same moment.
        let (through_cards, now) = (through_cards(), Instant::now());
        self.count(&listing, &bridges(), through_cards, now);
    }

    /// Only while there is something to explain. A lower limit ends it, so that the names do not come and go.
    fn is_due(&mut self, speed: f64) -> bool {
        let limit = if self.last.is_some() { BUSY_NET / 2.0 } else { BUSY_NET };
        if self.off || speed < limit {
            *self = Self { off: self.off, ..Self::default() };
            return false;
        }
        let due = self.wait == 0;
        self.wait = self.wait.saturating_sub(1);
        due
    }

    fn count(&mut self, listing: &str, bridges: &[(Ipv4Addr, Ipv4Addr)], through_cards: u64, at: Instant) {
        let before = self.last.take();
        let elapsed = before.as_ref().map_or(1.0, |before| (at - before.at).as_secs_f64().max(0.001));
        let mut by_connection = HashMap::new();
        let mut all = 0.0;
        self.by_process.clear();
        self.by_cgroup.clear();
        for socket in listing.lines().filter_map(read_line).filter(|socket| socket.leaves(bridges)) {
            let ends = format!("{} {}", socket.local, socket.peer);
            if let Some(before) = &before {
                // One that was not there has moved all of it since.
                let earlier = before.by_connection.get(&ends).copied().unwrap_or(0);
                let speed = socket.bytes.saturating_sub(earlier) as f64 / elapsed;
                all += speed;
                // More than one when a server shares it with its children.
                if let Some(pid) = socket.pids.first() {
                    *self.by_process.entry(*pid).or_default() += speed;
                } else if !socket.cgroup.is_empty() {
                    *self.by_cgroup.entry(socket.cgroup.into()).or_default() += speed;
                }
            }
            by_connection.insert(ends, socket.bytes);
        }
        if let Some(before) = &before {
            // Something in there never left the machine, and nothing says which part of it.
            if all > 1.5 * through_cards.saturating_sub(before.through_cards) as f64 / elapsed {
                self.by_process.clear();
                self.by_cgroup.clear();
            }
        }
        // Only two counts make a speed, so the second one does not wait.
        self.wait = if before.is_some() { COUNT_EVERY - 1 } else { 0 };
        self.last = Some(Count { at, through_cards, by_connection });
    }
}

fn connections() -> Option<String> {
    answer(Command::new("timeout").args(["1", "ss", "-tinpHO", "--cgroup"]))
}

/// Networks that lead to the containers and virtual machines of this machine and no further, with their masks: those of
/// the bridges without a network card.
fn bridges() -> Vec<(Ipv4Addr, Ipv4Addr)> {
    let has_card = |name: &str| fs::exists(format!("/sys/class/net/{name}/device")).unwrap_or(false);
    let ends_here = |name: &str| {
        let ports = fs::read_dir(format!("/sys/class/net/{name}/brif"));
        ports.is_ok_and(|ports| !ports.flatten().any(|port| has_card(&port.file_name().to_string_lossy())))
    };
    let routes = procfs::net::route().unwrap_or_default().into_iter();
    let direct = routes.filter(|route| route.gateway.is_unspecified() && !route.mask.is_unspecified());
    direct.filter(|route| ends_here(&route.iface)).map(|route| (route.destination, route.mask)).collect()
}

/// What a line of `ss` says, such as
/// `ESTAB 0 0 10.0.0.5:4000 1.2.3.4:443 users:(("node",pid=70,fd=42)) cgroup:/user.slice/vte-spawn-1.scope bytes_sent:90`.
struct Socket<'a> {
    local: &'a str,
    peer: &'a str,
    pids: Vec<i32>,
    cgroup: &'a str,
    /// Sent and received so far.
    bytes: u64,
}

fn read_line(line: &str) -> Option<Socket<'_>> {
    let mut ends = line.split_whitespace().skip(3);
    let (local, peer) = (ends.next()?, ends.next()?);
    let pids = line.split("pid=").skip(1).filter_map(|rest| rest.split(',').next()?.parse().ok()).collect();
    // From the end, because a program can put anything in its name.
    let last = |key: &str| line.rsplit_once(key).and_then(|(_, rest)| rest.split(' ').next()).unwrap_or("");
    let bytes = [" bytes_sent:", " bytes_received:"].iter().filter_map(|key| last(key).parse::<u64>().ok()).sum();
    // Without systemd everything is in the root cgroup, which says nothing.
    Some(Socket { local, peer, pids, cgroup: last(" cgroup:").trim_end_matches('/'), bytes })
}

impl Socket<'_> {
    /// True for one that leads to another machine. Programs of this one meet at the same address, and its containers are
    /// behind a bridge.
    fn leaves(&self, bridges: &[(Ipv4Addr, Ipv4Addr)]) -> bool {
        let (Some(local), Some(peer)) = (address(self.local), address(self.peer)) else { return false };
        let bridged = |peer: Ipv4Addr| bridges.iter().any(|(network, mask)| peer & *mask == *network);
        !peer.is_loopback() && peer != local && !matches!(peer, IpAddr::V4(peer) if bridged(peer))
    }
}

/// `[::ffff:10.0.0.5]:443` gives `10.0.0.5`, and `[fe80::5]%wlan0:443` gives `fe80::5`.
fn address(end: &str) -> Option<IpAddr> {
    let address = end.rsplit_once(':')?.0.split('%').next()?.trim_matches(['[', ']']);
    Some(address.parse::<IpAddr>().ok()?.to_canonical())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collect::{Collector, Snapshot};
    use crate::group::{Proc, group};
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::time::Duration;

    fn read(snapshot: Snapshot) -> Reading {
        let apps = group(&snapshot.procs, &snapshot.cgroups);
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

    const MB: u64 = 1 << 20;
    const BRIDGES: [(Ipv4Addr, Ipv4Addr); 1] = [(Ipv4Addr::new(172, 17, 0, 0), Ipv4Addr::new(255, 255, 0, 0))];

    /// As `ss` prints one that has sent and received this much so far. It leaves out what is zero.
    fn connection(local: &str, peer: &str, users: &str, sent: u64, received: u64) -> String {
        let terminal = "/user.slice/user-1000.slice/user@1000.service/app.slice/vte-spawn-1.scope";
        let received = if received > 0 { format!("bytes_received:{received} ") } else { String::new() };
        format!(
            "ESTAB 0      0      {local}    {peer}   users:(({users})) cgroup:{terminal} cubic wscale:9,10 rto:219 \
            rtt:18.4/3.4 mss:1408 bytes_sent:{sent} bytes_acked:{sent} {received}segs_out:50 send 6088978bps\n"
        )
    }
    /// What two counts say, two seconds apart, on a machine whose cards moved `through_cards` meanwhile.
    fn moved(before: &[String], after: &[String], through_cards: u64) -> Vec<(i32, f64)> {
        let (mut traffic, start) = (Traffic::default(), Instant::now());
        traffic.count(&before.concat(), &BRIDGES, 0, start);
        assert!(traffic.by_process.is_empty(), "one count says nothing");
        traffic.count(&after.concat(), &BRIDGES, through_cards, start + Duration::from_secs(2));
        let mut moved: Vec<_> = traffic.by_process.iter().map(|(pid, speed)| (*pid, speed / MB as f64)).collect();
        moved.sort_by_key(|(pid, _)| *pid);
        moved
    }

    #[test]
    fn a_program_uses_what_its_connections_moved_since_the_last_count() {
        let (old, new) = ("192.168.0.5:4000", "192.168.0.5:4001");
        let before = [
            connection(old, "1.2.3.4:443", "\"browser\",pid=61,fd=3", 900 * MB, 0),
            connection("192.168.0.5:4002", "1.2.3.4:443", "\"idle\",pid=62,fd=3", 7 * MB, 7 * MB),
        ];
        let after = [
            connection(old, "1.2.3.4:443", "\"browser\",pid=61,fd=3", 902 * MB, 4 * MB),
            connection(new, "[2800:3f0::200e]:443", "\"browser\",pid=61,fd=4", 0, 2 * MB),
            // The same addresses again, for another connection.
            connection("192.168.0.5:4002", "1.2.3.4:443", "\"idle\",pid=62,fd=3", MB, 0),
            // Shared by a server and its child.
            connection("192.168.0.5:80", "192.168.0.9:5000", "\"web\",pid=70,fd=3),(\"web\",pid=71,fd=3", 2 * MB, 0),
        ];
        assert_eq!(moved(&before, &after, 11 * MB), [(61, 4.0), (62, 0.0), (70, 1.0)]);
    }

    #[test]
    fn what_stays_on_this_machine_is_not_use_of_the_network() {
        let here = [
            ("127.0.0.1:4000", "127.0.0.1:5432"),
            ("127.0.0.1:4001", "127.0.0.53%lo:53"),
            ("[::1]:4000", "[::1]:5432"),
            ("[::ffff:127.0.0.1]:4000", "[::ffff:127.0.0.1]:5432"),
            ("192.168.0.5:4000", "192.168.0.5:5432"),
            // A container, which may be reached over IPv6 names of IPv4 addresses.
            ("172.17.0.1:4000", "172.17.0.2:5432"),
            ("[::ffff:172.17.0.1]:4000", "[::ffff:172.17.0.2]:5432"),
        ];
        let outside = [
            ("192.168.0.5:4000", "192.168.0.9:445"),
            ("[fe80::5]%wlan0:4000", "[fe80::9]%wlan0:445"),
            ("100.64.0.5:4000", "100.64.0.9:22"),
            ("192.168.0.5:4001", "172.18.0.2:443"),
        ];
        let moved = |ends: &[(&str, &str)]| {
            let all = |bytes: u64| {
                let users = |i: usize| format!("\"x\",pid={i},fd=3");
                let ends = ends.iter().enumerate();
                ends.map(|(i, (local, peer))| connection(local, peer, &users(i), bytes, 0)).collect::<Vec<_>>()
            };
            moved(&all(0), &all(2 * MB), 100 * MB).into_iter().filter(|(_, speed)| *speed == 1.0).count()
        };
        assert_eq!(moved(&here), 0);
        assert_eq!(moved(&outside), outside.len());
    }

    #[test]
    fn a_connection_of_somebody_else_is_known_by_its_cgroup() {
        let line = |cgroup: &str, bytes: u64| {
            format!("ESTAB 0 0 192.168.0.5:4000 1.2.3.4:443 cgroup:{cgroup} cubic bytes_sent:{bytes} segs_out:5\n")
        };
        for (cgroup, wanted) in [("/system.slice/apt.service", 1), ("/", 0), ("", 0)] {
            let (mut traffic, start) = (Traffic::default(), Instant::now());
            traffic.count(&line(cgroup, 0), &[], 0, start);
            traffic.count(&line(cgroup, 2 * MB), &[], 3 * MB, start + Duration::from_secs(2));
            assert!(traffic.by_process.is_empty());
            assert_eq!(traffic.by_cgroup.len(), wanted, "{cgroup:?}: {:?}", traffic.by_cgroup);
            assert!(traffic.by_cgroup.values().all(|speed| *speed == MB as f64));
        }
    }

    #[test]
    fn more_than_the_cards_moved_is_a_mistake_and_names_nobody() {
        let one = |bytes: u64| [connection("192.168.0.5:4000", "1.2.3.4:443", "\"x\",pid=61,fd=3", bytes, 0)];
        assert_eq!(moved(&one(0), &one(10 * MB), 7 * MB), [(61, 5.0)], "the two are not read at the same instant");
        assert_eq!(moved(&one(0), &one(10 * MB), 5 * MB), [], "something in there never left the machine");
    }

    #[test]
    fn connections_are_only_counted_while_there_is_something_to_explain() {
        let mut traffic = Traffic::default();
        let mut due = |speeds: &[f64]| -> Vec<bool> {
            let at = |speed: &f64| {
                let due = traffic.is_due(speed * MB as f64);
                if due {
                    traffic.count("", &[], 0, Instant::now());
                }
                due
            };
            speeds.iter().map(at).collect()
        };
        assert_eq!(due(&[0.0, 0.9]), [false, false]);
        assert_eq!(due(&[1.0, 1.0]), [true, true], "only two counts make a speed");
        assert_eq!(due(&[1.0, 0.6, 1.0, 9.0, 9.0, 9.0]), [false, false, true, false, false, true]);
        assert_eq!(due(&[0.4, 0.9, 1.0, 1.0]), [false, false, true, true], "it starts over after a rest");
    }

    #[test]
    fn a_rest_forgets_who_used_the_network() {
        let mut traffic = Traffic { by_process: HashMap::from([(61, 5.0)]), ..Default::default() };
        traffic.by_cgroup.insert("/system.slice/apt.service".into(), 5.0);
        assert!(!traffic.is_due(0.0));
        assert!(traffic.by_process.is_empty() && traffic.by_cgroup.is_empty());
        traffic.off = true;
        assert!(!traffic.is_due(99.0 * MB as f64), "a command that failed is not tried again");
    }

    #[test]
    fn what_the_command_prints_is_understood() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut client = TcpStream::connect(server.local_addr().unwrap()).unwrap();
        let (mut other, _) = server.accept().unwrap();
        client.write_all(&[7; 5000]).unwrap();
        other.read_exact(&mut [0; 5000]).unwrap();
        let listing = connections().expect("`ss` comes with every current distribution");
        let local = client.local_addr().unwrap().to_string();
        let socket = listing.lines().filter_map(read_line).find(|socket| socket.local == local).expect(&listing);
        assert_eq!((socket.bytes, socket.pids.as_slice()), (5000, &[std::process::id() as i32][..]));
        assert_eq!(socket.peer, server.local_addr().unwrap().to_string());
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
