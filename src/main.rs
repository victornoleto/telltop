mod collect;
mod group;
mod names;

use std::fmt::Write as _;
use std::io::Write as _;
use std::time::Duration;

fn main() {
    if std::env::args().nth(1).as_deref() == Some("--once") {
        once();
    }
}

/// Prints the list once and exits, for scripts and for a quick look.
fn once() {
    let mut collector = collect::Collector::new();
    collector.sample();
    // CPU use needs two readings.
    std::thread::sleep(Duration::from_secs(1));
    let snapshot = collector.sample();
    let apps = group::group(&snapshot.procs, &snapshot.cgroup_mem);
    let mut names = names::LocalNames::load("en");
    names.learn(&apps);
    let mut out = String::new();
    _ = writeln!(out, "{:<28} {:>9} {:>6} {:>5}  WHAT IT IS", "APP", "MEMORY", "CPU", "PROCS");
    for app in &apps {
        let label = names.label(app);
        let name: String = label.name.chars().take(28).collect();
        _ = writeln!(out, "{:<28} {:>9} {:>5.1}% {:>5}  {}", name, size(app.mem), app.cpu, app.pids.len(), label.what);
    }
    // `telltop --once | head` closes the pipe early, which is not an error.
    _ = std::io::stdout().write_all(out.as_bytes());
}

fn size(bytes: u64) -> String {
    let mb = bytes as f64 / (1 << 20) as f64;
    if mb >= 1000.0 { format!("{:.1} GB", mb / 1024.0) } else { format!("{mb:.0} MB") }
}
