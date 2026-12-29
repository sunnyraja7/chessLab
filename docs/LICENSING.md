# CHESSLAB Licensing & Redistribution Guide (`docs/LICENSING.md`)

CHESSLAB is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**. See `LICENSE` for the full text (`sha256: 3972dc9744f6495b1d11352414392560953b891120b1071a303067d0f963700e`).

## Private Use vs Distribution
- **Private personal use** carries no distribution obligations.
- **Before giving an installer or binary to anyone**, you MUST:
  1. Include `LICENSE`, `THIRD_PARTY_NOTICES.md`, and all upstream licence texts (`src-tauri/resources/licenses/` — bundled into `licenses/` by `src-tauri/tauri.conf.json`).
  2. Provide the **complete corresponding source** of CHESSLAB (exact tagged commit + build instructions).
  3. Provide the **exact Stockfish `sf_19` source archive** (`sf_19.zip`, which does **not** include the NNUE weights) **plus** the exact embedded **`nn-1a298aa575a0.nnue`** network file (so recipients can rebuild an equivalent Stockfish 19 binary), `Copying.txt`, `AUTHORS`, and build instructions alongside the installer (noting Stockfish's README references Lc0 training data under ODbL).
  4. Ship the in-app **Settings → About → Licences** view (implemented in Phase 1.1 and backed by `app_get_licences`).
  5. Regenerate `THIRD_PARTY_NOTICES.md` from `Cargo.lock` and `package-lock.json` via `python3 tools/generate-notices.py --output THIRD_PARTY_NOTICES.md` and manually review flagged entries (including cross-platform uncached crates below).

## Component Licence Matrix (audited 2026-12-29)

| Component | Version / Source | SPDX / Licence | GPL-3.0-or-later Status | Notes |
|---|---|---|---|---|
| CHESSLAB | `0.1.0` | `GPL-3.0-or-later` | — | Project root `LICENSE` |
| Stockfish | `sf_19` (2026-09-05) | `GPL-3.0-or-later` | Compatible | Embedded single net `nn-1a298aa575a0.nnue`; source zip excludes NNUE; README notes Lc0 ODbL training data; staged binary gitignored |
| `shakmaty`, `pgn-reader`, `shakmaty-syzygy` | `0.30.3` / `0.29.2` / `0.28.1` | `GPL-3.0-or-later` | Compatible | Implemented (Phases 1.3, 1.4, 6.1) |
| `@lichess-org/chessground` | `10.5.0` | `GPL-3.0-or-later` | Compatible | Scoped package; implemented (Phase 1.3) |
| `chess.js` | `1.4.0` | `BSD-2-Clause` | Compatible | Implemented (UI helpers only; bundles its own `.d.ts`) |
| `tauri`, `tauri-build`, `tauri-plugin-single-instance`, `tauri-plugin-dialog` | `2.13.1` / `2.8.1` / `2.5.5` / `2.9.0` | `Apache-2.0 OR MIT` | Compatible | `http`/`updater`/`fs` plugins NOT registered or granted capabilities (`tauri-plugin-fs 2.8.0` is transitive only via `tauri-plugin-dialog`) |
| `react`, `react-dom`, `vite`, `@vitejs/plugin-react`, `vitest`, `@testing-library/react`, `jsdom` | see `package-lock.json` | `MIT` | Compatible | Frontend runtime & test toolchain |
| `typescript` | `7.1.2` | `Apache-2.0` | Compatible | Dev tool |
| `@biomejs/biome` | `2.6.12` | `MIT OR Apache-2.0` | Compatible | Dev tool |
| `rusqlite` | `0.43.0` (`bundled`, `backup`) | `MIT` | Compatible | Bundled SQLite = Public Domain |
| `rusqlite_migration` | `2.9.0` | `Apache-2.0` | Compatible | Database migrations |
| `tokio`, `serde`, `serde_json`, `sha2`, `uuid`, `thiserror`, `anyhow`, `zip`, `ts-rs`, `proptest`, `windows-sys`, `libc` | see `src-tauri/Cargo.toml` | `MIT` / `Apache-2.0` | Compatible | Exact-pinned; `imageproc = 0.27.0` removed in Wave 5 (unused) |
| `encoding_rs` | `0.8.44` | `(Apache-2.0 OR MIT) AND BSD-3-Clause` | Compatible | Windows-1252 / encoding fallback |
| `recharts` + `react-is` | `3.11.3` / `19.3.1` | `MIT` | Compatible | Local charts (Phase 3.4 / 4.3) |
| `image`, `tract-onnx` | `0.25.10` / `0.23.12` | `MIT OR Apache-2.0` | Compatible | Minimal features (`png`, `jpeg`, `webp`; no `imageproc`) |
| `tesseract.js`, `tesseract.js-core`, `tessdata_fast` | `7.0.0` / `7.0.0` / `87416418` | `Apache-2.0` | Compatible | Staged locally in `public/ocr/` and `src-tauri/resources/ocr/`; `tesseract-worker.min.js.LICENSE.txt` and `tesseract-Apache-2.0.txt` bundled |
| `pdfmake` + `@types/pdfmake` | `0.3.16` / `0.3.6` | `MIT` (bundled Roboto v3.016 = `OFL-1.1`) | Compatible | `src-tauri/resources/licenses/roboto-OFL-1.1.txt` bundled (`npm` tarball omits `OFL.txt`) |
| `cburnett` piece SVGs (Colin M.L. Burnett) | Wikimedia Commons (12/12 verified) | `{{self|GFDL|migration=relicense|BSD|GPL}}` (`CC BY-SA 3.0`) | Compatible | Elected GPL/BSD with attribution (`cburnett-ATTRIBUTION.md`); **never pulled from `lichess-org/lila`** (`AGPL-3.0-or-later`) |
| `lichess-org/chess-openings` | commit `48a8c0e7` | `CC0-1.0` | Compatible | Public domain dedication (`chess-openings-CC0.txt`) |
| Bundled UI fonts (Inter, JetBrains Mono) | `@fontsource/*@6.0.0` | `OFL-1.1` | Compatible | `inter-OFL-1.1.txt` & `jetbrains-mono-OFL-1.1.txt` bundled |
| WebView2 Evergreen Standalone Installer | Microsoft | Proprietary (Microsoft redistribution terms) | Mere aggregation (GPLv3 §5) | Unmodified independent installer; **exact URL/SHA-256/EULA `UNVERIFIED` until Windows 11 / CI build (Phase 1.6 / 9.4)** |
| Dev-time Python fixtures/scripts | `tools/` | Project GPL-3.0-or-later | Compatible | Synthetic fixtures built from verified Wikimedia `cburnett` SVGs; no Chess.com or `CC BY-NC` assets |

## Bundled Licence Files (`src-tauri/resources/licenses/`)
All 10 files are verified on disk and bundled into `licenses/` by `src-tauri/tauri.conf.json` alongside `LICENSE.txt` and `THIRD_PARTY_NOTICES.md`:
- `GPL-3.0.txt`
- `stockfish-Copying.txt`, `stockfish-AUTHORS`
- `cburnett-ATTRIBUTION.md`
- `chess-openings-CC0.txt`
- `tesseract-Apache-2.0.txt`, `tesseract-worker.min.js.LICENSE.txt`
- `inter-OFL-1.1.txt`, `jetbrains-mono-OFL-1.1.txt`, `roboto-OFL-1.1.txt`

## `THIRD_PARTY_NOTICES.md` Audit Summary & 7 Uncached Transitive Crates (2026-12-29)
Regenerated via `python3 tools/generate-notices.py --output THIRD_PARTY_NOTICES.md`:
- **Rust crates:** 520 locked crates (24 direct, 0 missing licence for cached Linux targets, **7 `UNKNOWN (not in local cargo cache)`** cross-platform/optional transitive crates not downloaded into the Ubuntu x86_64 Cargo cache):
  1. `crunchy 0.2.4`
  2. `nix 0.32.0`
  3. `objc2-uniform-type-identifiers 0.3.2`
  4. `portable-atomic 1.15.0`
  5. `portable-atomic-util 0.2.8`
  6. `rsqlite-vfs 0.2.0`
  7. `sqlite-wasm-rs 0.6.3`
  - **Before public release redistribution**, fetch/inspect these 7 crates on their target toolchains (or via `cargo metadata` / `cargo-deny`) and replace the `UNKNOWN` placeholders in `THIRD_PARTY_NOTICES.md`.
- **npm packages:** 233 resolved packages, **0 `UNKNOWN`**, **0 flagged**.
- **Public OCR files:** 9 verified local files in `public/ocr/`.
- **Security advisories:** `zbus` patched `5.19.0` → `5.19.1` (`RUSTSEC-2026-0724` resolved; `cargo audit` exit `0`, 0 vulnerabilities, 4 allowed warnings: `zbus_names 4.3.5`, `zvariant 5.15.1`, `zvariant_derive 5.15.1` unmaintained on Linux D-Bus, plus `field-offset 0.3.7` yanked transitive crate). `npm audit`: 0 vulnerabilities.

## Unverified Items Pending Public Release / Windows 11
- `nn-1a298aa575a0.nnue` standalone download URL and full 64-hex SHA-256 (must be archived alongside `sf_19.zip` before redistributing binaries).
- Windows Stockfish 19 extracted `.exe` size and SHA-256 (verified during Windows CI build).
- WebView2 Evergreen Standalone Installer exact URL, version, SHA-256, verbatim EULA, and `WebView2Loader` SDK licence (verify on Windows 11 in Phase 1.6 / 9.4).
- Exact licence texts of the 7 uncached transitive crates listed above (run audit after populating target caches / `cargo-deny`).
