# CHESSLAB — Android Companion Plan

> Status: **Planning document (design & audit only — no code modified yet).**
> Goal: Add an Android arm64 build sharing CHESSLAB's Rust core (`chesslab_lib`) and React UI (`src/`) without breaking the Windows desktop app or losing any user data.

---

## 1. Exact Audit of Windows-Only & Desktop-Only Pieces Today

Every platform- or desktop-specific module, dependency, command, config, and script currently in the repository:

### A. Rust crates & build config
| Item | File Path | What is Windows/Desktop-only |
|---|---|---|
| `windows-sys = "=0.101.0"` | `src-tauri/Cargo.toml` | `[target.'cfg(windows)'.dependencies]` (`Win32_Foundation`, `Win32_Security`, `Win32_System_JobObjects`, `Win32_System_Power`, `Win32_System_Threading`). Already target-gated so Android won't pull it. |
| `tauri-plugin-single-instance = "=2.5.5"` | `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs` | Desktop-only plugin (panics / unsupported on Android & iOS). Must be gated with `#[cfg(desktop)]`. |
| `tauri-plugin-dialog = "=2.9.0"` | `src-tauri/Cargo.toml`, `src-tauri/src/lib.rs`, `src-tauri/capabilities/default.json` | Desktop-oriented open/save file pickers. On Android, Tauri 2 requires Android Storage Access Framework (SAF) URIs rather than raw filesystem paths. |
| `libc = "=0.2.192"` | `src-tauri/Cargo.toml` | `[target.'cfg(unix)'.dependencies]`. Compiles on Android (Android is Unix-like), used for `killpg`, `SIGTERM`, `SIGKILL`. Note: `PR_SET_PDEATHSIG` is Linux-gated (`cfg(target_os = "linux")`). |
| `windows_subsystem = "windows"` | `src-tauri/src/main.rs` | Desktop binary entry point (`#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]`). Android uses the `cdylib` (`chesslab_lib`) via `#[tauri::mobile_entry_point]`, not `main.rs`. |
| `tauri-build = "=2.8.1"` | `src-tauri/build.rs` | Works for Android once `tauri android init` generates `src-tauri/gen/android/`. |

### B. Rust source modules
| Module / Symbol | File Path | Details |
|---|---|---|
| `DATA_DIR_NAME` / `resolve_data_dir_from_env()` / `data_dir()` | `src-tauri/src/platform/mod.rs` (lines 17–194) | Windows reads `LOCALAPPDATA`; non-Windows reads `XDG_DATA_HOME` or `HOME`. **Android does not guarantee `HOME` or `XDG_DATA_HOME` inside app sandboxes** — Android must resolve via Tauri's `app.path().app_data_dir()` (or `app.path().app_local_data_dir()`). |
| `stockfish_binary_name()` | `src-tauri/src/platform/mod.rs` (lines 214–220) | Hardcoded to `"stockfish-windows-x86-64-universal.exe"` on Windows and `"stockfish-linux-x86-64-universal"` on *all* other targets (`else`). Must add `cfg!(target_os = "android")` returning `"libstockfish.so"`. |
| `engine_binary_name()` (duplicate!) | `src-tauri/src/lib.rs` (lines 33–39) | Duplicate of `platform::stockfish_binary_name()` with the same Windows/Linux binary assumption. Should delegate to `platform::stockfish_binary_name()`. |
| `resolve_resource_path()` | `src-tauri/src/lib.rs` (lines 41–56) | Looks in `app.path().resource_dir()` and dev `CARGO_MANIFEST_DIR/resources`. On Android, bundled resources live inside APK assets (not a plain directory on disk), and Stockfish **must** be resolved from `nativeLibraryDir` (`libstockfish.so`), NOT `resource_dir()`. |
| `CHILD_CREATION_FLAGS`, `configure_child_command()`, `configure_tokio_command()` | `src-tauri/src/platform/mod.rs` (lines 222–245) | Windows-only `CREATE_NO_WINDOW` (`0x0800_0000`) via `std::os::windows::process::CommandExt`. Already no-op on non-Windows. |
| `ChildJob` | `src-tauri/src/platform/mod.rs` (lines 251–364) | Windows-only Job Object (`CreateJobObjectW`, `SetInformationJobObject`, `AssignProcessToJobObject`, `CloseHandle`) with `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE`. Already `#[cfg(windows)]`. |
| `prepare_unix_child()`, `terminate_process_group()` | `src-tauri/src/platform/mod.rs` (lines 370–442) | `#[cfg(unix)]`. Uses `CommandExt::process_group(0)` and `libc::killpg`. Android uses Bionic libc — verify `process_group(0)` and `PR_SET_PDEATHSIG` behavior on Android API 29+ (SELinux permits killing own child process group, though `target_os = "linux"` excludes Android unless explicitly included). |
| `query_power_status()` | `src-tauri/src/platform/mod.rs` (lines 448–605) | Windows calls `GetSystemPowerStatus`; Linux reads `/sys/class/power_supply`; all other targets (including Android) return `PowerStatus::unknown()`. On Android, `/sys/class/power_supply` is blocked by SELinux for untrusted apps — battery state should come from Android `BatteryManager` via a small Kotlin bridge/plugin if needed. |
| `ProcessGuard` & `spawn_engine()` | `src-tauri/src/engine/spawn.rs` (lines 24–191) | Windows uses `ChildJob` + `CREATE_NO_WINDOW_FLAG`; Unix uses `pgid` + `killpg(SIGKILL)`. Checks `std::fs::metadata(executable).is_file()` — works on Android **only** when `executable` points to `<nativeLibraryDir>/libstockfish.so`. |
| `sync_dir_best_effort()` | `src-tauri/src/backup/clbackup.rs` (lines 225–231) | `#[cfg(unix)]` calls `File::open(dir).sync_all()` — works on Android app-private storage (ext4/f2fs). |
| `APP_IDENTIFIER` | `src-tauri/src/lib.rs` (line 30), `src-tauri/src/commands/mod.rs` (line 573) | Hardcoded `"app.chesslab.desktop"`. Android should keep a distinct package ID (e.g., `app.chesslab.android` or `app.chesslab.mobile`) or deliberately share/document it in `docs/DECISIONS.md`. |
| `tauri_plugin_single_instance::init(...)` | `src-tauri/src/lib.rs` (lines 165–229) | Unconditionally registered in `run()`, calls `get_webview_window("main")`, `unminimize()`, `show()`, `set_focus()`. Must be wrapped in `#[cfg(desktop)]`. |
| `app.manage(...)` & `run()` | `src-tauri/src/lib.rs` (line 161) | Missing `#[cfg_attr(mobile, tauri::mobile_entry_point)]` on `pub fn run()`. |
| Path-based IPC commands | `src-tauri/src/commands/chess_pgn.rs` (`import_pgn_file`, `pgn_export_collection`), `src-tauri/src/commands/library_backup.rs` (`library_export_json`, `clbackup_create`, `clbackup_verify`, `clbackup_restore`), `src-tauri/src/commands/tablebase_vision.rs` (`tablebase_scan`, `vision_*`), `src-tauri/src/commands/engine_analysis.rs` (`engine_start` custom path) | Expect raw local filesystem paths validated by `validate_existing_file_path` / `validate_output_file_path` (`src-tauri/src/commands/mod.rs`). On Android, external files arrive as `content://` URIs and must be copied into app cache/files via the Android content resolver before passing a real path to Rust. |
| Default engine options | `src-tauri/src/engine/config.rs` (lines 169–197) | `default_threads()` uses `clamp(logical_cpus / 2, 1, logical_cpus - 1)` (can pick 4 threads on an 8-core phone with thermal throttling/little cores!), `default_hash_mb()` clamps to `64..=1024`, and `AnalysisProfile::default()` is `Deep` (`2_000_000` nodes, MultiPV 3). Too heavy for mobile default. |

### C. Tauri config, capabilities & build scripts
| Item | File Path | What is Windows/Desktop-only |
|---|---|---|
| `identifier` & `app.windows` | `src-tauri/tauri.conf.json` | `"identifier": "app.chesslab.desktop"`; fixed desktop window (`1280×800`, `minWidth: 1100`, `minHeight: 700`). Mobile ignores window dimensions but needs `tauri.android.conf.json` (or target-specific config). |
| `bundle.targets` & `bundle.windows` | `src-tauri/tauri.conf.json` | `targets: ["nsis"]`, `icon.ico`, `webviewInstallMode: { type: "offlineInstaller" }`, `nsis.installMode: "currentUser"`. |
| `bundle.resources` | `src-tauri/tauri.conf.json` | Bundles `resources/engine/`, `resources/openings/`, `resources/ocr/`, `resources/licenses/`. Android needs APK assets + `jniLibs` instead of desktop installer resources. |
| Capability schema & permissions | `src-tauri/capabilities/default.json` | Points to `../gen/schemas/desktop-schema.json`, targets `"windows": ["main"]`. Mobile needs its own capability file (or `platforms: ["android"]`) without desktop-only permissions. |
| Windows CI workflow | `.github/workflows/windows-build.yml` | Runs exclusively on `windows-latest`, downloads `stockfish-windows-x86-64-universal.zip`, builds NSIS `*-setup.exe`. Keep intact; add a separate `.github/workflows/android-build.yml`. |
| Asset verifier | `tools/verify-assets.py` | Only checks manifests in `src-tauri/resources/{engine,openings,ocr}`, `src/assets/cburnett`, and `src-tauri/resources/licenses`. `src-tauri/resources/engine/manifest.json` currently lists only `windows_x86_64_universal` and `linux_x86_64_universal` — must add `android_arm64` entry with verified archive/library SHA-256. |

### D. Frontend desktop assumptions
| Item | File Path | Details |
|---|---|---|
| Minimum viewport width | `src/styles/app.css` (lines 43–51) | `.app-shell` enforces `min-width: 1100px; min-height: 700px;` and `body { overflow: hidden; }`. Completely breaks phone screens (~360–430px wide). |
| Fixed left sidebar | `src/styles/tokens.css` (line 50), `src/styles/app.css` (lines 50–63), `src/app/App.tsx` | Always renders `--sidebar-width: 236px` side-by-side with `main`. Must become a bottom tab bar (+ "More" drawer) on narrow viewports. |
| Desktop shortcut hints & paste | `src/app/App.tsx` (`Ctrl+V: Paste`, global `paste` listener), `src/lib/shortcuts.tsx` | Harmless on phone, but sidebar footer text `Ctrl+V: Paste` and keyboard-first cues should hide on touch/mobile viewports. |
| Single-instance listener | `src/app/App.tsx`, `src/lib/ipc.ts` (`SINGLE_INSTANCE_EVENT`) | Safe no-op on Android (event never fires), keep wrapped in clean error handling. |
| `:hover` rules | `src/styles/app.css`, `src/features/board/ChessBoard.css` | Currently decorative hover highlights only (no critical action is hidden behind hover), **but** every new touch control and board interaction must be verified so nothing relies on hover states or right-click. |
| Wide tables / fixed `minWidth` | `src/features/review/QueueScreen.tsx` (`minWidth: 760`), `LibraryScreen.tsx` (`minWidth: 220px`), `BookmarksJournalScreen.tsx` (`minWidth: 240`) | Need horizontal scroll wrappers or card stacking on phones. |
| Local `@tauri-apps/plugin-dialog` | `package.json` | Works with Tauri Android v2 for basic pickers; needs testing with Android SAF (`content://`) URIs. |

---

## 2. Tauri 2 Android Build Architecture (Shared Core, Zero Breakage to Windows)

CHESSLAB already uses Tauri `2.13.1` with `crate-type = ["staticlib", "cdylib", "rlib"]` in `src-tauri/Cargo.toml` — the exact layout Tauri 2 Android needs.

### Repository Layout (Additions Only)
```text
chess-lab/
  src/                           # Shared React UI (responsive CSS + mobile nav shell)
  src-tauri/
    src/
      lib.rs                     # Add #[cfg_attr(mobile, tauri::mobile_entry_point)]
                                 # Gate single-instance with #[cfg(desktop)]
      platform/
        mod.rs                   # Add Android data_dir hook & stockfish_binary_name()
    capabilities/
      default.json               # Desktop capability (unchanged for Windows)
      mobile.json                # Android capability (core:default, dialog:allow-open/save)
    tauri.conf.json              # Shared base (unchanged Windows bundle block)
    tauri.android.conf.json      # Android overrides (identifier, app icon, APK assets)
    gen/android/                 # Generated by `npx tauri android init` (Gradle project)
      app/src/main/jniLibs/
        arm64-v8a/
          libstockfish.so        # Official SF19 Android arm64 binary (gitignored, SHA-256 verified in CI)
      app/src/main/assets/       # Bundled openings CSV/TSV & license texts
  .github/workflows/
    windows-build.yml            # Unchanged
    android-build.yml            # New: signed arm64 APK build & artifact upload
  docs/
    ANDROID_PLAN.md              # This document
```

### Key Guardrails So Windows Cannot Break
1. **Never remove or weaken Windows config:** `tauri.conf.json` and `.github/workflows/windows-build.yml` stay intact.
2. **Use `#[cfg(desktop)]` / `#[cfg(mobile)]` / `#[cfg(target_os = "android")]`:**
   - `tauri_plugin_single_instance` only compiled & registered under `#[cfg(desktop)]`.
   - `platform::data_dir` on Android takes the path provided by `app.path().app_data_dir()` during `setup()`.
   - `platform::stockfish_binary_name()` returns `"libstockfish.so"` on Android, `"stockfish-windows-x86-64-universal.exe"` on Windows, `"stockfish-linux-x86-64-universal"` on Linux.
3. **Separate capability files:** `capabilities/default.json` stays desktop-only; `capabilities/mobile.json` targets `"platforms": ["android"]`.
4. **Separate CI workflows:** Windows NSIS builds and Android APK builds run independently on their own runners and path filters.
5. **Database schema stays identical:** Both Windows and Android use the exact same SQLite schema and migrations (`PRAGMA user_version`), so `.clbackup` archives are 100% portable between PC and phone.

### Note on Rust Native Dependencies for Android Cross-Compile
Before building `aarch64-linux-android`, verify these crates cross-compile cleanly in CI (no host C compiler leaks):
- `rusqlite` (`bundled`) — compiles SQLite C amalgamation with the Android NDK clang toolchain (`CC_aarch64_linux_android`).
- `tract-onnx` — pure Rust with `default-features = false`; check build speed and binary size on arm64.
- `shakmaty`, `shakmaty-syzygy`, `pgn-reader`, `zip` (`deflate-flate2-zlib-rs`) — pure Rust / zlib-rs, friendly to Android NDK.
- `encoding_rs`, `image` — pure Rust.

---

## 3. Bundling Stockfish 19 Android arm64 Safely (Android 10+ W^X Rules)

### Why You Cannot Download or Run Stockfish from App Storage
Since Android 10 (API 29) and enforced strictly on Android 14+, SELinux blocks apps from calling `execve()` on files inside writable app storage (`filesDir`, `cacheDir`, Downloads, or SD card). **W^X ("write XOR execute") forbids downloading an engine binary and running it.**

### Required Solution: `jniLibs/arm64-v8a/libstockfish.so`
Android *does* allow executing native binaries shipped inside the APK's native library directory if they follow three rules:
1. **Filename starts with `lib` and ends with `.so`:** rename the official Stockfish Android arm64 executable to `libstockfish.so`.
2. **Placed in `src-tauri/gen/android/app/src/main/jniLibs/arm64-v8a/libstockfish.so`** (with `useLegacyPackaging = true` in Gradle `packaging.jniLibs` so Android extracts it to `applicationInfo.nativeLibraryDir` as an executable file on disk instead of keeping it compressed inside the APK).
3. **16 KB page alignment (Android 15+ requirement):** verify the official Stockfish Android binary's ELF `LOAD` segment alignment with `readelf -l libstockfish.so` (or `llvm-objdump -p`). If an official release binary is only 4 KB aligned, rebuild `sf_19` from official source with NDK r28+ and `-Wl,-z,max-page-size=16384`.

### Runtime Launch Flow on Android
1. Kotlin helper in `MainActivity.kt` (or a tiny Tauri plugin) exposes `context.applicationInfo.nativeLibraryDir` (e.g., `/data/app/.../lib/arm64`).
2. Rust resolves `engine_binary_path = PathBuf::from(native_lib_dir).join("libstockfish.so")`.
3. Existing `engine/spawn.rs` spawns `libstockfish.so` over piped stdin/stdout/stderr using the **exact same UCI actor** (`EngineHandle`).
4. Before shipping in CI, record the exact `sf_19` Android archive URL, bytes, and SHA-256 in `src-tauri/resources/engine/manifest.json` and check it in `tools/verify-assets.py` (never commit the ~70–100 MB binary to Git).
5. GPLv3 compliance: include `STOCKFISH_SOURCE_NOTICE.txt`, `Copying.txt`, `AUTHORS`, and `nn-1a298aa575a0.nnue` notice in the APK/release artifacts just like Windows.

---

## 4. Phone Layout & Touch UX

Target viewports: `360×640` minimum, `390×844` / `412×915` typical phones, plus landscape/tablet fallback.

### Responsive Breakpoint (`@media (max-width: 768px)`)
- **Remove desktop floor on mobile:** change `.app-shell` from fixed `min-width: 1100px; min-height: 700px;` to `min-width: 0; min-height: 100dvh;` with `env(safe-area-inset-top)` / `env(safe-area-inset-bottom)` padding for notches and gesture bars.
- **Bottom navigation bar:** replace the 236px left sidebar with a fixed 5-slot bottom bar on phones:
  1. **Games** (Library)
  2. **Import** (PGN paste / file / fetch when enabled)
  3. **Board** (Review / Position Explorer)
  4. **Queue** (Analysis progress)
  5. **More** (opens a sheet listing Dashboard, Training, Repertoire, Progress, Weaknesses, Bookmarks & Journal, Settings)
- **Touch-first chess board:**
  - Size board to `width: 100%; max-width: min(100vw - 16px, 52dvh);` so the board + move list + controls fit above the fold in portrait.
  - Support both **tap-to-select + tap-destination** and **drag-to-move** (already supported by `@lichess-org/chessground`).
  - Disable accidental page pull-to-refresh/scroll while dragging pieces (`touch-action: none` on `cg-board`).
  - Promotion picker buttons at least `48×48px` tap targets.
- **Zero hover-only controls:**
  - Every action button, move row, delete/restore trigger, and classification tooltip must work with a single tap (no hover-reveal icons, no right-click-only menus, no `Ctrl+V` requirement).
  - Hide desktop-only `Ctrl+V: Paste` footer text on mobile/coarse-pointer devices (`@media (pointer: coarse)`).
- **Compact panels & scrolling:**
  - Stack review layout vertically on phones: Board → Eval bar → Move strip (horizontal scroll) → Controls (`|<` `<` `>` `>|`, Flip, Analyze) → Explanation / PV lines.
  - Wrap wide tables (`QueueScreen`, `LibraryScreen`) in scrollable containers or render compact card rows on narrow screens.

---

## 5. Phone Defaults, Power & Android Lifecycle

Desktop defaults (`Deep` = 2M nodes / MultiPV 3, `logical_cpus / 2` threads, 64–1024 MB Hash) will heat up a phone and get killed by Android's low-memory killer (LMK).

### Mobile Engine Defaults (`cfg!(target_os = "android")`)
| Setting | Desktop Default | Android Default | Reason |
|---|---|---|---|
| Default Profile | `Deep` (`2,000,000` nodes, MultiPV 3) | **`Quick` (`300,000` nodes, MultiPV 2)** | Fast per-game analysis (~10–25s) without overheating. User can still opt into `Deep`. |
| Threads | `clamp(cpus / 2, 1, cpus - 1)` | **`1` (default), max `2` recommended** | Phone big.LITTLE cores throttle heavily with 4+ threads; 1–2 threads give better battery & stability. |
| Hash (MB) | `clamp(ram / 16, 64, 1024)` | **`32` MB default (`64` MB max recommended)** | Keeps Stockfish + WebView safely under Android LMK memory limits. |
| Pause on battery | Off | Show battery warning banner when `< 20%` (via Kotlin `BatteryManager` bridge) | Prevents battery drain during batch analysis. |

### Android Lifecycle Suspend / Resume (Saving Progress Cleanly)
Android aggressively pauses or kills background apps when the user switches apps or locks the screen:
1. **On `onPause` / `onStop` (app moves to background):**
   - Persist current analysis job state and every completed ply already committed in `move_analysis` (SQLite already uses `WAL` + `synchronous=FULL`, so committed plies survive instant kill!).
   - Send UCI `stop` to Stockfish, wait briefly (capped at ~1.5s) to drain `bestmove`, and transition the active run cleanly to paused/interrupted instead of letting Android `SIGKILL` corrupt mid-flight state.
   - Optionally call `engine_stop` if the app stays backgrounded, freeing RAM immediately.
2. **On `onResume`:**
   - Re-check SQLite handle and queue summary.
   - Surface a simple banner: *"Analysis paused when you left CHESSLAB — tap Resume to continue from where it left off."* (Never auto-burn battery silently.)
3. **On process kill & relaunch:**
   - Existing startup recovery (`database.startup_recovery()`) already marks unfinished runs `partial` and requeues interrupted jobs cleanly.

---

## 6. Moving Data Between PC and Phone (`.clbackup`)

CHESSLAB **already has** a verified, zip-slip-hardened `.clbackup` archive format (`src-tauri/src/backup/clbackup.rs`) with SHA-256 checks and identical SQLite schema across platforms.

### Owner Workflow (Zero Cloud, Zero Accounts)
- **PC → Phone:**
  1. On Windows CHESSLAB: **Settings → Backups → Create Full Backup (`.clbackup`)**.
  2. Copy the `.clbackup` file to the phone (USB cable, Google Drive/Quick Share, local Wi-Fi, etc.).
  3. On Android CHESSLAB: **Settings → Restore Backup**, tap the `.clbackup` file.
  4. App copies the picked `content://` URI into app cache, runs `clbackup_verify` (SHA-256 + schema version check), creates a safety snapshot of any existing phone DB, and restores cleanly.
- **Phone → PC:** reverse the exact same steps.

### Important Constraints to Enforce
- **Schema compatibility:** Android must never run a newer DB migration than Windows can read (same `PRAGMA user_version` in lockstep).
- **Restore safety:** Always prompt the owner before replacing existing games on the target device, and show counts (e.g., *"This backup contains 12 games, 4 analyzed runs, and 3 puzzles. Replace current data?"*).
- **Do not bundle Stockfish or temp logs inside `.clbackup`** — backups stay tiny and fast to transfer.

---

## 7. GitHub Actions Signed APK Release Job & Key Backup Guide

### New Workflow: `.github/workflows/android-build.yml`
Runs on `ubuntu-latest` (much faster & cheaper than Windows for Android builds):
1. Setup Java 17 (`actions/setup-java@v4`), Node.js 22 (`actions/setup-node@v4`), Rust stable with target `aarch64-linux-android` (`dtolnay/rust-toolchain@stable`), Android SDK + NDK (pinned version matching Tauri 2).
2. Download & SHA-256 verify official Stockfish 19 Android arm64 release binary (or build from `sf_19` source with NDK if 16 KB page alignment or official binary availability requires it). Copy into `src-tauri/gen/android/app/src/main/jniLibs/arm64-v8a/libstockfish.so`.
3. Verify `libstockfish.so` is `aarch64` ELF executable and check its page alignment.
4. Run `npm ci`, `npm run lint`, `npm run format:check`, `npm run typecheck`, `npm run build`, and `tools/verify-assets.py`.
5. Decode signing keystore **strictly from GitHub Secrets** into `$RUNNER_TEMP` (never committed to Git, never logged):
   - `ANDROID_KEYSTORE_BASE64` — base64-encoded `.jks` / `.keystore` file
   - `ANDROID_KEYSTORE_PASSWORD` — store password
   - `ANDROID_KEY_ALIAS` — key alias
   - `ANDROID_KEY_PASSWORD` — key password
6. Build signed release APK:
   ```bash
   npx tauri android build --apk true --target aarch64
   ```
7. Delete the decoded keystore file in an `if: always()` cleanup step.
8. Generate `SHA256SUMS.txt` + `STOCKFISH_SOURCE_NOTICE.txt` and upload the signed APK via `actions/upload-artifact@v4` (retention 30 days) — or attach to a GitHub Release on `v*` tag push.

### Plain-English Guide for the Owner: Backing Up Your Android Signing Key
> Think of the **signing key** (`.jks` file + passwords) as the **wax seal** that proves an app update really came from you.

1. **Why it matters:** If you ever lose the signing key or forget its password, Android will **refuse to install future updates** on top of the old app. You would have to uninstall the old app (losing unsaved phone data unless backed up with `.clbackup` first) and install a brand-new copy.
2. **Where to keep it (never on GitHub as a file):**
   - Put it in **GitHub Secrets** (for automatic builds).
   - Keep **two offline backups** in safe places you control:
     1. A **password manager** (attach the `.jks` file + save the store password, key alias, and key password in one entry).
     2. An **encrypted USB drive or private backup folder** kept separate from your laptop.
3. **What to check once a year:** Make sure you can still open the password manager entry and see the file + both passwords. Never share the `.jks` file or passwords in chat, email, or Git commits.

---

## 8. Phase 1 Android Scope (Ship & Test on a Real Phone First)

Keep Phase 1 intentionally small so we prove the hardest parts (APK build, W^X Stockfish execution, touch board, SQLite persistence, and `.clbackup` restore) on a **real Android phone** before expanding.

### Included in Phase 1
1. **Scaffold & CI:** `tauri android init`, `capabilities/mobile.json`, `tauri.android.conf.json`, `#[cfg(desktop)]` / `#[cfg(mobile)]` gating, `platform::data_dir` & `libstockfish.so` resolution, and `.github/workflows/android-build.yml` producing a signed arm64 APK.
2. **Phone Navigation Shell:** Bottom nav + responsive CSS (`360px+`, safe-area insets, touch targets `>= 48px`, no hover-only controls).
3. **Import:** Paste PGN text + open `.pgn` file via Android picker (copied from `content://` URI into app cache).
4. **Fetch Games (Decision Needed):** *Currently CHESSLAB is strictly offline with zero HTTP plugin (`AGENTS.md` Part 0.1 rule 5).* Before building direct Chess.com / Lichess game fetching, record an explicit ADR in `docs/DECISIONS.md` deciding whether Android Phase 1 adds an **opt-in, user-triggered-only** Chess.com/Lichess public API fetch (no login, no telemetry, no background sync) — OR whether Phase 1 stays offline-only (paste/share PGN from the Chess.com/Lichess app).
5. **Interactive Board & Game Review:** Touch-friendly `ChessBoard` (tap + drag, flip, move navigation, eval bar, classification badges, PV lines).
6. **Analysis Engine on Real Phone:** Bundled `libstockfish.so` (`arm64-v8a`) with phone defaults (`Quick`, 1–2 threads, 32–64 MB Hash), Queue progress view, and clean `onPause`/`onResume` suspend/resume saving progress.
7. **Backup Transfer:** `.clbackup` verify & restore so the owner can pull their Windows games onto the phone immediately.

### Deferred to Phase 2 (After Real-Phone Verification)
- Screenshot OCR / camera board import (`tesseract.js` WASM memory tuning on mobile)
- Training puzzles, Repertoire drills, Weaknesses & Progress charts (mobile chart layout polish)
- PDF export & Android share sheet integration
- Syzygy tablebases on external/SAF storage
- Play Store / F-Droid packaging & 32-bit/x86_64 emulator splits

### Phase 1 Exit Criteria (Verified on Real Android Hardware)
- Signed arm64 APK installs cleanly on a real Android 10+ (ideally Android 14/15) phone with no root and no adb hacks.
- Stockfish 19 launches from `libstockfish.so` (passes W^X / SELinux) and completes a `Quick` analysis of a full game.
- Backgrounding the app mid-analysis pauses cleanly; reopening resumes without losing completed plies.
- Restoring a `.clbackup` exported from Windows loads the exact games and analysis runs with matching counts.
- Windows CI (`windows-build.yml`) stays green with zero regressions.
