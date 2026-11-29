//! "Will this model fit?" badge for the Models screen. Heuristic, not a promise:
//! real fit depends on context length and the engine's `--fit` logic.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fit {
    /// Fully on GPU with headroom.
    Gpu,
    /// Fits on GPU but tight; reduce context or expect slowdowns.
    Tight,
    /// Does not fit VRAM; runs split GPU/CPU (slower).
    Partial,
    /// Does not fit even with system RAM.
    TooBig,
}

const MB: u64 = 1024 * 1024;
/// Runtime overhead on top of the file: KV cache at a modest context, compute buffers.
const OVERHEAD_BYTES: u64 = 700 * MB;

pub fn estimate_fit(model_bytes: u64, vram_bytes: u64, ram_bytes: u64) -> Fit {
    let need = model_bytes + OVERHEAD_BYTES;
    // Leave ~10% of VRAM for the OS/display.
    let usable_vram = vram_bytes / 10 * 9;
    if vram_bytes > 0 && need <= usable_vram * 9 / 10 {
        Fit::Gpu
    } else if vram_bytes > 0 && need <= usable_vram {
        Fit::Tight
    } else if need <= ram_bytes / 10 * 7 {
        Fit::Partial
    } else {
        Fit::TooBig
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const GB: u64 = 1024 * MB;

    #[test]
    fn six_gb_gpu_examples() {
        let vram = 6 * GB;
        let ram = 16 * GB;
        assert_eq!(estimate_fit(2 * GB, vram, ram), Fit::Gpu); // ~3B Q4
        assert_eq!(estimate_fit(4 * GB + GB / 2, vram, ram), Fit::Tight); // ~7B Q4, just fits
        assert_eq!(estimate_fit(5 * GB + GB / 2, vram, ram), Fit::Partial); // ~9B Q4: needs CPU split on 6 GB
        assert_eq!(estimate_fit(20 * GB, vram, ram), Fit::TooBig);
    }

    #[test]
    fn no_gpu_means_cpu_or_too_big() {
        assert_eq!(estimate_fit(2 * GB, 0, 16 * GB), Fit::Partial);
        assert_eq!(estimate_fit(15 * GB, 0, 16 * GB), Fit::TooBig);
    }
}
