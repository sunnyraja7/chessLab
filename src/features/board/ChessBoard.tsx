// SPDX-License-Identifier: GPL-3.0-or-later

import { Chessground } from "@lichess-org/chessground";
import type { Api } from "@lichess-org/chessground/api";
import type { Config } from "@lichess-org/chessground/config";
import type { DrawShape } from "@lichess-org/chessground/draw";
import type * as cg from "@lichess-org/chessground/types";
import { Chess, type Square } from "chess.js";
import {
  type CSSProperties,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  classifyMoveSound,
  getAnimationDurationMs,
  playSound,
} from "../../lib/sounds";
import { PromotionChooser, type PromotionPiece } from "./PromotionChooser";
import "./ChessBoard.css";

export const STARTING_FEN =
  "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

export type BoardOrientation = "white" | "black";

export interface BoardMoveEvent {
  from: cg.Key;
  to: cg.Key;
  promotion?: PromotionPiece;
  uci: string;
  san: string;
  fen: string;
}

export interface ChessBoardProps {
  /** Current position FEN. Defaults to the standard starting position. */
  fen?: string;
  /** Board orientation (`white` at bottom by default). */
  orientation?: BoardOrientation;
  /** Read-only display mode (disables dragging/clicking moves). */
  readOnly?: boolean;
  /** Override which colour can move when interactive (defaults to FEN side to move). */
  movableColor?: "white" | "black" | "both";
  /** Override turn indicator colour (defaults to FEN side to move). */
  turnColor?: cg.Color;
  /** Last move highlight pair, e.g. `["e2", "e4"]`. */
  lastMove?: readonly [cg.Key, cg.Key] | null;
  /** Optional engine best-move UCI overlay arrow (drawn in green). */
  bestMove?: string | null;
  /** Optional played-move UCI overlay arrow (drawn in red/yellow/blue). */
  playedMove?: string | null;
  /** Brush colour for `playedMove` arrow. Defaults to `"yellow"`. */
  playedMoveBrush?: cg.BrushColor;
  /** Additional non-interactive overlay shapes (`autoShapes`). */
  autoShapes?: readonly DrawShape[];
  /** Controlled user-drawn shapes (right-drag arrows / square highlights). */
  shapes?: readonly DrawShape[];
  /** Enable right-drag drawable arrows & square highlights. Defaults to `true`. */
  drawable?: boolean;
  /** Show rank/file coordinate labels. Defaults to `true`. */
  coordinates?: boolean;
  /** Enable piece animations. Defaults to `true`. */
  animate?: boolean;
  /** Play synthesized offline move sound effects on user moves. Defaults to `true`. */
  sound?: boolean;
  /** Optional move classification label shown as a badge on `lastMove[1]`. */
  classification?: string | null;
  /** Maximum responsive square board width/height in CSS pixels or length. */
  maxSize?: number | string;
  /** Accessible region label. */
  ariaLabel?: string;
  className?: string;
  /** Fired when a user plays a legal move (after promotion choice if applicable). */
  onMove?: (move: BoardMoveEvent) => void;
  /** Fired when user right-drag shapes change. */
  onShapesChange?: (shapes: DrawShape[]) => void;
}

interface PendingPromotion {
  orig: cg.Key;
  dest: cg.Key;
  color: BoardOrientation;
}

const UCI_RE = /^([a-h][1-8])([a-h][1-8])([qrbn])?$/;

function tryLoadChess(fen: string): Chess | null {
  try {
    return new Chess(fen);
  } catch {
    return null;
  }
}

function parseUciArrow(
  uci: string | null | undefined,
  brush: cg.BrushColor,
): DrawShape | null {
  if (!uci) {
    return null;
  }
  const match = UCI_RE.exec(uci.trim().toLowerCase());
  if (!match) {
    return null;
  }
  const orig = match[1] as cg.Key;
  const dest = match[2] as cg.Key;
  return { orig, dest, brush };
}

function computeLegalDests(chess: Chess | null): cg.Dests {
  const dests: cg.Dests = new Map();
  if (!chess) {
    return dests;
  }
  for (const move of chess.moves({ verbose: true })) {
    const from = move.from as cg.Key;
    const to = move.to as cg.Key;
    const existing = dests.get(from);
    if (existing) {
      if (!existing.includes(to)) {
        existing.push(to);
      }
    } else {
      dests.set(from, [to]);
    }
  }
  return dests;
}

function normalizeCastlingDest(
  chess: Chess,
  orig: cg.Key,
  dest: cg.Key,
): cg.Key {
  const piece = chess.get(orig as Square);
  if (piece?.type !== "k") {
    return dest;
  }
  if (orig === "e1" && dest === "h1") {
    return "g1";
  }
  if (orig === "e1" && dest === "a1") {
    return "c1";
  }
  if (orig === "e8" && dest === "h8") {
    return "g8";
  }
  if (orig === "e8" && dest === "a8") {
    return "c8";
  }
  return dest;
}

function buildAutoShapes(
  bestMove: string | null | undefined,
  playedMove: string | null | undefined,
  playedMoveBrush: cg.BrushColor,
  extraShapes: readonly DrawShape[] | undefined,
): DrawShape[] {
  const result: DrawShape[] = [];
  const playedArrow = parseUciArrow(playedMove, playedMoveBrush);
  if (playedArrow) {
    result.push(playedArrow);
  }
  const bestArrow = parseUciArrow(bestMove, "green");
  if (bestArrow) {
    result.push(bestArrow);
  }
  if (extraShapes && extraShapes.length > 0) {
    result.push(...extraShapes);
  }
  return result;
}

const CLASSIFICATION_GLYPHS: Readonly<Record<string, string>> = {
  brilliant: "!!",
  great: "!",
  best: "★",
  excellent: "✓",
  good: "·",
  book: "B",
  inaccuracy: "?!",
  mistake: "?",
  blunder: "??",
  missed_win: "⊘",
};

function computeSquareOffset(
  square: string,
  orientation: BoardOrientation,
): { left: string; top: string } | null {
  if (square.length < 2) {
    return null;
  }
  const fileIdx = square.charCodeAt(0) - 97;
  const rankIdx = square.charCodeAt(1) - 49;
  if (fileIdx < 0 || fileIdx > 7 || rankIdx < 0 || rankIdx > 7) {
    return null;
  }
  const col = orientation === "white" ? fileIdx : 7 - fileIdx;
  const row = orientation === "white" ? 7 - rankIdx : rankIdx;
  return {
    left: `${col * 12.5}%`,
    top: `${row * 12.5}%`,
  };
}

/**
 * React 19 StrictMode-safe wrapper around `@lichess-org/chessground`.
 * Uses `chess.js` strictly for instant UI-side legal move hints; Rust `shakmaty`
 * remains authoritative for all persisted moves and game validation.
 */
export function ChessBoard({
  fen = STARTING_FEN,
  orientation = "white",
  readOnly = false,
  movableColor,
  turnColor,
  lastMove = null,
  bestMove = null,
  playedMove = null,
  playedMoveBrush = "yellow",
  autoShapes,
  shapes,
  drawable = true,
  coordinates = true,
  animate = true,
  sound = true,
  classification = null,
  maxSize,
  ariaLabel = "Chess board",
  className,
  onMove,
  onShapesChange,
}: ChessBoardProps) {
  const containerRef = useRef<HTMLDivElement | null>(null);
  const apiRef = useRef<Api | null>(null);
  const [pendingPromotion, setPendingPromotion] =
    useState<PendingPromotion | null>(null);

  const fenRef = useRef(fen);
  const soundRef = useRef(sound);
  const onMoveRef = useRef(onMove);
  const onShapesChangeRef = useRef(onShapesChange);
  fenRef.current = fen;
  soundRef.current = sound;
  onMoveRef.current = onMove;
  onShapesChangeRef.current = onShapesChange;

  const chess = useMemo(() => tryLoadChess(fen), [fen]);
  const isCheck = chess ? chess.isCheck() : false;
  const isCheckmate = chess ? chess.isCheckmate() : false;
  const fenTurn: cg.Color = chess
    ? chess.turn() === "w"
      ? "white"
      : "black"
    : "white";
  const activeTurn: cg.Color = turnColor ?? fenTurn;

  const customSquareClasses = useMemo(() => {
    const map: cg.SquareClasses = new Map();
    if (chess && isCheckmate) {
      const kings = chess.findPiece({ type: "k", color: chess.turn() });
      const kingSq = kings[0];
      if (kingSq) {
        map.set(kingSq as cg.Key, "checkmate");
      }
    }
    return map;
  }, [chess, isCheckmate]);

  const legalDests = useMemo(
    () => (readOnly ? new Map() : computeLegalDests(chess)),
    [chess, readOnly],
  );

  const mergedAutoShapes = useMemo(
    () => buildAutoShapes(bestMove, playedMove, playedMoveBrush, autoShapes),
    [bestMove, playedMove, playedMoveBrush, autoShapes],
  );

  const handleAfterMove = useCallback((orig: cg.Key, rawDest: cg.Key) => {
    const currentFen = fenRef.current;
    const position = tryLoadChess(currentFen);
    if (!position) {
      apiRef.current?.set({ fen: currentFen });
      return;
    }

    const dest = normalizeCastlingDest(position, orig, rawDest);
    const candidates = position
      .moves({ square: orig as Square, verbose: true })
      .filter((m) => m.to === dest);

    if (candidates.length === 0) {
      apiRef.current?.set({
        fen: currentFen,
        movable: { dests: computeLegalDests(position) },
      });
      return;
    }

    if (candidates.some((m) => Boolean(m.promotion))) {
      // Revert piece visually until the user picks a promotion piece or cancels.
      apiRef.current?.set({
        fen: currentFen,
        movable: { dests: computeLegalDests(position) },
      });
      setPendingPromotion({
        orig,
        dest,
        color: position.turn() === "w" ? "white" : "black",
      });
      return;
    }

    try {
      const applied = position.move({ from: orig, to: dest });
      if (soundRef.current) {
        playSound(classifyMoveSound(applied.san, position.isGameOver()));
      }
      onMoveRef.current?.({
        from: orig,
        to: dest,
        uci: `${orig}${dest}`,
        san: applied.san,
        fen: position.fen(),
      });
    } catch {
      apiRef.current?.set({
        fen: currentFen,
        movable: { dests: computeLegalDests(position) },
      });
    }
  }, []);

  const handleAfterMoveRef = useRef(handleAfterMove);
  handleAfterMoveRef.current = handleAfterMove;

  const animDuration = getAnimationDurationMs(200);
  const config = useMemo<Config>(() => {
    const effectiveMovableColor = readOnly
      ? undefined
      : (movableColor ?? activeTurn);
    return {
      fen,
      orientation,
      turnColor: activeTurn,
      check: isCheck || isCheckmate ? activeTurn : false,
      lastMove: lastMove ? [...lastMove] : undefined,
      coordinates,
      ranksPosition: "left",
      viewOnly: readOnly,
      autoCastle: true,
      disableContextMenu: drawable,
      animation: {
        enabled: animate && animDuration > 0,
        duration: animDuration,
      },
      highlight: {
        lastMove: true,
        check: true,
        custom: customSquareClasses,
      },
      movable: {
        free: false,
        color: effectiveMovableColor,
        dests: legalDests,
        showDests: true,
        rookCastle: true,
        events: {
          after: (orig, dest) => handleAfterMoveRef.current(orig, dest),
        },
      },
      draggable: {
        enabled: !readOnly,
        showGhost: true,
      },
      selectable: {
        enabled: !readOnly,
      },
      drawable: {
        enabled: drawable,
        visible: true,
        defaultSnapToValidMove: true,
        autoShapes: mergedAutoShapes,
        ...(shapes !== undefined ? { shapes: [...shapes] } : {}),
        onChange: (nextShapes) => onShapesChangeRef.current?.(nextShapes),
      },
    };
  }, [
    fen,
    orientation,
    activeTurn,
    isCheck,
    isCheckmate,
    lastMove,
    coordinates,
    readOnly,
    movableColor,
    animate,
    animDuration,
    customSquareClasses,
    legalDests,
    drawable,
    mergedAutoShapes,
    shapes,
  ]);

  const initialConfigRef = useRef(config);

  // Mount Chessground exactly once per lifecycle and clean up cleanly for StrictMode.
  useEffect(() => {
    const el = containerRef.current;
    if (!el) {
      return;
    }

    const api = Chessground(el, initialConfigRef.current);
    apiRef.current = api;

    let observer: ResizeObserver | null = null;
    if (typeof ResizeObserver !== "undefined") {
      observer = new ResizeObserver(() => {
        apiRef.current?.redrawAll();
      });
      observer.observe(el);
    }

    return () => {
      observer?.disconnect();
      api.destroy();
      apiRef.current = null;
      el.replaceChildren();
    };
  }, []);

  // Synchronise dynamic props with the mounted Chessground instance.
  useEffect(() => {
    apiRef.current?.set(config);
  }, [config]);

  const handlePromotionSelect = useCallback((piece: PromotionPiece) => {
    setPendingPromotion((pending) => {
      if (!pending) {
        return null;
      }
      const currentFen = fenRef.current;
      const position = tryLoadChess(currentFen);
      if (position) {
        try {
          const applied = position.move({
            from: pending.orig,
            to: pending.dest,
            promotion: piece,
          });
          if (soundRef.current) {
            playSound(classifyMoveSound(applied.san, position.isGameOver()));
          }
          onMoveRef.current?.({
            from: pending.orig,
            to: pending.dest,
            promotion: piece,
            uci: `${pending.orig}${pending.dest}${piece}`,
            san: applied.san,
            fen: position.fen(),
          });
        } catch {
          apiRef.current?.set({ fen: currentFen });
        }
      }
      return null;
    });
  }, []);

  const handlePromotionCancel = useCallback(() => {
    setPendingPromotion(null);
    const currentFen = fenRef.current;
    const position = tryLoadChess(currentFen);
    apiRef.current?.set({
      fen: currentFen,
      movable: { dests: readOnly ? new Map() : computeLegalDests(position) },
    });
  }, [readOnly]);

  // Clear pending promotion cleanly whenever the external FEN changes.
  useEffect(() => {
    if (fen) {
      setPendingPromotion(null);
    }
  }, [fen]);

  const frameStyle: CSSProperties | undefined =
    maxSize !== undefined
      ? ({
          "--chesslab-board-size":
            typeof maxSize === "number" ? `${maxSize}px` : maxSize,
        } as CSSProperties)
      : undefined;

  const frameClasses = ["chesslab-board-frame", className ?? ""]
    .filter(Boolean)
    .join(" ");

  const normalizedClass = classification?.trim().toLowerCase() ?? "";
  const classGlyph = normalizedClass
    ? (CLASSIFICATION_GLYPHS[normalizedClass] ?? null)
    : null;
  const badgeOffset =
    classGlyph && lastMove
      ? computeSquareOffset(lastMove[1], orientation)
      : null;

  return (
    <section
      className={frameClasses}
      style={frameStyle}
      aria-label={ariaLabel}
      data-fen={fen}
      data-orientation={orientation}
      data-readonly={readOnly ? "true" : "false"}
      data-check={isCheck ? "true" : "false"}
      data-checkmate={isCheckmate ? "true" : "false"}
    >
      <div
        ref={containerRef}
        className="chesslab-board-mount"
        style={{ width: "100%", height: "100%" }}
      />
      {badgeOffset && classGlyph && (
        <span
          role="img"
          className="chesslab-move-badge"
          style={badgeOffset}
          aria-label={`Move classification: ${normalizedClass.replace("_", " ")}`}
          data-testid="move-classification-badge"
        >
          <span
            className={`chesslab-move-badge__pill chesslab-move-badge__pill--${normalizedClass}`}
          >
            {classGlyph}
          </span>
        </span>
      )}
      {isCheckmate && (
        <span className="chesslab-mate-pill" role="status">
          Checkmate
        </span>
      )}
      {pendingPromotion && (
        <PromotionChooser
          color={pendingPromotion.color}
          square={pendingPromotion.dest}
          onSelect={handlePromotionSelect}
          onCancel={handlePromotionCancel}
        />
      )}
    </section>
  );
}
