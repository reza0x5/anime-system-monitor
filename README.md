![Sakura Night Performance Monitor](assets/dashboard.png)

# Sakura Night Performance Monitor

A single-screen performance dashboard for Windows gaming laptops featuring CPU/GPU temperatures, battery status, and playtime — in Sakura Night anime theme with Ruka Sarashina.

![Theme](https://img.shields.io/badge/theme-Sakura%20Night-ff69b4) ![Platform](https://img.shields.io/badge/platform-Windows-blue) ![License](https://img.shields.io/badge/license-Personal%20Use-orange)

## Features

- **CPU & GPU Temperature** monitoring with color-coded thresholds (green <70°C, amber 70-90°C, red >90°C)
- **Battery Status** with charge level and power state
- **Session Playtime** tracker (resets on app restart)
- **Digital Clock** in Jakarta/WIB timezone (UTC+7)
- **Ruka Sarashina** character with breathing animation
- **Sakura Night** color palette: dark purple gradients with pink accents
- Minimal UI: no status pills, no chat bubbles, just clean metrics

## Installation (Windows)

1. Download the `dist/` folder containing:
   - `peformance_tracker.exe` (main UI)
   - `sensor-bridge.exe` (sensor helper)

2. Run `peformance_tracker.exe`

3. **First launch**: UAC prompt appears for `sensor-bridge.exe` — click **Yes** to allow admin access (required for hardware sensor reading via LibreHardwareMonitor + PawnIO driver)

4. **Windows SmartScreen warning**: Click **More info → Run anyway** (executable is unsigned)

5. If sensor helper fails or UAC is denied, click on Ruka's image in the sidebar to retry

**Notes:**
- `sensor-bridge.exe` runs hidden in background and auto-exits ~10 seconds after main app closes
- Temperature thresholds calibrated for AMD Ryzen laptops
- Sensor data stored in `%LOCALAPPDATA%\PerformanceTracker\sensors.json`

## Build from Source

**Requirements:**
- Rust toolchain with Windows target
- `cargo-xwin` (`cargo install cargo-xwin`)
- .NET SDK 9

```sh
rustup target add x86_64-pc-windows-msvc
./scripts/build-windows.sh
```

Output: `dist/peformance_tracker.exe` (Rust + egui UI) and `dist/sensor-bridge.exe` (C# + LibreHardwareMonitorLib)

## Development (Linux)

```sh
cargo run     # reads real sensors from /sys (k10temp, amdgpu, BAT*, thermal_zone)
cargo test    # 9 tests: sample parser, thresholds, time formatting, sysfs reader
```

Linux build reads sensors directly from sysfs when available; Windows build uses `sensor-bridge.exe` via LibreHardwareMonitor.

## Architecture

- **UI** (`src/main.rs`): egui-based dashboard with Sakura Night palette, Ruka sidebar, petal animation, digital clock
- **Sensors** (`src/sensors.rs`): JSON parser, battery via Win32 API, Linux sysfs fallback, temperature thresholds
- **Bridge** (`src/bridge.rs`): helper process spawner, heartbeat mechanism, data path management
- **Stats** (`src/stats.rs`): session timer formatting

**Helper** (`helper/Program.cs`): C# .NET 9 console app that opens LibreHardwareMonitor, writes `sensors.json` every second, exits when heartbeat stops.

Data flow: helper writes JSON → UI reads JSON (one-way, file-based IPC via `%LOCALAPPDATA%\PerformanceTracker`)

## Credits

- **Sensor Reading**: [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor) (MPL-2.0)
- **Font**: [M PLUS Rounded 1c](https://github.com/coz-m/MPLUS_FONTS) by M+ FONTS Project Authors (SIL OFL 1.1, see `assets/OFL.txt`)
- **Character**: Ruka Sarashina (更科 瑠夏) from *Kanojo, Okarishimasu* © Reiji Miyajima / Kodansha — official anime artwork used for personal use only

## License

Personal use project. Character artwork and intellectual property belong to their respective owners.

## Known Limitations

- Unsigned executable → Windows SmartScreen warning on first run
- PawnIO driver (bundled with LibreHardwareMonitor) may not load on all AMD laptop configurations
- No code signing certificate applied
- Temperature thresholds optimized for AMD Ryzen mobile processors
- Session timer only (no persistent total playtime tracking)
