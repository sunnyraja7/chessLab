// SPDX-License-Identifier: GPL-3.0-or-later

import {
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  Bar,
  BarChart,
  CartesianGrid,
  Cell,
  ResponsiveContainer,
  Tooltip,
  type TooltipContentProps,
  XAxis,
  YAxis,
} from "recharts";
import type { ScreenId } from "../../app/routes";
import {
  CLASSIFICATION_META,
  ClassificationBadge,
  type MoveClassification,
} from "../../components/ClassificationBadge";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { PatternEntry } from "../../lib/generated/PatternEntry";
import type { PatternEvidence } from "../../lib/generated/PatternEvidence";
import {
  type AppError,
  type PatternsReport,
  patternsReport,
  type StatsFilter,
} from "../../lib/ipc";

const EMPTY_VALUE = "—";
const WEAKNESS_MIN_ANALYSED_GAMES = 20;
const WEAKNESS_MIN_OCCURRENCES = 5;
const WEAKNESS_MIN_DISTINCT_GAMES = 3;
const TREND_MIN_GAMES_PER_SIDE = 20;

export interface WeaknessesNavigationDetail {
  screen: ScreenId;
  gameId?: number;
  ply?: number;
  fen?: string;
}

export interface WeaknessesScreenProps {
  onNavigate?: (detail: WeaknessesNavigationDetail) => void;
}

type StatusFilter = "all" | "weakness" | "too_little_data";

const TAG_LABELS: Readonly<Record<string, string>> = {
  knight_fork: "Knight fork",
  queen_fork: "Queen fork",
  bishop_fork: "Bishop fork",
  rook_fork: "Rook fork",
  pawn_fork: "Pawn fork",
  other_fork: "Other fork",
  fork: "Fork",
  double_attack: "Double attack",
  pin: "Pin",
  absolute_pin: "Absolute pin",
  relative_pin: "Relative pin",
  skewer: "Skewer",
  discovered_attack: "Discovered attack",
  hanging_piece: "Hanging piece",
  missed_capture: "Missed capture",
  missed_mate: "Missed mate",
  allowed_mate: "Allowed mate",
  back_rank: "Back rank",
  missed_defence: "Missed defence",
  missed_defensive_move: "Missed defensive move",
  king_safety: "King safety",
  pawn_structure: "Pawn structure",
  bad_exchange: "Bad exchange",
  poor_exchange: "Poor exchange",
  material_miscalculation: "Material miscalculation",
  endgame_error: "Endgame error",
  positional_inaccuracy: "Positional inaccuracy",
};

function formatTagLabel(tag: string): string {
  const known = TAG_LABELS[tag];
  if (known) {
    return known;
  }
  const cleaned = tag.replace(/_/g, " ").trim();
  if (!cleaned) {
    return tag;
  }
  return cleaned.charAt(0).toUpperCase() + cleaned.slice(1);
}

function formatDirection(direction: string | null): string {
  if (!direction) {
    return EMPTY_VALUE;
  }
  if (direction === "allowed") {
    return "Allowed";
  }
  if (direction === "missed") {
    return "Missed";
  }
  return direction.charAt(0).toUpperCase() + direction.slice(1);
}

function formatPlyLabel(ply: number, san: string | null): string {
  if (ply <= 0) {
    return "Start";
  }
  const moveNo = Math.ceil(ply / 2);
  const sep = ply % 2 === 1 ? "." : "...";
  return san ? `${moveNo}${sep} ${san}` : `${moveNo}${sep} (ply ${ply})`;
}

function isMoveClassification(
  value: string | null | undefined,
): value is MoveClassification {
  return typeof value === "string" && value in CLASSIFICATION_META;
}

function fmtNum(
  value: number | null | undefined,
  decimals = 2,
  suffix = "",
  denominator?: number,
): string {
  if (denominator !== undefined && denominator <= 0) {
    return EMPTY_VALUE;
  }
  if (typeof value !== "number" || !Number.isFinite(value)) {
    return EMPTY_VALUE;
  }
  return `${value.toFixed(decimals)}${suffix}`;
}

/**
 * Defense-in-depth F2 threshold check:
 * Never classify a motif as a weakness unless backend status AND all raw counts satisfy F2.
 */
function isConfirmedWeakness(
  entry: PatternEntry,
  analysedGames: number,
): boolean {
  return (
    entry.status === "weakness" &&
    analysedGames >= WEAKNESS_MIN_ANALYSED_GAMES &&
    entry.count >= WEAKNESS_MIN_OCCURRENCES &&
    entry.games_affected >= WEAKNESS_MIN_DISTINCT_GAMES
  );
}

function isTrendAvailable(entry: PatternEntry): boolean {
  return (
    entry.trend.status === "available" &&
    entry.trend.recent_games >= TREND_MIN_GAMES_PER_SIDE &&
    entry.trend.older_games >= TREND_MIN_GAMES_PER_SIDE &&
    entry.trend.direction !== null
  );
}

function getTooLittleDataReason(
  entry: PatternEntry,
  analysedGames: number,
): string {
  const gaps: string[] = [];
  if (analysedGames < WEAKNESS_MIN_ANALYSED_GAMES) {
    gaps.push(`${analysedGames}/${WEAKNESS_MIN_ANALYSED_GAMES} analysed games`);
  }
  if (entry.count < WEAKNESS_MIN_OCCURRENCES) {
    gaps.push(`${entry.count}/${WEAKNESS_MIN_OCCURRENCES} occurrences`);
  }
  if (entry.games_affected < WEAKNESS_MIN_DISTINCT_GAMES) {
    gaps.push(
      `${entry.games_affected}/${WEAKNESS_MIN_DISTINCT_GAMES} distinct games`,
    );
  }
  return gaps.length > 0 ? `Needs: ${gaps.join(", ")}` : "Below threshold";
}

function formatTrendDirectionLabel(direction: string | null): string {
  switch (direction) {
    case "improving":
      return "↓ Improving";
    case "worsening":
      return "↑ Worsening";
    case "stable":
      return "→ Stable";
    default:
      return "too little data";
  }
}

const inputStyle: CSSProperties = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  fontSize: "13px",
  color: "var(--text-primary)",
  minWidth: "120px",
};

const labelStyle: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  gap: "4px",
  fontSize: "12px",
  color: "var(--text-secondary)",
  fontWeight: 500,
};

const badgeBaseStyle: CSSProperties = {
  display: "inline-flex",
  alignItems: "center",
  gap: "4px",
  padding: "2px 8px",
  borderRadius: "999px",
  fontSize: "11px",
  fontWeight: 700,
  whiteSpace: "nowrap",
};

const evidenceButtonStyle: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  alignItems: "flex-start",
  gap: "4px",
  width: "100%",
  textAlign: "left",
  padding: "10px 12px",
  borderRadius: "var(--radius-sm)",
  border: "1px solid var(--border-subtle)",
  backgroundColor: "var(--bg-surface-elevated)",
  color: "var(--text-primary)",
  cursor: "pointer",
};

interface EpChartRow {
  label: string;
  epLost: number;
  confirmed: boolean;
  count: number;
  games: number;
}

function EpTooltip({ active, payload }: TooltipContentProps) {
  if (!active || !payload || payload.length === 0) {
    return null;
  }
  const row = payload[0]?.payload as EpChartRow | undefined;
  if (!row) {
    return null;
  }
  return (
    <div
      style={{
        padding: "8px 10px",
        borderRadius: "6px",
        border: "1px solid var(--border-strong)",
        backgroundColor: "var(--bg-surface-elevated)",
        color: "var(--text-primary)",
        fontSize: "12px",
        boxShadow: "0 6px 18px rgba(0, 0, 0, 0.3)",
      }}
    >
      <div style={{ fontWeight: 700 }}>{row.label}</div>
      <div className="mono">EP lost: {row.epLost.toFixed(2)}</div>
      <div style={{ color: "var(--text-secondary)" }}>
        {row.count} occurrences across {row.games} games
      </div>
      <div style={{ fontWeight: 600 }}>
        Status: {row.confirmed ? "Confirmed weakness" : "too little data"}
      </div>
    </div>
  );
}

/**
 * Blunder Pattern Detector / Weaknesses screen (SPEC Part 3.8 F2 & Part 11).
 * Strictly enforces F2 evidence thresholds: patterns below >=20 analysed games,
 * >=5 occurrences, and >=3 distinct games are ALWAYS labelled "too little data"
 * with raw counts. Trends require >=20 games on each side.
 */
export function WeaknessesScreen({ onNavigate }: WeaknessesScreenProps = {}) {
  const [platformInput, setPlatformInput] = useState("");
  const [timeControlInput, setTimeControlInput] = useState("");
  const [colorFilter, setColorFilter] = useState("all");
  const [appliedPlatform, setAppliedPlatform] = useState("");
  const [appliedTimeControl, setAppliedTimeControl] = useState("");
  const [evidenceLimit, setEvidenceLimit] = useState(10);
  const [statusFilter, setStatusFilter] = useState<StatusFilter>("all");

  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [report, setReport] = useState<PatternsReport | null>(null);

  const mountedRef = useRef(true);
  const reqSeqRef = useRef(0);
  const hasLoadedRef = useRef(false);

  const navigate = useCallback(
    (detail: WeaknessesNavigationDetail) => {
      if (onNavigate) {
        onNavigate(detail);
        return;
      }
      window.dispatchEvent(new CustomEvent("chesslab:navigate", { detail }));
    },
    [onNavigate],
  );

  const activeFilters = useMemo<StatsFilter>(
    () => ({
      platform: appliedPlatform.trim() ? appliedPlatform.trim() : null,
      time_control: appliedTimeControl.trim()
        ? appliedTimeControl.trim()
        : null,
      color: colorFilter === "all" ? null : colorFilter,
    }),
    [appliedPlatform, appliedTimeControl, colorFilter],
  );

  const loadReport = useCallback(
    async (forceInitial?: boolean) => {
      const reqId = ++reqSeqRef.current;
      const isInitial = forceInitial ?? !hasLoadedRef.current;
      if (isInitial) {
        setLoading(true);
      } else {
        setRefreshing(true);
      }
      setError(null);

      const res = await patternsReport(activeFilters, {
        evidence_limit: evidenceLimit,
      });

      if (!mountedRef.current || reqId !== reqSeqRef.current) {
        return;
      }

      hasLoadedRef.current = true;
      if (res.ok) {
        setReport(res.data);
      } else {
        setReport(null);
        setError(res.error);
      }
      setLoading(false);
      setRefreshing(false);
    },
    [activeFilters, evidenceLimit],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    void loadReport();
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void loadReport();
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [loadReport]);

  const handleApplyFilters = (event: React.FormEvent) => {
    event.preventDefault();
    setAppliedPlatform(platformInput);
    setAppliedTimeControl(timeControlInput);
  };

  const handleResetFilters = () => {
    setPlatformInput("");
    setTimeControlInput("");
    setAppliedPlatform("");
    setAppliedTimeControl("");
    setColorFilter("all");
  };

  const openEvidence = (ev: PatternEvidence) => {
    navigate({
      screen: "review",
      gameId: ev.game_id,
      ply: ev.ply,
      fen: ev.fen_before ?? undefined,
    });
  };

  const analysedGames = report?.analysed_games ?? 0;
  const ownerScoredMoves = report?.owner_scored_moves ?? 0;

  const filteredPatterns = useMemo(() => {
    if (!report) {
      return [];
    }
    return report.patterns.filter((entry) => {
      const confirmed = isConfirmedWeakness(entry, report.analysed_games);
      if (statusFilter === "weakness") {
        return confirmed;
      }
      if (statusFilter === "too_little_data") {
        return !confirmed;
      }
      return true;
    });
  }, [report, statusFilter]);

  const confirmedCount = useMemo(() => {
    if (!report) {
      return 0;
    }
    return report.patterns.filter((e) =>
      isConfirmedWeakness(e, report.analysed_games),
    ).length;
  }, [report]);

  const chartData = useMemo<EpChartRow[]>(() => {
    if (!report) {
      return [];
    }
    return report.patterns
      .slice(0, 10)
      .filter((entry) => entry.total_expected_points_lost > 0)
      .map((entry) => ({
        label: `${formatTagLabel(entry.tag)}${entry.direction ? ` (${formatDirection(entry.direction)})` : ""}`,
        epLost: Number(entry.total_expected_points_lost.toFixed(3)),
        confirmed: isConfirmedWeakness(entry, report.analysed_games),
        count: entry.count,
        games: entry.games_affected,
      }));
  }, [report]);

  const verifiedCallout = useMemo(() => {
    if (!report?.weakest_pattern) {
      return null;
    }
    const w = report.weakest_pattern;
    if (
      report.analysed_games >= WEAKNESS_MIN_ANALYSED_GAMES &&
      w.count >= WEAKNESS_MIN_OCCURRENCES &&
      w.games_affected >= WEAKNESS_MIN_DISTINCT_GAMES
    ) {
      return w;
    }
    return null;
  }, [report]);

  return (
    <div className="screen" data-testid="weaknesses-screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Weaknesses</h1>
          <p className="screen-subtitle">
            Recurring confirmed motifs across completely analysed games. Every
            label obeys F2 evidence thresholds so small samples are never
            dressed up as weaknesses.
          </p>
        </div>
        <button
          type="button"
          className="btn"
          onClick={() => void loadReport(false)}
          disabled={loading || refreshing}
        >
          {refreshing ? "Refreshing…" : "Refresh"}
        </button>
      </header>

      {/* Filters */}
      <section className="card" aria-label="Weakness report filters">
        <form
          onSubmit={handleApplyFilters}
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "12px",
            alignItems: "flex-end",
          }}
        >
          <label style={labelStyle}>
            Platform
            <input
              type="text"
              style={inputStyle}
              placeholder="All platforms"
              value={platformInput}
              onChange={(e) => setPlatformInput(e.target.value)}
            />
          </label>
          <label style={labelStyle}>
            Time control
            <input
              type="text"
              style={inputStyle}
              placeholder="e.g. 600+0"
              value={timeControlInput}
              onChange={(e) => setTimeControlInput(e.target.value)}
            />
          </label>
          <label style={labelStyle}>
            Colour
            <select
              style={inputStyle}
              value={colorFilter}
              onChange={(e) => setColorFilter(e.target.value)}
            >
              <option value="all">All colours</option>
              <option value="white">White</option>
              <option value="black">Black</option>
            </select>
          </label>
          <label style={labelStyle}>
            Evidence / pattern
            <select
              style={inputStyle}
              value={String(evidenceLimit)}
              onChange={(e) => setEvidenceLimit(Number(e.target.value))}
            >
              <option value="5">5 positions</option>
              <option value="10">10 positions</option>
              <option value="25">25 positions</option>
              <option value="0">All positions</option>
            </select>
          </label>
          <div style={{ display: "flex", gap: "8px" }}>
            <button type="submit" className="btn btn-compact">
              Apply filters
            </button>
            <button
              type="button"
              className="btn btn-compact"
              onClick={handleResetFilters}
            >
              Reset
            </button>
          </div>
        </form>
      </section>

      {loading && !report && (
        <ScreenStateView
          kind="loading"
          title="Loading blunder pattern report"
          message="Aggregating confirmed motif evidence across completely analysed games."
        />
      )}

      {error && !loading && (
        <ScreenStateView
          kind="error"
          title="Weakness report unavailable"
          message={error.message}
          error={error}
          action={
            <button
              type="button"
              className="btn"
              onClick={() => void loadReport(true)}
            >
              Retry
            </button>
          }
        />
      )}

      {report && (
        <>
          {/* Sample Size & Threshold Summary */}
          <section
            className="card"
            aria-label="Evidence thresholds and sample size"
            data-testid="weaknesses-sample-strip"
          >
            <dl className="diag-list">
              <dt>Analysed games (n)</dt>
              <dd>
                {analysedGames} complete{" "}
                {analysedGames < WEAKNESS_MIN_ANALYSED_GAMES
                  ? `(too little data — requires ≥ ${WEAKNESS_MIN_ANALYSED_GAMES})`
                  : `(meets ≥ ${WEAKNESS_MIN_ANALYSED_GAMES} threshold)`}
              </dd>
              <dt>Owner scored moves</dt>
              <dd>{ownerScoredMoves} (non-book, non-forced)</dd>
              <dt>Confirmed weaknesses</dt>
              <dd>
                {confirmedCount} of {report.patterns.length} observed motifs
              </dd>
              <dt>Trend comparison</dt>
              <dd>
                {report.trend_status === "available" &&
                report.trend_games_per_side >= TREND_MIN_GAMES_PER_SIDE
                  ? `Available (${report.trend_games_per_side} games per side)`
                  : `too little data (${report.trend_games_per_side} games per side; requires ≥ ${TREND_MIN_GAMES_PER_SIDE} per side)`}
              </dd>
            </dl>
            <p
              style={{
                margin: "10px 0 0",
                fontSize: "12px",
                color: "var(--text-muted)",
              }}
            >
              F2 rule: A motif is called a <strong>Weakness</strong> only with ≥{" "}
              {WEAKNESS_MIN_ANALYSED_GAMES} analysed games, ≥{" "}
              {WEAKNESS_MIN_OCCURRENCES} occurrences, and ≥{" "}
              {WEAKNESS_MIN_DISTINCT_GAMES} distinct games. Below threshold, raw
              counts are shown labelled{" "}
              <strong className="mono">"too little data"</strong>. Only{" "}
              <code>confirmed</code> engine-line motifs feed statistics.
            </p>
          </section>

          {report.mixed_runs_warning && (
            <div
              className="state-panel state-panel--partial"
              role="alert"
              data-testid="weaknesses-mixed-warning"
            >
              <div className="state-header">
                <span className="state-tag">Mixed Profiles</span>
                <h2 className="state-title">
                  Inconsistent analysis settings detected
                </h2>
              </div>
              <p className="state-message">
                {report.mixed_runs_warning.message}
              </p>
              <p className="state-meta">
                Profiles:{" "}
                {report.mixed_runs_warning.profiles.join(", ") || EMPTY_VALUE} |
                Classifier versions:{" "}
                {report.mixed_runs_warning.classifier_versions.join(", ") ||
                  EMPTY_VALUE}
              </p>
              <div className="state-actions">
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => navigate({ screen: "queue" })}
                >
                  Open Queue to re-analyse
                </button>
              </div>
            </div>
          )}

          {/* Callout */}
          {verifiedCallout ? (
            <section
              className="state-panel state-panel--error"
              aria-label="Top confirmed weakness"
              data-testid="top-weakness-callout"
            >
              <div className="state-header">
                <span className="state-tag">Confirmed Weakness</span>
                <h2 className="state-title">
                  {formatTagLabel(verifiedCallout.tag)}
                  {verifiedCallout.direction
                    ? ` (${formatDirection(verifiedCallout.direction)})`
                    : ""}
                </h2>
              </div>
              <p className="state-message">
                {verifiedCallout.count} occurrences across{" "}
                {verifiedCallout.games_affected} games (out of{" "}
                {verifiedCallout.analysed_games} analysed). Rate:{" "}
                {fmtNum(
                  verifiedCallout.rate_per_100_scored_moves,
                  2,
                  " / 100 moves",
                  ownerScoredMoves,
                )}
                . Total expected points lost:{" "}
                {fmtNum(verifiedCallout.total_expected_points_lost, 2)}.
              </p>
            </section>
          ) : (
            <section
              className="state-panel state-panel--partial"
              aria-label="Weakness threshold status"
              data-testid="no-weakness-callout"
            >
              <div className="state-header">
                <span className="state-tag">too little data</span>
                <h2 className="state-title">
                  No confirmed weakness meets the threshold yet
                </h2>
              </div>
              <p className="state-message">
                {analysedGames < WEAKNESS_MIN_ANALYSED_GAMES
                  ? `Only ${analysedGames} of ${WEAKNESS_MIN_ANALYSED_GAMES} required analysed games are available. Any observed motifs below show raw counts labelled "too little data".`
                  : 'None of the observed motifs have reached both ≥ 5 occurrences and ≥ 3 distinct games. Raw counts remain labelled "too little data".'}
              </p>
            </section>
          )}

          {report.patterns.length === 0 ? (
            <ScreenStateView
              kind="empty"
              title="No confirmed motif occurrences yet"
              message={
                analysedGames === 0
                  ? "No completely analysed games match the active filters. Import and analyse games to detect recurring tactical and positional motifs."
                  : "Zero confirmed motif tags were recorded across the matching completely analysed games."
              }
              action={
                analysedGames === 0 ? (
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => navigate({ screen: "queue" })}
                  >
                    Open Analysis Queue
                  </button>
                ) : undefined
              }
            />
          ) : (
            <>
              {/* Bar chart of expected points lost */}
              {chartData.length > 0 && (
                <section
                  className="card"
                  aria-label="Expected points lost by motif"
                >
                  <div
                    style={{
                      display: "flex",
                      flexWrap: "wrap",
                      justifyContent: "space-between",
                      alignItems: "center",
                      gap: "8px",
                      marginBottom: "8px",
                    }}
                  >
                    <h2 className="card-title" style={{ margin: 0 }}>
                      Expected points lost by motif (top 10)
                    </h2>
                    <div
                      style={{
                        display: "flex",
                        gap: "12px",
                        fontSize: "11px",
                        color: "var(--text-secondary)",
                      }}
                    >
                      <span>■ Confirmed weakness</span>
                      <span style={{ color: "var(--text-muted)" }}>
                        ■ too little data
                      </span>
                    </div>
                  </div>
                  <div
                    style={{
                      width: "100%",
                      height: Math.max(200, chartData.length * 36),
                    }}
                  >
                    <ResponsiveContainer
                      width="100%"
                      height="100%"
                      minWidth={0}
                      initialDimension={{
                        width: 480,
                        height: Math.max(200, chartData.length * 36),
                      }}
                    >
                      <BarChart
                        data={chartData}
                        layout="vertical"
                        margin={{ top: 4, right: 20, left: 20, bottom: 4 }}
                      >
                        <CartesianGrid
                          stroke="var(--border-subtle)"
                          strokeDasharray="3 3"
                          horizontal={false}
                        />
                        <XAxis
                          type="number"
                          tick={{ fill: "var(--text-muted)", fontSize: 11 }}
                          stroke="var(--border-strong)"
                        />
                        <YAxis
                          type="category"
                          dataKey="label"
                          width={165}
                          tick={{ fill: "var(--text-secondary)", fontSize: 11 }}
                          stroke="var(--border-strong)"
                        />
                        <Tooltip content={EpTooltip} />
                        <Bar
                          dataKey="epLost"
                          name="Expected points lost"
                          radius={[0, 4, 4, 0]}
                          isAnimationActive={false}
                        >
                          {chartData.map((row) => (
                            <Cell
                              key={row.label}
                              fill={
                                row.confirmed
                                  ? "var(--status-error)"
                                  : "var(--text-muted)"
                              }
                            />
                          ))}
                        </Bar>
                      </BarChart>
                    </ResponsiveContainer>
                  </div>
                </section>
              )}

              {/* Status filter tabs */}
              <div
                className="licence-tabs"
                role="tablist"
                aria-label="Filter patterns by threshold status"
                style={{ marginBottom: 0 }}
              >
                <button
                  type="button"
                  role="tab"
                  aria-selected={statusFilter === "all"}
                  className="licence-tab"
                  onClick={() => setStatusFilter("all")}
                >
                  All ({report.patterns.length})
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={statusFilter === "weakness"}
                  className="licence-tab"
                  onClick={() => setStatusFilter("weakness")}
                >
                  Confirmed weaknesses ({confirmedCount})
                </button>
                <button
                  type="button"
                  role="tab"
                  aria-selected={statusFilter === "too_little_data"}
                  className="licence-tab"
                  onClick={() => setStatusFilter("too_little_data")}
                >
                  too little data ({report.patterns.length - confirmedCount})
                </button>
              </div>

              {filteredPatterns.length === 0 ? (
                <ScreenStateView
                  kind="empty"
                  title="No motifs in this filter"
                  message="No recorded motifs match the selected threshold filter."
                />
              ) : (
                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                  }}
                >
                  {filteredPatterns.map((entry) => {
                    const confirmed = isConfirmedWeakness(
                      entry,
                      report.analysed_games,
                    );
                    const trendOk = isTrendAvailable(entry);
                    const key = `${entry.tag}::${entry.direction ?? "none"}`;

                    return (
                      <section
                        key={key}
                        className="card"
                        data-testid={`pattern-card-${entry.tag}`}
                        data-pattern-status={
                          confirmed ? "weakness" : "too_little_data"
                        }
                      >
                        <div
                          style={{
                            display: "flex",
                            flexWrap: "wrap",
                            justifyContent: "space-between",
                            alignItems: "flex-start",
                            gap: "10px",
                            marginBottom: "12px",
                          }}
                        >
                          <div>
                            <div
                              style={{
                                display: "flex",
                                flexWrap: "wrap",
                                alignItems: "center",
                                gap: "8px",
                              }}
                            >
                              <h3 className="card-title" style={{ margin: 0 }}>
                                {formatTagLabel(entry.tag)}
                              </h3>
                              {entry.direction && (
                                <span
                                  style={{
                                    ...badgeBaseStyle,
                                    border: "1px solid var(--border-strong)",
                                    backgroundColor:
                                      "var(--bg-surface-elevated)",
                                    color: "var(--text-secondary)",
                                  }}
                                >
                                  {formatDirection(entry.direction)}
                                </span>
                              )}
                              {confirmed ? (
                                <span
                                  style={{
                                    ...badgeBaseStyle,
                                    border:
                                      "1px solid var(--status-error-border)",
                                    backgroundColor: "var(--status-error-soft)",
                                    color: "var(--status-error)",
                                  }}
                                >
                                  ▲ Weakness
                                </span>
                              ) : (
                                <span
                                  style={{
                                    ...badgeBaseStyle,
                                    border:
                                      "1px solid var(--status-warn-border)",
                                    backgroundColor: "var(--status-warn-soft)",
                                    color: "var(--status-warn)",
                                  }}
                                >
                                  ○ too little data
                                </span>
                              )}
                            </div>
                            {!confirmed && (
                              <p
                                style={{
                                  margin: "4px 0 0",
                                  fontSize: "12px",
                                  color: "var(--text-muted)",
                                }}
                              >
                                {getTooLittleDataReason(
                                  entry,
                                  report.analysed_games,
                                )}
                              </p>
                            )}
                          </div>

                          <div
                            style={{
                              fontSize: "12px",
                              color: "var(--text-secondary)",
                              textAlign: "right",
                            }}
                          >
                            <div style={{ fontWeight: 600 }}>
                              Trend:{" "}
                              {trendOk ? (
                                <span>
                                  {formatTrendDirectionLabel(
                                    entry.trend.direction,
                                  )}
                                  {entry.trend.delta_rate_per_100 !== null
                                    ? ` (${entry.trend.delta_rate_per_100 > 0 ? "+" : ""}${entry.trend.delta_rate_per_100.toFixed(2)} / 100)`
                                    : ""}
                                </span>
                              ) : (
                                <span>too little data</span>
                              )}
                            </div>
                            <div
                              className="mono"
                              style={{
                                fontSize: "11px",
                                color: "var(--text-muted)",
                              }}
                            >
                              {trendOk
                                ? `Recent ${fmtNum(entry.trend.recent_rate_per_100, 2)} (n=${entry.trend.recent_games}) vs Older ${fmtNum(entry.trend.older_rate_per_100, 2)} (n=${entry.trend.older_games})`
                                : `${entry.trend.recent_games} recent / ${entry.trend.older_games} older (needs ≥ ${TREND_MIN_GAMES_PER_SIDE} per side)`}
                            </div>
                          </div>
                        </div>

                        <dl
                          className="diag-list"
                          style={{
                            gridTemplateColumns:
                              "repeat(auto-fit, minmax(150px, 1fr))",
                            gap: "8px 16px",
                            marginBottom: "14px",
                          }}
                        >
                          <div>
                            <dt>Count</dt>
                            <dd>{entry.count}</dd>
                          </div>
                          <div>
                            <dt>Games affected</dt>
                            <dd>{entry.games_affected}</dd>
                          </div>
                          <div>
                            <dt>Rate / 100 own moves</dt>
                            <dd>
                              {fmtNum(
                                entry.rate_per_100_scored_moves,
                                2,
                                "",
                                ownerScoredMoves,
                              )}
                            </dd>
                          </div>
                          <div>
                            <dt>Expected points lost</dt>
                            <dd>
                              {fmtNum(entry.total_expected_points_lost, 2)}
                            </dd>
                          </div>
                        </dl>

                        <div>
                          <div
                            style={{
                              fontSize: "12px",
                              fontWeight: 600,
                              color: "var(--text-secondary)",
                              marginBottom: "8px",
                            }}
                          >
                            Evidence positions ({entry.evidence.length})
                          </div>
                          {entry.evidence.length === 0 ? (
                            <p
                              style={{
                                margin: 0,
                                fontSize: "12px",
                                color: "var(--text-muted)",
                              }}
                            >
                              No evidence positions returned for this motif.
                            </p>
                          ) : (
                            <div
                              style={{
                                display: "grid",
                                gridTemplateColumns:
                                  "repeat(auto-fit, minmax(260px, 1fr))",
                                gap: "8px",
                              }}
                            >
                              {entry.evidence.map((ev) => (
                                <button
                                  key={`${ev.game_id}-${ev.run_id}-${ev.ply}`}
                                  type="button"
                                  style={evidenceButtonStyle}
                                  data-testid={`evidence-${ev.game_id}-${ev.ply}`}
                                  onClick={() => openEvidence(ev)}
                                >
                                  <div
                                    style={{
                                      display: "flex",
                                      width: "100%",
                                      justifyContent: "space-between",
                                      alignItems: "center",
                                      gap: "8px",
                                    }}
                                  >
                                    <span
                                      className="mono"
                                      style={{
                                        fontWeight: 700,
                                        fontSize: "12px",
                                      }}
                                    >
                                      Game #{ev.game_id} ·{" "}
                                      {formatPlyLabel(ev.ply, ev.san)}
                                    </span>
                                    {isMoveClassification(
                                      ev.classification,
                                    ) && (
                                      <ClassificationBadge
                                        classification={ev.classification}
                                        size="sm"
                                        showTags={false}
                                      />
                                    )}
                                  </div>
                                  <div
                                    style={{
                                      fontSize: "12px",
                                      color: "var(--text-secondary)",
                                    }}
                                  >
                                    {ev.white ?? "White"} vs{" "}
                                    {ev.black ?? "Black"} (you: {ev.user_color})
                                  </div>
                                  <div
                                    className="mono"
                                    style={{
                                      fontSize: "11px",
                                      color: "var(--text-muted)",
                                    }}
                                  >
                                    {ev.played_date ?? "undated"} · Loss:{" "}
                                    {fmtNum(ev.loss, 2, " EP")} · Open in Review
                                    →
                                  </div>
                                </button>
                              ))}
                            </div>
                          )}
                        </div>
                      </section>
                    );
                  })}
                </div>
              )}
            </>
          )}
        </>
      )}
    </div>
  );
}
