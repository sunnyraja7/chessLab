// SPDX-License-Identifier: GPL-3.0-or-later

import type * as cg from "@lichess-org/chessground/types";
import { Chess } from "chess.js";
import {
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import type { ScreenId } from "../../app/routes";
import {
  ClassificationBadge,
  type MoveClassification,
} from "../../components/ClassificationBadge";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { GameDetail } from "../../lib/generated/GameDetail";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { MoveAnalysisEntry } from "../../lib/generated/MoveAnalysisEntry";
import {
  type AppError,
  type GameComparison,
  type GameQuery,
  libraryGameDetail,
  libraryQueryGames,
  type OpponentAnalysis,
  statsCompareGames,
  statsOpponent,
} from "../../lib/ipc";
import { ChessBoard, STARTING_FEN } from "../board/ChessBoard";
import { WeaknessesScreen } from "../patterns/WeaknessesScreen";
import { ProgressScreen } from "../progress/ProgressScreen";

export type InsightsTab =
  | "progress"
  | "weaknesses"
  | "best-moments"
  | "mistakes"
  | "compare"
  | "opponents";

export type BestMomentKind = "brilliant" | "great" | "excellent";
export type MistakeKind = "blunder" | "mistake" | "missed_win";
export type PhaseFilter = "all" | "opening" | "middlegame" | "endgame";
export type ModelProfileFilter =
  "all" | "quick" | "deep" | "maximum" | "custom";

const MODEL_PROFILE_OPTIONS: ReadonlyArray<{
  id: ModelProfileFilter;
  label: string;
}> = [
  { id: "all", label: "All models" },
  { id: "quick", label: "Quick (300k)" },
  { id: "deep", label: "Deep (2M)" },
  { id: "maximum", label: "Maximum (12M)" },
  { id: "custom", label: "Custom" },
];

function normalizeRunProfile(raw: string | null | undefined): string | null {
  if (!raw) {
    return null;
  }
  const lower = raw.trim().toLowerCase();
  if (lower.startsWith("quick")) return "quick";
  if (lower.startsWith("deep")) return "deep";
  if (lower.startsWith("maximum") || lower.startsWith("max")) return "maximum";
  if (lower.startsWith("custom")) return "custom";
  return lower || null;
}

export interface PracticeQueueItem {
  fen: string;
  gameId: number;
  ply: number;
  bestUci: string | null;
  classification: MistakeKind;
}

export interface InsightsNavigationDetail {
  screen: ScreenId;
  gameId?: number;
  ply?: number;
  fen?: string;
  tab?: string;
  practiceFen?: string;
  practiceGameId?: number;
  practicePly?: number;
  practiceQueue?: PracticeQueueItem[];
}

export interface MyInsightsScreenProps {
  initialTab?: InsightsTab;
  onNavigate?: (detail: InsightsNavigationDetail) => void;
}

interface ParsedExplanation {
  why_weaker?: string;
  lesson?: string;
  position_change?: string;
  missed_idea?: string;
}

interface InsightMoveRow {
  key: string;
  gameId: number;
  white: string;
  black: string;
  playedDate: string | null;
  result: string;
  userColor: "white" | "black";
  ply: number;
  san: string;
  uci: string;
  fenBefore: string;
  lastMove: readonly [cg.Key, cg.Key] | null;
  bestUci: string | null;
  bestSan: string | null;
  classification: BestMomentKind | MistakeKind;
  phase: "opening" | "middlegame" | "endgame" | null;
  profile: string | null;
  explanation: string;
  hasExplanation: boolean;
}

interface LoadedMovesData {
  analysedGamesLoaded: number;
  totalAnalysedGames: number;
  skippedUnknownSide: number;
  failedDetails: number;
  bestMoments: InsightMoveRow[];
  mistakes: InsightMoveRow[];
}

const EMPTY_VALUE = "—";
const MAX_ANALYSED_GAMES = 50;
const DETAIL_FETCH_CHUNK_SIZE = 8;
const MOVES_PAGE_SIZE = 10;

const BEST_MOMENT_CLASSES = new Set<string>([
  "brilliant",
  "great",
  "excellent",
]);
const MISTAKE_CLASSES = new Set<string>(["blunder", "mistake", "missed_win"]);

const UCI_SQUARE_RE = /^([a-h][1-8])([a-h][1-8])([qrbn])?$/;

const ANALYSED_GAMES_QUERY: GameQuery = {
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
    analysis_status: "complete",
    tag: null,
    include_deleted: false,
    deleted_only: false,
    primary_only: true,
  },
  sort_by: "played_date",
  sort_dir: "desc",
  page: 1,
  page_size: MAX_ANALYSED_GAMES,
};

const ALL_GAMES_QUERY: GameQuery = {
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

const TABS: readonly { id: InsightsTab; label: string }[] = [
  { id: "progress", label: "Progress" },
  { id: "weaknesses", label: "Weaknesses" },
  { id: "best-moments", label: "Best moments" },
  { id: "mistakes", label: "Mistakes" },
  { id: "compare", label: "Compare games" },
  { id: "opponents", label: "Opponents" },
];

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

const moveCardStyle: CSSProperties = {
  display: "grid",
  gridTemplateColumns: "140px minmax(0, 1fr)",
  gap: "16px",
  alignItems: "start",
  padding: "14px",
  borderRadius: "var(--radius-md)",
  border: "1px solid var(--border-subtle)",
  backgroundColor: "var(--bg-surface)",
};

const chipStyle = (active: boolean): CSSProperties => ({
  border: active
    ? "1px solid var(--accent-border)"
    : "1px solid var(--border-subtle)",
  backgroundColor: active ? "var(--accent-soft)" : "var(--bg-surface-elevated)",
  color: active ? "var(--text-primary)" : "var(--text-secondary)",
  borderRadius: "999px",
  padding: "4px 12px",
  fontSize: "12px",
  fontWeight: active ? 600 : 500,
  cursor: "pointer",
});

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

function normalizeUserColor(raw: string | null): "white" | "black" | null {
  if (!raw) {
    return null;
  }
  const lower = raw.trim().toLowerCase();
  if (lower === "white" || lower === "w") {
    return "white";
  }
  if (lower === "black" || lower === "b") {
    return "black";
  }
  return null;
}

function sideToMoveFromFen(fen: string, ply: number): "white" | "black" {
  const parts = fen.trim().split(/\s+/);
  if (parts.length >= 2) {
    if (parts[1] === "w") {
      return "white";
    }
    if (parts[1] === "b") {
      return "black";
    }
  }
  try {
    return new Chess(fen).turn() === "w" ? "white" : "black";
  } catch {
    return ply % 2 === 1 ? "white" : "black";
  }
}

function normalizePhase(
  raw: string | null,
): "opening" | "middlegame" | "endgame" | null {
  if (!raw) {
    return null;
  }
  const lower = raw.trim().toLowerCase();
  if (lower === "opening" || lower === "middlegame" || lower === "endgame") {
    return lower;
  }
  return null;
}

function formatPhaseLabel(
  phase: "opening" | "middlegame" | "endgame" | null,
): string | null {
  switch (phase) {
    case "opening":
      return "Opening";
    case "middlegame":
      return "Middlegame";
    case "endgame":
      return "Endgame";
    default:
      return null;
  }
}

function formatMoveLabel(ply: number, san: string): string {
  if (ply <= 0) {
    return san;
  }
  const moveNo = Math.ceil(ply / 2);
  const sep = ply % 2 === 1 ? "." : "...";
  return `Move ${moveNo} (${moveNo}${sep} ${san})`;
}

function parseLastMove(uci: string): readonly [cg.Key, cg.Key] | null {
  const match = UCI_SQUARE_RE.exec(uci.trim().toLowerCase());
  if (!match) {
    return null;
  }
  return [match[1] as cg.Key, match[2] as cg.Key];
}

function uciToSan(fenBefore: string, uci: string | null): string | null {
  if (!uci) {
    return null;
  }
  const match = UCI_SQUARE_RE.exec(uci.trim().toLowerCase());
  const from = match?.[1];
  const to = match?.[2];
  if (!from || !to) {
    return null;
  }
  try {
    const chess = new Chess(fenBefore);
    const applied = chess.move({
      from,
      to,
      promotion: match?.[3] as "q" | "r" | "b" | "n" | undefined,
    });
    return applied.san;
  } catch {
    return uci.trim();
  }
}

function extractExplanation(
  rawJson: string | null,
  isBestMoment: boolean,
): { text: string; hasExplanation: boolean } {
  if (!rawJson) {
    return {
      text: "No explanation saved for this move yet.",
      hasExplanation: false,
    };
  }
  try {
    const parsed = JSON.parse(rawJson) as unknown;
    if (typeof parsed !== "object" || parsed === null) {
      return {
        text: "No explanation saved for this move yet.",
        hasExplanation: false,
      };
    }
    const exp = parsed as ParsedExplanation;
    const candidates = isBestMoment
      ? [exp.why_weaker, exp.lesson, exp.position_change, exp.missed_idea]
      : [exp.why_weaker, exp.lesson, exp.missed_idea, exp.position_change];
    for (const item of candidates) {
      if (typeof item === "string" && item.trim().length > 0) {
        return { text: item.trim(), hasExplanation: true };
      }
    }
  } catch {
    // Ignore malformed JSON and return honest fallback below.
  }
  return {
    text: "No explanation saved for this move yet.",
    hasExplanation: false,
  };
}

function formatGameOptionLabel(game: GameListItem): string {
  const players = `${game.white ?? "White"} vs ${game.black ?? "Black"}`;
  const date = game.played_date ?? "Undated";
  const opening = game.eco ? ` (${game.eco})` : "";
  return `#${game.id} — ${players} · ${date} · ${game.result}${opening}`;
}

function formatMoveShort(moveNum: number): string {
  if (moveNum <= 0) {
    return "Start";
  }
  const fullMove = Math.ceil(moveNum / 2);
  return moveNum % 2 === 1 ? `${fullMove}.` : `${fullMove}...`;
}

function selectActiveAnalysesByPly(
  detail: GameDetail,
): Map<number, MoveAnalysisEntry> {
  const map = new Map<number, MoveAnalysisEntry>();
  const targetRunId = detail.current_run_id;
  for (const entry of detail.move_analyses) {
    if (targetRunId !== null && entry.run_id !== targetRunId) {
      continue;
    }
    if (!map.has(entry.ply)) {
      map.set(entry.ply, entry);
    }
  }
  // If current_run_id didn't match any rows (unexpected edge case), fall back to first entry per move.
  if (
    map.size === 0 &&
    detail.move_analyses.length > 0 &&
    targetRunId === null
  ) {
    for (const entry of detail.move_analyses) {
      if (!map.has(entry.ply)) {
        map.set(entry.ply, entry);
      }
    }
  }
  return map;
}

function extractMovesFromGame(detail: GameDetail): {
  skippedUnknownSide: boolean;
  bestMoments: InsightMoveRow[];
  mistakes: InsightMoveRow[];
} {
  const userColor = normalizeUserColor(detail.user_color);
  if (!userColor) {
    return { skippedUnknownSide: true, bestMoments: [], mistakes: [] };
  }

  const analysisByMove = selectActiveAnalysesByPly(detail);
  const bestMoments: InsightMoveRow[] = [];
  const mistakes: InsightMoveRow[] = [];
  const white = detail.white ?? "White";
  const black = detail.black ?? "Black";

  for (const move of detail.moves) {
    const analysis = analysisByMove.get(move.ply);
    if (!analysis?.classification) {
      continue;
    }
    const classification = analysis.classification.trim().toLowerCase();
    const isBestMoment = BEST_MOMENT_CLASSES.has(classification);
    const isMistake = MISTAKE_CLASSES.has(classification);
    if (!isBestMoment && !isMistake) {
      continue;
    }

    const fenBefore = move.fen_before || STARTING_FEN;
    const moverSide = sideToMoveFromFen(fenBefore, move.ply);
    if (moverSide !== userColor) {
      continue;
    }

    const explanation = extractExplanation(
      analysis.explanation_json,
      isBestMoment,
    );

    const row: InsightMoveRow = {
      key: `${detail.id}-${analysis.run_id}-${move.ply}`,
      gameId: detail.id,
      white,
      black,
      playedDate: detail.played_date,
      result: detail.result,
      userColor,
      ply: move.ply,
      san: move.san,
      uci: move.uci,
      fenBefore,
      lastMove: parseLastMove(move.uci),
      bestUci: analysis.best_uci,
      bestSan: uciToSan(fenBefore, analysis.best_uci),
      classification: classification as BestMomentKind | MistakeKind,
      phase: normalizePhase(analysis.phase),
      profile: normalizeRunProfile(detail.current_run?.profile),
      explanation: explanation.text,
      hasExplanation: explanation.hasExplanation,
    };

    if (isBestMoment) {
      bestMoments.push(row);
    } else {
      mistakes.push(row);
    }
  }

  return { skippedUnknownSide: false, bestMoments, mistakes };
}

function sortMovesNewestFirst(rows: InsightMoveRow[]): InsightMoveRow[] {
  return [...rows].sort((a, b) => {
    const dateA = a.playedDate ?? "";
    const dateB = b.playedDate ?? "";
    if (dateA !== dateB) {
      return dateB.localeCompare(dateA);
    }
    if (a.gameId !== b.gameId) {
      return b.gameId - a.gameId;
    }
    return a.ply - b.ply;
  });
}

function isOnOrAfter(date: string | null, from: string): boolean {
  if (!from) {
    return true;
  }
  if (!date) {
    return false;
  }
  return date >= from;
}

function isOnOrBefore(date: string | null, to: string): boolean {
  if (!to) {
    return true;
  }
  if (!date) {
    return false;
  }
  return date <= to;
}

function PaginationControls({
  page,
  totalPages,
  totalItems,
  pageSize,
  label,
  onPageChange,
}: {
  page: number;
  totalPages: number;
  totalItems: number;
  pageSize: number;
  label: string;
  onPageChange: (nextPage: number) => void;
}) {
  if (totalItems === 0) {
    return null;
  }
  const start = (page - 1) * pageSize + 1;
  const end = Math.min(page * pageSize, totalItems);
  return (
    <div
      style={{
        display: "flex",
        flexWrap: "wrap",
        justifyContent: "space-between",
        alignItems: "center",
        gap: "10px",
      }}
      data-testid={`${label}-pagination`}
    >
      <span
        style={{ fontSize: "12px", color: "var(--text-secondary)" }}
        data-testid={`${label}-pagination-summary`}
      >
        Showing {start}–{end} of {totalItems} · Page {page} of {totalPages}
      </span>
      <div style={{ display: "flex", gap: "8px" }}>
        <button
          type="button"
          className="btn btn-compact"
          disabled={page <= 1}
          onClick={() => onPageChange(Math.max(1, page - 1))}
        >
          Previous
        </button>
        <button
          type="button"
          className="btn btn-compact"
          disabled={page >= totalPages}
          onClick={() => onPageChange(Math.min(totalPages, page + 1))}
        >
          Next
        </button>
      </div>
    </div>
  );
}

/**
 * Unified "My Insights" screen combining Progress, Weaknesses, Best moments,
 * Mistakes, Compare games, and Opponents using strictly real local database data.
 */
export function MyInsightsScreen({
  initialTab = "progress",
  onNavigate,
}: MyInsightsScreenProps = {}) {
  const [activeTab, setActiveTab] = useState<InsightsTab>(initialTab);

  // Move lists (Best moments & Mistakes) state
  const [movesLoading, setMovesLoading] = useState(false);
  const [movesError, setMovesError] = useState<AppError | null>(null);
  const [movesData, setMovesData] = useState<LoadedMovesData | null>(null);

  // Shared Model / Profile filter across Best moments & Mistakes
  const [modelFilter, setModelFilter] = useState<ModelProfileFilter>("all");

  // Best moments filters & pagination
  const [bestTypeFilter, setBestTypeFilter] = useState<"all" | BestMomentKind>(
    "all",
  );
  const [bestPage, setBestPage] = useState(1);

  // Mistakes filters & pagination
  const [mistakeTypeFilter, setMistakeTypeFilter] = useState<
    "all" | MistakeKind
  >("all");
  const [mistakePhaseFilter, setMistakePhaseFilter] =
    useState<PhaseFilter>("all");
  const [mistakeDateFrom, setMistakeDateFrom] = useState("");
  const [mistakeDateTo, setMistakeDateTo] = useState("");
  const [mistakePage, setMistakePage] = useState(1);

  // Compare games & Opponents dropdown library state
  const [libraryGames, setLibraryGames] = useState<GameListItem[]>([]);
  const [libraryLoaded, setLibraryLoaded] = useState(false);

  // Compare games state
  const [gameAInput, setGameAInput] = useState("");
  const [gameBInput, setGameBInput] = useState("");
  const [comparing, setComparing] = useState(false);
  const [compareError, setCompareError] = useState<string | null>(null);
  const [comparison, setComparison] = useState<GameComparison | null>(null);

  // Opponents state
  const [opponentQuery, setOpponentQuery] = useState("");
  const [loadingOpponent, setLoadingOpponent] = useState(false);
  const [opponentError, setOpponentError] = useState<AppError | null>(null);
  const [opponentData, setOpponentData] = useState<OpponentAnalysis | null>(
    null,
  );

  const mountedRef = useRef(true);
  const movesReqRef = useRef(0);
  const hasLoadedMovesRef = useRef(false);

  const navigate = useCallback(
    (detail: InsightsNavigationDetail) => {
      if (onNavigate) {
        onNavigate(detail);
        return;
      }
      window.dispatchEvent(new CustomEvent("chesslab:navigate", { detail }));
    },
    [onNavigate],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadMovesData = useCallback(async () => {
    const reqId = ++movesReqRef.current;
    setMovesLoading(true);
    setMovesError(null);

    const pageRes = await libraryQueryGames(ANALYSED_GAMES_QUERY);
    if (!mountedRef.current || reqId !== movesReqRef.current) {
      return;
    }
    if (!pageRes.ok) {
      setMovesError(pageRes.error);
      setMovesData(null);
      setMovesLoading(false);
      hasLoadedMovesRef.current = true;
      return;
    }

    const games = pageRes.data.items;
    const totalAnalysedGames = pageRes.data.total;
    const bestMoments: InsightMoveRow[] = [];
    const mistakes: InsightMoveRow[] = [];
    let skippedUnknownSide = 0;
    let failedDetails = 0;

    for (let i = 0; i < games.length; i += DETAIL_FETCH_CHUNK_SIZE) {
      const chunk = games.slice(i, i + DETAIL_FETCH_CHUNK_SIZE);
      const results = await Promise.all(
        chunk.map((game) => libraryGameDetail(game.id)),
      );
      if (!mountedRef.current || reqId !== movesReqRef.current) {
        return;
      }
      for (const res of results) {
        if (!res.ok) {
          failedDetails += 1;
          continue;
        }
        const extracted = extractMovesFromGame(res.data);
        if (extracted.skippedUnknownSide) {
          skippedUnknownSide += 1;
        } else {
          bestMoments.push(...extracted.bestMoments);
          mistakes.push(...extracted.mistakes);
        }
      }
    }

    setMovesData({
      analysedGamesLoaded: games.length,
      totalAnalysedGames,
      skippedUnknownSide,
      failedDetails,
      bestMoments: sortMovesNewestFirst(bestMoments),
      mistakes: sortMovesNewestFirst(mistakes),
    });
    hasLoadedMovesRef.current = true;
    setMovesLoading(false);
  }, []);

  const loadLibraryDropdown = useCallback(async () => {
    const res = await libraryQueryGames(ALL_GAMES_QUERY);
    if (!mountedRef.current) {
      return;
    }
    if (res.ok) {
      setLibraryGames(res.data.items);
    }
    setLibraryLoaded(true);
  }, []);

  // Load analysed moves lazily when Best moments or Mistakes tab is first opened.
  useEffect(() => {
    if (
      (activeTab === "best-moments" || activeTab === "mistakes") &&
      !hasLoadedMovesRef.current &&
      !movesLoading
    ) {
      void loadMovesData();
    }
  }, [activeTab, movesLoading, loadMovesData]);

  // Load library games list when Compare games or Opponents tab is first opened.
  useEffect(() => {
    if (
      (activeTab === "compare" || activeTab === "opponents") &&
      !libraryLoaded
    ) {
      void loadLibraryDropdown();
    }
  }, [activeTab, libraryLoaded, loadLibraryDropdown]);

  // Refresh loaded moves if the owner updates their usernames.
  useEffect(() => {
    const onIdentitiesChanged = () => {
      if (hasLoadedMovesRef.current && mountedRef.current) {
        void loadMovesData();
      }
      if (libraryLoaded && mountedRef.current) {
        void loadLibraryDropdown();
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [libraryLoaded, loadLibraryDropdown, loadMovesData]);

  const filteredBestMoments = useMemo(() => {
    const rows = movesData?.bestMoments ?? [];
    return rows.filter((row) => {
      if (modelFilter !== "all" && row.profile !== modelFilter) {
        return false;
      }
      if (bestTypeFilter !== "all" && row.classification !== bestTypeFilter) {
        return false;
      }
      return true;
    });
  }, [movesData, modelFilter, bestTypeFilter]);

  const bestTotalPages = Math.max(
    1,
    Math.ceil(filteredBestMoments.length / MOVES_PAGE_SIZE),
  );
  const clampedBestPage = Math.min(bestPage, bestTotalPages);
  const visibleBestMoments = useMemo(() => {
    const start = (clampedBestPage - 1) * MOVES_PAGE_SIZE;
    return filteredBestMoments.slice(start, start + MOVES_PAGE_SIZE);
  }, [filteredBestMoments, clampedBestPage]);

  const filteredMistakes = useMemo(() => {
    const rows = movesData?.mistakes ?? [];
    return rows.filter((row) => {
      if (modelFilter !== "all" && row.profile !== modelFilter) {
        return false;
      }
      if (
        mistakeTypeFilter !== "all" &&
        row.classification !== mistakeTypeFilter
      ) {
        return false;
      }
      if (mistakePhaseFilter !== "all" && row.phase !== mistakePhaseFilter) {
        return false;
      }
      if (!isOnOrAfter(row.playedDate, mistakeDateFrom)) {
        return false;
      }
      if (!isOnOrBefore(row.playedDate, mistakeDateTo)) {
        return false;
      }
      return true;
    });
  }, [
    movesData,
    modelFilter,
    mistakeTypeFilter,
    mistakePhaseFilter,
    mistakeDateFrom,
    mistakeDateTo,
  ]);

  const mistakeTotalPages = Math.max(
    1,
    Math.ceil(filteredMistakes.length / MOVES_PAGE_SIZE),
  );
  const clampedMistakePage = Math.min(mistakePage, mistakeTotalPages);
  const visibleMistakes = useMemo(() => {
    const start = (clampedMistakePage - 1) * MOVES_PAGE_SIZE;
    return filteredMistakes.slice(start, start + MOVES_PAGE_SIZE);
  }, [filteredMistakes, clampedMistakePage]);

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

  const handlePractiseAllShown = () => {
    const first = filteredMistakes[0];
    if (!first) {
      return;
    }
    navigate({
      screen: "training",
      practiceFen: first.fenBefore,
      practiceGameId: first.gameId,
      practicePly: first.ply,
      practiceQueue: filteredMistakes.map((row) => ({
        fen: row.fenBefore,
        gameId: row.gameId,
        ply: row.ply,
        bestUci: row.bestUci,
        classification: row.classification as MistakeKind,
      })),
    });
  };

  const handleResetMistakeFilters = () => {
    setMistakeTypeFilter("all");
    setMistakePhaseFilter("all");
    setMistakeDateFrom("");
    setMistakeDateTo("");
    setMistakePage(1);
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
      setCompareError(res.error.message);
    }
    setComparing(false);
  };

  const handleAnalyseOpponent = async (event: React.FormEvent) => {
    event.preventDefault();
    const trimmed = opponentQuery.trim();
    if (!trimmed) {
      setOpponentError({
        code: "INVALID_INPUT",
        message: "Enter an opponent username to check.",
        detail: null,
        recovery: "Type an opponent name matching your stored games.",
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

  const renderMoveRow = (row: InsightMoveRow, includePractice: boolean) => {
    const phaseLabel = formatPhaseLabel(row.phase);
    return (
      <article
        key={row.key}
        style={moveCardStyle}
        data-testid={`insight-move-row-${row.gameId}-${row.ply}`}
        data-classification={row.classification}
      >
        <div style={{ width: "140px", flexShrink: 0 }}>
          <ChessBoard
            fen={row.fenBefore}
            orientation={row.userColor}
            maxSize={140}
            readOnly
            coordinates={false}
            drawable={false}
            animate={false}
            lastMove={row.lastMove}
            ariaLabel={`${row.white} vs ${row.black}, ${formatMoveLabel(row.ply, row.san)}`}
          />
        </div>

        <div style={{ display: "flex", flexDirection: "column", gap: "8px" }}>
          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              justifyContent: "space-between",
              alignItems: "center",
              gap: "8px",
            }}
          >
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "8px",
                alignItems: "center",
              }}
            >
              <ClassificationBadge
                classification={row.classification as MoveClassification}
                size="sm"
              />
              <span style={{ fontWeight: 600, fontSize: "14px" }}>
                {row.white} vs {row.black}
              </span>
              <span
                className="mono"
                style={{ fontSize: "12px", color: "var(--text-secondary)" }}
              >
                {row.playedDate ?? "Undated"} · {row.result}
              </span>
            </div>
            <div style={{ display: "flex", gap: "8px", alignItems: "center" }}>
              {phaseLabel && (
                <span
                  style={{
                    fontSize: "11px",
                    fontWeight: 600,
                    padding: "2px 8px",
                    borderRadius: "999px",
                    border: "1px solid var(--border-strong)",
                    color: "var(--text-secondary)",
                    backgroundColor: "var(--bg-surface-elevated)",
                  }}
                >
                  {phaseLabel}
                </span>
              )}
              <span style={{ fontSize: "12px", color: "var(--text-muted)" }}>
                You played {row.userColor}
              </span>
            </div>
          </div>

          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "16px",
              fontSize: "13px",
            }}
          >
            <div>
              <span style={{ color: "var(--text-secondary)" }}>My move: </span>
              <strong className="mono">
                {formatMoveLabel(row.ply, row.san)}
              </strong>
            </div>
            <div>
              <span style={{ color: "var(--text-secondary)" }}>
                Best move:{" "}
              </span>
              <strong className="mono">{row.bestSan ?? EMPTY_VALUE}</strong>
            </div>
          </div>

          <p
            style={{
              margin: 0,
              fontSize: "13px",
              color: row.hasExplanation
                ? "var(--text-primary)"
                : "var(--text-muted)",
            }}
          >
            {row.explanation}
          </p>

          <div style={{ display: "flex", flexWrap: "wrap", gap: "8px" }}>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() =>
                navigate({
                  screen: "review",
                  gameId: row.gameId,
                  ply: row.ply,
                })
              }
            >
              Open in Review
            </button>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() =>
                navigate({
                  screen: "training",
                  tab: "free-board",
                  fen: row.fenBefore,
                })
              }
            >
              Open on free board
            </button>
            {includePractice && (
              <button
                type="button"
                className="btn btn-compact btn-primary"
                onClick={() =>
                  navigate({
                    screen: "training",
                    practiceFen: row.fenBefore,
                    practiceGameId: row.gameId,
                    practicePly: row.ply,
                  })
                }
              >
                Practise this
              </button>
            )}
          </div>
        </div>
      </article>
    );
  };

  const renderSampleSizeNote = () => {
    if (!movesData) {
      return null;
    }
    const {
      analysedGamesLoaded,
      totalAnalysedGames,
      skippedUnknownSide,
      failedDetails,
    } = movesData;
    const capped = totalAnalysedGames > analysedGamesLoaded;
    return (
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          gap: "6px",
          fontSize: "12px",
          color: "var(--text-secondary)",
        }}
        data-testid="insights-sample-note"
      >
        <span>
          Loaded from <strong>{analysedGamesLoaded}</strong> completely analysed{" "}
          {analysedGamesLoaded === 1 ? "game" : "games"}
          {capped
            ? ` (most recent ${analysedGamesLoaded} of ${totalAnalysedGames})`
            : ""}
          . Only your own moves are included.
        </span>
        {skippedUnknownSide > 0 && (
          <span style={{ color: "var(--status-warn)" }}>
            Skipped {skippedUnknownSide}{" "}
            {skippedUnknownSide === 1 ? "game" : "games"} where your side (White
            or Black) is not set yet.
          </span>
        )}
        {failedDetails > 0 && (
          <span style={{ color: "var(--status-warn)" }}>
            Could not load moves for {failedDetails}{" "}
            {failedDetails === 1 ? "game" : "games"}. Refresh to retry.
          </span>
        )}
      </div>
    );
  };

  return (
    <div className="screen" data-testid="my-insights-screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">My Insights</h1>
          <p className="screen-subtitle">
            See your progress, recurring weaknesses, best moments, biggest
            mistakes, game comparisons, and opponent history — all from your own
            stored games.
          </p>
        </div>
      </header>

      <div
        className="licence-tabs"
        role="tablist"
        aria-label="My Insights sections"
      >
        {TABS.map((tab) => (
          <button
            key={tab.id}
            id={`insights-tab-${tab.id}`}
            type="button"
            role="tab"
            aria-selected={activeTab === tab.id}
            aria-controls={`insights-panel-${tab.id}`}
            className="licence-tab"
            onClick={() => setActiveTab(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {activeTab === "progress" && (
        <div
          id="insights-panel-progress"
          role="tabpanel"
          aria-labelledby="insights-tab-progress"
        >
          <ProgressScreen onNavigate={navigate} />
        </div>
      )}

      {activeTab === "weaknesses" && (
        <div
          id="insights-panel-weaknesses"
          role="tabpanel"
          aria-labelledby="insights-tab-weaknesses"
        >
          <WeaknessesScreen onNavigate={navigate} />
        </div>
      )}

      {activeTab === "best-moments" && (
        <div
          id="insights-panel-best-moments"
          role="tabpanel"
          aria-labelledby="insights-tab-best-moments"
          style={{ display: "flex", flexDirection: "column", gap: "16px" }}
        >
          <section className="card" aria-label="Best moments filters">
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                justifyContent: "space-between",
                alignItems: "center",
                gap: "12px",
                marginBottom: "10px",
              }}
            >
              <div>
                <h2 className="card-title" style={{ marginBottom: "4px" }}>
                  Best moments
                </h2>
                <p className="card-text">
                  Highlights only your Brilliant, Great, and Excellent moves.
                  Ordinary best moves are left out so standout plays stay easy
                  to find.
                </p>
              </div>
              <button
                type="button"
                className="btn btn-compact"
                disabled={movesLoading}
                onClick={() => void loadMovesData()}
              >
                {movesLoading ? "Loading…" : "Refresh"}
              </button>
            </div>

            <fieldset
              style={{
                display: "flex",
                flexWrap: "wrap",
                alignItems: "center",
                gap: "8px",
                margin: "0 0 10px",
                border: 0,
                padding: 0,
                minWidth: 0,
              }}
              aria-label="Filter by analysis model"
            >
              <span
                style={{
                  fontSize: "12px",
                  fontWeight: 600,
                  color: "var(--text-secondary)",
                }}
              >
                Model:
              </span>
              {MODEL_PROFILE_OPTIONS.map((option) => (
                <button
                  key={option.id}
                  type="button"
                  aria-pressed={modelFilter === option.id}
                  style={chipStyle(modelFilter === option.id)}
                  onClick={() => {
                    setModelFilter(option.id);
                    setBestPage(1);
                    setMistakePage(1);
                  }}
                >
                  {option.label}
                </button>
              ))}
            </fieldset>

            <fieldset
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "8px",
                margin: "0 0 10px",
                border: 0,
                padding: 0,
                minWidth: 0,
              }}
              aria-label="Filter best moments by type"
            >
              {(
                [
                  { id: "all", label: "All" },
                  { id: "brilliant", label: "Brilliant" },
                  { id: "great", label: "Great" },
                  { id: "excellent", label: "Excellent" },
                ] as const
              ).map((option) => (
                <button
                  key={option.id}
                  type="button"
                  aria-pressed={bestTypeFilter === option.id}
                  style={chipStyle(bestTypeFilter === option.id)}
                  onClick={() => {
                    setBestTypeFilter(option.id);
                    setBestPage(1);
                  }}
                >
                  {option.label}
                </button>
              ))}
            </fieldset>

            {renderSampleSizeNote()}
          </section>

          {movesLoading && !movesData && (
            <ScreenStateView
              kind="loading"
              title="Loading your best moments"
              message="Scanning your analysed games for Brilliant, Great, and Excellent moves."
            />
          )}

          {movesError && !movesLoading && (
            <ScreenStateView
              kind="error"
              title="Could not load best moments"
              message={movesError.message}
              error={movesError}
              action={
                <button
                  type="button"
                  className="btn"
                  onClick={() => void loadMovesData()}
                >
                  Retry
                </button>
              }
            />
          )}

          {movesData &&
            !movesLoading &&
            movesData.analysedGamesLoaded === 0 && (
              <ScreenStateView
                kind="empty"
                title="No analysed games yet"
                message="Import and finish analysing some games first to see your Brilliant, Great, and Excellent moves here."
                action={
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => navigate({ screen: "queue" })}
                  >
                    Open Analysis Queue
                  </button>
                }
              />
            )}

          {movesData &&
            !movesLoading &&
            movesData.analysedGamesLoaded > 0 &&
            filteredBestMoments.length === 0 && (
              <ScreenStateView
                kind="empty"
                title="No matching best moments"
                message="None of your moves in the loaded analysed games match this filter."
              />
            )}

          {movesData && filteredBestMoments.length > 0 && (
            <div
              style={{ display: "flex", flexDirection: "column", gap: "12px" }}
            >
              <PaginationControls
                page={clampedBestPage}
                totalPages={bestTotalPages}
                totalItems={filteredBestMoments.length}
                pageSize={MOVES_PAGE_SIZE}
                label="best-moments"
                onPageChange={setBestPage}
              />
              {visibleBestMoments.map((row) => renderMoveRow(row, false))}
              <PaginationControls
                page={clampedBestPage}
                totalPages={bestTotalPages}
                totalItems={filteredBestMoments.length}
                pageSize={MOVES_PAGE_SIZE}
                label="best-moments-bottom"
                onPageChange={setBestPage}
              />
            </div>
          )}
        </div>
      )}

      {activeTab === "mistakes" && (
        <div
          id="insights-panel-mistakes"
          role="tabpanel"
          aria-labelledby="insights-tab-mistakes"
          style={{ display: "flex", flexDirection: "column", gap: "16px" }}
        >
          <section className="card" aria-label="Mistakes filters">
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                justifyContent: "space-between",
                alignItems: "flex-start",
                gap: "12px",
                marginBottom: "12px",
              }}
            >
              <div>
                <h2 className="card-title" style={{ marginBottom: "4px" }}>
                  Mistakes
                </h2>
                <p className="card-text">
                  Review only your own Blunders, Mistakes, and Missed wins.
                  Filter by type, game stage, or date, then practise them right
                  away.
                </p>
              </div>
              <div style={{ display: "flex", gap: "8px", flexWrap: "wrap" }}>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={filteredMistakes.length === 0 || movesLoading}
                  onClick={handlePractiseAllShown}
                >
                  Practise all shown ({filteredMistakes.length})
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={movesLoading}
                  onClick={() => void loadMovesData()}
                >
                  {movesLoading ? "Loading…" : "Refresh"}
                </button>
              </div>
            </div>

            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "12px",
                alignItems: "flex-end",
                marginBottom: "10px",
              }}
            >
              <label style={labelStyle}>
                Model
                <select
                  aria-label="Model"
                  style={inputStyle}
                  value={modelFilter}
                  onChange={(e) => {
                    setModelFilter(e.target.value as ModelProfileFilter);
                    setBestPage(1);
                    setMistakePage(1);
                  }}
                >
                  {MODEL_PROFILE_OPTIONS.map((opt) => (
                    <option key={opt.id} value={opt.id}>
                      {opt.label}
                    </option>
                  ))}
                </select>
              </label>

              <label style={labelStyle}>
                Move type
                <select
                  aria-label="Move type"
                  style={inputStyle}
                  value={mistakeTypeFilter}
                  onChange={(e) => {
                    setMistakeTypeFilter(e.target.value as "all" | MistakeKind);
                    setMistakePage(1);
                  }}
                >
                  <option value="all">All</option>
                  <option value="blunder">Blunder</option>
                  <option value="mistake">Mistake</option>
                  <option value="missed_win">Missed win</option>
                </select>
              </label>

              <label style={labelStyle}>
                Stage
                <select
                  aria-label="Stage"
                  style={inputStyle}
                  value={mistakePhaseFilter}
                  onChange={(e) => {
                    setMistakePhaseFilter(e.target.value as PhaseFilter);
                    setMistakePage(1);
                  }}
                >
                  <option value="all">All</option>
                  <option value="opening">Opening</option>
                  <option value="middlegame">Middlegame</option>
                  <option value="endgame">Endgame</option>
                </select>
              </label>

              <label style={labelStyle}>
                From
                <input
                  type="date"
                  aria-label="From date"
                  style={inputStyle}
                  value={mistakeDateFrom}
                  onChange={(e) => {
                    setMistakeDateFrom(e.target.value);
                    setMistakePage(1);
                  }}
                />
              </label>

              <label style={labelStyle}>
                To
                <input
                  type="date"
                  aria-label="To date"
                  style={inputStyle}
                  value={mistakeDateTo}
                  onChange={(e) => {
                    setMistakeDateTo(e.target.value);
                    setMistakePage(1);
                  }}
                />
              </label>

              <button
                type="button"
                className="btn btn-compact"
                onClick={handleResetMistakeFilters}
              >
                Reset
              </button>
            </div>

            {renderSampleSizeNote()}
          </section>

          {movesLoading && !movesData && (
            <ScreenStateView
              kind="loading"
              title="Loading your mistakes"
              message="Scanning your analysed games for Blunders, Mistakes, and Missed wins."
            />
          )}

          {movesError && !movesLoading && (
            <ScreenStateView
              kind="error"
              title="Could not load mistakes"
              message={movesError.message}
              error={movesError}
              action={
                <button
                  type="button"
                  className="btn"
                  onClick={() => void loadMovesData()}
                >
                  Retry
                </button>
              }
            />
          )}

          {movesData &&
            !movesLoading &&
            movesData.analysedGamesLoaded === 0 && (
              <ScreenStateView
                kind="empty"
                title="No analysed games yet"
                message="Import and finish analysing some games first to review your Blunders, Mistakes, and Missed wins here."
                action={
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => navigate({ screen: "queue" })}
                  >
                    Open Analysis Queue
                  </button>
                }
              />
            )}

          {movesData &&
            !movesLoading &&
            movesData.analysedGamesLoaded > 0 &&
            filteredMistakes.length === 0 && (
              <ScreenStateView
                kind="empty"
                title="No matching mistakes"
                message="No moves in the loaded analysed games match these filters."
              />
            )}

          {movesData && filteredMistakes.length > 0 && (
            <div
              style={{ display: "flex", flexDirection: "column", gap: "12px" }}
            >
              <PaginationControls
                page={clampedMistakePage}
                totalPages={mistakeTotalPages}
                totalItems={filteredMistakes.length}
                pageSize={MOVES_PAGE_SIZE}
                label="mistakes"
                onPageChange={setMistakePage}
              />
              {visibleMistakes.map((row) => renderMoveRow(row, true))}
              <PaginationControls
                page={clampedMistakePage}
                totalPages={mistakeTotalPages}
                totalItems={filteredMistakes.length}
                pageSize={MOVES_PAGE_SIZE}
                label="mistakes-bottom"
                onPageChange={setMistakePage}
              />
            </div>
          )}
        </div>
      )}

      {activeTab === "compare" && (
        <div
          id="insights-panel-compare"
          role="tabpanel"
          aria-labelledby="insights-tab-compare"
        >
          <section className="card" aria-label="Compare two games">
            <h2 className="card-title">Compare games</h2>
            <p className="card-text" style={{ marginBottom: "14px" }}>
              Pick any two stored games to see how long they followed the same
              opening, where they split apart, and how accurate each game was.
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
                <label htmlFor="insights-compare-game-a">Game A</label>
                {libraryGames.length > 0 ? (
                  <select
                    id="insights-compare-game-a"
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
                    id="insights-compare-game-a"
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
                <label htmlFor="insights-compare-game-b">Game B</label>
                {libraryGames.length > 0 ? (
                  <select
                    id="insights-compare-game-b"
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
                    id="insights-compare-game-b"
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
                title="Could not compare these games"
                message={compareError}
              />
            )}

            {comparison && (
              <div
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "14px",
                }}
              >
                {comparison.mixed_runs_warning && (
                  <div className="inline-banner" role="status">
                    <span>
                      <strong>Note:</strong> These two games were analysed with
                      different settings (
                      {comparison.mixed_runs_warning.profiles.join(", ")}). You
                      can still compare them — or re-analyse one with the same
                      model if you want an exact apples-to-apples comparison.
                    </span>
                  </div>
                )}

                <dl className="diag-list">
                  <dt>Same starting position</dt>
                  <dd>{comparison.same_start_fen ? "Yes" : "No"}</dd>
                  <dt>Shared opening moves</dt>
                  <dd>{comparison.shared_opening_plies} half-moves</dd>
                  <dt>Where they split</dt>
                  <dd>
                    {comparison.divergence
                      ? `${formatMoveShort(comparison.divergence.ply)}: Game A played ${
                          comparison.divergence.game_a_san ??
                          comparison.divergence.game_a_uci ??
                          "end of game"
                        }, Game B played ${
                          comparison.divergence.game_b_san ??
                          comparison.divergence.game_b_uci ??
                          "end of game"
                        }`
                      : "No split found"}
                  </dd>
                </dl>

                <div style={{ overflowX: "auto" }}>
                  <table style={tableStyle}>
                    <thead>
                      <tr>
                        <th style={thStyle}>Detail</th>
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
                          {comparison.game_a.played_date ?? "Undated"} ·{" "}
                          {comparison.game_a.result}
                        </td>
                        <td style={tdRightStyle}>
                          {comparison.game_b.played_date ?? "Undated"} ·{" "}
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
                        <td style={tdStyle}>Accuracy</td>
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
                        <td style={tdStyle}>Average loss per move</td>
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
                        <td style={tdRightStyle}>
                          {comparison.game_a.blunders}
                        </td>
                        <td style={tdRightStyle}>
                          {comparison.game_b.blunders}
                        </td>
                      </tr>
                      <tr>
                        <td style={tdStyle}>Mistakes</td>
                        <td style={tdRightStyle}>
                          {comparison.game_a.mistakes}
                        </td>
                        <td style={tdRightStyle}>
                          {comparison.game_b.mistakes}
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
        </div>
      )}

      {activeTab === "opponents" && (
        <div
          id="insights-panel-opponents"
          role="tabpanel"
          aria-labelledby="insights-tab-opponents"
        >
          <section className="card" aria-label="Opponents analysis">
            <h2 className="card-title">Opponents</h2>
            <p className="card-text" style={{ marginBottom: "14px" }}>
              Look up how you score against any opponent using only games saved
              in your local library. Check the number of games before drawing
              conclusions.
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
                  list="insights-known-opponents"
                  placeholder="Enter exact opponent username"
                  value={opponentQuery}
                  onChange={(e) => setOpponentQuery(e.target.value)}
                />
                <datalist id="insights-known-opponents">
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
                {loadingOpponent ? "Loading…" : "Check opponent"}
              </button>
            </form>

            {opponentError && (
              <ScreenStateView
                kind="error"
                title="Could not load opponent stats"
                message={opponentError.message}
                error={opponentError}
              />
            )}

            {opponentData && (
              <div
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "16px",
                }}
              >
                <dl className="diag-list">
                  <dt>Opponent</dt>
                  <dd>{opponentData.opponent_name}</dd>
                  <dt>Games found</dt>
                  <dd>
                    {opponentData.sample_size.in_scope_games} total ·{" "}
                    {opponentData.sample_size.analysis_eligible_complete_games}{" "}
                    analysed
                  </dd>
                </dl>

                {opponentData.sample_size.in_scope_games === 0 ? (
                  <ScreenStateView
                    kind="empty"
                    title="No stored games against this opponent"
                    message={`No saved games were found against "${opponentData.opponent_name}". Only games in your local library are searched.`}
                  />
                ) : (
                  <>
                    <div className="settings-grid">
                      <div className="card">
                        <h3 className="card-title">Overall</h3>
                        <dl className="diag-list">
                          <dt>W / D / L</dt>
                          <dd>
                            {opponentData.stats.wins} /{" "}
                            {opponentData.stats.draws} /{" "}
                            {opponentData.stats.losses}
                          </dd>
                          <dt>Score</dt>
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
                        </dl>
                      </div>

                      <div className="card">
                        <h3 className="card-title">
                          As White ({opponentData.as_white.games}{" "}
                          {opponentData.as_white.games === 1 ? "game" : "games"}
                          )
                        </h3>
                        <dl className="diag-list">
                          <dt>W / D / L</dt>
                          <dd>
                            {opponentData.as_white.wins} /{" "}
                            {opponentData.as_white.draws} /{" "}
                            {opponentData.as_white.losses}
                          </dd>
                          <dt>Score</dt>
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
                        </dl>
                      </div>

                      <div className="card">
                        <h3 className="card-title">
                          As Black ({opponentData.as_black.games}{" "}
                          {opponentData.as_black.games === 1 ? "game" : "games"}
                          )
                        </h3>
                        <dl className="diag-list">
                          <dt>W / D / L</dt>
                          <dd>
                            {opponentData.as_black.wins} /{" "}
                            {opponentData.as_black.draws} /{" "}
                            {opponentData.as_black.losses}
                          </dd>
                          <dt>Score</dt>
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
                                <th style={thStyle}>Code</th>
                                <th style={thStyle}>Opening</th>
                                <th style={thRightStyle}>Games</th>
                                <th style={thRightStyle}>Score</th>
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
                        <h3 className="card-title">Saved games</h3>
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
                                    {g.played_date ?? "Undated"}
                                  </td>
                                  <td style={tdStyle}>
                                    {g.white ?? "White"} vs {g.black ?? "Black"}
                                    {g.user_color ? ` (${g.user_color})` : ""}
                                  </td>
                                  <td style={tdStyle} className="mono">
                                    {g.result}
                                  </td>
                                  <td style={tdRightStyle}>
                                    {g.is_partial
                                      ? "Partial"
                                      : fmtNum(g.owner_accuracy, 1, "%")}
                                  </td>
                                  <td
                                    style={{ ...tdStyle, textAlign: "right" }}
                                  >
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
        </div>
      )}
    </div>
  );
}
