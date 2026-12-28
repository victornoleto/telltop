//! Which program uses the disks.

use crate::collect::smooth;
use crate::group::{BUSY_DISK, Proc};
use std::array::from_fn;
use std::collections::HashMap;
use std::fs;
use std::iter::successors;

/// Follows what each program reads and writes, in bytes per second.
#[derive(Default)]
pub struct Activity {
    pub speeds: HashMap<Who, f64>,
    /// Read and written, averaged like the CPU, because the disk writes in bursts.
    averages: HashMap<Who, [f64; 2]>,
    last: Option<HashMap<Who, Moved>>,
}

/// A process, by its PID and start time, or a service or container as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Who {
    Process(i32, u64),
    Cgroup(String),
}

#[derive(Debug, Clone)]
pub struct Moved {
    /// Read and written so far. Nothing when that is not known, as for a process of somebody else.
    bytes: Option<[u64; 2]>,
    parent: i32,
}

impl Activity {
    /// Only while there is something to explain. A lower limit ends it, so that the names do not come and go.
    pub fn is_due(&mut self, speed: f64, slow: bool) -> bool {
        let limit = if self.last.is_some() { BUSY_DISK / 2.0 } else { BUSY_DISK };
        let due = slow || speed >= limit;
        if !due {
            *self = Self::default();
        }
        due
    }

    /// `disks` is what the disks themselves read and write, averaged too.
    pub fn add(&mut self, now: HashMap<Who, Moved>, disks: [f64; 2], elapsed: f64) {
        if let Some(before) = &self.last {
            let inherited = inherited(before, &now);
            let average = |(who, moved): (&Who, &Moved)| {
                let now = moved.bytes?;
                // One that was not there has moved all of it since.
                let earlier = before.get(who).map_or([0; 2], |earlier| earlier.bytes.unwrap_or(now));
                let inherited = inherited.get(who).copied().unwrap_or_default();
                let moved = |i: usize| now[i].saturating_sub(earlier[i]).saturating_sub(inherited[i]);
                let speed: [f64; 2] = from_fn(|i| moved(i) as f64 / elapsed.max(0.001));
                let average = |before: &[f64; 2]| from_fn(|i| smooth(before[i], speed[i], elapsed));
                Some((who.clone(), self.averages.get(who).map_or(speed, average)))
            };
            self.averages = now.iter().filter_map(average).collect();
            // Much of what programs write only waits in memory, so together they can seem to do more than the disks.
            let share: [f64; 2] = from_fn(|i| {
                let all: f64 = self.averages.values().map(|average| average[i]).sum();
                if all > disks[i] { disks[i] / all } else { 1.0 }
            });
            let speed = |average: &[f64; 2]| average[0] * share[0] + average[1] * share[1];
            self.speeds = self.averages.iter().map(|(who, average)| (who.clone(), speed(average))).collect();
        }
        self.last = Some(now);
    }

    pub fn by_cgroup(&self) -> HashMap<String, f64> {
        let cgroup = |(who, speed): (&Who, &f64)| match who {
            Who::Cgroup(cgroup) => Some((cgroup.clone(), *speed)),
            Who::Process(..) => None,
        };
        self.speeds.iter().filter_map(cgroup).collect()
    }
}

/// When a process ends, the kernel adds what it moved in its whole life to its parent. This is what each one got that way,
/// so that a shell is not blamed for the copy that has just ended.
fn inherited(before: &HashMap<Who, Moved>, now: &HashMap<Who, Moved>) -> HashMap<Who, [u64; 2]> {
    let pid = |who: &Who| if let Who::Process(pid, _) = who { Some(*pid) } else { None };
    let by_pid: HashMap<i32, (&Who, &Moved)> =
        before.iter().filter_map(|(who, moved)| Some((pid(who)?, (who, moved)))).collect();
    let mut inherited: HashMap<Who, [u64; 2]> = HashMap::new();
    for (_, gone) in before.iter().filter(|(who, _)| !now.contains_key(who)) {
        // The parent may have ended too.
        let mut ancestors = successors(by_pid.get(&gone.parent), |(_, moved)| by_pid.get(&moved.parent)).take(64);
        if let Some((heir, _)) = ancestors.find(|(who, _)| now.contains_key(who)) {
            let sum = inherited.entry((*heir).clone()).or_default();
            *sum = from_fn(|i| sum[i].saturating_add(gone.bytes.map_or(u64::MAX, |bytes| bytes[i])));
        }
    }
    inherited
}

/// What everybody has moved so far. `cgroups` are the services and containers, and `disks` the numbers of whole disks.
pub fn count_all<'a>(
    procs: impl Iterator<Item = &'a Proc>,
    cgroups: impl Iterator<Item = &'a String>,
    disks: &[String],
) -> HashMap<Who, Moved> {
    let whole = |cgroup: &String| {
        let stat = fs::read_to_string(format!("/sys/fs/cgroup{cgroup}/io.stat")).ok()?;
        Some((Who::Cgroup(cgroup.clone()), Moved { bytes: Some(cgroup_bytes(&stat, disks)), parent: 0 }))
    };
    let mut count: HashMap<Who, Moved> = cgroups.filter_map(whole).collect();
    for proc in procs {
        let whole = count.contains_key(&Who::Cgroup(proc.cgroup.clone()));
        let bytes = if whole { None } else { process_bytes(proc.pid) };
        count.insert(Who::Process(proc.pid, proc.start), Moved { bytes, parent: proc.ppid });
    }
    count
}

/// The kernel only shows it for the user's own processes.
fn process_bytes(pid: i32) -> Option<[u64; 2]> {
    io_bytes(&fs::read_to_string(format!("/proc/{pid}/io")).ok()?)
}

fn io_bytes(io: &str) -> Option<[u64; 2]> {
    let bytes = |name: &str| io.lines().find_map(|line| line.strip_prefix(name))?.trim().parse().ok();
    Some([bytes("read_bytes:")?, bytes("write_bytes:")?])
}

/// Adds up the lines of `io.stat`, such as `259:0 rbytes=5000 wbytes=700 rios=1`. Only of whole disks, because what goes
/// through an encrypted volume is there twice.
fn cgroup_bytes(stat: &str, disks: &[String]) -> [u64; 2] {
    let mut sum = [0; 2];
    for (disk, numbers) in stat.lines().filter_map(|line| line.split_once(' ')) {
        for number in numbers.split(' ').filter(|_| disks.iter().any(|wanted| wanted == disk)) {
            match number.split_once('=') {
                Some(("rbytes", bytes)) => sum[0] += bytes.parse().unwrap_or(0),
                Some(("wbytes", bytes)) => sum[1] += bytes.parse().unwrap_or(0),
                _ => {}
            }
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    const MB: u64 = 1 << 20;
    /// More than any program here moves.
    const PLENTY: [f64; 2] = [1e12, 1e12];

    /// PID, parent, and MB read and written so far.
    fn count(all: &[(i32, i32, u64, u64)]) -> HashMap<Who, Moved> {
        let moved = |(pid, parent, read, written): &(i32, i32, u64, u64)| {
            (Who::Process(*pid, 1), Moved { bytes: Some([read * MB, written * MB]), parent: *parent })
        };
        all.iter().map(moved).collect()
    }
    /// MB per second of each, after two counts two seconds apart.
    fn moved(before: HashMap<Who, Moved>, after: HashMap<Who, Moved>, disks: [f64; 2]) -> Vec<(i32, f64)> {
        let mut activity = Activity::default();
        activity.add(before, disks, 2.0);
        assert!(activity.speeds.is_empty(), "one count says nothing");
        activity.add(after, disks, 2.0);
        let pid = |who: &Who| if let Who::Process(pid, _) = who { *pid } else { 0 };
        let mut moved: Vec<_> = activity.speeds.iter().map(|(who, speed)| (pid(who), speed / MB as f64)).collect();
        moved.retain(|(_, speed)| *speed > 0.0);
        moved.sort_by_key(|(pid, _)| *pid);
        moved
    }
    fn speeds(before: &[(i32, i32, u64, u64)], after: &[(i32, i32, u64, u64)], disks: [f64; 2]) -> Vec<(i32, f64)> {
        moved(count(before), count(after), disks)
    }

    #[test]
    fn a_program_uses_what_it_moved_since_the_last_count() {
        let before = [(60, 1, 500, 900), (61, 1, 7, 7)];
        let after = [(60, 1, 506, 910), (61, 1, 7, 7), (62, 1, 0, 4)];
        assert_eq!(speeds(&before, &after, PLENTY), [(60, 8.0), (62, 2.0)], "a new one moved all of it since");
    }

    #[test]
    fn a_shell_is_not_blamed_for_what_a_program_wrote_before_it_ended() {
        // The kernel adds it to the parent, however long it took. The last 6 MB were still written since.
        let before = [(50, 1, 1, 1), (60, 50, 0, 90_000)];
        assert_eq!(speeds(&before, &[(50, 1, 1, 90_007)], PLENTY), [(50, 3.0)]);
        // A script that ends with its last command.
        let before = [(50, 1, 1, 1), (55, 50, 2, 2), (60, 55, 0, 90_000)];
        assert_eq!(speeds(&before, &[(50, 1, 3, 90_003)], PLENTY), []);
        assert_eq!(speeds(&before, &[(50, 1, 1, 1), (55, 50, 2, 90_002)], PLENTY), [], "or only the command");
    }

    #[test]
    fn a_shell_is_not_blamed_for_what_root_wrote_either() {
        let hidden = |pid: i32, parent: i32| (Who::Process(pid, 1), Moved { bytes: None, parent });
        let mut before = count(&[(50, 1, 1, 1)]);
        before.extend([hidden(60, 50), hidden(61, 60)]);
        let still_there = count(&[(50, 1, 1, 9)]).into_iter().chain(before.clone().into_iter().filter(|(who, _)| {
            // Only `sudo` is still there.
            *who == Who::Process(60, 1)
        }));
        assert_eq!(moved(before.clone(), still_there.collect(), PLENTY), [(50, 4.0)], "nothing came from that one yet");
        assert_eq!(moved(before, count(&[(50, 1, 1, 90_001)]), PLENTY), [], "nobody knows how much of it is its own");
    }

    #[test]
    fn a_process_that_can_only_be_read_now_has_not_moved_all_of_it_now() {
        let before = HashMap::from([(Who::Process(60, 1), Moved { bytes: None, parent: 1 })]);
        assert_eq!(moved(before, count(&[(60, 1, 800, 900)]), PLENTY), []);
        let other = HashMap::from([(Who::Process(60, 0), Moved { bytes: Some([800 * MB, 900 * MB]), parent: 1 })]);
        assert_eq!(moved(other, count(&[(60, 1, 2, 0)]), PLENTY), [(60, 1.0)], "it only has the same PID");
    }

    #[test]
    fn a_service_counts_as_a_whole() {
        let service = |mb: u64| (Who::Cgroup("/a".into()), Moved { bytes: Some([0, mb * MB]), parent: 0 });
        let mut activity = Activity::default();
        for written in [50, 70] {
            let mut count = count(&[(60, 1, 0, 10 * written)]);
            count.extend([service(written)]);
            activity.add(count, [0.0, 55.0 * MB as f64], 2.0);
        }
        assert_eq!(activity.by_cgroup(), HashMap::from([("/a".to_string(), 5.0 * MB as f64)]), "all share the disk");
    }

    #[test]
    fn what_still_waits_in_memory_is_not_on_the_disk() {
        let mb = |n: f64| n * MB as f64;
        // Somebody else reads. This one only filled the memory so far.
        assert_eq!(speeds(&[(60, 1, 0, 0)], &[(60, 1, 0, 1000)], [mb(40.0), 0.0]), []);
        // Two that write faster than the disk does share what it does.
        let (before, after) = ([(60, 1, 0, 0), (61, 1, 0, 0)], [(60, 1, 0, 600), (61, 1, 0, 200)]);
        assert_eq!(speeds(&before, &after, [0.0, mb(100.0)]), [(60, 75.0), (61, 25.0)]);
        assert_eq!(speeds(&before, &after, [0.0, mb(900.0)]), [(60, 300.0), (61, 100.0)]);
    }

    #[test]
    fn a_pause_does_not_end_it_at_once() {
        let mut activity = Activity::default();
        for written in [0, 100, 100] {
            activity.add(count(&[(60, 1, 0, written)]), PLENTY, 2.0);
        }
        let speed = activity.speeds[&Who::Process(60, 1)] / MB as f64;
        assert!(speed > 25.0 && speed < 45.0, "the disk writes in bursts, so this is averaged like the CPU: {speed}");
    }

    #[test]
    fn programs_are_only_followed_while_there_is_something_to_explain() {
        let mut activity = Activity::default();
        let mut due = |mb: f64, slow: bool| {
            let due = activity.is_due(mb * MB as f64, slow);
            if due {
                activity.add(HashMap::new(), PLENTY, 2.0);
            }
            due
        };
        assert!(!due(9.9, false));
        assert!(due(10.0, false) && due(5.0, false), "a lower limit ends it");
        assert!(!due(4.9, false) && !due(9.9, false));
        assert!(due(0.1, true), "a slow disk needs a name most of all");
        assert!(!due(0.1, false));
    }

    #[test]
    fn a_rest_forgets_who_used_the_disk() {
        let mut activity = Activity::default();
        activity.add(count(&[(60, 1, 0, 0)]), PLENTY, 2.0);
        activity.add(count(&[(60, 1, 0, 90)]), PLENTY, 2.0);
        assert!(!activity.speeds.is_empty());
        assert!(!activity.is_due(0.0, false));
        assert!(activity.speeds.is_empty());
        activity.add(count(&[(60, 1, 0, 900)]), PLENTY, 2.0);
        assert!(activity.speeds.is_empty(), "what it wrote in between was not now");
    }

    #[test]
    fn an_encrypted_disk_does_not_count_twice() {
        let stat = "253:0 rbytes=5000 wbytes=700 rios=1 wios=1 dbytes=0 dios=0\n\
            259:0 rbytes=5000 wbytes=700 rios=1 wios=1 dbytes=9000 dios=0\n8:16 rbytes=10 wbytes=2\n";
        let disks = ["259:0".to_string(), "8:16".to_string()];
        assert_eq!(cgroup_bytes(stat, &disks), [5010, 702]);
        assert_eq!(cgroup_bytes("", &disks), [0, 0], "it has not touched any");
        assert_eq!(cgroup_bytes("259:0 \n259:0 rbytes=x wbytes=5\n", &disks), [0, 5]);
    }

    #[test]
    fn only_what_reached_a_disk_counts() {
        let io =
            "rchar: 9\nwchar: 8\nsyscr: 7\nsyscw: 6\nread_bytes: 4096\nwrite_bytes: 512\ncancelled_write_bytes: 5\n";
        assert_eq!(io_bytes(io), Some([4096, 512]));
        assert_eq!(io_bytes(""), None);
    }

    #[test]
    fn a_process_counts_only_when_its_cgroup_does_not() {
        let mine = std::process::id() as i32;
        let procs = [Proc { pid: mine, start: 5, ppid: 9, ..Default::default() }];
        let all = count_all(procs.iter(), [].iter(), &[]);
        assert_eq!(all.len(), 1);
        assert!(all[&Who::Process(mine, 5)].bytes.is_some() && all[&Who::Process(mine, 5)].parent == 9);
        // The root cgroup is always there, though not with this file in every container.
        let whole = [String::from("/system.slice")];
        let procs = [Proc { cgroup: whole[0].clone(), ..procs[0].clone() }];
        let all = count_all(procs.iter(), whole.iter(), &[]);
        let counted = all.contains_key(&Who::Cgroup(whole[0].clone()));
        assert_eq!(all[&Who::Process(mine, 5)].bytes.is_none(), counted, "one of the two, and never both");
    }
}
