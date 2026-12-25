# CHESSLAB User Guide (`docs/USER_GUIDE.md`)

> Skeleton created in Phase 0.3. Sections are completed as each feature ships (final review in Phase 9.4).

## 1. Installation (Windows 11)
`[Planned — Phase 1.6 / 9.4]`
- Per-user NSIS installer (`-setup.exe`), no admin rights required, bundles WebView2 offline installer and Stockfish 19.
- **Unsigned installer notice:** Windows SmartScreen may warn (*More info → Run anyway*). Verify the published SHA-256 checksum before running.
- **Smart App Control:** If Windows 11 Smart App Control is **On**, unsigned apps are blocked with no per-app exception. Check *Settings → Privacy & security → Windows Security → App & browser control → Smart App Control*.

## 2. First-Run Identity Setup
`[Planned — Phase 1.4]`

## 3. Importing Games & Positions (PGN, Manual Setup, Screenshots)
`[Planned — Phase 1.3, 1.4, 7]`

## 4. Analysis, Queue & Game Review
`[Planned — Phase 1.5, 2]`
- Note: "ChessLab accuracy" and "ChessLab classification" use an open, documented method and will differ from Chess.com.

## 5. Library, Search, Recycle Bin & Export
`[Planned — Phase 3.1, 3.5]`

## 6. Opening Repertoire, Weaknesses & Progress
`[Planned — Phase 4, 6.2–6.3]`

## 7. Training & Spaced-Repetition Puzzles
`[Planned — Phase 5]`

## 8. Offline Operation & Optional Syzygy Tablebases
`[Planned — Phase 6.1, 9.4]`
- Core app works completely offline with no network requests.
- Optional local Syzygy folder guidance: 3–5 piece (~1 GB), 6 piece (~150 GB), 7 piece (impractical for home use).

## 9. Backup & Restore
`[Planned — Phase 1.2, 3.2]`
- Data location:
  - Windows 11: `%LOCALAPPDATA%\ChessLabData\` (`chesslab.db`, `backups\`, `logs\`, `screenshots\`)
  - Linux dev builds: `$XDG_DATA_HOME/ChessLabData/` (or `~/.local/share/ChessLabData/`)
- Recommend keeping an extra backup copy on another drive.

## 10. Updates & Uninstall
`[Planned — Phase 1.6, 9.4]`
- Run a newer installer over the existing version; bundle ID `app.chesslab.desktop` stays constant.
- **Uninstalling preserves `ChessLabData`** regardless of the installer's app-data checkbox.

## 11. Limitations & Troubleshooting / Recovery
`[Planned — Phase 1.2, 1.5, 7, 9.4]`
- Not supported in v1: live-game assistance, online play, cloud sync, mobile, chess variants (skipped as unsupported), 3D/camera-photo screenshot recognition.
- Corrupt DB / failed migration recovery flow and engine quarantine guidance.
