# Snugbolt tiers (2 Dec 2026): Lite, Mid, High

The first screen shows three models under Snugbolt's own names, always the same three whatever the PC (each card says whether this PC can run it,
and "Recommended" goes to the strongest tier that runs well here). The rest of the catalog is under "More options".

| Tier | Based on | Kind | Why it was chosen (measured in this repo, see the tables below) |
|---|---|---|---|
| Snugbolt Lite | Ministral 3 3B (Mistral AI) | dense, under 5B | 6/6 tools, 3/3 real multi-step tasks, 3/3 own-app questions, 9.9 words/s on the CPU; faster than the other 3/3 small models. Granite 4.0 H-Tiny is faster (18.7) but was unreliable with tools; Qwen3.5 2B failed 0/3 "own app" questions |
| Snugbolt Mid | Qwen3.5 9B (Alibaba Qwen) | dense, under 10B | 6/6 tools; reasoning and pictures; **3/3 real multi-step tasks and 3/3 own-app questions, run on 2 Dec 2026 with the Mid style line** (383 s for the three tasks on the 4-core CPU, speed not measured separately; earlier 4.9 words/s) |
| Snugbolt High | gpt-oss 20B (OpenAI, open weights) | MoE, 3.6B of 21B active | 6/6 tools, 3/3 real tasks, 3/3 own-app questions, 10.9 words/s on the CPU; the best reasoning that fits a 16 GB PC |

**What "tuned" means.** The weights are not changed (no fine-tune). For each tier the app adds one line to the start-up prompt
(`crates/snugbolt-core/src/tiers.rs`, shown only to that model) and shows the tier name instead of the file name. The description in the app
says which open model it is based on, so the credit and the licence terms stay visible. Other models get no extra line.

# Model choices (researched 2026-11-29)

The recommender in `crates/snugbolt-core/src/recommend.rs` is built from the live Hugging Face catalog, not from memory.
For each candidate: repo and file names were read from the HF API, licences checked, and the main speed claim was
**measured** here. Anything not measured is marked.

## Real tasks check (2 Dec 2026), run for real: the owner found Granite fast but unreliable with tools
Same PC and engine (b12774, CPU only), with the rewritten start-up prompt. Two tests per model:
- `real_model_tool_report`: the 6-question tool check, the real file task, and **three "own app" questions** that must be answered
  without a tool ("Audit my app and find bugs...", "Review this function...", "Suggest three new features for my to-do list app.").
- `real_model_agent_flow` (new): **three real multi-step tasks** with a simulated web: (1) "How much does the new Orion Kettle 2 cost?
  Look it up." The price is only on the review page, so the model must search, open the right result and answer from it;
  (2) "3 kettles at 2899 and 2 cups at 349: what is the total?" (9395); (3) "Audit my app..." without any web search.

| Model | Tool check | Own-app questions without a tool | Real file task | Multi-step tasks | Speed (words/s, CPU) |
|---|---|---|---|---|---|
| Granite 4.0 H-Tiny (MoE, 1B of 7B active) | 6/6 | 2/3 (used the code runner once) | passed | **2/3** before the fix (searched twice, never opened the page, then called the calculator; no price); **3/3 with the app's search-loop fix** (searched, read the page, answered 2899), but it called the calculator for "audit my app" and wrote a 30,000-character answer | **18.7** |
| Qwen3.5 2B | 6/6 | 0/3 (reached for a tool) | passed | 3/3 | 12.9 |
| gpt-oss 20B (MoE, 3.6B of 21B active) | 6/6 | 3/3 | passed | 3/3 | 10.9 |
| Ministral 3 3B | 6/6 | 3/3 | passed | 3/3 | 9.9 |
| Qwen3 4B Instruct 2507 | 6/6 | 3/3 | passed | 3/3 | 7.4 |
| Nemotron 3 Nano 4B | 6/6 | 3/3 | passed | 3/3 | 6.8 |
| Qwen3.5 4B | 6/6 | 3/3 | passed | 3/3 | 6.5 |

New fast MoE candidates, **not added**: Trinity Nano Preview 6B-A1B (5/6, used tools for all three own-app questions, failed the
file task), Lythri 4B-A2B (1/6: never called a tool), Moon-Beam 2 8B-A1B (the engine cannot load it), LFM2.5 8B-A1B Hermes agentic
fine-tune (1/6: never called a tool).

What changed in the app because of this:
- The app now stops the search loop seen with Granite: a second web search right after one that found results is answered with
  "open the best result with fetch_page" (not counted as a call). Re-run with Granite: it then read the page and answered right.
- The catalog records the multi-step result (`.agent("3/3")`). A model that fell short there is not the default and not the light
  pick; untested models (too big for this PC) are not penalised. On a 16 GB PC without a graphics card the default is now
  **Ministral 3 3B** (fast and 3/3, the steadiest small model); Granite (rank lowered below it: extra tool calls, very long
  answers) is the light pick for the fastest answers.
  On a 6 GB graphics card the default stays Qwen3.5 4B; on 16 GB with room to spare, gpt-oss 20B gives the best reasoning.

## Tool-calling check (30 Nov 2026), run for real
Every model was downloaded and run with the same flags as the app on a real llama.cpp engine (build b12774), on the development
PC (4 CPU cores, 15 GB RAM, no GPU). The check is the app's own quick check (6 questions: web search, a price, maths, code, reading a
page, and a question that needs no tool) plus a **real Code-mode task**: find `notes.txt` in a project, read it and answer from it.
`crates/snugbolt-runtime/tests/live_engine.rs::real_model_tool_report` runs it; the models were rotated through
(`SNUGBOLT_TEST_MODEL=...`). Speeds are CPU numbers measured while other work was running on the machine, so they are lower
bounds; they only show the order between models. GPU speed is **not measured** (no GPU available).

| Model | File | Tool check (6 questions) | Real file task | Speed on the test PC |
|---|---|---|---|---|
| Qwen3.5-4B | 2.74 GB | **6/6** | passed | 7.9 tok/s |
| LFM2.5-8B-A1B | 5.16 GB | **2/6** | passed | 19.1 tok/s |
| granite-4.0-h-tiny | 4.23 GB | **6/6** | passed | 15.7 tok/s |
| granite-4.2-3b | 2.24 GB | **4/6** | passed | 6.9 tok/s |
| Qwen3-4B-Instruct-2507 | 2.5 GB | **5/6** | passed | 5.6 tok/s |
| Jan-v1-4B | 2.5 GB | **4/6** | passed | 6.9 tok/s |
| Ministral-3-3B-Instruct-2512 | 2.15 GB | **5/6** | passed | 11.6 tok/s |
| NVIDIA-Nemotron-3-Nano-4B | 2.84 GB | **6/6** | passed | 7.7 tok/s |
| SmolLM3-3B | 1.92 GB | **1/6** | FAILED | 12.2 tok/s |
| granite-4.2-8b | 5.35 GB | **6/6** | passed | 3.7 tok/s |
| Ministral-3-8B-Instruct-2512 | 5.2 GB | **6/6** | passed | 5.6 tok/s |
| Qwen3.5-9B | 5.68 GB | **6/6** | passed | 4.9 tok/s |
| gpt-oss-20b | 12.11 GB | **5/6** | passed | 9.2 tok/s |
| Huihui-Qwen3-4B-Instruct-2507-abliterated | 2.5 GB | **6/6** | passed | 8.4 tok/s |
| Qwen3.5-2B | 1.28 GB | **6/6** | passed | 16.0 tok/s |
| Huihui-Qwen3.5-2B-abliterated | 1.27 GB | **6/6** | passed | 15.5 tok/s |
| Huihui-Qwen3.5-9B-abliterated | 5.63 GB | **6/6** | passed | 4.9 tok/s |
| Qwen3.5-0.8B | 0.53 GB | **6/6** | passed | 29.5 tok/s |
| Huihui-Qwen3.5-4B-abliterated | 2.71 GB | **6/6** | passed | 8.1 tok/s |

### MoE candidates checked on 30 Nov 2026 (second round, the owner asked for more fast MoE models)
Same check, same engine, run while other work was using the machine (speeds are lower bounds).

| Model | Total / active | File | Tool check | Real file task | Result |
|---|---|---|---|---|---|
| Ling-mini 2.0 (inclusionAI) | 16B / 1.4B | 9.94 GB (Q4_K_M) | 6/6 | **failed** (read wrong paths, then looped) | not added |
| LFM2.5 24B-A2B (Liquid AI) | 24B / 2B | 10.95 GB (UD-Q3_K_XL) | **4/6** (skipped the calculator and the code runner) | passed | not added (below the bar) |
| ERNIE 4.5 21B-A3B Thinking (Baidu) | 21B / 3B | 12.54 GB (Q4_K_S) | **0/6** (the engine could not parse its tool calls) | failed | not added |
| SmallThinker 21B-A3B (QAT) | 21B / 3B | 12.33 GB (Q4_K_S) | 6/6 | **failed** (read files, answered wrongly) | not added |
| Nemotron 3.5 Bolt E4B (NVIDIA) | dense, 4B effective | 5.06 GB (UD-Q4_K_XL) | 6/6 | **failed** (stopped after two searches) | not added |

None of the new candidates passed both parts, so the catalog keeps its checked MoE models: Granite 4.0 H-Tiny (6/6 and the file
task, the fastest), gpt-oss 20B (5/6) and, for 24 to 32 GB PCs, Qwen3 30B-A3B, Nemotron 3 Nano 30B-A3B and Qwen3.6 35B-A3B.
Note: on the CPU llama.cpp copies the weights into its own memory (the 12 GB models used about 13.5 GB), so a 12 GB model needs a
PC with clearly more than 16 GB of RAM.

Also looked at and left out without a download: Qwen3.8 Flash Next (177B total, far too big for a PC), "Lythri 4B-A2B" (a
companion fine-tune of Gemma 4 E2B, not MoE), Nemotron 3.5 Lightning 30B-A3B and Ornith 1.5 35B-A3B (19 GB and more: they do not
fit this test PC's 15 GB of RAM, so they could not be checked).

The recommender now **prefers MoE models**: on a PC without a suitable graphics card the light slot takes the fastest model
(estimated words per second) instead of the smallest file, and in the middle slot an MoE model wins over a dense one of similar
rank. On a 16 GB PC without a GPU the top three are Qwen3.5 2B, Granite 4.0 H-Tiny (MoE, about 4 times faster than the dense 4B)
and Qwen3.5 4B.

**Failed and removed from the catalog** (they would have given the owner broken tool calls): LFM2.5 8B-A1B (2/6, calls a tool in only 1 of 6
cases), SmolLM3 3B (1/6), Granite 4.2 3B (4/6), Jan-v1 4B (4/6).
**Not run on this PC** (files of 17 to 25 GB do not fit its 15 GB RAM / disk): Qwen3 30B-A3B, Nemotron 3 Nano
30B-A3B, Qwen3.6 35B-A3B, Qwen3 Coder 30B-A3B and their uncensored builds. They belong to families that passed (Qwen, Nemotron) and are
shown in the app without a "Tools x/6" badge. Gemma 4 E4B answered the 6 questions (6/6) but could not find a file in a real project and needed 134 s per question, so it was left out (and its 26B sibling with it). The uncensored Granite 4.0 H-Tiny passed 6/6 with the file task.
Models in the catalog with a badge in the app were all measured as above.

## What matters for this app
- **Speed on ordinary PCs.** Most people have no big GPU. Generating a word means reading the *active* weights once.
  A dense 4B model reads all 2.7 GB per word. A Mixture-of-Experts (MoE) model with 1.5B active reads about 0.9 GB per word,
  even though the file is 5 GB. Same quality class as a much bigger model, speed of a small one.
- **Reasoning and tools.** The agent loop uses native tool calling and thinking mode. Candidates must handle both: each was run through the check above.
- **Light and legal.** Q4 quantisations, open licences (Apache-2.0 and similar).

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

## The list (as in `crates/snugbolt-core/src/recommend.rs`)
Shown as the **top three for the PC** first; **More options** lists every category (Fast MoE, Everyday, Best quality, Vision, Coding,
Uncensored) from smallest to largest. Badges "Tools x/6" are the measured results above.
- Fast: Qwen3.5 0.8B and 2B, **Granite 4.0 H-Tiny** (hybrid MoE, 1B active)
- Everyday: Ministral 3 3B, Qwen3 4B Instruct, Nemotron 3 Nano 4B, Qwen3.5 4B
- Best quality: Granite 4.2 8B, Ministral 3 8B, Qwen3.5 9B, gpt-oss 20B (MoE), Qwen3 30B-A3B, Nemotron 3 Nano 30B-A3B, Qwen3.6 35B-A3B (the last four need 24 to 32 GB memory)
- Coding: Qwen3 Coder 30B-A3B
- Uncensored (huihui-ai "abliterated" builds): Granite 4.0 H-Tiny, Qwen3.5 2B / 4B / 9B, Qwen3 4B, gpt-oss 20B, Qwen3 30B-A3B, Qwen3.6 35B-A3B

Default choice: the most capable model that fits the GPU; on CPU it must also be about 8+ words per second and leave half the RAM free.

## Not verified here
- Real downloads of the big MoE models (17 to 22 GB) and their GPU behaviour. The engine runs with `-fit on`, which is meant to
  keep dense layers on the GPU and push expert weights to the CPU for MoE models; this should be confirmed on a Windows GPU PC.
- GPU speed of every model. Their numbers are estimates from the formula above.
- The vision projector of Ministral 3 and Qwen3.6 (only SmolVLM and Qwen3.5 4B were run).

## Reasoning effort (2 Dec 2026)
The app reads the model file's chat template. If it has a `reasoning_effort` setting (gpt-oss has one), the + menu shows Auto / Low / Medium /
High and the choice is sent with each message (`chat_template_kwargs.reasoning_effort`, local engine only; never to a cloud provider). Models
without the setting (Qwen, Ministral, Granite...) run exactly as before and show no choice. Covered by unit tests (template detection, request body)
and the mock-backend e2e test. **Not measured on a real gpt-oss 20B** (12 GB download did not fit the test machine), so the real effect of
Low / High on speed and answers is unmeasured.

## Prompt size of the tool lists (measured 2 Dec 2026)
Tool schemas sent to the model: Chat 193 tokens, Code 619 tokens, Chat with the AI browser offered 688 tokens (the browser tools are sent only for a
message that asks for the browser, a screenshot, clicking or logging in).

## Context saving inside a run (2 Dec 2026)
Between turns the history was already lean (earlier tool results are dropped or become one line). Inside a long run, big results the model has
already used (page text, long command output) are now cut to about 500 characters once the messages use more than half of the window, except the
two newest, and the model is told it can run the tool again (`compact::clear_stale_results`; the older rule that shortens results at 80% stays).
Unit-tested: five 3,000-character pages go from 3,791 to 1,967 estimated tokens. **Not measured on a real model**: the real tasks in this file are
too short to reach half of the window, so the effect on answer quality in very long runs is unmeasured.

## Model capabilities, answer styles and per-model settings (5 Dec 2026)
The app reads the chat template in the model file: **thinking switch** (`enable_thinking`, `<think>`, a reasoning channel), **reasoning effort** (`reasoning_effort`, gpt-oss), tools, pictures. The chat menu shows only what the loaded model has:
- **Answer style** Fast / Balanced / Deep (Fast: thinking off or effort low; Deep: thinking on or effort high; Balanced: the model's own default);
- a **Thinking** row (Auto / On / Off) for a model with a switch; an **effort** row (Auto / Low / Medium / High) for a model with that setting (it always reasons, so it has no Thinking row); a model with neither shows none of these, and `/think` says so.
Each model also has its own settings (Settings > AI & Models > the gear on a model): answer style presets (Precise / Balanced / Creative), temperature, Top P, Top K, Min P, repeat penalty, max answer length, context length, a default for thinking or effort (used when the chat says Auto), and a short note added to that model's start-up prompt (400 characters). Values are clamped before they reach the engine and are never sent to a cloud provider.
Checked on a real engine (Qwen3.5 2B, `real_model_capabilities_thinking_switch_and_sampling`): the file header gives thinks=true, effort=false; thinking off produced 0 characters of reasoning and thinking on produced 675 for the same question; the engine accepted top_p, top_k, min_p and repeat_penalty, and top_k=1 gave the same answer twice (391). The effort path was not run on a real gpt-oss (see above).
