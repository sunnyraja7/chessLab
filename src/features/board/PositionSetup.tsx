// SPDX-License-Identifier: GPL-3.0-or-later

import { Chess, type Square } from "chess.js";
import {
  type DragEvent,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useState,
} from "react";
import {
  type PieceColor,
  type PieceSymbol,
  pieceUrl,
} from "./PromotionChooser";
import "./ChessBoard.css";

const EMPTY_BOARD_FEN = "8/8/8/8/8/8/8/8 w - - 0 1";
const START_BOARD_FEN =
  "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

const FILES = ["a", "b", "c", "d", "e", "f", "g", "h"] as const;
const RANKS = ["8", "7", "6", "5", "4", "3", "2", "1"] as const;
const PIECE_ORDER: readonly PieceSymbol[] = ["k", "q", "r", "b", "n", "p"];

const PIECE_NAMES: Readonly<Record<PieceSymbol, string>> = {
  k: "king",
  q: "queen",
  r: "rook",
  b: "bishop",
  n: "knight",
  p: "pawn",
};

const EP_SQUARES: readonly string[] = [
  "-",
  "a3",
  "b3",
  "c3",
  "d3",
  "e3",
  "f3",
  "g3",
  "h3",
  "a6",
  "b6",
  "c6",
  "d6",
  "e6",
  "f6",
  "g6",
  "h6",
];

interface BoardPiece {
  color: PieceColor;
  symbol: PieceSymbol;
}

type BoardMap = Partial<Record<string, BoardPiece>>;

interface CastlingFlags {
  K: boolean;
  Q: boolean;
  k: boolean;
  q: boolean;
}

interface ParsedSetupState {
  board: BoardMap;
  turn: PieceColor;
  castling: CastlingFlags;
  epSquare: string;
  halfmove: number;
  fullmove: number;
}

type ActiveTool =
  | { kind: "piece"; color: PieceColor; symbol: PieceSymbol }
  | { kind: "erase" }
  | { kind: "move" };

function parsePieceChar(ch: string): BoardPiece | null {
  const lower = ch.toLowerCase();
  if (
    lower !== "k" &&
    lower !== "q" &&
    lower !== "r" &&
    lower !== "b" &&
    lower !== "n" &&
    lower !== "p"
  ) {
    return null;
  }
  return {
    color: ch === lower ? "black" : "white",
    symbol: lower,
  };
}

function pieceToChar(piece: BoardPiece): string {
  return piece.color === "white" ? piece.symbol.toUpperCase() : piece.symbol;
}

function parseFenState(rawFen: string): ParsedSetupState | null {
  const trimmed = rawFen.trim();
  const parts = trimmed.split(/\s+/);
  if (parts.length < 1 || parts.length > 6) {
    return null;
  }
  const placement = parts[0];
  if (!placement) {
    return null;
  }
  const rows = placement.split("/");
  if (rows.length !== 8) {
    return null;
  }

  const board: BoardMap = {};
  for (let r = 0; r < 8; r += 1) {
    const rowStr = rows[r];
    if (rowStr === undefined) {
      return null;
    }
    let fileIdx = 0;
    for (const ch of rowStr) {
      if (ch >= "1" && ch <= "8") {
        fileIdx += Number(ch);
      } else {
        const piece = parsePieceChar(ch);
        if (!piece || fileIdx >= 8) {
          return null;
        }
        const sq = `${FILES[fileIdx]}${RANKS[r]}`;
        board[sq] = piece;
        fileIdx += 1;
      }
    }
    if (fileIdx !== 8) {
      return null;
    }
  }

  const turnPart = parts[1] ?? "w";
  if (turnPart !== "w" && turnPart !== "b") {
    return null;
  }
  const turn: PieceColor = turnPart === "w" ? "white" : "black";

  const castlingPart = parts[2] ?? "-";
  if (castlingPart !== "-" && !/^[KQkq]+$/.test(castlingPart)) {
    return null;
  }
  const castling: CastlingFlags = {
    K: castlingPart.includes("K"),
    Q: castlingPart.includes("Q"),
    k: castlingPart.includes("k"),
    q: castlingPart.includes("q"),
  };

  const epPart = parts[3] ?? "-";
  if (epPart !== "-" && !EP_SQUARES.includes(epPart)) {
    return null;
  }

  const halfmoveStr = parts[4] ?? "0";
  const fullmoveStr = parts[5] ?? "1";
  if (!/^\d+$/.test(halfmoveStr) || !/^\d+$/.test(fullmoveStr)) {
    return null;
  }
  const halfmove = Number(halfmoveStr);
  const fullmove = Number(fullmoveStr);
  if (fullmove < 1) {
    return null;
  }

  return { board, turn, castling, epSquare: epPart, halfmove, fullmove };
}

function serializeFenState(state: ParsedSetupState): string {
  const rankStrings: string[] = [];
  for (const rank of RANKS) {
    let empty = 0;
    let row = "";
    for (const file of FILES) {
      const piece = state.board[`${file}${rank}`];
      if (piece) {
        if (empty > 0) {
          row += String(empty);
          empty = 0;
        }
        row += pieceToChar(piece);
      } else {
        empty += 1;
      }
    }
    if (empty > 0) {
      row += String(empty);
    }
    rankStrings.push(row);
  }

  const castlingStr =
    `${state.castling.K ? "K" : ""}${state.castling.Q ? "Q" : ""}${state.castling.k ? "k" : ""}${state.castling.q ? "q" : ""}` ||
    "-";
  const turnChar = state.turn === "white" ? "w" : "b";
  return `${rankStrings.join("/")} ${turnChar} ${castlingStr} ${state.epSquare} ${state.halfmove} ${state.fullmove}`;
}

/**
 * Quick client-side legality hint only.
 * Rust `shakmaty` remains the sole authority for saved/analysed positions.
 */
export function getSetupLegalityIssues(state: ParsedSetupState): string[] {
  const issues: string[] = [];
  let whiteKings = 0;
  let blackKings = 0;
  let backRankPawns = 0;

  for (const rank of RANKS) {
    for (const file of FILES) {
      const piece = state.board[`${file}${rank}`];
      if (!piece) {
        continue;
      }
      if (piece.symbol === "k") {
        if (piece.color === "white") {
          whiteKings += 1;
        } else {
          blackKings += 1;
        }
      }
      if (piece.symbol === "p" && (rank === "1" || rank === "8")) {
        backRankPawns += 1;
      }
    }
  }

  if (whiteKings !== 1) {
    issues.push(`Expected 1 White king (found ${whiteKings}).`);
  }
  if (blackKings !== 1) {
    issues.push(`Expected 1 Black king (found ${blackKings}).`);
  }
  if (backRankPawns > 0) {
    issues.push("Pawns cannot sit on rank 1 or rank 8.");
  }

  const isPiece = (sq: string, color: PieceColor, symbol: PieceSymbol) => {
    const p = state.board[sq];
    return p?.color === color && p.symbol === symbol;
  };
  if (
    state.castling.K &&
    (!isPiece("e1", "white", "k") || !isPiece("h1", "white", "r"))
  ) {
    issues.push(
      "White kingside castling (K) requires king on e1 and rook on h1.",
    );
  }
  if (
    state.castling.Q &&
    (!isPiece("e1", "white", "k") || !isPiece("a1", "white", "r"))
  ) {
    issues.push(
      "White queenside castling (Q) requires king on e1 and rook on a1.",
    );
  }
  if (
    state.castling.k &&
    (!isPiece("e8", "black", "k") || !isPiece("h8", "black", "r"))
  ) {
    issues.push(
      "Black kingside castling (k) requires king on e8 and rook on h8.",
    );
  }
  if (
    state.castling.q &&
    (!isPiece("e8", "black", "k") || !isPiece("a8", "black", "r"))
  ) {
    issues.push(
      "Black queenside castling (q) requires king on e8 and rook on a8.",
    );
  }

  if (state.epSquare !== "-") {
    const epRank = state.epSquare[1];
    if (state.turn === "white" && epRank !== "6") {
      issues.push("With White to move, en passant target must be on rank 6.");
    } else if (state.turn === "black" && epRank !== "3") {
      issues.push("With Black to move, en passant target must be on rank 3.");
    }
  }

  if (whiteKings === 1 && blackKings === 1 && backRankPawns === 0) {
    const fen = serializeFenState(state);
    try {
      const checker = new Chess(fen, { skipValidation: true });
      const oppColor = state.turn === "white" ? "b" : "w";
      const activeColor = state.turn === "white" ? "w" : "b";
      const oppKing = checker.findPiece({ type: "k", color: oppColor })[0];
      if (oppKing && checker.isAttacked(oppKing as Square, activeColor)) {
        issues.push(
          "The side not to move appears to be in check (illegal position).",
        );
      }
    } catch {
      issues.push("Unable to evaluate check state for this FEN.");
    }
  }

  return issues;
}

export interface PositionSetupProps {
  /** Initial FEN loaded into the editor (defaults to starting position). */
  initialFen?: string;
  /** Optional authoritative validation error returned by the Rust backend. */
  serverError?: string | null;
  /** Fired whenever the editor produces a new FEN string. */
  onChange?: (fen: string) => void;
  /** Optional callback when the user clicks "Apply position". */
  onApply?: (fen: string) => void;
}

/**
 * Interactive drag-and-click piece palette and FEN editor.
 * Provides quick client-side legality hints plus a slot for authoritative Rust validation errors.
 */
export function PositionSetup({
  initialFen = START_BOARD_FEN,
  serverError = null,
  onChange,
  onApply,
}: PositionSetupProps) {
  const idPrefix = useId();
  const [state, setState] = useState<ParsedSetupState>(
    () =>
      parseFenState(initialFen) ??
      (parseFenState(START_BOARD_FEN) as ParsedSetupState),
  );
  const [fenDraft, setFenDraft] = useState<string>(() =>
    serializeFenState(
      parseFenState(initialFen) ??
        (parseFenState(START_BOARD_FEN) as ParsedSetupState),
    ),
  );
  const [fenInputError, setFenInputError] = useState<string | null>(null);
  const [copyStatus, setCopyStatus] = useState<string | null>(null);
  const [orientation, setOrientation] = useState<PieceColor>("white");
  const [activeTool, setActiveTool] = useState<ActiveTool>({
    kind: "piece",
    color: "white",
    symbol: "q",
  });
  const [selectedSquare, setSelectedSquare] = useState<string | null>(null);

  const commitState = useCallback(
    (next: ParsedSetupState) => {
      setState(next);
      const serialized = serializeFenState(next);
      setFenDraft(serialized);
      setFenInputError(null);
      setCopyStatus(null);
      onChange?.(serialized);
    },
    [onChange],
  );

  // Sync when parent swaps initialFen explicitly.
  useEffect(() => {
    const parsed = parseFenState(initialFen);
    if (parsed) {
      setState(parsed);
      setFenDraft(serializeFenState(parsed));
      setFenInputError(null);
      setSelectedSquare(null);
    }
  }, [initialFen]);

  const displayedRanks = useMemo(
    () => (orientation === "white" ? RANKS : [...RANKS].reverse()),
    [orientation],
  );
  const displayedFiles = useMemo(
    () => (orientation === "white" ? FILES : [...FILES].reverse()),
    [orientation],
  );

  const legalityIssues = useMemo(() => getSetupLegalityIssues(state), [state]);
  const serializedFen = useMemo(() => serializeFenState(state), [state]);

  const handleSquareClick = useCallback(
    (sq: string) => {
      if (activeTool.kind === "erase") {
        const nextBoard = { ...state.board };
        delete nextBoard[sq];
        commitState({ ...state, board: nextBoard });
        setSelectedSquare(null);
        return;
      }

      if (activeTool.kind === "move") {
        if (!selectedSquare) {
          if (state.board[sq]) {
            setSelectedSquare(sq);
          }
          return;
        }
        if (selectedSquare === sq) {
          setSelectedSquare(null);
          return;
        }
        const moving = state.board[selectedSquare];
        if (!moving) {
          setSelectedSquare(null);
          return;
        }
        const nextBoard = { ...state.board };
        delete nextBoard[selectedSquare];
        nextBoard[sq] = moving;
        commitState({ ...state, board: nextBoard });
        setSelectedSquare(null);
        return;
      }

      const existing = state.board[sq];
      const nextBoard = { ...state.board };
      if (
        existing &&
        existing.color === activeTool.color &&
        existing.symbol === activeTool.symbol
      ) {
        delete nextBoard[sq];
      } else {
        nextBoard[sq] = {
          color: activeTool.color,
          symbol: activeTool.symbol,
        };
      }
      commitState({ ...state, board: nextBoard });
      setSelectedSquare(null);
    },
    [activeTool, commitState, selectedSquare, state],
  );

  const handlePaletteDragStart = useCallback(
    (
      event: DragEvent<HTMLButtonElement>,
      color: PieceColor,
      symbol: PieceSymbol,
    ) => {
      event.dataTransfer.setData(
        "text/plain",
        JSON.stringify({ kind: "palette", color, symbol }),
      );
      event.dataTransfer.effectAllowed = "copy";
    },
    [],
  );

  const handleSquareDragStart = useCallback(
    (event: DragEvent<HTMLButtonElement>, sq: string) => {
      if (!state.board[sq]) {
        event.preventDefault();
        return;
      }
      event.dataTransfer.setData(
        "text/plain",
        JSON.stringify({ kind: "square", from: sq }),
      );
      event.dataTransfer.effectAllowed = "move";
    },
    [state.board],
  );

  const handleSquareDrop = useCallback(
    (event: DragEvent<HTMLButtonElement>, targetSq: string) => {
      event.preventDefault();
      const raw = event.dataTransfer.getData("text/plain");
      if (!raw) {
        return;
      }
      try {
        const payload = JSON.parse(raw) as
          | { kind: "palette"; color: PieceColor; symbol: PieceSymbol }
          | { kind: "square"; from: string };
        const nextBoard = { ...state.board };
        if (payload.kind === "palette") {
          nextBoard[targetSq] = {
            color: payload.color,
            symbol: payload.symbol,
          };
          commitState({ ...state, board: nextBoard });
        } else if (payload.kind === "square" && payload.from !== targetSq) {
          const moving = state.board[payload.from];
          if (moving) {
            delete nextBoard[payload.from];
            nextBoard[targetSq] = moving;
            commitState({ ...state, board: nextBoard });
          }
        }
      } catch {
        // Ignore unrelated drag payloads.
      }
    },
    [commitState, state],
  );

  const handleFenInputChange = useCallback(
    (value: string) => {
      setFenDraft(value);
      setCopyStatus(null);
      const parsed = parseFenState(value);
      if (!parsed) {
        setFenInputError("Invalid FEN syntax. Check ranks, turn, and fields.");
        return;
      }
      setFenInputError(null);
      setState(parsed);
      onChange?.(serializeFenState(parsed));
    },
    [onChange],
  );

  const handleCopyFen = useCallback(async () => {
    try {
      if (navigator.clipboard?.writeText) {
        await navigator.clipboard.writeText(serializedFen);
        setCopyStatus("Copied FEN to clipboard.");
      } else {
        setCopyStatus("Clipboard API unavailable in this environment.");
      }
    } catch {
      setCopyStatus("Could not copy FEN automatically.");
    }
  }, [serializedFen]);

  const handleCastlingToggle = useCallback(
    (key: keyof CastlingFlags) => {
      commitState({
        ...state,
        castling: { ...state.castling, [key]: !state.castling[key] },
      });
    },
    [commitState, state],
  );

  const handleReset = useCallback(
    (targetFen: string) => {
      const parsed = parseFenState(targetFen);
      if (parsed) {
        setSelectedSquare(null);
        commitState(parsed);
      }
    },
    [commitState],
  );

  const turnId = `${idPrefix}-turn`;
  const epId = `${idPrefix}-ep`;
  const halfId = `${idPrefix}-halfmove`;
  const fullId = `${idPrefix}-fullmove`;
  const fenId = `${idPrefix}-fen`;

  return (
    <div className="chesslab-setup" data-testid="position-setup">
      <div className="chesslab-setup__board-col">
        <div
          className="chesslab-setup__palette-row"
          role="toolbar"
          aria-label="White pieces palette"
        >
          {PIECE_ORDER.map((symbol) => {
            const selected =
              activeTool.kind === "piece" &&
              activeTool.color === "white" &&
              activeTool.symbol === symbol;
            return (
              <button
                key={`w-${symbol}`}
                type="button"
                className="chesslab-setup__tool"
                aria-label={`Place White ${PIECE_NAMES[symbol]}`}
                aria-pressed={selected}
                draggable
                onDragStart={(e) => handlePaletteDragStart(e, "white", symbol)}
                onClick={() =>
                  setActiveTool({ kind: "piece", color: "white", symbol })
                }
              >
                <img
                  src={pieceUrl("white", symbol)}
                  alt=""
                  aria-hidden="true"
                  draggable={false}
                />
              </button>
            );
          })}
        </div>

        {/* biome-ignore lint/a11y/useSemanticElements: 8x8 interactive CSS grid avoids browser fieldset grid sizing quirks. */}
        <div
          className="chesslab-setup__grid"
          role="group"
          aria-label="Board setup grid"
        >
          {displayedRanks.map((rank, rIdx) =>
            displayedFiles.map((file, fIdx) => {
              const sq = `${file}${rank}`;
              const piece = state.board[sq];
              const isDark = (FILES.indexOf(file) + Number(rank)) % 2 === 0;
              const isSelected = selectedSquare === sq;
              const label = piece
                ? `${sq}, ${piece.color} ${PIECE_NAMES[piece.symbol]}`
                : `${sq}, empty`;

              return (
                <button
                  key={sq}
                  type="button"
                  data-square={sq}
                  className={[
                    "chesslab-setup__square",
                    isDark ? "chesslab-setup__square--dark" : "",
                  ]
                    .filter(Boolean)
                    .join(" ")}
                  style={
                    isSelected
                      ? { boxShadow: "inset 0 0 0 3px var(--accent, #38bd8e)" }
                      : undefined
                  }
                  aria-label={label}
                  draggable={Boolean(piece)}
                  onDragStart={(e) => handleSquareDragStart(e, sq)}
                  onDragOver={(e) => e.preventDefault()}
                  onDrop={(e) => handleSquareDrop(e, sq)}
                  onClick={() => handleSquareClick(sq)}
                >
                  {fIdx === 0 && (
                    <span
                      className="chesslab-setup__coord-rank"
                      aria-hidden="true"
                    >
                      {rank}
                    </span>
                  )}
                  {rIdx === 7 && (
                    <span
                      className="chesslab-setup__coord-file"
                      aria-hidden="true"
                    >
                      {file}
                    </span>
                  )}
                  {piece && (
                    <img
                      src={pieceUrl(piece.color, piece.symbol)}
                      alt=""
                      aria-hidden="true"
                      draggable={false}
                    />
                  )}
                </button>
              );
            }),
          )}
        </div>

        <div
          className="chesslab-setup__palette-row"
          role="toolbar"
          aria-label="Black pieces and tools"
        >
          {PIECE_ORDER.map((symbol) => {
            const selected =
              activeTool.kind === "piece" &&
              activeTool.color === "black" &&
              activeTool.symbol === symbol;
            return (
              <button
                key={`b-${symbol}`}
                type="button"
                className="chesslab-setup__tool"
                aria-label={`Place Black ${PIECE_NAMES[symbol]}`}
                aria-pressed={selected}
                draggable
                onDragStart={(e) => handlePaletteDragStart(e, "black", symbol)}
                onClick={() =>
                  setActiveTool({ kind: "piece", color: "black", symbol })
                }
              >
                <img
                  src={pieceUrl("black", symbol)}
                  alt=""
                  aria-hidden="true"
                  draggable={false}
                />
              </button>
            );
          })}
          <button
            type="button"
            className="chesslab-setup__tool"
            aria-pressed={activeTool.kind === "move"}
            onClick={() => setActiveTool({ kind: "move" })}
          >
            Move
          </button>
          <button
            type="button"
            className="chesslab-setup__tool"
            aria-pressed={activeTool.kind === "erase"}
            onClick={() => setActiveTool({ kind: "erase" })}
          >
            Erase
          </button>
        </div>
      </div>

      <div className="chesslab-setup__controls">
        <fieldset className="chesslab-setup__fieldset">
          <legend className="chesslab-setup__legend">Turn &amp; Board</legend>
          <div className="chesslab-setup__inline">
            <label htmlFor={turnId}>Side to move</label>
            <select
              id={turnId}
              className="chesslab-setup__num"
              style={{ width: "auto" }}
              value={state.turn}
              onChange={(e) =>
                commitState({
                  ...state,
                  turn: e.target.value === "black" ? "black" : "white",
                })
              }
            >
              <option value="white">White</option>
              <option value="black">Black</option>
            </select>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() =>
                setOrientation((o) => (o === "white" ? "black" : "white"))
              }
            >
              Flip board
            </button>
          </div>
          <div className="chesslab-setup__inline">
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => handleReset(START_BOARD_FEN)}
            >
              Start position
            </button>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => handleReset(EMPTY_BOARD_FEN)}
            >
              Clear board
            </button>
          </div>
        </fieldset>

        <fieldset className="chesslab-setup__fieldset">
          <legend className="chesslab-setup__legend">Castling rights</legend>
          <div className="chesslab-setup__inline">
            {(
              [
                ["K", "White O-O (K)"],
                ["Q", "White O-O-O (Q)"],
                ["k", "Black O-O (k)"],
                ["q", "Black O-O-O (q)"],
              ] as const
            ).map(([flag, label]) => {
              const checkboxId = `${idPrefix}-castle-${flag}`;
              return (
                <label
                  key={flag}
                  htmlFor={checkboxId}
                  style={{
                    display: "inline-flex",
                    gap: "6px",
                    alignItems: "center",
                  }}
                >
                  <input
                    id={checkboxId}
                    type="checkbox"
                    checked={state.castling[flag]}
                    onChange={() => handleCastlingToggle(flag)}
                  />
                  <span>{label}</span>
                </label>
              );
            })}
          </div>
        </fieldset>

        <fieldset className="chesslab-setup__fieldset">
          <legend className="chesslab-setup__legend">
            En passant &amp; Move counters
          </legend>
          <div className="chesslab-setup__inline">
            <div className="chesslab-setup__field">
              <label htmlFor={epId}>En passant square</label>
              <select
                id={epId}
                className="chesslab-setup__num"
                value={state.epSquare}
                onChange={(e) =>
                  commitState({ ...state, epSquare: e.target.value })
                }
              >
                {EP_SQUARES.map((sq) => (
                  <option key={sq} value={sq}>
                    {sq === "-" ? "None (-)" : sq}
                  </option>
                ))}
              </select>
            </div>
            <div className="chesslab-setup__field">
              <label htmlFor={halfId}>Halfmove clock</label>
              <input
                id={halfId}
                type="number"
                min={0}
                className="chesslab-setup__num"
                value={state.halfmove}
                onChange={(e) => {
                  const next = Math.max(
                    0,
                    Math.trunc(Number(e.target.value) || 0),
                  );
                  commitState({ ...state, halfmove: next });
                }}
              />
            </div>
            <div className="chesslab-setup__field">
              <label htmlFor={fullId}>Fullmove number</label>
              <input
                id={fullId}
                type="number"
                min={1}
                className="chesslab-setup__num"
                value={state.fullmove}
                onChange={(e) => {
                  const next = Math.max(
                    1,
                    Math.trunc(Number(e.target.value) || 1),
                  );
                  commitState({ ...state, fullmove: next });
                }}
              />
            </div>
          </div>
        </fieldset>

        <div className="chesslab-setup__field">
          <label htmlFor={fenId}>FEN string</label>
          <div style={{ display: "flex", gap: "8px" }}>
            <input
              id={fenId}
              type="text"
              className="chesslab-setup__input"
              value={fenDraft}
              onChange={(e) => handleFenInputChange(e.target.value)}
              spellCheck={false}
              autoComplete="off"
            />
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void handleCopyFen()}
            >
              Copy FEN
            </button>
          </div>
          {copyStatus && (
            <span style={{ fontSize: "11px", color: "var(--text-muted)" }}>
              {copyStatus}
            </span>
          )}
        </div>

        {fenInputError && (
          <div
            role="alert"
            className="chesslab-setup__hint chesslab-setup__hint--error"
          >
            {fenInputError}
          </div>
        )}

        {legalityIssues.length > 0 ? (
          <div
            role="status"
            className="chesslab-setup__hint chesslab-setup__hint--warn"
            data-testid="setup-legality-hints"
          >
            <strong>
              Quick legality hint (Rust shakmaty validates on apply):
            </strong>
            <ul className="chesslab-setup__hint-list">
              {legalityIssues.map((issue) => (
                <li key={issue}>{issue}</li>
              ))}
            </ul>
          </div>
        ) : (
          <div
            role="status"
            className="chesslab-setup__hint chesslab-setup__hint--ok"
            data-testid="setup-legality-hints"
          >
            Quick legality hint: looks legal. Rust shakmaty validates
            authoritatively on apply.
          </div>
        )}

        {serverError && (
          <div
            role="alert"
            className="chesslab-setup__hint chesslab-setup__hint--error"
            data-testid="setup-server-error"
          >
            <strong>Validation error:</strong> {serverError}
          </div>
        )}

        {onApply && (
          <div>
            <button
              type="button"
              className="btn btn-primary"
              disabled={Boolean(fenInputError)}
              onClick={() => onApply(serializedFen)}
            >
              Apply position
            </button>
          </div>
        )}
      </div>
    </div>
  );
}
