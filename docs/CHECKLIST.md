# CHESSLAB Checklist (`docs/CHECKLIST.md`)

Tracks Part 17.3 roadmap tasks, Part 18 acceptance criteria, and Part 19 requirement traceability. Check an item `[x]` **only** when implemented, tested, and verified with command output (Hard Rules 3 & 10). Windows 11-only runtime items and real Syzygy file probes remain unchecked and explicitly marked `UNVERIFIED`.

---

## 1. Roadmap Tasks (Part 17.3)

> Note (`ADR-010`): Minimal NSIS installer begins in **Phase 1.6** on Windows CI / Windows 11. On Linux x86_64, `npx tauri build --no-bundle` verifies full release compilation and resource embedding (`src-tauri/target/release/chesslab`, `55,587,352` B, SHA-256 `bff3b5e9fd5570e8d847afa66038767d118e6d35dac39e19580e214e0af210dc`).

### Phase 0 – Preparation
- [x] `0.1` Check tools and Smart App Control *(Linux VM tools checked & installed; verbatim `docs/SPEC.md` `sha256: e48ca45e...`. **Smart App Control on target Windows 11 PC remains `UNVERIFIED`**.)*
- [x] `0.2` Verify versions and licences; write decision records *(`ADR-001`–`ADR-019`, `docs/LICENSING.md`, `THIRD_PARTY_NOTICES.md`, `LICENSE` GPL-3.0 `3972dc97...`, verified assets)*
- [x] `0.3` Scaffold, lint, format, test commands, project documents *(`AGENTS.md` `5,886` B `< 10,000`, `docs/CHECKLIST.md`, `docs/METRICS.md`, `docs/ARCHITECTURE.md`, `docs/USER_GUIDE.md`, `.github/workflows/windows-build.yml`)*

### Phase 1 – Foundation
- [x] `1.1` Desktop shell, navigation, error model *(13 lazy-loaded screens, typed `ErrorCode`/`AppError`, `platform/`, rotating redacted `AppLogger`, `tauri-plugin-single-instance`, `ts-rs` bindings + drift check, bundled `OFL-1.1` Inter/JetBrains Mono fonts, dark/light theme, `ShortcutProvider`, `ErrorBoundary`, live `StatusBar`, `Settings` diagnostics & About → Licences. Windows 11 runtime items `UNVERIFIED`.)*
- [x] `1.2` Database, migrations, basic backup *(`0001_initial.sql`: 21 tables, 10 indexes, `WAL` + `synchronous=FULL`, 4-slot read-only pool, downgrade guard, verified pre-migration backup + rollback, single-tx recovery, reminders, auto-prune 5, 11 allowlisted settings keys incl. Wave 6 engine/Syzygy/classification/time-trouble keys; `db_and_backup` `14/14` passed 2026-12-29)*
- [x] `1.3` Chess core and board, position explorer, FEN and manual setup *(`chess_tests` `8/8`: exact `perft.json` counts, 94/94 `rules_edge_cases.json`, 3,865 `OpeningBook` rows; `board.test.tsx` `11/11`, `PositionExplorerScreen.test.tsx` `7/7`)*
- [x] `1.4` PGN import with duplicates and identity setup *(`pgn_tests` `13/13` incl. 9 fixtures + `batch_1000.pgn`, UTF-8 BOM, CP1252, duplicate SHA-256, 150-level nesting guard, variant skip; `ImportScreen.test.tsx` `5/5`, `SettingsScreen` Identities tab)*
- [x] `1.5` Engine actor with fake-engine tests, then real Stockfish, benchmark *(`engine_tests` `15/15`; fake UCI + real Stockfish 19 `sf_19`: `threads=2 hash_mb=64 Quick(300k,mpv=2) 10 positions total_ms=3280.7 ms_per_pos=328.1 measured_nps=915552`. Windows Job Object runtime `UNVERIFIED`.)*
- [ ] `1.6` Minimal installer *(**`UNVERIFIED` — Windows 11 NSIS `-setup.exe` / WebView2 `offlineInstaller` / SmartScreen requires Windows runner or clean Windows 11 PC**; Linux `npx tauri build --no-bundle` verified)*
- [ ] *Phase 1 Exit:* *(Linux automated stack passes; clean Windows 11 install + GUI restart smoke test remains `UNVERIFIED` pending `1.6`.)*

### Phase 2 – Analysis
- [x] `2.1` Queue with pause, resume, batch, recovery *(`analysis_tests` `6/6`, `QueueScreen.test.tsx` `6/6`, live `StatusBar` controls, 4 Hz throttled emitter, `one_active_job`, single-tx recovery)*
- [x] `2.2` Cache and runs *(`engine_evals` cache exact/stronger-labeled/incomplete rejection, `clear_all_engine_evals` preserves `move_analysis` snapshots, zero-engine `reclassify_run`)*
- [x] `2.3` Perspective, loss, classification, accuracy *(`classify_explain_tests` `8/8`, `engine_perspective.json`, exact boundaries `0.002`–`0.20`, Lichess curve, 11 classes, `Forced` excluded)*
- [x] `2.4` Review screen, alternatives, replay *(`ReviewScreen.test.tsx` `7/7`, 3 separate trees, live engine, `Return to game` / `Esc`, `ClassificationBadge` icon+text)*
- [x] `2.5` SEE and core motifs *(`motifs_tests` `6/6`: 59/59 exact SEE, 0 false `confirmed` claims, 57/59 exact motif tags + 2 geometric fixture mislabels asserted truthfully)*
- [x] `2.6` Explanations *(7-part structured explanation verified in `classify_explain_tests` + real SF19 `analysis_tests` + honest fallback string)*
- [x] *Phase 2 Exit:* Full game analysed with real Stockfish 19, paused/resumed mid-run, recovered cleanly, cache-cleared without losing snapshots, and reclassified with zero engine calls (`analysis_tests` `6/6` on Linux).

### Phase 3 – Library and dashboard
- [x] `3.1` Search, filters, bulk actions, recycle bin, export *(`library_backup_tests` `8/8`, `LibraryScreen.test.tsx` `4/4`, parameterized SQL, Recycle Bin puzzle suspend/restore, PGN + JSON exports)*
- [x] `3.2` Full backup and restore *(`.clbackup` zip create/verify/restore, zip-slip/symlink/duplicate/bomb rejection, `auto_restore` snapshot & rollback in `library_backup_tests` + `SettingsScreen` tab)*
- [x] `3.3` Dashboard *(`stats_patterns_tests` `7/7` `< 1e-6` parity vs `hand_calculated_10_games.json`, `DashboardScreen.test.tsx` `4/4`, honest empty states)*
- [x] `3.4` Charts, opening statistics *(`Charts.test.tsx` `4/4`, Recharts local charts, opening stats)*
- [x] `3.5` Notes, bookmarks, saved variations *(CRUD in `library/annotations.rs`, `BookmarksJournalScreen.test.tsx` `6/6`, immutable original game + separate `user_variations`)*

### Phase 4 – Repertoire and patterns
- [x] `4.1` Repertoire (F1) *(`repertoire_puzzles_tests` `12/12`, `RepertoireScreen.test.tsx` `3/3`, White/Black trees, PGN import, deviations, `>=5` weak-line threshold)*
- [x] `4.2` Pattern detector (F2) *(`stats_patterns_tests`, `WeaknessesScreen.test.tsx` `4/4`, strictly enforces `>=20` games, `>=5` occurrences, `>=3` distinct games, `>=20`/side trend)*
- [x] `4.3` Swing graph (F4) and material chart *(`Charts.test.tsx`, `ReviewScreen.test.tsx`, `connectNulls=false` gaps, critical markers, separate `MaterialPoints`)*

### Phase 5 – Training
- [x] `5.1` Puzzle generation (F3) *(`repertoire_puzzles_tests`, `analysis_tests` extraction & verification)*
- [x] `5.2` Solver and spaced repetition *(SM-2 scheduler, `TrainingScreen.test.tsx` `6/6`, multi-move auto-reply, clean solve & retry)*
- [x] `5.3` Training statistics and activity log *(`activity_log` tracking, calendar streaks in `BookmarksJournalScreen`)*

### Phase 6 – Endgames, time, deeper tactics
- [ ] `6.1` Syzygy (F6) *(Code, scanner, WDL/DTZ/50-move rule, `tb_set_id`, and Settings UI complete — `tablebase_tests` `10/10` pass. **Real `.rtbw`/`.rtbz` external Syzygy file probe remains `UNVERIFIED` because no tablebase files exist on this VM**.)*
- [x] `6.2` Time trouble (F7) *(`stats_patterns_tests`, `ProgressScreen.test.tsx` `6/6`, daily/correspondence excluded, missing clocks never estimated, dual denominators)*
- [x] `6.3` Game phases and progress report (F5) *(`classify_explain_tests`, `stats_patterns_tests`, `ProgressScreen.test.tsx`, monotonic phases, `SetUp` start FEN, conversion/defence, current vs preceding windows)*
- [x] `6.4` Remaining advanced motifs *(`motifs_tests` `6/6`: pin, skewer, discovered/double check, smothered mate, greek gift, deflection, king safety, pawn structure, bad exchange, endgame error)*

### Phase 7 – Screenshots
- [x] `7.1` Board detection and verification screen *(`vision_tests` `7/7`: `52/52` `100.00%` detect, `0.00 px` err; `VisionScreen.test.tsx` `3/3`, mandatory confirmation gate)*
- [x] `7.2` Template recognition and calibration *(`3008/3008` `100.000%` calibrated per-square across 47 held-out synthetic `cburnett` boards; default silhouette fallback + low-confidence flagging)*
- [x] `7.3` Classifier *(`tract-onnx 0.23.12` wrapper handling missing/invalid models honestly without mocking)*
- [x] `7.4` OCR *(`ocr.test.ts` `22/22`, strictly offline `tesseract.js 7.0.0` in `public/ocr/` + `eng.traineddata` via IPC, zero CDN calls)*
- [x] `7.5` Multi-screenshot reconstruction *(beam-search legality resolution, overlap alignment, gap/conflict reporting, `validate_confirmation` gating)*

### Phase 8 – Extras
- [x] `8.1` PDF reports *(`pdf.test.ts` `13/13`, offline `pdfmake 0.3.16` generating real `%PDF-` buffers for Game Review & Progress Report with `OFL-1.1` Roboto)*
- [x] `8.2` Game comparison and opponent analysis *(`stats_patterns_tests`, `ProgressScreen.test.tsx`, `RepertoireScreen.test.tsx`)*
- [x] `8.3` Journal, bookmarks study view, training calendar *(`BookmarksJournalScreen.test.tsx` `6/6`)*

### Phase 9 – Release
- [x] `9.1` Performance with 10,000 games *(`--release` `phase_9_1_benchmark_10000_games_library_and_dashboard`: `seed_ms=1139.96`, `lib_default_ms=8.23`, `lib_filtered_ms=9.18`, `lib_blunder_ms=15.18`, `lib_acc_sort_ms=13.98` [`<300 ms`], `dashboard_stats_ms=962.02` [`<1000 ms`])*
- [x] `9.2` Security review *(2026-12-29: strict offline CSP, minimal capabilities `core:default`/`dialog:allow-open`/`dialog:allow-save`, 0 `.unwrap()` in `src-tauri/src/`, 0 `dangerouslySetInnerHTML`/`innerHTML`/`eval`/remote URLs in production `src/` & `index.html`, parameterized SQL only, zip-slip/traversal tests green, `zbus 5.19.1` patched for `RUSTSEC-2026-0724`, `cargo audit` & `npm audit` = 0 vulns)*
- [x] `9.3` Licensing audit *(2026-12-29: `THIRD_PARTY_NOTICES.md` regenerated [520 Rust, 233 npm, 9 OCR], `docs/LICENSING.md` updated noting 7 uncached transitive crates + `sf_19.zip`/`nn-1a298aa575a0.nnue` distribution requirement, `tools/verify-assets.py` 29/29 passed, 10 files in `src-tauri/resources/licenses/`)*
- [ ] `9.4` Final installer, clean-machine and offline tests, user guide *(`docs/USER_GUIDE.md` complete + Linux release binary `src-tauri/target/release/chesslab` verified [`55,587,352` B, SHA-256 `bff3b5e9...`]. **Clean Windows 11 NSIS `-setup.exe`, offline GUI smoke test, Smart App Control, WebView2 offline installer, and `%LOCALAPPDATA%\ChessLabData\` remain `UNVERIFIED`**.)*

---

## 2. Acceptance Criteria (Part 18)

- [ ] `AC-01` Installs on Windows 11 without developer tools or internet; shortcuts and uninstaller work. *(**`UNVERIFIED`** — requires clean Windows 11 test)*
- [x] `AC-02` All core features work with networking disabled; the app makes no network requests. *(Static + test audit on Linux: zero remote URLs/`fetch(`/XHR/WS in production `src/` & `index.html`, strict CSP, no `http`/`updater`/`fs` plugins, offline OCR/PDF verified. Clean Windows 11 offline GUI check remains `UNVERIFIED`.)*
- [x] `AC-03` A multi-game Chess.com and Lichess PGN imports with a correct summary; duplicates are not doubled; bad games do not stop good ones. *(`pgn_tests` `13/13`)*
- [x] `AC-04` Every legal chess rule in 17.2 passes. *(`chess_tests` `8/8`: `perft.json` + 94/94 `rules_edge_cases.json`)*
- [x] `AC-05` Real Stockfish analyses with all four profiles; UI stays responsive; cancel, pause, resume and crash recovery work. *(`engine_tests` `15/15`, `analysis_tests` `6/6`, 4 Hz throttled emitter, `QueueScreen.test.tsx` `6/6`)*
- [x] `AC-06` White/Black perspective tests pass; no move's class depends on the colour of an otherwise mirrored position beyond engine noise. *(`engine_tests` + `classify_explain_tests`)*
- [x] `AC-07` Every move has class, best move, evaluations, loss, alternatives and depth; every significant mistake has a seven-part explanation or an honest limitation. *(`analysis_tests` + `classify_explain_tests` + `ReviewScreen.test.tsx`)*
- [x] `AC-08` Board supports all of 3.6 and never alters the original PGN. *(`board.test.tsx`, `PositionExplorerScreen.test.tsx`, `ReviewScreen.test.tsx` — 3 separate move trees)*
- [x] `AC-09` Library handles search, filter, sort, delete, export, backup and restore. *(`library_backup_tests` `8/8`, `db_and_backup` `14/14`, `LibraryScreen.test.tsx` `4/4`, `SettingsScreen.test.tsx` `9/9`)*
- [x] `AC-10` Dashboard shows only real data with correct empty states; numbers match the hand-calculated fixture. *(`stats_patterns_tests` `7/7`, `DashboardScreen.test.tsx` `4/4`)*
- [ ] `AC-11` F1–F7 each pass their tests and meet their data thresholds. *(F1–F5 & F7 verified; **F6 real Syzygy `.rtbw`/`.rtbz` file probe remains `UNVERIFIED`**.)*
- [x] `AC-12` Screenshot import never saves without confirmation and never invents moves; measured accuracy is documented. *(`vision_tests` `7/7`, `ocr.test.ts` `22/22`, `VisionScreen.test.tsx` `3/3`; synthetic `cburnett` set: `52/52` detect `100.00%`, `3008/3008` square `100.000%`)*
- [ ] `AC-13` Upgrade and uninstall/reinstall keep all games, analysis, puzzles and notes. *(SQLite `auto_migration`/downgrade guard verified on Linux; **Windows NSIS upgrade & uninstall/reinstall runtime test remains `UNVERIFIED`**.)*
- [x] `AC-14` Licences and notices are complete. *(`THIRD_PARTY_NOTICES.md`, `docs/LICENSING.md`, 10 files in `src-tauri/resources/licenses/`, `app_get_licences`; **note:** 7 uncached cross-platform transitive crates + `nn-1a298aa575a0.nnue` must be verified before public binary redistribution)*
- [x] `AC-15` Documentation is current, and a new session can continue from it. *(`AGENTS.md` `5,886` B, `PROJECT_STATUS.md`, `docs/CHECKLIST.md`, `docs/DECISIONS.md` `ADR-001`–`ADR-019`, `docs/USER_GUIDE.md`, `docs/LICENSING.md`)*

---

## 3. Requirement Traceability (Part 19)

| Requirement | Section | Test Name(s) | Status |
|---|---|---|---|
| Vision and 14 principles | 1, 12, 14 | Security/offline audits + `AGENTS.md` invariants | Linux pass (Win11 offline GUI `UNVERIFIED`) |
| Architecture evaluation and justification | 2 | `docs/DECISIONS.md` (`ADR-001`–`ADR-019`) | Done |
| Dashboard / PGN / screenshots / manual input | 3.2 / 3.3 / 8 / 3.4 | `DashboardScreen.test.tsx`, `ImportScreen.test.tsx`, `VisionScreen.test.tsx`, `PositionExplorerScreen.test.tsx`, `pgn_tests`, `vision_tests` | Done (synthetic vision set) |
| Stockfish and analysis settings | 4 | `engine_tests` (15), `db_and_backup` (14, 11 settings keys), `SettingsScreen.test.tsx` (9) | Done (Linux) |
| Review, classification, detection | 5 | `classify_explain_tests` (8), `motifs_tests` (6), `analysis_tests` (6), `ReviewScreen.test.tsx` (7) | Done |
| Analysis board | 3.6 | `board.test.tsx` (11), `PositionExplorerScreen.test.tsx` (7), `chess_tests` (8) | Done |
| Explanations | 5.8 | `classify_explain_tests` (8), `analysis_tests` (6) | Done |
| Game library | 3.7, 6 | `library_backup_tests` (8), `db_and_backup` (14), `LibraryScreen.test.tsx` (4) | Done |
| F1–F7 | 3.8 | `repertoire_puzzles_tests` (12), `stats_patterns_tests` (7), `tablebase_tests` (10), `Charts.test.tsx` (4), `WeaknessesScreen.test.tsx` (4), `ProgressScreen.test.tsx` (6), `TrainingScreen.test.tsx` (6), `RepertoireScreen.test.tsx` (3) | F1–F5 & F7 done; F6 real file probe `UNVERIFIED` |
| Supplementary A–M | 3.9 | `BookmarksJournalScreen.test.tsx` (6), `pdf.test.ts` (13), `QueueScreen.test.tsx` (6), `ProgressScreen.test.tsx` (6) | Done |
| Game phases | 7 | `classify_explain_tests` (8), `stats_patterns_tests` (7) | Done |
| Statistics correctness | 11 | `stats_patterns_tests` (`hand_calculated_10_games.json` `< 1e-6` parity) | Done |
| Offline | 12 | Static audit, `ocr.test.ts` (22), `pdf.test.ts` (13), strict CSP, minimal capabilities | Linux pass (Win11 offline GUI `UNVERIFIED`) |
| Installation and updates | 14 | `.github/workflows/windows-build.yml`, `npx tauri build --no-bundle` | Linux binary built; Windows NSIS `UNVERIFIED` |
| Backup and recovery | 15.2 | `db_and_backup` (14), `library_backup_tests` (8, `.clbackup` zip-slip/bomb/rollback) | Done |
| Security and licensing | 15 | `cargo audit` (0 vulns, `zbus 5.19.1`), `npm audit` (0 vulns), `verify-assets.py` (29/29), `generate-notices.py`, `app_get_licences` | Done (7 uncached crates + NNUE noted) |
| Performance | 13 | `--release` `phase_9_1_benchmark_10000_games_library_and_dashboard` (`8–15 ms` library, `962.02 ms` dashboard) | Done |
| Error handling | 16 | `error::tests::*`, `db_and_backup`, `ErrorBoundary.test.tsx` (3), zero `.unwrap()` in `src-tauri/src/` | Done |
| Testing | 17.1–17.2 | **144 Rust tests** (30 lib + 114 integration) + **141 Vitest tests** (22 files) + `fmt`/`clippy`/`lint`/`format:check`/`typecheck`/`build` | Pass (2026-12-29) |
| Roadmap | 17.3 | Section 1 above | Linux complete (`1.6`, `6.1` probe, `9.4` Win11 `UNVERIFIED`) |
| Antigravity workflow and documents | 0 | `wc -c AGENTS.md` (`5,886` B), `sha256sum docs/SPEC.md` (`e48ca45e...`) | Done |
| Acceptance criteria | 18 | Section 2 above | 12/15 verified (`AC-01`, `AC-11` F6 probe, `AC-13` `UNVERIFIED`) |
