// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from "react";
import bB from "../../assets/cburnett/bB.svg";
import bK from "../../assets/cburnett/bK.svg";
import bN from "../../assets/cburnett/bN.svg";
import bP from "../../assets/cburnett/bP.svg";
import bQ from "../../assets/cburnett/bQ.svg";
import bR from "../../assets/cburnett/bR.svg";
import wB from "../../assets/cburnett/wB.svg";
import wK from "../../assets/cburnett/wK.svg";
import wN from "../../assets/cburnett/wN.svg";
import wP from "../../assets/cburnett/wP.svg";
import wQ from "../../assets/cburnett/wQ.svg";
import wR from "../../assets/cburnett/wR.svg";

export type PromotionPiece = "q" | "r" | "b" | "n";
export type PieceColor = "white" | "black";
export type PieceSymbol = "k" | "q" | "r" | "b" | "n" | "p";
export type PieceCode =
  | "wK"
  | "wQ"
  | "wR"
  | "wB"
  | "wN"
  | "wP"
  | "bK"
  | "bQ"
  | "bR"
  | "bB"
  | "bN"
  | "bP";

/** Bundled Wikimedia Commons cburnett SVG URLs (GPL-2.0-or-later). */
export const CBURNETT_PIECE_URLS: Readonly<Record<PieceCode, string>> = {
  wK,
  wQ,
  wR,
  wB,
  wN,
  wP,
  bK,
  bQ,
  bR,
  bB,
  bN,
  bP,
};

const PROMOTION_OPTIONS: ReadonlyArray<{
  piece: PromotionPiece;
  label: string;
  hotkey: string;
}> = [
  { piece: "q", label: "Queen", hotkey: "Q" },
  { piece: "r", label: "Rook", hotkey: "R" },
  { piece: "b", label: "Bishop", hotkey: "B" },
  { piece: "n", label: "Knight", hotkey: "N" },
];

export function pieceUrl(color: PieceColor, symbol: PieceSymbol): string {
  const prefix = color === "white" ? "w" : "b";
  const code = `${prefix}${symbol.toUpperCase()}` as PieceCode;
  return CBURNETT_PIECE_URLS[code];
}

export interface PromotionChooserProps {
  color: PieceColor;
  square?: string;
  onSelect: (piece: PromotionPiece) => void;
  onCancel: () => void;
}

/**
 * Accessible promotion picker for Queen, Rook, Bishop, and Knight.
 * Supports Escape to cancel and Q/R/B/N hotkeys.
 */
export function PromotionChooser({
  color,
  square,
  onSelect,
  onCancel,
}: PromotionChooserProps) {
  const firstBtnRef = useRef<HTMLButtonElement | null>(null);

  useEffect(() => {
    firstBtnRef.current?.focus();
  }, []);

  useEffect(() => {
    const handleKeyDown = (event: KeyboardEvent) => {
      if (event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        onCancel();
        return;
      }
      const lower = event.key.toLowerCase();
      if (lower === "q" || lower === "r" || lower === "b" || lower === "n") {
        event.preventDefault();
        event.stopPropagation();
        onSelect(lower);
      }
    };
    window.addEventListener("keydown", handleKeyDown);
    return () => {
      window.removeEventListener("keydown", handleKeyDown);
    };
  }, [onCancel, onSelect]);

  return (
    <div className="chesslab-promotion-backdrop" data-testid="promotion-dialog">
      <div
        role="dialog"
        aria-modal="true"
        aria-label={
          square
            ? `Choose promotion piece for ${square}`
            : "Choose promotion piece"
        }
        className="chesslab-promotion-dialog"
      >
        <p className="chesslab-promotion-title">
          {square ? `Promote on ${square}` : "Promote pawn"}
        </p>
        <div className="chesslab-promotion-grid">
          {PROMOTION_OPTIONS.map((opt, idx) => (
            <button
              key={opt.piece}
              ref={idx === 0 ? firstBtnRef : undefined}
              type="button"
              className="chesslab-promotion-btn"
              aria-label={`Promote to ${opt.label}`}
              onClick={() => onSelect(opt.piece)}
            >
              <img
                src={pieceUrl(color, opt.piece)}
                alt=""
                aria-hidden="true"
                draggable={false}
              />
              <span>
                {opt.label} ({opt.hotkey})
              </span>
            </button>
          ))}
        </div>
        <button
          type="button"
          className="chesslab-promotion-cancel"
          onClick={onCancel}
        >
          Cancel (Esc)
        </button>
      </div>
    </div>
  );
}
