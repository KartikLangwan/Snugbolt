//! Temperature guard. Reads the graphics card (NVIDIA, through nvidia-smi) and, where Windows or Linux report it, the processor.
//! When a part gets hotter than its limit the app slows the model down a little (it paces how fast it reads the answer, which
//! makes the engine wait and the hardware rest) and says so; when it has cooled by a few degrees the pace is restored.

use serde::{Deserialize, Serialize};
use std::process::Command;

/// Limits (degrees Celsius). A graphics card throttles itself around 83 to 87, a laptop CPU around 95 to 100; staying under
/// these keeps fans calm and the PC comfortable in a warm room.
pub const DEFAULT_GPU_LIMIT: u32 = 80;
pub const DEFAULT_CPU_LIMIT: u32 = 90;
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

/// The temperature of the processor itself, never of the motherboard. Only sensors that are named as processor sensors count
/// (package, die, core, Tctl/Tdie); board, ACPI zone, chipset, drive and graphics sensors are ignored. Windows does not
/// expose the processor sensors to ordinary programs, so there it is read from LibreHardwareMonitor / OpenHardwareMonitor if
/// that program is running with its remote web server on (127.0.0.1:8085). Otherwise there is no reading, and the guard
/// simply does not use the processor (it never guesses).
fn cpu_temp() -> Option<u32> {
    let comps = sysinfo::Components::new_with_refreshed_list();
    let sensors: Vec<(String, f32)> = comps.iter().map(|c| (c.label().to_string(), c.temperature())).collect();
    pick_cpu_sensor(&sensors).or_else(lhm_cpu_temp)
}

/// From (label, degrees) pairs, the processor's temperature: the package / die value if there is one, else the hottest core.
pub fn pick_cpu_sensor(sensors: &[(String, f32)]) -> Option<u32> {
    const NOT_CPU: &[&str] = &["acpi", "zone", "board", "mobo", "motherboard", "system", "pch", "chipset", "nvme", "ssd", "drive", "gpu", "amdgpu", "nouveau", "battery", "wifi", "iwlwifi", "ambient", "vrm", "sodimm", "memory"];
    let ok = |t: f32| t.is_finite() && t > 0.0 && t < 150.0;
    let cpu: Vec<(String, f32)> = sensors.iter().filter(|(l, t)| {
        let l = l.to_lowercase();
        ok(*t) && !NOT_CPU.iter().any(|b| l.contains(b)) && (l.contains("cpu") || l.contains("package") || l.contains("tctl") || l.contains("tdie") || l.contains("k10temp") || l.contains("coretemp") || l.starts_with("core ") || l.contains(" core "))
    }).map(|(l, t)| (l.to_lowercase(), *t)).collect();
    let pkg = cpu.iter().filter(|(l, _)| l.contains("package") || l.contains("tctl") || l.contains("tdie") || l.contains("cpu temp") || l == "cpu").map(|(_, t)| *t).fold(None, |a: Option<f32>, t| Some(a.map_or(t, |x| x.max(t))));
    let any = cpu.iter().map(|(_, t)| *t).fold(None, |a: Option<f32>, t| Some(a.map_or(t, |x| x.max(t))));
    pkg.or(any).map(|t| t.round() as u32)
}

/// LibreHardwareMonitor's remote web server (`/data.json`): the CPU package temperature from its sensor tree.
fn lhm_cpu_temp() -> Option<u32> {
    let agent = crate::http_local();
    let v: serde_json::Value = agent.get("http://127.0.0.1:8085/data.json").timeout(std::time::Duration::from_millis(400)).call().ok()?.into_json().ok()?;
    parse_lhm(&v)
}

/// Walk the sensor tree: a node under a CPU whose name is the package / Tctl / Tdie / core temperature, with a value like "62.0 °C".
pub fn parse_lhm(root: &serde_json::Value) -> Option<u32> {
    fn temp_of(v: &serde_json::Value) -> Option<f32> {
        let t = v.get("Value")?.as_str()?;
        if !t.contains('°') { return None; }
        t.split(|c: char| !(c.is_ascii_digit() || c == '.' || c == ',')).find(|p| !p.is_empty())?.replace(',', ".").parse().ok()
    }
    fn walk(n: &serde_json::Value, in_cpu: bool, out: &mut Vec<(String, f32)>) {
        let text = n.get("Text").and_then(|t| t.as_str()).unwrap_or("");
        let lower = text.to_lowercase();
        // A hardware node is a CPU when its name looks like one (the sensor nodes below it carry no such word).
        let cpu_here = in_cpu || lower.contains("intel core") || lower.contains("ryzen") || lower.contains("xeon") || lower.contains("threadripper") || lower.contains("amd fx") || lower.contains("core i") || lower.contains("celeron") || lower.contains("pentium");
        if in_cpu {
            if let Some(t) = temp_of(n) { out.push((text.to_string(), t)); }
        }
        if let Some(ch) = n.get("Children").and_then(|c| c.as_array()) { for c in ch { walk(c, cpu_here, out); } }
    }
    let mut found = Vec::new();
    walk(root, false, &mut found);
    pick_cpu_sensor(&found.into_iter().map(|(l, t)| (if l.to_lowercase().contains("package") || l.to_lowercase().contains("tctl") || l.to_lowercase().contains("tdie") { l } else { format!("core {l}") }, t)).collect::<Vec<_>>())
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
    fn only_processor_sensors_count_never_the_motherboard() {
        let s = |v: &[(&str, f32)]| v.iter().map(|(l, t)| (l.to_string(), *t)).collect::<Vec<_>>();
        // Linux: the ACPI zone and the drive are not the CPU.
        assert_eq!(pick_cpu_sensor(&s(&[("acpitz temp1", 99.0), ("nvme Composite", 70.0), ("coretemp Package id 0", 61.0), ("coretemp Core 0", 58.0), ("coretemp Core 1", 64.0)])), Some(61));
        // No package value: the hottest core.
        assert_eq!(pick_cpu_sensor(&s(&[("Core 0", 55.0), ("Core 1", 63.0), ("SYSTIN motherboard", 88.0)])), Some(63));
        // AMD
        assert_eq!(pick_cpu_sensor(&s(&[("k10temp Tctl", 67.0), ("amdgpu edge", 80.0)])), Some(67));
        // Only board / chipset / thermal zone sensors: no CPU reading at all (never a guess).
        assert_eq!(pick_cpu_sensor(&s(&[("Thermal Zone 0", 70.0), ("ACPI\\ThermalZone\\TZ00", 71.0), ("PCH temp", 50.0)])), None);
        assert_eq!(pick_cpu_sensor(&s(&[("coretemp Package id 0", 0.0), ("Core 0", f32::NAN)])), None, "broken readings are ignored");
    }

    #[test]
    fn librehardwaremonitor_tree_gives_the_cpu_package_temperature() {
        let tree = serde_json::json!({"Text": "Sensor", "Children": [{"Text": "MY-PC", "Children": [
            {"Text": "ASUS PRIME B450", "Children": [{"Text": "Temperatures", "Children": [{"Text": "System", "Value": "34.0 °C"}, {"Text": "Chipset", "Value": "52.0 °C"}]}]},
            {"Text": "AMD Ryzen 5 5600X", "Children": [{"Text": "Temperatures", "Children": [{"Text": "Core (Tctl/Tdie)", "Value": "71.5 °C"}, {"Text": "CCD1 (Tdie)", "Value": "66.0 °C"}]}, {"Text": "Load", "Children": [{"Text": "CPU Total", "Value": "12,0 %"}]}]},
            {"Text": "NVIDIA GeForce RTX 3050", "Children": [{"Text": "Temperatures", "Children": [{"Text": "GPU Core", "Value": "75.0 °C"}]}]}
        ]}]});
        assert_eq!(parse_lhm(&tree), Some(72), "the CPU value, not the board's or the graphics card's");
        assert_eq!(parse_lhm(&serde_json::json!({"Text": "x"})), None);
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
