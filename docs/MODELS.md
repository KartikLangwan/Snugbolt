# Model choices (researched 2026-11-29)

The recommender in `crates/snugbolt-core/src/recommend.rs` is built from the live Hugging Face catalog, not from memory.
For each candidate: repo and file names were read from the HF API, licences checked, and the main speed claim was
**measured** here. Anything not measured is marked.

## What matters for this app
- **Speed on ordinary PCs.** Most people have no big GPU. Generating a word means reading the *active* weights once.
  A dense 4B model reads all 2.7 GB per word. A Mixture-of-Experts (MoE) model with 1.5B active reads about 0.9 GB per word,
  even though the file is 5 GB. Same quality class as a much bigger model, speed of a small one.
- **Reasoning and tools.** The agent loop uses native tool calling and thinking mode. Candidates must handle both.
- **Light and legal.** Q4 quantisations, open licences (Apache-2.0, or Liquid's LFM licence which is free for most users).

## Measured (4 CPU cores, 15 GB RAM, no GPU, llama.cpp from source, same flags as the app)
| Model | File | Generation | Notes |
|---|---|---|---|
| Qwen3.5 4B (dense) | 2.7 GB | **7.0 tok/s** | prompt 18-35 tok/s |
| LFM2.5 8B-A1B (MoE) | 5.2 GB | **20.5 to 22 tok/s** | 3x faster than the dense 4B; thinks (`reasoning_content`) and calls tools natively (checked: calculator call correct) |
| Qwen2.5 1.5B (dense, earlier run) | 1.1 GB | 20.8 tok/s | |

Vision was verified with real files: SmolVLM-256M and Qwen3.5 4B + its projector both answered "Red" for a red square.

## Speed estimate shown in the app
`tokens/s ≈ 18 GB/s ÷ bytes read per word`, where bytes per word = file size × active / total parameters. The 18 GB/s is an
*effective* CPU memory bandwidth calibrated on the two measurements above (estimates came within 10 percent of both).
It is shown only when the model runs on the CPU, labelled "About N words per second", and the Models screen has a
**Test speed** button for the real number on that PC. GPU speed is **not measured** (no GPU available during development).

## The list
| Role | Model | Size (Q4) | Type | Why |
|---|---|---|---|---|
| Quick | Qwen3.5 0.8B | 0.5 GB | dense | very old PCs |
| Quick | Qwen3.5 2B | 1.3 GB | dense | default for tiny PCs; sees pictures |
| Quick | **LFM2.5 8B-A1B** | 5.2 GB | **MoE**, 1.5B active | best answers per second on CPU; default for CPU-only PCs with 12 GB+ RAM |
| Everyday | **Qwen3.5 4B** | 2.7 GB | dense | default for 6 GB GPUs; thinks, tools, pictures |
| Everyday | Gemma 4 E4B | 5.0 GB | dense (efficient) | strong writing; pictures |
| Best quality | Qwen3.5 9B | 5.7 GB | dense | 8 GB+ GPUs |
| Best quality | **gpt-oss 20B** | 12.1 GB | **MoE**, 3.6B active | strong reasoning; runs from RAM on 16 GB PCs |
| Best quality | **Gemma 4 26B-A4B** | 17 GB | **MoE**, 4B active | ~24 GB memory; default on a 24 GB GPU |
| Best quality | **Qwen3.6 35B-A3B** | 22 GB | **MoE**, 3B active | 32 GB RAM or 24 GB+ GPU; top quality |
| Coding | **Qwen3 Coder 30B-A3B** | 18.6 GB | **MoE**, 3.3B active | made for programming |

Default choice: the most capable model that fits the GPU; on CPU it must also be about 8+ words per second and leave half
the RAM free. Tests cover 6 GB / 16 GB, 24 GB / 64 GB, 48 GB, CPU-only 16 GB and CPU-only 4 GB machines.

## Not verified here
- Real downloads of the big MoE models (17 to 22 GB) and their GPU behaviour. The engine runs with `-fit on`, which is meant to
  keep dense layers on the GPU and push expert weights to the CPU for MoE models; this should be confirmed on a Windows GPU PC.
- Speed of Gemma 4 and gpt-oss on any hardware. Their numbers are estimates from the formula above.
- The vision projector of Gemma 4 / Qwen3.6 (only SmolVLM and Qwen3.5 4B were run).
