// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useId, useRef, useState } from "react";
import {
  ClassificationBadge,
  type MoveClassification,
} from "../../components/ClassificationBadge";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AppError,
  analysisQueueSummary,
  type DashboardStats,
  type PuzzleStats,
  puzzlesStats,
  type QueueSummary,
  type StatsFilter,
  statsDashboard,
} from "../../lib/ipc";

export interface DashboardNavigateTarget {
  screen: string;
  gameId?: number;
  ply?: number;
  fen?: string;
}

export interface DashboardScreenProps {
  onNavigate?: (target: DashboardNavigateTarget) => void;
}

function dispatchNavigate(
  target: DashboardNavigateTarget,
  onNavigate?: (target: DashboardNavigateTarget) => void,
) {
  if (onNavigate) {
    onNavigate(target);
    return;
  }
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", { detail: target }),
  );
}

function fmtPct(value: number | null | undefined, digits = 1): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return `${value.toFixed(digits)}%`;
}

function fmtNum(value: number | null | undefined, digits = 1): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return value.toFixed(digits);
}

function fmtCount(value: number | null | undefined): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return String(value);
}

function formatOpeningLabel(
  eco: string | null | undefined,
  openingName: string | null | undefined,
): string {
  const cleanEco = eco?.trim() || "";
  const cleanName = openingName?.trim() || "";
  if (cleanEco && cleanName) {
    return `${cleanEco} ${cleanName}`;
  }
  return cleanEco || cleanName || "—";
}

function formatTagLabel(tag: string): string {
  const cleaned = tag.replace(/_/g, " ").trim();
  if (!cleaned) {
    return tag;
  }
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

const OWNER_CLASS_ORDER: readonly MoveClassification[] = [
  "blunder",
  "mistake",
  "inaccuracy",
  "missed_win",
  "brilliant",
  "great",
  "best",
  "excellent",
  "good",
  "book",
  "forced",
];

function getScoredRate(
  rates: DashboardStats["stats"]["rates_per_100_scored_moves"],
  cls: MoveClassification,
): number | null {
  switch (cls) {
    case "brilliant":
      return rates.brilliant;
    case "great":
      return rates.great;
    case "missed_win":
      return rates.missed_win;
    case "best":
      return rates.best;
    case "excellent":
      return rates.excellent;
    case "good":
      return rates.good;
    case "inaccuracy":
      return rates.inaccuracy;
    case "mistake":
      return rates.mistake;
    case "blunder":
      return rates.blunder;
    default:
      return null;
  }
}

export function DashboardScreen({ onNavigate }: DashboardScreenProps = {}) {
  const idPrefix = useId();
  const [data, setData] = useState<DashboardStats | null>(null);
  const [puzzleStats, setPuzzleStats] = useState<PuzzleStats | null>(null);
  const [queueSummary, setQueueSummary] = useState<QueueSummary | null>(null);
  const [supplementError, setSupplementError] = useState<string | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);

  const [colorFilter, setColorFilter] = useState("");
  const [platformFilter, setPlatformFilter] = useState("");
  const [timeControlFilter, setTimeControlFilter] = useState("");
  const [appliedFilter, setAppliedFilter] = useState<StatsFilter | null>(null);

  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);

  const loadDashboard = useCallback(async (filters: StatsFilter | null) => {
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);
    setSupplementError(null);

    const [dashRes, puzzleRes, queueRes] = await Promise.all([
      statsDashboard(filters),
      puzzlesStats(),
      analysisQueueSummary(),
    ]);

    if (!mountedRef.current || reqId !== reqIdRef.current) {
      return;
    }

    if (dashRes.ok) {
      setData(dashRes.data);
      setError(null);
    } else {
      setData(null);
      setError(dashRes.error);
    }

    const partialMessages: string[] = [];
    if (puzzleRes.ok) {
      setPuzzleStats(puzzleRes.data);
    } else {
      setPuzzleStats(null);
      partialMessages.push("Training summary unavailable");
    }

    if (queueRes.ok) {
      setQueueSummary(queueRes.data);
    } else {
      setQueueSummary(null);
      partialMessages.push("Queue summary unavailable");
    }

    if (dashRes.ok && partialMessages.length > 0) {
      setSupplementError(`${partialMessages.join("; ")}.`);
    }

    setLoading(false);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void loadDashboard(appliedFilter);
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void loadDashboard(appliedFilter);
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      mountedRef.current = false;
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [appliedFilter, loadDashboard]);

  const navigate = useCallback(
    (target: DashboardNavigateTarget) => {
      dispatchNavigate(target, onNavigate);
    },
    [onNavigate],
  );

  const handleApplyFilters = (event: React.FormEvent) => {
    event.preventDefault();
    const color = colorFilter.trim() || null;
    const platform = platformFilter.trim() || null;
    const timeControl = timeControlFilter.trim() || null;
    if (!color && !platform && !timeControl) {
      setAppliedFilter(null);
    } else {
      setAppliedFilter({ color, platform, time_control: timeControl });
    }
  };

  const handleResetFilters = () => {
    setColorFilter("");
    setPlatformFilter("");
    setTimeControlFilter("");
    setAppliedFilter(null);
  };

  const unfinishedQueueCount = queueSummary
    ? queueSummary.queued + queueSummary.running + queueSummary.paused
    : null;
  const hasUnfinishedWork =
    unfinishedQueueCount !== null
      ? unfinishedQueueCount > 0 || (data?.pending ?? 0) > 0
      : (data?.pending ?? 0) > 0;
  const disableContinueAnalysis =
    data !== null && queueSummary !== null && !hasUnfinishedWork;

  const isEmpty = data !== null && data.total_imported === 0;
  const isFilteredEmpty =
    data !== null && data.total_imported > 0 && data.in_scope === 0;
  const hasCompleteAnalysis =
    data !== null &&
    data.stats.sample_sizes.analysis_eligible_complete_games > 0;
  const hasPartialRuns =
    data !== null &&
    (data.partial > 0 || data.stats.sample_sizes.partial_runs_in_scope > 0);
  const scoredMoves =
    data?.stats.sample_sizes.owner_scored_moves_non_book_non_forced ?? 0;
  const resultEligible = data?.stats.sample_sizes.result_eligible_games ?? 0;
  const analysedComplete =
    data?.stats.sample_sizes.analysis_eligible_complete_games ?? 0;

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Dashboard</h1>
          <p className="screen-subtitle">
            Personal overview of imported games, ChessLab accuracy, move
            classifications, coaching priorities, and training progress.
          </p>
        </div>
        <button
          type="button"
          className="btn btn-compact"
          onClick={() => void loadDashboard(appliedFilter)}
          disabled={loading}
        >
          {loading ? "Refreshing..." : "Refresh"}
        </button>
      </header>

      <section
        className="card"
        aria-label="Quick actions"
        style={{ display: "flex", flexDirection: "column", gap: "10px" }}
      >
        <h2 className="card-title" style={{ marginBottom: 0 }}>
          Quick actions
        </h2>
        <div className="btn-group">
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => navigate({ screen: "import" })}
          >
            Import PGN
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => navigate({ screen: "vision" })}
          >
            Import screenshot
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => {
              const firstGame = data?.recent_games[0];
              if (firstGame) {
                navigate({ screen: "review", gameId: firstGame.game_id });
              } else {
                navigate({ screen: "library" });
              }
            }}
          >
            Analyse a game
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => navigate({ screen: "library" })}
          >
            Open library
          </button>
          <button
            type="button"
            className="btn"
            disabled={disableContinueAnalysis}
            title={
              disableContinueAnalysis
                ? "No queued, paused, or pending games to analyse."
                : "Open the analysis queue to continue unfinished jobs."
            }
            onClick={() => navigate({ screen: "queue" })}
          >
            Continue unfinished analysis
            {unfinishedQueueCount !== null && unfinishedQueueCount > 0
              ? ` (${unfinishedQueueCount})`
              : ""}
          </button>
          <button
            type="button"
            className="btn"
            onClick={() => navigate({ screen: "training" })}
            title={
              puzzleStats?.active_puzzles === 0
                ? "No active puzzles yet — analyse games to generate puzzles."
                : "Open your daily spaced-repetition puzzle queue."
            }
          >
            Start training
            {puzzleStats && puzzleStats.active_puzzles > 0
              ? ` (${puzzleStats.active_puzzles})`
              : ""}
          </button>
        </div>
      </section>

      <form
        className="card"
        onSubmit={handleApplyFilters}
        aria-label="Dashboard scope filters"
        style={{
          display: "flex",
          flexWrap: "wrap",
          gap: "12px",
          alignItems: "flex-end",
          padding: "14px 18px",
        }}
      >
        <label
          htmlFor={`${idPrefix}-color`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Color
          <select
            id={`${idPrefix}-color`}
            value={colorFilter}
            onChange={(e) => setColorFilter(e.target.value)}
            style={{
              backgroundColor: "var(--bg-surface-elevated)",
              border: "1px solid var(--border-strong)",
              borderRadius: "var(--radius-sm)",
              padding: "5px 10px",
              color: "var(--text-primary)",
            }}
          >
            <option value="">All colors</option>
            <option value="white">White</option>
            <option value="black">Black</option>
          </select>
        </label>

        <label
          htmlFor={`${idPrefix}-platform`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Platform
          <input
            id={`${idPrefix}-platform`}
            type="text"
            placeholder="e.g. lichess"
            value={platformFilter}
            onChange={(e) => setPlatformFilter(e.target.value)}
            style={{
              backgroundColor: "var(--bg-surface-elevated)",
              border: "1px solid var(--border-strong)",
              borderRadius: "var(--radius-sm)",
              padding: "5px 10px",
              color: "var(--text-primary)",
              width: "150px",
            }}
          />
        </label>

        <label
          htmlFor={`${idPrefix}-tc`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Time control
          <input
            id={`${idPrefix}-tc`}
            type="text"
            placeholder="e.g. 600+0"
            value={timeControlFilter}
            onChange={(e) => setTimeControlFilter(e.target.value)}
            style={{
              backgroundColor: "var(--bg-surface-elevated)",
              border: "1px solid var(--border-strong)",
              borderRadius: "var(--radius-sm)",
              padding: "5px 10px",
              color: "var(--text-primary)",
              width: "140px",
            }}
          />
        </label>

        <div className="btn-group">
          <button type="submit" className="btn btn-compact btn-primary">
            Apply
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={handleResetFilters}
            disabled={
              !appliedFilter &&
              !colorFilter &&
              !platformFilter &&
              !timeControlFilter
            }
          >
            Reset
          </button>
        </div>
      </form>

      {loading && (
        <ScreenStateView
          kind="loading"
          title="Loading dashboard statistics"
          message="Reading game summaries, analysis coverage, and training stats from your local database."
        />
      )}

      {!loading && error && (
        <ScreenStateView
          kind="error"
          title="Dashboard statistics unavailable"
          message="Unable to load personal statistics from the local backend."
          error={error}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void loadDashboard(appliedFilter)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && data && (
        <>
          {supplementError && (
            <ScreenStateView
              kind="partial"
              title="Some dashboard panels are unavailable"
              message={supplementError}
              recovery="Core game statistics are shown below; retry to reload auxiliary panels."
            />
          )}

          {hasPartialRuns && (
            <div
              className="state-panel state-panel--partial"
              role="status"
              style={{ padding: "12px 16px" }}
            >
              <div className="state-header">
                <span className="state-tag">Partial</span>
                <span
                  style={{ fontSize: "13px", color: "var(--text-primary)" }}
                >
                  {data.partial} game{data.partial === 1 ? "" : "s"} have
                  incomplete analysis runs. Partial runs are excluded from
                  aggregate accuracy, ACPL, and class counts.
                </span>
              </div>
            </div>
          )}

          {data.stats.mixed_runs_warning && (
            <div
              className="state-panel state-panel--partial"
              role="alert"
              style={{ padding: "14px 18px" }}
            >
              <div className="state-header">
                <span className="state-tag">Mixed profiles</span>
                <span style={{ fontWeight: 600, fontSize: "14px" }}>
                  Analysis runs use different profiles or classifier versions
                </span>
              </div>
              <p className="state-message" style={{ fontSize: "13px" }}>
                {data.stats.mixed_runs_warning.message}
              </p>
              <p className="state-meta">
                Profiles:{" "}
                {data.stats.mixed_runs_warning.profiles.join(", ") || "—"} |
                Classifier versions:{" "}
                {data.stats.mixed_runs_warning.classifier_versions.join(", ") ||
                  "—"}
              </p>
              <div className="state-actions">
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => navigate({ screen: "queue" })}
                >
                  Open queue to re-analyse
                </button>
              </div>
            </div>
          )}

          {isEmpty && (
            <ScreenStateView
              kind="empty"
              title="No games or statistics yet"
              message="CHESSLAB never displays sample games or placeholder statistics. Import PGN files, paste moves, or capture a screenshot to populate real metrics from your games."
              recovery="Configure your platform usernames in Settings so CHESSLAB knows which colour you played."
              action={
                <div className="btn-group">
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => navigate({ screen: "import" })}
                  >
                    Import PGN
                  </button>
                  <button
                    type="button"
                    className="btn"
                    onClick={() => navigate({ screen: "settings" })}
                  >
                    Configure identities
                  </button>
                </div>
              }
            />
          )}

          {isFilteredEmpty && (
            <ScreenStateView
              kind="empty"
              title="No in-scope games match these filters"
              message={`You have ${data.total_imported} imported game(s), but 0 match the current scope filters with a known owner colour and primary version.`}
              recovery="Reset filters or add your platform usernames in Settings."
              action={
                <button
                  type="button"
                  className="btn"
                  onClick={handleResetFilters}
                >
                  Reset filters
                </button>
              }
            />
          )}

          {/* Coverage & Core KPI Grid — shows "—" whenever empty or denominator is 0 */}
          <section
            aria-label="Key metrics"
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(175px, 1fr))",
              gap: "12px",
            }}
          >
            <KpiTile
              label="Total imported"
              value={isEmpty ? "—" : String(data.total_imported)}
              note={
                isEmpty ? "No games in library" : `${data.in_scope} in scope`
              }
            />
            <KpiTile
              label="Analysed"
              value={isEmpty ? "—" : fmtPct(data.stats.analysed_pct)}
              note={
                isEmpty
                  ? "Awaiting imports"
                  : `${data.analysed} complete / ${data.pending} pending`
              }
            />
            <KpiTile
              label="Score %"
              value={fmtPct(data.stats.score_pct)}
              note={
                resultEligible > 0
                  ? `${data.stats.wins}W / ${data.stats.draws}D / ${data.stats.losses}L (n=${resultEligible})`
                  : "No decided results yet"
              }
            />
            <KpiTile
              label="ChessLab accuracy"
              value={fmtPct(data.stats.avg_accuracy)}
              note={
                analysedComplete > 0
                  ? `Mean of ${analysedComplete} complete game${analysedComplete === 1 ? "" : "s"}`
                  : "No complete analysis yet"
              }
            />
            <KpiTile
              label="ACPL"
              value={fmtNum(data.stats.acpl)}
              note={
                scoredMoves > 0
                  ? `Across ${scoredMoves} scored own moves`
                  : "No scored moves yet"
              }
            />
          </section>

          {/* Win / Draw / Loss Split */}
          <section
            aria-label="Results breakdown"
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))",
              gap: "14px",
            }}
          >
            <div className="card">
              <h2 className="card-title">Win / Draw / Loss</h2>
              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(3, 1fr)",
                  gap: "10px",
                  marginTop: "10px",
                }}
              >
                <MiniStat
                  label="Win"
                  value={fmtPct(data.stats.win_pct)}
                  sub={resultEligible > 0 ? `${data.stats.wins} games` : "—"}
                  color="var(--status-ok)"
                />
                <MiniStat
                  label="Draw"
                  value={fmtPct(data.stats.draw_pct)}
                  sub={resultEligible > 0 ? `${data.stats.draws} games` : "—"}
                  color="var(--text-secondary)"
                />
                <MiniStat
                  label="Loss"
                  value={fmtPct(data.stats.loss_pct)}
                  sub={resultEligible > 0 ? `${data.stats.losses} games` : "—"}
                  color="var(--status-error)"
                />
              </div>
              <p
                className="mono"
                style={{
                  fontSize: "11px",
                  color: "var(--text-muted)",
                  margin: "10px 0 0",
                }}
              >
                n = {resultEligible} decided in-scope game
                {resultEligible === 1 ? "" : "s"}
              </p>
            </div>

            <div className="card">
              <h2 className="card-title">Most common weakness</h2>
              {data.weakness_callout ? (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "8px",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: "8px",
                      flexWrap: "wrap",
                    }}
                  >
                    <span
                      className="state-tag"
                      style={{
                        borderColor: "var(--status-warn-border)",
                        color: "var(--status-warn)",
                      }}
                    >
                      Confirmed weakness
                    </span>
                    <strong style={{ fontSize: "15px" }}>
                      {formatTagLabel(data.weakness_callout.tag)}
                      {data.weakness_callout.direction
                        ? ` (${formatTagLabel(data.weakness_callout.direction)})`
                        : ""}
                    </strong>
                  </div>
                  <p className="card-text" style={{ fontSize: "13px" }}>
                    {data.weakness_callout.count} occurrences across{" "}
                    {data.weakness_callout.games_affected} of{" "}
                    {data.weakness_callout.analysed_games} analysed games. Rate:{" "}
                    {fmtNum(data.weakness_callout.rate_per_100_scored_moves)} /
                    100 scored moves. Expected points lost:{" "}
                    {fmtNum(
                      data.weakness_callout.total_expected_points_lost,
                      2,
                    )}
                    .
                  </p>
                  <div>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => navigate({ screen: "weaknesses" })}
                    >
                      View evidence positions
                    </button>
                  </div>
                </div>
              ) : (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "6px",
                  }}
                >
                  <strong
                    style={{ fontSize: "15px", color: "var(--text-primary)" }}
                  >
                    Not enough data
                  </strong>
                  <p className="card-text" style={{ fontSize: "13px" }}>
                    Requires at least 20 analysed games and 5 confirmed
                    occurrences across 3 distinct games before naming a
                    weakness.
                  </p>
                </div>
              )}
            </div>

            <div className="card">
              <h2 className="card-title">Training progress</h2>
              {puzzleStats ? (
                <div
                  style={{
                    display: "grid",
                    gridTemplateColumns: "repeat(2, 1fr)",
                    gap: "10px",
                    marginTop: "6px",
                  }}
                >
                  <MiniStat
                    label="Active puzzles"
                    value={String(puzzleStats.active_puzzles)}
                    sub={
                      puzzleStats.suspended_puzzles > 0
                        ? `${puzzleStats.suspended_puzzles} suspended`
                        : "Ready for review"
                    }
                  />
                  <MiniStat
                    label="First-try success"
                    value={fmtPct(puzzleStats.success_rate_pct)}
                    sub={
                      puzzleStats.first_tries > 0
                        ? `${puzzleStats.first_try_clean_solves}/${puzzleStats.first_tries} clean`
                        : "No attempts yet"
                    }
                  />
                </div>
              ) : (
                <p className="card-text" style={{ fontSize: "13px" }}>
                  —
                </p>
              )}
              <div style={{ marginTop: "10px" }}>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => navigate({ screen: "training" })}
                >
                  Open training
                </button>
              </div>
            </div>
          </section>

          {/* Owner Move Classifications */}
          <section className="card" aria-label="Owner move classifications">
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "baseline",
                flexWrap: "wrap",
                gap: "8px",
                marginBottom: "12px",
              }}
            >
              <h2 className="card-title" style={{ margin: 0 }}>
                Owner move classifications
              </h2>
              <span
                className="mono"
                style={{ fontSize: "11px", color: "var(--text-muted)" }}
              >
                Owner moves only — complete runs (n={analysedComplete} games,{" "}
                {scoredMoves} scored moves). Differs from Chess.com.
              </span>
            </div>

            <div
              style={{
                display: "grid",
                gridTemplateColumns: "repeat(auto-fill, minmax(175px, 1fr))",
                gap: "10px",
              }}
            >
              {OWNER_CLASS_ORDER.map((cls) => {
                const count = data.stats.class_counts_all[cls];
                const rate = getScoredRate(
                  data.stats.rates_per_100_scored_moves,
                  cls,
                );
                return (
                  <div
                    key={cls}
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: "6px",
                      padding: "10px 12px",
                      backgroundColor: "var(--bg-surface-elevated)",
                      border: "1px solid var(--border-subtle)",
                      borderRadius: "var(--radius-sm)",
                    }}
                  >
                    <ClassificationBadge
                      classification={cls}
                      size="sm"
                      showTags={false}
                    />
                    <div
                      className="mono"
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        alignItems: "baseline",
                        fontSize: "15px",
                        fontWeight: 600,
                      }}
                    >
                      <span>{hasCompleteAnalysis ? count : "—"}</span>
                      <span
                        style={{
                          fontSize: "11px",
                          fontWeight: 400,
                          color: "var(--text-muted)",
                        }}
                      >
                        {rate !== null ? `${fmtNum(rate)}/100` : "—"}
                      </span>
                    </div>
                  </div>
                );
              })}
            </div>

            {hasCompleteAnalysis && (
              <div
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  gap: "16px",
                  marginTop: "12px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
                className="mono"
              >
                <span>
                  Blunders/game: {fmtNum(data.stats.blunders_per_game_complete)}
                </span>
                <span>
                  Mistakes/game: {fmtNum(data.stats.mistakes_per_game_complete)}
                </span>
                <span>
                  Inaccuracies/game:{" "}
                  {fmtNum(data.stats.inaccuracies_per_game_complete)}
                </span>
              </div>
            )}
          </section>

          {/* Phase Performance */}
          <section className="card" aria-label="Performance by game phase">
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "baseline",
                flexWrap: "wrap",
                gap: "8px",
                marginBottom: "12px",
              }}
            >
              <h2 className="card-title" style={{ margin: 0 }}>
                Phase performance
              </h2>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => navigate({ screen: "progress" })}
              >
                Open progress report
              </button>
            </div>
            <div
              style={{
                display: "grid",
                gridTemplateColumns: "repeat(auto-fit, minmax(220px, 1fr))",
                gap: "12px",
              }}
            >
              {(
                [
                  ["Opening", data.stats.phase_stats.opening],
                  ["Middlegame", data.stats.phase_stats.middlegame],
                  ["Endgame", data.stats.phase_stats.endgame],
                ] as const
              ).map(([label, bucket]) => (
                <div
                  key={label}
                  style={{
                    padding: "12px 14px",
                    backgroundColor: "var(--bg-surface-elevated)",
                    border: "1px solid var(--border-subtle)",
                    borderRadius: "var(--radius-sm)",
                    display: "flex",
                    flexDirection: "column",
                    gap: "6px",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      justifyContent: "space-between",
                      alignItems: "center",
                    }}
                  >
                    <strong style={{ fontSize: "13px" }}>{label}</strong>
                    <span
                      className="mono"
                      style={{ fontSize: "11px", color: "var(--text-muted)" }}
                    >
                      n = {bucket.scored_move_count} moves
                    </span>
                  </div>
                  <div
                    className="mono"
                    style={{ fontSize: "13px", display: "flex", gap: "14px" }}
                  >
                    <span>Acc: {fmtPct(bucket.accuracy)}</span>
                    <span>ACPL: {fmtNum(bucket.acpl)}</span>
                  </div>
                  <div
                    className="mono"
                    style={{ fontSize: "11px", color: "var(--text-secondary)" }}
                  >
                    {bucket.scored_move_count > 0
                      ? `B ${bucket.blunders} · M ${bucket.mistakes} · I ${bucket.inaccuracies} · MW ${bucket.missed_wins}`
                      : "—"}
                  </div>
                </div>
              ))}
            </div>
          </section>

          {/* Recent Games */}
          <section className="card" aria-label="Recent games">
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                flexWrap: "wrap",
                gap: "8px",
                marginBottom: "12px",
              }}
            >
              <h2 className="card-title" style={{ margin: 0 }}>
                Recent games
              </h2>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => navigate({ screen: "library" })}
              >
                View all in library
              </button>
            </div>

            {data.recent_games.length === 0 ? (
              <p className="card-text">
                {data.total_imported === 0
                  ? "No games imported yet."
                  : "No games match the current filters."}
              </p>
            ) : (
              <div style={{ overflowX: "auto" }}>
                <table
                  style={{
                    width: "100%",
                    borderCollapse: "collapse",
                    fontSize: "13px",
                  }}
                >
                  <thead>
                    <tr
                      style={{
                        borderBottom: "1px solid var(--border-strong)",
                        textAlign: "left",
                        color: "var(--text-muted)",
                        fontSize: "12px",
                      }}
                    >
                      <th style={{ padding: "8px 10px" }}>Date</th>
                      <th style={{ padding: "8px 10px" }}>Match</th>
                      <th style={{ padding: "8px 10px" }}>Result</th>
                      <th style={{ padding: "8px 10px" }}>Color</th>
                      <th style={{ padding: "8px 10px" }}>Opening</th>
                      <th style={{ padding: "8px 10px" }}>Status</th>
                      <th style={{ padding: "8px 10px", textAlign: "right" }}>
                        Accuracy
                      </th>
                      <th style={{ padding: "8px 10px", textAlign: "right" }}>
                        Action
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {data.recent_games.map((game) => (
                      <tr
                        key={game.game_id}
                        style={{
                          borderBottom: "1px solid var(--border-subtle)",
                        }}
                      >
                        <td
                          className="mono"
                          style={{
                            padding: "8px 10px",
                            whiteSpace: "nowrap",
                            color: "var(--text-secondary)",
                          }}
                        >
                          {game.played_date ?? "—"}
                        </td>
                        <td style={{ padding: "8px 10px" }}>
                          <button
                            type="button"
                            onClick={() =>
                              navigate({
                                screen: "review",
                                gameId: game.game_id,
                              })
                            }
                            style={{
                              background: "none",
                              border: "none",
                              padding: 0,
                              color: "var(--accent)",
                              cursor: "pointer",
                              textAlign: "left",
                              fontWeight: 500,
                            }}
                          >
                            {game.white ?? "?"} vs {game.black ?? "?"}
                          </button>
                        </td>
                        <td className="mono" style={{ padding: "8px 10px" }}>
                          {game.result}
                        </td>
                        <td
                          style={{
                            padding: "8px 10px",
                            textTransform: game.user_color
                              ? "capitalize"
                              : "none",
                            color: game.user_color
                              ? undefined
                              : "var(--text-muted)",
                          }}
                        >
                          {game.user_color ?? "Unknown"}
                        </td>
                        <td
                          style={{
                            padding: "8px 10px",
                            color: "var(--text-secondary)",
                            maxWidth: "240px",
                            overflow: "hidden",
                            textOverflow: "ellipsis",
                            whiteSpace: "nowrap",
                          }}
                        >
                          {formatOpeningLabel(game.eco, game.opening_name)}
                        </td>
                        <td style={{ padding: "8px 10px" }}>
                          <span
                            className="state-tag"
                            style={{
                              fontSize: "10px",
                              borderColor: game.is_partial
                                ? "var(--status-warn-border)"
                                : game.analysis_status === "complete"
                                  ? "var(--accent-border)"
                                  : "var(--border-strong)",
                              color: game.is_partial
                                ? "var(--status-warn)"
                                : game.analysis_status === "complete"
                                  ? "var(--accent)"
                                  : "var(--text-secondary)",
                            }}
                          >
                            {game.is_partial ? "Partial" : game.analysis_status}
                          </span>
                        </td>
                        <td
                          className="mono"
                          style={{ padding: "8px 10px", textAlign: "right" }}
                        >
                          {fmtPct(game.owner_accuracy)}
                        </td>
                        <td style={{ padding: "8px 10px", textAlign: "right" }}>
                          <button
                            type="button"
                            className="btn btn-compact"
                            onClick={() =>
                              navigate({
                                screen: "review",
                                gameId: game.game_id,
                              })
                            }
                          >
                            Review
                          </button>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}
    </div>
  );
}

function KpiTile({
  label,
  value,
  note,
}: {
  label: string;
  value: string;
  note: string;
}) {
  return (
    <div
      className="card"
      style={{
        padding: "16px",
        display: "flex",
        flexDirection: "column",
        gap: "4px",
      }}
    >
      <span
        style={{
          fontSize: "12px",
          fontWeight: 500,
          color: "var(--text-muted)",
        }}
      >
        {label}
      </span>
      <span
        className="mono"
        style={{
          fontSize: "24px",
          fontWeight: 700,
          color: "var(--text-primary)",
          letterSpacing: "-0.02em",
        }}
      >
        {value}
      </span>
      <span style={{ fontSize: "12px", color: "var(--text-secondary)" }}>
        {note}
      </span>
    </div>
  );
}

function MiniStat({
  label,
  value,
  sub,
  color,
}: {
  label: string;
  value: string;
  sub: string;
  color?: string;
}) {
  return (
    <div style={{ display: "flex", flexDirection: "column", gap: "2px" }}>
      <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
        {label}
      </span>
      <span
        className="mono"
        style={{
          fontSize: "18px",
          fontWeight: 700,
          color: color ?? "var(--text-primary)",
        }}
      >
        {value}
      </span>
      <span style={{ fontSize: "11px", color: "var(--text-secondary)" }}>
        {sub}
      </span>
    </div>
  );
}

export function formatCountOrDash(value: number | null | undefined): string {
  return fmtCount(value);
}
