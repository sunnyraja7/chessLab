# CHESSLAB Architecture Decision Records (`docs/DECISIONS.md`)

All decisions below apply to `docs/SPEC.md` without modifying `docs/SPEC.md` itself (Hard Rule 8). Verified registry versions and licences are from live checks performed on **2026-12-25** (Phase 0.2). Unverified asset hashes or Windows-11-only facts are explicitly marked `UNVERIFIED`.

---

## ADR-001: Application Licence & Redistribution Compliance
- **Status:** Accepted (2026-12-25)
- **Decision:** Licence CHESSLAB as **`GPL-3.0-or-later`**. Include verbatim GPLv3 text in `LICENSE`, SPDX headers (`GPL-3.0-or-later`) in authored source files, and an in-app **About → Licences** view before release.
- **Consequences:** All selected dependencies and assets are GPL-3.0-or-later compatible (`MIT`, `Apache-2.0`, `BSD-2-Clause`, `BSD-3-Clause`, `CC0-1.0`, SQLite public domain, `GPL-2.0-or-later`, `GPL-3.0-or-later`, `OFL-1.1`). Before distributing any installer externally, ship complete corresponding source for CHESSLAB, the exact Stockfish `sf_19` source archive (`373,314` bytes, **excluding NNUE**), the exact embedded `nn-1a298aa575a0.nnue` network file, build instructions, `Copying.txt`, `AUTHORS`, and Apache/MIT/BSD notices. WebView2 Evergreen Standalone Installer is treated as GPL-3.0 §5 *mere aggregation* (independent Microsoft installer bundled unmodified).

## ADR-002: Tauri 2.x Line & Minimal Plugin Allowlist
- **Status:** Accepted (2026-12-25)
- **Decision:** Pin the Tauri `2.x` stable line (avoid `3.0.0-alpha.*`):
  - `tauri` `2.13.1` (`Apache-2.0 OR MIT`, MSRV 1.92, ed 2024)
  - `tauri-build` `2.8.1` (`Apache-2.0 OR MIT`, MSRV 1.92, ed 2024)
  - `@tauri-apps/api` `2.13.0` (`Apache-2.0 OR MIT`)
  - `@tauri-apps/cli` `2.13.1` (`Apache-2.0 OR MIT`)
  - `tauri-plugin-single-instance` `2.5.5` (`Apache-2.0 OR MIT`, register **first** on builder; Phase 1.1)
  - `tauri-plugin-dialog` `2.9.0` (`Apache-2.0 OR MIT`, `@tauri-apps/plugin-dialog` `2.9.0`; Phase 1.4)
  - `tauri-driver` `2.2.0` (`Apache-2.0 OR MIT`, optional E2E dev tool)
- **Strictly forbidden plugins (Part 12):** `tauri-plugin-http`, `tauri-plugin-updater`.
- **Omitted plugin:** `tauri-plugin-fs` (`2.8.0`) is **omitted** so all filesystem I/O stays inside Rust with canonicalized path checks and traversal rejection (Part 15.1).

## ADR-003: Stockfish 19 Release Policy & Strict Input Guard
- **Status:** Accepted (2026-12-25)
- **Decision:** Pin official **Stockfish 19 (`sf_19`)**, released `2026-09-05T08:33:17Z` (`GPL-3.0-or-later`; README notes Lc0 ODbL training data separately from weights). Embed single NNUE network `nn-1a298aa575a0.nnue` (small secondary net retired in SF 19).
  - Windows release archive: `stockfish-windows-x86-64-universal.zip` (77.7 MB; GitHub SHA-256 `3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7`; extracted exe `UNVERIFIED` until Windows CI).
  - Linux dev/test archive: `stockfish-linux-x86-64-universal.tar.gz` (`81,388,977` B; SHA-256 `9defc0d4e55d49c65a6d042f3e571a39fcea499ade6dbe741b53b8c65e03611f`); extracted binary `stockfish-linux-x86-64-universal` (`103,153,472` B; SHA-256 `0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19`; UCI smoke test passed: `id name Stockfish 19`, `EvalFile nn-1a298aa575a0.nnue`, `uciok`, `readyok`).
  - Source archive: `sf_19.zip` (`373,314` B; SHA-256 `024a509d7af387218bd59c559473a71a1d6b411885010543891495119a671119`; excludes NNUE weights).
- **Binary storage policy:** Do **not** commit ~77 MB archives or uncompressed executables to git. Ignore them in `.gitignore` and track URL, version, archive SHA-256, and extracted binary SHA-256 in `src-tauri/resources/engine/manifest.json`, verified at build time.
- **Discrepancy resolved vs `docs/SPEC.md`:** Part 4.1 estimates "~100 MB" (compressed zip is 77.7 MB); Part 15.3 lists `GPL-3.0` (`src/main.cpp` header is `GPL-3.0-or-later`).
- **Critical runtime rule:** Stockfish 19 enforces strict position/FEN/UCI validation and **immediately exits** after printing `info string CRITICAL ERROR ...`. The Rust engine actor MUST validate FENs and UCI moves with `shakmaty` before sending, and treat fast-exit/protocol faults gracefully without infinite restart loops.

## ADR-004: Chess Core & Frontend Board Libraries
- **Status:** Accepted (2026-12-25)
- **Decision:**
  - Rust authoritative rules: `shakmaty 0.30.3`, `pgn-reader 0.29.2`, `shakmaty-syzygy 0.28.1` (all `GPL-3.0-or-later`, MSRV `1.97`, ed `2024`; VM has `rustc 1.100.0`).
  - Frontend board: **`@lichess-org/chessground 10.5.0`** (scoped package, `GPL-3.0-or-later` — **NOT** unscoped `chessground`, stalled at `9.2.1`). Wrap its vanilla DOM API with a React 19 `useRef`/`useEffect` bridge that calls `api.destroy()` on cleanup for StrictMode safety.
  - Frontend UI move hints only: `chess.js 1.4.0` (`BSD-2-Clause`, `@types/chess.js 1.4.0` `MIT`). Never used for PGN import or stored state; verified differentially against `shakmaty`.

## ADR-005: SQLite & Migration Strategy
- **Status:** Accepted (2026-12-25)
- **Decision:** Pin **`rusqlite 0.43.0`** (bundled SQLite, `MIT`, `libsqlite3-sys` SQLite public domain) + **`rusqlite_migration 2.9.0`** (`Apache-2.0`, requires `rusqlite ^0.43.0`; **do NOT bump to `rusqlite 0.44.0`** until `rusqlite_migration` supports it).
- **Mandatory wrapper (Part 6.3):** Never call `migrations.to_latest()` blindly. Before migrating:
  1. Read `PRAGMA user_version`.
  2. If `user_version > APP_MAX_SCHEMA_VERSION`, refuse to open and explain why (downgrade guard).
  3. If `user_version < APP_MAX_SCHEMA_VERSION` and DB already exists, take a **verified backup** (`VACUUM INTO` / online backup API → `integrity_check` + `foreign_key_check` + SHA-256 + atomic rename).
  4. Apply forward-only embedded migrations; on failure, roll back and keep the old DB intact.
- **Per-connection pragmas:** Apply `foreign_keys=ON` and `busy_timeout=5000` on **every** reader pool connection as well as the writer connection; `journal_mode=WAL` and `synchronous=FULL` on DB init.

## ADR-006: Rust↔TypeScript Contract Generation
- **Status:** Accepted (2026-12-25)
- **Decision:** Use **`ts-rs 12.0.1`** (`MIT`, stable, active) instead of `specta`/`tauri-specta` (`2.0.0-rc.*` still pre-release after 3+ years; `1.0.x` unmaintained since 2023). Revisit only if `tauri-specta 2.0.0` reaches GA. Wire `ts-rs` in Phase 1.1 when typed IPC commands/events are first introduced (Hard Rule 7).

## ADR-007: Frontend Stack, Linting & Formatting
- **Status:** Accepted (2026-12-25)
- **Decision:**
  - `react 19.3.1`, `react-dom 19.3.1` (`MIT`), `@types/react 19.3.4`, `@types/react-dom 19.3.0` (`MIT`)
  - `typescript 7.1.2` (`Apache-2.0`)
  - `vite 8.4.6` (`MIT`), `@vitejs/plugin-react 6.4.0` (`MIT`)
  - `vitest 5.1.2` (`MIT`), `@testing-library/react 16.3.3` (`MIT`), `jsdom 31.3.0` (`MIT`)
  - **`@biomejs/biome 2.6.12`** (`MIT OR Apache-2.0`) for unified lint + format (avoids `typescript-eslint 8.77.0`'s peer block on TypeScript 7.x, `<6.1.0`).
  - Phase 3+: `recharts 3.11.3` (`MIT`) + `react-is 19.3.1` (`MIT`).

## ADR-008: Offline OCR, Vision ML & PDF Stack
- **Status:** Accepted (2026-12-25)
- **Decision:**
  - Phase 7 vision: `image 0.25.10` (`MIT OR Apache-2.0`), `imageproc 0.27.0` (`MIT`), `tract-onnx 0.23.12` (`MIT OR Apache-2.0`). Resolves Part 15.3 `"MIT (verify)"`.
  - Phase 7 OCR: `tesseract.js 7.0.0` (`Apache-2.0`) + explicit pin **`tesseract.js-core 7.0.0`** (`Apache-2.0`; npm `latest` lags at `6.1.2`) + `tessdata_fast` `eng.traineddata` (`Apache-2.0`). Must set `workerPath`, `corePath`, and `langPath` to bundled local assets and test with networking disabled.
  - Phase 8 PDF: `pdfmake 0.3.16` (`MIT`, `@types/pdfmake 0.3.6` `MIT`) with audited offline fonts (`OFL-1.1` / `Apache-2.0`). Read installed 0.3.x docs before coding (major change from 0.2.x).
  - Phase 7 training sets (`tools/` Python only): audit licences of every piece set used for synthetic CNN rendering — zero proprietary or `CC BY-NC` sets.

## ADR-009: Core Utility, Platform & Backup Crates
- **Status:** Accepted (2026-12-25)
- **Decision:**
  - `tokio 1.55.0` (`MIT`, minimal features: `rt-multi-thread`, `process`, `io-util`, `sync`, `time`, `macros`)
  - `serde 1.0.230`, `serde_json 1.0.157` (`MIT OR Apache-2.0`)
  - `sha2 0.11.3` (`MIT OR Apache-2.0`; major bump from 0.10.x — read docs when adding)
  - `uuid 1.30.0` (`Apache-2.0 OR MIT`)
  - `thiserror 2.0.24`, `anyhow 1.0.105` (`MIT OR Apache-2.0`)
  - `proptest 1.12.0` (`MIT OR Apache-2.0`, dev-dependency)
  - `zip 9.10.1` (`MIT`, `.clbackup` with strict path-traversal rejection)
  - `windows-sys 0.101.0` (`MIT OR Apache-2.0`, gated under `[target.'cfg(windows)'.dependencies]` only)
  - `encoding_rs 0.8.44` (`(Apache-2.0 OR MIT) AND BSD-3-Clause`, Phase 1.4 Windows-1252 PGN fallback)

## ADR-010: Phase-Gated Dependency Addition & Sequential Commits
- **Status:** Accepted (2026-12-25)
- **Decision:** Add crates and npm packages **only when their roadmap phase begins** (Phase 0.3 installs the minimal scaffold only: `tauri 2.13.1`, `tauri-build 2.8.1`, `serde`, `serde_json`, `react`, `react-dom`, `vite`, `@vitejs/plugin-react`, `typescript`, `@biomejs/biome`, `vitest`, `@testing-library/react`, `jsdom`, `@tauri-apps/cli`, `@tauri-apps/api`), pinning exact lockfiles (`Cargo.lock`, `package-lock.json`) and checking `cargo audit` + `npm audit` each phase. Roadmap tasks execute sequentially with one commit per passing task (Hard Rules 2, 7, 10).
- **Phase 0 exit gate exception:** Clarifies Part 17.3 ("each phase ends with... an installer build") vs Part 1.1/17.3 Phase 1.6 — **no installer is built in Phase 0**; minimal NSIS installer begins in Phase 1.6.

## ADR-011: Dual-Track Linux VM / Windows 11 Build Strategy & `platform` Abstraction
- **Status:** Accepted (2026-12-25) — resolves Linux dev VM vs Windows 11 target (Hard Rule 8)
- **Context:** Dev VM runs Ubuntu 24.04.5 (`x86_64-unknown-linux-gnu`), with no MSVC, VS Build Tools, WebView2, `makensis`, `wine`, or Windows 11 host. Smart App Control (Part 14 Phase 0 gate) cannot be checked from Linux.
- **Decision:**
  1. **Linux VM:** Daily dev, Rust/React/SQLite/Stockfish-Linux automated tests, lint/format/audit, optional WebKitGTK dev smoke tests (note: WebKitGTK ≠ WebView2).
  2. **GitHub Actions `windows-latest` CI (`.github/workflows/windows-build.yml`):** Canonical `x86_64-pc-windows-msvc` compile, Windows `cfg(windows)` code verification, Stockfish Windows x86-64 universal bundling + SHA-256 verification, NSIS `offlineInstaller` `-setup.exe` + SHA-256 (starting Phase 1.6, once connected to a GitHub remote).
  3. **Owner Windows 11 PC / Sandbox / VM:** Smart App Control check (`UNVERIFIED`), clean install/launch/restart/upgrade/uninstall (both checkbox states)/offline/space+non-ASCII path/high-DPI smoke tests, Job Object crash-orphan test. All Windows-only runtime items stay labeled `UNVERIFIED` until executed on Windows 11.
  4. **`src-tauri/src/platform/` abstraction:**
     - Data dir: `#[cfg(windows)]` `%LOCALAPPDATA%\ChessLabData`; `#[cfg(unix)]` `$XDG_DATA_HOME/ChessLabData` (fallback `~/.local/share/ChessLabData`) — deliberately separate from Tauri bundle-id dir `app.chesslab.desktop`; test override via temp dir (Hard Rule 9).
     - Process spawn: `CREATE_NO_WINDOW` on Windows; no-op on Unix.
     - Orphan prevention: Windows Job Object (`JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` via `windows-sys`) on Windows; process group / `killpg` + `PR_SET_PDEATHSIG` on Linux.
     - Power status (Part 13 battery pause): `GetSystemPowerStatus` on Windows; `/sys/class/power_supply` on Linux.
     - Stockfish binary path: target-conditional filename (`stockfish-windows-x86-64-universal.exe` vs Linux dev binary).

## ADR-012: Offline Fonts, `cburnett` Source Policy & CSP Strategy
- **Status:** Accepted (2026-12-25)
- **Decision:**
  - **`cburnett` piece SVGs (AGPL trap resolved):** Do **NOT** pull from `lichess-org/lila` (`public/piece/cburnett/LICENSE` returns 404 and `lila/COPYING.md` defaults unlisted files to **`AGPL-3.0-or-later`**). All 12 SVGs (`wK..bP`) verified directly via MediaWiki API from **Wikimedia Commons** (author `Cburnett`, multi-licensed `{{self|GFDL|migration=relicense|BSD|GPL}}`; API `CC BY-SA 3.0`) — CHESSLAB elects GPL/BSD with attribution (details & SHA-256s in `THIRD_PARTY_NOTICES.md`, bundled in Phase 1.3).
  - **Offline fonts (`OFL-1.1`, zero remote CDNs):** **Inter** (`@fontsource/inter@6.0.0`, `latin`/`latin-ext` 400–700) and **JetBrains Mono** (`@fontsource/jetbrains-mono@6.0.0`, `latin`/`latin-ext` 400/500/700) staged under `OFL-1.1`. `pdfmake@0.3.16` bundles **Roboto v3.016** whose TTF `name` table specifies **`OFL-1.1`** (NOT Apache-2.0!) and omits `OFL.txt` from the npm tarball — bundle `googlefonts/roboto-classic/main/OFL.txt` (`sha256: 06140232...`) in `src-tauri/resources/licenses/` when adding `pdfmake` in Phase 8.1.
  - **Strict CSP (Part 12):** Phase 0/1 baseline: `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self'; connect-src ipc: http://ipc.localhost https://ipc.localhost; worker-src 'self' blob:; object-src 'none'; base-uri 'self'; frame-ancestors 'none'`. Note: Phase 7.4 `tesseract.js` WebAssembly requires testing whether `'wasm-unsafe-eval'` is needed in `script-src` — add *only* when verified offline with zero network attempts.

## ADR-013: Schema, Classification & Metrics Clarifications (Prior to Migration `0001`)
- **Status:** Accepted (2026-12-25) — resolves Part 5/6/7/10/11/13 gaps before Phase 1.2 freezes Migration `0001`
- **Decision:**
  1. **`games.current_run_id`:** Nullable `INTEGER` maintained atomically in the completion transaction (no cyclic FK, verified by integrity check query; avoids SQLite cascade-order edge cases with `analysis_runs.game_id ON DELETE CASCADE`).
  2. **Cache clear vs `move_analysis` (Part 5.6 vs Part 13):** Snapshot `depth`, `nodes`, and `alternatives_json` inside `move_analysis`, AND keep no FK on `eval_before_key`/`eval_played_key`. Clearing engine cache deletes `engine_evals` rows without erasing completed game reviews.
  3. **Missing Migration `0001` columns / indexes:**
     - Add `move_analysis.tags_json TEXT` (stores `forced`, `missed_opportunity`, `missed_mate`, `allowed_mate`, `slower_mate`).
     - Add `import_batches.possible_variants INTEGER DEFAULT 0` and `unsupported_variants INTEGER DEFAULT 0`.
     - Add `motifs.direction TEXT CHECK (direction IN ('allowed','missed'))` (keeping clean `tag` names).
     - Add `moves.foreign_eval TEXT` (stores `[%eval]` strictly separately, never used as ChessLab analysis).
     - Add `analysis_runs.repertoire_deviation_json TEXT` (or dedicated table when Phase 4.1 starts).
     - Add CHECK constraints on `puzzles.side` (`'white','black'`) and `puzzles.difficulty` (`1..5`); serialize `solution_json` deterministically (sorted keys, compact JSON).
     - Add `CREATE INDEX idx_activity_at ON activity_log(at);`.
     - Keep `UNIQUE(identity_hash, content_hash)` spanning soft-deleted rows (required by Part 3.7 re-import restore prompt); import lookup queries MUST include `deleted_at IS NOT NULL`.
  4. **Canonical keys & formats:** `position_key` = 4-field FEN (pieces, side, castling, legal-en-passant square only). `identity_hash` = SHA-256 over canonical length-prefixed/JSON array `[moves_hash, lower(white), lower(black), played_date, utc_time, result, site_link]` (null vs empty distinct). `played_date` = ISO `YYYY-MM-DD` (partial PGN dates like `2026.??.??` → `NULL`, raw kept in `game_tags`); timestamps = UTC RFC 3339. `screenshot_sessions.images_json` stores paths **relative** to `ChessLabData/screenshots/`. Backup reminder state stored in `settings` (`last_backup_at`, `games_since_backup`).
  5. **Status sync & recovery:** Startup recovery (Part 6.3) flips `analysis_jobs` `running → queued`, `analysis_runs` `running → partial`, and syncs `games.analysis_status` in one transaction (`queued`/`running`/`paused` jobs map to `games.analysis_status = 'queued'` while no complete run exists, keeping an existing `complete` run as current during re-analysis).
  6. **Openings precedence:** `lichess-org/chess-openings` (deepest matched position) populates `games.eco`/`opening_name`; original PGN `[ECO]`/`[Opening]` headers are preserved in `game_tags`.
  7. **Classification / pipeline rules:**
     - `Missed win` (rule 5) takes precedence over `Mistake`/`Blunder` (rules 10–11) and is counted as its own disjoint class (matching Part 11 line 695).
     - `Book` moves (rule 1) **are** searched with Stockfish so the `loss ≤ 0.05` rule is enforced honestly.
     - `Brilliant` (rule 3) checks non-sacrificing alternatives within the returned MultiPV lines (default 3; if all 3 are sacrifices, do one extra search with higher MultiPV or `searchmoves` excluding them) and verifies with a 4× node search at MultiPV 2.
     - `slower_mate` enforces zero loss penalty when both best and played force checkmate.
     - Keep `PhasePoints` (minor=1, rook=2, queen=4, start=24) and `MaterialPoints` (P=1, N=3, B=3, R=5, Q=9) as distinct Rust types. Midgame/endgame `SetUp` FENs initialize directly into the lowest qualifying phase (e.g., points ≤ 8 → endgame).
     - Puzzle verification (Part 10) runs as a cancellable background job; cap 4× verification at `16,000,000` nodes for `Maximum` runs (configurable in Advanced Settings) so one puzzle cannot block for minutes.
     - F7 time trouble configurable defaults: `very_fast_blunder_ms = 2000` (≤ 2 s on a blunder), `long_think_ratio = 0.15` (≥ 15% of base time or ≥ 60 s in rapid+).
  8. **Part 8.2 typo note:** Sub-bullets labeled `7a`/`7b` under step 5 of `docs/SPEC.md` refer to step `5a`/`5b` (template matching / ONNX CNN).

## ADR-014: `lichess-org/chess-openings` & Asset Pinning Policy
- **Status:** Accepted (2026-12-25)
- **Decision:** Pin **`lichess-org/chess-openings`** (`CC0-1.0`, `COPYING.txt` SHA-256 `a2010f343487d3f7618affe54f789f5487602331c0a8d03f49e9a7c547cf0499`) at commit **`48a8c0e733facfdc9a3723fe882e51ec28014074`** (`2026-11-20`, TSVs `a.tsv`–`e.tsv`, `3,870` lines total) and convert via a deterministic script in `tools/` into a read-only resource under `src-tauri/resources/openings/` (Phase 1.3). Pin **`tesseract-ocr/tessdata_fast`** (`Apache-2.0`, `LICENSE` SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`) at commit **`87416418657359cb625c412a48b6e1d6d41c29bd`** (`eng.traineddata`, `4,113,088` B, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`) for Phase 7.4. Never fetch any of these at runtime.

## ADR-015: Phase 1.1 Platform Pin (`libc`), `ts-rs 12.0.1` Drift Check & Font Weight Gaps
- **Status:** Accepted (2026-12-25) — amends `ADR-006`, `ADR-009`, `ADR-011`, `ADR-012`
- **Decision:**
  1. **Unix `libc` pin (`[target.'cfg(unix)'.dependencies]`):** Pin `libc = "=0.2.192"` (`MIT OR Apache-2.0`, checksum `8cccbe505377e09edd634cc071be482879f2a2c6e8503a71693da34dba924308`, already resolved in `Cargo.lock` — zero new crates added) for typed `prctl(PR_SET_PDEATHSIG, SIGTERM as libc::c_ulong)`, `getpid`/`getppid`, `raise`, and `killpg` bindings (`prctl` itself remains `unsafe`) inside `src-tauri/src/platform/mod.rs`. Prefer this over hand-written `extern "C"` declarations for variadic `prctl` and OS constants.
  2. **`ts-rs 12.0.1` contract export & Biome exclusion:** Enable default `serde-compat` only (omit `format` feature to avoid pulling `dprint-plugin-typescript`). Because `ts-rs 12.0.1` has no `export_all_to` helper, `commands::tests::ts_bindings_match_generated_directory_byte_for_byte` exports all IPC types via `Config::new().with_out_dir(temp_dir).with_large_int("number")` and compares them byte-for-byte against `src/lib/generated/*.ts` (so normal `cargo test` never dirties git; regenerate intentionally with `CHESSLAB_UPDATE_TS_BINDINGS=1`). Exclude generated files from Biome lint/format via `"!src/lib/generated"` after `"src/**"` in `biome.json`.
  3. **Bundled font weight gaps (`OFL-1.1`):** Staged `@fontsource/inter@6.0.0` includes `latin` weights `400/500/600/700` and `latin-ext` weights `400/600/700` (**missing `inter-latin-ext-500-normal.woff2`**). Staged `@fontsource/jetbrains-mono@6.0.0` includes `latin` weights `400/500/700` and `latin-ext` weight `400` (**missing `jetbrains-mono-latin-ext-500` and `700`**). `src/styles/fonts.css` declares `@font-face` rules strictly for staged `.woff2` files using relative `url("./fonts/...")`; smallest file is `6,336` B (`> 4,096` B Vite default `assetsInlineLimit`), keeping zero `data:` URIs under `font-src 'self'`. Do not raise `assetsInlineLimit` above `6335`.
  4. **Graceful startup logging & sanitized single-instance event:** If `data_dir` or `AppLogger` initialization fails at launch, the shell starts in `"degraded"` health mode (surfacing the reason via `app_health` and Settings) instead of panicking. `tauri-plugin-single-instance` emits `{ focus_requested: true, arg_count }` on `app://single-instance` without forwarding raw `argv` or `cwd`.

## ADR-016: Phase 1.2 SQLite Features, Backup Mechanism, Pre-WAL Guard & Asset Lint Exclusion
- **Status:** Accepted (2026-12-26) — implements `ADR-005`, `ADR-013`; amends `ADR-009`
- **Decision:**
  1. **Crate features:** Enable `rusqlite = "=0.43.0"` with `["bundled", "backup"]` (exposes SQLite online backup API via `rusqlite::backup::Backup`) and `uuid = "=1.30.0"` with `["v4"]` for collision-free backup filenames. Add dev-dependency `proptest = "=1.12.0"` per `ADR-009`.
  2. **Pre-WAL downgrade guard & WAL verification:** On existing files, read-only pre-flight checks `PRAGMA user_version` and `PRAGMA quick_check` first; after opening the writer connection (`SQLITE_OPEN_NOFOLLOW`, omitting `SQLITE_OPEN_URI`), re-check `PRAGMA user_version` **before** calling `PRAGMA journal_mode=WAL` so a concurrent newer-schema file is never mutated. Verify `pragma_update_and_check` returns `"wal"` rather than discarding the return value.
  3. **Self-contained verified backups:** `backup::create_verified_backup_from_conn` uses SQLite's online backup API to a temp file, switches the temp copy to `journal_mode=DELETE` so backups stay single-file `.db` snapshots, `sync_all()`s both `.db` and `.manifest.json`, runs read-only `integrity_check` + `pragma_foreign_key_check` + `user_version` match + row counts + streaming 64 KiB SHA-256, atomically renames both files (removing `.db` if manifest rename fails), and prunes automatic snapshots (`auto_migration`, `auto_restore`, `auto_bulk_delete`) to the newest 5 while preserving manual backups. Full restore/export wizard remains scheduled for Phase 3.2.
  4. **Biome exclusion for verified piece SVGs:** Exclude `!src/assets/cburnett` in `biome.json` (alongside `!src/lib/generated`) so upstream Wikimedia Commons SVGs and `ATTRIBUTION.md` are never altered in ways that break their SHA-256 hashes.

## ADR-017: Wave 3 Prep — Phase 1–2 Dependency Pins, Bundled `chess.js` Types & Transitive `tauri-plugin-fs`
- **Status:** Accepted (2026-12-26) — amends `ADR-002`, `ADR-004`, `ADR-009`; preserves `ADR-005` (`rusqlite = "=0.43.0"`, `rusqlite_migration = "=2.9.0"` unchanged)
- **Decision:**
  1. **Exact Phase 1–2 pins added:**
     - Rust (`src-tauri/Cargo.toml`): `shakmaty = "=0.30.3"` (newer `0.31.0` intentionally deferred), `pgn-reader = "=0.29.2"` (newer `0.30.0` intentionally deferred), `encoding_rs = "=0.8.44"`, `tauri-plugin-dialog = "=2.9.0"`; existing pins `tokio = "=1.55.0"`, `sha2 = "=0.11.3"`, and `windows-sys = "=0.101.0"` kept unchanged.
     - npm (`package.json`): `@lichess-org/chessground@10.5.0`, `chess.js@1.4.0`, `@tauri-apps/plugin-dialog@2.9.0`, `recharts@3.11.3`, `react-is@19.3.1`.
  2. **`@types/chess.js@1.4.0` omitted (amends `ADR-004`):** `chess.js@1.4.0` bundles its own TypeScript declarations (`types: "dist/types/chess.d.ts"`); npm flags `@types/chess.js@1.4.0` as deprecated (`"This is a stub types definition. chess.js provides its own type definitions, so you do not need this installed."`).
  3. **Transitive `tauri-plugin-fs` clarification (`ADR-002`):** `tauri-plugin-dialog = 2.9.0` pulls `tauri-plugin-fs = 2.8.0` into `Cargo.lock` as a transitive library dependency. CHESSLAB does **not** list `tauri-plugin-fs` in `Cargo.toml`, does **not** register `.plugin(tauri_plugin_fs::init())` in `src-tauri/src/lib.rs`, and grants **only** `["core:default", "dialog:allow-open", "dialog:allow-save"]` in `src-tauri/capabilities/default.json` (zero `fs:*`, `http`, or `updater` permissions).
  4. **`windows-sys 0.101.0` features verified:** Confirmed directly in `windows-sys-0.101.0/Cargo.toml` (crates.io archive) that `Win32_Foundation`, `Win32_Security`, `Win32_System_JobObjects`, `Win32_System_Power`, and `Win32_System_Threading` all exist verbatim.
  5. **Known non-fatal warnings:**
     - `@lichess-org/chessground@10.5.0` declares `engines: { node: '>=24', pnpm: '>=12' }`, emitting a non-fatal `npm warn EBADENGINE` on dev VM `node v22.23.5` / `npm 12.2.2`; `typecheck`, `vitest`, and `vite build` pass.
     - `cargo audit` (454 locked crates) reports 0 vulnerabilities and 3 allowed `unmaintained` warnings on Linux D-Bus transitive crates pulled by `tauri-plugin-single-instance 2.5.5` → `zbus 5.19.0`: `zbus_names 4.3.5` (`RUSTSEC-2026-0371`), `zvariant 5.15.1` (`RUSTSEC-2026-0370`), `zvariant_derive 5.15.1` (`RUSTSEC-2026-0372`).
     - `cargo::unused_dependencies` warns on `encoding_rs` and `pgn-reader` while module stubs are placeholders; expected to clear once `pgn/` and `chess/` implementations land.
  6. **Asset preservation (`.gitattributes`):** Added `src/assets/cburnett/*.svg binary`, `tests/fixtures/pgn/windows_1252.pgn -text`, and `tests/fixtures/pgn/utf8_bom.pgn -text` so git blobs match exact SHA-256 hashes of the CRLF Wikimedia Commons SVGs and raw CP1252/UTF-8 BOM fixtures.

## ADR-018: Wave 4 Prep — Phase 6–8 Dependencies, Minimal Features, Offline OCR Staging & CSP Update
- **Status:** Accepted (2026-12-27) — implements `ADR-008`, `ADR-009`; amends `ADR-012` CSP for local Tesseract WASM
- **Decision:**
  1. **Exact Phase 6–8 Rust pins (`src-tauri/Cargo.toml`, all compatible with `shakmaty = 0.30.3` and `rustc 1.100.0`):**
     - `shakmaty-syzygy = "=0.28.1"` (`GPL-3.0-or-later`, MSRV `1.95`, requires `shakmaty ^0.30`; newer `0.29.0` intentionally deferred).
     - `image = { version = "=0.25.10", default-features = false, features = ["png", "jpeg", "webp"] }` (`MIT OR Apache-2.0`, MSRV `1.88.0`).
     - `imageproc = { version = "=0.27.0", default-features = false }` (`MIT`, MSRV `1.87.0`; disabling defaults prevents pulling `image/default` codecs such as `avif`/`exr`/`tiff`/`gif`, plus `ab_glyph`/`rustdct`/`rayon`).
     - `tract-onnx = { version = "=0.23.12", default-features = false }` (`MIT OR Apache-2.0`, MSRV `1.91`; omits optional `tract-transformers`).
     - `zip = { version = "=9.10.1", default-features = false, features = ["deflate-flate2-zlib-rs"] }` (`MIT`, MSRV `1.89`; pure-Rust deflate via `zlib-rs` for `.clbackup`, omitting `aes-crypto`/`bzip2`/`lzma`/`ppmd`/`xz`/`zstd`/`time`).
     - Registered module stubs `pub mod library;` (`src-tauri/src/library/mod.rs`) and `pub mod vision;` (`src-tauri/src/vision/mod.rs`) in `src-tauri/src/lib.rs`.
  2. **Exact Phase 7–8 npm pins (`package.json`, `--save-exact`):**
     - `tesseract.js@7.0.0` (`Apache-2.0`; npm blocked `opencollective-postinstall` script — intended).
     - `tesseract.js-core@7.0.0` (`Apache-2.0`, explicit pin; npm `latest` lags at `6.1.2`).
     - `pdfmake@0.3.16` (`MIT`, no bundled `.d.ts` in package metadata).
     - `@types/pdfmake@0.3.6` (`MIT`, `devDependencies`).
  3. **Offline OCR asset staging (`public/ocr/`, 8.6 MB tracked) & `eng.traineddata` policy:**
     - Staged verbatim from `node_modules/` with SHA-256 checksums and usage contract in `public/ocr/README.md`: `worker.min.js`, `worker.min.js.LICENSE.txt`, and the three LSTM core pairs (`tesseract-core-lstm.{js,wasm}`, `tesseract-core-simd-lstm.{js,wasm}`, `tesseract-core-relaxedsimd-lstm.{js,wasm}`). Base64-wrapped `*.wasm.js` bundles (~11.4 MB) are omitted; Phase 7.4 must pass an explicit `.js` `corePath` (e.g., `"/ocr/tesseract-core-lstm.js"`), `workerPath: "/ocr/worker.min.js"`, `workerBlobURL: false`, and `gzip: false` (never a directory `corePath`, which triggers `*.wasm.js` lookups).
     - `src-tauri/resources/ocr/eng.traineddata` (`tessdata_fast`, `Apache-2.0`, 4,113,088 B, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`) remains gitignored via `.gitignore` and must be supplied to Tesseract locally via Rust IPC / local resource path (never CDN).
  4. **CSP update (`src-tauri/tauri.conf.json`, amends `ADR-012`):**
     - Updated `script-src 'self'` → `script-src 'self' 'wasm-unsafe-eval'` strictly for local bundled Tesseract WebAssembly execution. `worker-src 'self' blob:;` retained; zero remote origins added (`connect-src ipc: http://ipc.localhost https://ipc.localhost`). Runtime offline verification remains a Phase 7.4 exit gate.
  5. **Synthetic screenshot fixtures (`tests/fixtures/screenshots/`):**
     - Generated 52 PNG+JSON pairs + `index.json` (105 files, 5.7 MB) via `python3 tools/generate-synthetic-boards.py --output-dir tests/fixtures/screenshots --count 52 --jpeg-roundtrip` using verified Wikimedia `cburnett` SVGs (`renderer=chrome-svg+pil`, `seed=42`).
  6. **Audit & warning status:**
     - `cargo audit` (533 locked crates, up from 454): **0 vulnerabilities**, same 3 pre-existing allowed `unmaintained` warnings from `tauri-plugin-single-instance 2.5.5` → `zbus 5.19.0` (`RUSTSEC-2026-0370`, `RUSTSEC-2026-0371`, `RUSTSEC-2026-0372`).
     - `npm audit` (168 packages): **0 vulnerabilities**. Non-fatal `EBADENGINE` warning on `@lichess-org/chessground@10.5.0` (Node `>=24` vs dev VM `v22.23.5`) unchanged.
     - Expected `cargo::unused_dependencies` warnings on `imageproc`, `shakmaty-syzygy`, `tract-onnx`, and `zip` until Wave 4B implements `vision/`, `tablebase/`, and `.clbackup` archive handling.
  7. **Wave 5 amendment (2026-12-28):** Removed unused `imageproc = "=0.27.0"` from `src-tauri/Cargo.toml` because Wave 4B's `src-tauri/src/vision/` implements board grid detection and 4-corner homography warping directly on `image = "=0.25.10"`, leaving zero references to `imageproc` and clearing the final `cargo::unused_dependencies` warning.

## ADR-019: Wave 6 — Expanded Settings Allowlist, `zbus` Security Patch & Linux Release Build
- **Status:** Accepted (2026-12-29) — implements `ADR-012` / Phase 9.2–9.4 Linux verification
- **Decision:**
  1. **Settings allowlist (`src-tauri/src/db/settings.rs`):** Expanded `ALLOWED_KEYS` from 4 to 11 keys, adding `engine_profile` (`AnalysisProfile` + `.validate()`), `engine_threads` (`1..=256`), `engine_hash_mb` (`1..=65536`), `engine_custom_path` (`Option<String>`, non-empty, `<= 4096` B, rejects NUL/CR/LF), `syzygy_path` (same path validation), `classification_config` (`ClassificationConfig` + JSON object guard + `.validate()`), and `time_trouble_config` (`TimeTroubleConfig` + JSON object guard + finite `[0.0, 1.0]` ratios & non-negative ms bounds). Defaults for `classification_config` and `time_trouble_config` serialize directly from Rust `Default` structs to avoid drift. Explicit JSON-object checks prevent `serde(default)` from accepting `[]` as a config object.
  2. **Transitive security patch (`src-tauri/Cargo.lock`):** Upgraded Linux D-Bus transitive crates `zbus` and `zbus_macros` `5.19.0 → 5.19.1` to resolve `RUSTSEC-2026-0724` (medium, D-Bus unknown header field disconnect, published 2026-12-26). Remaining `cargo audit` warnings (`4` allowed, `0` vulnerabilities): `zbus_names 4.3.5` (`RUSTSEC-2026-0371`), `zvariant 5.15.1` (`RUSTSEC-2026-0370`), `zvariant_derive 5.15.1` (`RUSTSEC-2026-0372`) (unmaintained, no upstream fix), and `field-offset 0.3.7` (yanked transitive crate).
  3. **Linux release binary & Phase 9.1 `--release` benchmark:** Verified `npx tauri build --no-bundle` cleanly embeds Vite `dist/` and `bundle.resources` (`LICENSE`, `THIRD_PARTY_NOTICES.md`, `resources/{licenses,openings,engine,ocr}/`), producing `src-tauri/target/release/chesslab` (`55,587,352` B / `53.01 MiB`, SHA-256 `bff3b5e9fd5570e8d847afa66038767d118e6d35dac39e19580e214e0af210dc`). Measured 10,000-game benchmark under `--release` (`phase_9_1_benchmark_10000_games_library_and_dashboard`): `seed_ms=1139.96`, `lib_default_ms=8.23`, `lib_filtered_ms=9.18`, `lib_blunder_ms=15.18`, `lib_acc_sort_ms=13.98` (all `<300 ms`), `dashboard_stats_ms=962.02` (`<1000 ms`).
  4. **Honest `UNVERIFIED` scope:** Windows 11-only deliverables (`1.6`, clean-Win11 `9.4`, `AC-01`, `AC-13`, Smart App Control, WebView2 offline installer, NSIS `-setup.exe` runtime smoke tests, Windows Job Object crash-orphan runtime, `%LOCALAPPDATA%\ChessLabData\`), genuine local Syzygy `.rtbw`/`.rtbz` file probing (`6.1` / `AC-11`), `nn-1a298aa575a0.nnue` standalone URL/SHA-256, and the 7 uncached cross-platform transitive crates in `THIRD_PARTY_NOTICES.md` remain explicitly marked `UNVERIFIED`.

## ADR-020: User-Initiated Online Game Fetch (Chess.com & Lichess) and Optional Google Drive Backup
- **Status:** Accepted (2026-12-29) — explicit owner-authorized amendment to offline-only rule (`docs/SPEC.md` Part 12)
- **Context:** The owner requested convenient one-click importing of their own games from Chess.com and Lichess and optional cloud backup to their own Google Drive, while keeping CHESSLAB's core chess analysis, database, engine, and training experience strictly local and offline-first.
- **Decision:**
  1. **Core remains 100% offline:** Engine evaluation (Stockfish 19), game review, classification, opening book lookup, Syzygy probing, puzzles, repertoire, stats, and local SQLite storage perform zero network requests and require no accounts or logins.
  2. **Authorized opt-in network exception (a) — On-click game fetch:** Allow strictly user-initiated, on-click game fetches exclusively from `api.chess.com` and `lichess.org` (never background polling, auto-sync, telemetry, or analytics).
  3. **Authorized opt-in network exception (b) — Optional Google Drive backup:** Allow optional, user-initiated `.clbackup` upload/restore against Google Drive using the minimal **`drive.file`** OAuth scope with **zero billing** (app accesses only `.clbackup` files created or opened by CHESSLAB itself).
  4. **Preservation of verbatim spec:** Per `AGENTS.md` (Hard Rule 8), verbatim `docs/SPEC.md` is intentionally kept **unchanged** to preserve its exact SHA-256 hash; this amendment is recorded here as `ADR-020`.
- **Consequences:** Any future network endpoint outside `api.chess.com`, `lichess.org`, or Google Drive (`drive.file` scope) remains prohibited unless explicitly authorized by the owner in a new ADR.
