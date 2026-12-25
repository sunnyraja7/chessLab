# CHESSLAB Architecture (`docs/ARCHITECTURE.md`)

> Design contract for Phase 0.3. No Phase 1+ feature code exists yet. All decisions reference `docs/DECISIONS.md` (`ADR-001`–`ADR-014`).

## 1. High-Level Process Architecture

```
React 19 UI (WebView2 on Win11 / WebKitGTK on Linux dev)
   ▲  ▼  Typed Tauri 2 IPC commands & ≤4 Hz throttled events (ts-rs generated TS types)
Rust Core (`src-tauri/src/`)
   ├─ commands/     Thin IPC handlers; validate inputs; map errors to AppError
   ├─ error/        Typed AppError { code, message, detail, recovery } (Part 16)
   ├─ logging/      Local rotating logs (no game data beyond IDs unless debug enabled)
   ├─ platform/     #[cfg(windows)] vs #[cfg(unix)] OS abstractions (ADR-011)
   ├─ db/           Single writer thread (bounded channel) + read-only pool + migrations
   ├─ backup/       VACUUM INTO / online backup, verify, atomic swap, .clbackup zip
   ├─ chess/        Pure rules & board logic on shakmaty (no IO)
   ├─ pgn/          Streaming PGN import (pgn-reader), encoding fallback, hashes
   ├─ engine/       Single tokio actor owning Stockfish 19 child process
   ├─ analysis/     Priority queue, pause/resume/cancel, crash recovery
   ├─ classify/     WhiteScore/MoverScore newtypes, E(cp), loss, classes, accuracy
   ├─ phase/        PhasePoints & non-regressing Opening/Middlegame/Endgame rules
   ├─ motifs/       SEE, attackers/defenders, pins, forks, skewers, PV-verified tags
   ├─ explain/      Template-only 7-part explanations from structured evidence
   ├─ stats/        In-scope SQL aggregations + cache invalidation (docs/METRICS.md)
   ├─ patterns/     F2 blunder pattern aggregation & evidence thresholds
   ├─ puzzles/      F3 candidate verification & SM-2 scheduling
   ├─ repertoire/   F1 position-keyed repertoire trees & deviation comparison
   ├─ tablebase/    F6 local Syzygy probe (shakmaty-syzygy)
   └─ vision/       Phase 7 image/homography/template/tract-onnx pipeline
```

### Frontend Feature Mapping (`src/features/`)
Matches Part 2.4 plus explicit homes for all 12 left-nav screens (Part 9):
- `dashboard/` → Dashboard
- `import/` → Import (PGN, manual FEN/SAN/UCI, screenshot entry)
- `library/` → Library & recycle bin
- `review/` → Review screen (eval bar, moves, engine lines, explanation, notes, swing/material charts) + Queue panel (or subroute `review/queue`)
- `board/` → Shared `@lichess-org/chessground` wrapper + Position Explorer (J) + manual board setup
- `training/` → Puzzles, SM-2 solver, training stats & calendar
- `repertoire/` → Opening repertoire (F1)
- `progress/` → Progress report (F5)
- `patterns/` → Weaknesses / blunder patterns (F2)
- `vision/` → Screenshot import & mandatory verification screen (Part 8.3)
- `settings/` → Identity setup, engine profiles/hardware, thresholds, Syzygy path, backup/restore, About → Licences
- Bookmarks & Journal (B/E) live under `library/` (Phase 3 store) with dedicated study view in Phase 8.

## 2. Strict Rules & Module Boundaries
- **UI never touches DB, filesystem, or child processes directly.** No `tauri-plugin-http`, `tauri-plugin-updater`, or `tauri-plugin-fs` (`ADR-002`).
- **Pure core modules:** `chess`, `classify`, `phase`, `motifs`, `explain` perform zero disk/network/process I/O and are unit/property-tested independently.
- **Perspective safety (`docs/SPEC.md` Part 5.1):** Encode `WhiteScore` and `MoverScore` as distinct Rust newtypes so UCI side-to-move scores are converted once on ingest and never mixed.
- **Material scale separation (`ADR-013`):** Separate `PhasePoints` (`minor=1, rook=2, queen=4`) from `MaterialPoints` (`P=1, N=3, B=3, R=5, Q=9`).
- **No `unwrap` on external input.** Convert all failures into `AppError`.

## 3. Typed Error Model (`Part 16`)
```rust
// Conceptual contract (implemented in Phase 1.1; exported via ts-rs)
AppError {
  code: String,       // stable machine code, e.g. "PGN_ILLEGAL_MOVE", "ENGINE_MISSING"
  message: String,    // plain user-facing explanation (never raw stack trace)
  detail: Option<String>, // technical detail for diagnostics / logs
  recovery: String,   // concrete action user can take
}
```
Every React screen is wrapped in an Error Boundary rendering `AppError` cleanly with empty, loading, partial, and error states (Part 9).

## 4. IPC Command & Event Namespaces
> **Phase 0 implements zero feature commands.** The table below reserves namespaced contracts introduced phase-by-phase (Rust structs derive `ts-rs::TS` from Phase 1.1 onward).

| Namespace | Purpose | Phase |
|---|---|---|
| `app_*` | Health/version, licences text, platform info, single-instance focus event | 1.1 |
| `settings_*` | Read/update settings, owner identities, classification thresholds | 1.1–1.4 |
| `db_*` | Startup health check, recovery status, `quick_check`/`integrity_check` | 1.2 |
| `explorer_*` | Legal move validation, FEN parsing, opening lookup, Syzygy probe | 1.3 / 6.1 |
| `import_*` | Streamed PGN import with progress/cancel, duplicate resolution | 1.4 |
| `game_*` | Paginated/filtered library query, get game + moves, soft/hard delete, restore, notes, bookmarks, variations, export | 1.4 / 3.1 / 3.5 |
| `engine_*` | Start/stop/configure live board analysis, custom binary handshake test, clear cache | 1.5 |
| `analysis_*` | Enqueue/batch/priority/pause/resume/cancel jobs, fetch review runs | 2.1–2.4 |
| `stats_*` | Dashboard, charts, openings, progress report (F5), time trouble (F7) | 3.3 / 6.2–6.3 |
| `repertoire_*` | CRUD repertoires & moves, import PGN, compare games (F1) | 4.1 |
| `patterns_*` | Blunder pattern aggregation & evidence queries (F2) | 4.2 |
| `puzzle_*` | Generate/verify queue, due list, submit SM-2 attempt, stats (F3) | 5.1–5.3 |
| `vision_*` | Decode image, detect board/corners, recognise pieces, reconstruct, confirm save | 7.1–7.5 |
| `backup_*` / `export_*` | Full DB/clbackup backup, verify, restore, PGN/JSON/PDF export | 1.2 / 3.2 / 8.1 |

**Events (throttled ≤ 4 Hz, Part 13):**
- `engine://update` — carries `{ generation, position_key, multipv_lines, depth, nodes, nps, state }`. UI drops any event whose `generation` or `position_key` mismatches the active view (Part 4.4).
- `analysis://progress`, `import://progress`, `puzzle://progress`, `backup://progress` — cancellable job updates.

## 5. Engine Actor State Machine (`Part 4.2–4.6` & `ADR-003`)

```
Stopped → Starting → Idle → Configuring → Searching → Stopping → Idle
             │        │          │            │           │
             └────────┴──────────┴────────────┴───────────┴──→ Failed
```
- One `tokio` task owns **exactly one** Stockfish 19 child process (`stdin`/`stdout`/`stderr` piped; dedicated stdout reader task).
- **Handshake:** `uci` → read `id name`/options → `uciok` (10 s) → `setoption` (`Threads`, `Hash`, `MultiPV`, `SyzygyPath`, `UCI_ShowWDL`) → `isready` → `readyok` (60 s).
- **SF 19 strict input guard (`ADR-003`):** Validate FEN and every UCI move with `shakmaty` **before** sending `position`; detect `info string CRITICAL ERROR` and immediate exit without tight restart loops.
- **Cancel ordering:** Send `stop` → **consume all lines until `bestmove`** (discard) → `isready`/`readyok` → start next job. Never send `position`/`go` while searching.
- **PV legality fault check:** Validate every PV move is legal in the searched position; if not, treat as protocol fault and restart.
- **Failure budget:** Timeout = `stop`, wait 5 s, kill+restart. Unexpected exit = restart, retry position once, else fail position & continue queue. **3 crashes in 5 minutes** pauses queue with clear message.
- **Priority:** Live board preempts batch queue (stopping current search; position re-queued). Identical queued requests merge. Live-board analysis is in-memory only (not persisted in `analysis_jobs`).
- **Shutdown:** Stop, send `quit`, wait 2 s, kill. Completed positions are already committed.

## 6. Single-Writer Database & Migrations (`Part 6` & `ADR-005`, `ADR-013`)
- Dedicated writer thread receives commands over a bounded channel; each game import, analysed position, and multi-table update runs in one transaction.
- Read-only connection pool serves paginated queries/charts concurrently under `journal_mode=WAL`, `synchronous=FULL`.
- **Per-connection pragmas (writer AND every reader):** `foreign_keys=ON`, `busy_timeout=5000`.
- **Migration flow:** Check `PRAGMA user_version` → if DB > app max version, **refuse to open** → if DB < app max version, create **verified backup** → run forward-only embedded `rusqlite_migration` scripts → on failure, roll back and keep old DB intact. Never edit released migrations.
- **Startup recovery (single tx):** `analysis_jobs` `running → queued`, `analysis_runs` `running → partial`, sync `games.analysis_status` (`complete` run remains current during re-analysis).
- **Backup/restore (Part 15.2):** `VACUUM INTO` / online backup API to temp file → `integrity_check`, `foreign_key_check`, row counts, SHA-256 → atomic rename. Restore verifies first, makes safety backup, swaps atomically, retains previous copy until clean open.
- **Cache clear vs analysis preservation (`ADR-013`):** `move_analysis` snapshots `depth`, `nodes`, and `alternatives_json` with no FK to `engine_evals`, so clearing `engine_evals` never removes completed review details.
- **Key schema additions over Part 6.2 snippet (`ADR-013`):** `move_analysis.tags_json`, `import_batches.{possible_variants, unsupported_variants}`, `motifs.direction`, `moves.foreign_eval`, `analysis_runs.repertoire_deviation_json`, `puzzles` CHECKs on `side`/`difficulty`, `idx_activity_at`.

## 7. Platform Abstraction Layer (`src-tauri/src/platform/`, `ADR-011`)

| Concern | `#[cfg(windows)]` (Target: Windows 11) | `#[cfg(unix)]` (Dev/Test: Ubuntu 24.04) |
|---|---|---|
| Data root (`ChessLabData`) | `%LOCALAPPDATA%\ChessLabData` | `$XDG_DATA_HOME/ChessLabData` or `~/.local/share/ChessLabData` |
| Test data root | Explicit temp dir override (Hard Rule 9) | Explicit temp dir override (Hard Rule 9) |
| Relation to bundle ID dir | Separate from `app.chesslab.desktop` AppData | Separate from `app.chesslab.desktop` config/data |
| Child spawn flags | `CREATE_NO_WINDOW` | None |
| Orphan prevention | Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` via `windows-sys`) | Process group (`killpg`) + Linux `PR_SET_PDEATHSIG` |
| Power / battery query | `GetSystemPowerStatus` | `/sys/class/power_supply/*` |
| Bundled engine binary | `stockfish-windows-x86-64-universal.exe` | `stockfish-linux-x86-64-universal` (dev/CI test only; not shipped in Win installer) |

## 8. Security & Offline Enforcement (`Part 12` & `Part 15.1`)
- Strict CSP (`ADR-012`), zero `http`/`updater`/`fs` Tauri plugins, no shell access from UI.
- Canonicalize all user-selected and archive-extracted paths; reject traversal (`..`, symlinks escaping target).
- Size and nesting-depth limits on PGN, images, and JSON. Parameterised SQL only. Render all PGN text as plain text, never HTML.
- No telemetry. Default logs omit game moves/names beyond numeric IDs.
- Run `cargo audit` and `npm audit` every phase; run offline no-network release test in Phase 9.4.
