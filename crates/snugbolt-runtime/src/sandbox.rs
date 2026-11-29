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

/// Run `code`. Returns the console output plus the value of the last expression, or an error text.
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
    let _ = ctx.run_jobs(); // let promise callbacks (then/catch) finish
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
            match r {
                Ok(v) => assert!(v.contains("undefined"), "{code} gave {v}"),
                Err(_) => {}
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

    #[test]
    fn long_output_is_cut() {
        let r = run("let s = ''; for (let i = 0; i < 20000; i++) s += 'x'; console.log(s); 1").unwrap();
        assert!(r.contains("[output cut]") && r.chars().count() < MAX_OUTPUT_CHARS + 30);
    }
}
