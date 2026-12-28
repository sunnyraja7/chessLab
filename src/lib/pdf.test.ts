// @vitest-environment node
// SPDX-License-Identifier: GPL-3.0-or-later

import type { DynamicContent, TDocumentDefinitions } from "pdfmake/interfaces";
import { afterEach, describe, expect, it, vi } from "vitest";
import {
  buildGameReportDefinition,
  buildProgressReportDefinition,
  CHESSLAB_PDF_DISCLAIMER,
  EMPTY_VALUE,
  formatClassificationLabel,
  formatEvalWhite,
  formatNullableDelta,
  formatNullableNumber,
  type GameReportInput,
  type ProgressReportInput,
  renderGameReportPdf,
  renderPdfBytes,
  renderProgressReportPdf,
  sanitizePdfText,
} from "./pdf";

function collectTexts(node: unknown, out: string[] = []): string[] {
  if (typeof node === "string") {
    out.push(node);
    return out;
  }
  if (Array.isArray(node)) {
    for (const item of node) {
      collectTexts(item, out);
    }
    return out;
  }
  if (typeof node === "object" && node !== null) {
    for (const [key, value] of Object.entries(node)) {
      if (
        key === "text" ||
        key === "stack" ||
        key === "columns" ||
        key === "body" ||
        key === "table" ||
        key === "content"
      ) {
        collectTexts(value, out);
      }
    }
  }
  return out;
}

function collectForbiddenKeys(node: unknown, found: string[] = []): string[] {
  const forbidden = new Set([
    "link",
    "url",
    "image",
    "images",
    "svg",
    "attachments",
  ]);
  if (Array.isArray(node)) {
    for (const item of node) {
      collectForbiddenKeys(item, found);
    }
    return found;
  }
  if (typeof node === "object" && node !== null) {
    for (const [key, value] of Object.entries(node)) {
      if (forbidden.has(key)) {
        found.push(key);
      }
      collectForbiddenKeys(value, found);
    }
  }
  return found;
}

function findTableRowByCell(node: unknown, match: string): string[] | null {
  if (Array.isArray(node)) {
    for (const item of node) {
      const hit = findTableRowByCell(item, match);
      if (hit) {
        return hit;
      }
    }
    return null;
  }
  if (typeof node === "object" && node !== null) {
    if (
      "table" in node &&
      typeof node.table === "object" &&
      node.table !== null &&
      "body" in node.table &&
      Array.isArray(node.table.body)
    ) {
      for (const row of node.table.body) {
        if (!Array.isArray(row)) {
          continue;
        }
        const cells = row.map((cell) => collectTexts(cell).join(""));
        if (cells.includes(match)) {
          return cells;
        }
      }
    }
  }
  return null;
}

function evaluateFooterText(
  def: TDocumentDefinitions,
  page = 1,
  total = 3,
): string {
  const footer = def.footer;
  expect(typeof footer).toBe("function");
  const evaluated = (footer as DynamicContent)(page, total, {
    width: 595.28,
    height: 841.89,
    orientation: "portrait",
  });
  return collectTexts(evaluated).join(" ");
}

function decodeAscii(bytes: Uint8Array): string {
  return new TextDecoder("latin1").decode(bytes);
}

const COMPLETE_GAME: GameReportInput = {
  game: {
    white: "Alice Example",
    black: "Bob Opponent",
    white_elo: 1842,
    black_elo: 1795,
    played_date: "2026-12-20",
    utc_time: "14:30:00",
    result: "1-0",
    termination: "Normal",
    time_control: "600+5",
    eco: "C50",
    opening_name: "Italian Game: Giuoco Piano",
    platform: "lichess",
    user_color: "white",
    ply_count: 6,
  },
  analysis: {
    profile: "Deep (2,000,000 nodes)",
    engine_name: "Stockfish 19",
    classifier_version: 1,
    status: "complete",
  },
  white_summary: {
    accuracy: 91.4,
    acpl: 18.2,
    scored_moves: 2,
    class_counts: {
      book: 1,
      forced: 0,
      brilliant: 0,
      great: 1,
      missed_win: 0,
      best: 1,
      excellent: 0,
      good: 0,
      inaccuracy: 0,
      mistake: 0,
      blunder: 0,
    },
  },
  black_summary: {
    accuracy: 58.6,
    acpl: 112.5,
    scored_moves: 2,
    class_counts: {
      book: 1,
      forced: 0,
      brilliant: 0,
      great: 0,
      missed_win: 1,
      best: 0,
      excellent: 0,
      good: 0,
      inaccuracy: 0,
      mistake: 1,
      blunder: 0,
    },
  },
  moves: [
    {
      ply: 1,
      san: "e4",
      best_san: "e4",
      before_cp_white: 20,
      after_cp_white: 25,
      loss: 0,
      cpl: 0,
      classification: "book",
      phase: "opening",
    },
    {
      ply: 2,
      san: "e5",
      best_san: "e5",
      before_cp_white: 25,
      after_cp_white: 30,
      loss: 0.01,
      cpl: 5,
      classification: "book",
      phase: "opening",
    },
    {
      ply: 3,
      san: "Bc4",
      best_san: "Nf3",
      before_cp_white: 30,
      after_cp_white: 22,
      loss: 0.01,
      cpl: 8,
      classification: "great",
      phase: "opening",
      comment: "Classical Italian setup.",
    },
    {
      ply: 4,
      san: "Ke7",
      best_san: "Nc6",
      before_cp_white: 22,
      after_cp_white: 410,
      loss: 0.34,
      cpl: 388,
      classification: "mistake",
      phase: "middlegame",
      is_critical: true,
      tags: ["king_safety", "missed_defence"],
      explanation: {
        played: "You played 2... Ke7.",
        recommended: "You should have played 2... Nc6.",
        why_weaker: "Winning chance dropped by 34.0% (388 cp loss).",
        opponent_line_san: "3. Qh5 g6 4. Qxe5+",
        missed_idea:
          "Developing a piece while keeping the king shielded on e8.",
        position_change:
          "The position shifted from roughly equal to clearly winning for White.",
        lesson:
          "Avoid moving your king into the center before developing minor pieces.",
        used_fallback: false,
        confirmed_tags: ["king_safety"],
      },
    },
    {
      ply: 5,
      san: "Qxe5#",
      best_san: "Qxe5#",
      before_mate_white: 1,
      after_mate_white: 0,
      loss: 0,
      cpl: 0,
      classification: "best",
      phase: "middlegame",
      tags: ["slower_mate"],
    },
  ],
  notes: [
    {
      ply: 4,
      body: "Forgot to keep the king safe early.",
    },
    {
      body: "Overall good opening discipline.",
    },
  ],
  repertoire_deviation: {
    repertoire_name: "White Italian Mainline",
    owner_color: "white",
    matched_plies: 3,
    first_deviation_ply: 4,
    deviated_by: "opponent",
    played_san: "Ke7",
    expected_preferred_san: ["Nc6", "Nf6"],
    note: "Opponent left theory early.",
  },
  generated_at: "2026-12-27T08:30:00Z",
};

const COMPLETE_PROGRESS: ProgressReportInput = {
  window_label: "Last 30 days",
  current_range: ["2026-11-27", "2026-12-27"],
  preceding_range: ["2026-10-28", "2026-11-26"],
  filters: {
    platform: "lichess",
    time_control: "600+5",
    color: "white",
  },
  undated_excluded_count: 3,
  mixed_runs_warning: {
    profiles: ["Quick", "Deep"],
    classifier_versions: [1, 2],
    message: "Some analysed games use different engine profiles.",
  },
  current: {
    sample_sizes: {
      in_scope_games: 30,
      result_eligible_games: 28,
      analysis_eligible_complete_games: 24,
      partial_runs_in_scope: 2,
      owner_scored_moves_non_book_non_forced: 612,
    },
    wins: 16,
    draws: 4,
    losses: 8,
    win_pct: 57.1,
    draw_pct: 14.3,
    loss_pct: 28.6,
    score_pct: 64.3,
    analysed_pct: 80.0,
    avg_accuracy: 81.2,
    acpl: 41.5,
    blunders_per_game_complete: 1.25,
    mistakes_per_game_complete: 2.1,
    inaccuracies_per_game_complete: 3.4,
    rates_per_100_scored_moves: {
      blunder: 4.9,
      mistake: 8.2,
      inaccuracy: 13.3,
      missed_win: 1.1,
    },
    phase_stats: {
      opening: {
        scored_move_count: 140,
        accuracy: 88.5,
        acpl: 22.1,
        inaccuracies: 8,
        mistakes: 3,
        blunders: 1,
        missed_wins: 0,
      },
      middlegame: {
        scored_move_count: 320,
        accuracy: 79.0,
        acpl: 48.2,
        inaccuracies: 24,
        mistakes: 16,
        blunders: 10,
        missed_wins: 4,
      },
      endgame: {
        scored_move_count: 152,
        accuracy: 76.4,
        acpl: 55.8,
        inaccuracies: 9,
        mistakes: 6,
        blunders: 4,
        missed_wins: 2,
      },
    },
    time_trouble: {
      in_trouble_moves: 45,
      outside_trouble_moves: 567,
      in_trouble_error_rate: 28.9,
      outside_trouble_error_rate: 11.4,
      in_trouble_accuracy: 64.2,
      outside_trouble_accuracy: 82.8,
    },
  },
  preceding: {
    sample_sizes: {
      in_scope_games: 25,
      result_eligible_games: 25,
      analysis_eligible_complete_games: 20,
      partial_runs_in_scope: 1,
      owner_scored_moves_non_book_non_forced: 510,
    },
    wins: 12,
    draws: 3,
    losses: 10,
    win_pct: 48.0,
    draw_pct: 12.0,
    loss_pct: 40.0,
    score_pct: 54.0,
    analysed_pct: 80.0,
    avg_accuracy: 77.6,
    acpl: 49.0,
    blunders_per_game_complete: 1.75,
    mistakes_per_game_complete: 2.4,
    inaccuracies_per_game_complete: 3.6,
    rates_per_100_scored_moves: {
      blunder: 6.8,
      mistake: 9.4,
      inaccuracy: 14.1,
      missed_win: 1.5,
    },
    phase_stats: {
      opening: {
        scored_move_count: 110,
        accuracy: 86.0,
        acpl: 26.4,
        inaccuracies: 9,
        mistakes: 4,
        blunders: 2,
        missed_wins: 0,
      },
      middlegame: {
        scored_move_count: 270,
        accuracy: 75.5,
        acpl: 55.0,
        inaccuracies: 21,
        mistakes: 18,
        blunders: 12,
        missed_wins: 3,
      },
      endgame: {
        scored_move_count: 130,
        accuracy: 74.0,
        acpl: 59.1,
        inaccuracies: 10,
        mistakes: 7,
        blunders: 5,
        missed_wins: 1,
      },
    },
  },
  openings: [
    {
      eco: "C50",
      opening_name: "Italian Game",
      games: 12,
      result_games: 12,
      analysed_games: 10,
      wins: 8,
      draws: 1,
      losses: 3,
      score_pct: 70.8,
      avg_accuracy: 84.5,
      acpl: 34.0,
    },
    {
      eco: "B20",
      opening_name: "Sicilian Defense",
      games: 5,
      result_games: 0,
      analysed_games: 0,
      wins: 0,
      draws: 0,
      losses: 0,
      score_pct: 0,
      avg_accuracy: 0,
      acpl: 0,
    },
  ],
  weaknesses: [
    {
      tag: "hanging_piece",
      direction: "allowed",
      status: "weakness",
      count: 9,
      games_affected: 6,
      analysed_games: 24,
      rate_per_100_scored_moves: 1.47,
      total_expected_points_lost: 2.35,
      trend_label: "Worsening",
    },
    {
      tag: "knight_fork",
      direction: "allowed",
      status: "too_little_data",
      count: 3,
      games_affected: 2,
      analysed_games: 24,
      rate_per_100_scored_moves: 0.49,
      total_expected_points_lost: 0.85,
      trend_label: "Too little data",
    },
  ],
  generated_at: "2026-12-27T08:30:00Z",
};

describe("pdf formatting helpers", () => {
  it("sanitizes control characters while keeping UTF-8 intact", () => {
    expect(sanitizePdfText("  Гарри\0 Каспаров\r\nŁukasz  ")).toBe(
      "Гарри Каспаров\nŁukasz",
    );
    expect(sanitizePdfText("   ")).toBe(EMPTY_VALUE);
    expect(sanitizePdfText(null)).toBe(EMPTY_VALUE);
  });

  it("formats null, non-finite, and zero-denominator values as em-dash", () => {
    expect(formatNullableNumber(null, 1, "%")).toBe(EMPTY_VALUE);
    expect(formatNullableNumber(Number.NaN, 1, "%")).toBe(EMPTY_VALUE);
    expect(formatNullableNumber(Number.POSITIVE_INFINITY, 1, "%")).toBe(
      EMPTY_VALUE,
    );
    expect(formatNullableNumber(0, 1, "%", 0)).toBe(EMPTY_VALUE);
    expect(formatNullableNumber(81.24, 1, "%", 10)).toBe("81.2%");

    expect(formatNullableDelta(80, null, 1, " pp")).toBe(EMPTY_VALUE);
    expect(formatNullableDelta(80, 75, 1, " pp", 10, 0)).toBe(EMPTY_VALUE);
    expect(formatNullableDelta(81.2, 77.6, 1, " pp")).toBe("+3.6 pp");
    expect(formatNullableDelta(41.5, 49.0, 1)).toBe("-7.5");
  });

  it("formats centipawn and mate evaluations honestly", () => {
    expect(formatEvalWhite(null, null)).toBe(EMPTY_VALUE);
    expect(formatEvalWhite(125, null)).toBe("+1.25");
    expect(formatEvalWhite(-80, null)).toBe("-0.80");
    expect(formatEvalWhite(0, null)).toBe("0.00");
    expect(formatEvalWhite(null, 3)).toBe("#3");
    expect(formatEvalWhite(null, -2)).toBe("-#2");
    expect(formatEvalWhite(null, 0)).toBe("Mate");
  });

  it("includes both symbol and label for every classification", () => {
    expect(formatClassificationLabel("brilliant")).toBe("[!!] Brilliant");
    expect(formatClassificationLabel("blunder")).toBe("[??] Blunder");
    expect(formatClassificationLabel("missed_win")).toBe("[x] Missed win");
    expect(formatClassificationLabel(null)).toBe(EMPTY_VALUE);
  });
});

describe("buildGameReportDefinition", () => {
  it("builds a complete game review PDF definition with all required sections", () => {
    const def = buildGameReportDefinition(COMPLETE_GAME);
    const text = collectTexts(def.content).join("\n");

    expect(def.pageSize).toBe("A4");
    expect(def.defaultStyle?.font).toBe("Roboto");
    expect(collectForbiddenKeys(def.content)).toEqual([]);

    expect(text).toContain("Alice Example (1842)");
    expect(text).toContain("Bob Opponent (1795)");
    expect(text).toContain("2026-12-20 14:30:00 UTC");
    expect(text).toContain("600+5");
    expect(text).toContain("C50 — Italian Game: Giuoco Piano");
    expect(text).toContain("lichess");
    expect(text).toContain("Deep (2,000,000 nodes)");
    expect(text).toContain("Stockfish 19");
    expect(text).toContain("v1 (complete)");

    expect(text).toContain("ChessLab accuracy");
    expect(text).toContain("91.4%");
    expect(text).toContain("58.6%");
    expect(text).toContain("18.2");
    expect(text).toContain("112.5");
    expect(text).toContain("[??] Blunder");
    expect(text).toContain("[x] Missed win");
    expect(text).toContain("[Bk] Book");

    expect(text).toContain("King safety");
    expect(text).toContain("Missed defence");
    expect(text).toContain("Critical");
    expect(text).toContain("Slower mate");
    expect(text).toContain("#1");
    expect(text).toContain("Mate");

    expect(text).toContain("1. What you played:");
    expect(text).toContain("2. What you should have played:");
    expect(text).toContain("3. Why yours was weaker:");
    expect(text).toContain("4. What the opponent can now do:");
    expect(text).toContain("5. The idea you missed:");
    expect(text).toContain("6. How the position changes:");
    expect(text).toContain("7. What to learn:");
    expect(text).toContain("3. Qh5 g6 4. Qxe5+");

    expect(text).toContain("Forgot to keep the king safe early.");
    expect(text).toContain("Classical Italian setup.");
    expect(text).toContain("Repertoire Deviation Summary");
    expect(text).toContain("Opponent left the repertoire at 2... with Ke7");

    const footerText = evaluateFooterText(def, 2, 4);
    expect(footerText).toContain(CHESSLAB_PDF_DISCLAIMER);
    expect(footerText).toContain("Page 2 of 4");
  });

  it("handles partial analysis without interpolating missing values", () => {
    const def = buildGameReportDefinition({
      game: {
        white: "Player A",
        black: "Player B",
        result: "*",
      },
      analysis: {
        profile: "Quick",
        classifier_version: 2,
        status: "partial",
      },
      white_summary: {
        accuracy: 0,
        acpl: 0,
        scored_moves: 0,
      },
      black_summary: {
        accuracy: null,
        acpl: null,
        scored_moves: 0,
      },
      moves: [
        {
          ply: 1,
          san: "d4",
          before_cp_white: null,
          after_cp_white: null,
          loss: null,
          cpl: null,
          classification: null,
        },
        {
          ply: 2,
          san: "f6",
          classification: "blunder",
          explanation: null,
        },
      ],
    });
    const text = collectTexts(def.content).join("\n");

    expect(text).toContain("Partial analysis:");
    expect(text).not.toContain("0.0%");
    expect(text).toContain(
      "No structured explanations are stored for the significant mistakes in this report.",
    );
    expect(text).toContain(EMPTY_VALUE);
  });

  it("handles completely empty games honestly", () => {
    const def = buildGameReportDefinition({ game: {} });
    const text = collectTexts(def.content).join("\n");

    expect(text).toContain("No moves recorded for this game.");
    expect(text).toContain("No game notes or move comments recorded.");
    expect(text).not.toContain("Repertoire Deviation Summary");
    expect(text).not.toContain("0.0%");
    expect(evaluateFooterText(def)).toContain(CHESSLAB_PDF_DISCLAIMER);
  });

  it("keeps non-English UTF-8 and HTML/URL-like PGN strings as literal plain text", () => {
    const def = buildGameReportDefinition({
      game: {
        white: "<b>Гарри Каспаров</b>",
        black: "Łukasz Dąbrowski <script>alert(1)</script>",
        opening_name: "Sicilian — Najdorf (Γεώργιος)",
        result: "1-0",
      },
      notes: [
        {
          body: "Check José Raúl Capablanca note https://evil.example/x <img src=x>",
        },
      ],
      moves: [
        {
          ply: 1,
          san: "e4",
          comment: "Magnus Østergaard — plain text only!",
        },
      ],
    });
    const text = collectTexts(def.content).join("\n");

    expect(collectForbiddenKeys(def.content)).toEqual([]);
    expect(text).toContain("<b>Гарри Каспаров</b>");
    expect(text).toContain("Łukasz Dąbrowski <script>alert(1)</script>");
    expect(text).toContain("Sicilian — Najdorf (Γεώργιος)");
    expect(text).toContain("José Raúl Capablanca");
    expect(text).toContain("Magnus Østergaard");
  });
});

describe("buildProgressReportDefinition", () => {
  it("renders window comparison, deltas, undated count, phases, openings, mixed warning, and weakness thresholds", () => {
    const def = buildProgressReportDefinition(COMPLETE_PROGRESS);
    const text = collectTexts(def.content).join("\n");

    expect(collectForbiddenKeys(def.content)).toEqual([]);
    expect(text).toContain("Last 30 days");
    expect(text).toContain("2026-11-27 to 2026-12-27");
    expect(text).toContain("2026-10-28 to 2026-11-26");
    expect(text).toContain("Undated excluded: 3");
    expect(text).toContain("Mixed analysis settings warning:");
    expect(text).toContain("Profiles: Quick, Deep");
    expect(text).toContain("Classifier versions: v1, v2");

    expect(text).toContain("+3.6 pp");
    expect(text).toContain("-7.5");
    expect(text).toContain("In time trouble");
    expect(text).toContain("Outside time trouble");
    expect(text).toContain("Italian Game");
    expect(text).toContain("confirmed weakness");
    expect(text).toContain("too little data");

    // Zero-denominator opening row ("Sicilian Defense" has result_games=0, analysed_games=0)
    expect(findTableRowByCell(def.content, "Sicilian Defense")).toEqual([
      "B20",
      "Sicilian Defense",
      "5",
      "0 / 0 / 0",
      EMPTY_VALUE,
      EMPTY_VALUE,
      EMPTY_VALUE,
    ]);
    expect(text).not.toMatch(/(?<!\d)0\.0%/);

    expect(evaluateFooterText(def)).toContain(CHESSLAB_PDF_DISCLAIMER);
  });

  it("renders em-dashes instead of fake zeros for empty windows and guards weakness thresholds", () => {
    const def = buildProgressReportDefinition({
      window_label: "Last 7 days",
      undated_excluded_count: 1,
      current: {
        sample_sizes: {
          in_scope_games: 0,
          result_eligible_games: 0,
          analysis_eligible_complete_games: 0,
          partial_runs_in_scope: 0,
          owner_scored_moves_non_book_non_forced: 0,
        },
        wins: 0,
        draws: 0,
        losses: 0,
        win_pct: 0,
        draw_pct: 0,
        loss_pct: 0,
        score_pct: 0,
        analysed_pct: 0,
        avg_accuracy: 0,
        acpl: 0,
        blunders_per_game_complete: 0,
        mistakes_per_game_complete: 0,
        inaccuracies_per_game_complete: 0,
        rates_per_100_scored_moves: {
          blunder: 0,
          mistake: 0,
          inaccuracy: 0,
        },
      },
      preceding: null,
      weaknesses: [
        {
          tag: "back_rank",
          direction: "allowed",
          // Caller claims weakness, but sample size is below F2 threshold!
          status: "weakness",
          count: 5,
          games_affected: 3,
          analysed_games: 10,
          rate_per_100_scored_moves: 0,
        },
      ],
    });
    const text = collectTexts(def.content).join("\n");

    expect(text).toContain("Undated excluded: 1");
    expect(text).toContain(
      "No phase performance data available for this window.",
    );
    expect(text).toContain("No opening results recorded in this window.");
    expect(findTableRowByCell(def.content, "Back rank")).toEqual([
      "Back rank",
      "allowed",
      "5",
      "3",
      EMPTY_VALUE,
      EMPTY_VALUE,
      EMPTY_VALUE,
      "too little data",
    ]);
    expect(text).not.toMatch(/(?<!\d)0\.0%/);
    expect(text).not.toMatch(/(?<!\d)0\.00/);
  });

  it("explains empty weaknesses honestly when fewer than 20 analysed games exist", () => {
    const def = buildProgressReportDefinition({
      window_label: "All time",
      current: {
        sample_sizes: {
          in_scope_games: 8,
          result_eligible_games: 8,
          analysis_eligible_complete_games: 5,
          partial_runs_in_scope: 1,
          owner_scored_moves_non_book_non_forced: 120,
        },
        wins: 4,
        draws: 1,
        losses: 3,
      },
      weaknesses: [],
    });
    const text = collectTexts(def.content).join("\n");
    expect(text).toContain(
      "No confirmed weaknesses — too little data (5 of 20 required analysed games).",
    );
  });
});

describe("offline pdfmake 0.3.16 binary rendering", () => {
  afterEach(() => {
    vi.restoreAllMocks();
  });

  it("generates real %PDF- byte buffers offline without network calls", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");

    const gameBytes = await renderGameReportPdf(COMPLETE_GAME);
    expect(gameBytes.byteLength).toBeGreaterThan(1000);
    const gameAscii = decodeAscii(gameBytes);
    expect(gameAscii.startsWith("%PDF-")).toBe(true);
    expect(gameAscii.trimEnd().endsWith("%%EOF")).toBe(true);

    const progressBytes = await renderProgressReportPdf(COMPLETE_PROGRESS);
    expect(progressBytes.byteLength).toBeGreaterThan(1000);
    const progressAscii = decodeAscii(progressBytes);
    expect(progressAscii.startsWith("%PDF-")).toBe(true);
    expect(progressAscii.trimEnd().endsWith("%%EOF")).toBe(true);

    const utf8GameBytes = await renderGameReportPdf({
      game: {
        white: "Гарри Каспаров",
        black: "Łukasz Dąbrowski — Γεώργιος",
        opening_name: "Défense Française — José Raúl Capablanca",
        result: "1/2-1/2",
      },
      notes: [
        {
          body: "<b>Not HTML</b> & text with https://example.invalid/never-fetched",
        },
      ],
    });
    expect(decodeAscii(utf8GameBytes).startsWith("%PDF-")).toBe(true);

    const emptyProgressBytes = await renderProgressReportPdf({
      window_label: "Last 10 games",
      current: {
        sample_sizes: {
          in_scope_games: 0,
          result_eligible_games: 0,
          analysis_eligible_complete_games: 0,
          partial_runs_in_scope: 0,
          owner_scored_moves_non_book_non_forced: 0,
        },
        wins: 0,
        draws: 0,
        losses: 0,
      },
    });
    expect(decodeAscii(emptyProgressBytes).startsWith("%PDF-")).toBe(true);

    expect(fetchSpy).not.toHaveBeenCalled();
  });

  it("blocks external URL resources via pdfmake URL access policy", async () => {
    const fetchSpy = vi.spyOn(globalThis, "fetch");
    const urlDoc: TDocumentDefinitions = {
      content: [{ image: "remoteLogo", width: 20 }],
      images: {
        remoteLogo: "https://example.invalid/logo.png",
      },
    };
    await expect(renderPdfBytes(urlDoc)).rejects.toThrow(
      /denied|not allowed|blocked|forbidden/i,
    );
    expect(fetchSpy).not.toHaveBeenCalled();
  });
});
