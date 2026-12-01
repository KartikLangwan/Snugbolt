//! Code interpreter: runs JavaScript in an isolated, in-process sandbox (the pure-Rust Boa engine).
//! The script has NO access to files, the network, processes or the environment: only the language
//! itself plus `console.log`. Loops and recursion are bounded and the run is time-limited.

use boa_engine::module::IdleModuleLoader;
use boa_engine::{js_string, property::Attribute, Context, JsValue, Source};
use std::rc::Rc;
use std::sync::mpsc;
use std::time::Duration;

pub const MAX_OUTPUT_CHARS: usize = 6000;
const LOOP_LIMIT: u64 = 10_000_000;
const RECURSION_LIMIT: usize = 400;

const PRELUDE: &str = r#"
var __out = [];
var console = (function () {
  function fmt(a) { if (typeof a === 'string') return a; try { var j = JSON.stringify(a); return j === undefined ? String(a) : j; } catch (e) { return String(a); } }
  function log() { __out.push(Array.prototype.map.call(arguments, fmt).join(' ')); }
  return { log: log, info: log, warn: log, error: log, debug: log };
})();
"#;

/// The argument that starts the app as a sandbox process (see `run_js_isolated` and `child_main`).
pub const CHILD_FLAG: &str = "--snugbolt-run-js";
/// Memory cap for the sandbox process (Windows; enforced by a job object).
pub const CHILD_MAX_BYTES: usize = 768 * 1024 * 1024;

/// Run `code` in a separate process: `exe CHILD_FLAG`, code on stdin, a JSON result on stdout. A script that never ends
/// (nested loops get past the per-loop limit) or allocates without end is killed when the time is up, and it can never crash
/// or slow down the app itself. This is what the app uses; `run_js` is the in-process engine it runs.
pub fn run_js_isolated(exe: &std::path::Path, code: &str, timeout: Duration) -> Result<String, String> {
    let mut cmd = std::process::Command::new(exe);
    cmd.arg(CHILD_FLAG);
    run_js_with(cmd, code, timeout)
}

/// The parent side of `run_js_isolated`, with any command (tests use a shell script).
pub fn run_js_with(mut cmd: std::process::Command, code: &str, timeout: Duration) -> Result<String, String> {
    use std::io::{Read, Write};
    use std::process::Stdio;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| format!("could not start the sandbox: {e}"))?;
    #[cfg(windows)]
    let job = crate::engine::job::assign_limited(&child, CHILD_MAX_BYTES);
    #[cfg(windows)]
    struct JobGuard(Option<isize>);
    #[cfg(windows)]
    impl Drop for JobGuard { fn drop(&mut self) { crate::engine::job::close(self.0.take()); } }
    #[cfg(windows)]
    let _job = JobGuard(job); // closed when this function returns (the process has ended or was killed by then)
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(code.as_bytes()); // dropped here: the child sees the end of the code
    }
    let mut out = child.stdout.take().ok_or("could not start the sandbox")?;
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = (&mut out).take(1_000_000).read_to_end(&mut buf);
        let _ = tx.send(buf);
    });
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if start.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("the code took longer than {}s and was stopped", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(10)),
            Err(e) => return Err(format!("the sandbox failed: {e}")),
        }
    }
    let buf = rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let v: serde_json::Value = serde_json::from_slice(&buf).map_err(|_| "the code used too much memory or crashed the sandbox".to_string())?;
    let text = v["text"].as_str().unwrap_or("").to_string();
    if v["ok"].as_bool() == Some(true) { Ok(text) } else { Err(text) }
}

/// The sandbox process: read the code from stdin, run it, print `{"ok": bool, "text": "..."}` and exit.
/// The app calls this first thing in `main` when it was started with `CHILD_FLAG`.
pub fn child_main() -> ! {
    use std::io::{Read, Write};
    let mut code = String::new();
    let _ = std::io::stdin().take(2_000_000).read_to_string(&mut code);
    // The parent enforces the real time limit by ending this process.
    let r = run_js(&code, Duration::from_secs(24 * 3600));
    let v = match r { Ok(t) => serde_json::json!({"ok": true, "text": t}), Err(t) => serde_json::json!({"ok": false, "text": t}) };
    let mut so = std::io::stdout();
    let _ = so.write_all(v.to_string().as_bytes());
    let _ = so.flush();
    std::process::exit(0)
}

/// Run `code` in this process. Returns the console output plus the value of the last expression, or an error text.
/// A script that outlives `timeout` keeps running on its thread: the app uses `run_js_isolated` instead.
pub fn run_js(code: &str, timeout: Duration) -> Result<String, String> {
    let code = code.to_string();
    let (tx, rx) = mpsc::channel();
    // A bigger stack keeps deep (but bounded) recursion from overflowing the host thread.
    let spawned = std::thread::Builder::new().stack_size(32 * 1024 * 1024).spawn(move || {
        let _ = tx.send(eval(&code));
    });
    if spawned.is_err() {
        return Err("could not start the sandbox".into());
    }
    match rx.recv_timeout(timeout) {
        Ok(r) => r,
        Err(_) => Err(format!("the code took longer than {}s and was abandoned", timeout.as_secs())),
    }
}

fn eval(code: &str) -> Result<String, String> {
    // IdleModuleLoader refuses every `import`, so a script can never read a file through the module system.
    let mut ctx = Context::builder().module_loader(Rc::new(IdleModuleLoader)).build().map_err(|e| format!("sandbox setup failed: {e}"))?;
    ctx.runtime_limits_mut().set_loop_iteration_limit(LOOP_LIMIT);
    ctx.runtime_limits_mut().set_recursion_limit(RECURSION_LIMIT);
    ctx.eval(Source::from_bytes(PRELUDE)).map_err(|e| format!("sandbox setup failed: {e}"))?;

    let result = ctx.eval(Source::from_bytes(code));
    ctx.run_jobs(); // let promise callbacks (then/catch) finish
    let printed = ctx
        .eval(Source::from_bytes("__out.join('\\n')"))
        .ok()
        .and_then(|v| v.to_string(&mut ctx).ok())
        .map(|s| s.to_std_string_escaped())
        .unwrap_or_default();

    let value = match result {
        Ok(v) => {
            let _ = ctx.register_global_property(js_string!("__v"), v, Attribute::all());
            ctx.eval(Source::from_bytes("(typeof __v === 'undefined') ? '' : (typeof __v === 'string' ? __v : (function(){ try { var j = JSON.stringify(__v); return j === undefined ? String(__v) : j; } catch (e) { return String(__v); } })())"))
                .ok()
                .and_then(|v: JsValue| v.to_string(&mut ctx).ok())
                .map(|s| s.to_std_string_escaped())
                .unwrap_or_default()
        }
        Err(e) => {
            let msg = e.to_string();
            let mut out = printed;
            if !out.is_empty() {
                out.push('\n');
            }
            return Err(format!("{out}Error: {msg}").chars().take(MAX_OUTPUT_CHARS).collect());
        }
    };
    let mut text = printed;
    if !value.is_empty() {
        if !text.is_empty() {
            text.push('\n');
        }
        text.push_str("=> ");
        text.push_str(&value);
    }
    if text.is_empty() {
        text = "(no output)".into();
    }
    if text.chars().count() > MAX_OUTPUT_CHARS {
        text = text.chars().take(MAX_OUTPUT_CHARS).collect::<String>() + "\n[output cut]";
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(code: &str) -> Result<String, String> {
        run_js(code, Duration::from_secs(10))
    }

    #[test]
    fn evaluates_expressions_and_prints() {
        assert_eq!(run("2 ** 10").unwrap(), "=> 1024");
        assert_eq!(run("console.log('hi', 3); console.log({a: 1}); 1 + 1").unwrap(), "hi 3\n{\"a\":1}\n=> 2");
        assert_eq!(run("[1,2,3].map(x => x * 2)").unwrap(), "=> [2,4,6]");
        assert_eq!(run("let t = 0; for (let i = 1; i <= 100; i++) t += i; t").unwrap(), "=> 5050");
        assert_eq!(run("var x = 5;").unwrap(), "(no output)");
    }

    #[test]
    fn does_real_data_work() {
        let code = "const rows = [['a', 3], ['b', 5], ['c', 4]]; const total = rows.reduce((s, r) => s + r[1], 0); `avg=${(total / rows.length).toFixed(2)}`";
        assert_eq!(run(code).unwrap(), "=> avg=4.00");
        assert_eq!(run("new Date(Date.UTC(2026, 10, 29)).toISOString()").unwrap(), "=> 2026-11-29T00:00:00.000Z");
    }

    #[test]
    fn reports_errors_plainly() {
        let e = run("let = ;").unwrap_err();
        assert!(e.contains("Error"), "{e}");
        let e = run("console.log('before'); undefinedFunction()").unwrap_err();
        assert!(e.starts_with("before\nError"), "{e}");
    }

    #[test]
    fn has_no_access_to_the_machine() {
        for code in ["require('fs')", "process.env", "fetch('http://example.com')", "XMLHttpRequest", "import('fs')", "Deno", "window", "globalThis.process"] {
            if code.starts_with("import") { continue; } // a rejected Promise is an object; covered by imports_cannot_read_files
            let r = run(&format!("typeof ({code})"));
            // either a ReferenceError or the type "undefined": never a usable object
            if let Ok(v) = r {
                assert!(v.contains("undefined"), "{code} gave {v}");
            }
        }
        assert!(run("require('fs').readFileSync('/etc/passwd')").is_err());
    }

    #[test]
    fn imports_cannot_read_files() {
        let d = std::env::temp_dir().join(format!("snug-sandbox-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("secret.js");
        std::fs::write(&f, "export const secret = 42;").unwrap();
        let code = format!("var r = 'pending'; import('{}').then(function (m) {{ r = 'LOADED ' + m.secret; }}).catch(function (e) {{ r = 'blocked'; }}); 0", f.display());
        let out = run(&code).unwrap();
        assert!(out.contains("=> 0"), "{out}");
        let out = run(&format!("{code}; r")).unwrap();
        assert!(!out.contains("LOADED"), "a module file was loaded: {out}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn runaway_code_is_stopped() {
        let t0 = std::time::Instant::now();
        let r = run_js("while (true) {}", Duration::from_secs(20));
        assert!(r.is_err(), "{r:?}");
        assert!(t0.elapsed() < Duration::from_secs(20), "the loop limit ends it before the timeout: {:?}", t0.elapsed());
        assert!(run("function f(n) { return f(n + 1) + 1 } f(0)").is_err(), "runaway recursion is bounded");
    }

    #[cfg(unix)]
    #[test]
    fn the_isolated_runner_reads_results_and_kills_runaway_processes() {
        let sh = |script: &str| { let mut c = std::process::Command::new("sh"); c.args(["-c", script]); c };
        assert_eq!(run_js_with(sh(r#"cat >/dev/null; printf '{"ok":true,"text":"=> 4"}'"#), "2+2", Duration::from_secs(5)).unwrap(), "=> 4");
        assert_eq!(run_js_with(sh(r#"cat >/dev/null; printf '{"ok":false,"text":"Error: x"}'"#), "x", Duration::from_secs(5)).unwrap_err(), "Error: x");
        // The code arrives on stdin.
        assert_eq!(run_js_with(sh(r#"c=$(cat); printf '{"ok":true,"text":"%s"}' "$c""#), "hello", Duration::from_secs(5)).unwrap(), "hello");
        // A process that never ends is stopped at the time limit, and nothing of it keeps running.
        let t0 = std::time::Instant::now();
        let e = run_js_with(sh("cat >/dev/null; while :; do :; done"), "", Duration::from_millis(800)).unwrap_err();
        assert!(e.contains("stopped") && t0.elapsed() < Duration::from_secs(4), "{e}");
        // A crash (no result printed) is reported plainly.
        assert!(run_js_with(sh("cat >/dev/null; exit 3"), "", Duration::from_secs(5)).unwrap_err().contains("crashed"));
    }

    #[test]
    fn long_output_is_cut() {
        let r = run("let s = ''; for (let i = 0; i < 20000; i++) s += 'x'; console.log(s); 1").unwrap();
        assert!(r.contains("[output cut]") && r.chars().count() < MAX_OUTPUT_CHARS + 30);
    }
}
