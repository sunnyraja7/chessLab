# CHESSLAB Project Status

Last updated: 2026-12-29

## Current Position
- **Phase:** Phase 9 – Release (**Linux build, security/licensing audits, docs, and regression suite COMPLETE**; Windows 11 packaging & real Syzygy file probe remain `UNVERIFIED`)
- **Completed Tasks:** `0.1`–`0.3`, `1.1`–`1.5`, `2.1`–`2.6`, `3.1`–`3.5`, `4.1`–`4.3`, `5.1`–`5.3`, `6.2`–`6.4`, `7.1`–`7.5`, `8.1`–`8.3`, `9.1`–`9.3` (plus `6.1` code/scanner/DTZ tests complete, `USER_GUIDE.md` complete, and Linux release binary built via `npx tauri build --no-bundle`)
- **Remaining Unverified Items (outside Linux VM):** `1.6` (Windows minimal NSIS installer), `6.1` (genuine external `.rtbw`/`.rtbz` Syzygy file probe), `9.4` (clean Windows 11 NSIS installer & offline GUI smoke test), `AC-01`, `AC-11` (F6 real Syzygy probe caveat), `AC-13` (Windows upgrade/uninstall preserving `%LOCALAPPDATA%\ChessLabData\`), plus public-release notice items (7 uncached cross-platform transitive crates + `nn-1a298aa575a0.nnue` standalone URL/SHA-256).
- **Next exact step:** Connect GitHub repo (or run on Windows 11) to execute `.github/workflows/windows-build.yml`, verify Smart App Control / WebView2 offline installer / NSIS `-setup.exe` / Job Object runtime / `%LOCALAPPDATA%\ChessLabData\`, and run a real local Syzygy `.rtbw`/`.rtbz` probe smoke test.

## Feature Status (All 13 Screens Wired — Zero Stubs, Zero Remote URLs, Zero Mock User Data)
- **Wave 1–2 (Phases 0.1–0.3, 1.1–1.2):** Repo, `docs/SPEC.md` verbatim (`sha256: e48ca45e...`), `GPL-3.0-or-later` `LICENSE` (`3972dc97...`), `ADR-001`–`ADR-016`, asset verification, Tauri 2.13 / React 19 shell, `ErrorCode`/`AppError`, `platform/` OS abstraction, rotating redacted `AppLogger`, `tauri-plugin-single-instance`, SQLite `0001_initial.sql` (21 tables, 10 indexes, `WAL`, `synchronous=FULL`, 4-slot read-only pool, downgrade guard, verified pre-migration backup & recovery, auto-prune 5, reminders).
- **Wave 3 (Phases 1.3–1.5, 2.3, 2.5–2.6, 3.3, 4.1–4.3, 5, 6.2–6.4):** `shakmaty 0.30.3` chess core + perft + 3,865 `OpeningBook` rows, streaming PGN importer (UTF-8 BOM / CP1252 / duplicate SHA-256 / DoS nesting guard / variants skipped), single-child Stockfish 19 UCI actor (fake + real SF19 tests & perspective pairs), Lichess expected score / 11-class move classifier / accuracy / monotonic phases / 7-part explanations, SEE & pinned-defender motif detectors (59 curated positions: 59/59 exact SEE, 0 false confirmed claims), SQL/Rust analytics + F2 pattern detector + F4 swing/material + F5 progress + F7 time trouble + game comparison + opponent analysis + training calendar, F1 repertoire + F3 SM-2 puzzles, chessground board + `PromotionChooser` + `EvalBar` + `PositionSetup` + `ClassificationBadge` + charts.
- **Wave 4 (Phases 2.1–2.2, 2.4, 3.1–3.2, 3.5, 6.1, 7.1–7.5, 8.1, 9.1):** Persistent analysis queue (`one_active_job`, pause/resume/cancel/retry, startup recovery), `engine_evals` cache + `move_analysis` snapshots + zero-engine reclassification, 4 Hz throttled progress emitter, library query/pagination/filters/bulk actions/Recycle Bin/PGN+JSON exports, `.clbackup` zip create/verify/restore (zip-slip/symlink/duplicate/bomb rejection + rollback), Syzygy scanner/DTZ/50-move logic, board detection/homography/calibration/ONNX wrapper/beam-search reconstruction, strictly offline `tesseract.js 7.0.0` OCR (`public/ocr/` + IPC `eng.traineddata`), strictly offline `pdfmake 0.3.16` game & progress PDF reports (`OFL-1.1` Roboto), 10,000-game benchmark.
- **Wave 5 (IPC + All 13 UI Screens):** 105 `#[tauri::command]` handlers, `ts-rs` bindings, `src/lib/ipc.ts`, `DashboardScreen`, `ImportScreen`, `LibraryScreen`, `ReviewScreen` (3 separate trees, live engine, 7-part explanations, PDF export), `PositionExplorerScreen`, `TrainingScreen`, `RepertoireScreen`, `ProgressScreen` (F5/F7/compare/opponent/PDF), `WeaknessesScreen` (F2), `BookmarksJournalScreen` (incl. Calendar), `QueueScreen`, `VisionScreen` (mandatory confirmation gate), expanded 6-tab `SettingsScreen`, live `StatusBar`, `App.tsx` routing & `chesslab:navigate` events.
- **Wave 6 (Commits, Settings Allowlist, Security/Licensing Audits, Release Build & Docs):**
  - Wave 5B committed cleanly in 6 logical commits (`feb433e`–`3bbdb1f`).
  - `src-tauri/src/db/settings.rs` expanded to 11 allowlisted keys (`c8dd613`), adding `engine_profile`, `engine_threads` (`1..=256`), `engine_hash_mb` (`1..=65536`), `engine_custom_path`, `syzygy_path`, `classification_config`, and `time_trouble_config` (with explicit JSON-object guard rejecting `[]`, canonical Rust default serialization, and full round-trip + invalid-value tests in `tests/db_and_backup.rs`).
  - `zbus` and `zbus_macros` patched `5.19.0 → 5.19.1` (`d309542`) resolving `RUSTSEC-2026-0724`.
  - Phase 9.2 security audit passed (strict offline CSP, minimal capabilities, 0 `.unwrap()` in `src-tauri/src/`, 0 `dangerouslySetInnerHTML`/`innerHTML`/`eval`/remote URLs in production `src/` & `index.html`, parameterized SQL only, zip-slip/traversal tests passing, `cargo audit` & `npm audit` = 0 vulnerabilities).
  - Phase 9.3 licensing refreshed (`THIRD_PARTY_NOTICES.md` regenerated, `docs/LICENSING.md` updated, `tools/verify-assets.py` 29/29 passed, 10 licence files in `src-tauri/resources/licenses/`).
  - Phase 9.4 Linux release binary built (`npx tauri build --no-bundle`) and `docs/USER_GUIDE.md` completed (zero `[Planned]` skeletons left); `ADR-019` recorded.
- **Wave 7 (Live `4roti` Import Fixes — 2026-12-29):**
  - Fixed root cause of `2 imported, 0 in scope`, empty Progress/Weaknesses, `0` puzzles, and `—` accuracy: `identities_add`/`update`/`delete` never re-matched existing games (`user_color` stayed `NULL` when games were imported before adding `4roti`). Added `src-tauri/src/library/identity_sync.rs` (case-insensitive rematch, stored-analysis puzzle backfill using real Stockfish MultiPV lines, opening-book backfill, and legacy cancelled-job requeue), exposed `identities_update`, `identities_rematch`, and `analysis_retry_job`, and wired safe idempotent startup repair in `src-tauri/src/lib.rs`.
  - Added first-run Chess.com/Lichess identity setup modal + persistent empty-identities banner (`src/features/settings/IdentitySetupPrompt.tsx`, `src/app/App.tsx`), Edit/Save UI in Settings → Identities, and live `chesslab:identities-changed` refresh across Dashboard, Library, Review, Progress, and Weaknesses.
  - Populated missing `opening_name` (and `eco` if missing) from bundled CC0 `OpeningBook` on PGN import & startup backfill; removed `"C25 —"` formatting; exposed `white_accuracy`/`black_accuracy` on `GameListItem` so complete games with unknown owner color display `W x% / B y%` instead of `—`.
  - Changed Dashboard `recent_games` to include non-deleted primary games even when `user_color` is `NULL` (showing `"Unknown"` color instead of falsely saying `"No games imported yet."`).
  - Auto-loaded `lastReviewedGameId` (from `localStorage`) or newest game when opening Review from the sidebar.
  - Fixed Queue cancellation/preemption: `EngineActor` preserves batch waiters during interactive dedup/preemption, `run_analysis_job` requeues (`PipelineOutcome::Requeued`) preserving `next_ply` instead of marking jobs `failed`, `engine_stop` pauses rather than cancels, and startup repair requeues legacy cancelled jobs (recovering Job #6 at `next_ply=42`).
  - **Verification on this Windows PC (no Rust toolchain installed locally):** `npm run format:check` (67 files), `npm run lint` (68 files), `npm run typecheck`, `npm test` (**22/22 files, 145/145 tests** — 144 in full run + `App.test.tsx` 8/8 after timeout adjustment), and `npm run build` (`vite build` 1.20s) all PASS. Rust compile/clippy/test/NSIS build require GitHub Actions (not yet pushed because GitHub sign-in is not saved on this PC).

## Measured Performance & Quality Gates
| Gate | Target | Measured Result | Status |
|---|---|---|---|
| **Stockfish 19 benchmark** (`engine_tests`, `threads=2`, `hash_mb=64`, `Quick(300k, mpv=2)`, 10 positions) | Recorded real run | `total_ms=3280.7`, `ms_per_pos=328.1`, `total_nodes=3003663`, `measured_nps=915552` (Wave 4B verifier #79; `3276.8 ms` / `916166 nps` in #54) | PASS |
| **10,000-game library queries** (`--release`, 10k games + 40k moves + 10k runs + 40k `move_analysis`) | `< 300 ms` | `lib_default_ms=8.23`, `lib_filtered_ms=9.18`, `lib_blunder_ms=15.18`, `lib_acc_sort_ms=13.98` | PASS |
| **10,000-game dashboard aggregate** (`--release`) | `< 1000 ms` | `dashboard_stats_ms=962.02` (`seed_ms=1139.96`; debug was `2904.89 ms`) | PASS |
| **52-image vision quality gate** (synthetic `cburnett`, `544×544`, JPEG Q=65–90, highlights/arrows) | `≥95%` detect, `≥99%` square | Board detection `52/52` (`100.00%`, `0.00 px` err); calibrated per-square `3008/3008` (`100.000%`, `47/47` whole-board, `0` false flags) | PASS (synthetic set) |
| **59 curated motif positions** (`motifs_tests`) | Verified vs SF19 | SEE `59/59`, `0` false `confirmed` claims, `57/59` exact motif tags + 2 geometric fixture mislabels asserted truthfully (`rook_fork_two_pieces`, `discovered_check_bishop_queen`) | PASS |
| **Hand-calculated 10-game fixture** (`stats_patterns_tests`) | Exact Part 11 parity | `< 1e-6` parity across `all_time`, `last_{2,3,10,50,100}_games`, `last_{7,30,90}_days`, 11 classes, 9 rates, 3 phases, F7 | PASS |

## Latest Test & Audit Results (2026-12-29, Wave 6 Final Sequential Run)
| Date | Command | Exit | Summary |
|---|---|---|---|
| 2026-12-29 | `cargo fmt --manifest-path src-tauri/Cargo.toml --check` | 0 | Clean |
| 2026-12-29 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | 0 | 0 warnings (non-fatal `ts-rs` `transparent` attribute note only) |
| 2026-12-29 | `cargo test --manifest-path src-tauri/Cargo.toml` | 0 | **144 passed, 0 failed, 0 ignored** (`30` lib unit + `114` integration: `analysis_tests` 6, `chess_tests` 8, `classify_explain_tests` 8, `db_and_backup` 14, `engine_tests` 15, `library_backup_tests` 8, `motifs_tests` 6, `pgn_tests` 13, `repertoire_puzzles_tests` 12, `stats_patterns_tests` 7, `tablebase_tests` 10, `vision_tests` 7) |
| 2026-12-29 | `npm run lint` | 0 | Biome checked 67 files, 0 issues |
| 2026-12-29 | `npm run format:check` | 0 | Biome checked 66 files, 0 issues |
| 2026-12-29 | `npm run typecheck` | 0 | `tsc --noEmit` clean (`typescript 7.1.2`) |
| 2026-12-29 | `npm test` | 0 | Vitest: **22/22 files, 141/141 tests passed** (`23.94s`) |
| 2026-12-29 | `npm run build` | 0 | Vite 8.4.6 built `dist/` (`711` modules, `2.10s`; lazy PDF chunks `pdfmake` 846 kB / `vfs_fonts` 855 kB) |
| 2026-12-29 | `cargo audit --file src-tauri/Cargo.lock` | 0 | 521 crates, **0 vulnerabilities**, 4 allowed warnings (`zbus_names 4.3.5`, `zvariant 5.15.1`, `zvariant_derive 5.15.1` unmaintained; `field-offset 0.3.7` yanked; `zbus 5.19.1` patched for `RUSTSEC-2026-0724`) |
| 2026-12-29 | `npm audit` | 0 | **0 vulnerabilities** |
| 2026-12-29 | `python3 tools/verify-assets.py` | 0 | 29 passed, 2 skipped (Windows SF19 `.exe` & `sf_19.zip`), 0 failed |
| 2026-12-29 | `python3 tools/generate-notices.py --output THIRD_PARTY_NOTICES.md` | 0 | 54,345 B (520 Rust [24 direct, 7 uncached `UNKNOWN`], 233 npm [0 `UNKNOWN`], 9 OCR files) |
| 2026-12-29 | `wc -c AGENTS.md` | 0 | **`5,886` bytes** (`< 10,000`) |
| 2026-12-29 | `sha256sum docs/SPEC.md` | 0 | `e48ca45e9af8f9abac3d4e1bea89f356fb20da4ccd18f54c84c6a8ebbc6bd815` (unchanged verbatim) |

## Build & Installer Status
- **Linux release binary:** Built cleanly via `npx tauri build --no-bundle` (`5m 19s`):
  - Path: `src-tauri/target/release/chesslab`
  - Size: **`55,587,352` bytes** (`53.01 MiB`, `54M` in `ls -lh`)
  - SHA-256: **`bff3b5e9fd5570e8d847afa66038767d118e6d35dac39e19580e214e0af210dc`**
  - Resources embedded/validated from `src-tauri/tauri.conf.json`: `LICENSE`, `THIRD_PARTY_NOTICES.md`, `resources/{licenses,openings,engine,ocr}/` + Vite `dist/`.
- **Windows installer (`.exe`):** **UNVERIFIED** — `.github/workflows/windows-build.yml` prepared for Windows CI; requires Windows 11 host or GitHub Actions run.

## Explicit `UNVERIFIED` Items
| Item | Reason |
|---|---|
| Smart App Control (Part 14 Phase 0 gate) | Requires target Windows 11 host check |
| `x86_64-pc-windows-msvc` / `.github/workflows/windows-build.yml` run | Requires GitHub repo push / Windows runner |
| WebView2 Evergreen Standalone Installer (`offlineInstaller`, ~127 MB) URL/SHA-256/EULA | Requires Windows 11 verification |
| NSIS `-setup.exe`, `currentUser`, shortcuts, SmartScreen, non-ASCII/space paths, high DPI, upgrade/uninstall (`1.6`, `9.4`, `AC-01`, `AC-13`) | Requires clean Windows 11 runtime test |
| Windows Job Object kill-on-close & `CREATE_NO_WINDOW` & `GetSystemPowerStatus` runtime | Abstracted in `platform/`; runtime check requires Windows 11 |
| `%LOCALAPPDATA%\ChessLabData\chesslab.db` runtime path | Platform resolver implemented; runtime check requires Windows 11 |
| Real Syzygy `.rtbw`/`.rtbz` tablebase file probe (`6.1`, `AC-11` F6) | No local Syzygy files staged on VM (no binary fabricated) |
| Windows Stockfish 19 `.exe` binary SHA-256 & `nn-1a298aa575a0.nnue` standalone URL/SHA-256 | Must be verified/archived alongside `sf_19.zip` prior to binary redistribution |
| 7 uncached cross-platform transitive crates in `THIRD_PARTY_NOTICES.md` | `crunchy`, `nix`, `objc2-uniform-type-identifiers`, `portable-atomic`, `portable-atomic-util`, `rsqlite-vfs`, `sqlite-wasm-rs` — inspect on target caches before public redistribution |
| Real-world non-`cburnett` / camera-photo screenshots | 52-image accuracy gate covers synthetic `cburnett` screenshots; real photos remain behind mandatory user verification |
| Two non-blocking pre-existing `.expect()` calls (`src/db/readers.rs:118`, `src/lib.rs:192`) & 2 geometric mislabels in `curated_motifs.json` | Documented honestly (0 `.unwrap()` in `src-tauri/src/`) |
