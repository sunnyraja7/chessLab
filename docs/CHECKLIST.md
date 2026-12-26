# CHESSLAB Checklist (`docs/CHECKLIST.md`)

Tracks Part 17.3 roadmap tasks, Part 18 acceptance criteria, and Part 19 requirement traceability. Check an item `[x]` **only** when implemented, tested, and verified with command output (Hard Rules 3 & 10).

---

## 1. Roadmap Tasks (Part 17.3)

> Note (`ADR-010`): Phase 0 has no installer build. Minimal NSIS installer begins in **Phase 1.6** and is rebuilt/smoke-tested at every phase end from Phase 1 onward.

### Phase 0 – Preparation
- [x] `0.1` Check tools and Smart App Control *(Linux VM tools checked & installed; repo initialized & verbatim `docs/SPEC.md` saved. **Smart App Control on target Windows 11 PC remains `UNVERIFIED` — owner must check on Windows 11 before release**.)*
- [x] `0.2` Verify versions and licences; write decision records *(`docs/DECISIONS.md` `ADR-001`–`ADR-014`, `docs/LICENSING.md`, `THIRD_PARTY_NOTICES.md`, `LICENSE` GPL-3.0, staged verified assets in `/tmp/chesslab-assets/`)*
- [x] `0.3` Scaffold, lint, format, test commands, project documents *(`AGENTS.md` < 10,000 B, `docs/CHECKLIST.md`, `docs/METRICS.md`, `docs/ARCHITECTURE.md`, `docs/USER_GUIDE.md`, minimal Tauri 2.13 / React 19 scaffold, `.github/workflows/windows-build.yml`, all Linux lint/format/typecheck/test/build/audit checks passing)*

### Phase 1 – Foundation
- [x] `1.1` Desktop shell, navigation, error model *(Typed `ErrorCode`/`AppError`, `platform/` OS abstraction, rotating redacted `AppLogger`, `tauri-plugin-single-instance` registered first, `app_info`/`app_health`/`app_platform_info`/`app_get_licences`, `ts-rs 12.0.1` bindings + drift check, bundled Inter/JetBrains Mono OFL-1.1 fonts, 12 lazy-loaded SPEC Part 9 screens with honest empty states, dark/light theme, `ShortcutProvider`, `ErrorBoundary`, `StatusBar`, `Settings` diagnostics & About → Licences. Windows 11 runtime items remain `UNVERIFIED`.)*
- [x] `1.2` Database, migrations, basic backup *(Migration `0001_initial.sql`: 21 tables, 10 indexes, `ADR-013` cols/CHECKs; bounded single-writer thread + 4-slot read-only pool with per-connection `foreign_keys=ON`/`busy_timeout=5000` and verified `WAL` + `synchronous=FULL`; read-only `user_version` downgrade guard re-checked before WAL mutation + `quick_check`; verified pre-migration backup + rollback; single-tx startup recovery; online backup API + `DELETE` journal + `integrity_check` + `foreign_key_check` + SHA-256 + atomic rename + auto-prune 5 + 14d/25g reminders + traversal/symlink rejection; allowlisted settings + theme persistence; `DbRecoveryScreen`; 20 `ts-rs` bindings. Verified 2026-12-26: 40 Rust tests + 22 Vitest tests + `fmt`/`clippy`/`lint`/`format:check`/`typecheck`/`build`/audits exit 0.)*
- [ ] `1.3` Chess core and board, position explorer, FEN and manual setup
- [ ] `1.4` PGN import with duplicates and identity setup
- [ ] `1.5` Engine actor with fake-engine tests, then real Stockfish, benchmark
- [ ] `1.6` Minimal installer
- [ ] *Phase 1 Exit:* Import a real Chess.com PGN, replay it, see live Stockfish lines, restart, data is there.

### Phase 2 – Analysis
- [ ] `2.1` Queue with pause, resume, batch, recovery
- [ ] `2.2` Cache and runs
- [ ] `2.3` Perspective, loss, classification, accuracy
- [ ] `2.4` Review screen, alternatives, replay
- [ ] `2.5` SEE and core motifs
- [ ] `2.6` Explanations
- [ ] *Phase 2 Exit:* A full game is reviewed correctly, survives closing mid-analysis.

### Phase 3 – Library and dashboard
- [ ] `3.1` Search, filters, bulk actions, recycle bin, export
- [ ] `3.2` Full backup and restore
- [ ] `3.3` Dashboard
- [ ] `3.4` Charts, opening statistics
- [ ] `3.5` Notes, bookmarks, saved variations

### Phase 4 – Repertoire and patterns
- [ ] `4.1` Repertoire (F1)
- [ ] `4.2` Pattern detector (F2)
- [ ] `4.3` Swing graph (F4) and material chart

### Phase 5 – Training
- [ ] `5.1` Puzzle generation (F3)
- [ ] `5.2` Solver and spaced repetition
- [ ] `5.3` Training statistics and activity log

### Phase 6 – Endgames, time, deeper tactics
- [ ] `6.1` Syzygy (F6)
- [ ] `6.2` Time trouble (F7)
- [ ] `6.3` Game phases and progress report (F5)
- [ ] `6.4` Remaining advanced motifs

### Phase 7 – Screenshots
- [ ] `7.1` Board detection and verification screen
- [ ] `7.2` Template recognition and calibration
- [ ] `7.3` Classifier
- [ ] `7.4` OCR
- [ ] `7.5` Multi-screenshot reconstruction

### Phase 8 – Extras
- [ ] `8.1` PDF reports
- [ ] `8.2` Game comparison and opponent analysis
- [ ] `8.3` Journal, bookmarks study view, training calendar

### Phase 9 – Release
- [ ] `9.1` Performance with 10,000 games
- [ ] `9.2` Security review
- [ ] `9.3` Licensing audit
- [ ] `9.4` Final installer, clean-machine and offline tests, user guide

---

## 2. Acceptance Criteria (Part 18)

- [ ] `AC-01` Installs on Windows 11 without developer tools or internet; shortcuts and uninstaller work.
- [ ] `AC-02` All core features work with networking disabled; the app makes no network requests.
- [ ] `AC-03` A multi-game Chess.com and Lichess PGN imports with a correct summary; duplicates are not doubled; bad games do not stop good ones.
- [ ] `AC-04` Every legal chess rule in 17.2 passes.
- [ ] `AC-05` Real Stockfish analyses with all four profiles; UI stays responsive; cancel, pause, resume and crash recovery work.
- [ ] `AC-06` White/Black perspective tests pass; no move's class depends on the colour of an otherwise mirrored position beyond engine noise.
- [ ] `AC-07` Every move has class, best move, evaluations, loss, alternatives and depth; every significant mistake has a seven-part explanation or an honest limitation.
- [ ] `AC-08` Board supports all of 3.6 and never alters the original PGN.
- [ ] `AC-09` Library handles search, filter, sort, delete, export, backup and restore.
- [ ] `AC-10` Dashboard shows only real data with correct empty states; numbers match the hand-calculated fixture.
- [ ] `AC-11` F1–F7 each pass their tests and meet their data thresholds.
- [ ] `AC-12` Screenshot import never saves without confirmation and never invents moves; measured accuracy is documented.
- [ ] `AC-13` Upgrade and uninstall/reinstall keep all games, analysis, puzzles and notes.
- [ ] `AC-14` Licences and notices are complete.
- [ ] `AC-15` Documentation is current, and a new session can continue from it.

---

## 3. Requirement Traceability (Part 19)

| Requirement | Section | Test Name(s) | Status |
|---|---|---|---|
| Vision and 14 principles | 1, 12, 14 | *(Phase 9 offline & clean-machine checks)* | Pending |
| Architecture evaluation and justification | 2 | `docs/DECISIONS.md` (`ADR-001`–`ADR-016`) | Done (Phase 0.2 / 1.1 / 1.2) |
| Dashboard / PGN / screenshots / manual input | 3.2 / 3.3 / 8 / 3.4 | *(Phases 1.3, 1.4, 3.3, 7)* | Pending |
| Stockfish and analysis settings | 4 | *(Phase 1.5 engine actor + SF19 tests)* | Pending |
| Review, classification, detection | 5 | *(Phase 2.3–2.5, 6.4 tests)* | Pending |
| Analysis board | 3.6 | *(Phase 1.3 board + differential tests)* | Pending |
| Explanations | 5.8 | *(Phase 2.6 snapshot tests)* | Pending |
| Game library | 3.7, 6 | `tests/db_and_backup.rs` (schema/recovery/pragmas/concurrency/settings); *(Phases 3.1, 9.1)* | Phase 1.2 DB foundation done |
| F1–F7 | 3.8 | *(Phases 4.1, 4.2, 4.3, 5.1, 6.1–6.3)* | Pending |
| Supplementary A–M | 3.9 | *(Phases 1.3, 2.1, 2.4, 3.5, 4.3, 8)* | Pending |
| Game phases | 7 | *(Phase 6.3 phase tests)* | Pending |
| Statistics correctness | 11 | *(Phase 3.3 hand-calculated 10-game fixture)* | Pending |
| Offline | 12 | *(Phase 9.4 offline + no-connection test)* | Pending |
| Installation and updates | 14 | *(Phase 1.6, 9.4 Windows 11 tests)* | Pending (`UNVERIFIED` on Linux) |
| Backup and recovery | 15.2 | `tests/db_and_backup.rs` (backup/verify/prune/reminder/traversal/corrupt/downgrade/rollback), `App.test.tsx`, `SettingsScreen.test.tsx`; *(Phase 3.2 restore wizard)* | Phase 1.2 basic backup & guard done |
| Security and licensing | 15 | `cargo audit`, `npm audit`, `app_get_licences_embeds_non_empty_texts`, `SettingsScreen.test.tsx`, `backup_filename_rejects_traversal_and_separators`, Phase 9.2–9.3 | Phase 1.2: 0 vulns (3 allowed unmaintained Linux transitive `zbus` warnings) |
| Performance | 13 | *(Phase 9.1 10k-game benchmark)* | Pending |
| Error handling | 16 | `error::tests::*`, `tests/db_and_backup.rs` (SQLite error mapping), `ErrorBoundary.test.tsx`, `SettingsScreen.test.tsx`, `App.test.tsx` | Done (Phase 1.1 / 1.2) |
| Testing | 17.1–17.2 | 40 Rust tests (27 lib + 13 `db_and_backup.rs`) + 22 Vitest tests (`App.test.tsx`, `ErrorBoundary.test.tsx`, `ipc.test.ts`, `shortcuts.test.tsx`, `SettingsScreen.test.tsx`) | Phase 1.2 pass (2026-12-26) |
| Roadmap | 17.3 | Section 1 above | Phase 1.2 Complete |
| Antigravity workflow and documents | 0 | `wc -c AGENTS.md`, `sha256sum docs/SPEC.md` | Done (Phase 0.3) |
| Acceptance criteria | 18 | Section 2 above | Pending |
