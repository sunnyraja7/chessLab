# CHESSLAB Project Status

Last updated: 2026-12-25

## Current Position
- **Phase:** Phase 0 – Preparation
- **Task:** 0.1 (Environment audit & repo initialization) — COMPLETE
- **Next exact step:** Phase 0.2 — `LICENSE` (GPL-3.0-or-later), `docs/DECISIONS.md` (`ADR-001`–`ADR-014`), `docs/LICENSING.md`, `THIRD_PARTY_NOTICES.md`.

## Feature Status
- **Completed:**
  - `0.1` Repository initialized at `/home/antigravity/chesslab` (`git init -b main`); `docs/SPEC.md` saved verbatim (`sha256: e48ca45e9af8f9abac3d4e1bea89f356fb20da4ccd18f54c84c6a8ebbc6bd815`).
  - `0.1` Linux VM environment audited (`env-audit`, swarm board #5).
- **In Progress:** None
- **Pending:** Phase 0.2, Phase 0.3, Phases 1–9 (see `docs/CHECKLIST.md`).

## Development & Target Environment Audit (Phase 0.1)

| Item | Status | Notes / Evidence |
|---|---|---|
| Dev host OS | AVAILABLE | Ubuntu 24.04.5 LTS (`Linux devbox 6.18.65 x86_64`), 4 vCPUs, 15 GiB RAM, 85 GiB free disk |
| Git | AVAILABLE | `git 2.56.1` |
| Node / npm | AVAILABLE | `node v22.23.5`, `npm 12.2.2`, `pnpm 12.21.0`, `yarn 1.22.22` |
| Rust toolchain | AVAILABLE | `rustc 1.100.0`, `cargo 1.100.0`, `rustup 1.29.3`, `clippy 0.1.100`, `rustfmt 1.11.0-stable` (`stable-x86_64-unknown-linux-gnu`; exceeds `shakmaty` MSRV 1.97) |
| C/C++ build tools | AVAILABLE | `gcc/g++ 13.3.0`, `clang 18.1.3`, `cmake 3.28.3`, `make 4.3`, `pkg-config 1.8.1`, `libssl-dev 3.0.13` |
| Python (dev tools only) | AVAILABLE | `python3 3.12.16` |
| Docker | AVAILABLE | `docker 29.10.0` |
| Outbound registries | AVAILABLE | `crates.io` HTTP 200, `registry.npmjs.org` HTTP 200 (`api.github.com` unauth IP rate-limited HTTP 403; web/raw endpoints accessible) |
| Linux Tauri 2 dev headers & `cargo-audit` | INSTALLING | `libwebkit2gtk-4.1-dev`, `libgtk-3-dev`, `libayatana-appindicator3-dev`, `librsvg2-dev`, `libsoup-3.0-dev`, `libxdo-dev`, `patchelf`, `cargo-audit` being installed for Phase 0.3 verification |
| **Smart App Control (Part 14 Phase 0 gate)** | **UNVERIFIED** | Requires target Windows 11 host check: *Settings → Privacy & security → Windows Security → App & browser control → Smart App Control* (or `reg query "HKLM\SYSTEM\CurrentControlSet\Control\CI\Policy" /v VerifiedAndReputablePolicyState`). Unsigned installers are blocked with no per-app exception if **On**. |
| `x86_64-pc-windows-msvc` / VS C++ Build Tools | **UNVERIFIED (CI)** | Unavailable natively on Linux; handled by GitHub Actions `windows-latest` workflow (`.github/workflows/windows-build.yml`, added in Phase 0.3) once connected to a GitHub remote, or local Windows 11 machine. |
| WebView2 & `offlineInstaller` (~127 MB) | **UNVERIFIED** | Cannot run or smoke-test on Linux; verify on clean Windows 11 / Windows Sandbox / VM. |
| NSIS `-setup.exe`, `currentUser`, shortcuts, upgrade/uninstall (both checkbox states), SmartScreen, non-ASCII/space paths, high DPI | **UNVERIFIED** | `makensis` and `wine` unavailable on Linux; requires Windows 11 smoke test starting Phase 1.6. |
| Windows Job Object kill-on-close & `CREATE_NO_WINDOW` | **UNVERIFIED** | Abstracted behind `src-tauri/src/platform/`; Linux uses process group / `PR_SET_PDEATHSIG`. Windows compile verified on CI; runtime crash-orphan test requires Windows 11. |
| `%LOCALAPPDATA%\ChessLabData\chesslab.db` | **UNVERIFIED** | Abstracted behind `src-tauri/src/platform/` (`%LOCALAPPDATA%\ChessLabData` on Windows; `$XDG_DATA_HOME/ChessLabData` or `~/.local/share/ChessLabData` on Linux; temp-dir override in tests). |

## Known Spec Ambiguities & Bugs
- Tracked and resolved in `docs/DECISIONS.md` (`ADR-001`–`ADR-014`, Phase 0.2): dual-track Linux/Win11 workflow, `rusqlite 0.43.0` + wrapped `rusqlite_migration 2.9.0`, `ts-rs 12.0.1` over RC `specta`, `@biomejs/biome` + TS 7, `@lichess-org/chessground` (scoped), Wikimedia Commons `cburnett` SVGs (avoiding `lila` AGPL-3.0-or-later trap), Stockfish 19 strict `CRITICAL ERROR` exit handling, schema clarifications prior to Migration `0001`, Phase 0 no-installer exception (minimal installer starts Phase 1.6).
- **Bugs:** None yet (no feature code written).

## Latest Test Results
| Date | Command | Exit | Summary |
|---|---|---|---|
| 2026-12-25 | `sha256sum .../CHESSLAB_MASTER_PROMPT.md docs/SPEC.md` | 0 | Verbatim match (`e48ca45e9af8f9abac3d4e1bea89f356fb20da4ccd18f54c84c6a8ebbc6bd815`) |

## Build & Installer Status
- **App build:** Not started (minimal scaffold in Phase 0.3).
- **Windows installer:** Not started (minimal NSIS installer scheduled for Phase 1.6; Phase 0 has no installer build).
