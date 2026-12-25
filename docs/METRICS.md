# CHESSLAB Metrics Definitions (`docs/METRICS.md`)

> Verbatim copy of Part 11 of `docs/SPEC.md`. Every number displayed in the UI MUST follow these definitions.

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

## Appendix: Cross-References & Implementation Notes (Non-Normative)

- **Expected score (`docs/SPEC.md` Part 5.2):** `E(cp) = 1 / (1 + exp(-0.00368208 * clamp(cp, -1000, 1000)))`; `E(mate) = 1` (mover mates) or `0` (mover gets mated); terminal checkmate `1`, stalemate/dead draw `0.5`.
- **Move & game accuracy (`docs/SPEC.md` Part 5.5):** `d = 100 * loss`; `move_acc = clamp(103.1668 * exp(-0.04354 * d) - 3.1669, 0, 100)`; `game_acc = (arithmetic_mean + harmonic_mean) / 2` over the player's non-book, non-forced moves (floor `1` for harmonic mean). Label **"ChessLab accuracy"**.
- **Average accuracy vs ACPL weighting:** *Average accuracy* is an unweighted mean of per-game accuracies; *ACPL* is move-weighted (`sum of CPL ÷ move count`).
- **Disjoint move classes (`docs/SPEC.md` Part 5.4 & ADR-013):** `Missed win` precedes `Mistake`/`Blunder` and is counted separately (confirmed by `mistakes + blunders + missed wins` above). `Forced` moves are shown as Best with a `forced` tag and excluded from accuracy and counts.
- **Two distinct point scales:**
  - `MaterialPoints` (this doc): `P=1, N=3, B=3, R=5, Q=9`.
  - `PhasePoints` (Part 7): `minor=1, rook=2, queen=4` (start `24`, pawns excluded).
- **Phase performance (`docs/SPEC.md` Part 7):** Conversion = reached `E ≥ 0.85` for two consecutive own moves, then won. Defence = fell to `E ≤ 0.25`, then drew or won. Distinct from classification bands (`losing < 0.35 ≤ equal ≤ 0.65 < winning`).
- **Time-trouble defaults (Part 3.8 F7 & ADR-013):** In time trouble when `remaining ≤ max(10% of base, 20 s)`; configurable. Daily/correspondence controls excluded. `very_fast_blunder_ms = 2000`, `long_think_ratio = 0.15` (configurable).
- **Evidence thresholds (Part 3.8):** Repertoire weak lines ≥ 5 games. Pattern weakness ≥ 20 analysed games and ≥ 5 occurrences across ≥ 3 different games. Trend ≥ 20 games on each side. Below threshold, display raw counts labelled `"too little data"`.
