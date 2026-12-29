//! Thermometers, as the kernel shows them in `/sys`.

use std::fs;
use std::path::{Path, PathBuf};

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
