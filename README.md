# Snugbolt

**Fast AI that stays home.** A lightweight, local-first AI chat and code app for your PC.

- Local GGUF models (llama.cpp) are the main thing. Cloud APIs are optional and only with your own key.
- Chats stay on your PC (SQLite). API keys go in the OS keychain. No telemetry.
- Rust (Tauri v2) backend, small React UI. English app, switchable second language (Hindi).
- Windows first (installer + portable). Phone later.

Status: **Phase 1 (skeleton)**. The UI, storage and core logic work; the local engine arrives in Phase 2, so chat replies are scripted for now. See [docs/PLAN.md](docs/PLAN.md).

## Develop
```bash
npm install
npm run dev            # UI in the browser (preview mode, in-memory data)
npm run tauri dev      # full desktop app
cargo test -p snugbolt-core
npm test
```

## Windows builds
Run the "Windows build" workflow in GitHub Actions. It produces an NSIS installer and a portable zip (a `portable.flag` file next to the exe keeps all data in `./data`).

## Credits
Design ideas from open-source projects such as [Jan](https://github.com/janhq/jan) (Apache-2.0). Credits for any ported code are listed in `NOTICE` as it lands.
