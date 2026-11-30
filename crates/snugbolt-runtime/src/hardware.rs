//! Detect CPU, RAM and (NVIDIA) GPU so the Models screen can say what will fit.
//! Non-NVIDIA GPUs are reported as unknown VRAM; the engine still tries Vulkan.

use serde::{Deserialize, Serialize};
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Hardware {
    pub cpu_name: String,
    pub cpu_threads: usize,
    pub ram_mb: u64,
    pub gpu_name: Option<String>,
    pub vram_mb: u64,
}

pub fn detect() -> Hardware {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    sys.refresh_cpu_all();
    let cpu_name = sys.cpus().first().map(|c| c.brand().trim().to_string()).unwrap_or_default();
    let (gpu_name, vram_mb) = nvidia_smi().unwrap_or((None, 0));
    Hardware {
        cpu_name,
        cpu_threads: std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4),
        ram_mb: sys.total_memory() / (1024 * 1024),
        gpu_name,
        vram_mb,
    }
}

fn nvidia_smi() -> Option<(Option<String>, u64)> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    let out = cmd.output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(parse_nvidia_smi(&String::from_utf8_lossy(&out.stdout)))
}

/// Memory that is free right now (for the "low memory" warning). VRAM is only known for NVIDIA cards.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Usage {
    pub ram_free_mb: u64,
    pub ram_total_mb: u64,
    pub vram_free_mb: Option<u64>,
}

pub fn usage() -> Usage {
    let mut sys = sysinfo::System::new();
    sys.refresh_memory();
    Usage { ram_free_mb: sys.available_memory() / (1024 * 1024), ram_total_mb: sys.total_memory() / (1024 * 1024), vram_free_mb: nvidia_free_vram() }
}

fn nvidia_free_vram() -> Option<u64> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=memory.free", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() { return None; }
    parse_free_vram(&String::from_utf8_lossy(&out.stdout))
}

/// Free memory of the card with the most free memory. Input: one number (MiB) per line.
pub fn parse_free_vram(text: &str) -> Option<u64> {
    text.lines().filter_map(|l| l.trim().parse::<u64>().ok()).max()
}

/// Picks the GPU with the most memory. Input: lines like `NVIDIA GeForce RTX 3050 Laptop GPU, 6144`.
pub fn parse_nvidia_smi(text: &str) -> (Option<String>, u64) {
    text.lines()
        .filter_map(|l| {
            let (name, mem) = l.rsplit_once(',')?;
            Some((name.trim().to_string(), mem.trim().parse::<u64>().ok()?))
        })
        .max_by_key(|(_, m)| *m)
        .map(|(n, m)| (Some(n), m))
        .unwrap_or((None, 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_single_and_multi_gpu() {
        assert_eq!(parse_nvidia_smi("NVIDIA GeForce RTX 3050 Laptop GPU, 6144\n"), (Some("NVIDIA GeForce RTX 3050 Laptop GPU".into()), 6144));
        let (n, m) = parse_nvidia_smi("GPU A, 4096\nGPU B, 12288\n");
        assert_eq!((n.as_deref(), m), (Some("GPU B"), 12288));
    }

    #[test]
    fn empty_or_garbage_means_no_gpu() {
        assert_eq!(parse_nvidia_smi(""), (None, 0));
        assert_eq!(parse_nvidia_smi("No devices were found"), (None, 0));
    }

    #[test]
    fn free_vram_is_the_largest_value() {
        assert_eq!(parse_free_vram("1200\n4096\n"), Some(4096));
        assert_eq!(parse_free_vram("No devices were found"), None);
    }

    #[test]
    fn detect_returns_sane_values() {
        let h = detect();
        assert!(h.cpu_threads >= 1);
        assert!(h.ram_mb > 256);
    }
}
