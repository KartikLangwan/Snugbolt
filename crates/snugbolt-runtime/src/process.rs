//! Run a shell command inside the workspace with a timeout and an output cap.
//! Permission decisions happen before this (see snugbolt-core::permissions).

use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Code(i32),
    Cancelled,
    TimedOut,
}

pub const STREAM_MAX_BYTES: usize = 400_000;
const LINE_MAX_CHARS: usize = 4000;

fn shell_command(command: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.args(["/C", command]).creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    {
        use std::os::unix::process::CommandExt;
        let mut c = Command::new("sh");
        c.args(["-c", command]).process_group(0);
        c
    }
}

/// Run a command and report each output line as it appears (for the terminal panel).
/// `cancel` stops it (and everything it started); `timeout` does the same. Output is capped.
pub fn run_shell_stream(command: &str, cwd: &Path, timeout: Duration, cancel: &AtomicBool, on_line: &mut dyn FnMut(bool, &str)) -> Result<Exit, String> {
    let mut cmd = shell_command(command);
    let mut child = cmd.current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().map_err(|e| format!("could not start: {e}"))?;
    let (tx, rx) = mpsc::channel::<(bool, String)>();
    let mut readers = Vec::new();
    for (is_err, pipe) in [(false, child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>)), (true, child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>))] {
        let Some(pipe) = pipe else { continue };
        let tx = tx.clone();
        readers.push(std::thread::spawn(move || {
            let mut r = BufReader::new(pipe);
            let mut buf = Vec::new();
            loop {
                buf.clear();
                match r.read_until(b'\n', &mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {
                        let line = String::from_utf8_lossy(&buf).trim_end_matches(['\n', '\r']).chars().take(LINE_MAX_CHARS).collect::<String>();
                        if tx.send((is_err, line)).is_err() {
                            break;
                        }
                    }
                }
            }
        }));
    }
    drop(tx);

    let start = Instant::now();
    let mut sent = 0usize;
    let mut cut = false;
    let mut exit: Option<Exit> = None;
    let mut handle = |is_err: bool, line: &str, sent: &mut usize, cut: &mut bool| {
        if *sent >= STREAM_MAX_BYTES {
            if !*cut {
                *cut = true;
                on_line(true, "[output cut: too much output]");
            }
            return;
        }
        *sent += line.len() + 1;
        on_line(is_err, line);
    };
    loop {
        match rx.recv_timeout(Duration::from_millis(40)) {
            Ok((e, l)) => handle(e, &l, &mut sent, &mut cut),
            Err(mpsc::RecvTimeoutError::Timeout) => {}
            Err(mpsc::RecvTimeoutError::Disconnected) => break, // both pipes closed
        }
        if exit.is_none() {
            if cancel.load(Ordering::Relaxed) {
                kill_tree(child.id());
                let _ = child.kill();
                exit = Some(Exit::Cancelled);
            } else if start.elapsed() > timeout {
                kill_tree(child.id());
                let _ = child.kill();
                exit = Some(Exit::TimedOut);
            }
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    for r in readers {
        let _ = r.join();
    }
    Ok(exit.unwrap_or(Exit::Code(status.code().unwrap_or(-1))))
}

/// Run a program (no shell) and capture stdout, with a timeout. Used for `git`.
pub fn run_capture(program: &str, args: &[&str], cwd: &Path, timeout: Duration) -> Result<String, String> {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(cwd).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("could not run {program}: {e}"))?;
    let mut out = child.stdout.take().unwrap();
    let reader = std::thread::spawn(move || { let mut s = Vec::new(); let _ = out.read_to_end(&mut s); s });
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(st)) => {
                let text = String::from_utf8_lossy(&reader.join().unwrap_or_default()).into_owned();
                return if st.success() { Ok(text) } else { Err(text) };
            }
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{program} timed out"));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(15)),
            Err(e) => return Err(e.to_string()),
        }
    }
}

/// Stop the process and everything it started.
pub(crate) fn kill_tree(pid: u32) {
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
    fn streams_lines_in_order_with_stderr_marked_and_reports_the_exit_code() {
        let d = tempfile::tempdir().unwrap();
        let mut got: Vec<(bool, String)> = vec![];
        let r = run_shell_stream("echo one; echo two 1>&2; echo three; exit 4", d.path(), Duration::from_secs(5), &AtomicBool::new(false), &mut |e, l| got.push((e, l.to_string()))).unwrap();
        assert_eq!(r, Exit::Code(4));
        assert!(got.contains(&(false, "one".into())) && got.contains(&(true, "two".into())) && got.contains(&(false, "three".into())), "{got:?}");
        let pos = |s: &str| got.iter().position(|x| x.1 == s).unwrap();
        assert!(pos("one") < pos("three"));
    }

    #[test]
    fn stream_output_arrives_while_the_command_is_still_running() {
        let d = tempfile::tempdir().unwrap();
        let t0 = Instant::now();
        let mut first_at = None;
        let cancel = AtomicBool::new(false);
        let r = run_shell_stream("echo early; sleep 1; echo late", d.path(), Duration::from_secs(10), &cancel, &mut |_, l| { if l == "early" { first_at = Some(t0.elapsed()); } }).unwrap();
        assert_eq!(r, Exit::Code(0));
        assert!(first_at.unwrap() < Duration::from_millis(700), "first line should not wait for the command to end: {:?}", first_at);
    }

    #[test]
    fn stream_can_be_cancelled_and_times_out() {
        let d = tempfile::tempdir().unwrap();
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c2 = cancel.clone();
        let h = std::thread::spawn(move || { std::thread::sleep(Duration::from_millis(250)); c2.store(true, Ordering::Relaxed); });
        let t0 = Instant::now();
        let r = run_shell_stream("echo start; sleep 30", d.path(), Duration::from_secs(60), &cancel, &mut |_, _| {}).unwrap();
        h.join().unwrap();
        assert_eq!(r, Exit::Cancelled);
        assert!(t0.elapsed() < Duration::from_secs(5), "cancel kills the whole process tree");
        let r = run_shell_stream("sleep 30", d.path(), Duration::from_millis(250), &AtomicBool::new(false), &mut |_, _| {}).unwrap();
        assert_eq!(r, Exit::TimedOut);
    }

    #[test]
    fn huge_output_is_capped() {
        let d = tempfile::tempdir().unwrap();
        let mut n = 0usize;
        let mut cut = false;
        run_shell_stream("yes xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx | head -n 100000", d.path(), Duration::from_secs(10), &AtomicBool::new(false), &mut |_, l| { n += l.len() + 1; if l.contains("output cut") { cut = true; } }).unwrap();
        assert!(cut, "a cut notice is shown");
        assert!(n < STREAM_MAX_BYTES + 1000, "{n}");
    }

    #[test]
    fn capture_runs_a_program_without_a_shell() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(run_capture("echo", &["a b"], d.path(), Duration::from_secs(5)).unwrap().trim(), "a b");
        assert!(run_capture("sleep", &["30"], d.path(), Duration::from_millis(200)).unwrap_err().contains("timed out"));
        assert!(run_capture("definitely-not-a-program", &[], d.path(), Duration::from_secs(1)).is_err());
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
