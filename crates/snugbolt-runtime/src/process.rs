//! Run a shell command inside the workspace with a timeout and an output cap.
//! Permission decisions happen before this (see snugbolt-core::permissions).

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

pub const OUTPUT_CAP: usize = 20_000;

pub fn run_shell(command: &str, cwd: &Path, timeout: Duration) -> Result<String, String> {
    #[cfg(windows)]
    let mut cmd = {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.args(["/C", command]).creation_flags(0x0800_0000);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        // Own process group, so a timeout can stop the whole tree (sh and everything it started).
        c.args(["-c", command]).process_group(0);
        c
    };
    let mut child = cmd.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start: {e}"))?;

    // Read both pipes on threads so a chatty command can't block on a full pipe.
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let t_out = std::thread::spawn(move || { let mut s = Vec::new(); let _ = out.read_to_end(&mut s); s });
    let t_err = std::thread::spawn(move || { let mut s = Vec::new(); let _ = err.read_to_end(&mut s); s });

    let start = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(s)) => break Some(s),
            Ok(None) => {
                if start.elapsed() > timeout {
                    kill_tree(child.id());
                    let _ = child.kill();
                    let _ = child.wait();
                    break None;
                }
                std::thread::sleep(Duration::from_millis(20));
            }
            Err(e) => return Err(e.to_string()),
        }
    };
    let so = String::from_utf8_lossy(&t_out.join().unwrap_or_default()).into_owned();
    let se = String::from_utf8_lossy(&t_err.join().unwrap_or_default()).into_owned();
    let mut text = so;
    if !se.trim().is_empty() {
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        text.push_str(&se);
    }
    if text.chars().count() > OUTPUT_CAP {
        text = text.chars().take(OUTPUT_CAP).collect::<String>() + "\n[output cut]";
    }
    match status {
        None => Err(format!("timed out after {}s and was stopped.{}", timeout.as_secs(), if text.is_empty() { String::new() } else { format!("\nPartial output:\n{text}") })),
        Some(s) if s.success() => Ok(text),
        Some(s) => Ok(format!("{text}\n[exit code {}]", s.code().map(|c| c.to_string()).unwrap_or_else(|| "unknown".into()))),
    }
}

/// Stop the process and everything it started.
fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(0x0800_0000).output();
    }
    #[cfg(not(windows))]
    {
        // Negative pid = the whole process group created above.
        let _ = Command::new("kill").args(["-KILL", "--", &format!("-{pid}")]).output();
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn captures_stdout_and_stderr_and_exit_code() {
        let d = tempfile::tempdir().unwrap();
        let ok = run_shell("echo hello", d.path(), Duration::from_secs(5)).unwrap();
        assert_eq!(ok.trim(), "hello");
        let bad = run_shell("echo oops 1>&2; exit 3", d.path(), Duration::from_secs(5)).unwrap();
        assert!(bad.contains("oops") && bad.contains("[exit code 3]"));
    }

    #[test]
    fn runs_in_the_given_folder() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("marker.txt"), "").unwrap();
        assert!(run_shell("ls", d.path(), Duration::from_secs(5)).unwrap().contains("marker.txt"));
    }

    #[test]
    fn long_running_commands_are_killed() {
        let d = tempfile::tempdir().unwrap();
        let t0 = Instant::now();
        let e = run_shell("sleep 30", d.path(), Duration::from_millis(300)).unwrap_err();
        assert!(e.contains("timed out"));
        assert!(t0.elapsed() < Duration::from_secs(5));
    }
}
