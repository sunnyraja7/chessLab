# Third-Party Notices

CHESSLAB is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**.

> **Status (Phase 1.1):** Notices updated for Phase 1.1 desktop shell dependencies and bundled UI fonts. Complete transitive crate and npm licence inventories **MUST be regenerated from `src-tauri/Cargo.lock` and `package-lock.json`** before any release build (Phase 9.3). Do not ship an installer until all `PENDING`/`UNVERIFIED` entries below are resolved.

## 1. Bundled Non-Package Assets & Binaries
- **Stockfish 19 (`sf_19`)** — `GPL-3.0-or-later` (source README notes Lc0 training data under ODbL).
  - Website: https://stockfishchess.org/blog/2026/stockfish-19/
  - Release: https://github.com/official-stockfish/Stockfish/releases/tag/sf_19
  - Embedded NNUE: `nn-1a298aa575a0.nnue` (standalone URL/SHA-256: `UNVERIFIED` — see `src-tauri/resources/engine/manifest.json` when staged).
  - Source archive: `sf_19.zip` (`373,314` B, SHA-256 `024a509d7af387218bd59c559473a71a1d6b411885010543891495119a671119`; excludes NNUE; distribute alongside exact NNUE and build instructions).
- **`cburnett` Chess Piece SVGs (12/12)** — Author: Colin M.L. Burnett (`Cburnett`).
  - Sourced directly from Wikimedia Commons (`File:Chess_{k,q,r,b,n,p}{l,d}t45.svg`, NOT `lichess-org/lila`).
  - Wikitext multi-licence: `{{self|GFDL|migration=relicense|BSD|GPL}}` (API `CC BY-SA 3.0`). CHESSLAB elects GPL/BSD with attribution. Full per-file SHA-256s archived in staging `cburnett/ATTRIBUTION.md` (copy into `src-tauri/resources/licenses/` when pieces bundle in Phase 1.3).
- **`lichess-org/chess-openings`** — `CC0-1.0` (Public Domain Dedication; `COPYING.txt` SHA-256 `a2010f343487d3f7618affe54f789f5487602331c0a8d03f49e9a7c547cf0499`).
  - Source: https://github.com/lichess-org/chess-openings
  - Pinned commit: `48a8c0e733facfdc9a3723fe882e51ec28014074` (`2026-11-20`, TSVs `a.tsv`–`e.tsv`, `3,870` lines).
- **Tesseract English Training Data (`tessdata_fast` `eng.traineddata`)** — `Apache-2.0` (`LICENSE` SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`).
  - Source: https://github.com/tesseract-ocr/tessdata_fast
  - Pinned commit: `87416418657359cb625c412a48b6e1d6d41c29bd` (`eng.traineddata`, `4,113,088` B, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`; Phase 7.4 bundling).
- **Bundled Offline Fonts (`OFL-1.1`)**:
  - **Inter** (`@fontsource/inter@6.0.0`, `OFL-1.1`, licence bundled at `src-tauri/resources/licenses/inter-OFL-1.1.txt`, SHA-256 `5b9321a4298cfeb6b34354164a1c3afc3db114569984c502b9b35d988fd58c57`). Files in `src/styles/fonts/`: `inter-latin-{400,500,600,700}-normal.woff2`, `inter-latin-ext-{400,600,700}-normal.woff2` (`500` latin-ext not staged).
  - **JetBrains Mono** (`@fontsource/jetbrains-mono@6.0.0`, `OFL-1.1`, licence bundled at `src-tauri/resources/licenses/jetbrains-mono-OFL-1.1.txt`, SHA-256 `b2fe5e8987594e9ffd1d2ca52a2f5d73eb8335243893c5d6254b5ad69269591d`). Files in `src/styles/fonts/`: `jetbrains-mono-latin-{400,500,700}-normal.woff2`, `jetbrains-mono-latin-ext-400-normal.woff2` (`500`/`700` latin-ext not staged).
  - **Roboto v3.016** (bundled via `pdfmake@0.3.16`, `OFL-1.1`, Copyright 2011 The Roboto Project Authors, https://github.com/googlefonts/roboto-classic; `OFL.txt` SHA-256 `061402327a96aadb0bfb694a960ed289ecd38d383e396243831ab81feb109c41` — bundle separately in Phase 8.1 since `pdfmake` tarball omits it).
- **Microsoft Edge WebView2 Evergreen Standalone Installer** — Proprietary Microsoft redistribution terms (bundled unmodified in Windows NSIS installer via GPLv3 §5 mere aggregation, Phase 1.6). Version, SHA-256, and verbatim EULA: `UNVERIFIED`.

## 2. Direct Rust Dependencies (Phase 0.3–1.1)
- `tauri` (`2.13.1`) — `Apache-2.0 OR MIT`
- `tauri-build` (`2.8.1`) — `Apache-2.0 OR MIT`
- `tauri-plugin-single-instance` (`2.5.5`) — `Apache-2.0 OR MIT`
- `serde` (`1.0.230`) — `MIT OR Apache-2.0`
- `serde_json` (`1.0.157`) — `MIT OR Apache-2.0`
- `ts-rs` (`12.0.1`) — `MIT`
- `thiserror` (`2.0.24`) — `MIT OR Apache-2.0`
- `anyhow` (`1.0.105`) — `MIT OR Apache-2.0`
- `tokio` (`1.55.0`) — `MIT`
- `windows-sys` (`0.101.0`, `[target.'cfg(windows)'.dependencies]`) — `MIT OR Apache-2.0`
- `libc` (`0.2.192`, `[target.'cfg(unix)'.dependencies]`) — `MIT OR Apache-2.0`
- *Notable Linux transitive dependency (via `tauri-plugin-single-instance`):* `zbus` (`5.19.0`) — `MIT` (`cargo audit` reports 3 allowed unmaintained warnings on Linux-only transitive crates `zvariant 5.15.1` [`RUSTSEC-2026-0370`], `zbus_names 4.3.5` [`RUSTSEC-2026-0371`], `zvariant_derive 5.15.1` [`RUSTSEC-2026-0372`]; no fixed upgrade available, 0 vulnerabilities).
- *(Complete transitive crates: `TO BE REGENERATED` from `src-tauri/Cargo.lock`.)*

## 3. Direct npm Dependencies (Phase 0.3–1.1)
- `react`, `react-dom` (`19.3.1`) — `MIT`
- `@tauri-apps/api` (`2.13.0`), `@tauri-apps/cli` (`2.13.1`) — `Apache-2.0 OR MIT`
- `vite` (`8.4.6`), `@vitejs/plugin-react` (`6.4.0`), `vitest` (`5.1.2`), `@testing-library/react` (`16.3.3`), `jsdom` (`31.3.0`) — `MIT`
- `typescript` (`7.1.2`) — `Apache-2.0`
- `@biomejs/biome` (`2.6.12`) — `MIT OR Apache-2.0`
- `@types/react` (`19.3.4`), `@types/react-dom` (`19.3.0`) — `MIT`
- *(Transitive npm packages: `TO BE REGENERATED` from `package-lock.json`.)*
