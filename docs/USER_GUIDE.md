# CHESSLAB User Guide (`docs/USER_GUIDE.md`)

CHESSLAB is a private, local-first personal chess coach for desktop (Windows 11 primary target; Linux development builds supported). It stores all games, analyses, puzzles, notes, repertoires, and screenshots locally with zero accounts, zero telemetry, zero cloud sync, and zero network requests at runtime.

> **Platform verification note:** Core functionality, Stockfish 19 engine integration, PGN import/export, offline OCR/PDF, and the Linux release binary are verified on Ubuntu 24.04 x86_64. Windows 11 installer packaging (`.exe`), SmartScreen, Smart App Control, WebView2 offline installer bundling, and Windows runtime checks (`%LOCALAPPDATA%\ChessLabData\`, Job Objects) are pending clean Windows 11 verification.

---

## 1. Installation & Integrity Verification (Windows 11)

- **Installer:** Per-user NSIS installer (`CHESSLAB_0.1.0_x64-setup.exe`, bundle ID `app.chesslab.desktop`), built via `.github/workflows/windows-build.yml` with `installMode: "currentUser"` (no administrator rights required). It bundles Stockfish 19 and the Microsoft WebView2 Evergreen offline installer (`offlineInstaller`).
- **Verify SHA-256 before running:**
  ```powershell
  Get-FileHash .\CHESSLAB_0.1.0_x64-setup.exe -Algorithm SHA256
  ```
  Compare the output against the checksum published with the release archive.
- **Unsigned installer (Windows SmartScreen):** Because community builds are unsigned by default, Windows SmartScreen may show *"Windows protected your PC"*. After verifying the SHA-256 checksum, choose **More info → Run anyway**.
- **Windows 11 Smart App Control:** If Smart App Control is **On**, Windows blocks unsigned executables with no per-app exception. Check *Settings → Privacy & security → Windows Security → App & browser control → Smart App Control*. If set to **On**, an unsigned build cannot run until signed or run on a machine where Smart App Control is Off/Evaluation.
- **Linux development binary:** Built from source with `npx tauri build --no-bundle`, producing `src-tauri/target/release/chesslab` (requires `webkit2gtk-4.1`, `gtk+-3.0`, and the staged `src-tauri/resources/engine/stockfish-linux-x86-64-universal` binary).

---

## 2. First-Run Identity Setup

Open **Settings → Identities** to add your player names (for example, your `chess.com`, `lichess`, or `otb` usernames).

- CHESSLAB matches usernames case-insensitively against imported PGN `White` and `Black` headers so it knows which side belongs to you.
- Games where neither side matches your identities are imported with side `"unknown"` and excluded from owner-scoped statistics until assigned.
- Deleting an identity removes it from future matching without deleting existing imported games.

---

## 3. Importing Games & Positions

### 3.1 PGN Import (**Import** screen)
- Import single or multi-game `.pgn` files (or paste PGN text directly, including `Ctrl+V` when focus is outside a text box).
- Supports UTF-8 (with or without BOM) and Windows-1252 encoded files.
- **Fault tolerance:** Malformed games are logged in the batch summary and skipped without aborting valid games.
- **Variant handling:** Non-standard chess variants (e.g., Chess960, Crazyhouse, Bughouse) are skipped and counted in the summary as unsupported or possible variants.
- **Duplicate detection:** Uses SHA-256 hashes of moves, identity headers, and full content (`identity_hash`, `content_hash`) so re-importing the same file does not double your games (enforced even against games currently in the Recycle Bin).

### 3.2 Manual Board Setup & FEN (**Position Explorer** screen)
- Paste or edit any FEN string, flip orientation, toggle legal move hints, or arrange pieces manually using the board editor (`PositionSetup`).
- Start a game record from a custom position or inspect live Stockfish lines without touching any saved game.

### 3.3 Screenshot Import (**Screenshot Import** screen)
- Drop, paste (`Ctrl+V`), or browse for PNG, JPEG, or WebP screenshots of 2D boards (plus optional move-list screenshots).
- **Board detection & calibration:** Automatic 4-corner board detection runs locally in Rust. If auto-detection misses or looks skewed, drag the 4 corner handles (or adjust numeric X/Y coordinates) and run manual perspective warp. Calibrating from a starting-position screenshot improves recognition accuracy for custom board themes.
- **Offline move-list OCR:** Runs locally via bundled Tesseract.js WebAssembly (`public/ocr/` + `eng.traineddata` loaded over Tauri IPC — never from a CDN). Multi-screenshot fragments are merged with overlap alignment, showing any gaps or conflicts honestly.
- **Mandatory verification gate:** CHESSLAB **never** saves a screenshot import automatically and **never** invents missing moves. Before **Save** enables, you must:
  1. Confirm a legal FEN (and matching move sequence if saving a full PGN).
  2. Explicitly confirm board orientation (**White at bottom** or **White at top**).
  3. Review and resolve any flagged low-confidence squares.
  4. Tick **"I have verified the position and moves"**.
- *Note:* Automated accuracy on clean synthetic `cburnett` screenshots is 52/52 board detection (100%) and 3008/3008 per-square recognition (100%). Real-world phone photos, 3D boards, glare, or unfamiliar piece sets require manual correction.

---

## 4. Analysis, Queue & Game Review

### 4.1 Engine Profiles (**Settings → Engine** & **Analysis Queue**)
CHESSLAB runs **one** supervised local Stockfish 19 UCI process managed by Rust:
- **Quick:** 300,000 nodes, MultiPV 2
- **Deep (default):** 2,000,000 nodes, MultiPV 3
- **Maximum:** 12,000,000 nodes, MultiPV 4
- **Custom:** Choose `nodes`, `depth`, or `movetime_ms` and MultiPV `1–8`.
- Configure **Threads** (`1–256`), **Hash (MB)** (`1–65536`), **Pause on battery**, or an optional **Custom UCI executable path** (verified with a `uci`/`uciok` handshake before searching).
- Pre-saved settings are stored in SQLite (`engine_profile`, `engine_threads`, `engine_hash_mb`, `engine_custom_path`, `syzygy_path`, `pause_on_battery`).

### 4.2 Background Queue (**Analysis Queue** & bottom **Status Bar**)
- Enqueue individual games or filtered batches.
- Pause, resume, cancel, change priority, or retry failed jobs at any time.
- Closing CHESSLAB mid-analysis is safe: on next launch, interrupted `running` jobs are automatically re-queued, incomplete runs are marked `partial`, and any previous `complete` analysis run stays intact until a new run finishes.
- Clearing the evaluation cache (`engine_evals`) preserves completed `move_analysis` snapshots (`depth`, `nodes`, `alternatives_json`) and allows zero-engine reclassification when you adjust thresholds.

### 4.3 Game Review (**Review** screen)
- **Three separate move trees (never mixed):**
  1. **Original game (immutable):** Never modified by exploration or analysis.
  2. **Engine line (temporary):** Live Stockfish MultiPV lines; click **Return to game** (`Esc`) at any time.
  3. **User variation:** Your own saved variations stored separately in `user_variations`.
- **11-class move labels** (always paired with icon + text, never color alone): *Book*, *Forced* (displayed as Best with a `forced` tag and excluded from accuracy), *Brilliant*, *Great*, *Missed win*, *Best*, *Excellent*, *Good*, *Inaccuracy*, *Mistake*, *Blunder*.
- **Charts:** Win-chance **Swing Graph (F4)** with critical-moment markers and **Material Chart** (separate from game-phase points).
- **7-part explanations:** Every inaccuracy, mistake, blunder, and missed win includes played move, recommended move, why weaker, opponent's line, missed idea (from **confirmed** motif tags only), position change, and lesson — or explicitly prints *"No clear tactical reason was detected. The engine prefers this line:"* when no tactical motif is confirmed.
- **Keyboard shortcuts:** `←`/`→` previous/next move, `Home`/`End` start/end, `F` flip board, `E` toggle engine, `Esc` return to game, `Ctrl+V` paste PGN or image.
- **Offline PDF export:** Export a formatted Game Review PDF (built locally via `pdfmake` with bundled Roboto `OFL-1.1` fonts — zero network calls).

---

## 5. Library, Search, Recycle Bin & Export

- **Library screen:** Server-side paginated search across players, openings, ECO codes, and notes, with filters for date range, result, color, platform, time control, blunders, analysis status, and custom tags.
- **Bulk actions & Recycle Bin:** Soft-delete moves games to the Recycle Bin (suspending their active training puzzles). Restoring reactivates suspended puzzles. Permanent deletion removes games (choosing whether to keep or delete linked puzzles) and creates an automatic `auto_bulk_delete` snapshot when deleting 2 or more games.
- **Bookmarks, Notes, Journal & Training Calendar:** Attach notes and FEN bookmarks to any position, record daily study notes in the **Journal**, and review activity streaks on the **Training Calendar**.
- **Exports:** Export selected or all games to PGN (`original`, `normalized`, or `annotated`) or export a full versioned JSON dump (optionally including evals or soft-deleted games) from **Settings → Backup & Export**.

---

## 6. Opening Repertoire, Weaknesses & Progress

- **Repertoire (F1):** Build White and Black opening trees (manual entry or PGN import), check game deviations against your repertoire, and track accuracy by line.
- **Weaknesses (F2):** Aggregates confirmed tactical/positional motifs on your own moves only. To prevent misleading claims from small samples, CHESSLAB requires **≥ 20 analysed games**, **≥ 5 occurrences**, and **≥ 3 distinct games** before labelling a pattern as a `"weakness"`; smaller samples display honestly as `"too little data"` with raw counts.
- **Progress Report (F5 / F7 / Comparisons / Opponents):** Compares current vs preceding windows (`Last N games`, `Last N days`, `All time`), excludes undated games (reporting the exact excluded count), flags mixed analysis-profile runs, breaks down **Opening / Middlegame / Endgame** performance, reports **Time Trouble (F7)** (excluding daily/correspondence games and never inventing missing clocks), compares two games side by side, summarizes stored games against specific opponents, and exports a Progress Report PDF offline.

---

## 7. Training & Spaced-Repetition Puzzles

- **Puzzle generation (F3):** Extracts puzzles automatically from your own blunders/mistakes/missed wins during analysis and verifies solutions with Stockfish 19.
- **Solver & SM-2 scheduling:** Practice due puzzles locally. Difficulty and next review intervals update via SM-2 spaced repetition, logged to `activity_log` for training statistics and the calendar streak view.

---

## 8. Offline Operation & Optional Syzygy Tablebases

- **Strict offline guarantee:** The app ships with no `http`, `updater`, or `fs` Tauri plugins, no remote fonts, no CDNs, and a strict Content Security Policy (`default-src 'self'`; `connect-src ipc: http://ipc.localhost https://ipc.localhost` only). All core features work with networking disconnected.
- **Optional Syzygy tablebases (F6, manual download only):**
  - Open **Settings → Syzygy Tablebases**, browse to a local directory containing `.rtbw` / `.rtbz` files, and click **Scan**.
  - CHESSLAB never downloads tablebases automatically.
  - Approximate disk sizes: **3–5 piece** (~1 GB, practical for most desktops), **6 piece** (~150 GB, SSD recommended), **7 piece** (multi-TB, impractical for home use).
  - Exact results are labeled **"Tablebase (exact)"**; positions outside available tables, with castling rights, or missing DTZ fall back honestly and label engine results **"Engine estimate"** (WDL-only sets are flagged clearly).
  - *Verification caveat:* Automated scanner/error/DTZ-logic tests pass on Linux, while probing genuine external `.rtbw`/`.rtbz` files awaits local tablebase files.

---

## 9. Backup, Restore & Data Location

CHESSLAB deliberately separates your user data folder from the app bundle ID (`app.chesslab.desktop`):
- **Windows 11:** `%LOCALAPPDATA%\ChessLabData\`
- **Linux dev builds:** `$XDG_DATA_HOME/ChessLabData/` (defaults to `~/.local/share/ChessLabData/`)

Inside `ChessLabData/`:
- `chesslab.db` — primary SQLite database (`WAL`, `synchronous=FULL`)
- `backups/` — standalone verified SQLite snapshots (`.db` + `.manifest.json`)
- `logs/` — rotating, redacted diagnostic logs
- `screenshots/` — saved screenshot import assets

### Backup features
- **Quick DB snapshot (Settings → General & Diagnostics):** Creates a verified single-file `.db` backup + `.manifest.json` (SHA-256, `integrity_check`, `foreign_key_check`, row counts). Backup reminders trigger when you have games and either **14 days** have passed since the last backup or **25 new games** have been added. Automatic snapshots (`auto_migration`, `auto_restore`, `auto_bulk_delete`) prune to the newest 5; manual backups are never auto-pruned.
- **Full `.clbackup` archive (Settings → Backup & Export):** Bundles the verified SQLite snapshot, `manifest.json`, and optional `screenshots/` and `repertoires.json` into a `.clbackup` zip archive. Restore verifies SHA-256, SQLite integrity, schema version (refusing downgrade), and zip safety (rejecting traversal/symlinks/duplicates/size bombs), creates an `auto_restore` safety backup first, and rolls back cleanly if swap verification fails.
- **Best practice:** Copy `.clbackup` files periodically to a second drive or external backup location.

---

## 10. Updates & Uninstall

- **Updating:** Install a newer CHESSLAB release over the existing version (bundle ID `app.chesslab.desktop` remains unchanged). On first launch after an upgrade, CHESSLAB verifies `PRAGMA user_version` and creates a verified `auto_migration` backup before applying any schema migration. Downgrading to an older app against a newer database is refused safely without touching `chesslab.db`.
- **Uninstalling:** Uninstalling removes the application binaries only. **`ChessLabData` is preserved** so your games, analyses, puzzles, notes, and backups remain intact if you reinstall later. Delete `ChessLabData` manually only if you truly want to erase your data.

---

## 11. Limitations & Troubleshooting / Recovery

### Known v1 Limitations
- No live-game assistance, no online play, no cloud sync, no account login, and no mobile app.
- Non-standard chess variants are skipped during import as unsupported.
- "ChessLab accuracy" and "ChessLab classification" use open, documented formulas (`docs/METRICS.md` / `docs/SPEC.md` Part 5 & Part 11) and will differ from Chess.com's proprietary Game Review metrics.
- Advanced Classification & Time Trouble JSON thresholds can be edited and saved in **Settings → Classification & Time Trouble**; re-run zero-engine reclassification on analysed games if you want existing runs updated with new thresholds.
- 3D boards, skewed phone camera photos, and non-Latin OCR move lists are out of scope for unattended import.

### Troubleshooting & Recovery
- **Corrupt database or downgrade warning at launch:** CHESSLAB opens the **Database Recovery** screen without overwriting `chesslab.db`. Check `backups/` inside `ChessLabData` for the latest valid snapshot (or an `auto_migration` / `auto_restore` backup), verify it, and restore from a known-good `.clbackup` or `.db` file.
- **Engine missing / quarantined by antivirus:** If Windows Defender or antivirus quarantines Stockfish 19, inspect the warning, verify the installer/binary SHA-256 checksum, restore or add an exclusion if trusted, or point **Settings → Engine → Custom UCI executable path** to a verified local Stockfish 19 binary.
- **Engine repeatedly crashes (3 crashes in 5 minutes):** The queue pauses safely with a typed error. Check `logs/` in `ChessLabData`, lower **Threads** or **Hash (MB)** if RAM/CPU-constrained, and click **Restart** in **Settings → Engine**.
- **Diagnostics & Licences:** Open **Settings → General & Diagnostics** to inspect version, data path, DB health, run an explicit SQLite integrity check, or browse bundled third-party licence texts under **About → Licences**.
