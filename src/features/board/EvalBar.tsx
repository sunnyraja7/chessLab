// SPDX-License-Identifier: GPL-3.0-or-later

import "./ChessBoard.css";

/** Lichess published logistic expected-score constant (SPEC Part 5.2). */
const LICHESS_CP_SCALE = -0.00368208;
const CP_CLAMP = 1000;

export interface EvalScoreInput {
  /** Centipawn evaluation from White's perspective, or null/undefined if unanalysed. */
  cpWhite?: number | null;
  /** Mate distance from White's perspective (+N White mates, -N Black mates). */
  mateWhite?: number | null;
}

/** Clamp a numeric value cleanly to `[min, max]`. */
function clamp(value: number, min: number, max: number): number {
  return Math.min(max, Math.max(min, value));
}

/**
 * Compute White's expected winning score in `[0, 1]` using Lichess's E(cp) curve.
 * Returns `null` when no evaluation is present.
 */
export function expectedScoreWhite(input: EvalScoreInput): number | null {
  if (input.mateWhite !== null && input.mateWhite !== undefined) {
    if (!Number.isFinite(input.mateWhite)) {
      return null;
    }
    if (input.mateWhite > 0) {
      return 1;
    }
    if (input.mateWhite < 0) {
      return 0;
    }
    return 0.5;
  }
  if (input.cpWhite === null || input.cpWhite === undefined) {
    return null;
  }
  if (!Number.isFinite(input.cpWhite)) {
    return null;
  }
  const clamped = clamp(input.cpWhite, -CP_CLAMP, CP_CLAMP);
  return 1 / (1 + Math.exp(LICHESS_CP_SCALE * clamped));
}

/**
 * Convert White's eval score to visual bar height percentage `[0, 100]`.
 * Non-mate scores are clamped to `[5, 95]` so both sides stay legible.
 */
export function evalToWhitePercent(input: EvalScoreInput): number {
  if (input.mateWhite !== null && input.mateWhite !== undefined) {
    if (!Number.isFinite(input.mateWhite)) {
      return 50;
    }
    if (input.mateWhite > 0) {
      return 100;
    }
    if (input.mateWhite < 0) {
      return 0;
    }
    return 50;
  }
  const expected = expectedScoreWhite(input);
  if (expected === null) {
    return 50;
  }
  return clamp(expected * 100, 5, 95);
}

/**
 * Format White-perspective evaluation for compact display (`+1.4`, `-3.2`, `M3`, `-M3`, `—`).
 */
export function formatEval(input: EvalScoreInput): string {
  if (input.mateWhite !== null && input.mateWhite !== undefined) {
    if (!Number.isFinite(input.mateWhite)) {
      return "—";
    }
    const n = Math.trunc(input.mateWhite);
    if (n > 0) {
      return `M${n}`;
    }
    if (n < 0) {
      return `-M${Math.abs(n)}`;
    }
    return "#";
  }
  if (
    input.cpWhite === null ||
    input.cpWhite === undefined ||
    !Number.isFinite(input.cpWhite)
  ) {
    return "—";
  }
  const pawns = input.cpWhite / 100;
  if (Math.abs(pawns) < 0.05) {
    return "0.0";
  }
  return pawns > 0 ? `+${pawns.toFixed(1)}` : pawns.toFixed(1);
}

export interface EvalBarProps extends EvalScoreInput {
  /** Board orientation; White is on the bottom when `"white"`, top when `"black"`. */
  orientation?: "white" | "black";
  /** Optional explicit height (CSS length or pixel number). */
  height?: number | string;
  className?: string;
}

/**
 * Vertical White-perspective evaluation bar scaled with Lichess `E(cp)`.
 * Displays `—` when unanalysed and flips cleanly when board orientation flips.
 */
export function EvalBar({
  cpWhite = null,
  mateWhite = null,
  orientation = "white",
  height,
  className,
}: EvalBarProps) {
  const input: EvalScoreInput = { cpWhite, mateWhite };
  const label = formatEval(input);
  const isUnanalysed = label === "—";
  const whitePct = isUnanalysed ? 50 : evalToWhitePercent(input);
  const blackPct = 100 - whitePct;
  const whiteWinning = whitePct >= 50;

  // Put label on the winning side's end (bottom for White in standard orientation, top when flipped).
  const flipped = orientation === "black";
  const labelAtTop = flipped ? whiteWinning : !whiteWinning;
  const labelOnWhite = whiteWinning;

  const valueText = isUnanalysed
    ? "Unanalysed"
    : mateWhite !== null && mateWhite !== undefined
      ? mateWhite > 0
        ? `White mates in ${Math.abs(Math.trunc(mateWhite))}`
        : mateWhite < 0
          ? `Black mates in ${Math.abs(Math.trunc(mateWhite))}`
          : "Checkmate"
      : `${label} (White perspective)`;

  const rootClasses = [
    "chesslab-eval-bar",
    flipped ? "chesslab-eval-bar--flipped" : "",
    className ?? "",
  ]
    .filter(Boolean)
    .join(" ");

  const labelClasses = [
    "chesslab-eval-bar__label",
    labelAtTop
      ? "chesslab-eval-bar__label--top"
      : "chesslab-eval-bar__label--bottom",
    labelOnWhite
      ? "chesslab-eval-bar__label--on-white"
      : "chesslab-eval-bar__label--on-black",
  ].join(" ");

  return (
    // biome-ignore lint/a11y/useSemanticElements: layered white/black chess eval bar with positioned label cannot be styled reliably with native <meter>.
    <div
      role="meter"
      aria-label="Evaluation bar"
      aria-valuemin={0}
      aria-valuemax={100}
      aria-valuenow={Math.round(whitePct)}
      aria-valuetext={valueText}
      data-orientation={orientation}
      data-white-pct={whitePct.toFixed(1)}
      className={rootClasses}
      style={height !== undefined ? { height } : undefined}
    >
      <div
        className="chesslab-eval-bar__black"
        style={{ height: `${blackPct}%` }}
        data-testid="eval-bar-black"
      />
      <div
        className="chesslab-eval-bar__white"
        style={{ height: `${whitePct}%` }}
        data-testid="eval-bar-white"
      />
      <div className="chesslab-eval-bar__midline" aria-hidden="true" />
      <span className={labelClasses} data-testid="eval-bar-label">
        {label}
      </span>
    </div>
  );
}
