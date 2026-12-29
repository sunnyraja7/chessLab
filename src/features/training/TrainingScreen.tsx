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
  type PuzzleRecord,
  type PuzzleStats,
  type PuzzleStatus,
  puzzlesDailyQueue,
  puzzlesList,
  puzzlesRecordAttempt,
  puzzlesStats,
  type QueuedPuzzle,
} from "../../lib/ipc";
import {
  type BoardMoveEvent,
  type BoardOrientation,
  ChessBoard,
} from "../board";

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

function orientationForPuzzle(puzzle: PuzzleRecord): BoardOrientation {
  if (puzzle.side.toLowerCase() === "black") {
    return "black";
  }
  if (puzzle.side.toLowerCase() === "white") {
    return "white";
  }
  try {
    return new Chess(puzzle.fen).turn() === "b" ? "black" : "white";
  } catch {
    return "white";
  }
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

export function TrainingScreen() {
  const [tab, setTab] = useState<"queue" | "all">("queue");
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

  // Solver state for the currently active puzzle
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

  const activeSessionItem =
    tab === "queue" ? (queueItems[activeQueueIdx] ?? null) : null;

  const activePuzzle: PuzzleRecord | null = useMemo(() => {
    if (tab === "queue") {
      return activeSessionItem?.puzzle ?? null;
    }
    return (
      allPuzzles.find((p) => p.id === selectedLibraryPuzzleId) ??
      allPuzzles[0] ??
      null
    );
  }, [tab, activeSessionItem, allPuzzles, selectedLibraryPuzzleId]);

  const activeKey = activePuzzle
    ? `${tab}:${tab === "queue" ? activeQueueIdx : "all"}:${activePuzzle.id}`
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
      setQueueItems((prev) => {
        const updated = prev.map((item) =>
          item.puzzle.id === puzzle.id
            ? { ...item, puzzle: { ...item.puzzle, sm2: result.next_state } }
            : item,
        );
        if (
          tab === "queue" &&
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
    [tab, activeQueueIdx, activeSessionItem],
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

      const acceptedMoves = getAcceptedMovesForIndex(
        parsedSolution,
        parsedAccepted,
        moveIndex,
      );
      const playedUci = move.uci.toLowerCase();
      const isCorrect = acceptedMoves.includes(playedUci);

      if (!isCorrect) {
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

  const currentSolverStep = Math.min(
    totalSolverMoves,
    Math.floor(moveIndex / 2) + (isLineSolved ? 0 : 1),
  );

  const acceptedAlternatives = useMemo(() => {
    if (!parsedSolution) {
      return [];
    }
    const rootAlts = getAcceptedMovesForIndex(
      parsedSolution,
      parsedAccepted,
      0,
    );
    return rootAlts;
  }, [parsedSolution, parsedAccepted]);

  const displayBoardReadOnly =
    !isPuzzleActive || isLineSolved || showedSolution || waitingOpponentReply;

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Training</h1>
          <p className="screen-subtitle">
            Personalized puzzles generated from your own mistakes, scheduled
            with SM-2 spaced repetition.
          </p>
        </div>
        <div
          style={{
            display: "flex",
            alignItems: "center",
            gap: "8px",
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
        </div>
      </header>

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

      {/* Metrics Strip */}
      {!loading && !error && (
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
      )}

      {/* Tabs */}
      {!loading && !error && (
        <div
          role="tablist"
          aria-label="Training views"
          className="licence-tabs"
          style={{ marginBottom: 0 }}
        >
          <button
            type="button"
            role="tab"
            aria-selected={tab === "queue"}
            className="licence-tab"
            onClick={() => setTab("queue")}
          >
            Daily Queue ({queueItems.length})
          </button>
          <button
            type="button"
            role="tab"
            aria-selected={tab === "all"}
            className="licence-tab"
            onClick={() => setTab("all")}
          >
            All Puzzles ({allPuzzles.length})
          </button>
        </div>
      )}

      {loading && (
        <ScreenStateView
          kind="loading"
          title="Loading training queue"
          message="Fetching daily SM-2 puzzles and puzzle statistics locally."
        />
      )}

      {!loading && error && (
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

      {!loading && !error && !zeroPuzzlesExist && tab === "all" && (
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
            <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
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
        tab === "queue" &&
        queueItems.length === 0 && (
          <ScreenStateView
            kind="empty"
            title="Daily queue complete"
            message="No overdue, due, or new puzzles remain for today's limit. Check All Puzzles to inspect upcoming SM-2 review dates."
            action={
              <button
                type="button"
                className="btn"
                onClick={() => setTab("all")}
              >
                Browse All Puzzles
              </button>
            }
          />
        )}

      {/* Interactive Solver */}
      {!loading && !error && activePuzzle && (
        <section
          aria-label="Puzzle solver"
          style={{
            display: "grid",
            gridTemplateColumns: "minmax(280px, 460px) minmax(0, 1fr)",
            gap: "20px",
            alignItems: "start",
          }}
        >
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
                style={{ display: "flex", alignItems: "center", gap: "8px" }}
              >
                <span style={{ fontWeight: 700, fontSize: "14px" }}>
                  Puzzle #{activePuzzle.id}
                </span>
                <span style={badgeBaseStyle}>
                  {orientation === "black" ? "Black to move" : "White to move"}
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
              {tab === "queue" && (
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
                disabled={!parsedSolution || showedSolution || isLineSolved}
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

            {tab === "queue" && queueItems.length > 1 && (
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
                    style={{ marginLeft: "8px", color: "var(--text-muted)" }}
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
                  This puzzle is <strong>{activePuzzle.status}</strong> (for
                  example, its source game may be in the Recycle Bin) and is
                  read-only.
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
                      Accepted first moves: {acceptedAlternatives.join(", ")}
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

            {/* Metadata & SM-2 Card */}
            <div className="card" style={{ padding: "16px" }}>
              <h2 className="card-title">Puzzle Details & SM-2 Schedule</h2>
              <dl className="diag-list">
                <dt>Difficulty</dt>
                <dd>{formatDifficulty(activePuzzle.difficulty)}</dd>
                <dt>Status</dt>
                <dd>{activePuzzle.status}</dd>
                <dt>Next review</dt>
                <dd>{effectiveAttemptState?.due_date ?? "Today (new)"}</dd>
                <dt>Interval</dt>
                <dd>{effectiveAttemptState?.interval_days ?? 0} day(s)</dd>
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
          </div>
        </section>
      )}
    </div>
  );
}
