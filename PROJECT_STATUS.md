# CHESSLAB Project Status

Last updated: 2026-12-25

## Current Position
- **Phase:** Phase 1 – Foundation — **IN PROGRESS**
- **Task:** `1.1` complete (`0.1`–`0.3` complete)
- **Next exact step:** **Phase 1.2** — Database, migrations, basic backup (`rusqlite 0.43.0` bundled + wrapped `rusqlite_migration 2.9.0`, `sha2 0.11.3`, `uuid 1.30.0`, pre-migration verified backup, `PRAGMA user_version` downgrade guard, `ADR-005`, `ADR-013`).

## Feature Status
- **Completed:**
  - `0.1` Repo initialized at `/home/antigravity/chesslab` (`git init -b main`); `docs/SPEC.md` saved verbatim (`sha256: e48ca45e9af8f9abac3d4e1bea89f356fb20da4ccd18f54c84c6a8ebbc6bd815`); `.gitignore`, `.gitattributes`, Linux VM audit completed.
  - `0.2` `LICENSE` (`GPL-3.0-or-later`, `sha256: 3972dc97...`), `docs/DECISIONS.md` (`ADR-001`–`ADR-014`), `docs/LICENSING.md`, `THIRD_PARTY_NOTICES.md`; assets staged & verified in `/tmp/chesslab-assets/` (Stockfish 19 Linux + `sf_19.zip`, `chess-openings` commit `48a8c0e7`, `tessdata_fast` commit `87416418`, Wikimedia Commons `cburnett` 12/12 SVGs, `OFL-1.1` Inter/JetBrains Mono/Roboto v3.016).
  - `0.3` `AGENTS.md` (`5,042` bytes, `< 10,000`), `docs/CHECKLIST.md`, `docs/METRICS.md` (verbatim Part 11 + appendix), `docs/ARCHITECTURE.md`, `docs/USER_GUIDE.md` skeleton, minimal Part 2.4 Tauri 2.13 / React 19 scaffold (zero Phase 1+ feature code), `src-tauri/resources/engine/manifest.json` (Linux Stockfish staged locally and gitignored), original geometric icons, `.github/workflows/windows-build.yml`, all Linux checks passing.
  - `1.1` Desktop shell, 12-screen lazy navigation (verbatim Part 9 names, honest empty states), typed `ErrorCode`/`AppError` (`src-tauri/src/error/mod.rs`), `platform/` abstraction (`data_dir`, spawn flags, Windows `ChildJob` / Unix `killpg` + `PR_SET_PDEATHSIG`, power status), rotating redacted `AppLogger` (`src-tauri/src/logging/mod.rs`), `tauri-plugin-single-instance =2.5.5` (registered first, sanitized event), IPC commands (`app_info`, `app_health`, `app_platform_info`, `app_get_licences` with `include_str!` + `bundle.resources`), `ts-rs =12.0.1` generated TS bindings (`src/lib/generated/*.ts`) + byte-for-byte drift check, bundled Inter & JetBrains Mono `.woff2` (`OFL-1.1`, zero `data:` URIs or remote URLs), dark/light `ThemeProvider`, `ShortcutProvider`, `ErrorBoundary`, `ScreenStateView`, `StatusBar` (disabled-with-reason controls), `Settings` diagnostics & plain-text **About → Licences**, `AGENTS.md` audit wording polished (`5,051` B), `ADR-015` recorded.
- **In Progress:** None
- **Pending:** `1.2`–`9.4` (see `docs/CHECKLIST.md`).

## Development & Target Environment Audit

| Item | Status | Notes / Evidence |
|---|---|---|
| Dev host OS | AVAILABLE | Ubuntu 24.04.5 LTS (`Linux devbox 6.18.65 x86_64`), 4 vCPUs, 15 GiB RAM, 85 GiB free disk |
| Git, Node, npm, Rust | AVAILABLE | `git 2.56.1`, `node v22.23.5`, `npm 12.2.2`, `rustc/cargo 1.100.0`, `clippy 0.1.100`, `rustfmt 1.11.0-stable` |
| Linux Tauri 2 dev libs | INSTALLED | `webkit2gtk-4.1 2.52.6`, `gtk+-3.0 3.24.41`, `ayatana-appindicator3-0.1 0.5.90`, `librsvg-2.0 2.58.0`, `libsoup-3.0 3.4.4`, `libxdo-dev 1:3.20160805.1-5build1`, `patchelf 0.18.0` |
| `cargo-audit` | INSTALLED | `cargo-audit 0.23.0` (`/opt/cargo/bin/cargo-audit`) |
| Stockfish 19 (Linux dev binary) | STAGED (gitignored) | `src-tauri/resources/engine/stockfish-linux-x86-64-universal` (`103,153,472` B, SHA-256 `0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19`; UCI smoke test passed: `id name Stockfish 19`, `EvalFile nn-1a298aa575a0.nnue`) |
| **Smart App Control (Part 14 Phase 0 gate)** | **UNVERIFIED** | Requires target Windows 11 host check: *Settings → Privacy & security → Windows Security → App & browser control → Smart App Control*. Unsigned installers are blocked with no per-app exception if **On**. |
| `x86_64-pc-windows-msvc` / VS C++ Build Tools | **UNVERIFIED (CI)** | GitHub Actions workflow `.github/workflows/windows-build.yml` ready; needs GitHub repo connection or local Windows 11 host. |
| WebView2 & `offlineInstaller` (~127 MB) | **UNVERIFIED** | Requires clean Windows 11 / Windows Sandbox / VM. |
| NSIS `-setup.exe`, `currentUser`, shortcuts, upgrade/uninstall (both checkbox states), SmartScreen, non-ASCII/space paths, high DPI | **UNVERIFIED** | Begins in Phase 1.6 on Windows CI / Windows 11 smoke test. |
| Windows Job Object kill-on-close & `CREATE_NO_WINDOW` | **UNVERIFIED** | Abstracted behind `src-tauri/src/platform/`; runtime crash-orphan test requires Windows 11. |
| `%LOCALAPPDATA%\ChessLabData\chesslab.db` | **UNVERIFIED** | Platform resolver implemented in `src-tauri/src/platform/`; Windows runtime path test requires Windows 11. |

## Known Spec Ambiguities & Open Unverified Items
- Resolved in `docs/DECISIONS.md` (`ADR-001`–`ADR-015`).
- `cargo audit` reports **0 vulnerabilities** and **3 allowed `unmaintained` warnings** on Linux-only transitive crates pulled by `tauri-plugin-single-instance` → `zbus 5.19.0`: `zvariant 5.15.1` (`RUSTSEC-2026-0370`), `zbus_names 4.3.5` (`RUSTSEC-2026-0371`), `zvariant_derive 5.15.1` (`RUSTSEC-2026-0372`); no fixed upgrade available yet.
- Still `UNVERIFIED` for later phases: `nn-1a298aa575a0.nnue` standalone download URL/SHA-256; Windows Stockfish 19 extracted `.exe` size/SHA-256; WebView2 Evergreen Standalone Installer URL/version/SHA-256/EULA + `WebView2Loader` SDK licence (Phase 1.6); Windows-11-only runtime checks listed above (including `ChildJob` / `CREATE_NO_WINDOW` / `GetSystemPowerStatus` / `%LOCALAPPDATA%\ChessLabData`).
- **Bugs:** None known in Phase 1.1 desktop shell.

## Latest Test Results (2026-12-25, Phase 1.1)
| Date | Command | Exit | Summary |
|---|---|---|---|
| 2026-12-25 | `sha256sum docs/SPEC.md` | 0 | Verbatim match (`e48ca45e9af8f9abac3d4e1bea89f356fb20da4ccd18f54c84c6a8ebbc6bd815`) |
| 2026-12-25 | `wc -c AGENTS.md` | 0 | `5051` bytes (`< 10000`) |
| 2026-12-25 | `cargo fmt --manifest-path src-tauri/Cargo.toml --check` | 0 | Clean |
| 2026-12-25 | `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings` | 0 | 0 warnings (`dev` profile finished cleanly) |
| 2026-12-25 | `cargo test --manifest-path src-tauri/Cargo.toml` | 0 | 27 passed, 0 failed (includes `ts-rs` byte-for-byte drift check & Linux process group test) |
| 2026-12-25 | `cargo audit --file src-tauri/Cargo.lock` | 0 | 416 crates, `found 0 vulnerabilities`, 3 allowed unmaintained warnings (`zbus_names`, `zvariant`, `zvariant_derive`) |
| 2026-12-25 | `npm run lint` | 0 | Biome checked 36 files, 0 issues |
| 2026-12-25 | `npm run format:check` | 0 | Biome checked 35 files, 0 issues |
| 2026-12-25 | `npm run typecheck` | 0 | `tsc --noEmit` clean (`typescript 7.1.2`) |
| 2026-12-25 | `npm test` | 0 | Vitest 5.1.2: 5/5 files, 19/19 tests passed (`7.01s`) |
| 2026-12-25 | `npm run build` | 0 | Vite 8.4.6 built `dist/` cleanly in 542ms (11 `.woff2` assets, 12 lazy screen chunks, 0 `data:font/` or remote URLs) |
| 2026-12-25 | `npm audit` | 0 | `found 0 vulnerabilities` |

## Build & Installer Status
- **Linux dev build (cargo test/clippy + Vite prod build):** Passing (`Phase 1.1` desktop shell).
- **Windows installer:** Not started (minimal NSIS installer scheduled for **Phase 1.6** per `ADR-010`).
