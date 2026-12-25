# CHESSLAB Licensing & Redistribution Guide (`docs/LICENSING.md`)

CHESSLAB is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See `LICENSE` for the full text.

## Private Use vs Distribution
- **Private personal use** carries no distribution obligations.
- **Before giving an installer or binary to anyone**, you MUST:
  1. Include `LICENSE`, `THIRD_PARTY_NOTICES.md`, and all upstream licence texts (`src-tauri/resources/licenses/`).
  2. Provide the **complete corresponding source** of CHESSLAB (exact tagged commit + build instructions).
  3. Provide the **exact Stockfish `sf_19` source archive** (`sf_19.zip`, which does **not** include the NNUE weights) **plus** the exact embedded **`nn-1a298aa575a0.nnue`** network file, `Copying.txt`, `AUTHORS`, and build instructions alongside the installer (noting Stockfish's README references Lc0 training data under ODbL).
  4. Ship the in-app **About → Licences** view (implemented before release, Phase 9.3).
  5. Regenerate `THIRD_PARTY_NOTICES.md` from `Cargo.lock` and `package-lock.json` (e.g., via `cargo-deny` / npm licence audit) and manually review it.

## Component Licence Matrix (verified 2026-12-25)

| Component | Version / Source | SPDX / Licence | GPL-3.0-or-later Status | Notes |
|---|---|---|---|---|
| CHESSLAB | `0.1.0` | `GPL-3.0-or-later` | — | Project root `LICENSE` |
| Stockfish | `sf_19` (2026-09-05) | `GPL-3.0-or-later` | Compatible | Single net `nn-1a298aa575a0.nnue`; source zip excludes NNUE; README notes Lc0 ODbL training data |
| `shakmaty`, `pgn-reader`, `shakmaty-syzygy` | `0.30.3` / `0.29.2` / `0.28.1` | `GPL-3.0-or-later` | Compatible | Planned Phase 1.3 / 1.4 / 6.1 |
| `@lichess-org/chessground` | `10.5.0` | `GPL-3.0-or-later` | Compatible | Scoped package; planned Phase 1.3 |
| `chess.js` | `1.4.0` | `BSD-2-Clause` | Compatible | Planned Phase 1.3 (UI hints only) |
| `tauri`, `tauri-build`, plugins | `2.13.1` / `2.8.1` | `Apache-2.0 OR MIT` | Compatible | `http`/`updater`/`fs` omitted |
| `react`, `react-dom`, `vite`, `@vitejs/plugin-react`, `vitest`, `@testing-library/react`, `jsdom` | see `docs/DECISIONS.md` | `MIT` | Compatible | Phase 0.3 scaffold |
| `typescript` | `7.1.2` | `Apache-2.0` | Compatible | Dev tool |
| `@biomejs/biome` | `2.6.12` | `MIT OR Apache-2.0` | Compatible | Dev tool |
| `rusqlite` | `0.43.0` | `MIT` | Compatible | Planned Phase 1.2 (bundled SQLite = Public Domain) |
| `rusqlite_migration` | `2.9.0` | `Apache-2.0` | Compatible | Planned Phase 1.2 |
| `tokio`, `serde`, `serde_json`, `sha2`, `uuid`, `thiserror`, `anyhow`, `zip`, `ts-rs`, `proptest`, `windows-sys` | see `docs/DECISIONS.md` | `MIT` / `Apache-2.0` | Compatible | Added phase-by-phase |
| `encoding_rs` | `0.8.44` | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | Compatible | Optional Phase 1.4 |
| `recharts` + `react-is` | `3.11.3` / `19.3.1` | `MIT` | Compatible | Planned Phase 3.4 |
| `image`, `imageproc`, `tract-onnx` | `0.25.10` / `0.27.0` / `0.23.12` | `MIT OR Apache-2.0` / `MIT` | Compatible | Planned Phase 7 |
| `tesseract.js`, `tesseract.js-core`, `tessdata_fast` | `7.0.0` / `7.0.0` / `main` | `Apache-2.0` | Compatible | Planned Phase 7.4; ship `LICENSE` |
| `pdfmake` | `0.3.16` | `MIT` (bundled Roboto v3.016 = `OFL-1.1`) | Compatible | Planned Phase 8.1; npm tarball omits `OFL.txt` — bundle `roboto-classic/main/OFL.txt` |
| `cburnett` piece SVGs (Colin M.L. Burnett) | Wikimedia Commons (12/12 verified) | `{{self|GFDL|migration=relicense|BSD|GPL}}` (`CC BY-SA 3.0`) | Compatible | Elect GPL/BSD with attribution; **never pull from `lichess-org/lila`** (`AGPL-3.0-or-later` default) |
| `lichess-org/chess-openings` | `main` (commit pinned on stage) | `CC0-1.0` | Compatible | Public domain dedication; credit provenance |
| Bundled UI fonts (Inter, JetBrains Mono) | `@fontsource/*@6.0.0` | `OFL-1.1` | Compatible | Staged & verified; ship `OFL.txt` / `LICENSE` notices when bundled |
| WebView2 Evergreen Standalone Installer | Microsoft | Proprietary (Microsoft redistribution terms) | Mere aggregation (GPLv3 §5) | Unmodified independent installer; **exact URL/SHA-256/EULA `UNVERIFIED` until Phase 1.6** |
| Dev-time Python CNN training datasets | `tools/` (Phase 7.3) | TBD — freely licensed only | Verify before use | No Chess.com or `CC BY-NC` assets |

## Unverified Items Pending Later Phases
- `nn-1a298aa575a0.nnue` standalone download URL and full 64-hex SHA-256.
- WebView2 Evergreen Standalone Installer exact URL, version, SHA-256, verbatim EULA, and `WebView2Loader` SDK licence (verify on Windows in Phase 1.6).
- Transitive crate/npm dependency licences (`cargo-deny` + npm audit after lockfiles lock each phase).
