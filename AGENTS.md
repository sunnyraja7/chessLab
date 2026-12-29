# CHESSLAB — Agent Instructions

**Authoritative spec:** `docs/SPEC.md` (verbatim copy; **never edit**). Record clarifications/amendments in `docs/DECISIONS.md`.

## 0. Owner Working Rules (Permanent)
1. **Non-coder owner:** Do not ask the owner to read code, run commands, or make technical choices.
2. **Safe defaults & plain English:** Choose the safest option yourself and explain it in simple English. Ask the owner first **only** if an action could lose data or cost money.
3. **Minimal, safe changes:** Never delete the owner's games or data. Change only what the current task needs.
4. **Full self-verification:** Test everything yourself before reporting a task done: run all tests, build the app, open it where possible, check the screens with screenshots, and fix any failures first.
5. **Commit, push & CI:** Commit, push, and wait until GitHub Actions is green; if CI fails, fix it.
6. **Honest reporting:** Never claim something works unless you tested it yourself; explicitly list anything you could not test.
7. **Hand-off checks:** At the end of a task, give the owner at most 5 simple click-by-click checks.

## 1. Standing Hard Rules (Part 0.1)
1. Inspect existing code before editing; never rewrite working code without stating why.
2. One roadmap task at a time (`docs/CHECKLIST.md` / Part 17.3). Do not batch multiple phases.
3. Done = working logic + passing automated tests + clean build + acceptance criteria met.
4. Zero placeholder, mock, or sample data presented as user data. No fake stats or evals.
5. Zero runtime cloud services, paid APIs, telemetry, logins, remote fonts, CDNs, or external AI.
6. Every chess eval comes from real Stockfish 19 or a Syzygy tablebase. Never invent evals.
7. Check version + licence before adding a dependency; log in `docs/DECISIONS.md`; lockfile-pin; read installed docs before coding.
8. If a spec item is impossible/wrong, stop, explain with evidence, propose an alternative, record in `docs/DECISIONS.md`. Never silently drop requirements.
9. Never delete or modify the user's live `ChessLabData`. Tests always use temp directories.
10. Commit after every passing task. Never claim a test passed unless you ran it and read its output.

## 2. Session Protocol
1. Read `AGENTS.md`, `PROJECT_STATUS.md`, and relevant sections of `docs/SPEC.md` and `docs/DECISIONS.md`.
2. State the single next unfinished task ID (`docs/CHECKLIST.md`).
3. Plan → implement → run verification commands below → update `PROJECT_STATUS.md` and `docs/CHECKLIST.md` → commit, push, and wait until GitHub Actions is green → stop.

## 3. Commands
Frontend (repo root):
- `npm run lint` — Biome lint check
- `npm run format:check` — Biome format check
- `npm run typecheck` — `tsc --noEmit`
- `npm test` — `vitest run`
- `npm run build` — `vite build`
- `npm audit` — npm advisory check

Rust (`src-tauri/`):
- `cargo fmt --manifest-path src-tauri/Cargo.toml --check`
- `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
- `cargo test --manifest-path src-tauri/Cargo.toml`
- `cargo audit --file src-tauri/Cargo.lock` — Rust crate advisory check

Docs & assets:
- `wc -c AGENTS.md` (must remain `< 10000`)
- `python3 tools/verify-assets.py` — SHA-256 asset verification
- `python3 tools/generate-notices.py --output THIRD_PARTY_NOTICES.md` — refresh notices from lockfiles
- `npx tauri build --no-bundle` — release binary build with bundled resources (`dist/` + `resources/`)

## 4. Folder Map (Part 2.4 + ADR-011)
```
chesslab/
  AGENTS.md  PROJECT_STATUS.md  LICENSE  THIRD_PARTY_NOTICES.md
  docs/{SPEC,CHECKLIST,DECISIONS,METRICS,ARCHITECTURE,USER_GUIDE,LICENSING}.md
  src/{app,components,lib,styles}/
  src/features/{dashboard,import,library,review,board,training,repertoire,progress,patterns,vision,settings}/
  public/ocr/                     # offline Tesseract.js worker & LSTM WASM cores
  src-tauri/
    src/{commands,db,chess,pgn,engine,analysis,classify,motifs,explain,phase,
      stats,patterns,puzzles,repertoire,tablebase,vision,library,backup,platform,error,logging}/
    migrations/  resources/{engine,openings,ocr,models,licenses}/  capabilities/  icons/
    tauri.conf.json  Cargo.toml  build.rs
  tests/{fixtures/{pgn,positions,screenshots,stats},e2e}/
  tools/                          # dev-only scripts, notices, asset verifier, CNN training
  .github/workflows/windows-build.yml
```

## 5. Key Architectural Invariants
- **Licence:** `GPL-3.0-or-later`. Pull `cburnett` SVGs from Wikimedia Commons (never `lichess-org/lila`, AGPL trap). Never commit ~77–103 MB Stockfish archives; verify via `src-tauri/resources/engine/manifest.json`.
- **Offline / Plugins:** Tauri `2.x` only. No `http`, `updater`, or `fs` plugins registered (`capabilities/default.json` grants only `core:default`, `dialog:allow-open`, `dialog:allow-save`). Strict CSP (`ADR-012`, `ADR-018` `'wasm-unsafe-eval'` for local Tesseract WASM).
- **Database:** One writer thread + 4-slot read-only pool; `WAL`, `synchronous=FULL`, per-connection `foreign_keys=ON` and `busy_timeout=5000`. Pre-migration verified backup + `PRAGMA user_version` downgrade guard (`ADR-005`). `move_analysis` snapshots `depth`/`nodes`/`alternatives_json` (`ADR-013`). Allowlisted JSON settings (`11` keys incl. engine, Syzygy, classification, time-trouble).
- **Data Dir:** `%LOCALAPPDATA%\ChessLabData` (Win) / `$XDG_DATA_HOME/ChessLabData` (Linux) via `platform/` — deliberately separate from bundle ID `app.chesslab.desktop`.
- **Engine:** Single actor owning Stockfish 19 (`sf_19`). Validate FEN/UCI with `shakmaty` before sending (SF 19 exits immediately on `CRITICAL ERROR`, `ADR-003`). Cancel drains to `bestmove` + `isready`; ≤4 Hz events with `generation` + `position_key`.
- **Correctness:** `WhiteScore`/`MoverScore` newtypes (store White only); `PhasePoints` ≠ `MaterialPoints`; typed `AppError` (zero `.unwrap()` in `src-tauri/src/`). All 13 screens wired via typed `ts-rs` bindings (`src/lib/generated/`).
- **Platform honesty:** Linux VM cannot verify Windows Smart App Control, WebView2 offline installer, NSIS `-setup.exe`, Windows Job Object runtime, `%LOCALAPPDATA%\ChessLabData`, or real Syzygy `.rtbw`/`.rtbz` file probes — keep those marked `UNVERIFIED` until run on target hardware.

## 6. Persistent Documents
- `PROJECT_STATUS.md` — current phase/task, gaps, latest test results, build/installer status, next step.
- `docs/CHECKLIST.md` — Part 17.3 tasks, Part 18 acceptance criteria, Part 19 traceability table.
- `docs/DECISIONS.md` — numbered ADRs (`ADR-001`–`ADR-019`).
- `docs/METRICS.md` — verbatim Part 11 metric definitions.
- `docs/ARCHITECTURE.md` — modules, IPC namespaces, engine state machine, DB, `platform/`.
- `docs/USER_GUIDE.md` — complete end-user guide.
- `docs/LICENSING.md` & `THIRD_PARTY_NOTICES.md` — regenerate notices from lockfiles before release.
