use std::path::PathBuf;

/// Per-user data folder: `%LOCALAPPDATA%\PerformanceTracker` on Windows.
pub fn dir() -> PathBuf {
    #[cfg(windows)]
    let base = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("."));
    #[cfg(not(windows))]
    let base = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")))
        .unwrap_or_else(|| PathBuf::from("."));

    let dir = base.join("PerformanceTracker");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn sensors_path() -> PathBuf {
    dir().join("sensors.json")
}

pub fn heartbeat_path() -> PathBuf {
    dir().join("heartbeat")
}

#[cfg_attr(not(windows), allow(dead_code))]
pub fn helper_path() -> PathBuf {
    std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.join("sensor-bridge.exe")))
        .unwrap_or_else(|| PathBuf::from("sensor-bridge.exe"))
}

/// Lets the helper know the UI is still alive; it exits when this stops changing.
pub fn touch_heartbeat() {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let _ = std::fs::write(heartbeat_path(), secs.to_string());
}

#[cfg(windows)]
pub fn spawn_helper() -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::ShellExecuteW;

    const SW_HIDE: i32 = 0;

    let path = helper_path();
    if !path.is_file() {
        return Err("sensor-bridge.exe tidak ditemukan".into());
    }
    let wide = |s: &OsStr| -> Vec<u16> { s.encode_wide().chain(std::iter::once(0)).collect() };
    let verb = wide(OsStr::new("runas"));
    let file = wide(path.as_os_str());
    let dir = path.parent().map(|p| wide(p.as_os_str()));

    // SAFETY: all pointers are NUL-terminated UTF-16 buffers alive for the call.
    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            verb.as_ptr(),
            file.as_ptr(),
            std::ptr::null(),
            dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
            SW_HIDE,
        )
    };
    let code = result as isize;
    if code <= 32 {
        let message = match code {
            5 => "Izin admin ditolak. Klik untuk mencoba lagi.".to_owned(),
            2 | 3 => "sensor-bridge.exe tidak ditemukan".to_owned(),
            _ => format!("Gagal menjalankan sensor (kode {code})"),
        };
        return Err(message);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn spawn_helper() -> Result<(), String> {
    Err("sensor-bridge hanya tersedia di Windows".into())
}
