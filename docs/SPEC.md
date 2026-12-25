# CHESSLAB: Master Development Prompt for Google Antigravity

> **How to use this file (for the human owner)**
> 1. Create an empty folder `chesslab`, run `git init` in it, and save this file as `docs/SPEC.md`.
> 2. Do **not** paste it into `AGENTS.md`. Antigravity limits the size of rule files.
> 3. Open the folder in Antigravity, choose Planning mode, and send:
>
> ```
> Read docs/SPEC.md completely. It is the authoritative specification for this project.
> Do Phase 0 only. First show me your implementation plan and wait for approval.
> Do not write feature code for later phases.
> ```
>
> 4. For every later session send:
>
> ```
> Read AGENTS.md, PROJECT_STATUS.md and the parts of docs/SPEC.md relevant to the next
> unfinished task. State the task ID, plan it, implement it, test it, update
> PROJECT_STATUS.md, commit, and stop.
> ```
>
> The free Antigravity tier has a weekly agent quota, so one task per session and a commit after each task matter.

---

# PART 0. INSTRUCTIONS TO THE AGENT

You are building CHESSLAB, a real Windows 11 desktop application for one chess player who will use it for years. This document is the source of truth.

## 0.1 Hard rules

1. Inspect the existing project before changing anything. Never rewrite working code without a stated reason.
2. Work on one roadmap task at a time (Part 17). Do not build the whole application in one operation.
3. A feature is **done** only when its logic works, its automated tests pass, the app builds, and its acceptance criteria are met. A screen with no working logic is not done.
4. No placeholder, mock or sample data may ever appear as the user's data. No fake statistics, no hard-coded evaluations.
5. No cloud service, paid API, telemetry, login, remote font, CDN asset or external AI model at runtime.
6. Every chess evaluation comes from real Stockfish or a Syzygy tablebase. Rules code may detect patterns but never invents an evaluation.
7. Before adding a dependency, check its current version and licence, record both in `docs/DECISIONS.md`, and pin it with a lockfile. Do not rely on remembered API signatures; read the installed version's documentation.
8. If something in this spec proves impossible or wrong, stop, explain with evidence, propose an alternative, and record the decision. Never silently drop a requirement.
9. Never delete or modify the user's data directory during development or testing. Tests use temporary directories.
10. Commit after every passing task. Never report a test as passed unless you ran it and saw the output.

## 0.2 Persistent documents (create in Phase 0, keep current)

| File | Content |
|---|---|
| `AGENTS.md` | Short standing rules, commands, folder map. Under 10,000 characters. Points to `docs/SPEC.md`. |
| `PROJECT_STATUS.md` | Current phase and task; completed, in progress and pending features; known bugs; latest test results with date and command; build and installer status; next exact step. |
| `docs/CHECKLIST.md` | Every task ID from Part 17 and every acceptance criterion from Part 18 as checkboxes. |
| `docs/DECISIONS.md` | Numbered architecture decision records. |
| `docs/METRICS.md` | Definition of every displayed number (Part 11). |
| `docs/ARCHITECTURE.md` | Module boundaries, data flow, command and event contracts. |
| `docs/USER_GUIDE.md` | Install, import, analyse, train, back up, restore, update, limitations. |
| `docs/LICENSING.md`, `THIRD_PARTY_NOTICES.md` | Part 15. |

A new session must be able to continue from these files alone.

---

# PART 1. PRODUCT VISION

CHESSLAB is a private, local-first personal chess coach for Windows 11. It imports the owner's games, analyses every move with Stockfish, explains mistakes and missed chances, turns them into training, and builds an evidence-based picture of strengths and weaknesses over years of play. It costs nothing to build or run.

**Non-negotiable:** local-first; free; no subscription; no paid API; no cloud backend; no hosting; no mandatory login; no external AI dependency; genuine engine; permanent local data; works with no internet after installation; proper Windows desktop app with an installer; updates never lose data.

**Not goals for v1:** playing online, multi-user accounts, cloud sync, mobile apps, chess variants (import them as "unsupported" and skip; Chess960 is a future item), live assistance during a game in progress (CHESSLAB is for finished games and study only; engine help during live games breaks the rules of chess sites).

## 1.1 Conflicts in the requirements and how they are resolved

| Conflict | Resolution |
|---|---|
| "Chess.com-style review" vs Chess.com's private algorithms | Use a documented, open method. Label results "ChessLab accuracy" and "ChessLab classification". State that they will differ from Chess.com. |
| "Reconstruct the game from screenshots" vs invisible history | Reconstruct only what is visible. Otherwise offer position analysis. |
| "Explain every mistake" without AI | Explain only what rules plus engine lines can prove; otherwise show the line and say no reliable explanation was found. |
| Offline installer vs smaller download | Choose offline; accept a larger installer. |
| Screenshot import is important but hard | Full requirement kept, built in Phase 7. FEN and manual board setup cover the need earlier. |
| "Start training" before puzzles exist or data exists | Show an honest empty state explaining what is needed. |
| Installer listed last | Build a minimal installer in Phase 1 and smoke-test it every phase. |

---

# PART 2. ARCHITECTURE

## 2.1 Final stack

| Layer | Choice |
|---|---|
| Shell | Tauri 2 |
| UI | React, TypeScript (strict), Vite |
| Board | `chessground` (Lichess board component) + `chess.js` for in-UI legal-move hints |
| Charts | Recharts |
| Core logic | Rust |
| Authoritative chess rules | `shakmaty`, PGN parsing with `pgn-reader`, tablebases with `shakmaty-syzygy` |
| Database | SQLite through `rusqlite` with the bundled SQLite feature, `rusqlite_migration` or equivalent |
| Engine | Native Stockfish Windows executable, bundled, driven over UCI by Rust |
| Image processing | Rust `image` + `imageproc` |
| Piece recognition | Template matching, then a small ONNX classifier run with `tract-onnx` |
| OCR | `tesseract.js` in a web worker with all files bundled |
| PDF | `pdfmake` with bundled fonts |
| App licence | GPL-3.0-or-later |

## 2.2 Justification

* **Tauri 2 over Electron:** uses the WebView2 runtime already in Windows 11 instead of shipping a browser, so memory and installer size are lower; Rust is a good place to supervise a child process and own the database. Electron's advantage is all-TypeScript development. Cost of choosing Tauri: Rust compile errors and a C++ toolchain on the development machine. Accept it.
* **Native Stockfish over WebAssembly:** full multithreading, large hash, tablebase file access, and no browser isolation restrictions.
* **SQLite over IndexedDB:** real schema, migrations, transactions, integrity checks, backup, and it lives outside the web view.
* **No Python:** it would add a second runtime to bundle. Python is allowed only as a developer-time tool to train the piece classifier.
* **No OpenCV in the shipped app:** digital screenshots are axis-aligned boards, so grid detection and a four-corner homography in `imageproc` are enough, and OpenCV bindings are a fragile Windows build dependency. If Phase 7 accuracy gates fail for photographed screens, add OpenCV then and record the decision.
* **`tract` over ONNX Runtime:** pure Rust, no extra DLL, adequate for 64 tiny images.
* **Two chess libraries:** `shakmaty` in Rust is the authority for everything stored or analysed; `chess.js` only helps the board react instantly. Every stored move is validated by Rust. A differential test compares both on thousands of positions. `chess.js` is not used for PGN import.
* **GPL-3.0 for the whole app:** `chessground` and the `shakmaty` family are GPL, and Stockfish is GPLv3. For a personal project this costs nothing and keeps licensing simple.

## 2.3 Process and module design

```
React UI  <- typed commands and events ->  Rust core
                                            ├─ db (single writer thread, read pool)
                                            ├─ pgn / chess
                                            ├─ engine actor -> stockfish.exe (one child)
                                            ├─ analysis queue
                                            ├─ classify / motifs / explain / phase
                                            ├─ stats / patterns / puzzles / repertoire
                                            └─ vision (screenshots)
```

The UI never touches the database, filesystem or engine directly. No long work runs on the UI thread or blocks the Tauri main thread. Generate TypeScript types from Rust types (for example with `ts-rs` or `specta`) so the contract cannot drift.

## 2.4 Directory structure

```
chesslab/
  AGENTS.md  PROJECT_STATUS.md  LICENSE  THIRD_PARTY_NOTICES.md
  docs/
  src/                     # React
    app/ components/ features/{dashboard,import,library,review,board,training,
      repertoire,progress,patterns,vision,settings}/ lib/ styles/
  src-tauri/
    src/{commands,db,chess,pgn,engine,analysis,classify,motifs,explain,
      stats,puzzles,repertoire,tablebase,vision,backup}/
    migrations/  resources/{engine,openings,ocr,models,licenses}/  capabilities/
    tauri.conf.json
  tests/{fixtures/{pgn,positions,screenshots},e2e}/
  tools/                   # developer scripts, classifier training
```

## 2.5 Development prerequisites

Git, Node LTS, Rust stable (MSVC target), Visual Studio C++ Build Tools, WebView2. Verify each in Phase 0. The end user needs none of them.

---

# PART 3. FUNCTIONAL REQUIREMENTS

## 3.1 Identity setup

On first run, ask for the owner's usernames on each platform (several allowed). These determine which colour "I" played in each game. If no name matches, ask per game or per batch. Games where the owner's colour is unknown are stored and analysable but excluded from personal statistics.

## 3.2 Dashboard

Show: total imported, analysed, pending; win, loss, draw percentage; average accuracy; average centipawn loss; total blunders, mistakes, inaccuracies, brilliant moves, best moves (the owner's moves only); most common weakness (only above the evidence threshold, else "Not enough data"); recent games; recent performance; improvement trends; training progress.

Quick actions: Import PGN, Import screenshot, Analyse a game, Open library, Continue unfinished analysis, Start training.

Empty state: zero games shows an import invitation and dashes, never zeros dressed up as results and never sample data. Actions not yet available are disabled with a reason.

## 3.3 PGN import

* File picker, drag and drop, and pasted text. Multiple games per file.
* Chess.com and Lichess exports: player names, ratings, date and UTC time, result, time control, `[%clk]`, `[%eval]` (stored as foreign data, never used as ChessLab analysis), ECO and opening tags, comments, NAGs, recursive variations, `SetUp`/`FEN` games.
* Parse as a stream. Each game is validated move by move from its own start position and imported in its own transaction; one bad game never aborts the batch.
* Encoding: UTF-8 with or without BOM, falling back to Windows-1252.
* A malformed game is reported with game number, move number, offending token and reason. Never auto-"repair" a move. Keep the raw text so the user can edit and retry.
* Keep the original PGN text byte-for-byte; also generate a normalised PGN.
* Summary: found, imported, exact duplicates, possible variants, unsupported variants, failed.
* Successful games are saved automatically.

**Duplicate detection**

* `moves_hash` = SHA-256(start FEN + UCI mainline).
* `identity_hash` = SHA-256(moves_hash, lower-cased players, date, UTC time, result, site/link).
* Same `identity_hash` and same normalised content: skip.
* Same `identity_hash` but different annotations, variations or clocks: offer **keep existing / merge clocks and comments / import as separate version**.
* Same `moves_hash` only (short games repeat): flag as possible duplicate and let the user decide.
* A deliberate separate version is linked by `version_group_id`; statistics count only the version marked primary.

## 3.4 Manual input

FEN; PGN; SAN move list; UCI move list; interactive board; drag pieces to build a position; set side to move, castling rights, en passant square and counters. Validate legality (one king each, side not to move not in check, no pawns on the first or eighth rank, plausible castling and en passant) and explain any rejection.

## 3.5 Screenshot import

See Part 8.

## 3.6 Interactive analysis board

Full legal rules; drag and click; legal destination dots; move list; previous, next, first, last; click any move; flip; check and checkmate indication; castling; en passant; promotion chooser; right-drag arrows and square highlights; show and copy FEN; copy PGN; live engine lines (toggle) and evaluation bar.

Three visually distinct trees: **original game** (immutable), **engine line** (temporary), **user variation** (saved only on request, in its own table). "Return to game" is always visible. Exploring never changes the stored PGN.

## 3.7 Game library

Virtualised, paginated table. Store everything in Part 6. Search (player, opening, notes); filter by date range, opening/ECO, result, colour, platform, time control, has blunders, analysis status, tag; sort by any column; bulk selection; delete one or many with confirmation and a 30-day recycle bin (soft delete; recycled games are excluded from all statistics and training); permanent delete from the bin; re-importing a recycled game offers to restore it; puzzles from recycled games are suspended, and permanent delete asks whether to remove them too; PGN export (selection or all; original or annotated); backup and restore.

## 3.8 The seven improvement features (all mandatory)

**F1. Personal opening repertoire.** Separate White and Black repertoires. Import repertoire PGN with variations; build and edit a tree by playing moves; mark preferred moves; store notes and responses to common opponent moves. Nodes are keyed by position (FEN without move counters) so transpositions join. Compare each game with the repertoire of the owner's colour: record the first deviation and whether the owner or the opponent left the book. Show per line: games, win, draw, loss percentage, average opening accuracy, most frequent variations, common deviations, weak lines (only with at least 5 games).

**F2. Blunder pattern detector.** Aggregate motif tags over all analysed games: knight forks, other forks, pins, skewers, discovered attacks, double attacks, hanging pieces, back rank, missed mates, king safety, pawn structure, poor exchanges, material miscalculations, missed defensive moves. Weakness dashboard shows count, games affected, rate per 100 own moves, total expected points lost, trend, and clickable evidence positions. A pattern is called a weakness only with at least 20 analysed games and 5 occurrences across 3 different games. A trend needs 20 games on each side of the comparison. Below that, show raw counts labelled "too little data".

**F3. Mistake-to-puzzle converter.** See Part 10.

**F4. Game swing graph.** White-perspective winning chance (0 to 100) by ply, with a centipawn/mate tooltip. Markers for blunders, mistakes, missed wins and critical moments (swing of 0.20 or more, or crossing between losing/equal/winning). Click jumps the board to that move. Partial analysis shows gaps, never interpolated values.

**F5. Progress report.** Windows: last 10, 50, 100 games; last 7, 30, 90 days; all time; each compared with the immediately preceding window of equal size. Metrics: accuracy, ACPL, win rate, blunders, mistakes, inaccuracies (per game and per 100 moves), opening, middlegame and endgame performance, opening results. Filter by platform, time control and colour. Always show the sample size.

**F6. Syzygy tablebases.** The user points to a local folder. The app scans which tables exist. Nothing is downloaded automatically. Pass the folder to Stockfish (`SyzygyPath`) and also probe with `shakmaty-syzygy` to show exact WDL and DTZ. Label results **"Tablebase (exact)"** versus **"Engine estimate"**. Account for the fifty-move rule ("cursed win", "blessed loss") and do not probe positions with castling rights. Indicate when DTZ files are missing and only WDL is known. Guidance text: the 3–5 piece set is about 1 GB; the 6 piece set is roughly 150 GB; 7 piece is many terabytes and impractical for home use.

**F7. Time trouble analysis.** Parse remaining time from `[%clk]`. `spent = previous own clock − current clock + increment` (first move uses the base time); negative or nonsensical values become NULL. Daily/correspondence controls are excluded. Default time trouble: remaining ≤ max(10% of base, 20 seconds), configurable. Report mistake rates and accuracy inside versus outside time trouble, time spent by phase, very fast blunders, and long thinks. Without clocks show "No clock data for this game". Never estimate clocks.

## 3.9 Supplementary features

| Feature | Decision |
|---|---|
| A. Move and position notes | v1 (Phase 3) |
| B. Critical position bookmarks | v1 (Phase 3 store, Phase 8 study view) |
| G. Game replay with classifications and eval | v1 (Phase 2) |
| I. Material balance chart | v1 (Phase 4) |
| J. Position explorer (any FEN) | v1 (Phase 1) |
| K. Batch analysis | v1 (Phase 2) |
| L. Analysis queue with priority, pause, resume | v1 (Phase 2) |
| M. Saved custom engine variations and comments | v1 (Phase 3) |
| E. Chess journal | Phase 8 |
| C. Compare two games (shared opening moves, divergence, accuracy and mistakes side by side) | Phase 8 |
| F. PDF game and progress reports | Phase 8 |
| H. Opponent analysis (only from stored games, with sample size) | Phase 8 |
| D. Training calendar | Phase 8 (activity is logged from Phase 5) |

**Future, after v1 (do not build unasked):** optional, off-by-default online fetch of the owner's games from Chess.com and Lichess public APIs; Chess960; extra board and piece themes; a second engine.

---

# PART 4. STOCKFISH INTEGRATION

## 4.1 Binary

Use the latest stable official Stockfish release at build time (Stockfish 19, released 5 September 2026, at the time of writing). Use the official Windows x86-64 universal build from the official GitHub release or stockfishchess.org. It is on the order of 100 MB. Record URL, version and SHA-256 in `resources/engine/manifest.json`; verify the hash at build time. Bundle it as a resource and do not download at runtime. Settings may let the user select a different UCI executable, with a warning and a handshake test.

## 4.2 Process management

* Exactly one engine process, owned by one Rust actor task. All requests go through its channel.
* Spawn with `tokio::process`, no console window (`CREATE_NO_WINDOW`), piped stdin/stdout/stderr, assigned to a Windows Job Object with kill-on-close so no orphan survives a crash.
* The frontend has no permission to spawn processes.
* Read stdout line by line on a dedicated task. Parse tolerantly: ignore unknown tokens.

## 4.3 State machine

`Stopped → Starting → Idle → Configuring → Searching → Stopping → Idle`, plus `Failed`.

1. Send `uci`; read `id name` and options; wait for `uciok` (10 s).
2. `setoption` Threads, Hash, MultiPV, SyzygyPath, UCI_ShowWDL if present.
3. `isready` → `readyok` (60 s, hash allocation can be slow).
4. `ucinewgame` when switching games, then `isready`.
5. `position startpos moves ...` or `position fen <start> moves ...`. Send the move history so repetitions are seen.
6. `go nodes N` | `go depth D` | `go movetime T` | `go infinite` (live board only), optionally with `searchmoves`.
7. Collect `info` lines: depth, seldepth, multipv, `score cp|mate`, lowerbound/upperbound, nodes, nps, time, tbhits, pv. Keep the last **exact** (non-bound) line per MultiPV index from the deepest complete iteration.
8. Finish on `bestmove` (handle `(none)`).

## 4.4 Stale output protection

UCI output carries no request ID, so ordering is the protection:

* Never send `position` or `go` while a search is active.
* To cancel: send `stop`, **consume everything until that search's `bestmove`**, discard the result, then `isready`/`readyok`, then start the next job.
* Each job has a generation number and position key; events to the UI carry both and the UI ignores mismatches.
* Validate that every PV move is legal in the job's position. If not, treat it as a protocol fault and restart the engine.

## 4.5 Failure handling

* No `bestmove` within the expected limit plus margin: send `stop`; if nothing within 5 s, kill and restart.
* Unexpected exit: restart, retry the same position once; on second failure mark it failed, record stderr in the log, continue the queue. Three crashes in five minutes stops the queue with a clear message.
* Missing or blocked executable (for example quarantined by antivirus): show the path and the fix; the rest of the app stays usable.
* On app close: stop, `quit`, wait 2 s, kill. Completed positions are already saved.

## 4.6 Priority

Interactive board analysis preempts the batch queue at a position boundary or immediately by stopping the current search (that position is redone later). The batch resumes when the board is idle. Identical queued requests are merged.

## 4.7 Profiles

| Profile | Per-position limit | MultiPV |
|---|---|---|
| Quick | 300,000 nodes | 2 |
| **Deep (default)** | 2,000,000 nodes | 3 |
| Maximum | 12,000,000 nodes | 4 |
| Custom | depth, time or nodes | 1–8 |

Node limits give comparable strength across machines. These numbers are starting values: benchmark in Phase 1, adjust so a 40-move game in Deep is reasonable on the owner's PC, and record it. Never show a time estimate that was not measured.

Hardware defaults: Threads = clamp(logical processors / 2, 1, logical − 1); Hash = clamp(total RAM / 16, 64 MB, 1024 MB). User can change both, search depth, time and number of lines.

## 4.8 Cache

Key = SHA-256 of: FEN (pieces, side, castling, legal en passant), halfmove clock, hash of prior positions since the last irreversible move, engine name and version, binary SHA-256, limit type and value, MultiPV, `searchmoves`, tablebase set identifier. Store Threads and Hash as metadata. A cached result from a stronger profile may be offered but is labelled with its own settings and never mixed silently into one run. Only completed searches are cached.

Raw engine results and classifications are separate tables, so thresholds can change and games can be reclassified without re-running the engine (`classifier_version`).

Pause and resume works at position granularity: an interrupted search restarts that one position. Multithreaded search is not deterministic; tests that need determinism use Threads=1 and a fresh hash.

---

# PART 5. EVALUATION, CLASSIFICATION, MOTIFS, EXPLANATIONS

## 5.1 Perspective (most important correctness rule)

UCI `score` is from the point of view of **the side to move in the searched position**.

```
white_cp = (side_to_move == White) ?  uci_cp : -uci_cp
mover_cp = (mover == White)        ?  white_cp : -white_cp
```

Store White-perspective values only. Convert to mover perspective only inside classification. Encode this in types (for example `WhiteScore` and `MoverScore` newtypes) so they cannot be compared by accident.

## 5.2 Expected score

```
E(cp)    = 1 / (1 + exp(-0.00368208 * clamp(cp, -1000, 1000)))     # Lichess's published curve
E(mate)  = 1 if the mover mates, 0 if the mover gets mated
terminal: delivered checkmate = 1; stalemate or dead draw = 0.5
```

Use this instead of Stockfish's WDL numbers for classification: WDL is calibrated to engine-strength play.

## 5.3 Loss of a move

For position P before the move, with m the played move:

1. Search P with the profile and MultiPV.
2. `best` = PV1. If m is among the lines, `played` = its score. Otherwise search P again with `searchmoves m` under the same limit.
3. `loss = max(0, E(best) − E(played))` in the mover's perspective.
4. `cpl = max(0, cp(best) − cp(played))`, with each value clamped to ±1000 and mate mapped to ±1000.

Comparing both moves from the **same position** avoids noise between two separate searches. The next position's search is used for the graph, not for the loss. If `searchmoves` returns a score above `best`, set best = played.

## 5.4 Classification

Apply in this order; first match wins. All thresholds live in a versioned config file editable in Advanced Settings, with "Reset to defaults".

1. **Book:** the resulting position is in the opening database (or the owner's repertoire), all earlier moves were book, and loss ≤ 0.05. The loss is still stored.
2. **Forced:** only one legal move. Shown as Best with a "forced" tag; excluded from accuracy and counts.
3. **Brilliant:** all of:
   * loss ≤ 0.02;
   * a real sacrifice: after m, static exchange evaluation shows the opponent can win at least 2 points net from a knight, bishop, rook or queen that m moved or deliberately left en prise (count material won by m itself);
   * the material is not trivially regained on the next move in the accepted line;
   * E(played) ≥ 0.50;
   * the best non-sacrificing alternative is below 0.95 (not already trivially winning);
   * confirmed by one verification search with four times the node budget.
4. **Great:** m is PV1, not an obvious recapture or only legal check evasion, E(best) − E(second) ≥ 0.15, and the second move falls into a worse band (losing < 0.35 ≤ equal ≤ 0.65 < winning).
5. **Missed win:** E(best) ≥ 0.80 (or a forced mate), E(played) ≤ 0.65, loss ≥ 0.15. If the opponent's previous move lost ≥ 0.10, also tag "missed opportunity".
6. **Best:** m is PV1 or loss ≤ 0.002.
7. **Excellent:** loss ≤ 0.02.
8. **Good:** loss ≤ 0.05.
9. **Inaccuracy:** loss ≤ 0.10.
10. **Mistake:** loss ≤ 0.20.
11. **Blunder:** loss > 0.20.

The loss bands follow the cut-offs Chess.com publishes; Chess.com also adjusts for player rating and uses private rules, so results will differ.

**Mate tags** (in addition to the class): `missed_mate` (had a forced mate, played move has none), `allowed_mate` (now getting mated and was not before), `slower_mate` (no penalty). If already lost and every move is losing, small differences are not blunders; E handles this.

## 5.5 Accuracy

```
d = 100 * loss                                    # percentage points
move_acc = clamp(103.1668 * exp(-0.04354 * d) - 3.1669, 0, 100)     # Lichess's published formula
game_acc = (arithmetic_mean + harmonic_mean) / 2  # over the player's non-book, non-forced moves;
                                                  # floor each value at 1 for the harmonic mean
```

The aggregation is ChessLab's own. Label it so.

## 5.6 Per-move record

Actual move, best move, evaluation before and after, loss, CPL, classification, tags, alternative lines, depth and nodes, explanation.

## 5.7 Tactical and positional detection

Build a small verified toolkit on `shakmaty`: attackers/defenders, x-rays, static exchange evaluation (SEE), legal-move awareness for pinned defenders.

| Tag | Definition |
|---|---|
| Hanging piece | After m, SEE for the opponent against a piece is positive |
| Missed capture | Best move captures with positive SEE; m does not |
| Missed/allowed mate | From mate scores |
| Missed winning move | Missed-win class |
| Fork / double attack | One move creates two or more threats (king, higher-value or undefended targets) |
| Pin | Piece on a line to a more valuable piece or king (absolute/relative) |
| Skewer | Valuable front piece must move, exposing one behind |
| Discovered attack | Moving a piece opens a friendly slider's attack |
| Back rank | Mate or major material threat along the back rank against a boxed king |
| Missed defence | Best move stops an opponent threat found by the line after m |
| King safety | Change in pawn shield, open files near king, attackers in king zone |
| Pawn structure | New isolated, doubled, backward or passed pawns |
| Bad exchange | Capture sequence that loses material or enters a clearly worse ending |
| Endgame error | Error in an endgame-phase position; tablebase WDL change if available |
| Positional inaccuracy | Loss with no material or mate change within the line |

A tactical tag may be attached to a mistake **only if the engine line shows the consequence** (material actually won or mate) within the PV, up to 8 plies, with quiet-position material counting. Store the evidence: squares, pieces, line, confidence (`confirmed` or `possible`). Only `confirmed` tags feed statistics. Run the same detectors on the best line to tag **missed** chances separately from **allowed** ones (for example missed fork versus allowed fork).

## 5.8 Explanation engine

For every Inaccuracy, Mistake, Blunder and Missed win produce:

1. What you played.
2. What you should have played.
3. Why yours was weaker (change in winning chance and material).
4. What the opponent can now do (the actual PV in SAN).
5. The idea you missed (only from confirmed tags).
6. How the position changes.
7. What to learn (a short fixed lesson per tag).

Sentences are templates filled from structured evidence. No free-form claims. If no confirmed tag exists, say: "No clear tactical reason was detected. The engine prefers this line:" and show it. Use plain language for an intermediate player. Snapshot-test the templates against curated positions.

---

# PART 6. DATABASE

## 6.1 Location and settings

`%LOCALAPPDATA%\ChessLabData\chesslab.db` (plus `backups\`, `logs\`, `screenshots\`).

This folder is deliberately **different** from the install folder and from the Tauri bundle-identifier folder. Tauri's NSIS uninstaller offers a "delete application data" option that removes the identifier folders; the user's games must not be in them.

Pragmas: `foreign_keys=ON`, `journal_mode=WAL`, `synchronous=FULL`, `busy_timeout=5000`. One writer. Never place the live database in a cloud-synced folder. Allow only one app instance.

## 6.2 Schema (migration 0001)

```sql
CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);

CREATE TABLE identities (
  id INTEGER PRIMARY KEY, platform TEXT NOT NULL,
  username TEXT NOT NULL COLLATE NOCASE, UNIQUE(platform, username));

CREATE TABLE import_batches (
  id INTEGER PRIMARY KEY, source TEXT NOT NULL, file_name TEXT,
  created_at TEXT NOT NULL, found INTEGER DEFAULT 0, imported INTEGER DEFAULT 0,
  duplicates INTEGER DEFAULT 0, failed INTEGER DEFAULT 0, errors_json TEXT);

CREATE TABLE games (
  id INTEGER PRIMARY KEY, uuid TEXT NOT NULL UNIQUE,
  original_pgn TEXT NOT NULL, normalized_pgn TEXT NOT NULL, start_fen TEXT NOT NULL,
  white TEXT, black TEXT, white_elo INTEGER, black_elo INTEGER,
  played_date TEXT, utc_time TEXT,
  result TEXT NOT NULL CHECK (result IN ('1-0','0-1','1/2-1/2','*')),
  termination TEXT,
  user_color TEXT CHECK (user_color IN ('white','black')),
  platform TEXT, site_link TEXT, time_control TEXT, base_seconds INTEGER, increment_seconds INTEGER,
  eco TEXT, opening_name TEXT, ply_count INTEGER NOT NULL,
  import_source TEXT NOT NULL, batch_id INTEGER REFERENCES import_batches(id),
  moves_hash TEXT NOT NULL, identity_hash TEXT NOT NULL, content_hash TEXT NOT NULL,
  version_group_id TEXT, is_primary INTEGER NOT NULL DEFAULT 1,
  analysis_status TEXT NOT NULL DEFAULT 'none'
    CHECK (analysis_status IN ('none','queued','partial','complete','failed')),
  current_run_id INTEGER,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, deleted_at TEXT,
  UNIQUE(identity_hash, content_hash));

CREATE TABLE game_tags (
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  name TEXT NOT NULL, value TEXT NOT NULL, PRIMARY KEY (game_id, name));

CREATE TABLE moves (
  game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL, san TEXT NOT NULL, uci TEXT NOT NULL,
  fen_before TEXT NOT NULL, position_key TEXT NOT NULL,
  clock_after_ms INTEGER, time_spent_ms INTEGER, comment TEXT, nags TEXT,
  material_white INTEGER, material_black INTEGER,
  PRIMARY KEY (game_id, ply));

CREATE TABLE engine_evals (
  cache_key TEXT PRIMARY KEY, fen TEXT NOT NULL, engine_name TEXT NOT NULL,
  engine_sha256 TEXT NOT NULL, limit_type TEXT NOT NULL, limit_value INTEGER NOT NULL,
  multipv INTEGER NOT NULL, searchmoves TEXT, tb_set TEXT, threads INTEGER, hash_mb INTEGER,
  depth INTEGER, nodes INTEGER, lines_json TEXT NOT NULL, bestmove TEXT, created_at TEXT NOT NULL);

CREATE TABLE analysis_runs (
  id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  profile TEXT NOT NULL, settings_json TEXT NOT NULL, engine_name TEXT NOT NULL,
  classifier_version INTEGER NOT NULL,
  status TEXT NOT NULL CHECK (status IN ('running','paused','partial','complete','failed')),
  white_accuracy REAL, black_accuracy REAL, white_acpl REAL, black_acpl REAL,
  started_at TEXT NOT NULL, finished_at TEXT);

CREATE TABLE move_analysis (
  run_id INTEGER NOT NULL REFERENCES analysis_runs(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL, eval_before_key TEXT, eval_played_key TEXT,
  before_cp_white INTEGER, before_mate_white INTEGER,
  after_cp_white INTEGER, after_mate_white INTEGER,
  best_uci TEXT, loss REAL, cpl INTEGER, move_accuracy REAL,
  classification TEXT, phase TEXT CHECK (phase IN ('opening','middlegame','endgame')),
  is_critical INTEGER DEFAULT 0, explanation_json TEXT,
  PRIMARY KEY (run_id, ply));

CREATE TABLE motifs (
  id INTEGER PRIMARY KEY, run_id INTEGER NOT NULL REFERENCES analysis_runs(id) ON DELETE CASCADE,
  ply INTEGER NOT NULL, tag TEXT NOT NULL,
  confidence TEXT NOT NULL CHECK (confidence IN ('confirmed','possible')),
  evidence_json TEXT NOT NULL);

CREATE TABLE analysis_jobs (
  id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  profile_json TEXT NOT NULL, priority INTEGER NOT NULL DEFAULT 0,
  status TEXT NOT NULL CHECK (status IN ('queued','running','paused','done','failed','cancelled')),
  next_ply INTEGER NOT NULL DEFAULT 0, attempts INTEGER NOT NULL DEFAULT 0,
  last_error TEXT, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);
CREATE UNIQUE INDEX one_active_job ON analysis_jobs(game_id)
  WHERE status IN ('queued','running','paused');

CREATE TABLE notes (
  id INTEGER PRIMARY KEY, game_id INTEGER REFERENCES games(id) ON DELETE CASCADE,
  ply INTEGER, fen TEXT, body TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL);

CREATE TABLE bookmarks (
  id INTEGER PRIMARY KEY, game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  ply INTEGER, fen TEXT NOT NULL, title TEXT, created_at TEXT NOT NULL);

CREATE TABLE user_variations (
  id INTEGER PRIMARY KEY, game_id INTEGER NOT NULL REFERENCES games(id) ON DELETE CASCADE,
  from_ply INTEGER NOT NULL, moves_uci TEXT NOT NULL, comment TEXT,
  origin TEXT NOT NULL CHECK (origin IN ('user','engine')), created_at TEXT NOT NULL);

CREATE TABLE journal_entries (
  id INTEGER PRIMARY KEY, game_id INTEGER REFERENCES games(id) ON DELETE SET NULL,
  body TEXT NOT NULL, created_at TEXT NOT NULL);

CREATE TABLE repertoires (
  id INTEGER PRIMARY KEY, name TEXT NOT NULL,
  color TEXT NOT NULL CHECK (color IN ('white','black')), created_at TEXT NOT NULL);

CREATE TABLE repertoire_moves (
  id INTEGER PRIMARY KEY, repertoire_id INTEGER NOT NULL REFERENCES repertoires(id) ON DELETE CASCADE,
  position_key TEXT NOT NULL, fen TEXT NOT NULL, uci TEXT NOT NULL, san TEXT NOT NULL,
  is_preferred INTEGER NOT NULL DEFAULT 0, note TEXT,
  UNIQUE(repertoire_id, position_key, uci));

CREATE TABLE puzzles (
  id INTEGER PRIMARY KEY, fen TEXT NOT NULL, side TEXT NOT NULL,
  solution_json TEXT NOT NULL, accepted_json TEXT NOT NULL, explanation_json TEXT,
  themes TEXT, difficulty INTEGER,
  source_game_id INTEGER REFERENCES games(id) ON DELETE SET NULL, source_ply INTEGER,
  status TEXT NOT NULL DEFAULT 'active' CHECK (status IN ('active','suspended','invalid')),
  ease REAL NOT NULL DEFAULT 2.5, interval_days INTEGER NOT NULL DEFAULT 0,
  repetitions INTEGER NOT NULL DEFAULT 0, lapses INTEGER NOT NULL DEFAULT 0, due_date TEXT,
  created_at TEXT NOT NULL, UNIQUE(fen, solution_json));

CREATE TABLE puzzle_attempts (
  id INTEGER PRIMARY KEY, puzzle_id INTEGER NOT NULL REFERENCES puzzles(id) ON DELETE CASCADE,
  solved INTEGER NOT NULL, used_hint INTEGER NOT NULL DEFAULT 0,
  duration_ms INTEGER, attempted_at TEXT NOT NULL);

CREATE TABLE activity_log (
  id INTEGER PRIMARY KEY, kind TEXT NOT NULL, ref_id INTEGER, at TEXT NOT NULL);

CREATE TABLE screenshot_sessions (
  id INTEGER PRIMARY KEY, status TEXT NOT NULL, images_json TEXT NOT NULL,
  detections_json TEXT, corrections_json TEXT,
  game_id INTEGER REFERENCES games(id) ON DELETE SET NULL, created_at TEXT NOT NULL);

CREATE INDEX idx_games_date ON games(played_date) WHERE deleted_at IS NULL;
CREATE INDEX idx_games_filters ON games(user_color, result, eco, analysis_status);
CREATE INDEX idx_games_moves_hash ON games(moves_hash);
CREATE INDEX idx_moves_position ON moves(position_key);
CREATE INDEX idx_runs_game ON analysis_runs(game_id);
CREATE INDEX idx_ma_class ON move_analysis(classification);
CREATE INDEX idx_motifs_tag ON motifs(tag, confidence);
CREATE INDEX idx_puzzles_due ON puzzles(status, due_date);
```

Opening names ship as a read-only resource built from the CC0 `lichess-org/chess-openings` data. Name an opening by the deepest position found in it.

## 6.3 Write safety and migrations

* Each game import, each analysed position and each multi-table change is one transaction.
* On restart, jobs left `running` become `queued`; runs left `running` become `partial`.
* Migrations are numbered, forward-only and embedded. Track with `PRAGMA user_version`. **Make a verified backup before migrating.** On failure, roll back and keep the old database.
* If the database is newer than the app understands, refuse to open it and say why.
* Never edit a released migration.

---

# PART 7. ANALYSIS PIPELINE AND GAME PHASES

1. Queue job → load moves → for each ply: cache lookup, else search; save immediately.
2. After each position, classify every ply whose inputs are ready; emit progress (`done/total`, current depth, nps).
3. When complete: motifs, verification searches, explanations, accuracy, puzzle candidates, repertoire comparison; mark run `complete`; point `games.current_run_id` to it in one transaction.
4. A re-analysis creates a new run; the old one stays current until the new one completes.

**Phases** (no fixed move numbers; a game never moves backwards through phases):

* Non-pawn material points across both sides: minor = 1, rook = 2, queen = 4 (start = 24).
* **Endgame** begins when points ≤ 8, or when no queens remain and points ≤ 12.
* **Middlegame** begins (if not endgame) once the game is out of book **and** any of: three or fewer minor pieces remain on home squares in total; either side's rooks are connected; points < 20.
* Otherwise **opening**.

Show per phase: accuracy, mistakes, material lost, conversion (reached E ≥ 0.85 for two consecutive own moves, then won), defence (fell to E ≤ 0.25, then drew or won) and endgame technique (endgame accuracy plus tablebase result changes).

---

# PART 8. SCREENSHOT RECOGNITION

## 8.1 What can be known

| Input | Output |
|---|---|
| Move list complete from move 1 | Full PGN after legality check and user confirmation |
| Partial move list | Fragment; full PGN only if other screenshots fill every gap |
| Board only | Position (FEN) and analysis from there. No history is invented. |
| Several overlapping screenshots | Merged by move number and matching moves; conflicts and gaps shown |
| Unreadable or covered squares | Marked unknown; user must fix before continuing |

A board image cannot show side to move, castling rights, en passant or move counters reliably. Propose values from highlights and move list, and require confirmation.

## 8.2 Pipeline

1. Accept PNG/JPG/WebP by picker, drag, or clipboard paste. Limit file size and pixel count; decode with a safe library.
2. **Board detection:** find strong horizontal and vertical edges with regular spacing; score candidates by the alternating square pattern. Fallback: the user drags four corners.
3. **Perspective:** homography from the four corners to a square image.
4. **Squares:** divide into 64 crops, normalised.
5. **Pieces:** 13 classes (empty + 12) with a confidence each.
   * 7a: template matching, with **calibration** from a screenshot of the starting position in the user's own theme.
   * 7b: small CNN trained with `tools/` on synthetic boards rendered from freely licensed piece sets and random themes, highlights, arrows, scaling and compression; exported to ONNX; run with `tract`. Do not bundle proprietary Chess.com or Lichess artwork whose licence does not allow it.
6. **Orientation:** read coordinate labels; else infer from king and pawn placement; always show "White is at the bottom / top" for confirmation.
7. **Move list:** crop the region (auto, or user drawn), upscale, binarise, OCR with a chess character whitelist. Many move lists show piece **icons** instead of letters, so detect the icon by template; otherwise resolve candidates by legality from the previous position. If more than one legal move fits, ask.
8. **Reconstruction:** beam search over OCR candidates, keeping only legal sequences. Compare the final position with the recognised board. Ambiguity or mismatch is highlighted, never silently chosen.
9. **Multiple screenshots:** order by move number; align overlaps; report gaps and conflicts.

## 8.3 Verification screen (mandatory before saving)

Source image and reconstructed board side by side; low-confidence squares outlined. The user can flip orientation, change any piece's type or colour, move pieces between squares, adjust corners, edit move text, insert missing moves, and set side to move and castling. Save is disabled until the position (and moves, if claimed) are legal and confirmed.

## 8.4 Quality gates

Build a labelled fixture set (at least 50 images across sites, themes and sizes). Targets for clean, uncropped 2D screenshots: board found ≥ 95%, per-square accuracy ≥ 99%. Report measured numbers in `PROJECT_STATUS.md`. If missed, keep the feature labelled "experimental"; never hide uncertainty. 3D piece sets and camera photos of physical boards are out of scope.

`tesseract.js` downloads files from a CDN by default. Set `workerPath`, `corePath` and `langPath` to bundled files and test with the network off.

---

# PART 9. UI/UX

* Left navigation: Dashboard, Import, Library, Review, Position Explorer, Training, Repertoire, Progress, Weaknesses, Bookmarks & Journal, Queue, Settings.
* **Review screen:** evaluation bar and board on the left; right panel with tabs for Moves, Engine lines, Explanation, Notes; swing graph and material chart below; accuracy summary and class counts on top.
* Dark theme by default, light theme available. Original ChessLab design; do not copy Chess.com's icons, sounds or layout artwork. Piece set: cburnett (with its licence notice).
* Classification is shown by icon **and** text, never colour alone.
* Keyboard: ←/→ move, Home/End, F flip, E engine toggle, Esc return to game, Ctrl+V paste PGN or image.
* Minimum window 1100×700; scales with Windows display scaling.
* Every screen has empty, loading, partial and error states.
* A status bar shows queue progress with pause, resume and cancel.
* Destructive actions need confirmation. Long actions can be cancelled.

---

# PART 10. PUZZLES AND SPACED REPETITION

**Candidates:** the owner's moves with loss ≥ 0.10 or a missed win.

**Validation:** verify with a stronger search (four times the run's nodes, MultiPV 3). Accept every move within 0.02 of best as correct. Reject the candidate if more than two moves qualify, or if the best non-accepted move is within 0.10 of the best move. Extend the solution line with the opponent's best replies only while the solver's next move stays similarly unique; maximum 6 solver moves.

**Content:** position, best move, accepted alternatives, continuation, explanation, themes, difficulty, attempts, success rate, link to the source game.

**Difficulty (1–5):** from solution length, whether the key move is quiet (not check or capture), and the node budget at which it first appears. Adjust with the owner's success rate.

**Scheduling (SM-2 variant):** new puzzles are due today. Fail: interval 0 (repeat this session and due tomorrow), repetitions 0, lapses +1, ease −0.2 (min 1.3). Success with hint: interval max(1, round(interval × 1.2)). Clean success: intervals 1, 3, then round(interval × ease); ease +0.05 (max 2.8). Order: overdue with most lapses first, then due, then new (default 10 per day).

Play the line interactively; wrong moves are recorded on the first attempt; "Show solution" counts as a fail.

---

# PART 11. STATISTICS DEFINITIONS (copy into docs/METRICS.md)

**Scope:** not deleted, primary version, standard chess, `user_color` known. Result statistics also need a result other than `*`. Analysis statistics use only the current **complete** run.

| Metric | Definition |
|---|---|
| Win / draw / loss % | wins (draws, losses) ÷ (W + D + L) × 100 |
| Score % | (W + 0.5·D) ÷ (W + D + L) × 100 |
| Analysed | games with a complete current run ÷ all in-scope games |
| Average accuracy | mean of the owner's game accuracies |
| ACPL | sum of CPL ÷ number of the owner's non-book, non-forced moves |
| Blunders etc. | count of the owner's moves in that class |
| Rate per 100 moves | count ÷ owner's non-book, non-forced moves × 100 |
| Phase accuracy | game_acc formula over the owner's moves in that phase |
| Material balance | own minus opponent points (P1 N3 B3 R5 Q9) |
| Time-trouble error rate | mistakes + blunders + missed wins ÷ own moves, inside vs outside |
| Puzzle success rate | first-try clean solves ÷ first tries |
| "Last N games" | latest N by played date and time, then import order |
| "Last N days" | by played date in local time; undated games excluded and counted |

Always show sample size. Division by zero shows "—". Partial analysis carries a "Partial" badge and is excluded from aggregates. If runs in one comparison use different profiles or classifier versions, show a warning and offer re-analysis. Compute statistics from the database (with cache invalidation), so deletion and re-analysis update them.

---

# PART 12. OFFLINE OPERATION

Bundled: Stockfish, UI assets, fonts, icons, piece set, opening data, OCR worker/core/English data, recognition model, licences, WebView2 offline installer.

| Class | Contents |
|---|---|
| Core, offline | Everything in this spec |
| Optional online (future, off by default) | Fetching the user's games from site APIs |
| Optional downloads (manual) | Syzygy files, newer app installers |

Enforce with a strict Content Security Policy (`default-src 'self'` plus only what Tauri IPC and local workers need), no HTTP plugin and no updater plugin. Release test: install and use every core feature with networking disabled; also monitor that no connection is attempted by the app.

---

# PART 13. PERFORMANCE

* Design for 10,000 games. Test with generated data: library filter and page under 300 ms, dashboard under 1 s on the owner's PC.
* Server-side (Rust) pagination and sorting; virtualised lists; lazy-loaded screens; summary queries or summary tables rather than loading all moves.
* Stream large PGN files; import in the background with progress and cancel.
* Batch events to the UI (at most about 4 engine updates per second).
* Bound logs (rotate) and caches; offer "clear engine cache" without deleting games or analysis.
* Closing during analysis warns, then stops safely and resumes next launch.
* Option to pause analysis on battery power.

---

# PART 14. WINDOWS PACKAGING AND UPDATES

* NSIS `-setup.exe`, per-user install (`currentUser`), no administrator rights.
* Desktop shortcut, Start menu entry, icon, uninstaller, version info.
* `webviewInstallMode: offlineInstaller` (adds about 127 MB and works without internet).
* The database is created on first launch in `ChessLabData`, never by the installer.
* **Updates:** run the newer installer over the old one. Same bundle identifier (`app.chesslab.desktop`, never changed), semantic versioning, installer never touches `ChessLabData`. First launch after update: backup, migrate, integrity check. Downgrade: refused if the schema is newer.
* Uninstall keeps `ChessLabData` and says so in the user guide, with its path.
* The installer is unsigned (certificates cost money). Windows SmartScreen will warn; document "More info → Run anyway" and publish a SHA-256 with each build. **Smart App Control**, if enabled on the PC, blocks unsigned software with no per-app exception. Check this in Phase 0 and tell the owner before building further.
* Verify on a clean Windows 11 environment (another user account or a VM/Windows Sandbox if available): install, launch, import, analyse, restart, upgrade, uninstall, reinstall, data still present.

---

# PART 15. SECURITY, BACKUP, LICENSING

## 15.1 Security

Minimal Tauri capabilities; no shell access from the UI; files only through user-chosen paths and app folders; canonicalise paths and reject traversal (including inside restore archives); size and depth limits for PGN, images and JSON (deeply nested variations must not overflow the stack); parameterised SQL only; render all PGN text as text, never HTML; no telemetry; logs stay local and contain no game data beyond IDs unless the user enables debug logging; run `cargo audit` and `npm audit` each phase.

## 15.2 Backup and recovery

* **Full backup:** SQLite online backup API or `VACUUM INTO` to a temporary file, then `integrity_check`, `foreign_key_check`, row counts, SHA-256, atomic rename. Include a manifest (app and schema version, counts). Optionally include screenshots and repertoire files in a `.clbackup` zip.
* **Exports:** PGN collection; complete JSON with a documented schema version.
* **Restore:** verify the chosen file first; make a safety backup of the current database; restore into a temporary file; verify; atomically swap; keep the previous file until the restored one opens cleanly. Never overwrite the only good copy.
* **Reminders:** after 14 days or 25 new games without a backup. Automatic local snapshot before migration, restore and bulk permanent delete; keep the last 5.
* Recommend saving a copy to another drive.
* **Corruption:** `quick_check` at startup, full check on demand. On failure open a recovery screen: restore latest good backup, or export whatever is readable. Never delete the damaged file.

## 15.3 Licensing

CHESSLAB is GPL-3.0-or-later. Verify each item at install time.

| Component | Licence |
|---|---|
| Stockfish | GPL-3.0 |
| chessground, shakmaty, pgn-reader, shakmaty-syzygy | GPL-3.0 |
| chess.js | BSD-2-Clause |
| Tauri | MIT or Apache-2.0 |
| React, Vite, Recharts, pdfmake, rusqlite | MIT |
| SQLite | Public domain |
| Tesseract, tesseract.js, traineddata | Apache-2.0 |
| image, imageproc | MIT (verify) |
| tract | MIT or Apache-2.0 |
| cburnett pieces (Colin M.L. Burnett) | GPL-2.0-or-later (also offered under other free licences) |
| lichess chess-openings | CC0 |
| WebView2 runtime | Microsoft redistribution terms, not open source |
| OpenCV (only if added later) | Apache-2.0 |

Private use needs no distribution steps. **Before giving the installer to anyone:** include licence texts and notices, provide the complete corresponding source of CHESSLAB and of the exact Stockfish binary (source archive for that version plus the network files it embeds and build instructions) alongside the installer. Add About → Licences. Generate the notices file from the lockfiles and review it.

---

# PART 16. ERROR HANDLING

One typed error model: code, user message, technical detail, recovery action. No silent failures, no raw stack traces in the UI, no `unwrap` on external input. Error boundary per screen.

| Failure | Behaviour |
|---|---|
| Malformed PGN / illegal move / bad FEN | Point to the exact place; continue other games |
| Engine missing, crash, timeout | Part 4.5; app remains usable |
| Disk full / read-only / locked database | Stop writes, keep data intact, explain |
| Corrupt database / failed migration | Recovery screen; original preserved |
| Unreadable image / OCR failure | Manual correction or manual setup |
| Invalid tablebase folder or file | Disable tablebase, say which file |
| Failed backup or restore | Previous data untouched |
| Second app instance | Focus the first |

---

# PART 17. TESTING AND ROADMAP

## 17.1 Test layers

Rust unit and property tests (`cargo test`, `proptest`), Vitest and Testing Library for UI, integration tests with a fake UCI engine (scripted delays, garbage, crashes, late output) **and** the real Stockfish, end-to-end tests with WebDriver (`tauri-driver`) where practical, plus a manual installer checklist. Record results in `PROJECT_STATUS.md`.

## 17.2 Required test cases

**Chess correctness**
* Perft, start position depth 5 = 4,865,609.
* Perft, `r3k2r/p1ppqpb1/bn2pnp1/3PN3/1p2P3/2N2Q1p/PPPBBPPP/R3K2R w KQkq - 0 1` depth 4 = 4,085,603.
* Perft, `8/2p5/3p4/KP5r/1R3p1k/8/4P1P1/8 w - - 0 1` depth 5 = 674,624.
* En passant illegal because it exposes the king: `8/8/8/8/k2Pp2Q/8/8/3K4 b - d3 0 1` (`exd3` rejected).
* Stalemate: `7k/5Q2/6K1/8/8/8/8/8 b - - 0 1`.
* Castling through, out of and into check; under-promotion; check; checkmate; threefold and fivefold repetition; 50 and 75 move rules; insufficient material.

**Engine**
* Handshake; MultiPV parsing; bound lines ignored; `bestmove (none)`; cancellation then immediate new job never receives old output; crash and restart; timeout; no orphan process after force-closing the app.
* Mate in one: `6k1/5ppp/8/8/8/8/5PPP/R5K1 w - - 0 1` → `a1a8`, mate 1.
* Perspective: a position where Black is a queen up with Black to move must store a negative White score; the colour-mirrored position must give the mirrored sign.
* Cache: identical request hits; changed version, limit, MultiPV or history misses.

**Classification and motifs**
* Table tests of exact boundaries (0.02, 0.05, 0.10, 0.20) using synthetic scores.
* Accuracy: loss 0 → 100; loss 0.10 → about 63.6.
* Knight fork: `r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1`, `Nc7+` tagged as fork.
* A curated set of at least 40 positions (brilliant, not brilliant, missed win, pins, skewers, discovered attack, back rank, hanging piece, quiet positional loss). Every `confirmed` tag must be correct.

**PGN and database**
* Chess.com and Lichess fixtures with clocks and variations; 1,000-game file; broken game in the middle; BOM and Windows-1252; duplicates and variants; export then re-import gives identical moves; migrations from every released schema; interrupted write (kill process); backup, restore, corrupted-backup rejection; corrupted database recovery; delete updates statistics.

**Screenshot**
* Both orientations, several themes, highlights and arrows, OCR with figurines, overlapping and gapped sequences, low-confidence path, manual correction.

**Statistics**
* A hand-calculated fixture database of about 10 games with expected win, draw, loss, score, ACPL, accuracy, class counts, phase numbers and window comparisons.

**Desktop**
* Install, launch, restart, upgrade, uninstall (both checkbox states), data preserved, offline, paths with spaces and non-English characters, high DPI.

## 17.3 Roadmap

Do tasks in order. Each ends with tests, documentation update and commit. Each phase ends with full regression, an installer build and a smoke test.

**Phase 0 – Preparation**
0.1 Check tools and Smart App Control. 0.2 Verify versions and licences; write decision records. 0.3 Scaffold, lint, format, test commands, project documents.

**Phase 1 – Foundation**
1.1 Desktop shell, navigation, error model. 1.2 Database, migrations, basic backup. 1.3 Chess core and board, position explorer, FEN and manual setup. 1.4 PGN import with duplicates and identity setup. 1.5 Engine actor with fake-engine tests, then real Stockfish, benchmark. 1.6 Minimal installer.
*Exit:* import a real Chess.com PGN, replay it, see live Stockfish lines, restart, data is there.

**Phase 2 – Analysis**
2.1 Queue with pause, resume, batch, recovery. 2.2 Cache and runs. 2.3 Perspective, loss, classification, accuracy. 2.4 Review screen, alternatives, replay. 2.5 SEE and core motifs. 2.6 Explanations.
*Exit:* a full game is reviewed correctly, survives closing mid-analysis.

**Phase 3 – Library and dashboard**
3.1 Search, filters, bulk actions, recycle bin, export. 3.2 Full backup and restore. 3.3 Dashboard. 3.4 Charts, opening statistics. 3.5 Notes, bookmarks, saved variations.

**Phase 4 – Repertoire and patterns**
4.1 Repertoire (F1). 4.2 Pattern detector (F2). 4.3 Swing graph (F4) and material chart.

**Phase 5 – Training**
5.1 Puzzle generation (F3). 5.2 Solver and spaced repetition. 5.3 Training statistics and activity log.

**Phase 6 – Endgames, time, deeper tactics**
6.1 Syzygy (F6). 6.2 Time trouble (F7). 6.3 Game phases and progress report (F5). 6.4 Remaining advanced motifs.

**Phase 7 – Screenshots**
7.1 Board detection and verification screen. 7.2 Template recognition and calibration. 7.3 Classifier. 7.4 OCR. 7.5 Multi-screenshot reconstruction.

**Phase 8 – Extras**
8.1 PDF reports. 8.2 Game comparison and opponent analysis. 8.3 Journal, bookmarks study view, training calendar.

**Phase 9 – Release**
9.1 Performance with 10,000 games. 9.2 Security review. 9.3 Licensing audit. 9.4 Final installer, clean-machine and offline tests, user guide.

---

# PART 18. ACCEPTANCE CRITERIA

1. Installs on Windows 11 without developer tools or internet; shortcuts and uninstaller work.
2. All core features work with networking disabled; the app makes no network requests.
3. A multi-game Chess.com and Lichess PGN imports with a correct summary; duplicates are not doubled; bad games do not stop good ones.
4. Every legal chess rule in 17.2 passes.
5. Real Stockfish analyses with all four profiles; UI stays responsive; cancel, pause, resume and crash recovery work.
6. White/Black perspective tests pass; no move's class depends on the colour of an otherwise mirrored position beyond engine noise.
7. Every move has class, best move, evaluations, loss, alternatives and depth; every significant mistake has a seven-part explanation or an honest limitation.
8. Board supports all of 3.6 and never alters the original PGN.
9. Library handles search, filter, sort, delete, export, backup and restore.
10. Dashboard shows only real data with correct empty states; numbers match the hand-calculated fixture.
11. F1–F7 each pass their tests and meet their data thresholds.
12. Screenshot import never saves without confirmation and never invents moves; measured accuracy is documented.
13. Upgrade and uninstall/reinstall keep all games, analysis, puzzles and notes.
14. Licences and notices are complete.
15. Documentation is current, and a new session can continue from it.

---

# PART 19. REQUIREMENT TRACEABILITY

Keep this table in `docs/CHECKLIST.md` with test names added.

| Requirement | Section |
|---|---|
| Vision and 14 principles | 1, 12, 14 |
| Architecture evaluation and justification | 2 |
| Dashboard / PGN / screenshots / manual input | 3.2 / 3.3 / 8 / 3.4 |
| Stockfish and analysis settings | 4 |
| Review, classification, detection | 5 |
| Analysis board | 3.6 |
| Explanations | 5.8 |
| Game library | 3.7, 6 |
| F1–F7 | 3.8 |
| Supplementary A–M | 3.9 |
| Game phases | 7 |
| Statistics correctness | 11 |
| Offline | 12 |
| Installation and updates | 14 |
| Backup and recovery | 15.2 |
| Security and licensing | 15 |
| Performance | 13 |
| Error handling | 16 |
| Testing | 17.1–17.2 |
| Roadmap | 17.3 |
| Antigravity workflow and documents | 0 |
| Acceptance criteria | 18 |

**Begin with Phase 0. Plan first. Wait for approval.**
