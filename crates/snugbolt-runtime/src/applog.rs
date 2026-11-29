//! A small app log (`logs/app.log`) so a failure on someone's PC can be diagnosed. It records events and
//! errors only: never chat text, prompts, file contents or search queries.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

static PATH: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
const MAX_BYTES: u64 = 1_000_000;
const KEEP_BYTES: usize = 200_000;

fn slot() -> &'static Mutex<Option<PathBuf>> {
    PATH.get_or_init(|| Mutex::new(None))
}

pub fn init(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let p = dir.join("app.log");
    // Keep the file small: when it grows past the limit, keep only the newest part.
    if std::fs::metadata(&p).map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
        if let Ok(text) = std::fs::read_to_string(&p) {
            let start = text.len().saturating_sub(KEEP_BYTES);
            let start = (start..text.len()).find(|i| text.is_char_boundary(*i)).unwrap_or(text.len());
            let _ = std::fs::write(&p, &text[start..]);
        }
    }
    *slot().lock().unwrap() = Some(p);
}

pub fn log(level: &str, msg: &str) {
    let Some(p) = slot().lock().unwrap().clone() else { return };
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let clean: String = msg.chars().take(2000).map(|c| if c == '\n' { ' ' } else { c }).collect();
        let _ = writeln!(f, "[{}] {level} {clean}", fmt_utc(now_secs()));
    }
}

pub fn info(msg: &str) { log("INFO", msg) }
pub fn error(msg: &str) { log("ERROR", msg) }

pub fn tail(n: usize) -> String {
    let Some(p) = slot().lock().unwrap().clone() else { return String::new() };
    tail_of(&std::fs::read_to_string(p).unwrap_or_default(), n)
}

pub fn tail_of(text: &str, n: usize) -> String {
    let lines: Vec<&str> = text.lines().collect();
    lines[lines.len().saturating_sub(n)..].join("\n")
}

/// Write panics to the log too (the window may vanish on a panic, the log stays).
pub fn install_panic_hook() {
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let loc = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let msg = info.payload().downcast_ref::<&str>().map(|s| s.to_string()).or_else(|| info.payload().downcast_ref::<String>().cloned()).unwrap_or_else(|| "unknown".into());
        log("PANIC", &format!("{msg} at {loc}"));
        prev(info);
    }));
}

pub fn now_secs() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)
}

/// `2026-11-29 12:34:56` in UTC (civil-from-days, no date library needed).
pub fn fmt_utc(secs: i64) -> String {
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02}:{:02}", rem / 3600, rem % 3600 / 60, rem % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(fmt_utc(0), "1970-01-01 00:00:00");
        assert_eq!(fmt_utc(1_795_955_696), "2026-11-29 12:34:56");
        assert_eq!(fmt_utc(951_782_400), "2000-02-29 00:00:00", "leap day");
    }

    #[test]
    fn tail_keeps_the_last_lines() {
        assert_eq!(tail_of("a\nb\nc\nd", 2), "c\nd");
        assert_eq!(tail_of("", 5), "");
    }

    #[test]
    fn logging_writes_lines_without_newlines_in_messages() {
        let d = tempfile::tempdir().unwrap();
        init(d.path());
        error("model failed\nsecond line");
        let text = std::fs::read_to_string(d.path().join("app.log")).unwrap();
        assert!(text.contains("ERROR model failed second line"), "{text}");
        assert_eq!(text.lines().count(), 1);
    }
}
