//! How hot the processor and the disks are, and what is left in the battery, as the kernel shows it in `/sys`.

use crate::collect::smooth;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Chips that measure the processor: Intel, two drivers for AMD, and many small boards.
const PROCESSORS: [&str; 4] = ["coretemp", "k10temp", "zenpower", "cpu_thermal"];
/// A question wakes a disk up for a moment and may keep the chip of a battery busy, so they are only asked this often.
const LET_REST: Duration = Duration::from_secs(10);

/// What keeps the machine on while it is not plugged in.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Battery {
    pub percent: f64,
    /// Seconds, at the pace of the last minute. Nothing when it does not say how much it gives.
    pub left: Option<f64>,
}

pub struct Sensors {
    /// `/sys`, except in the tests.
    sys: PathBuf,
    /// The files with the temperatures.
    cpu: Option<PathBuf>,
    disks: Vec<PathBuf>,
    /// When the disks and the battery were last asked, and what they said.
    asked: Option<Instant>,
    said: (Option<f64>, Option<Battery>),
    /// How much the battery gives, averaged.
    pace: Option<f64>,
    /// The files that add up the milliseconds slowed by heat, with what they last said. Only Intel processors have them,
    /// one for each thread. Recent kernels only count in one of those, and it may be any of them.
    slowed: Vec<(PathBuf, f64)>,
    heat: Option<f64>,
}

impl Sensors {
    pub fn new(sys: &Path) -> Self {
        let (mut cpu, mut disks) = (None, Vec::new());
        for chip in inside(&sys.join("class/hwmon")) {
            match says(&chip, "name").as_str() {
                name if PROCESSORS.contains(&name) => cpu = cpu.or(thermometer(&chip)),
                "nvme" => disks.extend(thermometer(&chip)),
                "drivetemp" if stands_still(&chip) => disks.extend(thermometer(&chip)),
                _ => {}
            }
        }
        let threads = inside(&sys.join("devices/system/cpu"));
        let slowed = threads.map(|thread| thread.join("thermal_throttle/package_throttle_total_time_ms"));
        let slowed = slowed.filter(|file| file.exists()).map(|file| (file, 0.0)).collect();
        Self { sys: sys.into(), cpu, disks, asked: None, said: (None, None), pace: None, slowed, heat: None }
    }

    pub fn cpu(&self) -> Option<f64> {
        degrees(self.cpu.as_deref()?)
    }

    /// How hot the hottest disk is, and the battery while the machine runs on it.
    pub fn disk_and_battery(&mut self) -> (Option<f64>, Option<Battery>) {
        let elapsed = self.asked.map(|asked| asked.elapsed());
        if elapsed.is_none_or(|elapsed| elapsed >= LET_REST) {
            let disk = self.disks.iter().filter_map(|disk| degrees(disk)).max_by(f64::total_cmp);
            self.said = (disk, self.battery(elapsed.unwrap_or_default().as_secs_f64()));
            self.asked = Some(Instant::now());
        }
        self.said
    }

    /// Two batteries count as one.
    fn battery(&mut self, elapsed: f64) -> Option<Battery> {
        // A mouse or a headset has one too, of its own.
        let ours = |supply: &PathBuf| says(supply, "type") == "Battery" && says(supply, "scope") != "Device";
        let batteries: Vec<PathBuf> = inside(&self.sys.join("class/power_supply")).filter(ours).collect();
        if !batteries.iter().any(|battery| says(battery, "status") == "Discharging") {
            self.pace = None;
            return None;
        }
        let (mut charge, mut whole) = (0.0, 0.0);
        for battery in &batteries {
            let size = |file: &str| number(&battery.join(file)).filter(|size| *size > 0.0);
            let size = size("energy_full").or(size("charge_full")).unwrap_or(1.0);
            charge += number(&battery.join("capacity"))? * size;
            whole += size;
        }
        let sum = |file: &str| batteries.iter().map(|battery| number(&battery.join(file))).sum::<Option<f64>>();
        let in_charge = || sum("charge_now").zip(sum("current_now"));
        let left = sum("energy_now").zip(sum("power_now")).or_else(in_charge).and_then(|(now, pace)| {
            // Some count what goes out below zero. The average is of a minute, and the one of the CPU of 5 s.
            let pace = self.pace.map_or(pace.abs(), |before| smooth(before, pace.abs(), elapsed / 12.0));
            // Right after it is unplugged, a battery may say that it gives next to nothing.
            let left = Some(3600.0 * now / pace).filter(|left| *left < 2.0 * 86_400.0);
            self.pace = left.map(|_| pace);
            left
        });
        Some(Battery { percent: charge / whole, left })
    }

    /// Percent of the time in which the processor ran slower to cool down, averaged like the CPU. `elapsed` is in seconds,
    /// since the last question.
    pub fn heat(&mut self, elapsed: Option<f64>) -> f64 {
        let mut longest = 0.0_f64;
        for (file, before) in &mut self.slowed {
            if let Some(now) = number(file) {
                longest = longest.max(now - std::mem::replace(before, now));
            }
        }
        // The first question has nothing to be compared with.
        let Some(elapsed) = elapsed else { return 0.0 };
        // A hot spell is added when it ends, so a long one can be more than the time that passed.
        let now = (longest / 10.0 / elapsed.max(0.001)).min(100.0);
        let heat = self.heat.map_or(now, |before| smooth(before, now, elapsed));
        self.heat = Some(heat);
        heat
    }
}

fn inside(folder: &Path) -> impl Iterator<Item = PathBuf> + use<> {
    fs::read_dir(folder).into_iter().flatten().flatten().map(|entry| entry.path())
}

fn says(folder: &Path, file: &str) -> String {
    fs::read_to_string(folder.join(file)).unwrap_or_default().trim().to_string()
}

fn number(file: &Path) -> Option<f64> {
    fs::read_to_string(file).ok()?.trim().parse().ok()
}

/// Some hard disks never stop turning while somebody asks how hot they are, so only the others are asked.
fn stands_still(chip: &Path) -> bool {
    inside(&chip.join("device/block")).any(|disk| says(&disk, "queue/rotational") == "0")
}

/// The file with the temperature of a device, from the folder that says all about it. A device may have several
/// thermometers. The first one is that of the whole device, and some start to count at 2.
pub fn thermometer(hwmon: &Path) -> Option<PathBuf> {
    let place = |file: &Path| {
        let name = file.file_name()?.to_str()?;
        name.strip_prefix("temp")?.strip_suffix("_input")?.parse::<u32>().ok()
    };
    inside(hwmon).filter_map(|file| Some((place(&file)?, file))).min().map(|(_, file)| file)
}

/// In degrees Celsius.
pub fn degrees(thermometer: &Path) -> Option<f64> {
    Some(number(thermometer)? / 1000.0)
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
        assert_eq!((sensors.cpu(), sensors.disk_and_battery().0), (Some(65.0), Some(51.85)));
        write(&root, "class/hwmon/hwmon3/temp1_input", "66000");
        write(&root, "class/hwmon/hwmon2/temp1_input", "55850");
        let said = (sensors.cpu(), sensors.disk_and_battery().0);
        assert_eq!(said, (Some(66.0), Some(51.85)), "a disk may rest for 10 s");
        sensors.asked = Instant::now().checked_sub(Duration::from_secs(10));
        assert_eq!(sensors.disk_and_battery().0, Some(55.85));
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

    /// What the battery of a machine with these files says at first, and after each change 10 seconds later.
    fn batteries(test: &str, files: &[(&str, &str)], changes: &[&[(&str, &str)]]) -> Vec<Option<Battery>> {
        let supplies = |files: &[(&str, &str)]| -> Vec<(String, String)> {
            files.iter().map(|(file, text)| (format!("class/power_supply/{file}"), text.to_string())).collect()
        };
        let root = sys(test, &[]);
        let mut sensors = Sensors::new(&root);
        let mut says = Vec::new();
        for files in std::iter::once(&files).chain(changes) {
            for (file, text) in supplies(files) {
                write(&root, &file, &text);
            }
            sensors.asked = sensors.asked.and_then(|asked| asked.checked_sub(LET_REST));
            says.push(sensors.disk_and_battery().1);
        }
        fs::remove_dir_all(root).unwrap();
        says
    }
    /// 60 Wh when it is full, half of it left, giving 10 W.
    const BATTERY: [(&str, &str); 7] = [
        ("ACAD/type", "Mains"),
        ("BAT0/type", "Battery"),
        ("BAT0/status", "Discharging"),
        ("BAT0/capacity", "50"),
        ("BAT0/energy_full", "60000000"),
        ("BAT0/energy_now", "30000000"),
        ("BAT0/power_now", "10000000"),
    ];

    #[test]
    fn the_battery_speaks_only_while_the_machine_runs_on_it() {
        let half = Some(Battery { percent: 50.0, left: Some(3.0 * 3600.0) });
        let plugged = ["Charging", "Full", "Not charging", "Unknown"].map(|status| [("BAT0/status", status)]);
        let changes: Vec<&[_]> = plugged.iter().map(|change| &change[..]).collect();
        let again = [("BAT0/status", "Discharging")];
        let says = batteries("plugged", &BATTERY, &[&changes[..], &[&again]].concat());
        assert_eq!(says, [half, None, None, None, None, half]);

        let mouse = [("mouse/type", "Battery"), ("mouse/scope", "Device"), ("mouse/status", "Discharging")];
        assert_eq!(batteries("mouse", &[&mouse[..], &[("mouse/capacity", "9")]].concat(), &[]), [None]);
        let with_mouse = [&BATTERY[..], &mouse, &[("mouse/capacity", "9")]].concat();
        assert_eq!(batteries("with-mouse", &with_mouse, &[]), [half]);
        assert_eq!(batteries("no-battery", &[("ACAD/type", "Mains")], &[]), [None]);
    }

    #[test]
    fn a_battery_that_says_less_shows_less() {
        let lasts = |test: &str, changes: &[(&str, &str)]| {
            let [battery] = batteries(test, &[&BATTERY[..], changes].concat(), &[])[..] else { unreachable!() };
            let battery = battery.unwrap();
            assert_eq!(battery.percent, 50.0, "{test}");
            battery.left.map(|left| left / 3600.0)
        };
        assert_eq!(lasts("just-unplugged", &[("BAT0/power_now", "0")]), None);
        assert_eq!(lasts("almost-nothing", &[("BAT0/power_now", "20000")]), None, "nobody has a battery of two months");
        assert_eq!(lasts("silent", &[("BAT0/power_now", "")]), None);
        assert_eq!(lasts("worn-out", &[("BAT0/energy_full", "0")]), Some(3.0));
        let charge = [("BAT0/charge_now", "2400000"), ("BAT0/current_now", "-1200000")];
        let charge = [&[("BAT0/power_now", "")], &charge[..]].concat();
        assert_eq!(lasts("in-charge", &charge), Some(2.0), "some count what goes out below zero");
    }

    #[test]
    fn two_batteries_count_as_one() {
        let second = [
            ("BAT1/type", "Battery"),
            ("BAT1/status", "Not charging"),
            ("BAT1/capacity", "80"),
            ("BAT1/energy_full", "20000000"),
            ("BAT1/energy_now", "16000000"),
            ("BAT1/power_now", "0"),
        ];
        let says = batteries("two", &[&BATTERY[..], &second].concat(), &[]);
        assert_eq!(says, [Some(Battery { percent: 57.5, left: Some(4.6 * 3600.0) })], "the small one weighs less");
    }

    #[test]
    fn the_time_left_follows_the_last_minute() {
        let busy: &[(&str, &str)] = &[("BAT0/power_now", "30000000")];
        let hours = |battery: Option<Battery>| battery.unwrap().left.unwrap() / 3600.0;
        let says = batteries("pace", &BATTERY, &[busy; 30]);
        assert_eq!(hours(says[0]), 3.0);
        assert!((2.0..2.5).contains(&hours(says[1])), "a short effort is not the end: {}", hours(says[1]));
        assert!((1.0..1.01).contains(&hours(says[30])), "{}", hours(says[30]));

        let unplugged: &[(&str, &str)] = &[("BAT0/power_now", "10000000")];
        let says = batteries("start", &[&BATTERY[..], &[("BAT0/power_now", "0")]].concat(), &[unplugged]);
        assert_eq!(hours(says[1]), 3.0, "the zeros of the start do not count");
    }

    #[test]
    fn a_disk_that_turns_is_never_asked() {
        let turns = |test: &str, rotational: &[(&str, &str)]| {
            let files = [("class/hwmon/hwmon0/name", "drivetemp"), ("class/hwmon/hwmon0/temp1_input", "38000")];
            let root = sys(test, &[&files[..], rotational].concat());
            let temp = Sensors::new(&root).disk_and_battery().0;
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
        assert_eq!((sensors.cpu(), sensors.disk_and_battery()), (None, (None, None)));
        fs::remove_dir_all(root).unwrap();
        assert_eq!(Sensors::new(Path::new("/there/is/none")).cpu(), None);
    }
}
