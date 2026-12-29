//! How hot the processor and the disks are, as the kernel shows it in `/sys`.

use crate::collect::smooth;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Chips that measure the processor: Intel, two drivers for AMD, and many small boards.
const PROCESSORS: [&str; 4] = ["coretemp", "k10temp", "zenpower", "cpu_thermal"];
/// A question wakes a disk up for a moment, so it is only asked this often.
const LET_REST: Duration = Duration::from_secs(10);

pub struct Sensors {
    /// The files with the temperatures.
    cpu: Option<PathBuf>,
    disks: Vec<PathBuf>,
    /// When the disks were last asked, and how hot the hottest one was.
    disk: Option<(Instant, Option<f64>)>,
    /// The files that add up the milliseconds slowed by heat, with what they last said. Only Intel processors have them,
    /// one for each thread. Recent kernels only count in one of those, and it may be any of them.
    slowed: Vec<(PathBuf, u64)>,
    heat: Option<f64>,
}

impl Sensors {
    /// `sys` is `/sys`, except in the tests.
    pub fn new(sys: &Path) -> Self {
        let chips = fs::read_dir(sys.join("class/hwmon")).into_iter().flatten().flatten().map(|chip| chip.path());
        let (mut cpu, mut disks) = (None, Vec::new());
        for chip in chips {
            let name = fs::read_to_string(chip.join("name")).unwrap_or_default();
            match name.trim() {
                name if PROCESSORS.contains(&name) => cpu = cpu.or(thermometer(&chip)),
                "nvme" => disks.extend(thermometer(&chip)),
                "drivetemp" if stands_still(&chip) => disks.extend(thermometer(&chip)),
                _ => {}
            }
        }
        let threads = fs::read_dir(sys.join("devices/system/cpu")).into_iter().flatten().flatten();
        let slowed = threads.map(|thread| thread.path().join("thermal_throttle/package_throttle_total_time_ms"));
        let slowed = slowed.filter(|file| file.exists()).map(|file| (file, 0)).collect();
        Self { cpu, disks, disk: None, slowed, heat: None }
    }

    pub fn cpu(&self) -> Option<f64> {
        degrees(self.cpu.as_deref()?)
    }

    /// The hottest one.
    pub fn disk(&mut self) -> Option<f64> {
        if let Some((asked, temp)) = self.disk
            && asked.elapsed() < LET_REST
        {
            return temp;
        }
        let temp = self.disks.iter().filter_map(|disk| degrees(disk)).max_by(f64::total_cmp);
        self.disk = Some((Instant::now(), temp));
        temp
    }

    /// Percent of the time in which the processor ran slower to cool down, averaged like the CPU. `elapsed` is in seconds,
    /// since the last question.
    pub fn heat(&mut self, elapsed: Option<f64>) -> f64 {
        let mut longest = 0;
        for (file, before) in &mut self.slowed {
            if let Some(now) = fs::read_to_string(file).ok().and_then(|text| text.trim().parse::<u64>().ok()) {
                longest = longest.max(now.saturating_sub(std::mem::replace(before, now)));
            }
        }
        // The first question has nothing to be compared with.
        let Some(elapsed) = elapsed else { return 0.0 };
        // A hot spell is added when it ends, so a long one can be more than the time that passed.
        let now = (longest as f64 / 10.0 / elapsed.max(0.001)).min(100.0);
        let heat = self.heat.map_or(now, |before| smooth(before, now, elapsed));
        self.heat = Some(heat);
        heat
    }
}

/// Some hard disks never stop turning while somebody asks how hot they are, so only the others are asked.
fn stands_still(chip: &Path) -> bool {
    let mut disks = fs::read_dir(chip.join("device/block")).into_iter().flatten().flatten();
    disks.any(|disk| fs::read_to_string(disk.path().join("queue/rotational")).is_ok_and(|turns| turns.trim() == "0"))
}

/// The file with the temperature of a device, from the folder that says all about it. A device may have several
/// thermometers. The first one is that of the whole device, and some start to count at 2.
pub fn thermometer(hwmon: &Path) -> Option<PathBuf> {
    let number = |file: &Path| {
        let name = file.file_name()?.to_str()?;
        name.strip_prefix("temp")?.strip_suffix("_input")?.parse::<u32>().ok()
    };
    let files = fs::read_dir(hwmon).ok()?.flatten().map(|file| file.path());
    files.filter_map(|file| Some((number(&file)?, file))).min().map(|(_, file)| file)
}

/// In degrees Celsius.
pub fn degrees(thermometer: &Path) -> Option<f64> {
    let millidegrees: f64 = fs::read_to_string(thermometer).ok()?.trim().parse().ok()?;
    Some(millidegrees / 1000.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Folders and files as in `/sys`.
    fn sys(test: &str, files: &[(&str, &str)]) -> PathBuf {
        let root = std::env::temp_dir().join(format!("telltop-sensors-{}-{test}", std::process::id()));
        _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("class")).unwrap();
        for (file, text) in files {
            write(&root, file, text);
        }
        root
    }
    fn write(root: &Path, file: &str, text: &str) {
        fs::create_dir_all(root.join(file).parent().unwrap()).unwrap();
        fs::write(root.join(file), format!("{text}\n")).unwrap();
    }

    #[test]
    fn the_processor_and_the_hottest_disk_are_found_among_other_chips() {
        let root = sys(
            "all",
            &[
                ("class/hwmon/hwmon0/name", "acpitz"),
                ("class/hwmon/hwmon0/temp1_input", "91000"),
                ("class/hwmon/hwmon1/name", "nvme"),
                ("class/hwmon/hwmon1/temp1_input", "45850"),
                ("class/hwmon/hwmon1/temp2_input", "68850"),
                ("class/hwmon/hwmon2/name", "nvme"),
                ("class/hwmon/hwmon2/temp1_input", "51850"),
                ("class/hwmon/hwmon3/name", "coretemp"),
                ("class/hwmon/hwmon3/temp1_input", "65000"),
                ("class/hwmon/hwmon3/temp2_input", "61000"),
            ],
        );
        let mut sensors = Sensors::new(&root);
        assert_eq!((sensors.cpu(), sensors.disk()), (Some(65.0), Some(51.85)));
        write(&root, "class/hwmon/hwmon3/temp1_input", "66000");
        write(&root, "class/hwmon/hwmon2/temp1_input", "55850");
        assert_eq!((sensors.cpu(), sensors.disk()), (Some(66.0), Some(51.85)), "a disk may rest for 10 s");
        sensors.disk = Instant::now().checked_sub(Duration::from_secs(10)).map(|asked| (asked, None));
        assert_eq!(sensors.disk(), Some(55.85));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn the_time_slowed_by_heat_is_a_share_of_the_time_that_passed() {
        let file = |cpu: u8| format!("devices/system/cpu/cpu{cpu}/thermal_throttle/package_throttle_total_time_ms");
        let root = sys("heat", &[(&file(0), "5000"), (&file(7), "9000"), ("devices/system/cpu/online", "0-7")]);
        let mut sensors = Sensors::new(&root);
        let mut heat = |cpu: u8, total: &str, elapsed: Option<f64>| {
            write(&root, &file(cpu), total);
            sensors.heat(elapsed)
        };
        assert_eq!(heat(0, "5000", None), 0.0, "nobody knows when that was");
        assert_eq!(heat(7, "9500", Some(2.0)), 25.0, "one thread may count for the whole processor");
        assert_eq!(heat(0, "7000", Some(2.0)).round(), 50.0, "a steady number, as the one of the CPU");
        assert_eq!(heat(0, "7000", Some(1000.0)).round(), 0.0);
        assert_eq!(heat(0, "90000", Some(2.0)).round(), 33.0, "a long spell is only counted when it ends");
        let before = heat(0, "90000", Some(0.0));
        assert!((0.0..=before).contains(&heat(0, "10", Some(2.0))), "it started to count again");
        fs::remove_dir_all(&root).unwrap();
        assert!(sensors.heat(Some(2.0)) < before, "the files are gone");

        let root = sys("no-heat", &[("devices/system/cpu/cpu0/topology/core_id", "0")]);
        let mut amd = Sensors::new(&root);
        assert_eq!((amd.heat(None), amd.heat(Some(2.0))), (0.0, 0.0));
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_disk_that_turns_is_never_asked() {
        let turns = |test: &str, rotational: &[(&str, &str)]| {
            let files = [("class/hwmon/hwmon0/name", "drivetemp"), ("class/hwmon/hwmon0/temp1_input", "38000")];
            let root = sys(test, &[&files[..], rotational].concat());
            let temp = Sensors::new(&root).disk();
            fs::remove_dir_all(root).unwrap();
            temp
        };
        let file = "class/hwmon/hwmon0/device/block/sda/queue/rotational";
        assert_eq!(turns("solid", &[(file, "0")]), Some(38.0));
        assert_eq!(turns("hard", &[(file, "1")]), None, "the question may keep it from ever stopping");
        assert_eq!(turns("unknown", &[]), None);
    }

    #[test]
    fn the_first_thermometer_is_the_one_with_the_lowest_number() {
        let root = sys("first", &[("temp10_input", "1000"), ("temp3_input", "3000"), ("temp2_input", "2000")]);
        assert_eq!(thermometer(&root).as_deref().and_then(degrees), Some(2.0), "some have no first one");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_machine_without_thermometers_says_nothing() {
        let root = sys("none", &[("class/hwmon/hwmon0/name", "nvme"), ("class/hwmon/hwmon1/name", "k10temp")]);
        let mut sensors = Sensors::new(&root);
        assert_eq!((sensors.cpu(), sensors.disk()), (None, None));
        fs::remove_dir_all(root).unwrap();
        assert_eq!(Sensors::new(Path::new("/there/is/none")).cpu(), None);
    }
}
