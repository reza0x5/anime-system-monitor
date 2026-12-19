use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};

use serde::Deserialize;

/// Data written by `sensor-bridge.exe` to `sensors.json`.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Sample {
    #[serde(default)]
    pub ts: u64,
    #[serde(default)]
    pub cpu_temp: Option<f32>,
    #[serde(default)]
    pub gpu_temp: Option<f32>,
    #[serde(default)]
    pub cpu_name: Option<String>,
    #[serde(default)]
    pub gpu_name: Option<String>,
    #[serde(default)]
    pub error: Option<String>,
}

impl Sample {
    /// True when the sample is less than 3 seconds old.
    #[cfg_attr(not(windows), allow(dead_code))]
    pub fn is_fresh(&self, now_ms: u64) -> bool {
        self.ts > 0 && now_ms.saturating_sub(self.ts) < 3000
    }
}

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn read_sample(path: &Path) -> Option<Sample> {
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

/// Thresholds for a Ryzen laptop: green below 70, amber 70-90, red above 90.
pub const TEMP_GREEN_BELOW: f32 = 70.0;
pub const TEMP_RED_ABOVE: f32 = 90.0;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Level {
    Green,
    Amber,
    Red,
    Muted,
}

pub fn temp_level(temp: f32) -> Level {
    if temp < TEMP_GREEN_BELOW {
        Level::Green
    } else if temp <= TEMP_RED_ABOVE {
        Level::Amber
    } else {
        Level::Red
    }
}

pub fn battery_level(percent: Option<u8>) -> Level {
    match percent {
        Some(0..=15) => Level::Red,
        Some(16..=30) => Level::Amber,
        Some(_) => Level::Green,
        None => Level::Muted,
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[cfg_attr(not(windows), allow(dead_code))]
pub enum PowerState {
    Charging,
    Full,
    Plugged,
    Discharging,
    NoBattery,
    Unknown,
}

#[derive(Clone, Copy, Debug)]
pub struct Battery {
    pub percent: Option<u8>,
    pub state: PowerState,
}

impl Battery {
    pub fn unknown() -> Self {
        Self {
            percent: None,
            state: PowerState::Unknown,
        }
    }

    pub fn label(&self) -> &'static str {
        match self.state {
            PowerState::Charging => "Mengisi daya",
            PowerState::Full => "Penuh, tercolok",
            PowerState::Plugged => "Tercolok",
            PowerState::Discharging => "Pakai baterai",
            PowerState::NoBattery => "Tidak ada baterai",
            PowerState::Unknown => "—",
        }
    }
}

#[cfg(windows)]
pub fn battery() -> Battery {
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

    // SAFETY: plain Win32 call that fills a POD struct.
    let mut status: SYSTEM_POWER_STATUS = unsafe { std::mem::zeroed() };
    if unsafe { GetSystemPowerStatus(&mut status) } == 0 {
        return Battery::unknown();
    }
    let percent = (status.BatteryLifePercent <= 100).then_some(status.BatteryLifePercent);
    let state = if status.BatteryFlag == 128 {
        PowerState::NoBattery
    } else if status.ACLineStatus == 1 && (status.BatteryFlag & 8) != 0 {
        PowerState::Charging
    } else if status.ACLineStatus == 1 && percent == Some(100) {
        PowerState::Full
    } else if status.ACLineStatus == 1 {
        PowerState::Plugged
    } else {
        PowerState::Discharging
    };
    Battery { percent, state }
}

#[cfg(not(windows))]
pub fn battery() -> Battery {
    battery_in(Path::new("/sys/class/power_supply"))
}

#[cfg(not(windows))]
fn battery_in(base: &Path) -> Battery {
    let Ok(entries) = std::fs::read_dir(base) else {
        return Battery::unknown();
    };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with("BAT") {
            continue;
        }
        let path = entry.path();
        let percent = read_trim(&path.join("capacity"))
            .and_then(|s| s.parse::<u8>().ok())
            .filter(|p| *p <= 100);
        let state = match read_trim(&path.join("status")).as_deref() {
            Some("Charging") => PowerState::Charging,
            Some("Full") => PowerState::Full,
            Some("Discharging") => PowerState::Discharging,
            Some("Not charging") => PowerState::Plugged,
            _ => PowerState::Unknown,
        };
        return Battery { percent, state };
    }
    Battery::unknown()
}

#[cfg(not(windows))]
fn read_trim(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|s| s.trim().to_owned())
}

/// Real Linux readings from sysfs (hwmon + thermal zones + /proc/cpuinfo), used by the
/// Linux build so the preview shows the machine's actual sensors.
#[cfg(not(windows))]
pub fn linux_sample() -> Sample {
    let cpu = hwmon_temp_in(
        Path::new("/sys/class/hwmon"),
        &["k10temp", "zenpower", "coretemp", "cpu_thermal"],
        &["tctl", "tdie", "package", "tccd1", "core"],
    )
    .or_else(|| thermal_zone_temp_in(Path::new("/sys/class/thermal")));
    let gpu = hwmon_temp_in(
        Path::new("/sys/class/hwmon"),
        &["amdgpu", "radeon", "nouveau", "i915", "xe"],
        &["edge", "junction", "gpu", "hotspot"],
    );
    Sample {
        ts: now_ms(),
        cpu_temp: cpu,
        gpu_temp: gpu,
        cpu_name: linux_cpu_name(),
        gpu_name: None,
        error: None,
    }
}

#[cfg(not(windows))]
fn linux_cpu_name() -> Option<String> {
    let text = std::fs::read_to_string("/proc/cpuinfo").ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("model name"))
        .and_then(|rest| rest.split_once(':'))
        .map(|(_, value)| value.trim().to_owned())
        .filter(|v| !v.is_empty())
}

/// Picks the best temperature from sysfs hwmon chips matching `chips`, preferring labels
/// earlier in `labels`.
#[cfg(not(windows))]
fn hwmon_temp_in(base: &Path, chips: &[&str], labels: &[&str]) -> Option<f32> {
    let entries = std::fs::read_dir(base).ok()?;
    let mut best: Option<(usize, f32)> = None;
    for entry in entries.flatten() {
        let dir = entry.path();
        let chip = read_trim(&dir.join("name"))
            .unwrap_or_default()
            .to_lowercase();
        if !chips.iter().any(|c| chip == *c) {
            continue;
        }
        let Ok(files) = std::fs::read_dir(&dir) else {
            continue;
        };
        for file in files.flatten() {
            let file_name = file.file_name();
            let Some(file_name) = file_name.to_str() else {
                continue;
            };
            let Some(stem) = file_name.strip_suffix("_input") else {
                continue;
            };
            if !stem.starts_with("temp")
                || !(stem[4..].chars().all(|c| c.is_ascii_digit()) && stem.len() > 4)
            {
                continue;
            }
            let Some(celsius) = read_trim(&file.path()).and_then(parse_milli_celsius) else {
                continue;
            };
            let label = read_trim(&dir.join(format!("{stem}_label")))
                .unwrap_or_default()
                .to_lowercase();
            let rank = labels
                .iter()
                .position(|want| label.contains(want))
                .unwrap_or(labels.len());
            if best.is_none_or(|(best_rank, _)| rank < best_rank) {
                best = Some((rank, celsius));
            }
        }
    }
    best.map(|(_, temp)| temp)
}

#[cfg(not(windows))]
fn thermal_zone_temp_in(base: &Path) -> Option<f32> {
    let entries = std::fs::read_dir(base).ok()?;
    let mut acpi_fallback = None;
    for entry in entries.flatten() {
        if !entry
            .file_name()
            .to_string_lossy()
            .starts_with("thermal_zone")
        {
            continue;
        }
        let dir = entry.path();
        let Some(celsius) = read_trim(&dir.join("temp")).and_then(parse_milli_celsius) else {
            continue;
        };
        let kind = read_trim(&dir.join("type"))
            .unwrap_or_default()
            .to_lowercase();
        if kind.contains("x86_pkg") || kind.contains("cpu") || kind.contains("soc") {
            return Some(celsius);
        }
        if kind.contains("acpitz") && acpi_fallback.is_none() {
            acpi_fallback = Some(celsius);
        }
    }
    acpi_fallback
}

#[cfg(not(windows))]
fn parse_milli_celsius(raw: String) -> Option<f32> {
    let celsius = raw.trim().parse::<f32>().ok()? / 1000.0;
    (celsius > 0.0 && celsius < 150.0).then_some(celsius)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_normal_sample() {
        let json = r#"{"ts":1700000000123,"cpu_temp":67.5,"gpu_temp":58.0,
            "cpu_name":"AMD Ryzen 7 5800H","gpu_name":"AMD Radeon RX 6600M","error":null}"#;
        let s: Sample = serde_json::from_str(json).unwrap();
        assert_eq!(s.ts, 1700000000123);
        assert_eq!(s.cpu_temp, Some(67.5));
        assert_eq!(s.gpu_temp, Some(58.0));
        assert_eq!(s.cpu_name.as_deref(), Some("AMD Ryzen 7 5800H"));
        assert!(s.error.is_none());
    }

    #[test]
    fn parses_sample_with_missing_temps() {
        let s: Sample =
            serde_json::from_str(r#"{"ts":5,"cpu_temp":null,"gpu_temp":null}"#).unwrap();
        assert_eq!(s.cpu_temp, None);
        assert_eq!(s.gpu_temp, None);
    }

    #[test]
    fn parses_error_sample() {
        let s: Sample = serde_json::from_str(r#"{"ts":5,"error":"access denied"}"#).unwrap();
        assert_eq!(s.error.as_deref(), Some("access denied"));
    }

    #[test]
    fn freshness_window_is_three_seconds() {
        let s = Sample {
            ts: 10_000,
            ..Default::default()
        };
        assert!(s.is_fresh(10_000));
        assert!(s.is_fresh(12_999));
        assert!(!s.is_fresh(13_000));
        assert!(!Sample::default().is_fresh(10_000));
    }

    #[test]
    fn ryzen_temperature_thresholds() {
        assert_eq!(temp_level(40.0), Level::Green);
        assert_eq!(temp_level(69.9), Level::Green);
        assert_eq!(temp_level(70.0), Level::Amber);
        assert_eq!(temp_level(90.0), Level::Amber);
        assert_eq!(temp_level(90.1), Level::Red);
    }

    #[test]
    fn reads_sample_file_and_ignores_garbage() {
        let mut path = std::env::temp_dir();
        path.push(format!("pt_sample_test_{}.json", std::process::id()));
        std::fs::write(&path, r#"{"ts":42,"cpu_temp":71.0,"gpu_temp":60.0}"#).unwrap();
        let sample = read_sample(&path).unwrap();
        assert_eq!(sample.cpu_temp, Some(71.0));
        assert_eq!(sample.gpu_temp, Some(60.0));
        std::fs::write(&path, "not json").unwrap();
        assert!(read_sample(&path).is_none());
        let _ = std::fs::remove_file(&path);
    }

    #[cfg(not(windows))]
    #[test]
    fn reads_linux_sysfs_hwmon_and_battery() {
        use std::fs;
        let root = std::env::temp_dir().join(format!("pt_sysfs_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);

        let hw = root.join("hwmon");
        fs::create_dir_all(hw.join("hwmon0")).unwrap();
        fs::write(hw.join("hwmon0/name"), "k10temp\n").unwrap();
        fs::write(hw.join("hwmon0/temp1_input"), "48500\n").unwrap();
        fs::write(hw.join("hwmon0/temp1_label"), "Tctl\n").unwrap();
        fs::write(hw.join("hwmon0/temp2_input"), "41000\n").unwrap();
        fs::write(hw.join("hwmon0/temp2_label"), "Core\n").unwrap();
        fs::create_dir_all(hw.join("hwmon1")).unwrap();
        fs::write(hw.join("hwmon1/name"), "amdgpu\n").unwrap();
        fs::write(hw.join("hwmon1/temp1_input"), "45000\n").unwrap();
        fs::write(hw.join("hwmon1/temp1_label"), "edge\n").unwrap();
        fs::create_dir_all(hw.join("hwmon2")).unwrap();
        fs::write(hw.join("hwmon2/name"), "nvme\n").unwrap();
        fs::write(hw.join("hwmon2/temp1_input"), "48850\n").unwrap();

        assert_eq!(
            hwmon_temp_in(&hw, &["k10temp", "coretemp"], &["tctl", "core"]),
            Some(48.5)
        );
        assert_eq!(hwmon_temp_in(&hw, &["amdgpu"], &["edge"]), Some(45.0));

        let tz = root.join("thermal");
        fs::create_dir_all(tz.join("thermal_zone0")).unwrap();
        fs::write(tz.join("thermal_zone0/type"), "acpitz\n").unwrap();
        fs::write(tz.join("thermal_zone0/temp"), "48000\n").unwrap();
        assert_eq!(thermal_zone_temp_in(&tz), Some(48.0));

        let ps = root.join("power");
        fs::create_dir_all(ps.join("BAT0")).unwrap();
        fs::write(ps.join("BAT0/capacity"), "97\n").unwrap();
        fs::write(ps.join("BAT0/status"), "Charging\n").unwrap();
        let bat = battery_in(&ps);
        assert_eq!(bat.percent, Some(97));
        assert_eq!(bat.state, PowerState::Charging);

        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn battery_thresholds() {
        assert_eq!(battery_level(Some(15)), Level::Red);
        assert_eq!(battery_level(Some(16)), Level::Amber);
        assert_eq!(battery_level(Some(30)), Level::Amber);
        assert_eq!(battery_level(Some(31)), Level::Green);
        assert_eq!(battery_level(None), Level::Muted);
    }
}
