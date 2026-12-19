/// `01:23:45` for the current session.
pub fn format_session(secs: u64) -> String {
    format!(
        "{:02}:{:02}:{:02}",
        secs / 3600,
        (secs % 3600) / 60,
        secs % 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_formatting() {
        assert_eq!(format_session(0), "00:00:00");
        assert_eq!(format_session(59), "00:00:59");
        assert_eq!(format_session(3661), "01:01:01");
        assert_eq!(format_session(360_000), "100:00:00");
    }
}
