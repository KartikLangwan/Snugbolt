//! Manages one `llama-server` child process: build arguments, start, wait until healthy, stop.
//! One model at a time. Fast-load choices: mmap (default), `--fit on` to place layers on the GPU
//! automatically, flash attention, a single slot, prompt-cache reuse, and idle sleep.

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error("llama-server not found at {0}")]
    BinaryMissing(String),
    #[error("model file not found: {0}")]
    ModelMissing(String),
    #[error("could not start the engine: {0}")]
    Spawn(String),
    #[error("the engine stopped while loading the model. Last log lines:\n{0}")]
    Exited(String),
    #[error("the model took too long to load (over {0}s)")]
    Timeout(u64),
    #[error("loading was cancelled")]
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EngineOpts {
    pub ctx: u32,
    /// 0 = let llama.cpp decide.
    pub threads: u32,
    pub flash_attn: bool,
    /// Unload the model after this many idle minutes (0 = never). The server reloads on demand.
    pub idle_minutes: u32,
    /// Store the context cache in 8 bits: about half the memory for a very small quality cost (needs flash attention).
    pub kv_quant: bool,
}

impl Default for EngineOpts {
    fn default() -> Self {
        Self { ctx: 8192, threads: 0, flash_attn: true, idle_minutes: 0, kv_quant: false }
    }
}

static MMPROJ_CHOSEN: std::sync::Mutex<std::collections::BTreeMap<PathBuf, PathBuf>> = std::sync::Mutex::new(std::collections::BTreeMap::new());

/// The projectors the user picked by hand for imported models (model file -> projector file). Set at start-up and on import.
pub fn set_chosen_mmproj(map: std::collections::BTreeMap<PathBuf, PathBuf>) { if let Ok(mut m) = MMPROJ_CHOSEN.lock() { *m = map; } }

/// Does this file name look like a vision projector (not a model)?
pub fn is_mmproj_name(path: &Path) -> bool { path.file_name().map(|n| n.to_string_lossy().to_lowercase().contains("mmproj")).unwrap_or(false) }

/// The vision projector a model needs to see pictures. Snugbolt saves it as `<name>.mmproj.gguf`. Files from other places are
/// found too: `mmproj-<name>.gguf`, `<name>-mmproj*.gguf`, `<name>.mmproj-*.gguf`, or the only projector in a folder that holds
/// only this one model.
pub fn mmproj_for(model: &Path) -> Option<PathBuf> {
    // A projector the user chose for an imported model wins over any guess from file names.
    if let Some(p) = MMPROJ_CHOSEN.lock().ok().and_then(|m| m.get(model).cloned()) { if p.is_file() { return Some(p); } }
    let stem = model.file_stem()?.to_string_lossy().into_owned();
    let dir = model.parent()?;
    let own = model.with_file_name(format!("{stem}.mmproj.gguf"));
    if own.is_file() { return Some(own); }
    let lower_stem = stem.to_lowercase();
    let mut projectors: Vec<PathBuf> = Vec::new();
    let mut models = 0;
    for e in std::fs::read_dir(dir).ok()?.flatten() {
        let p = e.path();
        let name = e.file_name().to_string_lossy().to_lowercase();
        if !p.is_file() || !name.ends_with(".gguf") { continue; }
        if name.contains("mmproj") { projectors.push(p); } else { models += 1; }
    }
    let named = projectors.iter().find(|p| {
        let n = p.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
        n == format!("mmproj-{lower_stem}.gguf") || n.starts_with(&format!("{lower_stem}-mmproj")) || n.starts_with(&format!("{lower_stem}.mmproj"))
    });
    if let Some(p) = named { return Some(p.clone()); }
    if models == 1 && projectors.len() == 1 { return projectors.pop(); }
    None
}

pub fn build_args(model: &Path, port: u16, o: &EngineOpts) -> Vec<String> {
    let mut a: Vec<String> = vec![
        "-m".into(), model.to_string_lossy().into_owned(),
        "--host".into(), "127.0.0.1".into(),
        "--port".into(), port.to_string(),
        "-c".into(), o.ctx.to_string(),
        // `--fit on` picks GPU layers (and trims context if needed) for the available memory.
        "-fit".into(), "on".into(),
        "-fa".into(), if o.flash_attn { "on".into() } else { "off".into() },
        // One user, one slot: less memory, and the prompt cache is reused between turns.
        "-np".into(), "1".into(),
        "--cache-reuse".into(), "256".into(),
        "--jinja".into(),
    ];
    if let Some(mm) = mmproj_for(model) {
        a.push("--mmproj".into());
        a.push(mm.to_string_lossy().into_owned());
    }
    if o.kv_quant && o.flash_attn {
        for x in ["-ctk", "q8_0", "-ctv", "q8_0"] { a.push(x.into()); }
    }
    if o.threads > 0 {
        a.push("-t".into());
        a.push(o.threads.to_string());
    }
    if o.idle_minutes > 0 {
        a.push("--sleep-idle-seconds".into());
        a.push((o.idle_minutes * 60).to_string());
    }
    a
}

pub struct Engine {
    child: Child,
    pub port: u16,
    pub model: PathBuf,
    pub load_ms: u128,
    /// The context window the engine actually uses (from /props; `--fit` may lower it to fit memory). 0 if unknown.
    pub n_ctx: u32,
    log_path: PathBuf,
    pid_file: PathBuf,
}

impl Engine {
    pub fn base_url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Start the server and block until `/health` says the model is loaded.
    pub fn start(binary: &Path, model: &Path, opts: &EngineOpts, log_dir: &Path, timeout_s: u64) -> Result<Engine, EngineError> {
        Self::start_cancellable(binary, model, opts, log_dir, timeout_s, &std::sync::atomic::AtomicBool::new(false))
    }

    /// Like `start`, but stops loading (and the process) as soon as `cancel` is set.
    pub fn start_cancellable(binary: &Path, model: &Path, opts: &EngineOpts, log_dir: &Path, timeout_s: u64, cancel: &std::sync::atomic::AtomicBool) -> Result<Engine, EngineError> {
        if !binary.exists() {
            return Err(EngineError::BinaryMissing(binary.display().to_string()));
        }
        if !model.exists() {
            return Err(EngineError::ModelMissing(model.display().to_string()));
        }
        let port = free_port().map_err(|e| EngineError::Spawn(e.to_string()))?;
        std::fs::create_dir_all(log_dir).ok();
        let log_path = log_dir.join("llama-server.log");
        let log = File::create(&log_path).map_err(|e| EngineError::Spawn(e.to_string()))?;
        let log2 = log.try_clone().map_err(|e| EngineError::Spawn(e.to_string()))?;

        let mut cmd = Command::new(binary);
        // Only this app may use the engine: other programs on the PC (or a web page probing local ports) get 401.
        // Passed in the environment, not on the command line, so it does not show in process lists.
        cmd.env("LLAMA_API_KEY", engine_key());
        cmd.args(build_args(model, port, opts)).stdout(Stdio::from(log)).stderr(Stdio::from(log2)).stdin(Stdio::null());
        if let Some(dir) = binary.parent() {
            cmd.current_dir(dir);
            #[cfg(target_os = "linux")]
            cmd.env("LD_LIBRARY_PATH", dir);
        }
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
        }
        let t0 = Instant::now();
        let child = cmd.spawn().map_err(|e| EngineError::Spawn(e.to_string()))?;
        #[cfg(windows)]
        job::assign(&child); // Windows: the engine dies with the app, even if the app is killed
        let _ = std::fs::write(log_dir.join(PID_FILE), child.id().to_string());
        let mut eng = Engine { child, port, model: model.to_path_buf(), load_ms: 0, n_ctx: 0, log_path, pid_file: log_dir.join(PID_FILE) };
        eng.wait_healthy(timeout_s, cancel)?;
        eng.load_ms = t0.elapsed().as_millis();
        eng.n_ctx = eng.read_n_ctx().unwrap_or(0);
        Ok(eng)
    }

    fn wait_healthy(&mut self, timeout_s: u64, cancel: &std::sync::atomic::AtomicBool) -> Result<(), EngineError> {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(2)).build();
        let url = format!("{}/health", self.base_url());
        let start = Instant::now();
        loop {
            if let Ok(Some(_)) = self.child.try_wait() {
                return Err(EngineError::Exited(self.log_tail(12)));
            }
            if let Ok(r) = agent.get(&url).call() {
                if r.status() == 200 {
                    return Ok(());
                }
            }
            if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                self.stop();
                return Err(EngineError::Cancelled);
            }
            if start.elapsed() > Duration::from_secs(timeout_s) {
                let _ = self.child.kill();
                return Err(EngineError::Timeout(timeout_s));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn read_n_ctx(&self) -> Option<u32> {
        let agent = ureq::AgentBuilder::new().timeout(Duration::from_secs(3)).build();
        let v: serde_json::Value = agent.get(&format!("{}/props", self.base_url())).set("Authorization", &format!("Bearer {}", engine_key())).call().ok()?.into_json().ok()?;
        parse_n_ctx(&v)
    }

    pub fn is_running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    pub fn log_tail(&self, n: usize) -> String {
        let text = std::fs::read_to_string(&self.log_path).unwrap_or_default();
        let lines: Vec<&str> = text.lines().collect();
        lines[lines.len().saturating_sub(n)..].join("\n")
    }

    pub fn stop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.pid_file);
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        self.stop();
    }
}

const PID_FILE: &str = "llama-server.pid";

/// `n_ctx` from llama-server's /props answer (per slot, which is the whole window with `-np 1`).
pub fn parse_n_ctx(v: &serde_json::Value) -> Option<u32> {
    v.pointer("/default_generation_settings/n_ctx").or_else(|| v.get("n_ctx")).and_then(|x| x.as_u64()).filter(|n| *n > 0).map(|n| n as u32)
}

/// Called at app start: if a previous run left an engine behind (crash, Task Manager kill), stop it.
/// Only a process whose name still contains "llama-server" is touched, so a reused PID is safe.
pub fn kill_stale(dir: &Path) -> bool {
    let file = dir.join(PID_FILE);
    let Some(pid) = std::fs::read_to_string(&file).ok().and_then(|s| s.trim().parse::<u32>().ok()) else { return false };
    let _ = std::fs::remove_file(&file);
    let pid = sysinfo::Pid::from_u32(pid);
    let mut sys = sysinfo::System::new();
    sys.refresh_processes(sysinfo::ProcessesToUpdate::Some(&[pid]), true);
    match sys.process(pid) {
        Some(p) if p.name().to_string_lossy().to_lowercase().contains("llama-server") => p.kill(),
        _ => false,
    }
}

#[cfg(windows)]
pub(crate) mod job {
    //! A Windows Job Object with KILL_ON_JOB_CLOSE: when the app exits (even by being killed),
    //! Windows closes the job and ends every process in it.
    use std::os::windows::io::AsRawHandle;
    use std::sync::OnceLock;
    use windows_sys::Win32::System::JobObjects::*;

    static JOB: OnceLock<isize> = OnceLock::new();

    pub fn assign(child: &std::process::Child) {
        let job = *JOB.get_or_init(|| unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            SetInformationJobObject(h, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            h as isize
        });
        unsafe {
            AssignProcessToJobObject(job as _, child.as_raw_handle() as _);
        }
    }

    /// Like `assign`, in a job of its own that also caps the process's memory (the code sandbox): a script that allocates
    /// without end is stopped by Windows instead of using up the PC's memory.
    /// Returns the job; pass it to `close` once the process has ended.
    pub fn assign_limited(child: &std::process::Child, max_bytes: usize) -> Option<isize> {
        unsafe {
            let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if h.is_null() { assign(child); return None; }
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_PROCESS_MEMORY;
            info.ProcessMemoryLimit = max_bytes;
            SetInformationJobObject(h, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32);
            AssignProcessToJobObject(h, child.as_raw_handle() as _);
            // Kept open while the process runs: closing it ends the process (KILL_ON_JOB_CLOSE), and so does the app exiting.
            Some(h as isize)
        }
    }

    pub fn close(job: Option<isize>) {
        if let Some(h) = job { unsafe { windows_sys::Win32::Foundation::CloseHandle(h as _); } }
    }
}

/// The access key of every engine this app starts (random for each run of the app). `/health` stays open; everything else
/// needs `Authorization: Bearer <key>`.
pub fn engine_key() -> &'static str {
    static KEY: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    KEY.get_or_init(|| {
        let mut b = [0u8; 24];
        if getrandom::getrandom(&mut b).is_err() {
            let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
            b[..16].copy_from_slice(&t.to_le_bytes());
            b[16..20].copy_from_slice(&std::process::id().to_le_bytes());
        }
        format!("sb-{}", b.iter().map(|x| format!("{x:02x}")).collect::<String>())
    })
}

fn free_port() -> std::io::Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_projector_chosen_by_hand_wins_and_is_found_for_any_file_name() {
        let d = tempfile::tempdir().unwrap();
        let (m, v) = (d.path().join("some-vl-model.gguf"), d.path().join("vision-addon-f16.gguf"));
        std::fs::write(&m, b"x").unwrap(); std::fs::write(&v, b"x").unwrap();
        assert!(mmproj_for(&m).is_none(), "no naming match, no guess");
        set_chosen_mmproj([(m.clone(), v.clone())].into());
        assert_eq!(mmproj_for(&m), Some(v));
        set_chosen_mmproj(Default::default());
        assert!(mmproj_for(&m).is_none());
        assert!(is_mmproj_name(Path::new("/x/mmproj-F16.gguf")) && !is_mmproj_name(Path::new("/x/model.gguf")));
    }

    #[test]
    fn the_real_context_window_is_read_from_props() {
        assert_eq!(parse_n_ctx(&serde_json::json!({"default_generation_settings": {"n_ctx": 6144}})), Some(6144));
        assert_eq!(parse_n_ctx(&serde_json::json!({"n_ctx": 8192})), Some(8192));
        assert_eq!(parse_n_ctx(&serde_json::json!({})), None);
    }

    #[test]
    fn args_use_fit_single_slot_and_localhost_only() {
        let a = build_args(Path::new("/m/model.gguf"), 5050, &EngineOpts::default());
        let s = a.join(" ");
        assert!(s.contains("--host 127.0.0.1"), "never listen on the network");
        assert!(s.contains("-fit on") && s.contains("-np 1") && s.contains("--jinja") && s.contains("-fa on"));
        assert!(!s.contains("-ngl"), "layers are chosen by --fit");
        assert!(!s.contains("-t ") && !s.contains("--sleep-idle-seconds"));
    }

    #[test]
    fn vision_projector_is_passed_only_when_present() {
        let d = tempfile::tempdir().unwrap();
        let m = d.path().join("v.gguf");
        std::fs::write(&m, b"x").unwrap();
        assert!(!build_args(&m, 1, &EngineOpts::default()).contains(&"--mmproj".to_string()));
        std::fs::write(d.path().join("v.mmproj.gguf"), b"x").unwrap();
        let a = build_args(&m, 1, &EngineOpts::default());
        let i = a.iter().position(|x| x == "--mmproj").unwrap();
        assert!(a[i + 1].ends_with("v.mmproj.gguf"));
    }

    #[test]
    fn projectors_with_other_names_are_found_but_never_guessed_between_models() {
        let d = tempfile::tempdir().unwrap();
        let w = |n: &str| std::fs::write(d.path().join(n), b"x").unwrap();
        w("Model-A.gguf"); w("mmproj-Model-A.gguf");
        assert!(mmproj_for(&d.path().join("Model-A.gguf")).unwrap().ends_with("mmproj-Model-A.gguf"), "named after the model");
        // a second model in the folder: the lone projector is no longer assumed to belong to either one
        w("Model-B.gguf");
        assert!(mmproj_for(&d.path().join("Model-B.gguf")).is_none());
        assert!(mmproj_for(&d.path().join("Model-A.gguf")).is_some(), "but the one named after Model-A still is");
        let e = tempfile::tempdir().unwrap();
        std::fs::write(e.path().join("only.gguf"), b"x").unwrap();
        std::fs::write(e.path().join("mmproj-F16.gguf"), b"x").unwrap();
        assert!(mmproj_for(&e.path().join("only.gguf")).is_some(), "one model + one projector in a folder belong together");
    }

    #[test]
    fn optional_args_appear_only_when_set() {
        let o = EngineOpts { ctx: 4096, threads: 6, flash_attn: false, idle_minutes: 10, kv_quant: true };
        let s = build_args(Path::new("m.gguf"), 1, &o).join(" ");
        assert!(s.contains("-c 4096") && s.contains("-t 6") && s.contains("-fa off") && s.contains("--sleep-idle-seconds 600"));
        assert!(!s.contains("-ctk"), "the compressed cache needs flash attention, so it is not asked for without it");
        let q = build_args(Path::new("m.gguf"), 1, &EngineOpts { kv_quant: true, ..EngineOpts::default() }).join(" ");
        assert!(q.contains("-ctk q8_0 -ctv q8_0"));
    }

    #[cfg(unix)]
    #[test]
    fn stale_engine_is_stopped_but_other_processes_are_not() {
        let d = tempfile::tempdir().unwrap();
        // A harmless stand-in process literally named "llama-server".
        let fake = d.path().join("llama-server");
        std::fs::copy("/bin/sleep", &fake).unwrap();
        let mut child = Command::new(&fake).arg("60").spawn().unwrap();
        std::fs::write(d.path().join(PID_FILE), child.id().to_string()).unwrap();
        assert!(kill_stale(d.path()), "stale engine killed");
        assert!(child.wait().is_ok());
        assert!(!d.path().join(PID_FILE).exists());

        // A reused PID that now belongs to something else must be left alone.
        let mut other = Command::new("/bin/sleep").arg("5").spawn().unwrap();
        std::fs::write(d.path().join(PID_FILE), other.id().to_string()).unwrap();
        assert!(!kill_stale(d.path()), "unrelated process is not touched");
        assert!(other.try_wait().unwrap().is_none(), "still running");
        let _ = other.kill();
    }

    #[test]
    fn missing_files_give_clear_errors() {
        let d = tempfile::tempdir().unwrap();
        let e = Engine::start(&d.path().join("nope"), &d.path().join("m.gguf"), &EngineOpts::default(), d.path(), 1).err().unwrap();
        assert!(matches!(e, EngineError::BinaryMissing(_)));
        let bin = d.path().join("bin");
        std::fs::write(&bin, "").unwrap();
        let e = Engine::start(&bin, &d.path().join("m.gguf"), &EngineOpts::default(), d.path(), 1).err().unwrap();
        assert!(matches!(e, EngineError::ModelMissing(_)));
    }
}
