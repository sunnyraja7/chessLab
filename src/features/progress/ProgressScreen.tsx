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
  Legend,
  ResponsiveContainer,
  Tooltip,
  type TooltipContentProps,
  XAxis,
  YAxis,
} from "recharts";
import type { ScreenId } from "../../app/routes";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { AggregateStats } from "../../lib/generated/AggregateStats";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { MixedRunsWarning } from "../../lib/generated/MixedRunsWarning";
import {
  type AppError,
  type GameComparison,
  type GameQuery,
  libraryQueryGames,
  type OpeningStatsReport,
  type OpponentAnalysis,
  type PatternsReport,
  type ProgressReport,
  type ProgressWindow,
  patternsReport,
  type StatsFilter,
  statsCompareGames,
  statsOpenings,
  statsOpponent,
  statsProgress,
  statsTimeTrouble,
  type TimeTroubleReport,
} from "../../lib/ipc";
import {
  type PdfAggregateWindow,
  type PdfWeaknessRow,
  type ProgressReportInput,
  renderProgressReportPdf,
} from "../../lib/pdf";

const EMPTY_VALUE = "—";
const WEAKNESS_MIN_GAMES = 20;
const WEAKNESS_MIN_OCCURRENCES = 5;
const WEAKNESS_MIN_DISTINCT_GAMES = 3;

export interface ProgressNavigationDetail {
  screen: ScreenId;
  gameId?: number;
  ply?: number;
  fen?: string;
}

export interface ProgressScreenProps {
  onNavigate?: (detail: ProgressNavigationDetail) => void;
}

type ProgressTab = "overview" | "compare" | "opponent";

interface WindowPreset {
  id: string;
  label: string;
  window: ProgressWindow;
}

const WINDOW_PRESETS: readonly WindowPreset[] = [
  { id: "g10", label: "Last 10 games", window: { last_games: 10 } },
  { id: "g50", label: "Last 50 games", window: { last_games: 50 } },
  { id: "g100", label: "Last 100 games", window: { last_games: 100 } },
  { id: "d7", label: "Last 7 days", window: { last_days: 7 } },
  { id: "d30", label: "Last 30 days", window: { last_days: 30 } },
  { id: "d90", label: "Last 90 days", window: { last_days: 90 } },
  { id: "all", label: "All time", window: "all_time" },
];

const LIBRARY_DROPDOWN_QUERY: GameQuery = {
  filter: {
    search: null,
    date_from: null,
    date_to: null,
    opening: null,
    eco: null,
    result: null,
    color: null,
    platform: null,
    time_control: null,
    has_blunders: null,
    analysis_status: null,
    tag: null,
    include_deleted: false,
    deleted_only: false,
    primary_only: true,
  },
  sort_by: "played_date",
  sort_dir: "desc",
  page: 1,
  page_size: 100,
};

function isFiniteNum(value: number | null | undefined): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function fmtNum(
  value: number | null | undefined,
  decimals = 1,
  suffix = "",
  denominator?: number,
): string {
  if (denominator !== undefined && denominator <= 0) {
    return EMPTY_VALUE;
  }
  if (!isFiniteNum(value)) {
    return EMPTY_VALUE;
  }
  return `${value.toFixed(decimals)}${suffix}`;
}

function fmtDelta(
  current: number | null | undefined,
  preceding: number | null | undefined,
  decimals = 1,
  suffix = "",
  currentDenominator?: number,
  precedingDenominator?: number,
): string {
  if (
    (currentDenominator !== undefined && currentDenominator <= 0) ||
    (precedingDenominator !== undefined && precedingDenominator <= 0)
  ) {
    return EMPTY_VALUE;
  }
  if (!isFiniteNum(current) || !isFiniteNum(preceding)) {
    return EMPTY_VALUE;
  }
  const delta = current - preceding;
  if (!Number.isFinite(delta)) {
    return EMPTY_VALUE;
  }
  const sign = delta > 0 ? "+" : "";
  return `${sign}${delta.toFixed(decimals)}${suffix}`;
}

function fmtDurationMs(ms: number | null | undefined): string {
  if (!isFiniteNum(ms) || ms < 0) {
    return EMPTY_VALUE;
  }
  const totalSeconds = Math.round(ms / 1000);
  if (totalSeconds < 60) {
    return `${totalSeconds}s`;
  }
  const hours = Math.floor(totalSeconds / 3600);
  const minutes = Math.floor((totalSeconds % 3600) / 60);
  const seconds = totalSeconds % 60;
  if (hours > 0) {
    return `${hours}h ${String(minutes).padStart(2, "0")}m`;
  }
  return `${minutes}m ${String(seconds).padStart(2, "0")}s`;
}

function formatRange(range: readonly [string, string] | null): string {
  if (!range || range.length < 2) {
    return EMPTY_VALUE;
  }
  return `${range[0]} to ${range[1]}`;
}

function formatPlyShort(ply: number): string {
  if (ply <= 0) {
    return "Start";
  }
  const moveNo = Math.ceil(ply / 2);
  return ply % 2 === 1 ? `${moveNo}.` : `${moveNo}...`;
}

function formatGameOptionLabel(game: GameListItem): string {
  const players = `${game.white ?? "White"} vs ${game.black ?? "Black"}`;
  const date = game.played_date ?? "undated";
  const opening = game.eco ? ` (${game.eco})` : "";
  return `#${game.id} — ${players} · ${date} · ${game.result}${opening}`;
}

function getWindowLabel(win: ProgressWindow): string {
  if (win === "all_time") {
    return "All time";
  }
  if ("last_games" in win) {
    return `Last ${win.last_games} games`;
  }
  return `Last ${win.last_days} days`;
}

function isSameWindow(a: ProgressWindow, b: ProgressWindow): boolean {
  if (a === "all_time" || b === "all_time") {
    return a === b;
  }
  if ("last_games" in a && "last_games" in b) {
    return a.last_games === b.last_games;
  }
  if ("last_days" in a && "last_days" in b) {
    return a.last_days === b.last_days;
  }
  return false;
}

function isDayWindow(win: ProgressWindow): boolean {
  return win !== "all_time" && "last_days" in win;
}

function toPdfWindow(agg: AggregateStats): PdfAggregateWindow {
  const tt = agg.time_trouble;
  return {
    sample_sizes: {
      in_scope_games: agg.sample_sizes.in_scope_games,
      result_eligible_games: agg.sample_sizes.result_eligible_games,
      analysis_eligible_complete_games:
        agg.sample_sizes.analysis_eligible_complete_games,
      partial_runs_in_scope: agg.sample_sizes.partial_runs_in_scope,
      owner_total_moves_complete_runs:
        agg.sample_sizes.owner_total_moves_complete_runs,
      owner_scored_moves_non_book_non_forced:
        agg.sample_sizes.owner_scored_moves_non_book_non_forced,
    },
    wins: agg.wins,
    draws: agg.draws,
    losses: agg.losses,
    win_pct: agg.win_pct,
    draw_pct: agg.draw_pct,
    loss_pct: agg.loss_pct,
    score_pct: agg.score_pct,
    analysed_pct: agg.analysed_pct,
    avg_accuracy: agg.avg_accuracy,
    acpl: agg.acpl,
    blunders_per_game_complete: agg.blunders_per_game_complete,
    mistakes_per_game_complete: agg.mistakes_per_game_complete,
    inaccuracies_per_game_complete: agg.inaccuracies_per_game_complete,
    rates_per_100_scored_moves: {
      blunder: agg.rates_per_100_scored_moves.blunder,
      mistake: agg.rates_per_100_scored_moves.mistake,
      inaccuracy: agg.rates_per_100_scored_moves.inaccuracy,
      missed_win: agg.rates_per_100_scored_moves.missed_win,
    },
    phase_stats: agg.phase_stats,
    time_trouble: tt.has_clock_data
      ? {
          in_trouble_error_rate: tt.inside.error_rate_all_own_moves_pct,
          outside_trouble_error_rate: tt.outside.error_rate_all_own_moves_pct,
          in_trouble_accuracy: tt.inside.accuracy,
          outside_trouble_accuracy: tt.outside.accuracy,
          in_trouble_moves: tt.inside.all_own_clocked_moves,
          outside_trouble_moves: tt.outside.all_own_clocked_moves,
        }
      : null,
  };
}

function toPdfWeaknesses(report: PatternsReport | null): PdfWeaknessRow[] {
  if (!report) {
    return [];
  }
  return report.patterns.map((entry) => {
    const meetsThreshold =
      entry.status === "weakness" &&
      report.analysed_games >= WEAKNESS_MIN_GAMES &&
      entry.count >= WEAKNESS_MIN_OCCURRENCES &&
      entry.games_affected >= WEAKNESS_MIN_DISTINCT_GAMES;
    const trendReady =
      entry.trend.status === "available" &&
      entry.trend.recent_games >= WEAKNESS_MIN_GAMES &&
      entry.trend.older_games >= WEAKNESS_MIN_GAMES;
    return {
      tag: entry.tag,
      direction: entry.direction,
      status: meetsThreshold ? "weakness" : "too_little_data",
      count: entry.count,
      games_affected: entry.games_affected,
      analysed_games: report.analysed_games,
      rate_per_100_scored_moves: entry.rate_per_100_scored_moves,
      total_expected_points_lost: entry.total_expected_points_lost,
      trend_label: trendReady
        ? (entry.trend.direction ?? "stable")
        : "too little data",
    };
  });
}

function downloadPdfBytes(bytes: Uint8Array, filename: string) {
  const copy = new Uint8Array(bytes.byteLength);
  copy.set(bytes);
  const blob = new Blob([copy], { type: "application/pdf" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  anchor.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

const tableStyle: CSSProperties = {
  width: "100%",
  borderCollapse: "collapse",
  fontSize: "13px",
};

const thStyle: CSSProperties = {
  textAlign: "left",
  padding: "8px 10px",
  borderBottom: "1px solid var(--border-strong)",
  color: "var(--text-secondary)",
  fontWeight: 600,
  whiteSpace: "nowrap",
};

const thRightStyle: CSSProperties = {
  ...thStyle,
  textAlign: "right",
};

const tdStyle: CSSProperties = {
  padding: "8px 10px",
  borderBottom: "1px solid var(--border-subtle)",
  color: "var(--text-primary)",
  verticalAlign: "middle",
};

const tdRightStyle: CSSProperties = {
  ...tdStyle,
  textAlign: "right",
  fontFamily: "var(--font-mono)",
  whiteSpace: "nowrap",
};

const inputStyle: CSSProperties = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  fontSize: "13px",
  color: "var(--text-primary)",
  minWidth: "130px",
};

const labelStyle: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  gap: "4px",
  fontSize: "12px",
  color: "var(--text-secondary)",
  fontWeight: 500,
};

const kpiGridStyle: CSSProperties = {
  display: "grid",
  gridTemplateColumns: "repeat(auto-fit, minmax(195px, 1fr))",
  gap: "12px",
};

const kpiValueStyle: CSSProperties = {
  fontFamily: "var(--font-mono)",
  fontSize: "24px",
  fontWeight: 700,
  color: "var(--text-primary)",
  lineHeight: 1.2,
};

const kpiMetaStyle: CSSProperties = {
  fontSize: "12px",
  color: "var(--text-muted)",
  marginTop: "4px",
};

function PercentTooltip({ active, payload, label }: TooltipContentProps) {
  if (!active || !payload || payload.length === 0) {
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
      <div style={{ fontWeight: 700, marginBottom: "4px" }}>{label}</div>
      {payload.map((entry) => (
        <div
          key={String(entry.dataKey ?? entry.name)}
          className="mono"
          style={{ color: "var(--text-secondary)" }}
        >
          {entry.name}:{" "}
          {typeof entry.value === "number" && Number.isFinite(entry.value)
            ? `${entry.value.toFixed(1)}%`
            : EMPTY_VALUE}
        </div>
      ))}
    </div>
  );
}

function MixedWarningBanner({
  warning,
  onOpenQueue,
}: {
  warning: MixedRunsWarning;
  onOpenQueue: () => void;
}) {
  return (
    <div
      className="state-panel state-panel--partial"
      role="alert"
      data-testid="mixed-runs-warning"
    >
      <div className="state-header">
        <span className="state-tag">Mixed Profiles</span>
        <h2 className="state-title">Inconsistent analysis settings detected</h2>
      </div>
      <p className="state-message">{warning.message}</p>
      <p className="state-meta">
        Profiles:{" "}
        {warning.profiles.length > 0
          ? warning.profiles.join(", ")
          : EMPTY_VALUE}{" "}
        | Classifier versions:{" "}
        {warning.classifier_versions.length > 0
          ? warning.classifier_versions.join(", ")
          : EMPTY_VALUE}
      </p>
      <div className="state-actions">
        <button type="button" className="btn btn-compact" onClick={onOpenQueue}>
          Open Queue to re-analyse
        </button>
      </div>
    </div>
  );
}

/**
 * Progress Report screen (SPEC Parts 3.8 F5, F7, 3.9 C/F/H, and 11).
 * Displays strictly real database metrics, honest sample sizes, undated exclusions,
 * mixed-profile warnings, `"—"` for null/zero-denominator values, and local PDF export.
 */
export function ProgressScreen({ onNavigate }: ProgressScreenProps = {}) {
  const [activeTab, setActiveTab] = useState<ProgressTab>("overview");
  const [selectedWindow, setSelectedWindow] = useState<ProgressWindow>({
    last_games: 50,
  });

  // Draft filter inputs vs applied filters so typing does not spam IPC calls.
  const [platformInput, setPlatformInput] = useState("");
  const [timeControlInput, setTimeControlInput] = useState("");
  const [colorFilter, setColorFilter] = useState<string>("all");
  const [appliedPlatform, setAppliedPlatform] = useState("");
  const [appliedTimeControl, setAppliedTimeControl] = useState("");

  const [loading, setLoading] = useState(true);
  const [refreshing, setRefreshing] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [report, setReport] = useState<ProgressReport | null>(null);
  const [openingsReport, setOpeningsReport] =
    useState<OpeningStatsReport | null>(null);
  const [timeTroubleReport, setTimeTroubleReport] =
    useState<TimeTroubleReport | null>(null);
  const [libraryGames, setLibraryGames] = useState<GameListItem[]>([]);

  // PDF export status
  const [exportingPdf, setExportingPdf] = useState(false);
  const [exportMessage, setExportMessage] = useState<string | null>(null);
  const [exportError, setExportError] = useState<string | null>(null);

  // Compare Two Games panel state
  const [gameAInput, setGameAInput] = useState("");
  const [gameBInput, setGameBInput] = useState("");
  const [comparing, setComparing] = useState(false);
  const [compareError, setCompareError] = useState<string | null>(null);
  const [comparison, setComparison] = useState<GameComparison | null>(null);

  // Opponent Analysis panel state
  const [opponentQuery, setOpponentQuery] = useState("");
  const [loadingOpponent, setLoadingOpponent] = useState(false);
  const [opponentError, setOpponentError] = useState<AppError | null>(null);
  const [opponentData, setOpponentData] = useState<OpponentAnalysis | null>(
    null,
  );

  const mountedRef = useRef(true);
  const requestSeqRef = useRef(0);
  const hasLoadedRef = useRef(false);

  const navigate = useCallback(
    (detail: ProgressNavigationDetail) => {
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

  const loadData = useCallback(
    async (forceInitial?: boolean) => {
      const reqId = ++requestSeqRef.current;
      const isInitial = forceInitial ?? !hasLoadedRef.current;
      if (isInitial) {
        setLoading(true);
      } else {
        setRefreshing(true);
      }
      setError(null);

      const [progRes, openRes, ttRes, libRes] = await Promise.all([
        statsProgress(selectedWindow, activeFilters),
        statsOpenings(activeFilters),
        statsTimeTrouble({
          game_id: null,
          filters: activeFilters,
          config: null,
        }),
        libraryQueryGames(LIBRARY_DROPDOWN_QUERY),
      ]);

      if (!mountedRef.current || reqId !== requestSeqRef.current) {
        return;
      }

      hasLoadedRef.current = true;
      if (!progRes.ok) {
        setError(progRes.error);
        setReport(null);
      } else {
        setReport(progRes.data);
      }

      setOpeningsReport(openRes.ok ? openRes.data : null);
      setTimeTroubleReport(ttRes.ok ? ttRes.data : null);
      if (libRes.ok) {
        setLibraryGames(libRes.data.items);
      }

      setLoading(false);
      setRefreshing(false);
    },
    [selectedWindow, activeFilters],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    void loadData();
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void loadData();
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [loadData]);

  const knownPlatforms = useMemo(() => {
    const set = new Set<string>();
    for (const g of libraryGames) {
      if (g.platform) {
        set.add(g.platform);
      }
    }
    return Array.from(set).sort();
  }, [libraryGames]);

  const knownTimeControls = useMemo(() => {
    const set = new Set<string>();
    for (const g of libraryGames) {
      if (g.time_control) {
        set.add(g.time_control);
      }
    }
    return Array.from(set).sort();
  }, [libraryGames]);

  const knownOpponents = useMemo(() => {
    const set = new Set<string>();
    for (const g of libraryGames) {
      if (g.user_color === "white" && g.black) {
        set.add(g.black);
      } else if (g.user_color === "black" && g.white) {
        set.add(g.white);
      }
    }
    return Array.from(set).sort();
  }, [libraryGames]);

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

  const handleExportPdf = async () => {
    if (!report) {
      return;
    }
    setExportingPdf(true);
    setExportMessage(null);
    setExportError(null);
    try {
      const patternsRes = await patternsReport(activeFilters, {
        evidence_limit: 5,
      });
      const input: ProgressReportInput = {
        window_label: getWindowLabel(report.window),
        current_range: report.current_range,
        preceding_range: report.preceding_range,
        filters: report.filters,
        undated_excluded_count: report.undated_excluded_count,
        current: toPdfWindow(report.current),
        preceding: report.preceding ? toPdfWindow(report.preceding) : null,
        mixed_runs_warning: report.mixed_runs_warning,
        openings: (openingsReport?.openings ?? []).map((row) => ({
          eco: row.eco,
          opening_name: row.opening_name,
          games: row.games,
          result_games: row.result_games,
          analysed_games: row.analysed_games,
          wins: row.wins,
          draws: row.draws,
          losses: row.losses,
          score_pct: row.score_pct,
          avg_accuracy: row.avg_accuracy,
          acpl: row.acpl,
        })),
        weaknesses: patternsRes.ok ? toPdfWeaknesses(patternsRes.data) : [],
        weakness_min_games: WEAKNESS_MIN_GAMES,
        weakness_min_occurrences: WEAKNESS_MIN_OCCURRENCES,
        weakness_min_distinct_games: WEAKNESS_MIN_DISTINCT_GAMES,
        generated_at: new Date().toISOString().slice(0, 10),
      };
      const bytes = await renderProgressReportPdf(input);
      const slug = getWindowLabel(report.window)
        .toLowerCase()
        .replace(/[^a-z0-9]+/g, "-");
      const filename = `chesslab-progress-${slug}.pdf`;
      downloadPdfBytes(bytes, filename);
      setExportMessage(
        `Exported ${filename} (${Math.max(1, Math.round(bytes.byteLength / 1024))} KB).`,
      );
    } catch (err) {
      setExportError(
        err instanceof Error
          ? err.message
          : "Failed to render the offline PDF progress report.",
      );
    } finally {
      if (mountedRef.current) {
        setExportingPdf(false);
      }
    }
  };

  const handleCompareGames = async (event: React.FormEvent) => {
    event.preventDefault();
    const idA = Number(gameAInput);
    const idB = Number(gameBInput);
    if (
      !Number.isInteger(idA) ||
      idA <= 0 ||
      !Number.isInteger(idB) ||
      idB <= 0
    ) {
      setCompareError("Select or enter two valid positive game IDs.");
      setComparison(null);
      return;
    }
    if (idA === idB) {
      setCompareError("Choose two different games to compare.");
      setComparison(null);
      return;
    }
    setComparing(true);
    setCompareError(null);
    const res = await statsCompareGames(idA, idB);
    if (!mountedRef.current) {
      return;
    }
    if (res.ok) {
      setComparison(res.data);
    } else {
      setComparison(null);
      setCompareError(`${res.error.code}: ${res.error.message}`);
    }
    setComparing(false);
  };

  const handleAnalyseOpponent = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = opponentQuery.trim();
    if (!trimmed) {
      setOpponentError({
        code: "INVALID_INPUT",
        message: "Enter an opponent username to analyse.",
        detail: null,
        recovery: "Type an opponent name matching stored games.",
      });
      setOpponentData(null);
      return;
    }
    setLoadingOpponent(true);
    setOpponentError(null);
    const res = await statsOpponent(trimmed);
    if (!mountedRef.current) {
      return;
    }
    if (res.ok) {
      setOpponentData(res.data);
    } else {
      setOpponentData(null);
      setOpponentError(res.error);
    }
    setLoadingOpponent(false);
  };

  const cur = report?.current ?? null;
  const prev = report?.preceding ?? null;
  const mixedWarning =
    report?.mixed_runs_warning ??
    openingsReport?.mixed_runs_warning ??
    timeTroubleReport?.mixed_runs_warning ??
    null;

  const activeTimeTrouble = timeTroubleReport ?? cur?.time_trouble ?? null;
  const timeTroubleScopeLabel = timeTroubleReport
    ? "Matching filter scope (all games matching active filters)"
    : "Current window scope";

  const overviewChartData = useMemo(() => {
    if (!cur) {
      return [];
    }
    const items = [
      {
        metric: "Accuracy",
        current:
          cur.sample_sizes.analysis_eligible_complete_games > 0
            ? cur.avg_accuracy
            : null,
        preceding:
          prev && prev.sample_sizes.analysis_eligible_complete_games > 0
            ? prev.avg_accuracy
            : null,
      },
      {
        metric: "Score %",
        current:
          cur.sample_sizes.result_eligible_games > 0 ? cur.score_pct : null,
        preceding:
          prev && prev.sample_sizes.result_eligible_games > 0
            ? prev.score_pct
            : null,
      },
      {
        metric: "Win %",
        current:
          cur.sample_sizes.result_eligible_games > 0 ? cur.win_pct : null,
        preceding:
          prev && prev.sample_sizes.result_eligible_games > 0
            ? prev.win_pct
            : null,
      },
      {
        metric: "Draw %",
        current:
          cur.sample_sizes.result_eligible_games > 0 ? cur.draw_pct : null,
        preceding:
          prev && prev.sample_sizes.result_eligible_games > 0
            ? prev.draw_pct
            : null,
      },
      {
        metric: "Loss %",
        current:
          cur.sample_sizes.result_eligible_games > 0 ? cur.loss_pct : null,
        preceding:
          prev && prev.sample_sizes.result_eligible_games > 0
            ? prev.loss_pct
            : null,
      },
    ];
    return items.some(
      (item) => isFiniteNum(item.current) || isFiniteNum(item.preceding),
    )
      ? items
      : [];
  }, [cur, prev]);

  const phaseChartData = useMemo(() => {
    if (!cur) {
      return [];
    }
    const items = [
      {
        phase: "Opening",
        current:
          cur.phase_stats.opening.scored_move_count > 0
            ? cur.phase_stats.opening.accuracy
            : null,
        preceding:
          prev && prev.phase_stats.opening.scored_move_count > 0
            ? prev.phase_stats.opening.accuracy
            : null,
      },
      {
        phase: "Middlegame",
        current:
          cur.phase_stats.middlegame.scored_move_count > 0
            ? cur.phase_stats.middlegame.accuracy
            : null,
        preceding:
          prev && prev.phase_stats.middlegame.scored_move_count > 0
            ? prev.phase_stats.middlegame.accuracy
            : null,
      },
      {
        phase: "Endgame",
        current:
          cur.phase_stats.endgame.scored_move_count > 0
            ? cur.phase_stats.endgame.accuracy
            : null,
        preceding:
          prev && prev.phase_stats.endgame.scored_move_count > 0
            ? prev.phase_stats.endgame.accuracy
            : null,
      },
    ];
    return items.some(
      (item) => isFiniteNum(item.current) || isFiniteNum(item.preceding),
    )
      ? items
      : [];
  }, [cur, prev]);

  const timeTroubleChartData = useMemo(() => {
    if (!activeTimeTrouble?.has_clock_data) {
      return [];
    }
    const inside = activeTimeTrouble.inside;
    const outside = activeTimeTrouble.outside;
    const rows = [
      {
        metric: "Error rate (all clocked)",
        inside:
          inside.all_own_clocked_moves > 0
            ? inside.error_rate_all_own_moves_pct
            : null,
        outside:
          outside.all_own_clocked_moves > 0
            ? outside.error_rate_all_own_moves_pct
            : null,
      },
      {
        metric: "Accuracy",
        inside: inside.scored_own_clocked_moves > 0 ? inside.accuracy : null,
        outside: outside.scored_own_clocked_moves > 0 ? outside.accuracy : null,
      },
    ];
    return rows.some((r) => isFiniteNum(r.inside) || isFiniteNum(r.outside))
      ? rows
      : [];
  }, [activeTimeTrouble]);

  const hasWindowGames =
    (cur?.sample_sizes.in_scope_games ?? 0) > 0 ||
    (prev?.sample_sizes.in_scope_games ?? 0) > 0;

  return (
    <div className="screen" data-testid="progress-screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Progress</h1>
          <p className="screen-subtitle">
            Rolling window comparisons, phase accuracy, opening results, time
            trouble splits, game comparisons, and stored-game opponent analysis.
          </p>
        </div>
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "8px",
            alignItems: "center",
          }}
        >
          <button
            type="button"
            className="btn"
            onClick={() => void loadData(false)}
            disabled={loading || refreshing}
          >
            {refreshing ? "Refreshing…" : "Refresh"}
          </button>
          <button
            type="button"
            className="btn btn-primary"
            onClick={() => void handleExportPdf()}
            disabled={!report || exportingPdf}
          >
            {exportingPdf ? "Exporting PDF…" : "Export PDF Report"}
          </button>
        </div>
      </header>

      {exportMessage && (
        <div className="inline-banner" role="status">
          <span>{exportMessage}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setExportMessage(null)}
          >
            Dismiss
          </button>
        </div>
      )}
      {exportError && (
        <ScreenStateView
          kind="error"
          title="PDF export failed"
          message={exportError}
          action={
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setExportError(null)}
            >
              Dismiss
            </button>
          }
        />
      )}

      {/* Navigation tabs */}
      <div
        className="licence-tabs"
        role="tablist"
        aria-label="Progress sections"
        style={{ marginBottom: 0 }}
      >
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "overview"}
          className="licence-tab"
          onClick={() => setActiveTab("overview")}
        >
          Overview &amp; Trends
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "compare"}
          className="licence-tab"
          onClick={() => setActiveTab("compare")}
        >
          Compare Two Games
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "opponent"}
          className="licence-tab"
          onClick={() => setActiveTab("opponent")}
        >
          Opponent Analysis
        </button>
      </div>

      {activeTab === "overview" && (
        <>
          {/* Window & Filter Controls */}
          <section className="card" aria-label="Progress window and filters">
            <div
              style={{
                display: "flex",
                flexDirection: "column",
                gap: "14px",
              }}
            >
              <div>
                <div
                  style={{
                    fontSize: "12px",
                    fontWeight: 600,
                    color: "var(--text-secondary)",
                    marginBottom: "8px",
                  }}
                >
                  Window (compared with equal preceding window)
                </div>
                <fieldset
                  className="btn-group"
                  aria-label="Select progress window"
                >
                  {WINDOW_PRESETS.map((preset) => {
                    const active = isSameWindow(selectedWindow, preset.window);
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        className={`btn btn-compact${active ? " btn-primary" : ""}`}
                        aria-pressed={active}
                        onClick={() => setSelectedWindow(preset.window)}
                      >
                        {preset.label}
                      </button>
                    );
                  })}
                </fieldset>
              </div>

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
                    list="progress-platforms"
                    value={platformInput}
                    onChange={(e) => setPlatformInput(e.target.value)}
                  />
                  <datalist id="progress-platforms">
                    {knownPlatforms.map((p) => (
                      <option key={p} value={p} />
                    ))}
                  </datalist>
                </label>

                <label style={labelStyle}>
                  Time control
                  <input
                    type="text"
                    style={inputStyle}
                    placeholder="e.g. 600+0"
                    list="progress-time-controls"
                    value={timeControlInput}
                    onChange={(e) => setTimeControlInput(e.target.value)}
                  />
                  <datalist id="progress-time-controls">
                    {knownTimeControls.map((tc) => (
                      <option key={tc} value={tc} />
                    ))}
                  </datalist>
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
            </div>
          </section>

          {loading && !report && (
            <ScreenStateView
              kind="loading"
              title="Loading progress report"
              message="Computing window metrics, phase accuracy, opening results, and time trouble splits from your local database."
            />
          )}

          {error && !loading && (
            <ScreenStateView
              kind="error"
              title="Progress report unavailable"
              message={error.message}
              error={error}
              action={
                <button
                  type="button"
                  className="btn"
                  onClick={() => void loadData(true)}
                >
                  Retry
                </button>
              }
            />
          )}

          {report && cur && (
            <>
              {/* Sample Size & Honesty Strip */}
              <section
                className="card"
                aria-label="Sample size and scope details"
                data-testid="progress-sample-strip"
              >
                <dl className="diag-list">
                  <dt>Window</dt>
                  <dd>
                    {getWindowLabel(report.window)}
                    {report.current_range
                      ? ` (${formatRange(report.current_range)})`
                      : ""}
                  </dd>
                  <dt>Preceding window</dt>
                  <dd>
                    {report.preceding
                      ? `${prev ? `n=${prev.sample_sizes.in_scope_games}` : EMPTY_VALUE}${
                          report.preceding_range
                            ? ` (${formatRange(report.preceding_range)})`
                            : ""
                        }`
                      : "None (all time or no earlier games)"}
                  </dd>
                  <dt>Sample size (n)</dt>
                  <dd>
                    In-scope: {cur.sample_sizes.in_scope_games} | Results:{" "}
                    {cur.sample_sizes.result_eligible_games} | Analysed
                    (complete):{" "}
                    {cur.sample_sizes.analysis_eligible_complete_games} |
                    Partial excluded: {cur.sample_sizes.partial_runs_in_scope} |
                    Scored moves:{" "}
                    {cur.sample_sizes.owner_scored_moves_non_book_non_forced}
                  </dd>
                  <dt>Undated excluded</dt>
                  <dd data-testid="undated-excluded-count">
                    {report.undated_excluded_count}
                    {isDayWindow(report.window)
                      ? " (excluded from date-range window)"
                      : report.undated_excluded_count > 0
                        ? " (undated games excluded)"
                        : " (none excluded)"}
                  </dd>
                </dl>
                <p
                  style={{
                    margin: "10px 0 0",
                    fontSize: "12px",
                    color: "var(--text-muted)",
                  }}
                >
                  Scope: non-deleted, primary version, standard chess, known
                  owner colour. ChessLab accuracy and classifications are open
                  methods and differ from Chess.com. Division by zero displays{" "}
                  <span className="mono">{EMPTY_VALUE}</span>.
                </p>
              </section>

              {mixedWarning && (
                <MixedWarningBanner
                  warning={mixedWarning}
                  onOpenQueue={() => navigate({ screen: "queue" })}
                />
              )}

              {cur.sample_sizes.partial_runs_in_scope > 0 && (
                <div className="inline-banner" role="status">
                  <span>
                    <strong>Partial analysis excluded:</strong>{" "}
                    {cur.sample_sizes.partial_runs_in_scope}{" "}
                    {cur.sample_sizes.partial_runs_in_scope === 1
                      ? "game has"
                      : "games have"}{" "}
                    a partial run and{" "}
                    {cur.sample_sizes.partial_runs_in_scope === 1
                      ? "is"
                      : "are"}{" "}
                    excluded from accuracy and error aggregates.
                  </span>
                </div>
              )}

              {!hasWindowGames ? (
                <ScreenStateView
                  kind="empty"
                  title="No games in this window"
                  message={`No in-scope games matched ${getWindowLabel(report.window)} with the current filters. Undated excluded: ${report.undated_excluded_count}.`}
                  recovery="Import PGN games, switch to All time, or clear active filters."
                  action={
                    <div style={{ display: "flex", gap: "8px" }}>
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={() => navigate({ screen: "import" })}
                      >
                        Import games
                      </button>
                      <button
                        type="button"
                        className="btn"
                        onClick={() => setSelectedWindow("all_time")}
                      >
                        View all time
                      </button>
                    </div>
                  }
                />
              ) : (
                <>
                  {/* KPI cards */}
                  <section style={kpiGridStyle} aria-label="Headline metrics">
                    <div className="card">
                      <div className="card-title">ChessLab avg accuracy</div>
                      <div style={kpiValueStyle}>
                        {fmtNum(
                          cur.avg_accuracy,
                          1,
                          "%",
                          cur.sample_sizes.analysis_eligible_complete_games,
                        )}
                      </div>
                      <div style={kpiMetaStyle}>
                        n={cur.sample_sizes.analysis_eligible_complete_games}{" "}
                        analysed
                        {prev
                          ? ` · Δ ${fmtDelta(
                              cur.avg_accuracy,
                              prev.avg_accuracy,
                              1,
                              " pp",
                              cur.sample_sizes.analysis_eligible_complete_games,
                              prev.sample_sizes
                                .analysis_eligible_complete_games,
                            )}`
                          : ""}
                      </div>
                    </div>

                    <div className="card">
                      <div className="card-title">ACPL</div>
                      <div style={kpiValueStyle}>
                        {fmtNum(
                          cur.acpl,
                          1,
                          "",
                          cur.sample_sizes
                            .owner_scored_moves_non_book_non_forced,
                        )}
                      </div>
                      <div style={kpiMetaStyle}>
                        {
                          cur.sample_sizes
                            .owner_scored_moves_non_book_non_forced
                        }{" "}
                        scored moves
                        {prev
                          ? ` · Δ ${fmtDelta(
                              cur.acpl,
                              prev.acpl,
                              1,
                              "",
                              cur.sample_sizes
                                .owner_scored_moves_non_book_non_forced,
                              prev.sample_sizes
                                .owner_scored_moves_non_book_non_forced,
                            )}`
                          : ""}
                      </div>
                    </div>

                    <div className="card">
                      <div className="card-title">Score %</div>
                      <div style={kpiValueStyle}>
                        {fmtNum(
                          cur.score_pct,
                          1,
                          "%",
                          cur.sample_sizes.result_eligible_games,
                        )}
                      </div>
                      <div style={kpiMetaStyle}>
                        W {cur.wins} / D {cur.draws} / L {cur.losses} (n=
                        {cur.sample_sizes.result_eligible_games})
                      </div>
                    </div>

                    <div className="card">
                      <div className="card-title">Blunders / game</div>
                      <div style={kpiValueStyle}>
                        {fmtNum(
                          cur.blunders_per_game_complete,
                          2,
                          "",
                          cur.sample_sizes.analysis_eligible_complete_games,
                        )}
                      </div>
                      <div style={kpiMetaStyle}>
                        M/g:{" "}
                        {fmtNum(
                          cur.mistakes_per_game_complete,
                          2,
                          "",
                          cur.sample_sizes.analysis_eligible_complete_games,
                        )}{" "}
                        · Inacc/g:{" "}
                        {fmtNum(
                          cur.inaccuracies_per_game_complete,
                          2,
                          "",
                          cur.sample_sizes.analysis_eligible_complete_games,
                        )}
                      </div>
                    </div>
                  </section>

                  {/* Metrics comparison table */}
                  <section className="card" aria-label="Window comparison">
                    <h2 className="card-title">Current vs preceding window</h2>
                    <div style={{ overflowX: "auto" }}>
                      <table style={tableStyle}>
                        <thead>
                          <tr>
                            <th style={thStyle}>Metric</th>
                            <th style={thRightStyle}>
                              Current (n={cur.sample_sizes.in_scope_games})
                            </th>
                            <th style={thRightStyle}>
                              Preceding{" "}
                              {prev
                                ? `(n=${prev.sample_sizes.in_scope_games})`
                                : `(${EMPTY_VALUE})`}
                            </th>
                            <th style={thRightStyle}>Delta</th>
                          </tr>
                        </thead>
                        <tbody>
                          {(
                            [
                              {
                                label: "Analysed % (complete / in-scope)",
                                curVal: fmtNum(
                                  cur.analysed_pct,
                                  1,
                                  "%",
                                  cur.sample_sizes.in_scope_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.analysed_pct,
                                      1,
                                      "%",
                                      prev.sample_sizes.in_scope_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.analysed_pct,
                                      prev.analysed_pct,
                                      1,
                                      " pp",
                                      cur.sample_sizes.in_scope_games,
                                      prev.sample_sizes.in_scope_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Win %",
                                curVal: fmtNum(
                                  cur.win_pct,
                                  1,
                                  "%",
                                  cur.sample_sizes.result_eligible_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.win_pct,
                                      1,
                                      "%",
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.win_pct,
                                      prev.win_pct,
                                      1,
                                      " pp",
                                      cur.sample_sizes.result_eligible_games,
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Draw %",
                                curVal: fmtNum(
                                  cur.draw_pct,
                                  1,
                                  "%",
                                  cur.sample_sizes.result_eligible_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.draw_pct,
                                      1,
                                      "%",
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.draw_pct,
                                      prev.draw_pct,
                                      1,
                                      " pp",
                                      cur.sample_sizes.result_eligible_games,
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Loss %",
                                curVal: fmtNum(
                                  cur.loss_pct,
                                  1,
                                  "%",
                                  cur.sample_sizes.result_eligible_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.loss_pct,
                                      1,
                                      "%",
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.loss_pct,
                                      prev.loss_pct,
                                      1,
                                      " pp",
                                      cur.sample_sizes.result_eligible_games,
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Score %",
                                curVal: fmtNum(
                                  cur.score_pct,
                                  1,
                                  "%",
                                  cur.sample_sizes.result_eligible_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.score_pct,
                                      1,
                                      "%",
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.score_pct,
                                      prev.score_pct,
                                      1,
                                      " pp",
                                      cur.sample_sizes.result_eligible_games,
                                      prev.sample_sizes.result_eligible_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "ChessLab avg accuracy",
                                curVal: fmtNum(
                                  cur.avg_accuracy,
                                  1,
                                  "%",
                                  cur.sample_sizes
                                    .analysis_eligible_complete_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.avg_accuracy,
                                      1,
                                      "%",
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.avg_accuracy,
                                      prev.avg_accuracy,
                                      1,
                                      " pp",
                                      cur.sample_sizes
                                        .analysis_eligible_complete_games,
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "ACPL (centipawns)",
                                curVal: fmtNum(
                                  cur.acpl,
                                  1,
                                  "",
                                  cur.sample_sizes
                                    .owner_scored_moves_non_book_non_forced,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.acpl,
                                      1,
                                      "",
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.acpl,
                                      prev.acpl,
                                      1,
                                      "",
                                      cur.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Blunders / game",
                                curVal: fmtNum(
                                  cur.blunders_per_game_complete,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .analysis_eligible_complete_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.blunders_per_game_complete,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.blunders_per_game_complete,
                                      prev.blunders_per_game_complete,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .analysis_eligible_complete_games,
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Mistakes / game",
                                curVal: fmtNum(
                                  cur.mistakes_per_game_complete,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .analysis_eligible_complete_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.mistakes_per_game_complete,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.mistakes_per_game_complete,
                                      prev.mistakes_per_game_complete,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .analysis_eligible_complete_games,
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Inaccuracies / game",
                                curVal: fmtNum(
                                  cur.inaccuracies_per_game_complete,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .analysis_eligible_complete_games,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.inaccuracies_per_game_complete,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.inaccuracies_per_game_complete,
                                      prev.inaccuracies_per_game_complete,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .analysis_eligible_complete_games,
                                      prev.sample_sizes
                                        .analysis_eligible_complete_games,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Blunders / 100 scored moves",
                                curVal: fmtNum(
                                  cur.rates_per_100_scored_moves.blunder,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .owner_scored_moves_non_book_non_forced,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.rates_per_100_scored_moves.blunder,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.rates_per_100_scored_moves.blunder,
                                      prev.rates_per_100_scored_moves.blunder,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Mistakes / 100 scored moves",
                                curVal: fmtNum(
                                  cur.rates_per_100_scored_moves.mistake,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .owner_scored_moves_non_book_non_forced,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.rates_per_100_scored_moves.mistake,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.rates_per_100_scored_moves.mistake,
                                      prev.rates_per_100_scored_moves.mistake,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                              },
                              {
                                label: "Inaccuracies / 100 scored moves",
                                curVal: fmtNum(
                                  cur.rates_per_100_scored_moves.inaccuracy,
                                  2,
                                  "",
                                  cur.sample_sizes
                                    .owner_scored_moves_non_book_non_forced,
                                ),
                                prevVal: prev
                                  ? fmtNum(
                                      prev.rates_per_100_scored_moves
                                        .inaccuracy,
                                      2,
                                      "",
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                                delta: prev
                                  ? fmtDelta(
                                      cur.rates_per_100_scored_moves.inaccuracy,
                                      prev.rates_per_100_scored_moves
                                        .inaccuracy,
                                      2,
                                      "",
                                      cur.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                      prev.sample_sizes
                                        .owner_scored_moves_non_book_non_forced,
                                    )
                                  : EMPTY_VALUE,
                              },
                            ] as const
                          ).map((row) => (
                            <tr key={row.label}>
                              <td style={tdStyle}>{row.label}</td>
                              <td style={tdRightStyle}>{row.curVal}</td>
                              <td style={tdRightStyle}>{row.prevVal}</td>
                              <td style={tdRightStyle}>{row.delta}</td>
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  </section>

                  {/* Charts grid */}
                  <div className="settings-grid">
                    <section
                      className="card"
                      aria-label="Results and accuracy comparison chart"
                    >
                      <h2 className="card-title">
                        Accuracy &amp; result rates (%)
                      </h2>
                      {overviewChartData.length === 0 ? (
                        <p className="card-text">
                          No percentage metrics available for this window yet.
                        </p>
                      ) : (
                        <div style={{ width: "100%", height: 240 }}>
                          <ResponsiveContainer
                            width="100%"
                            height="100%"
                            minWidth={0}
                            initialDimension={{ width: 420, height: 240 }}
                          >
                            <BarChart
                              data={overviewChartData}
                              margin={{
                                top: 8,
                                right: 12,
                                left: -12,
                                bottom: 4,
                              }}
                            >
                              <CartesianGrid
                                stroke="var(--border-subtle)"
                                strokeDasharray="3 3"
                                vertical={false}
                              />
                              <XAxis
                                dataKey="metric"
                                tick={{
                                  fill: "var(--text-muted)",
                                  fontSize: 11,
                                }}
                                stroke="var(--border-strong)"
                              />
                              <YAxis
                                domain={[0, 100]}
                                tick={{
                                  fill: "var(--text-muted)",
                                  fontSize: 11,
                                }}
                                tickFormatter={(v: number) => `${v}%`}
                                stroke="var(--border-strong)"
                              />
                              <Tooltip content={PercentTooltip} />
                              <Legend wrapperStyle={{ fontSize: "12px" }} />
                              <Bar
                                dataKey="current"
                                name="Current"
                                fill="var(--accent)"
                                radius={[4, 4, 0, 0]}
                                isAnimationActive={false}
                              />
                              {prev && (
                                <Bar
                                  dataKey="preceding"
                                  name="Preceding"
                                  fill="var(--status-info)"
                                  radius={[4, 4, 0, 0]}
                                  isAnimationActive={false}
                                />
                              )}
                            </BarChart>
                          </ResponsiveContainer>
                        </div>
                      )}
                    </section>

                    <section
                      className="card"
                      aria-label="Phase accuracy comparison chart"
                    >
                      <h2 className="card-title">Phase accuracy (%)</h2>
                      {phaseChartData.length === 0 ? (
                        <p className="card-text">
                          No analysed phase moves available in this window yet.
                        </p>
                      ) : (
                        <div style={{ width: "100%", height: 240 }}>
                          <ResponsiveContainer
                            width="100%"
                            height="100%"
                            minWidth={0}
                            initialDimension={{ width: 420, height: 240 }}
                          >
                            <BarChart
                              data={phaseChartData}
                              margin={{
                                top: 8,
                                right: 12,
                                left: -12,
                                bottom: 4,
                              }}
                            >
                              <CartesianGrid
                                stroke="var(--border-subtle)"
                                strokeDasharray="3 3"
                                vertical={false}
                              />
                              <XAxis
                                dataKey="phase"
                                tick={{
                                  fill: "var(--text-muted)",
                                  fontSize: 11,
                                }}
                                stroke="var(--border-strong)"
                              />
                              <YAxis
                                domain={[0, 100]}
                                tick={{
                                  fill: "var(--text-muted)",
                                  fontSize: 11,
                                }}
                                tickFormatter={(v: number) => `${v}%`}
                                stroke="var(--border-strong)"
                              />
                              <Tooltip content={PercentTooltip} />
                              <Legend wrapperStyle={{ fontSize: "12px" }} />
                              <Bar
                                dataKey="current"
                                name="Current"
                                fill="var(--accent)"
                                radius={[4, 4, 0, 0]}
                                isAnimationActive={false}
                              />
                              {prev && (
                                <Bar
                                  dataKey="preceding"
                                  name="Preceding"
                                  fill="var(--status-info)"
                                  radius={[4, 4, 0, 0]}
                                  isAnimationActive={false}
                                />
                              )}
                            </BarChart>
                          </ResponsiveContainer>
                        </div>
                      )}
                    </section>
                  </div>

                  {/* Phase performance table */}
                  <section
                    className="card"
                    aria-label="Phase performance table"
                  >
                    <h2 className="card-title">Phase performance</h2>
                    <div style={{ overflowX: "auto" }}>
                      <table style={tableStyle}>
                        <thead>
                          <tr>
                            <th style={thStyle}>Phase</th>
                            <th style={thRightStyle}>Moves (n)</th>
                            <th style={thRightStyle}>Accuracy</th>
                            <th style={thRightStyle}>Delta</th>
                            <th style={thRightStyle}>ACPL</th>
                            <th style={thRightStyle}>Inacc.</th>
                            <th style={thRightStyle}>Mist.</th>
                            <th style={thRightStyle}>Blund.</th>
                            <th style={thRightStyle}>Missed W</th>
                          </tr>
                        </thead>
                        <tbody>
                          {(
                            [
                              { label: "Opening", key: "opening" },
                              { label: "Middlegame", key: "middlegame" },
                              { label: "Endgame", key: "endgame" },
                            ] as const
                          ).map((phase) => {
                            const bucket = cur.phase_stats[phase.key];
                            const prevBucket = prev?.phase_stats[phase.key];
                            return (
                              <tr key={phase.key}>
                                <td style={{ ...tdStyle, fontWeight: 600 }}>
                                  {phase.label}
                                </td>
                                <td style={tdRightStyle}>
                                  {bucket.scored_move_count}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    bucket.accuracy,
                                    1,
                                    "%",
                                    bucket.scored_move_count,
                                  )}
                                </td>
                                <td style={tdRightStyle}>
                                  {prevBucket
                                    ? fmtDelta(
                                        bucket.accuracy,
                                        prevBucket.accuracy,
                                        1,
                                        " pp",
                                        bucket.scored_move_count,
                                        prevBucket.scored_move_count,
                                      )
                                    : EMPTY_VALUE}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    bucket.acpl,
                                    1,
                                    "",
                                    bucket.scored_move_count,
                                  )}
                                </td>
                                <td style={tdRightStyle}>
                                  {bucket.inaccuracies}
                                </td>
                                <td style={tdRightStyle}>{bucket.mistakes}</td>
                                <td style={tdRightStyle}>{bucket.blunders}</td>
                                <td style={tdRightStyle}>
                                  {bucket.missed_wins}
                                </td>
                              </tr>
                            );
                          })}
                        </tbody>
                      </table>
                    </div>
                  </section>

                  {/* Time Trouble (F7) */}
                  <section
                    className="card"
                    aria-label="Time trouble analysis"
                    data-testid="time-trouble-section"
                  >
                    <div
                      style={{
                        display: "flex",
                        flexWrap: "wrap",
                        justifyContent: "space-between",
                        alignItems: "baseline",
                        gap: "8px",
                        marginBottom: "8px",
                      }}
                    >
                      <h2 className="card-title" style={{ margin: 0 }}>
                        Time trouble: inside vs outside
                      </h2>
                      <span
                        style={{
                          fontSize: "12px",
                          color: "var(--text-muted)",
                        }}
                      >
                        {timeTroubleScopeLabel}
                      </span>
                    </div>

                    {!activeTimeTrouble?.has_clock_data ? (
                      <p className="card-text">
                        {activeTimeTrouble?.message ??
                          "No clock data available for matching games. Clocks are never estimated."}
                      </p>
                    ) : (
                      <div
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          gap: "14px",
                        }}
                      >
                        <p
                          className="mono"
                          style={{
                            margin: 0,
                            fontSize: "12px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Eligible games: {activeTimeTrouble.eligible_games} |
                          Daily/correspondence excluded:{" "}
                          {activeTimeTrouble.daily_excluded_games} | No clock
                          data: {activeTimeTrouble.no_clock_games}
                          {activeTimeTrouble.threshold_ms !== null
                            ? ` | Threshold: ≤ ${fmtDurationMs(activeTimeTrouble.threshold_ms)}`
                            : ""}
                        </p>

                        <div style={{ overflowX: "auto" }}>
                          <table style={tableStyle}>
                            <thead>
                              <tr>
                                <th style={thStyle}>Bucket</th>
                                <th style={thRightStyle}>Clocked moves (n)</th>
                                <th style={thRightStyle}>Scored moves (n)</th>
                                <th style={thRightStyle}>Errors</th>
                                <th style={thRightStyle}>
                                  Error rate (all own)
                                </th>
                                <th style={thRightStyle}>
                                  Error rate (scored)
                                </th>
                                <th style={thRightStyle}>Accuracy</th>
                              </tr>
                            </thead>
                            <tbody>
                              {(
                                [
                                  {
                                    label: "Inside time trouble",
                                    bucket: activeTimeTrouble.inside,
                                  },
                                  {
                                    label: "Outside time trouble",
                                    bucket: activeTimeTrouble.outside,
                                  },
                                ] as const
                              ).map(({ label, bucket }) => (
                                <tr key={label}>
                                  <td style={{ ...tdStyle, fontWeight: 600 }}>
                                    {label}
                                  </td>
                                  <td style={tdRightStyle}>
                                    {bucket.all_own_clocked_moves}
                                  </td>
                                  <td style={tdRightStyle}>
                                    {bucket.scored_own_clocked_moves}
                                  </td>
                                  <td style={tdRightStyle}>{bucket.errors}</td>
                                  <td style={tdRightStyle}>
                                    {fmtNum(
                                      bucket.error_rate_all_own_moves_pct,
                                      1,
                                      "%",
                                      bucket.all_own_clocked_moves,
                                    )}
                                  </td>
                                  <td style={tdRightStyle}>
                                    {fmtNum(
                                      bucket.error_rate_scored_moves_pct,
                                      1,
                                      "%",
                                      bucket.scored_own_clocked_moves,
                                    )}
                                  </td>
                                  <td style={tdRightStyle}>
                                    {fmtNum(
                                      bucket.accuracy,
                                      1,
                                      "%",
                                      bucket.scored_own_clocked_moves,
                                    )}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>

                        {timeTroubleChartData.length > 0 && (
                          <div style={{ width: "100%", height: 210 }}>
                            <ResponsiveContainer
                              width="100%"
                              height="100%"
                              minWidth={0}
                              initialDimension={{ width: 480, height: 210 }}
                            >
                              <BarChart
                                data={timeTroubleChartData}
                                margin={{
                                  top: 8,
                                  right: 12,
                                  left: -12,
                                  bottom: 4,
                                }}
                              >
                                <CartesianGrid
                                  stroke="var(--border-subtle)"
                                  strokeDasharray="3 3"
                                  vertical={false}
                                />
                                <XAxis
                                  dataKey="metric"
                                  tick={{
                                    fill: "var(--text-muted)",
                                    fontSize: 11,
                                  }}
                                  stroke="var(--border-strong)"
                                />
                                <YAxis
                                  domain={[0, 100]}
                                  tick={{
                                    fill: "var(--text-muted)",
                                    fontSize: 11,
                                  }}
                                  tickFormatter={(v: number) => `${v}%`}
                                  stroke="var(--border-strong)"
                                />
                                <Tooltip content={PercentTooltip} />
                                <Legend wrapperStyle={{ fontSize: "12px" }} />
                                <Bar
                                  dataKey="inside"
                                  name="Inside time trouble"
                                  fill="var(--status-error)"
                                  radius={[4, 4, 0, 0]}
                                  isAnimationActive={false}
                                />
                                <Bar
                                  dataKey="outside"
                                  name="Outside time trouble"
                                  fill="var(--accent)"
                                  radius={[4, 4, 0, 0]}
                                  isAnimationActive={false}
                                />
                              </BarChart>
                            </ResponsiveContainer>
                          </div>
                        )}

                        <div
                          style={{
                            display: "flex",
                            flexWrap: "wrap",
                            gap: "16px",
                            fontSize: "12px",
                            color: "var(--text-secondary)",
                          }}
                        >
                          <span>
                            Time spent — Opening:{" "}
                            <strong className="mono">
                              {fmtDurationMs(
                                activeTimeTrouble.time_spent_ms_by_phase
                                  .opening,
                              )}
                            </strong>
                            , Middlegame:{" "}
                            <strong className="mono">
                              {fmtDurationMs(
                                activeTimeTrouble.time_spent_ms_by_phase
                                  .middlegame,
                              )}
                            </strong>
                            , Endgame:{" "}
                            <strong className="mono">
                              {fmtDurationMs(
                                activeTimeTrouble.time_spent_ms_by_phase
                                  .endgame,
                              )}
                            </strong>
                          </span>
                          <span>
                            Very fast blunders:{" "}
                            <strong className="mono">
                              {activeTimeTrouble.very_fast_blunders.length}
                            </strong>
                          </span>
                          <span>
                            Long thinks:{" "}
                            <strong className="mono">
                              {activeTimeTrouble.long_thinks.length}
                            </strong>
                          </span>
                        </div>
                      </div>
                    )}
                  </section>

                  {/* Opening Results */}
                  <section
                    className="card"
                    aria-label="Opening results"
                    data-testid="opening-results-section"
                  >
                    <div
                      style={{
                        display: "flex",
                        flexWrap: "wrap",
                        justifyContent: "space-between",
                        alignItems: "baseline",
                        gap: "8px",
                        marginBottom: "8px",
                      }}
                    >
                      <h2 className="card-title" style={{ margin: 0 }}>
                        Opening results
                      </h2>
                      <span
                        style={{
                          fontSize: "12px",
                          color: "var(--text-muted)",
                        }}
                      >
                        {openingsReport
                          ? `Matching filter scope (n=${openingsReport.sample_size.in_scope_games} games, ${openingsReport.sample_size.analysis_eligible_complete_games} analysed)`
                          : "Unavailable"}
                      </span>
                    </div>

                    {!openingsReport || openingsReport.openings.length === 0 ? (
                      <p className="card-text">
                        No opening results match the active filters yet.
                      </p>
                    ) : (
                      <div style={{ overflowX: "auto" }}>
                        <table style={tableStyle}>
                          <thead>
                            <tr>
                              <th style={thStyle}>ECO</th>
                              <th style={thStyle}>Opening</th>
                              <th style={thRightStyle}>Games (n)</th>
                              <th style={thRightStyle}>W / D / L</th>
                              <th style={thRightStyle}>Score %</th>
                              <th style={thRightStyle}>Avg Acc.</th>
                              <th style={thRightStyle}>ACPL</th>
                            </tr>
                          </thead>
                          <tbody>
                            {openingsReport.openings.map((row) => (
                              <tr
                                key={`${row.eco ?? "none"}-${row.opening_name}`}
                              >
                                <td style={{ ...tdStyle }} className="mono">
                                  {row.eco ?? EMPTY_VALUE}
                                </td>
                                <td style={tdStyle}>{row.opening_name}</td>
                                <td style={tdRightStyle}>{row.games}</td>
                                <td style={tdRightStyle}>
                                  {row.wins} / {row.draws} / {row.losses}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    row.score_pct,
                                    1,
                                    "%",
                                    row.result_games,
                                  )}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    row.avg_accuracy,
                                    1,
                                    "%",
                                    row.analysed_games,
                                  )}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(row.acpl, 1, "", row.analysed_games)}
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
            </>
          )}
        </>
      )}

      {/* Compare Two Games Tab (Phase 8 C) */}
      {activeTab === "compare" && (
        <section
          className="card"
          aria-label="Compare two games"
          data-testid="compare-games-panel"
        >
          <h2 className="card-title">Compare two games</h2>
          <p className="card-text" style={{ marginBottom: "14px" }}>
            Inspect shared opening moves, the exact divergence ply, and
            side-by-side accuracy and error counts for any two stored games.
          </p>

          <form
            onSubmit={handleCompareGames}
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(260px, 1fr))",
              gap: "12px",
              alignItems: "flex-end",
              marginBottom: "16px",
            }}
          >
            <div style={labelStyle}>
              <label htmlFor="compare-game-a">Game A</label>
              {libraryGames.length > 0 ? (
                <select
                  id="compare-game-a"
                  style={inputStyle}
                  value={gameAInput}
                  onChange={(e) => setGameAInput(e.target.value)}
                >
                  <option value="">Select Game A…</option>
                  {libraryGames.map((g) => (
                    <option key={g.id} value={String(g.id)}>
                      {formatGameOptionLabel(g)}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id="compare-game-a"
                  type="number"
                  min={1}
                  style={inputStyle}
                  placeholder="Enter game ID"
                  value={gameAInput}
                  onChange={(e) => setGameAInput(e.target.value)}
                />
              )}
            </div>

            <div style={labelStyle}>
              <label htmlFor="compare-game-b">Game B</label>
              {libraryGames.length > 0 ? (
                <select
                  id="compare-game-b"
                  style={inputStyle}
                  value={gameBInput}
                  onChange={(e) => setGameBInput(e.target.value)}
                >
                  <option value="">Select Game B…</option>
                  {libraryGames.map((g) => (
                    <option key={g.id} value={String(g.id)}>
                      {formatGameOptionLabel(g)}
                    </option>
                  ))}
                </select>
              ) : (
                <input
                  id="compare-game-b"
                  type="number"
                  min={1}
                  style={inputStyle}
                  placeholder="Enter game ID"
                  value={gameBInput}
                  onChange={(e) => setGameBInput(e.target.value)}
                />
              )}
            </div>

            <div>
              <button
                type="submit"
                className="btn btn-primary"
                disabled={comparing}
              >
                {comparing ? "Comparing…" : "Compare games"}
              </button>
            </div>
          </form>

          {compareError && (
            <ScreenStateView
              kind="error"
              title="Comparison failed"
              message={compareError}
            />
          )}

          {comparison && (
            <div
              style={{ display: "flex", flexDirection: "column", gap: "14px" }}
            >
              {comparison.mixed_runs_warning && (
                <MixedWarningBanner
                  warning={comparison.mixed_runs_warning}
                  onOpenQueue={() => navigate({ screen: "queue" })}
                />
              )}

              <dl className="diag-list">
                <dt>Same starting FEN</dt>
                <dd>{comparison.same_start_fen ? "Yes" : "No"}</dd>
                <dt>Shared opening plies</dt>
                <dd>{comparison.shared_opening_plies}</dd>
                <dt>Divergence point</dt>
                <dd>
                  {comparison.divergence
                    ? `Ply ${comparison.divergence.ply} (${formatPlyShort(comparison.divergence.ply)}): Game A played ${
                        comparison.divergence.game_a_san ??
                        comparison.divergence.game_a_uci ??
                        "end of game"
                      }, Game B played ${
                        comparison.divergence.game_b_san ??
                        comparison.divergence.game_b_uci ??
                        "end of game"
                      }`
                    : "No divergence found"}
                </dd>
              </dl>

              <div style={{ overflowX: "auto" }}>
                <table style={tableStyle}>
                  <thead>
                    <tr>
                      <th style={thStyle}>Field</th>
                      <th style={thRightStyle}>
                        Game A (#{comparison.game_a.game_id})
                      </th>
                      <th style={thRightStyle}>
                        Game B (#{comparison.game_b.game_id})
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    <tr>
                      <td style={tdStyle}>Players</td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        {comparison.game_a.white ?? "White"} vs{" "}
                        {comparison.game_a.black ?? "Black"}
                      </td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        {comparison.game_b.white ?? "White"} vs{" "}
                        {comparison.game_b.black ?? "Black"}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Date / Result</td>
                      <td style={tdRightStyle}>
                        {comparison.game_a.played_date ?? "undated"} ·{" "}
                        {comparison.game_a.result}
                      </td>
                      <td style={tdRightStyle}>
                        {comparison.game_b.played_date ?? "undated"} ·{" "}
                        {comparison.game_b.result}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Opening</td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        {comparison.game_a.eco
                          ? `${comparison.game_a.eco} `
                          : ""}
                        {comparison.game_a.opening_name ?? EMPTY_VALUE}
                      </td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        {comparison.game_b.eco
                          ? `${comparison.game_b.eco} `
                          : ""}
                        {comparison.game_b.opening_name ?? EMPTY_VALUE}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Analysis status</td>
                      <td style={tdRightStyle}>
                        {comparison.game_a.is_partial
                          ? "Partial"
                          : comparison.game_a.analysis_status}
                      </td>
                      <td style={tdRightStyle}>
                        {comparison.game_b.is_partial
                          ? "Partial"
                          : comparison.game_b.analysis_status}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>ChessLab accuracy</td>
                      <td style={tdRightStyle}>
                        {fmtNum(
                          comparison.game_a.owner_accuracy,
                          1,
                          "%",
                          comparison.game_a.is_complete ? 1 : 0,
                        )}
                      </td>
                      <td style={tdRightStyle}>
                        {fmtNum(
                          comparison.game_b.owner_accuracy,
                          1,
                          "%",
                          comparison.game_b.is_complete ? 1 : 0,
                        )}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>ACPL</td>
                      <td style={tdRightStyle}>
                        {fmtNum(
                          comparison.game_a.owner_acpl,
                          1,
                          "",
                          comparison.game_a.owner_scored_moves,
                        )}
                      </td>
                      <td style={tdRightStyle}>
                        {fmtNum(
                          comparison.game_b.owner_acpl,
                          1,
                          "",
                          comparison.game_b.owner_scored_moves,
                        )}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Blunders</td>
                      <td style={tdRightStyle}>{comparison.game_a.blunders}</td>
                      <td style={tdRightStyle}>{comparison.game_b.blunders}</td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Mistakes</td>
                      <td style={tdRightStyle}>{comparison.game_a.mistakes}</td>
                      <td style={tdRightStyle}>{comparison.game_b.mistakes}</td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Inaccuracies</td>
                      <td style={tdRightStyle}>
                        {comparison.game_a.inaccuracies}
                      </td>
                      <td style={tdRightStyle}>
                        {comparison.game_b.inaccuracies}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Missed wins</td>
                      <td style={tdRightStyle}>
                        {comparison.game_a.missed_wins}
                      </td>
                      <td style={tdRightStyle}>
                        {comparison.game_b.missed_wins}
                      </td>
                    </tr>
                    <tr>
                      <td style={tdStyle}>Open in Review</td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        <button
                          type="button"
                          className="btn btn-compact"
                          onClick={() =>
                            navigate({
                              screen: "review",
                              gameId: comparison.game_a.game_id,
                              ply: comparison.divergence?.ply ?? 0,
                            })
                          }
                        >
                          Review #{comparison.game_a.game_id}
                        </button>
                      </td>
                      <td style={{ ...tdStyle, textAlign: "right" }}>
                        <button
                          type="button"
                          className="btn btn-compact"
                          onClick={() =>
                            navigate({
                              screen: "review",
                              gameId: comparison.game_b.game_id,
                              ply: comparison.divergence?.ply ?? 0,
                            })
                          }
                        >
                          Review #{comparison.game_b.game_id}
                        </button>
                      </td>
                    </tr>
                  </tbody>
                </table>
              </div>
            </div>
          )}
        </section>
      )}

      {/* Opponent Analysis Tab (Phase 8 H) */}
      {activeTab === "opponent" && (
        <section
          className="card"
          aria-label="Opponent analysis"
          data-testid="opponent-analysis-panel"
        >
          <h2 className="card-title">Opponent analysis</h2>
          <p className="card-text" style={{ marginBottom: "14px" }}>
            Computed strictly from stored in-scope games in your local library.
            Always review sample size (n) before drawing conclusions.
          </p>

          <form
            onSubmit={handleAnalyseOpponent}
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "10px",
              alignItems: "flex-end",
              marginBottom: "16px",
            }}
          >
            <label style={{ ...labelStyle, flex: "1 1 240px" }}>
              Opponent name
              <input
                type="text"
                style={inputStyle}
                aria-label="Opponent name"
                list="progress-opponents"
                placeholder="Enter exact opponent username"
                value={opponentQuery}
                onChange={(e) => setOpponentQuery(e.target.value)}
              />
              <datalist id="progress-opponents">
                {knownOpponents.map((name) => (
                  <option key={name} value={name} />
                ))}
              </datalist>
            </label>
            <button
              type="submit"
              className="btn btn-primary"
              disabled={loadingOpponent}
            >
              {loadingOpponent ? "Loading…" : "Analyse opponent"}
            </button>
          </form>

          {opponentError && (
            <ScreenStateView
              kind="error"
              title="Opponent analysis failed"
              message={opponentError.message}
              error={opponentError}
            />
          )}

          {opponentData && (
            <div
              style={{ display: "flex", flexDirection: "column", gap: "16px" }}
            >
              <dl className="diag-list">
                <dt>Opponent</dt>
                <dd>{opponentData.opponent_name}</dd>
                <dt>Sample size (n)</dt>
                <dd>
                  Stored in-scope: {opponentData.sample_size.in_scope_games} |
                  Results: {opponentData.sample_size.result_eligible_games} |
                  Analysed:{" "}
                  {opponentData.sample_size.analysis_eligible_complete_games} |
                  Partial excluded:{" "}
                  {opponentData.sample_size.partial_runs_in_scope}
                </dd>
              </dl>

              {opponentData.sample_size.in_scope_games === 0 ? (
                <ScreenStateView
                  kind="empty"
                  title="No stored games against this opponent"
                  message={`No in-scope games were found against "${opponentData.opponent_name}". Only locally stored games are searched.`}
                />
              ) : (
                <>
                  {opponentData.stats.mixed_runs_warning && (
                    <MixedWarningBanner
                      warning={opponentData.stats.mixed_runs_warning}
                      onOpenQueue={() => navigate({ screen: "queue" })}
                    />
                  )}

                  <div className="settings-grid">
                    <div className="card">
                      <h3 className="card-title">Overall</h3>
                      <dl className="diag-list">
                        <dt>W / D / L</dt>
                        <dd>
                          {opponentData.stats.wins} / {opponentData.stats.draws}{" "}
                          / {opponentData.stats.losses}
                        </dd>
                        <dt>Score %</dt>
                        <dd>
                          {fmtNum(
                            opponentData.stats.score_pct,
                            1,
                            "%",
                            opponentData.sample_size.result_eligible_games,
                          )}
                        </dd>
                        <dt>Avg accuracy</dt>
                        <dd>
                          {fmtNum(
                            opponentData.stats.avg_accuracy,
                            1,
                            "%",
                            opponentData.sample_size
                              .analysis_eligible_complete_games,
                          )}
                        </dd>
                        <dt>ACPL</dt>
                        <dd>
                          {fmtNum(
                            opponentData.stats.acpl,
                            1,
                            "",
                            opponentData.sample_size
                              .owner_scored_moves_non_book_non_forced,
                          )}
                        </dd>
                      </dl>
                    </div>

                    <div className="card">
                      <h3 className="card-title">
                        As White (n={opponentData.as_white.games})
                      </h3>
                      <dl className="diag-list">
                        <dt>W / D / L</dt>
                        <dd>
                          {opponentData.as_white.wins} /{" "}
                          {opponentData.as_white.draws} /{" "}
                          {opponentData.as_white.losses}
                        </dd>
                        <dt>Score %</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_white.score_pct,
                            1,
                            "%",
                            opponentData.as_white.result_games,
                          )}
                        </dd>
                        <dt>Avg accuracy</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_white.avg_accuracy,
                            1,
                            "%",
                            opponentData.as_white.analysed_games,
                          )}
                        </dd>
                        <dt>ACPL</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_white.acpl,
                            1,
                            "",
                            opponentData.as_white.analysed_games,
                          )}
                        </dd>
                      </dl>
                    </div>

                    <div className="card">
                      <h3 className="card-title">
                        As Black (n={opponentData.as_black.games})
                      </h3>
                      <dl className="diag-list">
                        <dt>W / D / L</dt>
                        <dd>
                          {opponentData.as_black.wins} /{" "}
                          {opponentData.as_black.draws} /{" "}
                          {opponentData.as_black.losses}
                        </dd>
                        <dt>Score %</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_black.score_pct,
                            1,
                            "%",
                            opponentData.as_black.result_games,
                          )}
                        </dd>
                        <dt>Avg accuracy</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_black.avg_accuracy,
                            1,
                            "%",
                            opponentData.as_black.analysed_games,
                          )}
                        </dd>
                        <dt>ACPL</dt>
                        <dd>
                          {fmtNum(
                            opponentData.as_black.acpl,
                            1,
                            "",
                            opponentData.as_black.analysed_games,
                          )}
                        </dd>
                      </dl>
                    </div>
                  </div>

                  {opponentData.top_openings.length > 0 && (
                    <div>
                      <h3 className="card-title">Top openings played</h3>
                      <div style={{ overflowX: "auto" }}>
                        <table style={tableStyle}>
                          <thead>
                            <tr>
                              <th style={thStyle}>ECO</th>
                              <th style={thStyle}>Opening</th>
                              <th style={thRightStyle}>Games (n)</th>
                              <th style={thRightStyle}>Score %</th>
                              <th style={thRightStyle}>Avg Acc.</th>
                            </tr>
                          </thead>
                          <tbody>
                            {opponentData.top_openings.map((row) => (
                              <tr
                                key={`${row.eco ?? "none"}-${row.opening_name}`}
                              >
                                <td style={tdStyle} className="mono">
                                  {row.eco ?? EMPTY_VALUE}
                                </td>
                                <td style={tdStyle}>{row.opening_name}</td>
                                <td style={tdRightStyle}>{row.games}</td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    row.score_pct,
                                    1,
                                    "%",
                                    row.result_games,
                                  )}
                                </td>
                                <td style={tdRightStyle}>
                                  {fmtNum(
                                    row.avg_accuracy,
                                    1,
                                    "%",
                                    row.analysed_games,
                                  )}
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    </div>
                  )}

                  {opponentData.recent_games.length > 0 && (
                    <div>
                      <h3 className="card-title">Stored games</h3>
                      <div style={{ overflowX: "auto" }}>
                        <table style={tableStyle}>
                          <thead>
                            <tr>
                              <th style={thStyle}>Date</th>
                              <th style={thStyle}>Match</th>
                              <th style={thStyle}>Result</th>
                              <th style={thRightStyle}>Accuracy</th>
                              <th style={thRightStyle}>Review</th>
                            </tr>
                          </thead>
                          <tbody>
                            {opponentData.recent_games.map((g) => (
                              <tr key={g.game_id}>
                                <td style={tdStyle} className="mono">
                                  {g.played_date ?? "undated"}
                                </td>
                                <td style={tdStyle}>
                                  {g.white ?? "White"} vs {g.black ?? "Black"} (
                                  {g.user_color})
                                </td>
                                <td style={tdStyle} className="mono">
                                  {g.result}
                                </td>
                                <td style={tdRightStyle}>
                                  {g.is_partial
                                    ? "Partial"
                                    : fmtNum(g.owner_accuracy, 1, "%")}
                                </td>
                                <td style={{ ...tdStyle, textAlign: "right" }}>
                                  <button
                                    type="button"
                                    className="btn btn-compact"
                                    onClick={() =>
                                      navigate({
                                        screen: "review",
                                        gameId: g.game_id,
                                        ply: 0,
                                      })
                                    }
                                  >
                                    Open
                                  </button>
                                </td>
                              </tr>
                            ))}
                          </tbody>
                        </table>
                      </div>
                    </div>
                  )}
                </>
              )}
            </div>
          )}
        </section>
      )}
    </div>
  );
}
