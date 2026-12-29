// SPDX-License-Identifier: GPL-3.0-or-later

import type { DrawShape } from "@lichess-org/chessground/draw";
import { Chess } from "chess.js";
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { PvLine } from "../../lib/generated/PvLine";
import type { WhiteScore } from "../../lib/generated/WhiteScore";
import {
  type AnalysisProfile,
  type AppError,
  bookmarksSave,
  type EngineUpdateEvent,
  engineAnalyzePosition,
  engineCancel,
  explorerMaterialPhase,
  explorerOpeningLookup,
  explorerValidateFen,
  listenEngineUpdate,
  type MaterialPhaseDto,
  type OpeningMatch,
  type TablebaseBestMovesOutcome,
  type TablebaseProbeOutcome,
  tablebaseBestMoves,
  tablebaseProbe,
} from "../../lib/ipc";
import {
  type BoardMoveEvent,
  type BoardOrientation,
  ChessBoard,
  EvalBar,
  formatEval,
  PositionSetup,
  STARTING_FEN,
} from "./index";

export interface PositionExplorerScreenProps {
  initialFen?: string | null;
  initialMovesUci?: string[];
  onNavigate?: (
    screen: string,
    detail?: { gameId?: number; ply?: number; fen?: string },
  ) => void;
}

type LiveProfileKey = "quick" | "deep" | "maximum";

interface ExploredStep {
  fen: string;
  uci: string;
  san: string;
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

function formatPvSan(fen: string, pvUci: readonly string[]): string[] {
  let chess: Chess;
  try {
    chess = new Chess(fen);
  } catch {
    return [...pvUci];
  }
  const out: string[] = [];
  for (const rawUci of pvUci) {
    const uci = rawUci.trim().toLowerCase();
    const from = uci.slice(0, 2);
    const to = uci.slice(2, 4);
    const promo = uci.slice(4, 5) || undefined;
    try {
      const moved = chess.move({ from, to, promotion: promo });
      out.push(moved.san);
    } catch {
      out.push(rawUci);
      break;
    }
  }
  return out;
}

function applyUciSequence(
  startFen: string,
  movesUci: readonly string[],
): ExploredStep[] {
  let chess: Chess;
  try {
    chess = new Chess(startFen);
  } catch {
    return [];
  }
  const steps: ExploredStep[] = [];
  for (const rawUci of movesUci) {
    const uci = rawUci.trim().toLowerCase();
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

function tryClientValidateFen(fen: string): string | null {
  try {
    new Chess(fen);
    return null;
  } catch (err) {
    return err instanceof Error ? err.message : "Invalid FEN syntax.";
  }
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
  const suffix = dtz.rounded ? " (rounded)" : "";
  return `${dtz.plies >= 0 ? `+${dtz.plies}` : dtz.plies} ply${Math.abs(dtz.plies) === 1 ? "" : "s"}${suffix}`;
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

function formatMaterialBalance(balance: number): string {
  if (balance > 0) {
    return `+${balance}`;
  }
  return String(balance);
}

/**
 * Position Explorer screen (`docs/SPEC.md` Parts 3.4, 3.6, 3.8 F6, 3.9 J).
 * Lets the owner inspect any FEN, set up positions, explore legal moves,
 * query opening classification and material/phase, probe local Syzygy
 * tablebases, toggle live Stockfish MultiPV lines, and save bookmarks.
 * Never alters any stored game.
 */
export function PositionExplorerScreen({
  initialFen,
  initialMovesUci,
}: PositionExplorerScreenProps = {}) {
  const safeInitialFen =
    initialFen && initialFen.trim().length > 0
      ? initialFen.trim()
      : STARTING_FEN;

  const [baseFen, setBaseFen] = useState<string>(safeInitialFen);
  const [steps, setSteps] = useState<ExploredStep[]>(() =>
    initialMovesUci && initialMovesUci.length > 0
      ? applyUciSequence(safeInitialFen, initialMovesUci)
      : [],
  );
  const [plyIndex, setPlyIndex] = useState<number>(() =>
    initialMovesUci && initialMovesUci.length > 0
      ? applyUciSequence(safeInitialFen, initialMovesUci).length
      : 0,
  );
  const [fenInput, setFenInput] = useState<string>(() => {
    const initSteps =
      initialMovesUci && initialMovesUci.length > 0
        ? applyUciSequence(safeInitialFen, initialMovesUci)
        : [];
    return initSteps.length > 0
      ? (initSteps[initSteps.length - 1]?.fen ?? safeInitialFen)
      : safeInitialFen;
  });
  const [fenError, setFenError] = useState<string | null>(null);
  const [fenNotice, setFenNotice] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<string | null>(null);
  const [orientation, setOrientation] = useState<BoardOrientation>("white");
  const [showSetup, setShowSetup] = useState(false);
  const [shapes, setShapes] = useState<DrawShape[]>([]);

  // Opening & material metadata
  const [openingMatch, setOpeningMatch] = useState<OpeningMatch | null>(null);
  const [materialPhase, setMaterialPhase] = useState<MaterialPhaseDto | null>(
    null,
  );
  const [metaLoading, setMetaLoading] = useState(false);
  const [metaError, setMetaError] = useState<AppError | null>(null);

  // Syzygy tablebase probe
  const [tbProbe, setTbProbe] = useState<TablebaseProbeOutcome | null>(null);
  const [tbBestMoves, setTbBestMoves] =
    useState<TablebaseBestMovesOutcome | null>(null);
  const [tbLoading, setTbLoading] = useState(false);
  const [tbError, setTbError] = useState<AppError | null>(null);

  // Live Stockfish engine state
  const [engineEnabled, setEngineEnabled] = useState(false);
  const [profileKey, setProfileKey] = useState<LiveProfileKey>("deep");
  const [engineSearching, setEngineSearching] = useState(false);
  const [engineName, setEngineName] = useState<string | null>(null);
  const [engineLines, setEngineLines] = useState<PvLine[]>([]);
  const [engineDepth, setEngineDepth] = useState<number>(0);
  const [engineNodes, setEngineNodes] = useState<number>(0);
  const [engineNps, setEngineNps] = useState<number>(0);
  const [engineTbHits, setEngineTbHits] = useState<number>(0);
  const [engineError, setEngineError] = useState<AppError | null>(null);
  const activeGenRef = useRef<number | null>(null);
  const activePosKeyRef = useRef<string | null>(null);
  const mountedRef = useRef(true);

  // Bookmark save controls
  const [bookmarkTitle, setBookmarkTitle] = useState("");
  const [bookmarkBusy, setBookmarkBusy] = useState(false);
  const [bookmarkStatus, setBookmarkStatus] = useState<string | null>(null);
  const [bookmarkError, setBookmarkError] = useState<AppError | null>(null);

  const currentFen = useMemo(() => {
    if (plyIndex <= 0) {
      return baseFen;
    }
    return steps[plyIndex - 1]?.fen ?? baseFen;
  }, [baseFen, plyIndex, steps]);

  const currentHistoryUci = useMemo(
    () => steps.slice(0, plyIndex).map((s) => s.uci),
    [steps, plyIndex],
  );

  const lastMovePair = useMemo<[string, string] | null>(() => {
    if (plyIndex <= 0) {
      return null;
    }
    const last = steps[plyIndex - 1];
    if (!last || last.uci.length < 4) {
      return null;
    }
    return [last.uci.slice(0, 2), last.uci.slice(2, 4)];
  }, [steps, plyIndex]);

  useEffect(() => {
    setFenInput(currentFen);
  }, [currentFen]);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      if (activeGenRef.current !== null) {
        void engineCancel(activeGenRef.current);
      }
    };
  }, []);

  // Sync from incoming props when changed externally.
  useEffect(() => {
    if (initialFen && initialFen.trim().length > 0) {
      const target = initialFen.trim();
      setBaseFen(target);
      const seq = initialMovesUci
        ? applyUciSequence(target, initialMovesUci)
        : [];
      setSteps(seq);
      setPlyIndex(seq.length);
      setFenError(null);
      setFenNotice(null);
      setShapes([]);
    }
  }, [initialFen, initialMovesUci]);

  // Listen for `chesslab:navigate` custom events targeting Position Explorer.
  useEffect(() => {
    const onNavigateEvent = (event: Event) => {
      const custom = event as CustomEvent<{
        screen?: string;
        fen?: string;
        movesUci?: string[];
      }>;
      if (custom.detail?.screen !== "position-explorer") {
        return;
      }
      if (custom.detail.fen && custom.detail.fen.trim().length > 0) {
        const target = custom.detail.fen.trim();
        setBaseFen(target);
        const seq = custom.detail.movesUci
          ? applyUciSequence(target, custom.detail.movesUci)
          : [];
        setSteps(seq);
        setPlyIndex(seq.length);
        setFenError(null);
        setFenNotice("Loaded position from navigation link.");
        setShapes([]);
      }
    };
    window.addEventListener("chesslab:navigate", onNavigateEvent);
    return () => {
      window.removeEventListener("chesslab:navigate", onNavigateEvent);
    };
  }, []);

  // Fetch opening lookup, material/phase, and Syzygy tablebase probe on position change.
  useEffect(() => {
    let cancelled = false;
    setMetaLoading(true);
    setMetaError(null);
    setTbLoading(true);
    setTbError(null);

    void Promise.all([
      explorerOpeningLookup(
        currentHistoryUci,
        baseFen === STARTING_FEN ? null : baseFen,
      ),
      explorerMaterialPhase(currentFen),
    ]).then(([openingRes, phaseRes]) => {
      if (cancelled || !mountedRef.current) {
        return;
      }
      setMetaLoading(false);
      if (openingRes.ok) {
        setOpeningMatch(openingRes.data);
      } else {
        setOpeningMatch(null);
        if (openingRes.error.code !== "IPC_UNAVAILABLE") {
          setMetaError(openingRes.error);
        }
      }
      if (phaseRes.ok) {
        setMaterialPhase(phaseRes.data);
        if (!openingRes.ok && phaseRes.data.opening_match) {
          setOpeningMatch(phaseRes.data.opening_match);
        }
      } else {
        setMaterialPhase(null);
        if (phaseRes.error.code !== "IPC_UNAVAILABLE") {
          setMetaError(phaseRes.error);
        }
      }
    });

    void Promise.all([
      tablebaseProbe(currentFen),
      tablebaseBestMoves(currentFen),
    ]).then(([probeRes, bestRes]) => {
      if (cancelled || !mountedRef.current) {
        return;
      }
      setTbLoading(false);
      if (probeRes.ok) {
        setTbProbe(probeRes.data);
      } else {
        setTbProbe(null);
        if (probeRes.error.code !== "IPC_UNAVAILABLE") {
          setTbError(probeRes.error);
        }
      }
      if (bestRes.ok) {
        setTbBestMoves(bestRes.data);
      } else {
        setTbBestMoves(null);
      }
    });

    return () => {
      cancelled = true;
    };
  }, [baseFen, currentFen, currentHistoryUci]);

  // Subscribe to live Stockfish events with generation + position_key stale-output guard.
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
        setEngineLines(event.lines);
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
        setEngineLines(event.result.lines);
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

  // Run or cancel live engine analysis whenever toggle / position / profile changes.
  useEffect(() => {
    if (!engineEnabled) {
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
    const selectedProfile = PROFILE_OPTIONS.find((p) => p.key === profileKey)
      ?.profile ?? {
      profile: "deep",
    };

    setEngineError(null);
    setEngineSearching(true);
    setEngineLines([]);
    setEngineDepth(0);
    setEngineNodes(0);
    setEngineNps(0);
    setEngineTbHits(0);

    if (activeGenRef.current !== null) {
      void engineCancel(activeGenRef.current);
      activeGenRef.current = null;
    }

    void engineAnalyzePosition({
      start_fen: baseFen === STARTING_FEN ? null : baseFen,
      history_uci: currentHistoryUci,
      searchmoves: [],
      profile: selectedProfile,
      priority: "interactive",
      game_key: "position-explorer",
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
        setEngineLines(res.data.lines);
      } else {
        setEngineSearching(false);
        setEngineError(res.error);
      }
    });

    return () => {
      cancelled = true;
    };
  }, [baseFen, currentHistoryUci, engineEnabled, profileKey]);

  const loadFenString = useCallback(async (rawFen: string) => {
    const trimmed = rawFen.trim();
    if (!trimmed) {
      setFenError("Enter a FEN string to load a position.");
      setFenNotice(null);
      return;
    }
    setFenError(null);
    setFenNotice(null);

    const validation = await explorerValidateFen(trimmed);
    if (!mountedRef.current) {
      return;
    }
    if (validation.ok) {
      if (!validation.data.valid) {
        setFenError(
          validation.data.error ??
            "Position rejected as illegal by chess core.",
        );
        return;
      }
      const canonical = validation.data.status?.fen ?? trimmed;
      setBaseFen(canonical);
      setSteps([]);
      setPlyIndex(0);
      setShapes([]);
      setShowSetup(false);
      setFenNotice("Position validated and loaded.");
      return;
    }

    if (validation.error.code === "IPC_UNAVAILABLE") {
      const clientErr = tryClientValidateFen(trimmed);
      if (clientErr) {
        setFenError(clientErr);
        return;
      }
      setBaseFen(trimmed);
      setSteps([]);
      setPlyIndex(0);
      setShapes([]);
      setShowSetup(false);
      setFenNotice(
        "Loaded with client-side syntax check (backend validator unavailable).",
      );
      return;
    }

    setFenError(validation.error.message);
  }, []);

  const handleBoardMove = useCallback(
    (move: BoardMoveEvent) => {
      setSteps((prev) => [
        ...prev.slice(0, plyIndex),
        { fen: move.fen, uci: move.uci, san: move.san },
      ]);
      setPlyIndex((prev) => prev + 1);
      setFenError(null);
      setFenNotice(null);
      setBookmarkStatus(null);
    },
    [plyIndex],
  );

  const handlePlayUciMove = useCallback(
    (uci: string) => {
      const next = applyUciSequence(currentFen, [uci]);
      const first = next[0];
      if (!first) {
        return;
      }
      setSteps((prev) => [...prev.slice(0, plyIndex), first]);
      setPlyIndex((prev) => prev + 1);
    },
    [currentFen, plyIndex],
  );

  const handleCopyFen = useCallback(async () => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(currentFen);
        setCopyStatus("FEN copied.");
      } else {
        setCopyStatus("Clipboard unavailable.");
      }
    } catch {
      setCopyStatus("Failed to copy FEN.");
    }
  }, [currentFen]);

  const handleSaveBookmark = useCallback(async () => {
    setBookmarkBusy(true);
    setBookmarkStatus(null);
    setBookmarkError(null);
    const res = await bookmarksSave({
      id: null,
      game_id: null,
      ply: null,
      fen: currentFen,
      title: bookmarkTitle.trim() || null,
    });
    if (!mountedRef.current) {
      return;
    }
    setBookmarkBusy(false);
    if (res.ok) {
      setBookmarkStatus(
        res.data.title
          ? `Bookmarked "${res.data.title}".`
          : "Position bookmarked.",
      );
      setBookmarkTitle("");
    } else {
      setBookmarkError(res.error);
    }
  }, [bookmarkTitle, currentFen]);

  // Keyboard shortcuts (`ArrowLeft`, `ArrowRight`, `Home`, `End`, `f`, `e`).
  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.isComposing ||
        event.ctrlKey ||
        event.altKey ||
        event.metaKey ||
        isEditableTarget(event.target)
      ) {
        return;
      }
      switch (event.key) {
        case "ArrowLeft":
          event.preventDefault();
          setPlyIndex((p) => Math.max(0, p - 1));
          break;
        case "ArrowRight":
          event.preventDefault();
          setPlyIndex((p) => Math.min(steps.length, p + 1));
          break;
        case "Home":
          event.preventDefault();
          setPlyIndex(0);
          break;
        case "End":
          event.preventDefault();
          setPlyIndex(steps.length);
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
  }, [steps.length]);

  const topLine = engineLines[0] ?? null;
  const evalInput = scoreToEval(topLine?.score_white);
  const tbIsExact = tbProbe?.status === "found";
  const topBestUci =
    (tbIsExact && tbBestMoves?.status === "found" && tbBestMoves.moves[0]?.uci
      ? tbBestMoves.moves[0].uci
      : topLine?.pv_uci[0]) ?? null;

  const sideToMove = useMemo(() => {
    const parts = currentFen.split(/\s+/);
    return parts[1] === "b" ? "Black to move" : "White to move";
  }, [currentFen]);

  return (
    <div className="screen" data-testid="position-explorer-screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Position Explorer</h1>
          <p className="screen-subtitle">
            Inspect any FEN, set up positions, check opening names and material
            phase, probe local Syzygy tablebases, and run live Stockfish lines
            without altering any stored game.
          </p>
        </div>
        <div style={{ display: "flex", gap: "8px", alignItems: "center" }}>
          <span
            data-testid="explorer-source-badge"
            className="phase-badge"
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
            className="btn btn-compact"
            onClick={() => setShowSetup((prev) => !prev)}
            aria-pressed={showSetup}
          >
            {showSetup ? "Hide board setup" : "Position setup"}
          </button>
        </div>
      </header>

      {/* FEN input bar */}
      <section className="card" aria-label="FEN controls">
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void loadFenString(fenInput);
          }}
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "8px",
            alignItems: "center",
          }}
        >
          <label
            htmlFor="explorer-fen-input"
            style={{
              fontSize: "12px",
              fontWeight: 600,
              color: "var(--text-secondary)",
            }}
          >
            FEN
          </label>
          <input
            id="explorer-fen-input"
            type="text"
            className="mono"
            value={fenInput}
            onChange={(e) => {
              setFenInput(e.target.value);
              setFenError(null);
            }}
            spellCheck={false}
            style={{
              flex: "1 1 340px",
              padding: "6px 10px",
              borderRadius: "var(--radius-sm)",
              border: "1px solid var(--border-strong)",
              backgroundColor: "var(--bg-code)",
              color: "var(--text-primary)",
              fontSize: "12px",
            }}
          />
          <button type="submit" className="btn btn-primary btn-compact">
            Load FEN
          </button>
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
            onClick={() => void loadFenString(STARTING_FEN)}
          >
            Start position
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() =>
              setOrientation((o) => (o === "white" ? "black" : "white"))
            }
          >
            Flip board
          </button>
        </form>
        {fenError && (
          <p
            role="alert"
            style={{
              margin: "8px 0 0",
              fontSize: "12px",
              color: "var(--status-error)",
            }}
          >
            {fenError}
          </p>
        )}
        {fenNotice && (
          <output
            style={{
              display: "block",
              margin: "8px 0 0",
              fontSize: "12px",
              color: "var(--accent)",
            }}
          >
            {fenNotice}
          </output>
        )}
        {copyStatus && (
          <output
            style={{
              display: "block",
              margin: "6px 0 0",
              fontSize: "12px",
              color: "var(--text-secondary)",
            }}
          >
            {copyStatus}
          </output>
        )}
      </section>

      {showSetup && (
        <section className="card" aria-label="Position setup editor">
          <PositionSetup
            initialFen={currentFen}
            serverError={fenError}
            onApply={(nextFen) => void loadFenString(nextFen)}
          />
        </section>
      )}

      {/* Main two-column Explorer workspace */}
      <div
        style={{
          display: "grid",
          gridTemplateColumns: "minmax(340px, 520px) minmax(300px, 1fr)",
          gap: "20px",
          alignItems: "start",
        }}
      >
        {/* Left: EvalBar + ChessBoard + transport */}
        <div style={{ display: "flex", flexDirection: "column", gap: "12px" }}>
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
              fen={currentFen}
              orientation={orientation}
              lastMove={lastMovePair as [never, never] | null}
              bestMove={topBestUci}
              shapes={shapes}
              onShapesChange={setShapes}
              onMove={handleBoardMove}
              ariaLabel="Position explorer chess board"
            />
          </div>

          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              alignItems: "center",
              justifyContent: "space-between",
              gap: "8px",
            }}
          >
            <div
              className="btn-group"
              role="toolbar"
              aria-label="Move navigation"
            >
              <button
                type="button"
                className="btn btn-compact"
                aria-label="First move"
                disabled={plyIndex <= 0}
                onClick={() => setPlyIndex(0)}
              >
                |&lt;
              </button>
              <button
                type="button"
                className="btn btn-compact"
                aria-label="Previous move"
                disabled={plyIndex <= 0}
                onClick={() => setPlyIndex((p) => Math.max(0, p - 1))}
              >
                &lt; Prev
              </button>
              <button
                type="button"
                className="btn btn-compact"
                aria-label="Next move"
                disabled={plyIndex >= steps.length}
                onClick={() =>
                  setPlyIndex((p) => Math.min(steps.length, p + 1))
                }
              >
                Next &gt;
              </button>
              <button
                type="button"
                className="btn btn-compact"
                aria-label="Last move"
                disabled={plyIndex >= steps.length}
                onClick={() => setPlyIndex(steps.length)}
              >
                &gt;|
              </button>
            </div>
            <span
              className="mono"
              style={{ fontSize: "12px", color: "var(--text-secondary)" }}
            >
              {sideToMove} · Ply {plyIndex}/{steps.length}
            </span>
          </div>

          {/* Explored line strip */}
          <section className="card" aria-label="Explored move sequence">
            <h2 className="card-title">Explored moves (sandbox only)</h2>
            {steps.length === 0 ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                Play pieces on the board or click an engine/tablebase move to
                explore. Nothing here alters stored games.
              </p>
            ) : (
              <div style={{ display: "flex", flexWrap: "wrap", gap: "6px" }}>
                <button
                  type="button"
                  className="btn btn-compact"
                  aria-pressed={plyIndex === 0}
                  onClick={() => setPlyIndex(0)}
                  style={
                    plyIndex === 0
                      ? {
                          borderColor: "var(--accent-border)",
                          backgroundColor: "var(--accent-soft)",
                        }
                      : undefined
                  }
                >
                  Start
                </button>
                {steps.map((step, idx) => {
                  const targetPly = idx + 1;
                  const active = plyIndex === targetPly;
                  return (
                    <button
                      key={`${step.uci}-${targetPly}`}
                      type="button"
                      className="btn btn-compact mono"
                      aria-pressed={active}
                      onClick={() => setPlyIndex(targetPly)}
                      style={
                        active
                          ? {
                              borderColor: "var(--accent-border)",
                              backgroundColor: "var(--accent-soft)",
                            }
                          : undefined
                      }
                    >
                      {Math.ceil(targetPly / 2)}
                      {targetPly % 2 === 1 ? "." : "..."} {step.san}
                    </button>
                  );
                })}
              </div>
            )}
          </section>
        </div>

        {/* Right: Opening/Phase, Syzygy Tablebase, Live Engine, Bookmark */}
        <div style={{ display: "flex", flexDirection: "column", gap: "16px" }}>
          {/* Opening & Material/Phase */}
          <section className="card" aria-label="Opening and material phase">
            <h2 className="card-title">Opening &amp; Material Phase</h2>
            {metaLoading ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                Checking opening book and material phase…
              </p>
            ) : metaError ? (
              <ScreenStateView
                kind="error"
                title="Position metadata unavailable"
                message={metaError.message}
                error={metaError}
              />
            ) : (
              <dl className="diag-list">
                <dt>Opening</dt>
                <dd>
                  {openingMatch
                    ? `${openingMatch.eco} — ${openingMatch.name} (ply ${openingMatch.ply})`
                    : "Out of book / no matching opening"}
                </dd>
                <dt>Material</dt>
                <dd>
                  {materialPhase
                    ? `White ${materialPhase.material_white} · Black ${materialPhase.material_black} (balance ${formatMaterialBalance(materialPhase.material_balance_white)})`
                    : "—"}
                </dd>
                <dt>Game phase</dt>
                <dd>
                  {materialPhase
                    ? `${materialPhase.phase_points} / ${materialPhase.max_phase_points} non-pawn points`
                    : "—"}
                </dd>
              </dl>
            )}
          </section>

          {/* Syzygy Tablebase */}
          <section className="card" aria-label="Syzygy tablebase probe">
            <div
              style={{
                display: "flex",
                justifyContent: "space-between",
                alignItems: "center",
                gap: "8px",
                marginBottom: "8px",
              }}
            >
              <h2 className="card-title" style={{ margin: 0 }}>
                Syzygy Tablebase
              </h2>
              <span
                className="phase-badge"
                data-testid="explorer-tb-badge"
                style={
                  tbIsExact
                    ? {
                        borderColor: "var(--accent-border)",
                        backgroundColor: "var(--accent-soft)",
                        color: "var(--accent)",
                      }
                    : undefined
                }
              >
                {tbIsExact ? "Tablebase (exact)" : "Engine estimate"}
              </span>
            </div>

            {tbLoading ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                Probing local Syzygy tables…
              </p>
            ) : tbError ? (
              <p
                role="alert"
                style={{
                  margin: 0,
                  fontSize: "12px",
                  color: "var(--status-error)",
                }}
              >
                {tbError.message}
              </p>
            ) : !tbProbe ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                Syzygy probe unavailable in this environment. Configure local
                tablebase files in Settings.
              </p>
            ) : tbProbe.status === "found" ? (
              <div
                style={{ display: "flex", flexDirection: "column", gap: "8px" }}
              >
                <dl className="diag-list">
                  <dt>WDL</dt>
                  <dd>
                    {formatWdlLabel(tbProbe.wdl)} ({tbProbe.wdl_label})
                  </dd>
                  <dt>DTZ</dt>
                  <dd>
                    {tbProbe.wdl_only
                      ? "WDL only (DTZ unavailable)"
                      : formatDtz(tbProbe.dtz)}
                  </dd>
                  <dt>Material</dt>
                  <dd>
                    {tbProbe.material} ({tbProbe.piece_count} pieces) · halfmove{" "}
                    {tbProbe.halfmove_clock}
                  </dd>
                </dl>
                {tbProbe.fifty_move_ambiguous && (
                  <p
                    style={{
                      margin: 0,
                      fontSize: "12px",
                      color: "var(--status-warn)",
                    }}
                  >
                    50-move boundary is ambiguous due to DTZ rounding.
                  </p>
                )}
                {tbProbe.explanation && (
                  <p className="card-text" style={{ fontSize: "12px" }}>
                    {tbProbe.explanation}
                  </p>
                )}
                {tbProbe.note && (
                  <p
                    style={{
                      margin: 0,
                      fontSize: "12px",
                      color: "var(--text-muted)",
                    }}
                  >
                    {tbProbe.note}
                  </p>
                )}
                {tbBestMoves?.status === "found" &&
                  tbBestMoves.moves.length > 0 && (
                    <div
                      style={{
                        display: "flex",
                        flexDirection: "column",
                        gap: "4px",
                      }}
                    >
                      <strong
                        style={{
                          fontSize: "12px",
                          color: "var(--text-secondary)",
                        }}
                      >
                        Tablebase best moves
                      </strong>
                      <div
                        style={{
                          display: "flex",
                          flexWrap: "wrap",
                          gap: "6px",
                        }}
                      >
                        {tbBestMoves.moves.slice(0, 8).map((mv) => (
                          <button
                            key={mv.uci}
                            type="button"
                            className="btn btn-compact mono"
                            onClick={() => handlePlayUciMove(mv.uci)}
                            title={mv.explanation ?? mv.wdl_label}
                          >
                            {mv.san} · {formatWdlLabel(mv.wdl)} ·{" "}
                            {formatDtz(mv.dtz)}
                          </button>
                        ))}
                      </div>
                    </div>
                  )}
                {tbBestMoves?.status === "dtz_unavailable" && (
                  <p
                    style={{
                      margin: 0,
                      fontSize: "12px",
                      color: "var(--text-muted)",
                    }}
                  >
                    DTZ files missing — only exact WDL is known (
                    {tbBestMoves.reason}).
                  </p>
                )}
              </div>
            ) : (
              <p className="card-text" style={{ fontSize: "12px" }}>
                {tbProbe.status === "skipped_castling_rights" ||
                tbProbe.status === "out_of_range" ||
                tbProbe.status === "missing_table"
                  ? tbProbe.reason
                  : tbProbe.error.message}
              </p>
            )}
          </section>

          {/* Live Stockfish Engine */}
          <section className="card" aria-label="Live Stockfish lines">
            <div
              style={{
                display: "flex",
                flexWrap: "wrap",
                justifyContent: "space-between",
                alignItems: "center",
                gap: "8px",
                marginBottom: "10px",
              }}
            >
              <h2 className="card-title" style={{ margin: 0 }}>
                Live Stockfish Lines
              </h2>
              <div
                style={{ display: "flex", gap: "8px", alignItems: "center" }}
              >
                <select
                  aria-label="Analysis profile"
                  value={profileKey}
                  onChange={(e) =>
                    setProfileKey(e.target.value as LiveProfileKey)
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
                  className={
                    engineEnabled
                      ? "btn btn-compact"
                      : "btn btn-primary btn-compact"
                  }
                  aria-pressed={engineEnabled}
                  onClick={() => setEngineEnabled((prev) => !prev)}
                >
                  {engineEnabled ? "Stop engine" : "Start live engine"}
                </button>
              </div>
            </div>

            {engineError && (
              <ScreenStateView
                kind="error"
                title="Engine analysis error"
                message={engineError.message}
                error={engineError}
              />
            )}

            {engineEnabled && (
              <p
                className="mono"
                style={{
                  margin: "0 0 8px",
                  fontSize: "11px",
                  color: "var(--text-muted)",
                }}
              >
                {engineSearching ? "Searching… " : "Ready · "}
                {engineName ? `${engineName} · ` : ""}
                Depth {engineDepth} · {engineNodes.toLocaleString()} nodes ·{" "}
                {formatNps(engineNps)}
                {engineTbHits > 0
                  ? ` · ${engineTbHits.toLocaleString()} TB hits`
                  : ""}
              </p>
            )}

            {engineLines.length === 0 ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                {engineEnabled && engineSearching
                  ? "Waiting for Stockfish MultiPV output…"
                  : "Live engine is off. Toggle it on (or press E) to compute genuine Stockfish MultiPV lines."}
              </p>
            ) : (
              <ul
                style={{
                  listStyle: "none",
                  margin: 0,
                  padding: 0,
                  display: "flex",
                  flexDirection: "column",
                  gap: "6px",
                }}
              >
                {engineLines.map((line) => {
                  const ev = scoreToEval(line.score_white);
                  const sanMoves = formatPvSan(currentFen, line.pv_uci);
                  const firstUci = line.pv_uci[0];
                  return (
                    <li
                      key={`${line.multipv}-${line.pv_uci.join(",")}`}
                      style={{
                        padding: "8px 10px",
                        borderRadius: "var(--radius-sm)",
                        border: "1px solid var(--border-subtle)",
                        backgroundColor: "var(--bg-surface-elevated)",
                        fontSize: "12px",
                        display: "flex",
                        flexDirection: "column",
                        gap: "4px",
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
                        <span className="mono" style={{ fontWeight: 700 }}>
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
                          gap: "6px",
                          alignItems: "center",
                        }}
                      >
                        <span
                          className="mono"
                          style={{ color: "var(--text-secondary)" }}
                        >
                          {sanMoves.slice(0, 8).join(" ")}
                        </span>
                        {firstUci && (
                          <button
                            type="button"
                            className="btn btn-compact"
                            onClick={() => handlePlayUciMove(firstUci)}
                          >
                            Play {sanMoves[0] ?? firstUci}
                          </button>
                        )}
                      </div>
                    </li>
                  );
                })}
              </ul>
            )}
          </section>

          {/* Bookmark Position */}
          <section className="card" aria-label="Bookmark position">
            <h2 className="card-title">Bookmark Position</h2>
            <form
              onSubmit={(e) => {
                e.preventDefault();
                void handleSaveBookmark();
              }}
              style={{ display: "flex", gap: "8px", flexWrap: "wrap" }}
            >
              <input
                type="text"
                aria-label="Bookmark title"
                placeholder="Optional title (e.g. Endgame study)"
                value={bookmarkTitle}
                onChange={(e) => setBookmarkTitle(e.target.value)}
                style={{
                  flex: "1 1 180px",
                  padding: "6px 10px",
                  borderRadius: "var(--radius-sm)",
                  border: "1px solid var(--border-strong)",
                  backgroundColor: "var(--bg-code)",
                  color: "var(--text-primary)",
                  fontSize: "12px",
                }}
              />
              <button
                type="submit"
                className="btn btn-primary btn-compact"
                disabled={bookmarkBusy}
              >
                {bookmarkBusy ? "Saving…" : "Save bookmark"}
              </button>
            </form>
            {bookmarkStatus && (
              <output
                style={{
                  display: "block",
                  margin: "8px 0 0",
                  fontSize: "12px",
                  color: "var(--accent)",
                }}
              >
                {bookmarkStatus}
              </output>
            )}
            {bookmarkError && (
              <p
                role="alert"
                style={{
                  margin: "8px 0 0",
                  fontSize: "12px",
                  color: "var(--status-error)",
                }}
              >
                {bookmarkError.message}
              </p>
            )}
          </section>
        </div>
      </div>
    </div>
  );
}
