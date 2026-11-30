//! Temperature guard. Reads the graphics card (NVIDIA, through nvidia-smi) and, where Windows or Linux report it, the processor.
//! When a part gets hotter than its limit the app slows the model down a little (it paces how fast it reads the answer, which
//! makes the engine wait and the hardware rest) and says so; when it has cooled by a few degrees the pace is restored.

use serde::{Deserialize, Serialize};
use std::process::Command;

/// Limits (degrees Celsius). A graphics card throttles itself around 83 to 87, a laptop CPU around 95 to 100; staying under
/// these keeps fans calm and the PC comfortable in a warm room.
pub const DEFAULT_GPU_LIMIT: u32 = 80;
pub const DEFAULT_CPU_LIMIT: u32 = 88;
/// The pace is restored once the part is this many degrees below its limit.
pub const COOL_MARGIN: u32 = 6;
/// The slowest pace: this many milliseconds are waited for every token (about 8 words a second at most).
pub const MAX_DELAY_MS: u32 = 120;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Temps {
    pub gpu_c: Option<u32>,
    pub cpu_c: Option<u32>,
}

/// Read both temperatures now (None for a part that reports nothing).
pub fn read() -> Temps {
    Temps { gpu_c: gpu_temp(), cpu_c: cpu_temp() }
}

fn gpu_temp() -> Option<u32> {
    let mut cmd = Command::new("nvidia-smi");
    cmd.args(["--query-gpu=temperature.gpu", "--format=csv,noheader,nounits"]);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let out = cmd.output().ok()?;
    if !out.status.success() { return None; }
    parse_gpu(&String::from_utf8_lossy(&out.stdout))
}

/// Hottest value among the cards. One number (degrees) per line.
pub fn parse_gpu(text: &str) -> Option<u32> {
    text.lines().filter_map(|l| l.trim().parse::<u32>().ok()).filter(|t| (1..150).contains(t)).max()
}

fn cpu_temp() -> Option<u32> {
    let comps = sysinfo::Components::new_with_refreshed_list();
    let mut best: Option<f32> = None;
    for c in comps.iter() {
        let l = c.label().to_lowercase();
        if l.contains("cpu") || l.contains("core") || l.contains("package") || l.contains("tctl") || l.contains("k10temp") {
            let t = c.temperature();
            if t.is_finite() && t > 0.0 && t < 150.0 { best = Some(best.map_or(t, |b| b.max(t))); }
        }
    }
    best.map(|t| t.round() as u32)
}

/// Which part is too hot, if any.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hot { Gpu, Cpu }

/// The new pause per token. Over the limit: slower in steps that grow with how far over it is. Cooled down (below limit minus
/// the margin): faster again, step by step. In between: unchanged (no flapping).
pub fn next_delay(current_ms: u32, temp: Option<u32>, limit: u32) -> u32 {
    let Some(t) = temp else { return current_ms };
    if t > limit {
        let step = 10 + (t - limit) * 8;
        (current_ms + step).min(MAX_DELAY_MS)
    } else if t + COOL_MARGIN <= limit {
        current_ms.saturating_sub(10)
    } else {
        current_ms
    }
}

/// One control step for both parts. Returns the new delay and what is hot (the part furthest over its limit).
pub fn control(current_ms: u32, t: &Temps, gpu_limit: u32, cpu_limit: u32) -> (u32, Option<Hot>) {
    let g = next_delay(current_ms, t.gpu_c, gpu_limit);
    let c = next_delay(current_ms, t.cpu_c, cpu_limit);
    // The slower of the two wins: if either part is too hot the pace stays low; both must be cool to speed up.
    let new = g.max(c);
    let over = |temp: Option<u32>, limit: u32| temp.map(|x| x as i64 - limit as i64).unwrap_or(i64::MIN);
    let hot = if over(t.gpu_c, gpu_limit) > 0 || over(t.cpu_c, cpu_limit) > 0 {
        Some(if over(t.gpu_c, gpu_limit) >= over(t.cpu_c, cpu_limit) { Hot::Gpu } else { Hot::Cpu })
    } else { None };
    (new, hot)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvidia_output_is_parsed() {
        assert_eq!(parse_gpu("63\n71\n"), Some(71));
        assert_eq!(parse_gpu("No devices were found"), None);
        assert_eq!(parse_gpu("[N/A]"), None);
    }

    #[test]
    fn it_slows_down_when_hot_and_speeds_up_when_cool_without_flapping() {
        let mut d = 0;
        for t in [85, 86, 87] { d = next_delay(d, Some(t), 80); }
        assert!(d > 60 && d <= MAX_DELAY_MS, "slower and bounded: {d}");
        for _ in 0..30 { d = next_delay(d, Some(99), 80); }
        assert_eq!(d, MAX_DELAY_MS, "never slower than the floor");
        assert_eq!(next_delay(50, Some(78), 80), 50, "just under the limit: no change (no flapping)");
        assert_eq!(next_delay(50, Some(70), 80), 40, "cooled by 6 degrees: speeds up in small steps");
        let mut d = 30; for _ in 0..5 { d = next_delay(d, Some(60), 80); }
        assert_eq!(d, 0);
        assert_eq!(next_delay(40, None, 80), 40, "no reading: nothing changes");
    }

    #[test]
    fn the_hotter_of_the_two_parts_decides_and_is_named() {
        let t = Temps { gpu_c: Some(84), cpu_c: Some(70) };
        let (d, hot) = control(0, &t, 80, 88);
        assert!(d > 0 && hot == Some(Hot::Gpu));
        let t = Temps { gpu_c: Some(60), cpu_c: Some(95) };
        assert_eq!(control(0, &t, 80, 88).1, Some(Hot::Cpu));
        // cool GPU must not speed things up while the CPU is still hot
        let (d2, _) = control(60, &Temps { gpu_c: Some(50), cpu_c: Some(95) }, 80, 88);
        assert!(d2 >= 60);
        assert_eq!(control(0, &Temps { gpu_c: Some(60), cpu_c: Some(60) }, 80, 88), (0, None));
        assert_eq!(control(0, &Temps::default(), 80, 88), (0, None), "a PC that reports no temperature is never slowed");
    }
}
