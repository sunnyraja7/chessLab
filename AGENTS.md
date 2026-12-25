# CHESSLAB — Agent Instructions

**Authoritative spec:** `docs/SPEC.md` (verbatim copy; **never edit**). Record clarifications/amendments in `docs/DECISIONS.md`.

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
3. Plan → implement → run verification commands below → update `PROJECT_STATUS.md` and `docs/CHECKLIST.md` → commit → stop.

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

Docs:
- `wc -c AGENTS.md` (must remain `< 10000`)

## 4. Folder Map (Part 2.4 + ADR-011)
```
chesslab/
  AGENTS.md  PROJECT_STATUS.md  LICENSE  THIRD_PARTY_NOTICES.md
  docs/{SPEC,CHECKLIST,DECISIONS,METRICS,ARCHITECTURE,USER_GUIDE,LICENSING}.md
  src/{app,components,lib,styles}/
  src/features/{dashboard,import,library,review,board,training,repertoire,progress,patterns,vision,settings}/
  src-tauri/
    src/{commands,db,chess,pgn,engine,analysis,classify,motifs,explain,phase,
      stats,patterns,puzzles,repertoire,tablebase,vision,backup,platform,error,logging}/
    migrations/  resources/{engine,openings,ocr,models,licenses}/  capabilities/  icons/
    tauri.conf.json  Cargo.toml  build.rs
  tests/{fixtures/{pgn,positions,screenshots},e2e}/
  tools/                          # dev-only scripts, CNN training (Python allowed)
  .github/workflows/windows-build.yml
```

## 5. Key Architectural Invariants
- **Licence:** `GPL-3.0-or-later`. Pull `cburnett` SVGs from Wikimedia Commons (never `lichess-org/lila`, AGPL trap). Never commit ~77 MB Stockfish archives; verify via `src-tauri/resources/engine/manifest.json`.
- **Offline / Plugins:** Tauri `2.x` only. No `http`, `updater`, or `fs` plugins. Strict CSP (`ADR-012`).
- **Database:** One writer thread + read-only pool; `WAL`, `synchronous=FULL`, per-connection `foreign_keys=ON` and `busy_timeout=5000`. Pre-migration verified backup + `PRAGMA user_version` downgrade guard (`ADR-005`). `move_analysis` snapshots `depth`/`nodes`/`alternatives_json` (`ADR-013`).
- **Data Dir:** `%LOCALAPPDATA%\ChessLabData` (Win) / `$XDG_DATA_HOME/ChessLabData` (Linux) via `platform/` — deliberately separate from bundle ID `app.chesslab.desktop`.
- **Engine:** Single actor owning Stockfish 19 (`sf_19`). Validate FEN/UCI with `shakmaty` before sending (SF 19 exits immediately on `CRITICAL ERROR`, `ADR-003`). Cancel drains to `bestmove` + `isready`; ≤4 Hz events with `generation` + `position_key`.
- **Correctness:** `WhiteScore`/`MoverScore` newtypes (store White only); `PhasePoints` ≠ `MaterialPoints`; typed `AppError` (no `unwrap` on external input).
- **Platform honesty:** Linux VM cannot verify Windows Smart App Control, WebView2, NSIS, or Job Object runtime — keep those marked `UNVERIFIED` until run on Windows 11.

## 6. Persistent Documents
- `PROJECT_STATUS.md` — current phase/task, gaps, latest test results, build/installer status, next step.
- `docs/CHECKLIST.md` — Part 17.3 tasks, Part 18 acceptance criteria, Part 19 traceability table.
- `docs/DECISIONS.md` — numbered ADRs (`ADR-001`–`ADR-014`+).
- `docs/METRICS.md` — verbatim Part 11 metric definitions.
- `docs/ARCHITECTURE.md` — modules, IPC namespaces, engine state machine, DB, `platform/`.
- `docs/USER_GUIDE.md` — end-user guide (updated as features ship).
- `docs/LICENSING.md` & `THIRD_PARTY_NOTICES.md` — regenerate notices from lockfiles before release.
