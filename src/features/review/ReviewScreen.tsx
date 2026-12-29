// SPDX-License-Identifier: GPL-3.0-or-later

import type { DrawShape } from "@lichess-org/chessground/draw";
import { Chess } from "chess.js";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import {
  ClassificationBadge,
  type MoveClassification,
} from "../../components/ClassificationBadge";
import {
  type MaterialPoint as ChartMaterialPoint,
  MaterialChart,
} from "../../components/MaterialChart";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type SwingPoint as ChartSwingPoint,
  SwingGraph,
} from "../../components/SwingGraph";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { GameMoveEntry } from "../../lib/generated/GameMoveEntry";
import type { MoveAnalysisEntry } from "../../lib/generated/MoveAnalysisEntry";
import type { PvLine } from "../../lib/generated/PvLine";
import type { WhiteScore } from "../../lib/generated/WhiteScore";
import {
  type AnalysisProfile,
  type AppError,
  analysisEnqueue,
  analysisReclassifyRun,
  type Bookmark,
  bookmarksDelete,
  bookmarksList,
  bookmarksSave,
  type EngineUpdateEvent,
  engineAnalyzePosition,
  engineCancel,
  type GameDetail,
  type GameRepertoireComparison,
  type GameTag,
  libraryGameDetail,
  libraryQueryGames,
  listenEngineUpdate,
  type MaterialChart as MaterialChartDto,
  type Note,
  notesDelete,
  notesList,
  notesSave,
  pgnExportCollection,
  type Repertoire,
  repertoireCompareGame,
  repertoireList,
  type SwingGraph as SwingGraphDto,
  statsMaterialChart,
  statsSwingGraph,
  statsTimeTrouble,
  type TablebaseBestMovesOutcome,
  type TablebaseProbeOutcome,
  type TimeTroubleReport,
  tablebaseBestMoves,
  tablebaseProbe,
  tagsDelete,
  tagsList,
  tagsSet,
  type UserVariation,
  variationsDelete,
  variationsList,
  variationsSave,
} from "../../lib/ipc";
import {
  type GameReportInput,
  type PdfAnnotatedMove,
  type PdfClassCounts,
  type PdfExplanation,
  renderGameReportPdf,
} from "../../lib/pdf";
import {
  type BoardMoveEvent,
  type BoardOrientation,
  ChessBoard,
  EvalBar,
  formatEval,
  STARTING_FEN,
} from "../board";

export interface ReviewScreenProps {
  gameId?: number | null;
  initialPly?: number | null;
  initialFen?: string | null;
  onNavigate?: (
    screen: string,
    detail?: { gameId?: number; ply?: number; fen?: string },
  ) => void;
}

type ReviewTab = "moves" | "engine" | "explanation" | "notes" | "time";
type LiveProfileKey = "quick" | "deep" | "maximum";

interface TreeStep {
  fen: string;
  uci: string;
  san: string;
}

type ActiveTreeMode =
  | { kind: "game" }
  | {
      kind: "engine";
      fromPly: number;
      baseFen: string;
      steps: TreeStep[];
      stepIndex: number;
      scoreWhite: WhiteScore | null;
      sourceLabel: string;
    }
  | {
      kind: "variation";
      fromPly: number;
      baseFen: string;
      steps: TreeStep[];
      stepIndex: number;
      savedId: number | null;
      origin: "user" | "engine";
      comment: string;
    };

interface ParsedExplanation {
  played: string;
  recommended: string;
  why_weaker: string;
  opponent_line_san: string;
  missed_idea: string;
  position_change: string;
  lesson: string;
  used_fallback?: boolean;
  confirmed_tags?: string[];
}

interface ParsedAlternatives {
  lines: PvLine[];
  played_line?: PvLine | null;
  reused_cache_label?: string | null;
  played_reused_cache_label?: string | null;
  was_in_book?: boolean;
  verified_4x?: boolean | null;
}

const VALID_CLASSES = new Set<MoveClassification>([
  "book",
  "forced",
  "brilliant",
  "great",
  "missed_win",
  "best",
  "excellent",
  "good",
  "inaccuracy",
  "mistake",
  "blunder",
]);

const CLASS_BADGE_ORDER: readonly MoveClassification[] = [
  "brilliant",
  "great",
  "best",
  "excellent",
  "good",
  "book",
  "forced",
  "inaccuracy",
  "mistake",
  "missed_win",
  "blunder",
];

const LAST_REVIEWED_GAME_KEY = "chesslab:lastReviewedGameId";

function readLastReviewedGameId(): number | null {
  try {
    const raw = window.localStorage.getItem(LAST_REVIEWED_GAME_KEY);
    if (!raw) {
      return null;
    }
    const parsed = Number(raw);
    return Number.isInteger(parsed) && parsed > 0 ? parsed : null;
  } catch {
    return null;
  }
}

function writeLastReviewedGameId(gameId: number): void {
  try {
    window.localStorage.setItem(LAST_REVIEWED_GAME_KEY, String(gameId));
  } catch {
    // Ignore storage unavailability cleanly.
  }
}

const PROFILE_OPTIONS: ReadonlyArray<{
  key: LiveProfileKey;
  label: string;
  profile: AnalysisProfile;
}> = [
  { key: "quick", label: "Quick (300k)", profile: { profile: "quick" } },
  { key: "deep", label: "Deep (2M)", profile: { profile: "deep" } },
  { key: "maximum", label: "Maximum (12M)", profile: { profile: "maximum" } },
];

const EMPTY_GAME_FILTER = {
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
  primary_only: false,
};

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select") {
    return true;
  }
  if (target.isContentEditable) {
    return true;
  }
  const ancestor = target.closest("[contenteditable]");
  if (!ancestor) {
    return false;
  }
  const attr = ancestor.getAttribute("contenteditable");
  return attr === "" || attr === "true" || attr === "plaintext-only";
}

function parseJsonSafe<T>(raw: string | null | undefined): T | null {
  if (!raw) {
    return null;
  }
  try {
    return JSON.parse(raw) as T;
  } catch {
    return null;
  }
}

function parseTagsJson(raw: string | null | undefined): string[] {
  const parsed = parseJsonSafe<unknown>(raw);
  if (!Array.isArray(parsed)) {
    return [];
  }
  return parsed.filter((item): item is string => typeof item === "string");
}

function resolveCanonicalClass(
  analysis: MoveAnalysisEntry | undefined,
): MoveClassification | null {
  if (!analysis) {
    return null;
  }
  const tags = parseTagsJson(analysis.tags_json);
  if (tags.includes("forced")) {
    return "forced";
  }
  const raw = analysis.classification?.toLowerCase();
  if (raw && VALID_CLASSES.has(raw as MoveClassification)) {
    return raw as MoveClassification;
  }
  return null;
}

function parseClassificationString(
  raw: string | null | undefined,
): MoveClassification | null {
  if (!raw) {
    return null;
  }
  const lower = raw.toLowerCase();
  return VALID_CLASSES.has(lower as MoveClassification)
    ? (lower as MoveClassification)
    : null;
}

function scoreToEval(score: WhiteScore | null | undefined): {
  cpWhite: number | null;
  mateWhite: number | null;
} {
  if (!score) {
    return { cpWhite: null, mateWhite: null };
  }
  return score.kind === "mate"
    ? { cpWhite: null, mateWhite: score.value }
    : { cpWhite: score.value, mateWhite: null };
}

function formatClockMs(ms: number | null | undefined): string | null {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) {
    return null;
  }
  const totalSec = Math.max(0, Math.round(ms / 1000));
  const hours = Math.floor(totalSec / 3600);
  const mins = Math.floor((totalSec % 3600) / 60);
  const secs = totalSec % 60;
  if (hours > 0) {
    return `${hours}:${String(mins).padStart(2, "0")}:${String(secs).padStart(2, "0")}`;
  }
  return `${mins}:${String(secs).padStart(2, "0")}`;
}

function formatDurationMs(ms: number | null | undefined): string {
  if (ms === null || ms === undefined || !Number.isFinite(ms)) {
    return "—";
  }
  if (ms < 1000) {
    return `${Math.round(ms)} ms`;
  }
  const sec = ms / 1000;
  if (sec < 60) {
    return `${sec.toFixed(1)} s`;
  }
  return `${Math.floor(sec / 60)}m ${Math.round(sec % 60)}s`;
}

function formatMetric(
  value: number | null | undefined,
  decimals = 1,
  suffix = "",
): string {
  if (value === null || value === undefined || !Number.isFinite(value)) {
    return "—";
  }
  return `${value.toFixed(decimals)}${suffix}`;
}

function formatNps(nps: number): string {
  if (!Number.isFinite(nps) || nps <= 0) {
    return "—";
  }
  if (nps >= 1_000_000) {
    return `${(nps / 1_000_000).toFixed(2)} MN/s`;
  }
  if (nps >= 1_000) {
    return `${(nps / 1_000).toFixed(1)} kN/s`;
  }
  return `${Math.round(nps)} N/s`;
}

function formatWdlLabel(wdl: string): string {
  switch (wdl) {
    case "win":
      return "Win";
    case "cursed_win":
      return "Cursed win (50-move draw)";
    case "draw":
      return "Draw";
    case "blessed_loss":
      return "Blessed loss (50-move draw)";
    case "loss":
      return "Loss";
    default:
      return wdl;
  }
}

function formatDtz(dtz: { plies: number; rounded: boolean } | null): string {
  if (!dtz) {
    return "—";
  }
  return `${dtz.plies >= 0 ? `+${dtz.plies}` : dtz.plies} ply${Math.abs(dtz.plies) === 1 ? "" : "s"}${dtz.rounded ? " (rounded)" : ""}`;
}

function buildStepsFromUci(
  startFen: string,
  movesUci: readonly string[],
): TreeStep[] {
  let chess: Chess;
  try {
    chess = new Chess(startFen);
  } catch {
    return [];
  }
  const steps: TreeStep[] = [];
  for (const raw of movesUci) {
    const uci = raw.trim().toLowerCase();
    if (uci.length < 4) {
      break;
    }
    try {
      const moved = chess.move({
        from: uci.slice(0, 2),
        to: uci.slice(2, 4),
        promotion: uci.slice(4, 5) || undefined,
      });
      steps.push({ fen: chess.fen(), uci, san: moved.san });
    } catch {
      break;
    }
  }
  return steps;
}

function computeGameFenAtPly(detail: GameDetail | null, ply: number): string {
  if (!detail) {
    return STARTING_FEN;
  }
  const startFen = detail.start_fen || STARTING_FEN;
  if (ply <= 0) {
    return startFen;
  }
  const nextMove = detail.moves.find((m) => m.ply === ply + 1);
  if (nextMove?.fen_before) {
    return nextMove.fen_before;
  }
  const chess = (() => {
    try {
      return new Chess(startFen);
    } catch {
      return null;
    }
  })();
  if (!chess) {
    return startFen;
  }
  for (const mv of detail.moves) {
    if (mv.ply > ply) {
      break;
    }
    try {
      chess.move({
        from: mv.uci.slice(0, 2),
        to: mv.uci.slice(2, 4),
        promotion: mv.uci.slice(4, 5) || undefined,
      });
    } catch {
      break;
    }
  }
  return chess.fen();
}

function computeClassCounts(
  analyses: readonly MoveAnalysisEntry[],
  side: "white" | "black",
): Record<MoveClassification, number> {
  const counts: Record<MoveClassification, number> = {
    book: 0,
    forced: 0,
    brilliant: 0,
    great: 0,
    missed_win: 0,
    best: 0,
    excellent: 0,
    good: 0,
    inaccuracy: 0,
    mistake: 0,
    blunder: 0,
  };
  for (const entry of analyses) {
    const isWhite = entry.ply % 2 === 1;
    if ((side === "white") !== isWhite) {
      continue;
    }
    const cls = resolveCanonicalClass(entry);
    if (cls) {
      counts[cls] += 1;
    }
  }
  return counts;
}

function triggerBrowserDownload(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.rel = "noopener";
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function gameLabel(item: GameListItem): string {
  const white = item.white ?? "Unknown";
  const black = item.black ?? "Unknown";
  const date = item.played_date ? ` (${item.played_date})` : "";
  return `${white} vs ${black} [${item.result}]${date}`;
}

function formatMoveTag(ply: number): string {
  if (ply <= 0) {
    return "Start";
  }
  return `${Math.ceil(ply / 2)}${ply % 2 === 1 ? "." : "..."}`;
}

/**
 * Game Review screen (`docs/SPEC.md` Parts 3.6, 3.8 F4/F6/F7, 3.9 A/B/G/I/J/M, 5.8, 8.1, 9).
 * Keeps the original game strictly immutable across three distinct move trees:
 * Original game, Engine line (temporary), and User variation (saved only on request).
 */
export function ReviewScreen({
  gameId: propGameId,
  initialPly,
  onNavigate,
}: ReviewScreenProps = {}) {
  const mountedRef = useRef(true);
  const activeGenRef = useRef<number | null>(null);
  const activePosKeyRef = useRef<string | null>(null);

  // Game list & selection
  const [gameList, setGameList] = useState<GameListItem[]>([]);
  const [listLoading, setListLoading] = useState(true);
  const [listError, setListError] = useState<AppError | null>(null);
  const [selectedGameId, setSelectedGameId] = useState<number | null>(
    propGameId ?? null,
  );

  // Active game detail & analytics
  const [detail, setDetail] = useState<GameDetail | null>(null);
  const [detailLoading, setDetailLoading] = useState(false);
  const [detailError, setDetailError] = useState<AppError | null>(null);
  const [swingDto, setSwingDto] = useState<SwingGraphDto | null>(null);
  const [materialDto, setMaterialDto] = useState<MaterialChartDto | null>(null);
  const [timeTrouble, setTimeTrouble] = useState<TimeTroubleReport | null>(
    null,
  );
  const [repertoires, setRepertoires] = useState<Repertoire[]>([]);
  const [selectedRepId, setSelectedRepId] = useState<number | null>(null);
  const [repComparison, setRepComparison] =
    useState<GameRepertoireComparison | null>(null);

  // Annotations state (kept fresh with backend IPC)
  const [notes, setNotes] = useState<Note[]>([]);
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [tags, setTags] = useState<GameTag[]>([]);
  const [variations, setVariations] = useState<UserVariation[]>([]);

  // Board / navigation / three-tree state
  const [gamePly, setGamePly] = useState<number>(initialPly ?? 0);
  const [treeMode, setTreeMode] = useState<ActiveTreeMode>({ kind: "game" });
  const [orientation, setOrientation] = useState<BoardOrientation>("white");
  const [shapes, setShapes] = useState<DrawShape[]>([]);
  const [activeTab, setActiveTab] = useState<ReviewTab>("moves");

  // Action feedback banners
  const [actionBusy, setActionBusy] = useState<string | null>(null);
  const [actionMessage, setActionMessage] = useState<string | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [reanalyseProfile, setReanalyseProfile] =
    useState<LiveProfileKey>("deep");

  // Live Stockfish & Syzygy state
  const [engineEnabled, setEngineEnabled] = useState(false);
  const [engineSearching, setEngineSearching] = useState(false);
  const [engineName, setEngineName] = useState<string | null>(null);
  const [engineDepth, setEngineDepth] = useState(0);
  const [engineNodes, setEngineNodes] = useState(0);
  const [engineNps, setEngineNps] = useState(0);
  const [engineTbHits, setEngineTbHits] = useState(0);
  const [liveLines, setLiveLines] = useState<PvLine[]>([]);
  const [engineError, setEngineError] = useState<AppError | null>(null);
  const [tbProbe, setTbProbe] = useState<TablebaseProbeOutcome | null>(null);
  const [tbBestMoves, setTbBestMoves] =
    useState<TablebaseBestMovesOutcome | null>(null);

  // Forms inside Notes & Bookmarks tab
  const [noteDraft, setNoteDraft] = useState("");
  const [bookmarkTitleDraft, setBookmarkTitleDraft] = useState("");
  const [tagNameDraft, setTagNameDraft] = useState("");
  const [tagValueDraft, setTagValueDraft] = useState("");
  const [varCommentDraft, setVarCommentDraft] = useState("");
  const [confirmDeleteNoteId, setConfirmDeleteNoteId] = useState<number | null>(
    null,
  );
  const [confirmDeleteVarId, setConfirmDeleteVarId] = useState<number | null>(
    null,
  );
  const [confirmDeleteBmId, setConfirmDeleteBmId] = useState<number | null>(
    null,
  );

  const navigate = useCallback(
    (
      screen: string,
      navDetail?: { gameId?: number; ply?: number; fen?: string },
    ) => {
      onNavigate?.(screen, navDetail);
      window.dispatchEvent(
        new CustomEvent("chesslab:navigate", {
          detail: { screen, ...navDetail },
        }),
      );
    },
    [onNavigate],
  );

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (activeGenRef.current !== null) {
        void engineCancel(activeGenRef.current);
      }
    };
  }, []);

  // Load library game list for the selector, and when opened from the sidebar
  // without an explicit gameId, auto-select the last reviewed or newest game.
  const autoSelectedRef = useRef(false);
  const loadGameList = useCallback(async () => {
    setListLoading(true);
    setListError(null);
    const res = await libraryQueryGames({
      filter: EMPTY_GAME_FILTER,
      sort_by: "played_date",
      sort_dir: "desc",
      page: 1,
      page_size: 100,
    });
    if (!mountedRef.current) {
      return;
    }
    setListLoading(false);
    if (res.ok) {
      setGameList(res.data.items);
      if (
        !autoSelectedRef.current &&
        (propGameId === undefined || propGameId === null) &&
        res.data.items.length > 0
      ) {
        autoSelectedRef.current = true;
        const rememberedId = readLastReviewedGameId();
        const match =
          rememberedId !== null
            ? res.data.items.find((g) => g.id === rememberedId)
            : undefined;
        const fallbackId = match?.id ?? res.data.items[0]?.id ?? null;
        if (fallbackId !== null) {
          setSelectedGameId((prev) => prev ?? fallbackId);
        }
      }
    } else if (res.error.code === "IPC_UNAVAILABLE") {
      setGameList([]);
    } else {
      setListError(res.error);
    }
  }, [propGameId]);

  useEffect(() => {
    void loadGameList();
  }, [loadGameList]);

  // Sync incoming gameId / initialPly props.
  useEffect(() => {
    if (propGameId !== undefined && propGameId !== null) {
      setSelectedGameId(propGameId);
    }
  }, [propGameId]);

  useEffect(() => {
    if (initialPly !== undefined && initialPly !== null) {
      setGamePly(initialPly);
      setTreeMode({ kind: "game" });
    }
  }, [initialPly]);

  // Listen for `chesslab:navigate` custom events targeting Review.
  useEffect(() => {
    const onNavEvent = (event: Event) => {
      const custom = event as CustomEvent<{
        screen?: string;
        gameId?: number;
        ply?: number;
      }>;
      if (custom.detail?.screen !== "review") {
        return;
      }
      if (typeof custom.detail.gameId === "number") {
        setSelectedGameId(custom.detail.gameId);
      }
      if (typeof custom.detail.ply === "number") {
        setGamePly(custom.detail.ply);
        setTreeMode({ kind: "game" });
      }
    };
    window.addEventListener("chesslab:navigate", onNavEvent);
    return () => {
      window.removeEventListener("chesslab:navigate", onNavEvent);
    };
  }, []);

  // Load selected game detail, charts, annotations, time trouble, and repertoires.
  const loadGameData = useCallback(
    async (gameId: number, resetPly?: number) => {
      setDetailLoading(true);
      setDetailError(null);
      setActionError(null);

      const detailRes = await libraryGameDetail(gameId);
      if (!mountedRef.current) {
        return;
      }
      setDetailLoading(false);
      if (!detailRes.ok) {
        setDetail(null);
        setDetailError(detailRes.error);
        return;
      }
      const loaded = detailRes.data;
      writeLastReviewedGameId(loaded.id);
      setDetail(loaded);
      setNotes(loaded.notes);
      setBookmarks(loaded.bookmarks);
      setTags(loaded.tags);
      setVariations(loaded.user_variations);
      setOrientation(loaded.user_color === "black" ? "black" : "white");
      setTreeMode({ kind: "game" });
      setShapes([]);
      if (resetPly !== undefined) {
        setGamePly(Math.max(0, Math.min(loaded.moves.length, resetPly)));
      } else {
        setGamePly((prev) => Math.max(0, Math.min(loaded.moves.length, prev)));
      }

      const ownerColor =
        loaded.user_color === "white" || loaded.user_color === "black"
          ? loaded.user_color
          : null;

      void Promise.all([
        statsSwingGraph(gameId, loaded.current_run_id),
        statsMaterialChart(gameId),
        statsTimeTrouble({ game_id: gameId, filters: null, config: null }),
        ownerColor ? repertoireList(ownerColor) : Promise.resolve(null),
      ]).then(([swingRes, matRes, ttRes, repRes]) => {
        if (!mountedRef.current) {
          return;
        }
        setSwingDto(swingRes.ok ? swingRes.data : null);
        setMaterialDto(matRes.ok ? matRes.data : null);
        setTimeTrouble(ttRes.ok ? ttRes.data : null);
        if (repRes?.ok) {
          setRepertoires(repRes.data);
          const firstRep = repRes.data[0];
          setSelectedRepId(firstRep ? firstRep.id : null);
        } else {
          setRepertoires([]);
          setSelectedRepId(null);
          setRepComparison(null);
        }
      });
    },
    [],
  );

  useEffect(() => {
    if (selectedGameId === null) {
      setDetail(null);
      setSwingDto(null);
      setMaterialDto(null);
      setTimeTrouble(null);
      setRepertoires([]);
      setSelectedRepId(null);
      setRepComparison(null);
      setNotes([]);
      setBookmarks([]);
      setTags([]);
      setVariations([]);
      return;
    }
    void loadGameData(selectedGameId, initialPly ?? 0);
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void loadGameList();
        void loadGameData(selectedGameId);
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [selectedGameId, initialPly, loadGameData, loadGameList]);

  // Run repertoire comparison when repertoire selection changes.
  useEffect(() => {
    if (!detail || selectedRepId === null) {
      setRepComparison(null);
      return;
    }
    let cancelled = false;
    void repertoireCompareGame(detail.id, selectedRepId).then((res) => {
      if (cancelled || !mountedRef.current) {
        return;
      }
      setRepComparison(res.ok ? res.data : null);
    });
    return () => {
      cancelled = true;
    };
  }, [detail, selectedRepId]);

  const analysisByPly = useMemo(() => {
    const map = new Map<number, MoveAnalysisEntry>();
    if (detail) {
      for (const entry of detail.move_analyses) {
        map.set(entry.ply, entry);
      }
    }
    return map;
  }, [detail]);

  const activeFen = useMemo(() => {
    if (treeMode.kind === "game") {
      return computeGameFenAtPly(detail, gamePly);
    }
    if (treeMode.stepIndex <= 0) {
      return treeMode.baseFen;
    }
    return treeMode.steps[treeMode.stepIndex - 1]?.fen ?? treeMode.baseFen;
  }, [detail, gamePly, treeMode]);

  const activeHistoryUci = useMemo(() => {
    if (!detail) {
      return [];
    }
    const basePly = treeMode.kind === "game" ? gamePly : treeMode.fromPly;
    const gameUci = detail.moves
      .filter((m) => m.ply <= basePly)
      .map((m) => m.uci);
    if (treeMode.kind === "game") {
      return gameUci;
    }
    return [
      ...gameUci,
      ...treeMode.steps.slice(0, treeMode.stepIndex).map((s) => s.uci),
    ];
  }, [detail, gamePly, treeMode]);

  const activeLastMove = useMemo<[string, string] | null>(() => {
    if (treeMode.kind === "game") {
      if (gamePly <= 0 || !detail) {
        return null;
      }
      const mv = detail.moves.find((m) => m.ply === gamePly);
      return mv && mv.uci.length >= 4
        ? [mv.uci.slice(0, 2), mv.uci.slice(2, 4)]
        : null;
    }
    if (treeMode.stepIndex <= 0) {
      return null;
    }
    const step = treeMode.steps[treeMode.stepIndex - 1];
    return step && step.uci.length >= 4
      ? [step.uci.slice(0, 2), step.uci.slice(2, 4)]
      : null;
  }, [detail, gamePly, treeMode]);

  const selectedMove: GameMoveEntry | null = useMemo(() => {
    if (!detail || gamePly <= 0) {
      return null;
    }
    return detail.moves.find((m) => m.ply === gamePly) ?? null;
  }, [detail, gamePly]);

  const selectedAnalysis: MoveAnalysisEntry | undefined = useMemo(
    () => (gamePly > 0 ? analysisByPly.get(gamePly) : undefined),
    [analysisByPly, gamePly],
  );

  const selectedAlternatives = useMemo(
    () =>
      parseJsonSafe<ParsedAlternatives>(selectedAnalysis?.alternatives_json),
    [selectedAnalysis],
  );

  const selectedExplanation = useMemo(
    () => parseJsonSafe<ParsedExplanation>(selectedAnalysis?.explanation_json),
    [selectedAnalysis],
  );

  const selectedMotifs = useMemo(() => {
    if (!detail || gamePly <= 0) {
      return [];
    }
    return detail.motifs.filter((m) => m.ply === gamePly);
  }, [detail, gamePly]);

  // Syzygy probe for active position.
  useEffect(() => {
    if (!detail) {
      setTbProbe(null);
      setTbBestMoves(null);
      return;
    }
    let cancelled = false;
    void Promise.all([
      tablebaseProbe(activeFen),
      tablebaseBestMoves(activeFen),
    ]).then(([probeRes, bestRes]) => {
      if (cancelled || !mountedRef.current) {
        return;
      }
      setTbProbe(probeRes.ok ? probeRes.data : null);
      setTbBestMoves(bestRes.ok ? bestRes.data : null);
    });
    return () => {
      cancelled = true;
    };
  }, [activeFen, detail]);

  // Subscribe to Stockfish engine updates with generation/position_key guard.
  useEffect(() => {
    let unlisten: (() => void) | null = null;
    void listenEngineUpdate((event: EngineUpdateEvent) => {
      if (!mountedRef.current) {
        return;
      }
      if (event.kind === "search_progress") {
        if (
          activeGenRef.current !== null &&
          event.generation !== activeGenRef.current
        ) {
          return;
        }
        if (
          activePosKeyRef.current !== null &&
          event.position_key !== activePosKeyRef.current
        ) {
          return;
        }
        setEngineSearching(true);
        setEngineDepth(event.depth);
        setEngineNodes(event.nodes);
        setEngineNps(event.nps);
        setLiveLines(event.lines);
      } else if (event.kind === "search_completed") {
        if (
          activeGenRef.current !== null &&
          event.generation !== activeGenRef.current
        ) {
          return;
        }
        setEngineSearching(false);
        setEngineName(event.result.engine_name);
        setEngineDepth(event.result.depth);
        setEngineNodes(event.result.nodes);
        setEngineNps(event.result.nps);
        setEngineTbHits(event.result.tbhits);
        setLiveLines(event.result.lines);
      } else if (event.kind === "search_cancelled") {
        if (
          activeGenRef.current !== null &&
          event.generation !== activeGenRef.current
        ) {
          return;
        }
        setEngineSearching(false);
      } else if (event.kind === "warning") {
        setEngineError({
          code: "ENGINE_PROTOCOL_FAULT",
          message: event.message,
          detail: null,
          recovery: "Retry live analysis or inspect Engine settings.",
        });
      } else if (event.kind === "queue_halted") {
        setEngineSearching(false);
        setEngineError(event.error);
      }
    }).then((fn) => {
      if (!mountedRef.current) {
        fn?.();
      } else {
        unlisten = fn;
      }
    });

    return () => {
      unlisten?.();
    };
  }, []);

  // Live Stockfish search trigger.
  useEffect(() => {
    if (!engineEnabled || !detail) {
      const prevGen = activeGenRef.current;
      activeGenRef.current = null;
      activePosKeyRef.current = null;
      setEngineSearching(false);
      if (prevGen !== null) {
        void engineCancel(prevGen);
      }
      return;
    }

    let cancelled = false;
    setEngineError(null);
    setEngineSearching(true);
    setLiveLines([]);
    setEngineDepth(0);
    setEngineNodes(0);
    setEngineNps(0);
    setEngineTbHits(0);

    if (activeGenRef.current !== null) {
      void engineCancel(activeGenRef.current);
      activeGenRef.current = null;
    }

    const profile = PROFILE_OPTIONS.find((p) => p.key === reanalyseProfile)
      ?.profile ?? {
      profile: "deep",
    };

    void engineAnalyzePosition({
      start_fen: detail.start_fen === STARTING_FEN ? null : detail.start_fen,
      history_uci: activeHistoryUci,
      searchmoves: [],
      profile,
      priority: "interactive",
      game_key: `review-${detail.id}`,
      force_new_game: false,
      timeout_ms: null,
    }).then((res) => {
      if (cancelled || !mountedRef.current) {
        return;
      }
      if (res.ok) {
        activeGenRef.current = res.data.generation;
        activePosKeyRef.current = res.data.position_key;
        setEngineSearching(false);
        setEngineName(res.data.engine_name);
        setEngineDepth(res.data.depth);
        setEngineNodes(res.data.nodes);
        setEngineNps(res.data.nps);
        setEngineTbHits(res.data.tbhits);
        setLiveLines(res.data.lines);
      } else {
        setEngineSearching(false);
        setEngineError(res.error);
      }
    });

    return () => {
      cancelled = true;
    };
  }, [activeHistoryUci, detail, engineEnabled, reanalyseProfile]);

  const handleReturnToGame = useCallback(() => {
    setTreeMode({ kind: "game" });
  }, []);

  const handleJumpToGamePly = useCallback(
    (ply: number) => {
      if (!detail) {
        return;
      }
      setGamePly(Math.max(0, Math.min(detail.moves.length, ply)));
      setTreeMode({ kind: "game" });
    },
    [detail],
  );

  const handleStepFirst = useCallback(() => {
    if (treeMode.kind === "game") {
      setGamePly(0);
    } else {
      setTreeMode({ ...treeMode, stepIndex: 0 });
    }
  }, [treeMode]);

  const handleStepPrev = useCallback(() => {
    if (treeMode.kind === "game") {
      setGamePly((p) => Math.max(0, p - 1));
    } else if (treeMode.stepIndex > 0) {
      setTreeMode({ ...treeMode, stepIndex: treeMode.stepIndex - 1 });
    } else {
      setTreeMode({ kind: "game" });
    }
  }, [treeMode]);

  const handleStepNext = useCallback(() => {
    if (!detail) {
      return;
    }
    if (treeMode.kind === "game") {
      setGamePly((p) => Math.min(detail.moves.length, p + 1));
    } else {
      setTreeMode({
        ...treeMode,
        stepIndex: Math.min(treeMode.steps.length, treeMode.stepIndex + 1),
      });
    }
  }, [detail, treeMode]);

  const handleStepLast = useCallback(() => {
    if (!detail) {
      return;
    }
    if (treeMode.kind === "game") {
      setGamePly(detail.moves.length);
    } else {
      setTreeMode({ ...treeMode, stepIndex: treeMode.steps.length });
    }
  }, [detail, treeMode]);

  // Exploring moves on the board creates a temporary User variation — NEVER modifies original game!
  const handleBoardMove = useCallback(
    (move: BoardMoveEvent) => {
      if (!detail) {
        return;
      }
      if (treeMode.kind === "game") {
        const baseFen = computeGameFenAtPly(detail, gamePly);
        setTreeMode({
          kind: "variation",
          fromPly: gamePly,
          baseFen,
          steps: [{ fen: move.fen, uci: move.uci, san: move.san }],
          stepIndex: 1,
          savedId: null,
          origin: "user",
          comment: "",
        });
        return;
      }
      if (treeMode.kind === "engine") {
        const nextSteps = [
          ...treeMode.steps.slice(0, treeMode.stepIndex),
          { fen: move.fen, uci: move.uci, san: move.san },
        ];
        setTreeMode({
          kind: "variation",
          fromPly: treeMode.fromPly,
          baseFen: treeMode.baseFen,
          steps: nextSteps,
          stepIndex: nextSteps.length,
          savedId: null,
          origin: "user",
          comment: "",
        });
        return;
      }
      const nextSteps = [
        ...treeMode.steps.slice(0, treeMode.stepIndex),
        { fen: move.fen, uci: move.uci, san: move.san },
      ];
      setTreeMode({
        ...treeMode,
        steps: nextSteps,
        stepIndex: nextSteps.length,
        savedId: null,
      });
    },
    [detail, gamePly, treeMode],
  );

  const handleEnterEngineLine = useCallback(
    (
      line: PvLine,
      sourceLabel: string,
      baseFen: string,
      fromPly: number,
      initialStepIndex = 1,
    ) => {
      if (!detail || line.pv_uci.length === 0) {
        return;
      }
      const steps = buildStepsFromUci(baseFen, line.pv_uci);
      if (steps.length === 0) {
        return;
      }
      setTreeMode({
        kind: "engine",
        fromPly,
        baseFen,
        steps,
        stepIndex: Math.min(steps.length, Math.max(1, initialStepIndex)),
        scoreWhite: line.score_white,
        sourceLabel,
      });
    },
    [detail],
  );

  const handleLoadSavedVariation = useCallback(
    (variation: UserVariation) => {
      if (!detail) {
        return;
      }
      const baseFen = computeGameFenAtPly(detail, variation.from_ply);
      const steps = buildStepsFromUci(baseFen, variation.moves_uci);
      setGamePly(variation.from_ply);
      setTreeMode({
        kind: "variation",
        fromPly: variation.from_ply,
        baseFen,
        steps,
        stepIndex: steps.length > 0 ? 1 : 0,
        savedId: variation.id,
        origin: variation.origin,
        comment: variation.comment ?? "",
      });
    },
    [detail],
  );

  const handleSaveCurrentVariation = useCallback(
    async (origin: "user" | "engine") => {
      if (!detail || treeMode.kind === "game" || treeMode.steps.length === 0) {
        return;
      }
      setActionBusy("variation");
      setActionMessage(null);
      setActionError(null);
      const comment =
        treeMode.kind === "variation"
          ? treeMode.comment.trim() || varCommentDraft.trim() || null
          : varCommentDraft.trim() || null;
      const res = await variationsSave({
        id: treeMode.kind === "variation" ? treeMode.savedId : null,
        game_id: detail.id,
        from_ply: treeMode.fromPly,
        moves_uci: treeMode.steps.map((s) => s.uci),
        comment,
        origin,
      });
      if (!mountedRef.current) {
        return;
      }
      setActionBusy(null);
      if (res.ok) {
        setActionMessage(
          "Variation saved separately (original game untouched).",
        );
        setVarCommentDraft("");
        const refreshed = await variationsList(detail.id);
        if (refreshed.ok && mountedRef.current) {
          setVariations(refreshed.data);
        }
        setTreeMode({
          kind: "variation",
          fromPly: treeMode.fromPly,
          baseFen: treeMode.baseFen,
          steps: treeMode.steps,
          stepIndex: treeMode.stepIndex,
          savedId: res.data.id,
          origin: res.data.origin,
          comment: res.data.comment ?? "",
        });
      } else {
        setActionError(res.error);
      }
    },
    [detail, treeMode, varCommentDraft],
  );

  // Keyboard shortcuts (`ArrowLeft`, `ArrowRight`, `Home`, `End`, `f`, `e`, `Escape`).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.isComposing || isEditableTarget(event.target)) {
        return;
      }
      if (event.key === "Escape") {
        if (treeMode.kind !== "game") {
          event.preventDefault();
          handleReturnToGame();
        }
        return;
      }
      if (event.ctrlKey || event.altKey || event.metaKey) {
        return;
      }
      switch (event.key) {
        case "ArrowLeft":
          event.preventDefault();
          handleStepPrev();
          break;
        case "ArrowRight":
          event.preventDefault();
          handleStepNext();
          break;
        case "Home":
          event.preventDefault();
          handleStepFirst();
          break;
        case "End":
          event.preventDefault();
          handleStepLast();
          break;
        default: {
          const lower = event.key.toLowerCase();
          if (lower === "f") {
            event.preventDefault();
            setOrientation((o) => (o === "white" ? "black" : "white"));
          } else if (lower === "e") {
            event.preventDefault();
            setEngineEnabled((prev) => !prev);
          }
          break;
        }
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [
    handleReturnToGame,
    handleStepFirst,
    handleStepLast,
    handleStepNext,
    handleStepPrev,
    treeMode.kind,
  ]);

  // Top-bar actions
  const handleReanalyse = useCallback(async () => {
    if (!detail) {
      return;
    }
    setActionBusy("reanalyse");
    setActionMessage(null);
    setActionError(null);
    const profile = PROFILE_OPTIONS.find((p) => p.key === reanalyseProfile)
      ?.profile ?? {
      profile: "deep",
    };
    const res = await analysisEnqueue(detail.id, profile);
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(null);
    if (res.ok) {
      setActionMessage(
        `Queued game #${detail.id} for ${reanalyseProfile} analysis (job #${res.data.id}).`,
      );
    } else {
      setActionError(res.error);
    }
  }, [detail, reanalyseProfile]);

  const handleReclassify = useCallback(async () => {
    if (!detail?.current_run) {
      return;
    }
    setActionBusy("reclassify");
    setActionMessage(null);
    setActionError(null);
    const res = await analysisReclassifyRun(detail.current_run.id);
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(null);
    if (res.ok) {
      setActionMessage(
        `Reclassified ${res.data.moves_reclassified} moves (classifier v${res.data.classifier_version}).`,
      );
      await loadGameData(detail.id);
    } else {
      setActionError(res.error);
    }
  }, [detail, loadGameData]);

  const handleExportPdf = useCallback(async () => {
    if (!detail) {
      return;
    }
    setActionBusy("pdf");
    setActionMessage(null);
    setActionError(null);
    try {
      const whiteCounts = computeClassCounts(detail.move_analyses, "white");
      const blackCounts = computeClassCounts(detail.move_analyses, "black");
      const pdfMoves: PdfAnnotatedMove[] = detail.moves.map((mv) => {
        const ma = analysisByPly.get(mv.ply);
        const parsedExp = parseJsonSafe<ParsedExplanation>(
          ma?.explanation_json,
        );
        const exp: PdfExplanation | null = parsedExp
          ? {
              played: parsedExp.played,
              recommended: parsedExp.recommended,
              why_weaker: parsedExp.why_weaker,
              opponent_line_san: parsedExp.opponent_line_san,
              missed_idea: parsedExp.missed_idea,
              position_change: parsedExp.position_change,
              lesson: parsedExp.lesson,
              used_fallback: parsedExp.used_fallback,
              confirmed_tags: parsedExp.confirmed_tags,
            }
          : null;
        return {
          ply: mv.ply,
          san: mv.san,
          best_uci: ma?.best_uci ?? null,
          before_cp_white: ma?.before_cp_white ?? null,
          before_mate_white: ma?.before_mate_white ?? null,
          after_cp_white: ma?.after_cp_white ?? null,
          after_mate_white: ma?.after_mate_white ?? null,
          loss: ma?.loss ?? null,
          cpl: ma?.cpl ?? null,
          move_accuracy: ma?.move_accuracy ?? null,
          classification: resolveCanonicalClass(ma),
          phase: ma?.phase ?? null,
          is_critical: ma?.is_critical ?? false,
          tags: parseTagsJson(ma?.tags_json),
          explanation: exp,
          comment: mv.comment ?? null,
        };
      });

      const reportInput: GameReportInput = {
        game: {
          white: detail.white,
          black: detail.black,
          white_elo: detail.white_elo,
          black_elo: detail.black_elo,
          played_date: detail.played_date,
          utc_time: detail.utc_time,
          result: detail.result,
          termination: detail.termination,
          time_control: detail.time_control,
          eco: detail.eco,
          opening_name: detail.opening_name,
          platform: detail.platform,
          user_color:
            detail.user_color === "white" || detail.user_color === "black"
              ? detail.user_color
              : null,
          ply_count: detail.ply_count,
        },
        analysis: detail.current_run
          ? {
              profile: detail.current_run.profile,
              engine_name: detail.current_run.engine_name,
              classifier_version: detail.current_run.classifier_version,
              status: detail.current_run.status,
              started_at: detail.current_run.started_at,
              finished_at: detail.current_run.finished_at,
            }
          : null,
        white_summary: detail.current_run
          ? {
              accuracy: detail.current_run.white_accuracy,
              acpl: detail.current_run.white_acpl,
              class_counts: whiteCounts as Partial<PdfClassCounts>,
            }
          : null,
        black_summary: detail.current_run
          ? {
              accuracy: detail.current_run.black_accuracy,
              acpl: detail.current_run.black_acpl,
              class_counts: blackCounts as Partial<PdfClassCounts>,
            }
          : null,
        moves: pdfMoves,
        notes: detail.notes.map((n) => ({
          ply: n.ply,
          body: n.body,
          created_at: n.created_at,
        })),
        repertoire_deviation: repComparison
          ? {
              repertoire_name:
                repertoires.find((r) => r.id === repComparison.repertoire_id)
                  ?.name ?? null,
              owner_color: repComparison.owner_color,
              matched_plies: repComparison.matched_plies,
              first_deviation_ply: repComparison.first_deviation_ply,
              deviated_by: repComparison.deviated_by,
              played_san: repComparison.played_san,
              played_uci: repComparison.played_uci,
              expected_preferred_san:
                repComparison.expected_preferred_moves.map((m) => m.san),
            }
          : null,
        generated_at: new Date().toISOString(),
      };

      const bytes = await renderGameReportPdf(reportInput);
      const copy = new Uint8Array(bytes.byteLength);
      copy.set(bytes);
      const blob = new Blob([copy], { type: "application/pdf" });
      const filename = `chesslab-game-${detail.id}.pdf`;
      triggerBrowserDownload(blob, filename);
      if (mountedRef.current) {
        setActionMessage(
          `Exported ${filename} (${Math.round(bytes.byteLength / 1024)} KB) offline.`,
        );
      }
    } catch (err) {
      if (mountedRef.current) {
        setActionError({
          code: "INTERNAL",
          message:
            err instanceof Error
              ? err.message
              : "Failed to generate PDF report.",
          detail: null,
          recovery: "Retry exporting the PDF report.",
        });
      }
    } finally {
      if (mountedRef.current) {
        setActionBusy(null);
      }
    }
  }, [analysisByPly, detail, repComparison, repertoires]);

  const handleExportPgn = useCallback(async () => {
    if (!detail) {
      return;
    }
    setActionBusy("pgn");
    setActionMessage(null);
    setActionError(null);
    const res = await pgnExportCollection({
      gameIds: [detail.id],
      mode: detail.current_run ? "annotated" : "original",
    });
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(null);
    if (res.ok) {
      const filename = `chesslab-game-${detail.id}.pgn`;
      triggerBrowserDownload(
        new Blob([res.data.pgn], { type: "application/x-chess-pgn" }),
        filename,
      );
      setActionMessage(`Exported ${filename}.`);
    } else {
      setActionError(res.error);
    }
  }, [detail]);

  const handleCopyFen = useCallback(async () => {
    try {
      await navigator.clipboard?.writeText(activeFen);
      setActionMessage("FEN copied to clipboard.");
    } catch {
      setActionMessage("Clipboard unavailable for copying FEN.");
    }
  }, [activeFen]);

  const handleCopyPgn = useCallback(async () => {
    if (!detail) {
      return;
    }
    try {
      await navigator.clipboard?.writeText(detail.original_pgn);
      setActionMessage("Original PGN copied to clipboard.");
    } catch {
      setActionMessage("Clipboard unavailable for copying PGN.");
    }
  }, [detail]);

  // Notes, bookmarks, tags, variations CRUD
  const handleAddNote = useCallback(async () => {
    if (!detail || !noteDraft.trim()) {
      return;
    }
    setActionBusy("note");
    const res = await notesSave({
      id: null,
      game_id: detail.id,
      ply: gamePly,
      fen: activeFen,
      body: noteDraft.trim(),
    });
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(null);
    if (res.ok) {
      setNoteDraft("");
      const refreshed = await notesList(detail.id);
      if (refreshed.ok && mountedRef.current) {
        setNotes(refreshed.data);
      } else {
        setNotes((prev) => [...prev, res.data]);
      }
      setActionMessage("Note saved.");
    } else {
      setActionError(res.error);
    }
  }, [activeFen, detail, gamePly, noteDraft]);

  const handleDeleteNote = useCallback(
    async (id: number) => {
      if (!detail) {
        return;
      }
      const res = await notesDelete(id);
      if (!mountedRef.current) {
        return;
      }
      setConfirmDeleteNoteId(null);
      if (res.ok) {
        setNotes((prev) => prev.filter((n) => n.id !== id));
      } else {
        setActionError(res.error);
      }
    },
    [detail],
  );

  const handleAddBookmark = useCallback(async () => {
    if (!detail) {
      return;
    }
    setActionBusy("bookmark");
    const res = await bookmarksSave({
      id: null,
      game_id: detail.id,
      ply: gamePly,
      fen: activeFen,
      title: bookmarkTitleDraft.trim() || `Ply ${gamePly}`,
    });
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(null);
    if (res.ok) {
      setBookmarkTitleDraft("");
      const refreshed = await bookmarksList(detail.id);
      if (refreshed.ok && mountedRef.current) {
        setBookmarks(refreshed.data);
      } else {
        setBookmarks((prev) => [...prev, res.data]);
      }
      setActionMessage("Bookmark saved.");
    } else {
      setActionError(res.error);
    }
  }, [activeFen, bookmarkTitleDraft, detail, gamePly]);

  const handleDeleteBookmark = useCallback(async (id: number) => {
    const res = await bookmarksDelete(id);
    if (!mountedRef.current) {
      return;
    }
    setConfirmDeleteBmId(null);
    if (res.ok) {
      setBookmarks((prev) => prev.filter((b) => b.id !== id));
    } else {
      setActionError(res.error);
    }
  }, []);

  const handleAddTag = useCallback(async () => {
    if (!detail || !tagNameDraft.trim() || !tagValueDraft.trim()) {
      return;
    }
    const res = await tagsSet(
      detail.id,
      tagNameDraft.trim(),
      tagValueDraft.trim(),
    );
    if (!mountedRef.current) {
      return;
    }
    if (res.ok) {
      setTagNameDraft("");
      setTagValueDraft("");
      const refreshed = await tagsList(detail.id);
      if (refreshed.ok && mountedRef.current) {
        setTags(refreshed.data);
      }
    } else {
      setActionError(res.error);
    }
  }, [detail, tagNameDraft, tagValueDraft]);

  const handleDeleteTag = useCallback(
    async (name: string) => {
      if (!detail) {
        return;
      }
      const res = await tagsDelete(detail.id, name);
      if (!mountedRef.current) {
        return;
      }
      if (res.ok) {
        setTags((prev) => prev.filter((t) => t.name !== name));
      } else {
        setActionError(res.error);
      }
    },
    [detail],
  );

  const handleDeleteVariation = useCallback(
    async (id: number) => {
      const res = await variationsDelete(id);
      if (!mountedRef.current) {
        return;
      }
      setConfirmDeleteVarId(null);
      if (res.ok) {
        setVariations((prev) => prev.filter((v) => v.id !== id));
        if (treeMode.kind === "variation" && treeMode.savedId === id) {
          setTreeMode({ kind: "game" });
        }
      } else {
        setActionError(res.error);
      }
    },
    [treeMode],
  );

  // Derived visual data
  const evalInput = useMemo(() => {
    if (treeMode.kind === "engine" && treeMode.scoreWhite) {
      return scoreToEval(treeMode.scoreWhite);
    }
    if (engineEnabled && liveLines[0]) {
      return scoreToEval(liveLines[0].score_white);
    }
    if (selectedAnalysis) {
      return {
        cpWhite: selectedAnalysis.after_cp_white,
        mateWhite: selectedAnalysis.after_mate_white,
      };
    }
    return { cpWhite: null, mateWhite: null };
  }, [engineEnabled, liveLines, selectedAnalysis, treeMode]);

  const bestMoveArrow = useMemo(() => {
    if (treeMode.kind === "engine") {
      return treeMode.steps[treeMode.stepIndex]?.uci ?? null;
    }
    if (engineEnabled && liveLines[0]?.pv_uci[0]) {
      return liveLines[0].pv_uci[0];
    }
    return selectedAnalysis?.best_uci ?? null;
  }, [engineEnabled, liveLines, selectedAnalysis, treeMode]);

  const playedMoveArrow = useMemo(() => {
    if (treeMode.kind !== "game" || !selectedMove) {
      return null;
    }
    return selectedMove.uci;
  }, [selectedMove, treeMode.kind]);

  const ownerClassCounts = useMemo(() => {
    if (!detail) {
      return null;
    }
    const side: "white" | "black" =
      detail.user_color === "black" ? "black" : "white";
    return {
      side,
      counts: computeClassCounts(detail.move_analyses, side),
    };
  }, [detail]);

  const swingChartPoints: ChartSwingPoint[] = useMemo(() => {
    if (!swingDto) {
      return [];
    }
    return swingDto.points.map((pt) => ({
      ply: pt.ply,
      san: pt.san,
      whiteWinChance: pt.win_chance_white,
      cpWhite: pt.cp_white,
      mateWhite: pt.mate_white,
      classification: parseClassificationString(pt.classification),
      isCritical: pt.is_critical,
    }));
  }, [swingDto]);

  const materialChartPoints: ChartMaterialPoint[] = useMemo(() => {
    if (!materialDto) {
      return [];
    }
    return materialDto.points.map((pt) => ({
      ply: pt.ply,
      san: pt.san,
      balance: pt.balance,
      whiteMaterial: pt.material_white,
      blackMaterial: pt.material_black,
    }));
  }, [materialDto]);

  const movePairs = useMemo(() => {
    if (!detail) {
      return [];
    }
    const pairs: Array<{
      moveNumber: number;
      white?: GameMoveEntry;
      black?: GameMoveEntry;
    }> = [];
    for (const mv of detail.moves) {
      const moveNumber = Math.ceil(mv.ply / 2);
      let row = pairs.find((p) => p.moveNumber === moveNumber);
      if (!row) {
        row = { moveNumber };
        pairs.push(row);
      }
      if (mv.ply % 2 === 1) {
        row.white = mv;
      } else {
        row.black = mv;
      }
    }
    return pairs;
  }, [detail]);

  const isPartialAnalysis = Boolean(
    detail &&
      (detail.analysis_status === "partial" ||
        detail.current_run?.status === "partial" ||
        swingDto?.is_partial ||
        swingDto?.has_gaps),
  );

  const tbIsExact = tbProbe?.status === "found";

  return (
    <div className="screen" data-testid="review-screen">
      {/* Top header & game selector */}
      <header className="screen-header">
        <div style={{ minWidth: 0 }}>
          <h1 className="screen-title">Review</h1>
          <p className="screen-subtitle">
            Move-by-move game review with ChessLab open-method accuracy,
            classifications, seven-part explanations, swing graph, and three
            isolated move trees.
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
          <select
            aria-label="Select game"
            value={selectedGameId ?? ""}
            onChange={(e) => {
              const val = e.target.value;
              setSelectedGameId(val ? Number(val) : null);
              setGamePly(0);
              setTreeMode({ kind: "game" });
            }}
            style={{
              maxWidth: "320px",
              padding: "6px 10px",
              borderRadius: "var(--radius-sm)",
              border: "1px solid var(--border-strong)",
              backgroundColor: "var(--bg-code)",
              color: "var(--text-primary)",
              fontSize: "12px",
            }}
          >
            <option value="">
              {listLoading
                ? "Loading games…"
                : gameList.length === 0
                  ? "No games in library"
                  : "Choose a game…"}
            </option>
            {gameList.map((item) => (
              <option key={item.id} value={item.id}>
                {gameLabel(item)}
              </option>
            ))}
          </select>
          {isPartialAnalysis && (
            <span
              className="phase-badge"
              data-testid="review-partial-badge"
              style={{
                borderColor: "var(--status-warn-border)",
                backgroundColor: "var(--status-warn-soft)",
                color: "var(--status-warn)",
              }}
            >
              Partial analysis
            </span>
          )}
        </div>
      </header>

      {listError && (
        <ScreenStateView
          kind="error"
          title="Could not load game library"
          message={listError.message}
          error={listError}
          action={
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void loadGameList()}
            >
              Retry
            </button>
          }
        />
      )}

      {actionMessage && (
        <output className="inline-banner" style={{ margin: 0 }}>
          <span>{actionMessage}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setActionMessage(null)}
          >
            Dismiss
          </button>
        </output>
      )}

      {actionError && (
        <ScreenStateView
          kind="error"
          title="Action failed"
          message={actionError.message}
          error={actionError}
        />
      )}

      {detailLoading ? (
        <ScreenStateView
          kind="loading"
          title="Loading game"
          message="Reading stored moves, analysis run, charts, and annotations."
        />
      ) : detailError ? (
        <ScreenStateView
          kind="error"
          title="Failed to load game"
          message={detailError.message}
          error={detailError}
          action={
            selectedGameId !== null && (
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => void loadGameData(selectedGameId)}
              >
                Retry
              </button>
            )
          }
        />
      ) : !detail ? (
        <ScreenStateView
          kind="empty"
          title="No game selected for review"
          message="Choose a game from the selector above, open your Library, or import a PGN to start move-by-move review. No sample games or fabricated evaluations are displayed."
          action={
            <>
              <button
                type="button"
                className="btn btn-primary btn-compact"
                onClick={() => navigate("library")}
              >
                Open Library
              </button>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => navigate("import")}
              >
                Import PGN
              </button>
            </>
          }
        />
      ) : (
        <>
          {/* Summary / metadata / actions bar */}
          <section className="card" aria-label="Game summary and actions">
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                justifyContent: "space-between",
                gap: "12px",
                alignItems: "flex-start",
              }}
            >
              <div>
                <div
                  style={{
                    fontSize: "16px",
                    fontWeight: 700,
                    color: "var(--text-primary)",
                  }}
                >
                  {detail.white ?? "Unknown"}
                  {detail.white_elo ? ` (${detail.white_elo})` : ""} vs{" "}
                  {detail.black ?? "Unknown"}
                  {detail.black_elo ? ` (${detail.black_elo})` : ""} ·{" "}
                  <span className="mono">{detail.result}</span>
                </div>
                <div
                  style={{
                    fontSize: "12px",
                    color: "var(--text-secondary)",
                    marginTop: "4px",
                  }}
                >
                  {[
                    detail.played_date,
                    detail.time_control,
                    detail.eco
                      ? `${detail.eco} ${detail.opening_name ?? ""}`.trim()
                      : detail.opening_name,
                    detail.platform,
                    detail.user_color
                      ? `You played ${detail.user_color}`
                      : "Owner color unknown",
                  ]
                    .filter(Boolean)
                    .join(" · ")}
                </div>
              </div>

              {/* Action buttons */}
              <div
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  gap: "6px",
                  alignItems: "center",
                }}
              >
                <select
                  aria-label="Analysis profile"
                  value={reanalyseProfile}
                  onChange={(e) =>
                    setReanalyseProfile(e.target.value as LiveProfileKey)
                  }
                  style={{
                    padding: "4px 8px",
                    borderRadius: "var(--radius-sm)",
                    border: "1px solid var(--border-strong)",
                    backgroundColor: "var(--bg-code)",
                    color: "var(--text-primary)",
                    fontSize: "12px",
                  }}
                >
                  {PROFILE_OPTIONS.map((opt) => (
                    <option key={opt.key} value={opt.key}>
                      {opt.label}
                    </option>
                  ))}
                </select>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={actionBusy !== null}
                  onClick={() => void handleReanalyse()}
                >
                  {actionBusy === "reanalyse" ? "Queueing…" : "Re-analyse"}
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={!detail.current_run || actionBusy !== null}
                  title={
                    detail.current_run
                      ? "Reclassify existing engine evaluations without re-running Stockfish"
                      : "Analyse this game first before reclassifying"
                  }
                  onClick={() => void handleReclassify()}
                >
                  {actionBusy === "reclassify"
                    ? "Reclassifying…"
                    : "Reclassify"}
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={actionBusy !== null}
                  onClick={() => void handleExportPdf()}
                >
                  {actionBusy === "pdf" ? "Rendering…" : "Export PDF"}
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={actionBusy !== null}
                  onClick={() => void handleExportPgn()}
                >
                  Export PGN
                </button>
              </div>
            </div>

            {/* White & Black Accuracy + ACPL */}
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "16px",
                marginTop: "12px",
                paddingTop: "12px",
                borderTop: "1px solid var(--border-subtle)",
                fontSize: "13px",
              }}
            >
              <div>
                <span style={{ color: "var(--text-muted)", fontSize: "11px" }}>
                  White ChessLab accuracy / ACPL
                </span>
                <div className="mono" style={{ fontWeight: 700 }}>
                  {formatMetric(detail.current_run?.white_accuracy, 1, "%")} ·{" "}
                  {formatMetric(detail.current_run?.white_acpl, 1, " cp")}
                </div>
              </div>
              <div>
                <span style={{ color: "var(--text-muted)", fontSize: "11px" }}>
                  Black ChessLab accuracy / ACPL
                </span>
                <div className="mono" style={{ fontWeight: 700 }}>
                  {formatMetric(detail.current_run?.black_accuracy, 1, "%")} ·{" "}
                  {formatMetric(detail.current_run?.black_acpl, 1, " cp")}
                </div>
              </div>
              <div style={{ fontSize: "11px", color: "var(--text-muted)" }}>
                ChessLab accuracy and classification are open methods and differ
                from Chess.com.
              </div>
            </div>

            {/* Class count badges */}
            {ownerClassCounts && detail.move_analyses.length > 0 && (
              <section
                aria-label={`${ownerClassCounts.side} move classification counts`}
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  gap: "6px",
                  marginTop: "10px",
                  alignItems: "center",
                }}
              >
                <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
                  Counts ({ownerClassCounts.side}):
                </span>
                {CLASS_BADGE_ORDER.map((cls) => {
                  const count = ownerClassCounts.counts[cls];
                  if (count <= 0) {
                    return null;
                  }
                  return (
                    <span
                      key={cls}
                      style={{
                        display: "inline-flex",
                        alignItems: "center",
                        gap: "4px",
                      }}
                    >
                      <ClassificationBadge
                        classification={cls}
                        size="sm"
                        showTags={false}
                      />
                      <span
                        className="mono"
                        style={{
                          fontSize: "11px",
                          fontWeight: 700,
                          color: "var(--text-primary)",
                        }}
                      >
                        {count}
                      </span>
                    </span>
                  );
                })}
              </section>
            )}
          </section>

          {/* Three visually distinct move trees status strip + always-visible Return to game */}
          <section
            aria-label="Active move tree indicator"
            style={{
              display: "flex",
              flexWrap: "wrap",
              alignItems: "center",
              justifyContent: "space-between",
              gap: "10px",
              padding: "10px 14px",
              borderRadius: "var(--radius-sm)",
              border:
                treeMode.kind === "game"
                  ? "1px solid var(--border-strong)"
                  : treeMode.kind === "engine"
                    ? "1px dashed var(--status-info-border)"
                    : "1px solid var(--status-warn-border)",
              backgroundColor:
                treeMode.kind === "game"
                  ? "var(--bg-surface)"
                  : treeMode.kind === "engine"
                    ? "var(--status-info-soft)"
                    : "var(--status-warn-soft)",
              fontSize: "12px",
            }}
          >
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                gap: "10px",
                alignItems: "center",
              }}
            >
              <span
                className="state-tag"
                data-testid="active-tree-badge"
                style={
                  treeMode.kind === "engine"
                    ? {
                        borderColor: "var(--status-info-border)",
                        color: "var(--status-info)",
                      }
                    : treeMode.kind === "variation"
                      ? {
                          borderColor: "var(--status-warn-border)",
                          color: "var(--status-warn)",
                        }
                      : undefined
                }
              >
                {treeMode.kind === "game"
                  ? "Original game (immutable)"
                  : treeMode.kind === "engine"
                    ? "Engine line (temporary)"
                    : treeMode.savedId !== null
                      ? `User variation #${treeMode.savedId} (saved)`
                      : "User variation (unsaved)"}
              </span>

              {treeMode.kind === "engine" && (
                <span className="mono">
                  From {formatMoveTag(treeMode.fromPly)} ({treeMode.sourceLabel}
                  ):{" "}
                  {treeMode.steps.map((s, idx) => (
                    <button
                      key={`eng-${s.uci}-${s.fen}`}
                      type="button"
                      className="btn btn-compact mono"
                      style={{
                        marginLeft: "4px",
                        padding: "1px 5px",
                        borderColor:
                          treeMode.stepIndex === idx + 1
                            ? "var(--status-info-border)"
                            : undefined,
                      }}
                      onClick={() =>
                        setTreeMode({ ...treeMode, stepIndex: idx + 1 })
                      }
                    >
                      {s.san}
                    </button>
                  ))}
                </span>
              )}

              {treeMode.kind === "variation" && (
                <span className="mono">
                  Branch at {formatMoveTag(treeMode.fromPly)}:{" "}
                  {treeMode.steps.map((s, idx) => (
                    <button
                      key={`var-${s.uci}-${s.fen}`}
                      type="button"
                      className="btn btn-compact mono"
                      style={{
                        marginLeft: "4px",
                        padding: "1px 5px",
                        borderColor:
                          treeMode.stepIndex === idx + 1
                            ? "var(--status-warn-border)"
                            : undefined,
                      }}
                      onClick={() =>
                        setTreeMode({ ...treeMode, stepIndex: idx + 1 })
                      }
                    >
                      {s.san}
                    </button>
                  ))}
                </span>
              )}
            </div>

            <div style={{ display: "flex", gap: "8px", flexWrap: "wrap" }}>
              {treeMode.kind === "engine" && (
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={actionBusy !== null}
                  onClick={() => void handleSaveCurrentVariation("engine")}
                >
                  Save engine line
                </button>
              )}
              {treeMode.kind === "variation" && treeMode.savedId === null && (
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={actionBusy !== null}
                  onClick={() => void handleSaveCurrentVariation("user")}
                >
                  Save variation
                </button>
              )}
              <button
                type="button"
                className={
                  treeMode.kind === "game"
                    ? "btn btn-compact"
                    : "btn btn-primary btn-compact"
                }
                disabled={treeMode.kind === "game"}
                onClick={handleReturnToGame}
              >
                Return to game
              </button>
            </div>
          </section>

          {/* Main 2-column workspace: Board left, Tabbed panel right */}
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "minmax(340px, 500px) minmax(320px, 1fr)",
              gap: "20px",
              alignItems: "start",
            }}
          >
            {/* Left column: EvalBar + ChessBoard + transport */}
            <div
              style={{ display: "flex", flexDirection: "column", gap: "12px" }}
            >
              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "34px minmax(0, 1fr)",
                  gap: "10px",
                  alignItems: "stretch",
                }}
              >
                <EvalBar
                  cpWhite={evalInput.cpWhite}
                  mateWhite={evalInput.mateWhite}
                  orientation={orientation}
                />
                <ChessBoard
                  fen={activeFen}
                  orientation={orientation}
                  lastMove={activeLastMove as [never, never] | null}
                  bestMove={bestMoveArrow}
                  playedMove={playedMoveArrow}
                  shapes={shapes}
                  onShapesChange={setShapes}
                  onMove={handleBoardMove}
                  ariaLabel="Review chess board"
                />
              </div>

              <div
                style={{
                  display: "flex",
                  flexWrap: "wrap",
                  gap: "6px",
                  alignItems: "center",
                  justifyContent: "space-between",
                }}
              >
                <div
                  className="btn-group"
                  role="toolbar"
                  aria-label="Board navigation"
                >
                  <button
                    type="button"
                    className="btn btn-compact"
                    aria-label="First move"
                    onClick={handleStepFirst}
                  >
                    |&lt;
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    aria-label="Previous move"
                    onClick={handleStepPrev}
                  >
                    &lt;
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    aria-label="Next move"
                    onClick={handleStepNext}
                  >
                    &gt;
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    aria-label="Last move"
                    onClick={handleStepLast}
                  >
                    &gt;|
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() =>
                      setOrientation((o) => (o === "white" ? "black" : "white"))
                    }
                  >
                    Flip
                  </button>
                  <button
                    type="button"
                    className={
                      engineEnabled
                        ? "btn btn-primary btn-compact"
                        : "btn btn-compact"
                    }
                    aria-pressed={engineEnabled}
                    onClick={() => setEngineEnabled((prev) => !prev)}
                  >
                    {engineEnabled ? "Live engine: ON" : "Live engine: OFF"}
                  </button>
                </div>
                <div style={{ display: "flex", gap: "6px" }}>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => void handleCopyFen()}
                  >
                    Copy FEN
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => void handleCopyPgn()}
                  >
                    Copy PGN
                  </button>
                </div>
              </div>
              <div
                style={{
                  fontSize: "11px",
                  color: "var(--text-muted)",
                }}
              >
                Shortcuts: ←/→ step · Home/End jump · F flip · E live engine ·
                Esc return to game · Right-drag draws arrows/highlights
              </div>
            </div>

            {/* Right column: Tabs */}
            <section
              className="card"
              style={{
                display: "flex",
                flexDirection: "column",
                gap: "12px",
                minHeight: "460px",
              }}
            >
              <div
                role="tablist"
                aria-label="Review panel tabs"
                className="licence-tabs"
                style={{ marginBottom: 0 }}
              >
                {(
                  [
                    ["moves", "Moves"],
                    ["engine", "Engine lines"],
                    ["explanation", "Explanation"],
                    ["notes", "Notes & Bookmarks"],
                    ["time", "Time & Repertoire"],
                  ] as const
                ).map(([tabId, label]) => (
                  <button
                    key={tabId}
                    type="button"
                    role="tab"
                    className="licence-tab"
                    aria-selected={activeTab === tabId}
                    onClick={() => setActiveTab(tabId)}
                  >
                    {label}
                  </button>
                ))}
              </div>

              {/* TAB 1: Moves */}
              {activeTab === "moves" && (
                <div
                  role="tabpanel"
                  aria-label="Moves"
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "10px",
                  }}
                >
                  {selectedMove && (
                    <div
                      style={{
                        padding: "10px",
                        borderRadius: "var(--radius-sm)",
                        border: "1px solid var(--border-subtle)",
                        backgroundColor: "var(--bg-surface-elevated)",
                        fontSize: "12px",
                      }}
                    >
                      <div
                        style={{
                          display: "flex",
                          flexWrap: "wrap",
                          justifyContent: "space-between",
                          alignItems: "center",
                          gap: "8px",
                        }}
                      >
                        <strong className="mono">
                          {formatMoveTag(selectedMove.ply)} {selectedMove.san}
                        </strong>
                        {(() => {
                          const cls = resolveCanonicalClass(selectedAnalysis);
                          return cls ? (
                            <ClassificationBadge
                              classification={cls}
                              tags={parseTagsJson(selectedAnalysis?.tags_json)}
                              size="sm"
                            />
                          ) : (
                            <span style={{ color: "var(--text-muted)" }}>
                              Unanalysed
                            </span>
                          );
                        })()}
                      </div>
                      {selectedAnalysis && (
                        <div
                          className="mono"
                          style={{
                            marginTop: "6px",
                            color: "var(--text-secondary)",
                            fontSize: "11px",
                          }}
                        >
                          Eval:{" "}
                          {formatEval({
                            cpWhite: selectedAnalysis.before_cp_white,
                            mateWhite: selectedAnalysis.before_mate_white,
                          })}{" "}
                          →{" "}
                          {formatEval({
                            cpWhite: selectedAnalysis.after_cp_white,
                            mateWhite: selectedAnalysis.after_mate_white,
                          })}{" "}
                          · Loss:{" "}
                          {selectedAnalysis.loss !== null
                            ? `${(selectedAnalysis.loss * 100).toFixed(1)} pp`
                            : "—"}{" "}
                          · CPL: {selectedAnalysis.cpl ?? "—"} · Acc:{" "}
                          {formatMetric(selectedAnalysis.move_accuracy, 1, "%")}
                          {selectedAnalysis.phase
                            ? ` · ${selectedAnalysis.phase}`
                            : ""}
                        </div>
                      )}
                      {selectedMove.comment && (
                        <p
                          style={{
                            margin: "6px 0 0",
                            color: "var(--text-secondary)",
                          }}
                        >
                          {selectedMove.comment}
                        </p>
                      )}
                      {selectedMove.foreign_eval && (
                        <p
                          style={{
                            margin: "4px 0 0",
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Imported PGN eval (not ChessLab):{" "}
                          <span className="mono">
                            {selectedMove.foreign_eval}
                          </span>
                        </p>
                      )}
                    </div>
                  )}

                  <div
                    style={{
                      maxHeight: "340px",
                      overflowY: "auto",
                      border: "1px solid var(--border-subtle)",
                      borderRadius: "var(--radius-sm)",
                    }}
                  >
                    {movePairs.length === 0 ? (
                      <p
                        style={{
                          padding: "12px",
                          margin: 0,
                          fontSize: "12px",
                          color: "var(--text-muted)",
                        }}
                      >
                        This game has no moves stored.
                      </p>
                    ) : (
                      <table
                        style={{
                          width: "100%",
                          borderCollapse: "collapse",
                          fontSize: "12px",
                        }}
                      >
                        <tbody>
                          {movePairs.map((pair) => (
                            <tr
                              key={pair.moveNumber}
                              style={{
                                borderBottom: "1px solid var(--border-subtle)",
                              }}
                            >
                              <td
                                className="mono"
                                style={{
                                  width: "36px",
                                  padding: "4px 6px",
                                  color: "var(--text-muted)",
                                }}
                              >
                                {pair.moveNumber}.
                              </td>
                              {(["white", "black"] as const).map((side) => {
                                const mv = pair[side];
                                if (!mv) {
                                  return <td key={side} />;
                                }
                                const ma = analysisByPly.get(mv.ply);
                                const cls = resolveCanonicalClass(ma);
                                const clock = formatClockMs(mv.clock_after_ms);
                                const active =
                                  treeMode.kind === "game" &&
                                  gamePly === mv.ply;
                                return (
                                  <td
                                    key={side}
                                    style={{ padding: "2px 4px", width: "45%" }}
                                  >
                                    <button
                                      type="button"
                                      onClick={() =>
                                        handleJumpToGamePly(mv.ply)
                                      }
                                      aria-pressed={active}
                                      style={{
                                        width: "100%",
                                        textAlign: "left",
                                        display: "flex",
                                        flexWrap: "wrap",
                                        alignItems: "center",
                                        justifyContent: "space-between",
                                        gap: "4px",
                                        padding: "4px 6px",
                                        borderRadius: "4px",
                                        border: active
                                          ? "1px solid var(--accent-border)"
                                          : "1px solid transparent",
                                        backgroundColor: active
                                          ? "var(--accent-soft)"
                                          : "transparent",
                                        cursor: "pointer",
                                      }}
                                    >
                                      <span
                                        style={{
                                          display: "inline-flex",
                                          alignItems: "center",
                                          gap: "4px",
                                        }}
                                      >
                                        <span
                                          className="mono"
                                          style={{ fontWeight: 600 }}
                                        >
                                          {mv.san}
                                        </span>
                                        {cls && (
                                          <ClassificationBadge
                                            classification={cls}
                                            size="sm"
                                            showTags={false}
                                          />
                                        )}
                                      </span>
                                      {clock && (
                                        <span
                                          className="mono"
                                          style={{
                                            fontSize: "10px",
                                            color: "var(--text-muted)",
                                          }}
                                        >
                                          {clock}
                                        </span>
                                      )}
                                    </button>
                                  </td>
                                );
                              })}
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    )}
                  </div>

                  {/* Saved user variations quick links */}
                  {variations.length > 0 && (
                    <div
                      style={{
                        borderTop: "1px solid var(--border-subtle)",
                        paddingTop: "8px",
                      }}
                    >
                      <div
                        style={{
                          fontSize: "11px",
                          fontWeight: 600,
                          color: "var(--status-warn)",
                          marginBottom: "4px",
                        }}
                      >
                        Saved variations ({variations.length})
                      </div>
                      <div
                        style={{
                          display: "flex",
                          flexWrap: "wrap",
                          gap: "6px",
                        }}
                      >
                        {variations.map((v) => (
                          <button
                            key={v.id}
                            type="button"
                            className="btn btn-compact mono"
                            style={{
                              borderColor: "var(--status-warn-border)",
                            }}
                            onClick={() => handleLoadSavedVariation(v)}
                          >
                            @{formatMoveTag(v.from_ply)} ({v.origin}){" "}
                            {v.moves_uci.slice(0, 3).join(" ")}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                </div>
              )}

              {/* TAB 2: Engine lines */}
              {activeTab === "engine" && (
                <div
                  role="tabpanel"
                  aria-label="Engine lines"
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "12px",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      flexWrap: "wrap",
                      justifyContent: "space-between",
                      alignItems: "center",
                      gap: "8px",
                    }}
                  >
                    <span
                      className="phase-badge"
                      data-testid="review-tb-badge"
                      style={
                        tbIsExact
                          ? {
                              borderColor: "var(--accent-border)",
                              backgroundColor: "var(--accent-soft)",
                              color: "var(--accent)",
                            }
                          : {
                              borderColor: "var(--status-info-border)",
                              backgroundColor: "var(--status-info-soft)",
                              color: "var(--status-info)",
                            }
                      }
                    >
                      {tbIsExact ? "Tablebase (exact)" : "Engine estimate"}
                    </span>
                    <button
                      type="button"
                      className={
                        engineEnabled
                          ? "btn btn-compact"
                          : "btn btn-primary btn-compact"
                      }
                      onClick={() => setEngineEnabled((prev) => !prev)}
                    >
                      {engineEnabled ? "Stop live engine" : "Start live engine"}
                    </button>
                  </div>

                  {/* Tablebase details */}
                  {tbProbe?.status === "found" && (
                    <div
                      style={{
                        padding: "8px 10px",
                        borderRadius: "var(--radius-sm)",
                        border: "1px solid var(--accent-border)",
                        backgroundColor: "var(--accent-soft)",
                        fontSize: "12px",
                      }}
                    >
                      <strong>Tablebase (exact):</strong>{" "}
                      {formatWdlLabel(tbProbe.wdl)} ·{" "}
                      {tbProbe.wdl_only
                        ? "WDL only (DTZ unavailable)"
                        : formatDtz(tbProbe.dtz)}
                      {tbBestMoves?.status === "found" &&
                        tbBestMoves.moves.length > 0 && (
                          <div
                            style={{
                              display: "flex",
                              flexWrap: "wrap",
                              gap: "4px",
                              marginTop: "6px",
                            }}
                          >
                            {tbBestMoves.moves.slice(0, 6).map((m) => (
                              <span
                                key={m.uci}
                                className="shortcut-pill"
                                title={m.explanation ?? m.wdl_label}
                              >
                                {m.san} ({formatWdlLabel(m.wdl)})
                              </span>
                            ))}
                          </div>
                        )}
                    </div>
                  )}

                  {engineError && (
                    <ScreenStateView
                      kind="error"
                      title="Live engine error"
                      message={engineError.message}
                      error={engineError}
                    />
                  )}

                  {engineEnabled && (
                    <p
                      className="mono"
                      style={{
                        margin: 0,
                        fontSize: "11px",
                        color: "var(--text-muted)",
                      }}
                    >
                      {engineSearching ? "Searching… " : "Idle · "}
                      {engineName ? `${engineName} · ` : ""}
                      Depth {engineDepth} · {engineNodes.toLocaleString()} nodes
                      · {formatNps(engineNps)}
                      {engineTbHits > 0
                        ? ` · ${engineTbHits.toLocaleString()} TB hits`
                        : ""}
                    </p>
                  )}

                  {/* Active lines (live or snapshot) */}
                  {(() => {
                    const liveActive = engineEnabled && liveLines.length > 0;
                    const snapshotBaseFen =
                      selectedMove?.fen_before ?? activeFen;
                    const snapshotFromPly = Math.max(0, gamePly - 1);
                    const linesToDisplay = liveActive
                      ? {
                          label: "Live Stockfish",
                          lines: liveLines,
                          baseFen: activeFen,
                          fromPly:
                            treeMode.kind === "game"
                              ? gamePly
                              : treeMode.fromPly,
                        }
                      : selectedAlternatives?.lines &&
                          selectedAlternatives.lines.length > 0
                        ? {
                            label: selectedAlternatives.reused_cache_label
                              ? `Snapshot (${selectedAlternatives.reused_cache_label})`
                              : "Stored analysis snapshot",
                            lines: selectedAlternatives.lines,
                            baseFen: snapshotBaseFen,
                            fromPly: snapshotFromPly,
                          }
                        : null;

                    if (!linesToDisplay) {
                      return (
                        <p className="card-text" style={{ fontSize: "12px" }}>
                          {engineEnabled && engineSearching
                            ? "Waiting for MultiPV output from Stockfish…"
                            : "No stored engine lines for this ply. Turn on the live engine (press E) to analyse this position."}
                        </p>
                      );
                    }

                    return (
                      <div
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          gap: "8px",
                        }}
                      >
                        <div
                          style={{
                            fontSize: "11px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Source: {linesToDisplay.label}
                          {!liveActive && selectedAlternatives?.verified_4x
                            ? " · 4× verified"
                            : ""}
                        </div>
                        {linesToDisplay.lines.map((line) => {
                          const ev = scoreToEval(line.score_white);
                          const pvSteps = buildStepsFromUci(
                            linesToDisplay.baseFen,
                            line.pv_uci,
                          );
                          return (
                            <div
                              key={`${line.multipv}-${line.pv_uci.join(",")}`}
                              style={{
                                padding: "8px 10px",
                                borderRadius: "var(--radius-sm)",
                                border: "1px dashed var(--status-info-border)",
                                backgroundColor: "var(--bg-surface-elevated)",
                                fontSize: "12px",
                              }}
                            >
                              <div
                                style={{
                                  display: "flex",
                                  justifyContent: "space-between",
                                  alignItems: "center",
                                  gap: "8px",
                                }}
                              >
                                <span
                                  className="mono"
                                  style={{ fontWeight: 700 }}
                                >
                                  #{line.multipv} {formatEval(ev)}
                                </span>
                                <span
                                  className="mono"
                                  style={{
                                    fontSize: "11px",
                                    color: "var(--text-muted)",
                                  }}
                                >
                                  d{line.depth}
                                  {line.nps ? ` · ${formatNps(line.nps)}` : ""}
                                </span>
                              </div>
                              <div
                                style={{
                                  display: "flex",
                                  flexWrap: "wrap",
                                  gap: "4px",
                                  marginTop: "6px",
                                }}
                              >
                                {pvSteps.slice(0, 10).map((step, idx) => (
                                  <button
                                    key={`${line.multipv}-${step.uci}-${step.fen}`}
                                    type="button"
                                    className="btn btn-compact mono"
                                    style={{ padding: "2px 6px" }}
                                    onClick={() =>
                                      handleEnterEngineLine(
                                        line,
                                        linesToDisplay.label,
                                        linesToDisplay.baseFen,
                                        linesToDisplay.fromPly,
                                        idx + 1,
                                      )
                                    }
                                  >
                                    {step.san}
                                  </button>
                                ))}
                              </div>
                            </div>
                          );
                        })}
                      </div>
                    );
                  })()}
                </div>
              )}

              {/* TAB 3: Explanation (7-part plain language) */}
              {activeTab === "explanation" && (
                <div
                  role="tabpanel"
                  aria-label="Explanation"
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "10px",
                    fontSize: "13px",
                  }}
                >
                  {!selectedMove ? (
                    <p className="card-text">
                      Select a move in the move list to view its plain-language
                      explanation.
                    </p>
                  ) : !selectedExplanation ? (
                    <p className="card-text">
                      No explanation available for{" "}
                      {formatMoveTag(selectedMove.ply)} {selectedMove.san}. Only
                      inaccuracies, mistakes, blunders, and missed wins generate
                      seven-part explanations after analysis.
                    </p>
                  ) : (
                    <>
                      {selectedExplanation.used_fallback && (
                        <div
                          className="state-panel state-panel--partial"
                          style={{ padding: "10px 12px" }}
                        >
                          <strong>
                            No clear tactical reason was detected. The engine
                            prefers this line:
                          </strong>
                          {selectedExplanation.opponent_line_san && (
                            <span className="mono" style={{ fontSize: "12px" }}>
                              {selectedExplanation.opponent_line_san}
                            </span>
                          )}
                        </div>
                      )}

                      {selectedExplanation.confirmed_tags &&
                        selectedExplanation.confirmed_tags.length > 0 && (
                          <div
                            style={{
                              display: "flex",
                              flexWrap: "wrap",
                              gap: "6px",
                            }}
                          >
                            {selectedExplanation.confirmed_tags.map((tag) => (
                              <span key={tag} className="shortcut-pill">
                                Confirmed: {tag.replace(/_/g, " ")}
                              </span>
                            ))}
                          </div>
                        )}

                      <dl
                        className="diag-list"
                        style={{ gridTemplateColumns: "155px minmax(0, 1fr)" }}
                      >
                        <dt>1. What you played</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.played}
                        </dd>
                        <dt>2. Should have played</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.recommended}
                        </dd>
                        <dt>3. Why yours was weaker</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.why_weaker}
                        </dd>
                        <dt>4. Opponent line (SAN)</dt>
                        <dd className="mono">
                          {selectedExplanation.opponent_line_san || "—"}
                        </dd>
                        <dt>5. Idea you missed</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.missed_idea}
                        </dd>
                        <dt>6. Position change</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.position_change}
                        </dd>
                        <dt>7. What to learn</dt>
                        <dd style={{ fontFamily: "var(--font-sans)" }}>
                          {selectedExplanation.lesson}
                        </dd>
                      </dl>
                    </>
                  )}

                  {selectedMotifs.length > 0 && (
                    <div
                      style={{
                        borderTop: "1px solid var(--border-subtle)",
                        paddingTop: "8px",
                        fontSize: "12px",
                      }}
                    >
                      <strong style={{ color: "var(--text-secondary)" }}>
                        Detected motifs at this ply
                      </strong>
                      <ul
                        style={{
                          margin: "6px 0 0",
                          paddingLeft: "18px",
                          color: "var(--text-secondary)",
                        }}
                      >
                        {selectedMotifs.map((m) => (
                          <li key={m.id}>
                            {m.tag.replace(/_/g, " ")} ({m.confidence}
                            {m.direction ? `, ${m.direction}` : ""})
                          </li>
                        ))}
                      </ul>
                    </div>
                  )}
                </div>
              )}

              {/* TAB 4: Notes, Bookmarks, Tags, Saved Variations */}
              {activeTab === "notes" && (
                <div
                  role="tabpanel"
                  aria-label="Notes & Bookmarks"
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                    fontSize: "12px",
                  }}
                >
                  {/* Notes */}
                  <div>
                    <h3 className="card-title">
                      Notes (at {formatMoveTag(gamePly)})
                    </h3>
                    <div style={{ display: "flex", gap: "6px" }}>
                      <textarea
                        aria-label="Note body"
                        rows={2}
                        placeholder="Add a note for this move or position…"
                        value={noteDraft}
                        onChange={(e) => setNoteDraft(e.target.value)}
                        style={{
                          flex: 1,
                          padding: "6px 8px",
                          borderRadius: "var(--radius-sm)",
                          border: "1px solid var(--border-strong)",
                          backgroundColor: "var(--bg-code)",
                          color: "var(--text-primary)",
                        }}
                      />
                      <button
                        type="button"
                        className="btn btn-primary btn-compact"
                        disabled={!noteDraft.trim() || actionBusy !== null}
                        onClick={() => void handleAddNote()}
                      >
                        Save note
                      </button>
                    </div>
                    {notes.length === 0 ? (
                      <p
                        style={{
                          color: "var(--text-muted)",
                          margin: "6px 0 0",
                        }}
                      >
                        No notes saved for this game yet.
                      </p>
                    ) : (
                      <ul
                        style={{
                          listStyle: "none",
                          padding: 0,
                          margin: "8px 0 0",
                          display: "flex",
                          flexDirection: "column",
                          gap: "6px",
                        }}
                      >
                        {notes.map((n) => (
                          <li
                            key={n.id}
                            style={{
                              padding: "6px 8px",
                              borderRadius: "var(--radius-sm)",
                              border: "1px solid var(--border-subtle)",
                              backgroundColor: "var(--bg-surface-elevated)",
                              display: "flex",
                              justifyContent: "space-between",
                              gap: "8px",
                            }}
                          >
                            <div>
                              {n.ply !== null && (
                                <button
                                  type="button"
                                  className="btn btn-compact mono"
                                  style={{
                                    padding: "0 4px",
                                    marginRight: "6px",
                                  }}
                                  onClick={() =>
                                    handleJumpToGamePly(n.ply ?? 0)
                                  }
                                >
                                  {formatMoveTag(n.ply)}
                                </button>
                              )}
                              <span>{n.body}</span>
                            </div>
                            {confirmDeleteNoteId === n.id ? (
                              <div style={{ display: "flex", gap: "4px" }}>
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() => void handleDeleteNote(n.id)}
                                >
                                  Confirm
                                </button>
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() => setConfirmDeleteNoteId(null)}
                                >
                                  Cancel
                                </button>
                              </div>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-compact"
                                onClick={() => setConfirmDeleteNoteId(n.id)}
                              >
                                Delete
                              </button>
                            )}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>

                  {/* Bookmarks */}
                  <div
                    style={{
                      borderTop: "1px solid var(--border-subtle)",
                      paddingTop: "10px",
                    }}
                  >
                    <h3 className="card-title">Bookmarks</h3>
                    <div style={{ display: "flex", gap: "6px" }}>
                      <input
                        type="text"
                        aria-label="Bookmark title"
                        placeholder="Bookmark title (optional)"
                        value={bookmarkTitleDraft}
                        onChange={(e) => setBookmarkTitleDraft(e.target.value)}
                        style={{
                          flex: 1,
                          padding: "5px 8px",
                          borderRadius: "var(--radius-sm)",
                          border: "1px solid var(--border-strong)",
                          backgroundColor: "var(--bg-code)",
                          color: "var(--text-primary)",
                        }}
                      />
                      <button
                        type="button"
                        className="btn btn-compact"
                        disabled={actionBusy !== null}
                        onClick={() => void handleAddBookmark()}
                      >
                        Bookmark position
                      </button>
                    </div>
                    {bookmarks.length > 0 && (
                      <ul
                        style={{
                          listStyle: "none",
                          padding: 0,
                          margin: "8px 0 0",
                          display: "flex",
                          flexDirection: "column",
                          gap: "4px",
                        }}
                      >
                        {bookmarks.map((bm) => (
                          <li
                            key={bm.id}
                            style={{
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                              gap: "8px",
                            }}
                          >
                            <button
                              type="button"
                              className="btn btn-compact"
                              onClick={() => {
                                if (bm.ply !== null) {
                                  handleJumpToGamePly(bm.ply);
                                }
                              }}
                            >
                              {bm.title ?? bm.fen.slice(0, 20)}
                              {bm.ply !== null
                                ? ` (${formatMoveTag(bm.ply)})`
                                : ""}
                            </button>
                            {confirmDeleteBmId === bm.id ? (
                              <div style={{ display: "flex", gap: "4px" }}>
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() =>
                                    void handleDeleteBookmark(bm.id)
                                  }
                                >
                                  Confirm
                                </button>
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() => setConfirmDeleteBmId(null)}
                                >
                                  Cancel
                                </button>
                              </div>
                            ) : (
                              <button
                                type="button"
                                className="btn btn-compact"
                                onClick={() => setConfirmDeleteBmId(bm.id)}
                              >
                                Remove
                              </button>
                            )}
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>

                  {/* Tags */}
                  <div
                    style={{
                      borderTop: "1px solid var(--border-subtle)",
                      paddingTop: "10px",
                    }}
                  >
                    <h3 className="card-title">Game tags</h3>
                    <div
                      style={{ display: "flex", gap: "6px", flexWrap: "wrap" }}
                    >
                      <input
                        type="text"
                        aria-label="Tag name"
                        placeholder="Name"
                        value={tagNameDraft}
                        onChange={(e) => setTagNameDraft(e.target.value)}
                        style={{
                          width: "120px",
                          padding: "5px 8px",
                          borderRadius: "var(--radius-sm)",
                          border: "1px solid var(--border-strong)",
                          backgroundColor: "var(--bg-code)",
                          color: "var(--text-primary)",
                        }}
                      />
                      <input
                        type="text"
                        aria-label="Tag value"
                        placeholder="Value"
                        value={tagValueDraft}
                        onChange={(e) => setTagValueDraft(e.target.value)}
                        style={{
                          flex: "1 1 120px",
                          padding: "5px 8px",
                          borderRadius: "var(--radius-sm)",
                          border: "1px solid var(--border-strong)",
                          backgroundColor: "var(--bg-code)",
                          color: "var(--text-primary)",
                        }}
                      />
                      <button
                        type="button"
                        className="btn btn-compact"
                        disabled={!tagNameDraft.trim() || !tagValueDraft.trim()}
                        onClick={() => void handleAddTag()}
                      >
                        Add tag
                      </button>
                    </div>
                    {tags.length > 0 && (
                      <div
                        style={{
                          display: "flex",
                          flexWrap: "wrap",
                          gap: "6px",
                          marginTop: "6px",
                        }}
                      >
                        {tags.map((t) => (
                          <span
                            key={`${t.name}=${t.value}`}
                            className="shortcut-pill"
                            style={{
                              display: "inline-flex",
                              alignItems: "center",
                              gap: "4px",
                            }}
                          >
                            {t.name}: {t.value}
                            <button
                              type="button"
                              aria-label={`Delete tag ${t.name}`}
                              onClick={() => void handleDeleteTag(t.name)}
                              style={{
                                border: 0,
                                background: "transparent",
                                cursor: "pointer",
                                padding: 0,
                                fontWeight: 700,
                              }}
                            >
                              ×
                            </button>
                          </span>
                        ))}
                      </div>
                    )}
                  </div>

                  {/* Saved variations */}
                  <div
                    style={{
                      borderTop: "1px solid var(--border-subtle)",
                      paddingTop: "10px",
                    }}
                  >
                    <h3 className="card-title">Saved user variations</h3>
                    <div
                      style={{
                        display: "flex",
                        gap: "6px",
                        marginBottom: "6px",
                      }}
                    >
                      <input
                        type="text"
                        aria-label="Variation comment"
                        placeholder="Optional comment when saving current branch"
                        value={varCommentDraft}
                        onChange={(e) => setVarCommentDraft(e.target.value)}
                        style={{
                          flex: 1,
                          padding: "5px 8px",
                          borderRadius: "var(--radius-sm)",
                          border: "1px solid var(--border-strong)",
                          backgroundColor: "var(--bg-code)",
                          color: "var(--text-primary)",
                        }}
                      />
                    </div>
                    {variations.length === 0 ? (
                      <p style={{ color: "var(--text-muted)", margin: 0 }}>
                        No saved variations. Play an alternative move on the
                        board and click “Save variation”.
                      </p>
                    ) : (
                      <ul
                        style={{
                          listStyle: "none",
                          padding: 0,
                          margin: 0,
                          display: "flex",
                          flexDirection: "column",
                          gap: "6px",
                        }}
                      >
                        {variations.map((v) => (
                          <li
                            key={v.id}
                            style={{
                              padding: "6px 8px",
                              borderRadius: "var(--radius-sm)",
                              border: "1px solid var(--status-warn-border)",
                              backgroundColor: "var(--bg-surface-elevated)",
                              display: "flex",
                              justifyContent: "space-between",
                              alignItems: "center",
                              gap: "8px",
                            }}
                          >
                            <div>
                              <span
                                className="mono"
                                style={{ fontWeight: 600 }}
                              >
                                @{formatMoveTag(v.from_ply)} ({v.origin}){" "}
                                {v.moves_uci.join(" ")}
                              </span>
                              {v.comment && (
                                <div style={{ color: "var(--text-secondary)" }}>
                                  {v.comment}
                                </div>
                              )}
                            </div>
                            <div style={{ display: "flex", gap: "4px" }}>
                              <button
                                type="button"
                                className="btn btn-compact"
                                onClick={() => handleLoadSavedVariation(v)}
                              >
                                Load
                              </button>
                              {confirmDeleteVarId === v.id ? (
                                <>
                                  <button
                                    type="button"
                                    className="btn btn-compact"
                                    onClick={() =>
                                      void handleDeleteVariation(v.id)
                                    }
                                  >
                                    Confirm
                                  </button>
                                  <button
                                    type="button"
                                    className="btn btn-compact"
                                    onClick={() => setConfirmDeleteVarId(null)}
                                  >
                                    Cancel
                                  </button>
                                </>
                              ) : (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() => setConfirmDeleteVarId(v.id)}
                                >
                                  Delete
                                </button>
                              )}
                            </div>
                          </li>
                        ))}
                      </ul>
                    )}
                  </div>
                </div>
              )}

              {/* TAB 5: Time trouble (F7) & Repertoire comparison (F1) */}
              {activeTab === "time" && (
                <div
                  role="tabpanel"
                  aria-label="Time & Repertoire"
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                    fontSize: "12px",
                  }}
                >
                  <div>
                    <h3 className="card-title">Time Trouble Analysis (F7)</h3>
                    {!timeTrouble ? (
                      <p className="card-text">
                        Time trouble report unavailable.
                      </p>
                    ) : !timeTrouble.has_clock_data ? (
                      <p
                        className="state-panel state-panel--partial"
                        style={{ padding: "10px 12px", margin: 0 }}
                      >
                        No clock data for this game
                      </p>
                    ) : timeTrouble.is_daily_excluded ? (
                      <p className="card-text">
                        Daily / correspondence time controls are excluded from
                        time trouble statistics.
                      </p>
                    ) : (
                      <div
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          gap: "8px",
                        }}
                      >
                        <dl className="diag-list">
                          <dt>Threshold</dt>
                          <dd>{formatDurationMs(timeTrouble.threshold_ms)}</dd>
                          <dt>Inside trouble</dt>
                          <dd>
                            Acc{" "}
                            {formatMetric(timeTrouble.inside.accuracy, 1, "%")}{" "}
                            · Error rate{" "}
                            {formatMetric(
                              timeTrouble.inside.error_rate_scored_moves_pct,
                              1,
                              "%",
                            )}{" "}
                            ({timeTrouble.inside.errors}/
                            {timeTrouble.inside.scored_own_clocked_moves}{" "}
                            scored)
                          </dd>
                          <dt>Outside trouble</dt>
                          <dd>
                            Acc{" "}
                            {formatMetric(timeTrouble.outside.accuracy, 1, "%")}{" "}
                            · Error rate{" "}
                            {formatMetric(
                              timeTrouble.outside.error_rate_scored_moves_pct,
                              1,
                              "%",
                            )}{" "}
                            ({timeTrouble.outside.errors}/
                            {timeTrouble.outside.scored_own_clocked_moves}{" "}
                            scored)
                          </dd>
                          <dt>Time by phase</dt>
                          <dd>
                            Opening{" "}
                            {formatDurationMs(
                              timeTrouble.time_spent_ms_by_phase.opening,
                            )}{" "}
                            · Middlegame{" "}
                            {formatDurationMs(
                              timeTrouble.time_spent_ms_by_phase.middlegame,
                            )}{" "}
                            · Endgame{" "}
                            {formatDurationMs(
                              timeTrouble.time_spent_ms_by_phase.endgame,
                            )}
                          </dd>
                        </dl>
                        {timeTrouble.very_fast_blunders.length > 0 && (
                          <div>
                            <strong>Very fast blunders:</strong>{" "}
                            {timeTrouble.very_fast_blunders.map((b) => (
                              <button
                                key={`vfb-${b.ply}`}
                                type="button"
                                className="btn btn-compact mono"
                                style={{ marginLeft: "4px" }}
                                onClick={() => handleJumpToGamePly(b.ply)}
                              >
                                {formatMoveTag(b.ply)} (
                                {formatDurationMs(b.time_spent_ms)})
                              </button>
                            ))}
                          </div>
                        )}
                        {timeTrouble.long_thinks.length > 0 && (
                          <div>
                            <strong>Long thinks:</strong>{" "}
                            {timeTrouble.long_thinks.map((lt) => (
                              <button
                                key={`lt-${lt.ply}`}
                                type="button"
                                className="btn btn-compact mono"
                                style={{ marginLeft: "4px" }}
                                onClick={() => handleJumpToGamePly(lt.ply)}
                              >
                                {formatMoveTag(lt.ply)} (
                                {formatDurationMs(lt.time_spent_ms)})
                              </button>
                            ))}
                          </div>
                        )}
                      </div>
                    )}
                  </div>

                  <div
                    style={{
                      borderTop: "1px solid var(--border-subtle)",
                      paddingTop: "10px",
                    }}
                  >
                    <h3 className="card-title">Repertoire Comparison (F1)</h3>
                    {detail.user_color !== "white" &&
                    detail.user_color !== "black" ? (
                      <p className="card-text">
                        Owner color is unknown for this game, so no repertoire
                        can be matched automatically.
                      </p>
                    ) : repertoires.length === 0 ? (
                      <p className="card-text">
                        No {detail.user_color} repertoires found yet. Create one
                        in the Repertoire screen to track deviations.
                      </p>
                    ) : (
                      <div
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          gap: "8px",
                        }}
                      >
                        <select
                          aria-label="Select repertoire"
                          value={selectedRepId ?? ""}
                          onChange={(e) =>
                            setSelectedRepId(
                              e.target.value ? Number(e.target.value) : null,
                            )
                          }
                          style={{
                            maxWidth: "280px",
                            padding: "5px 8px",
                            borderRadius: "var(--radius-sm)",
                            border: "1px solid var(--border-strong)",
                            backgroundColor: "var(--bg-code)",
                            color: "var(--text-primary)",
                          }}
                        >
                          {repertoires.map((rep) => (
                            <option key={rep.id} value={rep.id}>
                              {rep.name} ({rep.color})
                            </option>
                          ))}
                        </select>
                        {repComparison && (
                          <dl className="diag-list">
                            <dt>Matched plies</dt>
                            <dd>{repComparison.matched_plies}</dd>
                            <dt>Deviation</dt>
                            <dd>
                              {repComparison.deviated_by === "none" ||
                              repComparison.first_deviation_ply === null ? (
                                "No deviation recorded."
                              ) : (
                                <>
                                  {repComparison.deviated_by} deviated at{" "}
                                  <button
                                    type="button"
                                    className="btn btn-compact mono"
                                    onClick={() =>
                                      handleJumpToGamePly(
                                        repComparison.first_deviation_ply ?? 0,
                                      )
                                    }
                                  >
                                    {formatMoveTag(
                                      repComparison.first_deviation_ply,
                                    )}{" "}
                                    {repComparison.played_san ??
                                      repComparison.played_uci ??
                                      ""}
                                  </button>
                                </>
                              )}
                            </dd>
                            {repComparison.expected_preferred_moves.length >
                              0 && (
                              <>
                                <dt>Preferred moves</dt>
                                <dd>
                                  {repComparison.expected_preferred_moves
                                    .map((m) => m.san)
                                    .join(", ")}
                                </dd>
                              </>
                            )}
                          </dl>
                        )}
                      </div>
                    )}
                  </div>
                </div>
              )}
            </section>
          </div>

          {/* Bottom strip: SwingGraph (F4) & MaterialChart (I) */}
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(360px, 1fr))",
              gap: "16px",
            }}
          >
            <SwingGraph
              points={swingChartPoints}
              currentPly={treeMode.kind === "game" ? gamePly : treeMode.fromPly}
              onSelectPly={handleJumpToGamePly}
            />
            <MaterialChart
              points={materialChartPoints}
              currentPly={treeMode.kind === "game" ? gamePly : treeMode.fromPly}
              perspective={
                materialDto?.perspective === detail.user_color &&
                (detail.user_color === "white" || detail.user_color === "black")
                  ? "owner"
                  : "white"
              }
              onSelectPly={handleJumpToGamePly}
            />
          </div>
        </>
      )}
    </div>
  );
}
