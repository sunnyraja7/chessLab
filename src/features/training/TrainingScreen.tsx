// SPDX-License-Identifier: GPL-3.0-or-later

import type { DrawShape } from "@lichess-org/chessground/draw";
import type * as cg from "@lichess-org/chessground/types";
import { Chess, type Square } from "chess.js";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { AppError } from "../../lib/generated/AppError";
import type { QueueBucket } from "../../lib/generated/QueueBucket";
import {
  type AttemptResult,
  identitiesRematch,
  type PuzzleRecord,
  type PuzzleStats,
  type PuzzleStatus,
  puzzlesDailyQueue,
  puzzlesList,
  puzzlesRecordAttempt,
  puzzlesStats,
  type QueuedPuzzle,
} from "../../lib/ipc";
import { classifyMoveSound, playSound } from "../../lib/sounds";
import {
  type BoardMoveEvent,
  type BoardOrientation,
  ChessBoard,
} from "../board";
import { PositionExplorerScreen } from "../board/PositionExplorerScreen";

export interface PracticePositionItem {
  fen: string;
  gameId?: number | null;
  ply?: number | null;
  label?: string | null;
}

export interface TrainingNavigateDetail {
  screen?: string;
  tab?: "practice" | "free-board";
  fen?: string | null;
  practiceFen?: string | null;
  practiceGameId?: number | null;
  practicePly?: number | null;
  practiceQueue?: PracticePositionItem[] | null;
}

export interface TrainingScreenProps {
  initialTab?: "practice" | "free-board";
  initialFen?: string | null;
  practiceFen?: string | null;
  practiceGameId?: number | null;
  practicePly?: number | null;
  practiceQueue?: PracticePositionItem[] | null;
}

type TopTab = "practice" | "free-board";
type PracticeView = "home" | "queue-solver" | "single-solver" | "all";

interface ParsedSolution {
  movesUci: string[];
}

interface ParsedAccepted {
  byPly: string[][];
  rootUci: string[];
}

interface ParsedExplanation {
  played?: string;
  recommended?: string;
  why_weaker?: string;
  opponent_line_san?: string;
  missed_idea?: string;
  position_change?: string;
  lesson?: string;
  used_fallback?: boolean;
  confirmed_tags?: string[];
  classification?: string;
  rawText?: string;
}

interface SessionItem {
  bucket: QueueBucket;
  puzzle: PuzzleRecord;
  isRepeat: boolean;
}

interface FreePracticeState {
  startFen: string;
  currentFen: string;
  history: Array<{ fen: string; san: string; from: cg.Key; to: cg.Key }>;
  orientation: BoardOrientation;
  gameId: number | null;
  ply: number | null;
  label: string | null;
}

const BUCKET_LABELS: Record<QueueBucket, string> = {
  overdue: "Overdue",
  due: "Due",
  new: "New",
};

const PIECE_NAMES: Record<string, string> = {
  p: "pawn",
  n: "knight",
  b: "bishop",
  r: "rook",
  q: "queen",
  k: "king",
};

const NEW_LIMIT_OPTIONS = [5, 10, 20, 50] as const;

const FREE_PRACTICE_BANNER =
  "Free practice — this position has multiple good answers, so it is not counted in your puzzle statistics.";

function normalizeFenKey(fen: string): string {
  return fen.trim().split(/\s+/).slice(0, 4).join(" ");
}

function parseSolutionJson(raw: string): ParsedSolution | null {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return null;
    }
    const candidate = parsed as Record<string, unknown>;
    if (!Array.isArray(candidate.moves_uci)) {
      return null;
    }
    const movesUci = candidate.moves_uci
      .filter((item): item is string => typeof item === "string")
      .map((item) => item.trim().toLowerCase())
      .filter((item) => item.length >= 4);
    if (movesUci.length === 0) {
      return null;
    }
    return { movesUci };
  } catch {
    return null;
  }
}

function parseAcceptedJson(raw: string): ParsedAccepted {
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return { byPly: [], rootUci: [] };
    }
    const candidate = parsed as Record<string, unknown>;
    const rootUci = Array.isArray(candidate.root_uci)
      ? candidate.root_uci
          .filter((item): item is string => typeof item === "string")
          .map((item) => item.trim().toLowerCase())
          .filter(Boolean)
      : [];
    const byPly = Array.isArray(candidate.by_ply)
      ? candidate.by_ply.map((entry) =>
          Array.isArray(entry)
            ? entry
                .filter((item): item is string => typeof item === "string")
                .map((item) => item.trim().toLowerCase())
                .filter(Boolean)
            : [],
        )
      : [];
    return { byPly, rootUci };
  } catch {
    return { byPly: [], rootUci: [] };
  }
}

function parseExplanationJson(raw: string | null): ParsedExplanation | null {
  if (!raw?.trim()) {
    return null;
  }
  try {
    const parsed: unknown = JSON.parse(raw);
    if (typeof parsed !== "object" || parsed === null) {
      return { rawText: raw };
    }
    const c = parsed as Record<string, unknown>;
    const hasStructured =
      typeof c.played === "string" ||
      typeof c.recommended === "string" ||
      typeof c.why_weaker === "string" ||
      typeof c.missed_idea === "string" ||
      typeof c.lesson === "string";
    if (!hasStructured) {
      return { rawText: raw };
    }
    return {
      played: typeof c.played === "string" ? c.played : undefined,
      recommended:
        typeof c.recommended === "string" ? c.recommended : undefined,
      why_weaker: typeof c.why_weaker === "string" ? c.why_weaker : undefined,
      opponent_line_san:
        typeof c.opponent_line_san === "string"
          ? c.opponent_line_san
          : undefined,
      missed_idea:
        typeof c.missed_idea === "string" ? c.missed_idea : undefined,
      position_change:
        typeof c.position_change === "string" ? c.position_change : undefined,
      lesson: typeof c.lesson === "string" ? c.lesson : undefined,
      used_fallback:
        typeof c.used_fallback === "boolean" ? c.used_fallback : undefined,
      confirmed_tags: Array.isArray(c.confirmed_tags)
        ? c.confirmed_tags.filter((t): t is string => typeof t === "string")
        : undefined,
      classification:
        typeof c.classification === "string" ? c.classification : undefined,
    };
  } catch {
    return { rawText: raw };
  }
}

function parseThemes(raw: string | null): string[] {
  if (!raw?.trim()) {
    return [];
  }
  const trimmed = raw.trim();
  if (trimmed.startsWith("[")) {
    try {
      const parsed: unknown = JSON.parse(trimmed);
      if (Array.isArray(parsed)) {
        return parsed
          .filter((item): item is string => typeof item === "string")
          .map((item) => item.trim())
          .filter(Boolean);
      }
    } catch {
      // Fall back to comma splitting below.
    }
  }
  return trimmed
    .split(/[,\s]+/)
    .map((item) => item.trim())
    .filter(Boolean);
}

function applyUciMove(
  fen: string,
  uci: string,
): { fen: string; san: string; from: cg.Key; to: cg.Key } | null {
  const normalized = uci.trim().toLowerCase();
  if (normalized.length < 4) {
    return null;
  }
  const from = normalized.slice(0, 2) as cg.Key;
  const to = normalized.slice(2, 4) as cg.Key;
  const promotion =
    normalized.length >= 5
      ? (normalized.slice(4, 5) as "q" | "r" | "b" | "n")
      : undefined;
  try {
    const chess = new Chess(fen);
    const applied = chess.move({ from, to, promotion });
    return {
      fen: chess.fen(),
      san: applied.san,
      from,
      to,
    };
  } catch {
    return null;
  }
}

interface SolutionStep {
  key: string;
  ply: number;
  san: string;
  isSolver: boolean;
}

function computeLineSan(
  startFen: string,
  movesUci: string[],
): { steps: SolutionStep[]; fens: string[] } {
  const steps: SolutionStep[] = [];
  const fens: string[] = [startFen];
  let currentFen = startFen;
  for (let i = 0; i < movesUci.length; i += 1) {
    const uci = movesUci[i];
    if (!uci) {
      break;
    }
    const step = applyUciMove(currentFen, uci);
    if (!step) {
      break;
    }
    steps.push({
      key: `${i + 1}:${uci}`,
      ply: i + 1,
      san: step.san,
      isSolver: i % 2 === 0,
    });
    currentFen = step.fen;
    fens.push(currentFen);
  }
  return { steps, fens };
}

function orientationForFen(fen: string): BoardOrientation {
  try {
    return new Chess(fen).turn() === "b" ? "black" : "white";
  } catch {
    return "white";
  }
}

function orientationForPuzzle(puzzle: PuzzleRecord): BoardOrientation {
  if (puzzle.side.toLowerCase() === "black") {
    return "black";
  }
  if (puzzle.side.toLowerCase() === "white") {
    return "white";
  }
  return orientationForFen(puzzle.fen);
}

function getAcceptedMovesForIndex(
  solution: ParsedSolution,
  accepted: ParsedAccepted,
  moveIndex: number,
): string[] {
  const solverStep = Math.floor(moveIndex / 2);
  const fromByPly = accepted.byPly[solverStep];
  if (fromByPly && fromByPly.length > 0) {
    return fromByPly;
  }
  if (solverStep === 0 && accepted.rootUci.length > 0) {
    return accepted.rootUci;
  }
  const fallback = solution.movesUci[moveIndex];
  return fallback ? [fallback] : [];
}

function formatDifficulty(difficulty: number | null): string {
  if (difficulty === null || !Number.isFinite(difficulty)) {
    return "—";
  }
  const clamped = Math.max(1, Math.min(5, Math.round(difficulty)));
  return `${clamped} / 5`;
}

function formatSuccessRate(stats: PuzzleStats | null): string {
  if (!stats || stats.success_rate_pct === null || stats.first_tries === 0) {
    return "—";
  }
  return `${stats.success_rate_pct.toFixed(1)}%`;
}

function navigateToSource(gameId: number, ply: number | null) {
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", {
      detail: {
        screen: "review",
        gameId,
        ...(ply !== null ? { ply } : {}),
      },
    }),
  );
}

function navigateToScreen(screen: "import" | "library") {
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", { detail: { screen } }),
  );
}

const statCardStyle = {
  backgroundColor: "var(--bg-surface)",
  border: "1px solid var(--border-subtle)",
  borderRadius: "var(--radius-sm)",
  padding: "10px 14px",
  minWidth: "110px",
  display: "flex",
  flexDirection: "column" as const,
  gap: "2px",
};

const statLabelStyle = {
  fontSize: "11px",
  color: "var(--text-muted)",
  textTransform: "uppercase" as const,
  letterSpacing: "0.04em",
};

const statValueStyle = {
  fontSize: "18px",
  fontWeight: 700,
  fontFamily: "var(--font-mono)",
  color: "var(--text-primary)",
};

const badgeBaseStyle = {
  display: "inline-flex",
  alignItems: "center",
  gap: "4px",
  padding: "2px 8px",
  borderRadius: "999px",
  fontSize: "11px",
  fontWeight: 600,
  border: "1px solid var(--border-strong)",
  backgroundColor: "var(--bg-surface-elevated)",
  color: "var(--text-secondary)",
};

export function TrainingScreen({
  initialTab,
  initialFen,
  practiceFen,
  practiceGameId,
  practicePly,
  practiceQueue,
}: TrainingScreenProps = {}) {
  const [topTab, setTopTab] = useState<TopTab>(initialTab ?? "practice");
  const [freeBoardFen, setFreeBoardFen] = useState<string | null>(
    initialFen ?? null,
  );
  const [practiceView, setPracticeView] = useState<PracticeView>("home");
  const [statusFilter, setStatusFilter] = useState<"all" | PuzzleStatus>("all");
  const [newLimit, setNewLimit] = useState<number>(10);

  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [partialNotice, setPartialNotice] = useState<string | null>(null);

  const [stats, setStats] = useState<PuzzleStats | null>(null);
  const [queueItems, setQueueItems] = useState<SessionItem[]>([]);
  const [allPuzzles, setAllPuzzles] = useState<PuzzleRecord[]>([]);
  const [activeQueueIdx, setActiveQueueIdx] = useState(0);
  const [selectedLibraryPuzzleId, setSelectedLibraryPuzzleId] = useState<
    number | null
  >(null);

  // Backfill ("Create puzzles from my games") state
  const [creatingPuzzles, setCreatingPuzzles] = useState(false);
  const [createMessage, setCreateMessage] = useState<string | null>(null);
  const [createError, setCreateError] = useState<AppError | null>(null);

  // Deep-link single puzzle & Free practice / Practise all batch state
  const [targetedPuzzle, setTargetedPuzzle] = useState<PuzzleRecord | null>(
    null,
  );
  const [freePractice, setFreePractice] = useState<FreePracticeState | null>(
    null,
  );
  const [practiceBatch, setPracticeBatch] = useState<PracticePositionItem[]>(
    [],
  );
  const [practiceBatchIdx, setPracticeBatchIdx] = useState(0);
  const [practiceLookupBusy, setPracticeLookupBusy] = useState(false);

  // Solver state for the currently active graded puzzle
  const [currentFen, setCurrentFen] = useState<string>("");
  const [lastMove, setLastMove] = useState<readonly [cg.Key, cg.Key] | null>(
    null,
  );
  const [moveIndex, setMoveIndex] = useState(0);
  const [playedSans, setPlayedSans] = useState<string[]>([]);
  const [waitingOpponentReply, setWaitingOpponentReply] = useState(false);

  const [usedHint, setUsedHint] = useState(false);
  const [hintLevel, setHintLevel] = useState<0 | 1 | 2>(0);
  const [showedSolution, setShowedSolution] = useState(false);
  const [firstAttemptFailed, setFirstAttemptFailed] = useState(false);
  const [attemptRecorded, setAttemptRecorded] = useState(false);
  const [recording, setRecording] = useState(false);
  const [recordError, setRecordError] = useState<AppError | null>(null);
  const [attemptResult, setAttemptResult] = useState<AttemptResult | null>(
    null,
  );
  const [feedback, setFeedback] = useState<string | null>(null);
  const [feedbackKind, setFeedbackKind] = useState<
    "neutral" | "ok" | "warn" | "error"
  >("neutral");
  const [solutionViewPly, setSolutionViewPly] = useState<number | null>(null);

  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);
  const practiceReqIdRef = useRef(0);
  const replyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const attemptStartedAtRef = useRef<number>(Date.now());
  const sessionKeyRef = useRef<string>("");

  const clearReplyTimer = useCallback(() => {
    if (replyTimerRef.current !== null) {
      clearTimeout(replyTimerRef.current);
      replyTimerRef.current = null;
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      clearReplyTimer();
    };
  }, [clearReplyTimer]);

  const loadData = useCallback(
    async (limit: number, listFilter: "all" | PuzzleStatus) => {
      const reqId = ++reqIdRef.current;
      setLoading(true);
      setError(null);
      setPartialNotice(null);

      const [queueRes, statsRes, listRes] = await Promise.all([
        puzzlesDailyQueue(undefined, limit),
        puzzlesStats(),
        puzzlesList(listFilter === "all" ? null : listFilter),
      ]);

      if (!mountedRef.current || reqId !== reqIdRef.current) {
        return;
      }

      const failures: string[] = [];
      let loadedAny = false;

      if (queueRes.ok) {
        const items: SessionItem[] = queueRes.data.map((q: QueuedPuzzle) => ({
          bucket: q.bucket,
          puzzle: q.puzzle,
          isRepeat: false,
        }));
        setQueueItems(items);
        setActiveQueueIdx(0);
        loadedAny = true;
      } else {
        failures.push(`Daily queue: ${queueRes.error.message}`);
      }

      if (statsRes.ok) {
        setStats(statsRes.data);
        loadedAny = true;
      } else {
        failures.push(`Stats: ${statsRes.error.message}`);
      }

      if (listRes.ok) {
        setAllPuzzles(listRes.data);
        if (listRes.data.length > 0) {
          setSelectedLibraryPuzzleId((prev) =>
            prev !== null && listRes.data.some((p) => p.id === prev)
              ? prev
              : (listRes.data[0]?.id ?? null),
          );
        } else {
          setSelectedLibraryPuzzleId(null);
        }
        loadedAny = true;
      } else {
        failures.push(`Puzzle list: ${listRes.error.message}`);
      }

      if (!loadedAny) {
        const firstErr = !queueRes.ok
          ? queueRes.error
          : !statsRes.ok
            ? statsRes.error
            : !listRes.ok
              ? listRes.error
              : null;
        setError(firstErr);
      } else if (failures.length > 0) {
        setPartialNotice(failures.join(" · "));
      }

      setLoading(false);
    },
    [],
  );

  useEffect(() => {
    void loadData(newLimit, statusFilter);
  }, [loadData, newLimit, statusFilter]);

  // Open a target FEN by matching against active puzzles, falling back to Free practice.
  const openPracticeTarget = useCallback(
    async (item: PracticePositionItem) => {
      const targetFen = item.fen.trim();
      if (!targetFen) {
        return;
      }
      const reqId = ++practiceReqIdRef.current;
      setTopTab("practice");
      setPracticeLookupBusy(true);
      clearReplyTimer();

      const activeRes = await puzzlesList("active");
      if (!mountedRef.current || reqId !== practiceReqIdRef.current) {
        return;
      }
      setPracticeLookupBusy(false);

      const targetKey = normalizeFenKey(targetFen);
      const matched = activeRes.ok
        ? (activeRes.data.find((p) => normalizeFenKey(p.fen) === targetKey) ??
          null)
        : null;

      if (matched) {
        setFreePractice(null);
        setTargetedPuzzle(matched);
        setPracticeView("single-solver");
        return;
      }

      setTargetedPuzzle(null);
      setFreePractice({
        startFen: targetFen,
        currentFen: targetFen,
        history: [],
        orientation: orientationForFen(targetFen),
        gameId: item.gameId ?? null,
        ply: item.ply ?? null,
        label: item.label ?? null,
      });
      setPracticeView("single-solver");
    },
    [clearReplyTimer],
  );

  const openPracticeBatch = useCallback(
    (items: PracticePositionItem[]) => {
      const cleaned = items.filter((item) => item.fen.trim().length > 0);
      const first = cleaned[0];
      if (!first) {
        return;
      }
      setPracticeBatch(cleaned);
      setPracticeBatchIdx(0);
      void openPracticeTarget(first);
    },
    [openPracticeTarget],
  );

  // Apply deep-link props on mount / update.
  useEffect(() => {
    if (initialTab) {
      setTopTab(initialTab);
    }
    if (initialFen && initialFen.trim().length > 0) {
      setFreeBoardFen(initialFen.trim());
    }
  }, [initialTab, initialFen]);

  useEffect(() => {
    if (practiceQueue && practiceQueue.length > 0) {
      openPracticeBatch(practiceQueue);
      return;
    }
    if (practiceFen && practiceFen.trim().length > 0) {
      setPracticeBatch([]);
      setPracticeBatchIdx(0);
      void openPracticeTarget({
        fen: practiceFen,
        gameId: practiceGameId ?? null,
        ply: practicePly ?? null,
      });
    }
  }, [
    practiceFen,
    practiceGameId,
    practicePly,
    practiceQueue,
    openPracticeBatch,
    openPracticeTarget,
  ]);

  // Listen for `chesslab:navigate` events targeting Training.
  useEffect(() => {
    const onNavigateEvent = (event: Event) => {
      const detail = (event as CustomEvent<TrainingNavigateDetail>).detail;
      if (detail?.screen !== "training") {
        return;
      }
      if (detail.practiceQueue && detail.practiceQueue.length > 0) {
        openPracticeBatch(detail.practiceQueue);
        return;
      }
      if (detail.practiceFen && detail.practiceFen.trim().length > 0) {
        setPracticeBatch([]);
        setPracticeBatchIdx(0);
        void openPracticeTarget({
          fen: detail.practiceFen,
          gameId: detail.practiceGameId ?? null,
          ply: detail.practicePly ?? null,
        });
        return;
      }
      if (detail.fen && detail.fen.trim().length > 0) {
        setFreeBoardFen(detail.fen.trim());
        setTopTab(detail.tab === "practice" ? "practice" : "free-board");
        return;
      }
      if (detail.tab) {
        setTopTab(detail.tab);
      }
    };

    window.addEventListener("chesslab:navigate", onNavigateEvent);
    return () => {
      window.removeEventListener("chesslab:navigate", onNavigateEvent);
    };
  }, [openPracticeBatch, openPracticeTarget]);

  const activeSessionItem =
    practiceView === "queue-solver"
      ? (queueItems[activeQueueIdx] ?? null)
      : null;

  const activePuzzle: PuzzleRecord | null = useMemo(() => {
    if (practiceView === "queue-solver") {
      return activeSessionItem?.puzzle ?? null;
    }
    if (practiceView === "single-solver") {
      return freePractice ? null : targetedPuzzle;
    }
    if (practiceView === "all") {
      return (
        allPuzzles.find((p) => p.id === selectedLibraryPuzzleId) ??
        allPuzzles[0] ??
        null
      );
    }
    return null;
  }, [
    practiceView,
    activeSessionItem,
    freePractice,
    targetedPuzzle,
    allPuzzles,
    selectedLibraryPuzzleId,
  ]);

  const activeKey = activePuzzle
    ? `${practiceView}:${practiceView === "queue-solver" ? activeQueueIdx : practiceBatchIdx}:${activePuzzle.id}`
    : "";

  const resetSolverForPuzzle = useCallback(
    (puzzle: PuzzleRecord | null) => {
      clearReplyTimer();
      setCurrentFen(puzzle?.fen ?? "");
      setLastMove(null);
      setMoveIndex(0);
      setPlayedSans([]);
      setWaitingOpponentReply(false);
      setUsedHint(false);
      setHintLevel(0);
      setShowedSolution(false);
      setFirstAttemptFailed(false);
      setAttemptRecorded(false);
      setRecording(false);
      setRecordError(null);
      setAttemptResult(null);
      setFeedback(null);
      setFeedbackKind("neutral");
      setSolutionViewPly(null);
      attemptStartedAtRef.current = Date.now();
    },
    [clearReplyTimer],
  );

  useEffect(() => {
    if (sessionKeyRef.current !== activeKey) {
      sessionKeyRef.current = activeKey;
      resetSolverForPuzzle(activePuzzle);
    }
  }, [activeKey, activePuzzle, resetSolverForPuzzle]);

  const parsedSolution = useMemo(
    () => (activePuzzle ? parseSolutionJson(activePuzzle.solution_json) : null),
    [activePuzzle],
  );
  const parsedAccepted = useMemo(
    () =>
      activePuzzle
        ? parseAcceptedJson(activePuzzle.accepted_json)
        : { byPly: [], rootUci: [] },
    [activePuzzle],
  );
  const parsedExplanation = useMemo(
    () =>
      activePuzzle ? parseExplanationJson(activePuzzle.explanation_json) : null,
    [activePuzzle],
  );
  const solutionLine = useMemo(
    () =>
      activePuzzle && parsedSolution
        ? computeLineSan(activePuzzle.fen, parsedSolution.movesUci)
        : { steps: [], fens: [] },
    [activePuzzle, parsedSolution],
  );

  const themes = useMemo(
    () => parseThemes(activePuzzle?.themes ?? null),
    [activePuzzle],
  );

  const bucketCounts = useMemo(() => {
    let overdue = 0;
    let due = 0;
    let fresh = 0;
    for (const item of queueItems) {
      if (item.isRepeat) {
        continue;
      }
      if (item.bucket === "overdue") {
        overdue += 1;
      } else if (item.bucket === "due") {
        due += 1;
      } else {
        fresh += 1;
      }
    }
    return { overdue, due, new: fresh };
  }, [queueItems]);

  const totalSolverMoves = parsedSolution
    ? Math.min(6, Math.ceil(parsedSolution.movesUci.length / 2))
    : 0;
  const isLineSolved =
    parsedSolution !== null && moveIndex >= parsedSolution.movesUci.length;
  const isPuzzleActive = activePuzzle?.status === "active";
  const orientation: BoardOrientation = activePuzzle
    ? orientationForPuzzle(activePuzzle)
    : "white";

  const effectiveAttemptState = attemptResult?.next_state ?? activePuzzle?.sm2;

  const persistAttempt = useCallback(
    async (
      puzzle: PuzzleRecord,
      solved: boolean,
      hintFlag: boolean,
      showedSolFlag: boolean,
    ) => {
      if (puzzle.status !== "active") {
        return;
      }
      setAttemptRecorded(true);
      setRecording(true);
      setRecordError(null);
      const durationMs = Math.max(0, Date.now() - attemptStartedAtRef.current);
      const res = await puzzlesRecordAttempt({
        puzzle_id: puzzle.id,
        solved,
        used_hint: hintFlag,
        showed_solution: showedSolFlag,
        duration_ms: durationMs,
        today_iso: null,
      });

      if (!mountedRef.current) {
        return;
      }
      setRecording(false);

      if (!res.ok) {
        setRecordError(res.error);
        return;
      }

      const result = res.data;
      setAttemptResult(result);

      setAllPuzzles((prev) =>
        prev.map((p) =>
          p.id === puzzle.id ? { ...p, sm2: result.next_state } : p,
        ),
      );
      setTargetedPuzzle((prev) =>
        prev && prev.id === puzzle.id
          ? { ...prev, sm2: result.next_state }
          : prev,
      );
      setQueueItems((prev) => {
        const updated = prev.map((item) =>
          item.puzzle.id === puzzle.id
            ? { ...item, puzzle: { ...item.puzzle, sm2: result.next_state } }
            : item,
        );
        if (
          practiceView === "queue-solver" &&
          result.repeat_this_session &&
          !updated.some(
            (item, idx) => idx > activeQueueIdx && item.puzzle.id === puzzle.id,
          )
        ) {
          updated.push({
            bucket: activeSessionItem?.bucket ?? "due",
            puzzle: { ...puzzle, sm2: result.next_state },
            isRepeat: true,
          });
        }
        return updated;
      });

      const refreshedStats = await puzzlesStats();
      if (mountedRef.current && refreshedStats.ok) {
        setStats(refreshedStats.data);
      }
    },
    [practiceView, activeQueueIdx, activeSessionItem],
  );

  const handleUserMove = useCallback(
    (move: BoardMoveEvent) => {
      if (
        !activePuzzle ||
        !parsedSolution ||
        !isPuzzleActive ||
        isLineSolved ||
        showedSolution ||
        waitingOpponentReply
      ) {
        return;
      }

      playSound(classifyMoveSound(move.san));

      const acceptedMoves = getAcceptedMovesForIndex(
        parsedSolution,
        parsedAccepted,
        moveIndex,
      );
      const playedUci = move.uci.toLowerCase();
      const isCorrect = acceptedMoves.includes(playedUci);

      if (!isCorrect) {
        playSound("puzzle_wrong");
        setFeedback(
          `Not the best move (${move.san}). Try again or request a hint.`,
        );
        setFeedbackKind("error");
        if (!firstAttemptFailed) {
          setFirstAttemptFailed(true);
        }
        if (!attemptRecorded) {
          void persistAttempt(activePuzzle, false, usedHint, false);
        }
        return;
      }

      const nextFen = move.fen;
      const nextIndex = moveIndex + 1;
      setCurrentFen(nextFen);
      setLastMove([move.from, move.to]);
      setPlayedSans((prev) => [...prev, move.san]);
      setHintLevel(0);

      if (nextIndex >= parsedSolution.movesUci.length) {
        setMoveIndex(nextIndex);
        if (firstAttemptFailed) {
          setFeedback(
            "Line completed after an earlier wrong move. This attempt counts as a fail and will repeat this session.",
          );
          setFeedbackKind("warn");
        } else if (usedHint) {
          setFeedback("Solved with hint! Interval adjusted conservatively.");
          setFeedbackKind("warn");
        } else {
          playSound("puzzle_correct");
          setFeedback("Clean solve! Great tactic.");
          setFeedbackKind("ok");
        }
        if (!attemptRecorded) {
          void persistAttempt(activePuzzle, true, usedHint, false);
        }
        return;
      }

      const replyUci = parsedSolution.movesUci[nextIndex];
      if (!replyUci) {
        setMoveIndex(nextIndex);
        return;
      }

      setMoveIndex(nextIndex);
      setWaitingOpponentReply(true);
      setFeedback(`Good move (${move.san})! Playing opponent reply…`);
      setFeedbackKind("ok");

      replyTimerRef.current = setTimeout(() => {
        replyTimerRef.current = null;
        if (!mountedRef.current) {
          return;
        }
        const replyStep = applyUciMove(nextFen, replyUci);
        setWaitingOpponentReply(false);
        if (!replyStep) {
          setFeedback(
            "Could not apply the stored opponent reply automatically.",
          );
          setFeedbackKind("warn");
          return;
        }
        playSound(classifyMoveSound(replyStep.san));
        setCurrentFen(replyStep.fen);
        setLastMove([replyStep.from, replyStep.to]);
        setPlayedSans((prev) => [...prev, replyStep.san]);
        setMoveIndex(nextIndex + 1);
        setFeedback(`Opponent played ${replyStep.san}. Your turn!`);
        setFeedbackKind("neutral");
      }, 160);
    },
    [
      activePuzzle,
      parsedSolution,
      parsedAccepted,
      isPuzzleActive,
      isLineSolved,
      showedSolution,
      waitingOpponentReply,
      moveIndex,
      firstAttemptFailed,
      attemptRecorded,
      usedHint,
      persistAttempt,
    ],
  );

  const handleFreePracticeMove = useCallback((move: BoardMoveEvent) => {
    playSound(classifyMoveSound(move.san));
    setFreePractice((prev) => {
      if (!prev) {
        return prev;
      }
      return {
        ...prev,
        currentFen: move.fen,
        history: [
          ...prev.history,
          { fen: move.fen, san: move.san, from: move.from, to: move.to },
        ],
      };
    });
  }, []);

  const handleFreePracticeUndo = useCallback(() => {
    setFreePractice((prev) => {
      if (!prev || prev.history.length === 0) {
        return prev;
      }
      const nextHistory = prev.history.slice(0, -1);
      const last = nextHistory[nextHistory.length - 1];
      return {
        ...prev,
        currentFen: last?.fen ?? prev.startFen,
        history: nextHistory,
      };
    });
  }, []);

  const handleFreePracticeReset = useCallback(() => {
    setFreePractice((prev) =>
      prev ? { ...prev, currentFen: prev.startFen, history: [] } : prev,
    );
  }, []);

  const handleFreePracticeFlip = useCallback(() => {
    setFreePractice((prev) =>
      prev
        ? {
            ...prev,
            orientation: prev.orientation === "white" ? "black" : "white",
          }
        : prev,
    );
  }, []);

  const handleCreatePuzzlesFromGames = useCallback(async () => {
    if (creatingPuzzles) {
      return;
    }
    setCreatingPuzzles(true);
    setCreateMessage(null);
    setCreateError(null);
    const res = await identitiesRematch();
    if (!mountedRef.current) {
      return;
    }
    setCreatingPuzzles(false);
    if (!res.ok) {
      setCreateError(res.error);
      return;
    }
    const summary = res.data;
    if (summary.puzzles_created > 0) {
      setCreateMessage(
        `Created ${summary.puzzles_created} new puzzle${summary.puzzles_created === 1 ? "" : "s"} from your analysed games (${summary.games_checked} game${summary.games_checked === 1 ? "" : "s"} checked).`,
      );
    } else {
      setCreateMessage(
        `No new puzzles created (${summary.games_checked} game${summary.games_checked === 1 ? "" : "s"} checked). Make sure your games have been analysed and contain clear single-answer mistakes.`,
      );
    }
    await loadData(newLimit, statusFilter);
  }, [creatingPuzzles, loadData, newLimit, statusFilter]);

  const handleHint = useCallback(() => {
    if (
      !activePuzzle ||
      !parsedSolution ||
      !isPuzzleActive ||
      isLineSolved ||
      showedSolution
    ) {
      return;
    }
    const targetUci = parsedSolution.movesUci[moveIndex];
    if (!targetUci || targetUci.length < 4) {
      return;
    }
    setUsedHint(true);
    const nextLevel: 1 | 2 = hintLevel === 0 ? 1 : 2;
    setHintLevel(nextLevel);
    const fromSq = targetUci.slice(0, 2) as Square;
    let pieceLabel = "piece";
    try {
      const piece = new Chess(currentFen).get(fromSq);
      if (piece) {
        pieceLabel = PIECE_NAMES[piece.type] ?? "piece";
      }
    } catch {
      pieceLabel = "piece";
    }
    if (nextLevel === 1) {
      setFeedback(
        `Hint used: try moving your ${pieceLabel} on ${fromSq}. (Counts as hint-assisted.)`,
      );
    } else {
      const destSq = targetUci.slice(2, 4);
      setFeedback(
        `Full hint: move ${fromSq} → ${destSq}. (Counts as hint-assisted.)`,
      );
    }
    setFeedbackKind("warn");
  }, [
    activePuzzle,
    parsedSolution,
    isPuzzleActive,
    isLineSolved,
    showedSolution,
    moveIndex,
    hintLevel,
    currentFen,
  ]);

  const handleShowSolution = useCallback(() => {
    if (!activePuzzle || !parsedSolution || showedSolution) {
      return;
    }
    clearReplyTimer();
    setWaitingOpponentReply(false);
    setShowedSolution(true);
    setSolutionViewPly(0);
    setFeedback(
      isPuzzleActive
        ? "Solution revealed. This attempt counts as a fail and will repeat this session."
        : "Solution revealed (read-only: puzzle is not active).",
    );
    setFeedbackKind("error");
    if (isPuzzleActive && !attemptRecorded) {
      void persistAttempt(activePuzzle, false, usedHint, true);
    }
  }, [
    activePuzzle,
    parsedSolution,
    showedSolution,
    clearReplyTimer,
    isPuzzleActive,
    attemptRecorded,
    usedHint,
    persistAttempt,
  ]);

  const handleNextInQueue = useCallback(() => {
    if (activeQueueIdx + 1 < queueItems.length) {
      setActiveQueueIdx((idx) => idx + 1);
    }
  }, [activeQueueIdx, queueItems.length]);

  const handlePrevInQueue = useCallback(() => {
    if (activeQueueIdx > 0) {
      setActiveQueueIdx((idx) => idx - 1);
    }
  }, [activeQueueIdx]);

  const handleNextInBatch = useCallback(() => {
    const nextIdx = practiceBatchIdx + 1;
    const item = practiceBatch[nextIdx];
    if (item) {
      setPracticeBatchIdx(nextIdx);
      void openPracticeTarget(item);
    }
  }, [practiceBatchIdx, practiceBatch, openPracticeTarget]);

  const handlePrevInBatch = useCallback(() => {
    const prevIdx = practiceBatchIdx - 1;
    const item = practiceBatch[prevIdx];
    if (item) {
      setPracticeBatchIdx(prevIdx);
      void openPracticeTarget(item);
    }
  }, [practiceBatchIdx, practiceBatch, openPracticeTarget]);

  const handleOpenInFreeBoard = useCallback((fen: string) => {
    setFreeBoardFen(fen);
    setTopTab("free-board");
  }, []);

  const handleBackToHome = useCallback(() => {
    clearReplyTimer();
    setFreePractice(null);
    setTargetedPuzzle(null);
    setPracticeBatch([]);
    setPracticeBatchIdx(0);
    setPracticeView("home");
  }, [clearReplyTimer]);

  const displayFen = useMemo(() => {
    if (
      showedSolution &&
      solutionViewPly !== null &&
      solutionLine.fens[solutionViewPly]
    ) {
      return solutionLine.fens[solutionViewPly] ?? currentFen;
    }
    return currentFen || activePuzzle?.fen || "";
  }, [
    showedSolution,
    solutionViewPly,
    solutionLine.fens,
    currentFen,
    activePuzzle,
  ]);

  const hintShapes = useMemo<DrawShape[]>(() => {
    if (showedSolution || isLineSolved || hintLevel === 0 || !parsedSolution) {
      return [];
    }
    const targetUci = parsedSolution.movesUci[moveIndex];
    if (!targetUci || targetUci.length < 4) {
      return [];
    }
    const fromSq = targetUci.slice(0, 2) as cg.Key;
    return [{ orig: fromSq, brush: "yellow" }];
  }, [showedSolution, isLineSolved, hintLevel, parsedSolution, moveIndex]);

  const bestMoveArrow = useMemo(() => {
    if (!parsedSolution) {
      return null;
    }
    if (showedSolution && solutionViewPly !== null) {
      return parsedSolution.movesUci[solutionViewPly] ?? null;
    }
    if (!isLineSolved && hintLevel === 2) {
      return parsedSolution.movesUci[moveIndex] ?? null;
    }
    return null;
  }, [
    parsedSolution,
    showedSolution,
    solutionViewPly,
    isLineSolved,
    hintLevel,
    moveIndex,
  ]);

  const showExplanation =
    showedSolution || isLineSolved || firstAttemptFailed || !isPuzzleActive;
  const zeroPuzzlesExist =
    !loading &&
    !error &&
    queueItems.length === 0 &&
    allPuzzles.length === 0 &&
    (stats === null ||
      (stats.active_puzzles === 0 && stats.suspended_puzzles === 0));

  const dueCount = queueItems.length;

  const currentSolverStep = Math.min(
    totalSolverMoves,
    Math.floor(moveIndex / 2) + (isLineSolved ? 0 : 1),
  );

  const acceptedAlternatives = useMemo(() => {
    if (!parsedSolution) {
      return [];
    }
    return getAcceptedMovesForIndex(parsedSolution, parsedAccepted, 0);
  }, [parsedSolution, parsedAccepted]);

  const displayBoardReadOnly =
    !isPuzzleActive || isLineSolved || showedSolution || waitingOpponentReply;

  const freePracticeLastMove = useMemo<readonly [cg.Key, cg.Key] | null>(() => {
    if (!freePractice || freePractice.history.length === 0) {
      return null;
    }
    const last = freePractice.history[freePractice.history.length - 1];
    return last ? [last.from, last.to] : null;
  }, [freePractice]);

  const renderDetailsPanel = () => (
    <details
      className="card"
      style={{ padding: "12px 16px" }}
      data-testid="training-details"
    >
      <summary
        style={{
          cursor: "pointer",
          fontWeight: 600,
          fontSize: "13px",
          color: "var(--text-secondary)",
        }}
      >
        Details
      </summary>
      <div
        style={{
          display: "flex",
          flexDirection: "column",
          gap: "12px",
          marginTop: "12px",
        }}
      >
        <section
          aria-label="Puzzle statistics"
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "10px",
          }}
        >
          <div style={statCardStyle}>
            <span style={statLabelStyle}>Queue Breakdown</span>
            <span
              style={{
                fontSize: "13px",
                fontWeight: 600,
                fontFamily: "var(--font-mono)",
              }}
            >
              Overdue {bucketCounts.overdue} · Due {bucketCounts.due} · New{" "}
              {bucketCounts.new}
            </span>
          </div>
          <div style={statCardStyle}>
            <span style={statLabelStyle}>Active Puzzles</span>
            <span style={statValueStyle}>{stats?.active_puzzles ?? "—"}</span>
          </div>
          <div style={statCardStyle}>
            <span style={statLabelStyle}>First-Try Clean Rate</span>
            <span style={statValueStyle}>{formatSuccessRate(stats)}</span>
            <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
              {stats && stats.first_tries > 0
                ? `${stats.first_try_clean_solves} / ${stats.first_tries} first tries`
                : "No attempts yet"}
            </span>
          </div>
          <div style={statCardStyle}>
            <span style={statLabelStyle}>Total Attempts</span>
            <span style={statValueStyle}>{stats?.total_attempts ?? "—"}</span>
          </div>
          <div style={statCardStyle}>
            <span style={statLabelStyle}>Suspended</span>
            <span style={statValueStyle}>
              {stats?.suspended_puzzles ?? "—"}
            </span>
          </div>
        </section>

        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: "10px",
            flexWrap: "wrap",
          }}
        >
          <label
            htmlFor="training-new-limit"
            style={{ fontSize: "12px", color: "var(--text-secondary)" }}
          >
            New/day
          </label>
          <select
            id="training-new-limit"
            value={newLimit}
            onChange={(e) => setNewLimit(Number(e.target.value))}
            style={{
              backgroundColor: "var(--bg-surface-elevated)",
              border: "1px solid var(--border-strong)",
              borderRadius: "var(--radius-sm)",
              padding: "4px 8px",
              fontSize: "12px",
            }}
          >
            {NEW_LIMIT_OPTIONS.map((opt) => (
              <option key={opt} value={opt}>
                {opt}
              </option>
            ))}
          </select>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadData(newLimit, statusFilter)}
            disabled={loading}
          >
            Refresh
          </button>
          {allPuzzles.length > 0 && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setPracticeView("all")}
            >
              Browse All Puzzles ({allPuzzles.length})
            </button>
          )}
        </div>

        <p
          className="card-text"
          style={{ fontSize: "12px", color: "var(--text-muted)", margin: 0 }}
        >
          Scheduling uses SM-2 spaced repetition (ease, interval, lapses, and
          due dates).
        </p>
      </div>
    </details>
  );

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Training</h1>
          <p className="screen-subtitle">
            Solve tactics taken directly from your own analysed mistakes.
          </p>
        </div>
      </header>

      {/* Top-level tabs: Practice | Free board */}
      <div
        role="tablist"
        aria-label="Training sections"
        className="licence-tabs"
        style={{ marginBottom: 0 }}
      >
        <button
          type="button"
          role="tab"
          aria-selected={topTab === "practice"}
          className="licence-tab"
          onClick={() => setTopTab("practice")}
        >
          Practice
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={topTab === "free-board"}
          className="licence-tab"
          onClick={() => setTopTab("free-board")}
        >
          Free board
        </button>
      </div>

      {topTab === "free-board" ? (
        <PositionExplorerScreen initialFen={freeBoardFen} />
      ) : (
        <>
          {partialNotice && (
            <ScreenStateView
              kind="partial"
              title="Some training data could not be loaded"
              message={partialNotice}
              action={
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => void loadData(newLimit, statusFilter)}
                >
                  Retry
                </button>
              }
            />
          )}

          {loading && !practiceLookupBusy && (
            <ScreenStateView
              kind="loading"
              title="Loading training queue"
              message="Fetching daily SM-2 puzzles and puzzle statistics locally."
            />
          )}

          {practiceLookupBusy && (
            <ScreenStateView
              kind="loading"
              title="Opening position"
              message="Checking whether this position has a graded puzzle."
            />
          )}

          {!loading && error && practiceView !== "single-solver" && (
            <ScreenStateView
              kind="error"
              title="Could not load training puzzles"
              message={error.message}
              error={error}
              action={
                <button
                  type="button"
                  className="btn"
                  onClick={() => void loadData(newLimit, statusFilter)}
                >
                  Retry
                </button>
              }
            />
          )}

          {/* Clean Practice Home */}
          {!loading &&
            !error &&
            !practiceLookupBusy &&
            practiceView === "home" && (
              <>
                <section
                  className="card"
                  style={{
                    padding: "20px",
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                  }}
                >
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: "12px",
                      flexWrap: "wrap",
                    }}
                  >
                    <button
                      type="button"
                      className="btn btn-primary"
                      disabled={dueCount === 0}
                      onClick={() => {
                        setActiveQueueIdx(0);
                        setPracticeView("queue-solver");
                      }}
                    >
                      {`Practise now (${dueCount} due)`}
                    </button>

                    <button
                      type="button"
                      className="btn"
                      disabled={creatingPuzzles}
                      onClick={() => void handleCreatePuzzlesFromGames()}
                    >
                      {creatingPuzzles
                        ? "Creating puzzles…"
                        : "Create puzzles from my games"}
                    </button>
                  </div>

                  {dueCount === 0 && !zeroPuzzlesExist && (
                    <p
                      className="card-text"
                      style={{
                        margin: 0,
                        fontSize: "13px",
                        color: "var(--text-muted)",
                      }}
                    >
                      No puzzles are due right now. You are all caught up for
                      today.
                    </p>
                  )}

                  {dueCount === 0 && zeroPuzzlesExist && (
                    <p
                      className="card-text"
                      style={{
                        margin: 0,
                        fontSize: "13px",
                        color: "var(--text-muted)",
                      }}
                    >
                      No puzzles are due yet. Analyse your games and click{" "}
                      <strong>Create puzzles from my games</strong> to build
                      your queue.
                    </p>
                  )}

                  {createMessage && (
                    <div
                      role="status"
                      style={{
                        padding: "10px 12px",
                        borderRadius: "var(--radius-sm)",
                        border: "1px solid var(--accent-border)",
                        backgroundColor: "var(--accent-soft)",
                        fontSize: "13px",
                      }}
                    >
                      {createMessage}
                    </div>
                  )}

                  {createError && (
                    <ScreenStateView
                      kind="error"
                      title="Could not create puzzles"
                      message={createError.message}
                      error={createError}
                    />
                  )}
                </section>

                {renderDetailsPanel()}

                {zeroPuzzlesExist && (
                  <ScreenStateView
                    kind="empty"
                    title="No puzzles generated yet"
                    message="CHESSLAB creates puzzles only from verified mistakes in your analysed games: your moves with expected-score loss ≥ 0.10 or a missed win are re-checked at 4× search nodes with MultiPV 3. Moves within 0.02 of best are accepted, ambiguous positions (>2 qualifying moves or a rival within 0.10) are rejected, and clear tactics extend up to 6 solver moves. Import and analyse games to populate your daily SM-2 queue."
                    action={
                      <div className="btn-group">
                        <button
                          type="button"
                          className="btn btn-primary"
                          onClick={() => navigateToScreen("import")}
                        >
                          Import Games
                        </button>
                        <button
                          type="button"
                          className="btn"
                          onClick={() => navigateToScreen("library")}
                        >
                          Open Library
                        </button>
                      </div>
                    }
                  />
                )}
              </>
            )}

          {/* Back bar when inside solver or catalog view */}
          {!practiceLookupBusy && practiceView !== "home" && (
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: "10px",
                flexWrap: "wrap",
              }}
            >
              <button
                type="button"
                className="btn btn-compact"
                onClick={handleBackToHome}
              >
                ← Back to Practice home
              </button>

              {practiceView === "single-solver" && practiceBatch.length > 1 && (
                <div
                  style={{ display: "flex", alignItems: "center", gap: "8px" }}
                >
                  <button
                    type="button"
                    className="btn btn-compact"
                    disabled={practiceBatchIdx === 0}
                    onClick={handlePrevInBatch}
                  >
                    Previous
                  </button>
                  <span
                    className="mono"
                    style={{ fontSize: "12px", color: "var(--text-muted)" }}
                  >
                    {practiceBatchIdx + 1} / {practiceBatch.length}
                  </span>
                  <button
                    type="button"
                    className="btn btn-primary btn-compact"
                    disabled={practiceBatchIdx + 1 >= practiceBatch.length}
                    onClick={handleNextInBatch}
                  >
                    Next position
                  </button>
                </div>
              )}
            </div>
          )}

          {/* Free practice fallback (multiple good answers — NOT graded) */}
          {!practiceLookupBusy &&
            practiceView === "single-solver" &&
            freePractice && (
              <section
                aria-label="Free practice"
                className="board-workspace"
                data-testid="free-practice-view"
              >
                <div className="card" style={{ padding: "16px" }}>
                  <div
                    className="inline-banner"
                    role="status"
                    style={{ marginBottom: "12px" }}
                  >
                    <span>{FREE_PRACTICE_BANNER}</span>
                  </div>

                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      gap: "8px",
                      marginBottom: "10px",
                      flexWrap: "wrap",
                    }}
                  >
                    <span style={{ fontWeight: 700, fontSize: "14px" }}>
                      {freePractice.label ?? "Free practice"}
                    </span>
                    <span style={badgeBaseStyle}>
                      {orientationForFen(freePractice.currentFen) === "black"
                        ? "Black to move"
                        : "White to move"}
                    </span>
                  </div>

                  <ChessBoard
                    fen={freePractice.currentFen}
                    orientation={freePractice.orientation}
                    readOnly={false}
                    lastMove={freePracticeLastMove}
                    ariaLabel="Free practice board"
                    onMove={handleFreePracticeMove}
                  />

                  <div
                    className="btn-group"
                    style={{ marginTop: "12px", width: "100%" }}
                  >
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={handleFreePracticeUndo}
                      disabled={freePractice.history.length === 0}
                    >
                      Undo move
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={handleFreePracticeReset}
                      disabled={freePractice.history.length === 0}
                    >
                      Reset position
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={handleFreePracticeFlip}
                    >
                      Flip board
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() =>
                        handleOpenInFreeBoard(freePractice.currentFen)
                      }
                    >
                      Open in Free board
                    </button>
                  </div>
                </div>

                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                    minWidth: 0,
                  }}
                >
                  <div className="card" style={{ padding: "16px" }}>
                    <h2 className="card-title">Moves tried</h2>
                    <p className="card-text" style={{ fontSize: "13px" }}>
                      {freePractice.history.length > 0
                        ? freePractice.history.map((h) => h.san).join(" ")
                        : "Try any legal move on the board to explore ideas."}
                    </p>
                  </div>

                  {freePractice.gameId !== null && (
                    <div className="card" style={{ padding: "16px" }}>
                      <h2 className="card-title">Source game</h2>
                      <button
                        type="button"
                        className="btn btn-compact"
                        onClick={() =>
                          navigateToSource(
                            freePractice.gameId as number,
                            freePractice.ply,
                          )
                        }
                      >
                        Open Game #{freePractice.gameId}
                        {freePractice.ply !== null
                          ? ` (ply ${freePractice.ply})`
                          : ""}{" "}
                        in Review
                      </button>
                    </div>
                  )}
                </div>
              </section>
            )}

          {/* All Puzzles Catalog */}
          {!loading && !error && practiceView === "all" && (
            <section className="card" style={{ padding: "14px 16px" }}>
              <div
                style={{
                  display: "flex",
                  alignItems: "center",
                  justifyContent: "space-between",
                  gap: "12px",
                  flexWrap: "wrap",
                  marginBottom: "10px",
                }}
              >
                <h2 className="card-title" style={{ margin: 0 }}>
                  Puzzle Catalog
                </h2>
                <div
                  style={{ display: "flex", alignItems: "center", gap: "8px" }}
                >
                  <label
                    htmlFor="puzzle-status-filter"
                    style={{ fontSize: "12px", color: "var(--text-secondary)" }}
                  >
                    Status
                  </label>
                  <select
                    id="puzzle-status-filter"
                    value={statusFilter}
                    onChange={(e) =>
                      setStatusFilter(e.target.value as "all" | PuzzleStatus)
                    }
                    style={{
                      backgroundColor: "var(--bg-surface-elevated)",
                      border: "1px solid var(--border-strong)",
                      borderRadius: "var(--radius-sm)",
                      padding: "4px 8px",
                      fontSize: "12px",
                    }}
                  >
                    <option value="all">All</option>
                    <option value="active">Active</option>
                    <option value="suspended">Suspended</option>
                    <option value="invalid">Invalid</option>
                  </select>
                </div>
              </div>

              {allPuzzles.length === 0 ? (
                <p className="card-text">
                  No puzzles match the selected status filter.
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
                          textAlign: "left",
                          color: "var(--text-muted)",
                          borderBottom: "1px solid var(--border-subtle)",
                        }}
                      >
                        <th style={{ padding: "6px 8px" }}>ID</th>
                        <th style={{ padding: "6px 8px" }}>Side</th>
                        <th style={{ padding: "6px 8px" }}>Difficulty</th>
                        <th style={{ padding: "6px 8px" }}>Status</th>
                        <th style={{ padding: "6px 8px" }}>Next Review</th>
                        <th style={{ padding: "6px 8px" }}>Lapses</th>
                        <th style={{ padding: "6px 8px" }}>Ease</th>
                        <th style={{ padding: "6px 8px" }}>Source</th>
                      </tr>
                    </thead>
                    <tbody>
                      {allPuzzles.map((p) => {
                        const isSelected = activePuzzle?.id === p.id;
                        return (
                          <tr
                            key={p.id}
                            style={{
                              borderBottom: "1px solid var(--border-subtle)",
                              backgroundColor: isSelected
                                ? "var(--bg-active)"
                                : "transparent",
                            }}
                          >
                            <td style={{ padding: "6px 8px" }}>
                              <button
                                type="button"
                                className="btn btn-compact"
                                onClick={() => setSelectedLibraryPuzzleId(p.id)}
                              >
                                #{p.id}
                              </button>
                            </td>
                            <td style={{ padding: "6px 8px" }}>
                              {p.side === "black" ? "Black" : "White"}
                            </td>
                            <td className="mono" style={{ padding: "6px 8px" }}>
                              {formatDifficulty(p.difficulty)}
                            </td>
                            <td style={{ padding: "6px 8px" }}>
                              <span style={badgeBaseStyle}>{p.status}</span>
                            </td>
                            <td className="mono" style={{ padding: "6px 8px" }}>
                              {p.sm2.due_date ?? "Today (new)"}
                            </td>
                            <td className="mono" style={{ padding: "6px 8px" }}>
                              {p.sm2.lapses}
                            </td>
                            <td className="mono" style={{ padding: "6px 8px" }}>
                              {p.sm2.ease.toFixed(2)}
                            </td>
                            <td style={{ padding: "6px 8px" }}>
                              {p.source_game_id !== null ? (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  onClick={() =>
                                    navigateToSource(
                                      p.source_game_id as number,
                                      p.source_ply,
                                    )
                                  }
                                >
                                  Game #{p.source_game_id}
                                  {p.source_ply !== null
                                    ? ` · p${p.source_ply}`
                                    : ""}
                                </button>
                              ) : (
                                "—"
                              )}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </div>
              )}
            </section>
          )}

          {!loading &&
            !error &&
            !zeroPuzzlesExist &&
            practiceView === "queue-solver" &&
            queueItems.length === 0 && (
              <ScreenStateView
                kind="empty"
                title="Daily queue complete"
                message="No overdue, due, or new puzzles remain for today's limit. Check Details to browse all puzzles."
                action={
                  <button
                    type="button"
                    className="btn"
                    onClick={() => setPracticeView("all")}
                  >
                    Browse All Puzzles
                  </button>
                }
              />
            )}

          {/* Interactive Graded Solver */}
          {!practiceLookupBusy &&
            activePuzzle &&
            (practiceView === "queue-solver" ||
              practiceView === "single-solver" ||
              practiceView === "all") && (
              <section aria-label="Puzzle solver" className="board-workspace">
                <div className="card" style={{ padding: "16px" }}>
                  <div
                    style={{
                      display: "flex",
                      alignItems: "center",
                      justifyContent: "space-between",
                      gap: "8px",
                      marginBottom: "10px",
                      flexWrap: "wrap",
                    }}
                  >
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        gap: "8px",
                      }}
                    >
                      <span style={{ fontWeight: 700, fontSize: "14px" }}>
                        Puzzle #{activePuzzle.id}
                      </span>
                      <span style={badgeBaseStyle}>
                        {orientation === "black"
                          ? "Black to move"
                          : "White to move"}
                      </span>
                      {activeSessionItem && (
                        <span
                          style={{
                            ...badgeBaseStyle,
                            borderColor:
                              activeSessionItem.bucket === "overdue"
                                ? "var(--status-error-border)"
                                : activeSessionItem.bucket === "due"
                                  ? "var(--status-warn-border)"
                                  : "var(--status-info-border)",
                            color:
                              activeSessionItem.bucket === "overdue"
                                ? "var(--status-error)"
                                : activeSessionItem.bucket === "due"
                                  ? "var(--status-warn)"
                                  : "var(--status-info)",
                          }}
                        >
                          {activeSessionItem.isRepeat
                            ? "Repeat"
                            : BUCKET_LABELS[activeSessionItem.bucket]}
                        </span>
                      )}
                    </div>
                    {practiceView === "queue-solver" && (
                      <span
                        className="mono"
                        style={{ fontSize: "12px", color: "var(--text-muted)" }}
                      >
                        {activeQueueIdx + 1} / {queueItems.length}
                      </span>
                    )}
                  </div>

                  {!parsedSolution ? (
                    <ScreenStateView
                      kind="error"
                      title="Invalid puzzle payload"
                      message="This puzzle's solution JSON could not be parsed."
                    />
                  ) : (
                    <ChessBoard
                      fen={displayFen}
                      orientation={orientation}
                      readOnly={displayBoardReadOnly}
                      movableColor={orientation}
                      lastMove={lastMove}
                      bestMove={bestMoveArrow}
                      autoShapes={hintShapes}
                      ariaLabel={`Training puzzle ${activePuzzle.id} board`}
                      onMove={handleUserMove}
                    />
                  )}

                  <div
                    className="btn-group"
                    style={{ marginTop: "12px", width: "100%" }}
                  >
                    <button
                      type="button"
                      className="btn"
                      onClick={handleHint}
                      disabled={
                        !isPuzzleActive ||
                        !parsedSolution ||
                        isLineSolved ||
                        showedSolution
                      }
                    >
                      {hintLevel === 1 ? "Stronger Hint" : "Hint"}
                    </button>
                    <button
                      type="button"
                      className="btn"
                      onClick={handleShowSolution}
                      disabled={
                        !parsedSolution || showedSolution || isLineSolved
                      }
                    >
                      Show solution
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => resetSolverForPuzzle(activePuzzle)}
                      disabled={!parsedSolution}
                    >
                      Reset board
                    </button>
                  </div>

                  {practiceView === "queue-solver" && queueItems.length > 1 && (
                    <div
                      style={{
                        display: "flex",
                        justifyContent: "space-between",
                        gap: "8px",
                        marginTop: "12px",
                        paddingTop: "10px",
                        borderTop: "1px solid var(--border-subtle)",
                      }}
                    >
                      <button
                        type="button"
                        className="btn btn-compact"
                        onClick={handlePrevInQueue}
                        disabled={activeQueueIdx === 0}
                      >
                        Previous
                      </button>
                      <button
                        type="button"
                        className="btn btn-primary btn-compact"
                        onClick={handleNextInQueue}
                        disabled={activeQueueIdx + 1 >= queueItems.length}
                      >
                        Next puzzle
                      </button>
                    </div>
                  )}
                </div>

                <div
                  style={{
                    display: "flex",
                    flexDirection: "column",
                    gap: "14px",
                    minWidth: 0,
                  }}
                >
                  {/* Feedback / Status Banner */}
                  {feedback && (
                    <div
                      role={feedbackKind === "error" ? "alert" : "status"}
                      style={{
                        padding: "12px 14px",
                        borderRadius: "var(--radius-sm)",
                        border: `1px solid ${
                          feedbackKind === "ok"
                            ? "var(--accent-border)"
                            : feedbackKind === "warn"
                              ? "var(--status-warn-border)"
                              : feedbackKind === "error"
                                ? "var(--status-error-border)"
                                : "var(--border-subtle)"
                        }`,
                        backgroundColor:
                          feedbackKind === "ok"
                            ? "var(--accent-soft)"
                            : feedbackKind === "warn"
                              ? "var(--status-warn-soft)"
                              : feedbackKind === "error"
                                ? "var(--status-error-soft)"
                                : "var(--bg-surface-elevated)",
                        fontSize: "13px",
                      }}
                    >
                      {feedback}
                      {recording && (
                        <span
                          style={{
                            marginLeft: "8px",
                            color: "var(--text-muted)",
                          }}
                        >
                          Saving attempt…
                        </span>
                      )}
                    </div>
                  )}

                  {recordError && (
                    <ScreenStateView
                      kind="error"
                      title="Failed to save attempt"
                      message={recordError.message}
                      error={recordError}
                    />
                  )}

                  {!isPuzzleActive && (
                    <div className="inline-banner" role="status">
                      <span>
                        This puzzle is <strong>{activePuzzle.status}</strong>{" "}
                        (for example, its source game may be in the Recycle Bin)
                        and is read-only.
                      </span>
                    </div>
                  )}

                  {/* Progress & Solution Steps */}
                  <div className="card" style={{ padding: "16px" }}>
                    <div
                      style={{
                        display: "flex",
                        alignItems: "center",
                        justifyContent: "space-between",
                        gap: "10px",
                        marginBottom: "8px",
                      }}
                    >
                      <h2 className="card-title" style={{ margin: 0 }}>
                        Line Progress
                      </h2>
                      <span
                        className="mono"
                        style={{ fontSize: "12px", color: "var(--text-muted)" }}
                      >
                        {parsedSolution
                          ? isLineSolved
                            ? `Completed (${totalSolverMoves} / ${totalSolverMoves})`
                            : `Move ${currentSolverStep} of ${totalSolverMoves}`
                          : "—"}
                      </span>
                    </div>

                    <p className="card-text" style={{ fontSize: "13px" }}>
                      {playedSans.length > 0
                        ? playedSans.join(" ")
                        : "Find the strongest move on the board."}
                    </p>

                    {showedSolution && solutionLine.steps.length > 0 && (
                      <div
                        style={{
                          marginTop: "12px",
                          paddingTop: "10px",
                          borderTop: "1px solid var(--border-subtle)",
                        }}
                      >
                        <div
                          style={{
                            fontSize: "12px",
                            fontWeight: 600,
                            color: "var(--text-secondary)",
                            marginBottom: "6px",
                          }}
                        >
                          Solution line (click a move to inspect):
                        </div>
                        <div
                          style={{
                            display: "flex",
                            flexWrap: "wrap",
                            gap: "6px",
                          }}
                        >
                          <button
                            type="button"
                            className="btn btn-compact"
                            aria-pressed={solutionViewPly === 0}
                            onClick={() => setSolutionViewPly(0)}
                          >
                            Start
                          </button>
                          {solutionLine.steps.map((step) => (
                            <button
                              key={step.key}
                              type="button"
                              className="btn btn-compact mono"
                              aria-pressed={solutionViewPly === step.ply}
                              onClick={() => setSolutionViewPly(step.ply)}
                            >
                              {step.isSolver ? "You: " : "Opp: "}
                              {step.san}
                            </button>
                          ))}
                        </div>
                        {acceptedAlternatives.length > 1 && (
                          <p
                            className="mono"
                            style={{
                              fontSize: "12px",
                              color: "var(--text-muted)",
                              margin: "8px 0 0",
                            }}
                          >
                            Accepted first moves:{" "}
                            {acceptedAlternatives.join(", ")}
                          </p>
                        )}
                      </div>
                    )}

                    {attemptResult && (
                      <div
                        style={{
                          marginTop: "12px",
                          paddingTop: "10px",
                          borderTop: "1px solid var(--border-subtle)",
                          fontSize: "13px",
                        }}
                      >
                        <strong>Recorded outcome:</strong>{" "}
                        {attemptResult.outcome === "clean_success"
                          ? "Clean success"
                          : attemptResult.outcome === "hint_success"
                            ? "Success with hint"
                            : "Fail"}
                        {attemptResult.repeat_this_session
                          ? " · Scheduled to repeat this session"
                          : ""}
                      </div>
                    )}
                  </div>

                  {/* Explanation Panel */}
                  {showExplanation && (
                    <div className="card" style={{ padding: "16px" }}>
                      <h2 className="card-title">Explanation</h2>
                      {!parsedExplanation ? (
                        <p className="card-text">
                          No explanation was stored for this puzzle.
                        </p>
                      ) : parsedExplanation.rawText ? (
                        <p className="card-text">{parsedExplanation.rawText}</p>
                      ) : (
                        <dl className="diag-list">
                          {parsedExplanation.played && (
                            <>
                              <dt>Played</dt>
                              <dd>{parsedExplanation.played}</dd>
                            </>
                          )}
                          {parsedExplanation.recommended && (
                            <>
                              <dt>Recommended</dt>
                              <dd>{parsedExplanation.recommended}</dd>
                            </>
                          )}
                          {parsedExplanation.why_weaker && (
                            <>
                              <dt>Why weaker</dt>
                              <dd>{parsedExplanation.why_weaker}</dd>
                            </>
                          )}
                          {parsedExplanation.opponent_line_san && (
                            <>
                              <dt>Opponent line</dt>
                              <dd>{parsedExplanation.opponent_line_san}</dd>
                            </>
                          )}
                          {parsedExplanation.missed_idea && (
                            <>
                              <dt>Idea missed</dt>
                              <dd>{parsedExplanation.missed_idea}</dd>
                            </>
                          )}
                          {parsedExplanation.position_change && (
                            <>
                              <dt>Position change</dt>
                              <dd>{parsedExplanation.position_change}</dd>
                            </>
                          )}
                          {parsedExplanation.lesson && (
                            <>
                              <dt>What to learn</dt>
                              <dd>{parsedExplanation.lesson}</dd>
                            </>
                          )}
                        </dl>
                      )}
                    </div>
                  )}

                  {/* Collapsible scheduling details & SM-2 counters */}
                  <details className="card" style={{ padding: "12px 16px" }}>
                    <summary
                      style={{
                        cursor: "pointer",
                        fontWeight: 600,
                        fontSize: "13px",
                        color: "var(--text-secondary)",
                      }}
                    >
                      Details
                    </summary>
                    <dl className="diag-list" style={{ marginTop: "12px" }}>
                      <dt>Queue Breakdown</dt>
                      <dd>
                        Overdue {bucketCounts.overdue} · Due {bucketCounts.due}{" "}
                        · New {bucketCounts.new}
                      </dd>
                      <dt>Difficulty</dt>
                      <dd>{formatDifficulty(activePuzzle.difficulty)}</dd>
                      <dt>Status</dt>
                      <dd>{activePuzzle.status}</dd>
                      <dt>Next review</dt>
                      <dd>
                        {effectiveAttemptState?.due_date ?? "Today (new)"}
                      </dd>
                      <dt>Interval</dt>
                      <dd>
                        {effectiveAttemptState?.interval_days ?? 0} day(s)
                      </dd>
                      <dt>Repetitions</dt>
                      <dd>{effectiveAttemptState?.repetitions ?? 0}</dd>
                      <dt>Lapses</dt>
                      <dd>{effectiveAttemptState?.lapses ?? 0}</dd>
                      <dt>Ease</dt>
                      <dd>
                        {effectiveAttemptState
                          ? effectiveAttemptState.ease.toFixed(2)
                          : "—"}
                      </dd>
                      <dt>Active puzzles</dt>
                      <dd>{stats?.active_puzzles ?? "—"}</dd>
                      <dt>Suspended puzzles</dt>
                      <dd>{stats?.suspended_puzzles ?? "—"}</dd>
                      <dt>First tries</dt>
                      <dd>{stats?.first_tries ?? "—"}</dd>
                      <dt>Attempts (all active)</dt>
                      <dd>{stats?.total_attempts ?? "—"}</dd>
                      <dt>First-try clean rate</dt>
                      <dd>{formatSuccessRate(stats)}</dd>
                      <dt>Themes</dt>
                      <dd>{themes.length > 0 ? themes.join(", ") : "—"}</dd>
                      <dt>Source game</dt>
                      <dd>
                        {activePuzzle.source_game_id !== null ? (
                          <button
                            type="button"
                            className="btn btn-compact"
                            onClick={() =>
                              navigateToSource(
                                activePuzzle.source_game_id as number,
                                activePuzzle.source_ply,
                              )
                            }
                          >
                            Open Game #{activePuzzle.source_game_id}
                            {activePuzzle.source_ply !== null
                              ? ` (ply ${activePuzzle.source_ply})`
                              : ""}{" "}
                            in Review
                          </button>
                        ) : (
                          "—"
                        )}
                      </dd>
                    </dl>
                  </details>
                </div>
              </section>
            )}
        </>
      )}
    </div>
  );
}
