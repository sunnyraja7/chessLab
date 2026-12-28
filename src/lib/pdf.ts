// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  Content,
  ContentTable,
  ContentText,
  DynamicContent,
  TableCell,
  TableCellProperties,
  TDocumentDefinitions,
  TFontDictionary,
  TVirtualFileSystem,
} from "pdfmake/interfaces";

/** Honest methodology disclaimer required on every generated ChessLab PDF page. */
export const CHESSLAB_PDF_DISCLAIMER =
  "ChessLab accuracy and classification are open methods and differ from Chess.com.";

/** Display placeholder used for null, missing, non-finite, or zero-denominator values. */
export const EMPTY_VALUE = "—";

/** Bundled OFL-1.1 font family shipped locally in pdfmake/build/vfs_fonts.js. */
export const ROBOTO_FONT_FAMILY = "Roboto";

/** VFS-backed Roboto font descriptor matching pdfmake 0.3.16 bundled TTF keys. */
export const ROBOTO_FONTS: TFontDictionary = {
  Roboto: {
    normal: "Roboto-Regular.ttf",
    bold: "Roboto-Medium.ttf",
    italics: "Roboto-Italic.ttf",
    bolditalics: "Roboto-MediumItalic.ttf",
  },
};

export const DEFAULT_WEAKNESS_MIN_GAMES = 20;
export const DEFAULT_WEAKNESS_MIN_OCCURRENCES = 5;
export const DEFAULT_WEAKNESS_MIN_DISTINCT_GAMES = 3;

export type PdfMoveClassification =
  | "book"
  | "forced"
  | "brilliant"
  | "great"
  | "missed_win"
  | "best"
  | "excellent"
  | "good"
  | "inaccuracy"
  | "mistake"
  | "blunder";

export interface PdfClassCounts {
  book: number;
  forced: number;
  brilliant: number;
  great: number;
  missed_win: number;
  best: number;
  excellent: number;
  good: number;
  inaccuracy: number;
  mistake: number;
  blunder: number;
}

const CLASS_ORDER: readonly PdfMoveClassification[] = [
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
];

/**
 * Roboto-safe ASCII symbols paired with plain text labels so every classification
 * stays readable without relying on colour alone or missing Unicode glyphs.
 */
export const CLASSIFICATION_PDF_META: Readonly<
  Record<
    PdfMoveClassification,
    { symbol: string; label: string; color: string }
  >
> = {
  book: { symbol: "[Bk]", label: "Book", color: "#526071" },
  forced: { symbol: "[->]", label: "Forced", color: "#526071" },
  brilliant: { symbol: "[!!]", label: "Brilliant", color: "#0f766e" },
  great: { symbol: "[!]", label: "Great", color: "#1d6fa5" },
  missed_win: { symbol: "[x]", label: "Missed win", color: "#b45309" },
  best: { symbol: "[*]", label: "Best", color: "#15803d" },
  excellent: { symbol: "[+]", label: "Excellent", color: "#15803d" },
  good: { symbol: "[o]", label: "Good", color: "#3f6212" },
  inaccuracy: { symbol: "[?!]", label: "Inaccuracy", color: "#a16207" },
  mistake: { symbol: "[?]", label: "Mistake", color: "#c2410c" },
  blunder: { symbol: "[??]", label: "Blunder", color: "#b91c1c" },
};

const TAG_LABELS: Readonly<Record<string, string>> = {
  missed_mate: "Missed mate",
  allowed_mate: "Allowed mate",
  slower_mate: "Slower mate",
  missed_opportunity: "Missed opportunity",
  forced: "Forced",
  knight_fork: "Knight fork",
  queen_fork: "Queen fork",
  bishop_fork: "Bishop fork",
  rook_fork: "Rook fork",
  pawn_fork: "Pawn fork",
  fork: "Fork",
  double_attack: "Double attack",
  pin: "Pin",
  absolute_pin: "Absolute pin",
  relative_pin: "Relative pin",
  skewer: "Skewer",
  discovered_attack: "Discovered attack",
  hanging_piece: "Hanging piece",
  missed_capture: "Missed capture",
  back_rank: "Back rank",
  missed_defence: "Missed defence",
  king_safety: "King safety",
  pawn_structure: "Pawn structure",
  bad_exchange: "Bad exchange",
  endgame_error: "Endgame error",
  positional_inaccuracy: "Positional inaccuracy",
};

const EXPLANATION_CLASSES = new Set<string>([
  "inaccuracy",
  "mistake",
  "blunder",
  "missed_win",
]);

export interface PdfExplanation {
  played: string;
  recommended: string;
  why_weaker: string;
  opponent_line_san: string;
  missed_idea: string;
  position_change: string;
  lesson: string;
  used_fallback?: boolean;
  confirmed_tags?: readonly string[];
}

export interface PdfAnnotatedMove {
  ply: number;
  san: string;
  best_san?: string | null;
  best_uci?: string | null;
  before_cp_white?: number | null;
  before_mate_white?: number | null;
  after_cp_white?: number | null;
  after_mate_white?: number | null;
  loss?: number | null;
  cpl?: number | null;
  move_accuracy?: number | null;
  classification?: PdfMoveClassification | string | null;
  phase?: "opening" | "middlegame" | "endgame" | string | null;
  is_critical?: boolean;
  tags?: readonly string[];
  explanation?: PdfExplanation | null;
  comment?: string | null;
}

export interface PdfGameNote {
  ply?: number | null;
  body: string;
  created_at?: string | null;
}

export interface PdfRepertoireDeviation {
  repertoire_name?: string | null;
  owner_color: "white" | "black";
  matched_plies: number;
  first_deviation_ply?: number | null;
  deviated_by: "owner" | "opponent" | "none";
  played_san?: string | null;
  played_uci?: string | null;
  expected_preferred_san?: readonly string[];
  note?: string | null;
}

export interface PdfPlayerSummary {
  accuracy?: number | null;
  acpl?: number | null;
  scored_moves?: number | null;
  class_counts?: Partial<PdfClassCounts> | null;
}

export interface GameReportInput {
  game: {
    white?: string | null;
    black?: string | null;
    white_elo?: number | null;
    black_elo?: number | null;
    played_date?: string | null;
    utc_time?: string | null;
    result?: string | null;
    termination?: string | null;
    time_control?: string | null;
    eco?: string | null;
    opening_name?: string | null;
    platform?: string | null;
    user_color?: "white" | "black" | null;
    ply_count?: number | null;
  };
  analysis?: {
    profile?: string | null;
    engine_name?: string | null;
    classifier_version?: number | string | null;
    status?: string | null;
    started_at?: string | null;
    finished_at?: string | null;
  } | null;
  white_summary?: PdfPlayerSummary | null;
  black_summary?: PdfPlayerSummary | null;
  moves?: readonly PdfAnnotatedMove[];
  notes?: readonly PdfGameNote[];
  repertoire_deviation?: PdfRepertoireDeviation | null;
  generated_at?: string | null;
}

export interface PdfMixedRunsWarning {
  profiles: readonly string[];
  classifier_versions: readonly number[];
  message: string;
}

export interface PdfPhaseBucket {
  scored_move_count: number;
  accuracy?: number | null;
  acpl?: number | null;
  inaccuracies: number;
  mistakes: number;
  blunders: number;
  missed_wins: number;
}

export interface PdfPhaseStats {
  opening: PdfPhaseBucket;
  middlegame: PdfPhaseBucket;
  endgame: PdfPhaseBucket;
}

export interface PdfScopeCounts {
  in_scope_games: number;
  result_eligible_games: number;
  analysis_eligible_complete_games: number;
  partial_runs_in_scope: number;
  owner_total_moves_complete_runs?: number;
  owner_scored_moves_non_book_non_forced: number;
}

export interface PdfClassRatesSubset {
  blunder?: number | null;
  mistake?: number | null;
  inaccuracy?: number | null;
  missed_win?: number | null;
}

export interface PdfTimeTroubleSummary {
  in_trouble_error_rate?: number | null;
  outside_trouble_error_rate?: number | null;
  in_trouble_accuracy?: number | null;
  outside_trouble_accuracy?: number | null;
  in_trouble_moves?: number | null;
  outside_trouble_moves?: number | null;
}

export interface PdfAggregateWindow {
  sample_sizes: PdfScopeCounts;
  wins: number;
  draws: number;
  losses: number;
  win_pct?: number | null;
  draw_pct?: number | null;
  loss_pct?: number | null;
  score_pct?: number | null;
  analysed_pct?: number | null;
  avg_accuracy?: number | null;
  acpl?: number | null;
  blunders_per_game_complete?: number | null;
  mistakes_per_game_complete?: number | null;
  inaccuracies_per_game_complete?: number | null;
  rates_per_100_scored_moves?: PdfClassRatesSubset | null;
  phase_stats?: PdfPhaseStats | null;
  time_trouble?: PdfTimeTroubleSummary | null;
}

export interface PdfOpeningRow {
  eco?: string | null;
  opening_name: string;
  games: number;
  result_games: number;
  analysed_games: number;
  wins: number;
  draws: number;
  losses: number;
  score_pct?: number | null;
  avg_accuracy?: number | null;
  acpl?: number | null;
}

export interface PdfWeaknessRow {
  tag: string;
  direction?: "allowed" | "missed" | string | null;
  status?: "weakness" | "too_little_data" | "below_threshold" | string | null;
  count: number;
  games_affected: number;
  analysed_games?: number | null;
  rate_per_100_scored_moves?: number | null;
  total_expected_points_lost?: number | null;
  trend_label?: string | null;
}

export interface ProgressReportInput {
  window_label: string;
  current_range?: readonly [string, string] | null;
  preceding_range?: readonly [string, string] | null;
  filters?: {
    platform?: string | null;
    time_control?: string | null;
    color?: string | null;
  } | null;
  undated_excluded_count?: number | null;
  current: PdfAggregateWindow;
  preceding?: PdfAggregateWindow | null;
  mixed_runs_warning?: PdfMixedRunsWarning | null;
  openings?: readonly PdfOpeningRow[];
  weaknesses?: readonly PdfWeaknessRow[];
  weakness_min_games?: number;
  weakness_min_occurrences?: number;
  weakness_min_distinct_games?: number;
  generated_at?: string | null;
}

interface PdfMakeRuntime {
  createPdf(docDefinition: TDocumentDefinitions): {
    getBuffer(): Promise<Uint8Array>;
  };
  setFonts(fonts: TFontDictionary): void;
  setUrlAccessPolicy?(callback: ((url: string) => boolean) | undefined): void;
  setLocalAccessPolicy?(
    callback: ((path: string) => boolean) | undefined,
  ): void;
  addVirtualFileSystem?(vfs: TVirtualFileSystem): void;
  sharedVirtualfs?: {
    existsSync(filename: string): boolean;
    writeFileSync(
      filename: string,
      content: string | Uint8Array,
      encoding?: string,
    ): void;
  };
}

let initializedPdfMake: PdfMakeRuntime | null = null;
let initPromise: Promise<PdfMakeRuntime> | null = null;

/**
 * Sanitizes arbitrary PGN or user strings for plain-text PDF rendering.
 * Preserves all valid UTF-8 characters (Cyrillic, Greek, accented Latin, etc.),
 * strips NUL bytes, and normalizes line endings. Never interprets HTML.
 */
export function sanitizePdfText(
  value: string | null | undefined,
  fallback: string = EMPTY_VALUE,
): string {
  if (typeof value !== "string") {
    return fallback;
  }
  const cleaned = value
    .replaceAll("\0", "")
    .replace(/\r\n/g, "\n")
    .replace(/\r/g, "\n")
    .trim();
  return cleaned.length > 0 ? cleaned : fallback;
}

function isFiniteNumber(value: number | null | undefined): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

/** Formats a nullable finite number, returning `"—"` when missing or non-finite. */
export function formatNullableNumber(
  value: number | null | undefined,
  decimals = 1,
  suffix = "",
  denominator?: number,
): string {
  if (denominator !== undefined && denominator <= 0) {
    return EMPTY_VALUE;
  }
  if (!isFiniteNumber(value)) {
    return EMPTY_VALUE;
  }
  return `${value.toFixed(decimals)}${suffix}`;
}

/** Formats a signed delta between two nullable finite values; `"—"` if either is absent. */
export function formatNullableDelta(
  current: number | null | undefined,
  preceding: number | null | undefined,
  decimals = 1,
  suffix = "",
  currentDenominator?: number,
  precedingDenominator?: number,
): string {
  if (
    (currentDenominator !== undefined && currentDenominator <= 0) ||
    (precedingDenominator !== undefined && precedingDenominator <= 0)
  ) {
    return EMPTY_VALUE;
  }
  if (!isFiniteNumber(current) || !isFiniteNumber(preceding)) {
    return EMPTY_VALUE;
  }
  const delta = current - preceding;
  const rounded = Number(delta.toFixed(decimals));
  const prefix = rounded > 0 ? "+" : "";
  const normalized = Object.is(rounded, -0) ? 0 : rounded;
  return `${prefix}${normalized.toFixed(decimals)}${suffix}`;
}

/** Formats a White-perspective evaluation (`cp` or mate-in-N); `"—"` when unavailable. */
export function formatEvalWhite(
  cpWhite: number | null | undefined,
  mateWhite: number | null | undefined,
): string {
  if (isFiniteNumber(mateWhite)) {
    if (mateWhite === 0) {
      return "Mate";
    }
    return mateWhite > 0 ? `#${mateWhite}` : `-#${Math.abs(mateWhite)}`;
  }
  if (isFiniteNumber(cpWhite)) {
    const pawns = cpWhite / 100;
    const prefix = cpWhite > 0 ? "+" : "";
    return `${prefix}${pawns.toFixed(2)}`;
  }
  return EMPTY_VALUE;
}

export function formatLoss(loss: number | null | undefined): string {
  if (!isFiniteNumber(loss)) {
    return EMPTY_VALUE;
  }
  return loss.toFixed(2);
}

export function formatCpl(cpl: number | null | undefined): string {
  if (!isFiniteNumber(cpl)) {
    return EMPTY_VALUE;
  }
  return String(Math.round(cpl));
}

export function formatClassificationLabel(
  classification: string | null | undefined,
): string {
  if (!classification) {
    return EMPTY_VALUE;
  }
  const key = classification.toLowerCase() as PdfMoveClassification;
  const meta = CLASSIFICATION_PDF_META[key];
  if (meta) {
    return `${meta.symbol} ${meta.label}`;
  }
  const cleaned = sanitizePdfText(classification.replace(/_/g, " "), "");
  return cleaned
    ? cleaned.charAt(0).toUpperCase() + cleaned.slice(1)
    : EMPTY_VALUE;
}

export function formatTagLabel(tag: string): string {
  const normalized = tag.trim().toLowerCase();
  const known = TAG_LABELS[normalized];
  if (known) {
    return known;
  }
  const cleaned = sanitizePdfText(tag.replace(/_/g, " "), "");
  return cleaned
    ? cleaned.charAt(0).toUpperCase() + cleaned.slice(1)
    : EMPTY_VALUE;
}

function formatMoveLabel(ply: number): string {
  if (!Number.isInteger(ply) || ply < 1) {
    return EMPTY_VALUE;
  }
  const moveNumber = Math.ceil(ply / 2);
  return ply % 2 === 1 ? `${moveNumber}.` : `${moveNumber}...`;
}

function formatPlayerWithElo(
  name: string | null | undefined,
  elo: number | null | undefined,
): string {
  const cleanName = sanitizePdfText(name, "Unknown");
  return isFiniteNumber(elo) ? `${cleanName} (${Math.round(elo)})` : cleanName;
}

function formatPhase(phase: string | null | undefined): string {
  if (!phase) {
    return EMPTY_VALUE;
  }
  switch (phase.toLowerCase()) {
    case "opening":
      return "Opening";
    case "middlegame":
      return "Middlegame";
    case "endgame":
      return "Endgame";
    default:
      return sanitizePdfText(phase);
  }
}

function formatRange(
  range: readonly [string, string] | null | undefined,
): string {
  if (!range) {
    return EMPTY_VALUE;
  }
  const start = sanitizePdfText(range[0], "");
  const end = sanitizePdfText(range[1], "");
  if (!start && !end) {
    return EMPTY_VALUE;
  }
  if (start && end) {
    return `${start} to ${end}`;
  }
  return start || end;
}

function plainCell(
  value: string,
  options: Omit<
    ContentText & TableCellProperties,
    "text" | "link" | "linkToPage" | "linkToDestination"
  > = {},
): TableCell {
  return { text: sanitizePdfText(value), ...options };
}

function buildHeader(title: string): DynamicContent {
  const safeTitle = sanitizePdfText(title, "ChessLab Report");
  return () => ({
    columns: [
      {
        text: safeTitle,
        style: "headerText",
        alignment: "left",
      },
      {
        text: "ChessLab Offline Report",
        style: "headerText",
        alignment: "right",
      },
    ],
    margin: [36, 18, 36, 0],
  });
}

function buildFooter(): DynamicContent {
  return (currentPage: number, pageCount: number) => ({
    stack: [
      {
        canvas: [
          {
            type: "line",
            x1: 0,
            y1: 0,
            x2: 523.28,
            y2: 0,
            lineWidth: 0.5,
            lineColor: "#cbd5e1",
          },
        ],
      },
      {
        margin: [0, 5, 0, 0],
        columns: [
          {
            text: CHESSLAB_PDF_DISCLAIMER,
            style: "footerText",
            width: "*",
          },
          {
            text: `Page ${currentPage} of ${pageCount}`,
            style: "footerText",
            alignment: "right",
            width: 72,
          },
        ],
      },
    ],
    margin: [36, 8, 36, 0],
  });
}

function buildCommonStyles(): TDocumentDefinitions["styles"] {
  return {
    title: {
      fontSize: 16,
      bold: true,
      color: "#0f172a",
      margin: [0, 0, 0, 4],
    },
    subtitle: {
      fontSize: 9.5,
      color: "#475569",
      margin: [0, 0, 0, 10],
    },
    sectionHeading: {
      fontSize: 11.5,
      bold: true,
      color: "#0f172a",
      margin: [0, 12, 0, 5],
    },
    body: {
      fontSize: 9,
      color: "#1e293b",
      lineHeight: 1.25,
    },
    muted: {
      fontSize: 8.5,
      italics: true,
      color: "#475569",
      margin: [0, 2, 0, 4],
    },
    warningBox: {
      fontSize: 8.5,
      color: "#7c2d12",
      margin: [0, 2, 0, 2],
    },
    tableHeader: {
      fontSize: 7.5,
      bold: true,
      color: "#0f172a",
      fillColor: "#e2e8f0",
    },
    tableCell: {
      fontSize: 7.5,
      color: "#1e293b",
    },
    metaLabel: {
      fontSize: 7.5,
      bold: true,
      color: "#475569",
    },
    metaValue: {
      fontSize: 8.5,
      color: "#0f172a",
    },
    explanationHeading: {
      fontSize: 9,
      bold: true,
      color: "#0f172a",
      margin: [0, 6, 0, 2],
    },
    explanationLine: {
      fontSize: 8,
      color: "#1e293b",
      margin: [8, 1, 0, 1],
      lineHeight: 1.2,
    },
    headerText: {
      fontSize: 7.5,
      color: "#64748b",
    },
    footerText: {
      fontSize: 7.5,
      color: "#475569",
    },
  };
}

function buildCompactTableLayout() {
  return {
    hLineWidth: (i: number, node: { table: { body: TableCell[][] } }) =>
      i === 0 || i === 1 || i === node.table.body.length ? 0.75 : 0.35,
    vLineWidth: () => 0,
    hLineColor: (i: number) => (i <= 1 ? "#94a3b8" : "#cbd5e1"),
    paddingLeft: () => 4,
    paddingRight: () => 4,
    paddingTop: () => 3,
    paddingBottom: () => 3,
  };
}

function computeClassCountsFromMoves(
  moves: readonly PdfAnnotatedMove[],
  side: "white" | "black",
): PdfClassCounts {
  const counts: PdfClassCounts = {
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
  for (const move of moves) {
    const isWhiteMove = move.ply % 2 === 1;
    if ((side === "white") !== isWhiteMove) {
      continue;
    }
    const cls = move.classification?.toLowerCase();
    if (cls && cls in counts) {
      counts[cls as PdfMoveClassification] += 1;
    }
  }
  return counts;
}

function resolveClassCount(
  summary: PdfPlayerSummary | null | undefined,
  fallbackCounts: PdfClassCounts,
  key: PdfMoveClassification,
  hasMoves: boolean,
): string {
  const explicit = summary?.class_counts?.[key];
  if (isFiniteNumber(explicit)) {
    return String(Math.round(explicit));
  }
  if (summary?.class_counts || hasMoves) {
    return String(fallbackCounts[key]);
  }
  return EMPTY_VALUE;
}

function formatSummaryMetric(
  summary: PdfPlayerSummary | null | undefined,
  value: number | null | undefined,
  decimals: number,
  suffix: string,
): string {
  if (
    summary?.scored_moves !== undefined &&
    summary?.scored_moves !== null &&
    summary.scored_moves <= 0
  ) {
    return EMPTY_VALUE;
  }
  return formatNullableNumber(value, decimals, suffix);
}

function buildDeviationSection(deviation: PdfRepertoireDeviation): Content[] {
  const ownerLabel = deviation.owner_color === "white" ? "White" : "Black";
  const repertoireName = sanitizePdfText(
    deviation.repertoire_name,
    "Personal repertoire",
  );
  let statusText: string;
  if (deviation.deviated_by === "none" || !deviation.first_deviation_ply) {
    statusText = `No deviation recorded within ${deviation.matched_plies} matched plies.`;
  } else {
    const actor = deviation.deviated_by === "owner" ? "Owner" : "Opponent";
    const moveAt = formatMoveLabel(deviation.first_deviation_ply);
    const played = sanitizePdfText(
      deviation.played_san ?? deviation.played_uci,
      EMPTY_VALUE,
    );
    const expectedList = (deviation.expected_preferred_san ?? [])
      .map((san) => sanitizePdfText(san, ""))
      .filter((san) => san.length > 0);
    const expected =
      expectedList.length > 0 ? expectedList.join(", ") : EMPTY_VALUE;
    statusText = `${actor} left the repertoire at ${moveAt} with ${played} (expected: ${expected}). Matched plies: ${deviation.matched_plies}.`;
  }

  const items: Content[] = [
    { text: "Repertoire Deviation Summary", style: "sectionHeading" },
    {
      text: `${repertoireName} (${ownerLabel}) — ${statusText}`,
      style: "body",
    },
  ];
  if (deviation.note && sanitizePdfText(deviation.note, "").length > 0) {
    items.push({
      text: `Note: ${sanitizePdfText(deviation.note)}`,
      style: "muted",
    });
  }
  return items;
}

function buildGameNotesSection(
  notes: readonly PdfGameNote[],
  moves: readonly PdfAnnotatedMove[],
): Content[] {
  const combined: Array<{ label: string; body: string }> = [];

  for (const note of notes) {
    const body = sanitizePdfText(note.body, "");
    if (!body) {
      continue;
    }
    const label =
      note.ply !== null && note.ply !== undefined && note.ply > 0
        ? `Move ${formatMoveLabel(note.ply)}`
        : "Game note";
    combined.push({ label, body });
  }

  for (const move of moves) {
    const comment = sanitizePdfText(move.comment, "");
    if (!comment) {
      continue;
    }
    combined.push({
      label: `PGN comment (${formatMoveLabel(move.ply)} ${sanitizePdfText(move.san)})`,
      body: comment,
    });
  }

  if (combined.length === 0) {
    return [
      { text: "Game Notes", style: "sectionHeading" },
      { text: "No game notes or move comments recorded.", style: "muted" },
    ];
  }

  return [
    { text: "Game Notes", style: "sectionHeading" },
    ...combined.map((entry) => ({
      text: [{ text: `${entry.label}: `, bold: true }, { text: entry.body }],
      style: "body",
      margin: [0, 1, 0, 2] as [number, number, number, number],
    })),
  ];
}

function buildExplanationsSection(
  moves: readonly PdfAnnotatedMove[],
): Content[] {
  const explainedMoves = moves.filter((move) => {
    const cls = move.classification?.toLowerCase() ?? "";
    return EXPLANATION_CLASSES.has(cls) && move.explanation != null;
  });

  if (explainedMoves.length === 0) {
    const hasSignificantWithoutExplanation = moves.some((move) => {
      const cls = move.classification?.toLowerCase() ?? "";
      return (
        (cls === "mistake" || cls === "blunder" || cls === "missed_win") &&
        move.explanation == null
      );
    });
    return [
      {
        text: "Key Move Explanations (Mistakes, Blunders, Missed Wins)",
        style: "sectionHeading",
      },
      {
        text: hasSignificantWithoutExplanation
          ? "No structured explanations are stored for the significant mistakes in this report."
          : "No inaccuracy, mistake, blunder, or missed win explanations recorded.",
        style: "muted",
      },
    ];
  }

  const blocks: Content[] = [
    {
      text: "Key Move Explanations (Inaccuracies, Mistakes, Blunders, Missed Wins)",
      style: "sectionHeading",
    },
  ];

  for (const move of explainedMoves) {
    const explanation = move.explanation;
    if (!explanation) {
      continue;
    }
    const moveLabel = `${formatMoveLabel(move.ply)} ${sanitizePdfText(move.san)}`;
    const classLabel = formatClassificationLabel(move.classification);
    const confirmedTags = (explanation.confirmed_tags ?? []).map((t) =>
      formatTagLabel(t),
    );
    const headingSuffix =
      confirmedTags.length > 0 ? ` — ${confirmedTags.join(", ")}` : "";

    blocks.push({
      unbreakable: true,
      stack: [
        {
          text: `${moveLabel} (${classLabel})${headingSuffix}`,
          style: "explanationHeading",
        },
        {
          text: [
            { text: "1. What you played: ", bold: true },
            { text: sanitizePdfText(explanation.played) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "2. What you should have played: ", bold: true },
            { text: sanitizePdfText(explanation.recommended) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "3. Why yours was weaker: ", bold: true },
            { text: sanitizePdfText(explanation.why_weaker) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "4. What the opponent can now do: ", bold: true },
            { text: sanitizePdfText(explanation.opponent_line_san) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "5. The idea you missed: ", bold: true },
            { text: sanitizePdfText(explanation.missed_idea) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "6. How the position changes: ", bold: true },
            { text: sanitizePdfText(explanation.position_change) },
          ],
          style: "explanationLine",
        },
        {
          text: [
            { text: "7. What to learn: ", bold: true },
            { text: sanitizePdfText(explanation.lesson) },
          ],
          style: "explanationLine",
        },
      ],
      margin: [0, 2, 0, 4],
    });
  }

  return blocks;
}

/**
 * Pure document-definition builder for a Game Review PDF (`docs/SPEC.md` Part 3.9 F).
 * Renders all PGN strings strictly as plain text nodes (never HTML) and emits `"—"`
 * for missing or non-finite numeric values.
 */
export function buildGameReportDefinition(
  input: GameReportInput,
): TDocumentDefinitions {
  const { game, analysis } = input;
  const moves = input.moves ?? [];
  const notes = input.notes ?? [];
  const whiteLabel = formatPlayerWithElo(game.white, game.white_elo);
  const blackLabel = formatPlayerWithElo(game.black, game.black_elo);
  const dateLabel = game.played_date
    ? game.utc_time
      ? `${sanitizePdfText(game.played_date)} ${sanitizePdfText(game.utc_time)} UTC`
      : sanitizePdfText(game.played_date)
    : EMPTY_VALUE;
  const openingLabel =
    game.eco || game.opening_name
      ? [sanitizePdfText(game.eco, ""), sanitizePdfText(game.opening_name, "")]
          .filter((part) => part.length > 0)
          .join(" — ")
      : EMPTY_VALUE;
  const classifierLabel =
    analysis?.classifier_version !== null &&
    analysis?.classifier_version !== undefined
      ? `v${sanitizePdfText(String(analysis.classifier_version))}`
      : EMPTY_VALUE;
  const runStatus = analysis?.status
    ? sanitizePdfText(analysis.status)
    : EMPTY_VALUE;
  const titleText = `${sanitizePdfText(game.white, "Unknown")} vs ${sanitizePdfText(game.black, "Unknown")}`;

  const metadataTable: ContentTable = {
    table: {
      widths: [78, "*", 82, "*"],
      body: [
        [
          { text: "White", style: "metaLabel" },
          { text: whiteLabel, style: "metaValue" },
          { text: "Black", style: "metaLabel" },
          { text: blackLabel, style: "metaValue" },
        ],
        [
          { text: "Date", style: "metaLabel" },
          { text: dateLabel, style: "metaValue" },
          { text: "Result", style: "metaLabel" },
          { text: sanitizePdfText(game.result), style: "metaValue" },
        ],
        [
          { text: "Time control", style: "metaLabel" },
          { text: sanitizePdfText(game.time_control), style: "metaValue" },
          { text: "Platform", style: "metaLabel" },
          { text: sanitizePdfText(game.platform), style: "metaValue" },
        ],
        [
          { text: "ECO / Opening", style: "metaLabel" },
          { text: openingLabel, style: "metaValue" },
          { text: "Analysis profile", style: "metaLabel" },
          { text: sanitizePdfText(analysis?.profile), style: "metaValue" },
        ],
        [
          { text: "Engine", style: "metaLabel" },
          { text: sanitizePdfText(analysis?.engine_name), style: "metaValue" },
          { text: "Classifier", style: "metaLabel" },
          {
            text:
              runStatus !== EMPTY_VALUE && classifierLabel !== EMPTY_VALUE
                ? `${classifierLabel} (${runStatus})`
                : classifierLabel,
            style: "metaValue",
          },
        ],
      ],
    },
    layout: buildCompactTableLayout(),
    margin: [0, 2, 0, 8],
  };

  const fallbackWhiteCounts = computeClassCountsFromMoves(moves, "white");
  const fallbackBlackCounts = computeClassCountsFromMoves(moves, "black");
  const hasMoves = moves.length > 0;

  const summaryBody: TableCell[][] = [
    [
      { text: "Metric", style: "tableHeader" },
      { text: "White", style: "tableHeader", alignment: "right" },
      { text: "Black", style: "tableHeader", alignment: "right" },
    ],
    [
      plainCell("ChessLab accuracy", { style: "tableCell", bold: true }),
      plainCell(
        formatSummaryMetric(
          input.white_summary,
          input.white_summary?.accuracy,
          1,
          "%",
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        formatSummaryMetric(
          input.black_summary,
          input.black_summary?.accuracy,
          1,
          "%",
        ),
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("ACPL (centipawns)", { style: "tableCell", bold: true }),
      plainCell(
        formatSummaryMetric(
          input.white_summary,
          input.white_summary?.acpl,
          1,
          "",
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        formatSummaryMetric(
          input.black_summary,
          input.black_summary?.acpl,
          1,
          "",
        ),
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Scored moves (n)", { style: "tableCell" }),
      plainCell(
        isFiniteNumber(input.white_summary?.scored_moves)
          ? String(Math.round(input.white_summary.scored_moves))
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        isFiniteNumber(input.black_summary?.scored_moves)
          ? String(Math.round(input.black_summary.scored_moves))
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
  ];

  for (const key of CLASS_ORDER) {
    const meta = CLASSIFICATION_PDF_META[key];
    summaryBody.push([
      plainCell(`${meta.symbol} ${meta.label}`, { style: "tableCell" }),
      plainCell(
        resolveClassCount(
          input.white_summary,
          fallbackWhiteCounts,
          key,
          hasMoves,
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        resolveClassCount(
          input.black_summary,
          fallbackBlackCounts,
          key,
          hasMoves,
        ),
        { style: "tableCell", alignment: "right" },
      ),
    ]);
  }

  const content: Content[] = [
    { text: "ChessLab Game Review Report", style: "title" },
    {
      text: `${titleText}  |  Result: ${sanitizePdfText(game.result)}${game.termination ? ` (${sanitizePdfText(game.termination)})` : ""}`,
      style: "subtitle",
    },
  ];

  if (analysis?.status && analysis.status.toLowerCase() === "partial") {
    content.push({
      table: {
        widths: ["*"],
        body: [
          [
            {
              text: 'Partial analysis: Some positions have not yet been analysed. Missing evaluations appear as "—" and partial runs are excluded from aggregate statistics.',
              style: "warningBox",
              fillColor: "#ffedd5",
            },
          ],
        ],
      },
      layout: "noBorders",
      margin: [0, 0, 0, 8],
    });
  }

  content.push(
    metadataTable,
    {
      text: "Accuracy, ACPL, and Classification Summary",
      style: "sectionHeading",
    },
    {
      table: {
        headerRows: 1,
        widths: ["*", 100, 100],
        body: summaryBody,
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 8],
    },
    { text: "Move-by-Move Annotated Analysis", style: "sectionHeading" },
  );

  if (moves.length === 0) {
    content.push({
      text: "No moves recorded for this game.",
      style: "muted",
    });
  } else {
    const moveRows: TableCell[][] = [
      [
        { text: "Move", style: "tableHeader" },
        { text: "Played", style: "tableHeader" },
        { text: "Best", style: "tableHeader" },
        { text: "Before", style: "tableHeader", alignment: "right" },
        { text: "After", style: "tableHeader", alignment: "right" },
        { text: "Loss", style: "tableHeader", alignment: "right" },
        { text: "CPL", style: "tableHeader", alignment: "right" },
        { text: "Class", style: "tableHeader" },
        { text: "Tags / Phase", style: "tableHeader" },
      ],
    ];

    for (const move of moves) {
      const clsKey = move.classification?.toLowerCase() as
        | PdfMoveClassification
        | undefined;
      const clsMeta = clsKey ? CLASSIFICATION_PDF_META[clsKey] : undefined;
      const tagTexts = (move.tags ?? []).map((t) => formatTagLabel(t));
      if (move.is_critical && !tagTexts.includes("Critical")) {
        tagTexts.unshift("Critical");
      }
      const phaseText = formatPhase(move.phase);
      const tagAndPhaseParts: string[] = [];
      if (tagTexts.length > 0) {
        tagAndPhaseParts.push(tagTexts.join(", "));
      }
      if (phaseText !== EMPTY_VALUE) {
        tagAndPhaseParts.push(phaseText);
      }

      moveRows.push([
        plainCell(formatMoveLabel(move.ply), { style: "tableCell" }),
        plainCell(sanitizePdfText(move.san), {
          style: "tableCell",
          bold: true,
        }),
        plainCell(sanitizePdfText(move.best_san ?? move.best_uci), {
          style: "tableCell",
        }),
        plainCell(
          formatEvalWhite(move.before_cp_white, move.before_mate_white),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(formatEvalWhite(move.after_cp_white, move.after_mate_white), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(formatLoss(move.loss), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(formatCpl(move.cpl), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(formatClassificationLabel(move.classification), {
          style: "tableCell",
          color: clsMeta?.color ?? "#1e293b",
        }),
        plainCell(
          tagAndPhaseParts.length > 0
            ? tagAndPhaseParts.join(" | ")
            : EMPTY_VALUE,
          { style: "tableCell" },
        ),
      ]);
    }

    content.push({
      table: {
        headerRows: 1,
        dontBreakRows: true,
        widths: [30, 42, 42, 38, 38, 30, 28, 86, "*"],
        body: moveRows,
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 8],
    });
  }

  content.push(...buildExplanationsSection(moves));
  content.push(...buildGameNotesSection(notes, moves));

  if (input.repertoire_deviation) {
    content.push(...buildDeviationSection(input.repertoire_deviation));
  }

  return {
    pageSize: "A4",
    pageOrientation: "portrait",
    pageMargins: [36, 48, 36, 52],
    defaultStyle: {
      font: ROBOTO_FONT_FAMILY,
      fontSize: 9,
      color: "#1e293b",
    },
    info: {
      title: `ChessLab Game Review — ${titleText}`,
      author: "ChessLab",
      creator: "ChessLab",
      subject: sanitizePdfText(
        input.generated_at
          ? `Game review generated ${input.generated_at}`
          : "Game review report",
      ),
    },
    header: buildHeader(`Game Review: ${titleText}`),
    footer: buildFooter(),
    content,
    styles: buildCommonStyles(),
  };
}

function classifyWeaknessLabel(
  row: PdfWeaknessRow,
  fallbackAnalysedGames: number,
  minGames: number,
  minOccurrences: number,
  minDistinctGames: number,
): { label: string; isConfirmed: boolean } {
  const analysedGames = row.analysed_games ?? fallbackAnalysedGames;
  const meetsThreshold =
    analysedGames >= minGames &&
    row.count >= minOccurrences &&
    row.games_affected >= minDistinctGames;

  if (row.status === "too_little_data" || !meetsThreshold) {
    return { label: "too little data", isConfirmed: false };
  }
  if (row.status === "below_threshold") {
    return { label: "below threshold", isConfirmed: false };
  }
  return { label: "confirmed weakness", isConfirmed: true };
}

/**
 * Pure document-definition builder for an F5 Progress Report PDF (`docs/SPEC.md`
 * Parts 3.8 F5, 3.9 F, and 11). Always reports sample sizes, undated exclusions,
 * mixed-profile warnings, `"too little data"` labels below F2 thresholds, and `"—"`
 * for null or zero-denominator divisions.
 */
export function buildProgressReportDefinition(
  input: ProgressReportInput,
): TDocumentDefinitions {
  const minGames = input.weakness_min_games ?? DEFAULT_WEAKNESS_MIN_GAMES;
  const minOccurrences =
    input.weakness_min_occurrences ?? DEFAULT_WEAKNESS_MIN_OCCURRENCES;
  const minDistinctGames =
    input.weakness_min_distinct_games ?? DEFAULT_WEAKNESS_MIN_DISTINCT_GAMES;

  const cur = input.current;
  const prev = input.preceding ?? null;
  const curSamples = cur.sample_sizes;
  const prevSamples = prev?.sample_sizes ?? null;

  const windowLabel = sanitizePdfText(input.window_label, "Progress Window");
  const filterParts = [
    `Platform: ${sanitizePdfText(input.filters?.platform, "All")}`,
    `Time control: ${sanitizePdfText(input.filters?.time_control, "All")}`,
    `Colour: ${sanitizePdfText(input.filters?.color, "Both")}`,
  ];
  const undatedCount = isFiniteNumber(input.undated_excluded_count)
    ? Math.max(0, Math.round(input.undated_excluded_count))
    : 0;

  const content: Content[] = [
    { text: "ChessLab Progress Report", style: "title" },
    {
      text: `${windowLabel}  |  Current: ${formatRange(input.current_range)}  |  Preceding: ${formatRange(input.preceding_range)}`,
      style: "subtitle",
    },
  ];

  if (input.mixed_runs_warning) {
    const profiles = input.mixed_runs_warning.profiles
      .map((p) => sanitizePdfText(p, ""))
      .filter((p) => p.length > 0)
      .join(", ");
    const versions = input.mixed_runs_warning.classifier_versions
      .filter((v) => Number.isFinite(v))
      .map((v) => `v${v}`)
      .join(", ");
    const detail = [
      profiles ? `Profiles: ${profiles}` : "",
      versions ? `Classifier versions: ${versions}` : "",
    ]
      .filter((p) => p.length > 0)
      .join(" | ");
    content.push({
      table: {
        widths: ["*"],
        body: [
          [
            {
              text: `Mixed analysis settings warning: ${sanitizePdfText(input.mixed_runs_warning.message)}${detail ? ` (${detail})` : ""}`,
              style: "warningBox",
              fillColor: "#ffedd5",
            },
          ],
        ],
      },
      layout: "noBorders",
      margin: [0, 0, 0, 8],
    });
  }

  content.push(
    {
      table: {
        widths: [108, "*", 112, "*"],
        body: [
          [
            { text: "Window", style: "metaLabel" },
            { text: windowLabel, style: "metaValue" },
            { text: "Filters", style: "metaLabel" },
            { text: filterParts.join(" | "), style: "metaValue" },
          ],
          [
            { text: "Current range", style: "metaLabel" },
            { text: formatRange(input.current_range), style: "metaValue" },
            { text: "Preceding range", style: "metaLabel" },
            { text: formatRange(input.preceding_range), style: "metaValue" },
          ],
          [
            { text: "Sample size (n)", style: "metaLabel" },
            {
              text: `In-scope: ${curSamples.in_scope_games} | Results: ${curSamples.result_eligible_games} | Analysed: ${curSamples.analysis_eligible_complete_games} | Partial excluded: ${curSamples.partial_runs_in_scope}`,
              style: "metaValue",
            },
            { text: "Scored moves / Undated", style: "metaLabel" },
            {
              text: `Scored moves (n): ${curSamples.owner_scored_moves_non_book_non_forced} | Undated excluded: ${undatedCount}`,
              style: "metaValue",
            },
          ],
        ],
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 8],
    },
    { text: "Current vs Preceding Window", style: "sectionHeading" },
  );

  const curResDen = curSamples.result_eligible_games;
  const prevResDen = prevSamples?.result_eligible_games;
  const curScopeDen = curSamples.in_scope_games;
  const prevScopeDen = prevSamples?.in_scope_games;
  const curCompDen = curSamples.analysis_eligible_complete_games;
  const prevCompDen = prevSamples?.analysis_eligible_complete_games;
  const curScoredDen = curSamples.owner_scored_moves_non_book_non_forced;
  const prevScoredDen = prevSamples?.owner_scored_moves_non_book_non_forced;

  const comparisonRows: TableCell[][] = [
    [
      { text: "Metric", style: "tableHeader" },
      { text: "Current", style: "tableHeader", alignment: "right" },
      { text: "Preceding", style: "tableHeader", alignment: "right" },
      { text: "Delta", style: "tableHeader", alignment: "right" },
    ],
    [
      plainCell("In-scope games (n)", { style: "tableCell" }),
      plainCell(String(curSamples.in_scope_games), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prevSamples ? String(prevSamples.in_scope_games) : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prevSamples
          ? formatNullableDelta(
              curSamples.in_scope_games,
              prevSamples.in_scope_games,
              0,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Analysed % (complete / in-scope)", { style: "tableCell" }),
      plainCell(formatNullableNumber(cur.analysed_pct, 1, "%", curScopeDen), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.analysed_pct, 1, "%", prevScopeDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.analysed_pct,
              prev.analysed_pct,
              1,
              " pp",
              curScopeDen,
              prevScopeDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Win %", { style: "tableCell" }),
      plainCell(formatNullableNumber(cur.win_pct, 1, "%", curResDen), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.win_pct, 1, "%", prevResDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.win_pct,
              prev.win_pct,
              1,
              " pp",
              curResDen,
              prevResDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Draw %", { style: "tableCell" }),
      plainCell(formatNullableNumber(cur.draw_pct, 1, "%", curResDen), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.draw_pct, 1, "%", prevResDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.draw_pct,
              prev.draw_pct,
              1,
              " pp",
              curResDen,
              prevResDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Loss %", { style: "tableCell" }),
      plainCell(formatNullableNumber(cur.loss_pct, 1, "%", curResDen), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.loss_pct, 1, "%", prevResDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.loss_pct,
              prev.loss_pct,
              1,
              " pp",
              curResDen,
              prevResDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Score %", { style: "tableCell", bold: true }),
      plainCell(formatNullableNumber(cur.score_pct, 1, "%", curResDen), {
        style: "tableCell",
        alignment: "right",
        bold: true,
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.score_pct, 1, "%", prevResDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.score_pct,
              prev.score_pct,
              1,
              " pp",
              curResDen,
              prevResDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("ChessLab average accuracy", {
        style: "tableCell",
        bold: true,
      }),
      plainCell(formatNullableNumber(cur.avg_accuracy, 1, "%", curCompDen), {
        style: "tableCell",
        alignment: "right",
        bold: true,
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.avg_accuracy, 1, "%", prevCompDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.avg_accuracy,
              prev.avg_accuracy,
              1,
              " pp",
              curCompDen,
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("ACPL (centipawns)", { style: "tableCell" }),
      plainCell(formatNullableNumber(cur.acpl, 1, "", curScoredDen), {
        style: "tableCell",
        alignment: "right",
      }),
      plainCell(
        prev
          ? formatNullableNumber(prev.acpl, 1, "", prevScoredDen)
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.acpl,
              prev.acpl,
              1,
              "",
              curScoredDen,
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Blunders / game", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(cur.blunders_per_game_complete, 2, "", curCompDen),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.blunders_per_game_complete,
              2,
              "",
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.blunders_per_game_complete,
              prev.blunders_per_game_complete,
              2,
              "",
              curCompDen,
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Mistakes / game", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(cur.mistakes_per_game_complete, 2, "", curCompDen),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.mistakes_per_game_complete,
              2,
              "",
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.mistakes_per_game_complete,
              prev.mistakes_per_game_complete,
              2,
              "",
              curCompDen,
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Inaccuracies / game", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(
          cur.inaccuracies_per_game_complete,
          2,
          "",
          curCompDen,
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.inaccuracies_per_game_complete,
              2,
              "",
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.inaccuracies_per_game_complete,
              prev.inaccuracies_per_game_complete,
              2,
              "",
              curCompDen,
              prevCompDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Blunders / 100 scored moves", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(
          cur.rates_per_100_scored_moves?.blunder,
          2,
          "",
          curScoredDen,
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.rates_per_100_scored_moves?.blunder,
              2,
              "",
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.rates_per_100_scored_moves?.blunder,
              prev.rates_per_100_scored_moves?.blunder,
              2,
              "",
              curScoredDen,
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Mistakes / 100 scored moves", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(
          cur.rates_per_100_scored_moves?.mistake,
          2,
          "",
          curScoredDen,
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.rates_per_100_scored_moves?.mistake,
              2,
              "",
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.rates_per_100_scored_moves?.mistake,
              prev.rates_per_100_scored_moves?.mistake,
              2,
              "",
              curScoredDen,
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
    [
      plainCell("Inaccuracies / 100 scored moves", { style: "tableCell" }),
      plainCell(
        formatNullableNumber(
          cur.rates_per_100_scored_moves?.inaccuracy,
          2,
          "",
          curScoredDen,
        ),
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableNumber(
              prev.rates_per_100_scored_moves?.inaccuracy,
              2,
              "",
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
      plainCell(
        prev
          ? formatNullableDelta(
              cur.rates_per_100_scored_moves?.inaccuracy,
              prev.rates_per_100_scored_moves?.inaccuracy,
              2,
              "",
              curScoredDen,
              prevScoredDen,
            )
          : EMPTY_VALUE,
        { style: "tableCell", alignment: "right" },
      ),
    ],
  ];

  content.push({
    table: {
      headerRows: 1,
      widths: ["*", 88, 88, 88],
      body: comparisonRows,
    },
    layout: buildCompactTableLayout(),
    margin: [0, 2, 0, 8],
  });

  if (cur.time_trouble) {
    const tt = cur.time_trouble;
    const inDen = tt.in_trouble_moves ?? undefined;
    const outDen = tt.outside_trouble_moves ?? undefined;
    content.push(
      { text: "Time Trouble Performance", style: "sectionHeading" },
      {
        table: {
          headerRows: 1,
          widths: ["*", 80, 95, 95],
          body: [
            [
              { text: "Bucket", style: "tableHeader" },
              { text: "Moves (n)", style: "tableHeader", alignment: "right" },
              { text: "Error rate", style: "tableHeader", alignment: "right" },
              { text: "Accuracy", style: "tableHeader", alignment: "right" },
            ],
            [
              plainCell("In time trouble", { style: "tableCell" }),
              plainCell(
                isFiniteNumber(tt.in_trouble_moves)
                  ? String(Math.round(tt.in_trouble_moves))
                  : EMPTY_VALUE,
                { style: "tableCell", alignment: "right" },
              ),
              plainCell(
                formatNullableNumber(tt.in_trouble_error_rate, 1, "%", inDen),
                { style: "tableCell", alignment: "right" },
              ),
              plainCell(
                formatNullableNumber(tt.in_trouble_accuracy, 1, "%", inDen),
                { style: "tableCell", alignment: "right" },
              ),
            ],
            [
              plainCell("Outside time trouble", { style: "tableCell" }),
              plainCell(
                isFiniteNumber(tt.outside_trouble_moves)
                  ? String(Math.round(tt.outside_trouble_moves))
                  : EMPTY_VALUE,
                { style: "tableCell", alignment: "right" },
              ),
              plainCell(
                formatNullableNumber(
                  tt.outside_trouble_error_rate,
                  1,
                  "%",
                  outDen,
                ),
                { style: "tableCell", alignment: "right" },
              ),
              plainCell(
                formatNullableNumber(
                  tt.outside_trouble_accuracy,
                  1,
                  "%",
                  outDen,
                ),
                { style: "tableCell", alignment: "right" },
              ),
            ],
          ],
        },
        layout: buildCompactTableLayout(),
        margin: [0, 2, 0, 8],
      },
    );
  }

  content.push({ text: "Phase Performance", style: "sectionHeading" });
  if (!cur.phase_stats) {
    content.push({
      text: "No phase performance data available for this window.",
      style: "muted",
    });
  } else {
    const phases: Array<{ label: string; key: keyof PdfPhaseStats }> = [
      { label: "Opening", key: "opening" },
      { label: "Middlegame", key: "middlegame" },
      { label: "Endgame", key: "endgame" },
    ];
    const phaseRows: TableCell[][] = [
      [
        { text: "Phase", style: "tableHeader" },
        { text: "Moves (n)", style: "tableHeader", alignment: "right" },
        { text: "Accuracy", style: "tableHeader", alignment: "right" },
        { text: "Delta", style: "tableHeader", alignment: "right" },
        { text: "ACPL", style: "tableHeader", alignment: "right" },
        { text: "Inacc.", style: "tableHeader", alignment: "right" },
        { text: "Mist.", style: "tableHeader", alignment: "right" },
        { text: "Blund.", style: "tableHeader", alignment: "right" },
        { text: "Missed W", style: "tableHeader", alignment: "right" },
      ],
    ];
    for (const phase of phases) {
      const bucket = cur.phase_stats[phase.key];
      const prevBucket = prev?.phase_stats?.[phase.key];
      phaseRows.push([
        plainCell(phase.label, { style: "tableCell", bold: true }),
        plainCell(String(bucket.scored_move_count), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(
          formatNullableNumber(
            bucket.accuracy,
            1,
            "%",
            bucket.scored_move_count,
          ),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(
          prevBucket
            ? formatNullableDelta(
                bucket.accuracy,
                prevBucket.accuracy,
                1,
                " pp",
                bucket.scored_move_count,
                prevBucket.scored_move_count,
              )
            : EMPTY_VALUE,
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(
          formatNullableNumber(bucket.acpl, 1, "", bucket.scored_move_count),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(String(bucket.inaccuracies), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(String(bucket.mistakes), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(String(bucket.blunders), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(String(bucket.missed_wins), {
          style: "tableCell",
          alignment: "right",
        }),
      ]);
    }
    content.push({
      table: {
        headerRows: 1,
        widths: ["*", 50, 56, 54, 46, 42, 42, 44, 48],
        body: phaseRows,
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 8],
    });
  }

  content.push({ text: "Opening Results", style: "sectionHeading" });
  const openings = input.openings ?? [];
  if (openings.length === 0) {
    content.push({
      text: "No opening results recorded in this window.",
      style: "muted",
    });
  } else {
    const openingRows: TableCell[][] = [
      [
        { text: "ECO", style: "tableHeader" },
        { text: "Opening", style: "tableHeader" },
        { text: "Games (n)", style: "tableHeader", alignment: "right" },
        { text: "W / D / L", style: "tableHeader", alignment: "right" },
        { text: "Score %", style: "tableHeader", alignment: "right" },
        { text: "Avg Acc.", style: "tableHeader", alignment: "right" },
        { text: "ACPL", style: "tableHeader", alignment: "right" },
      ],
    ];
    for (const row of openings) {
      openingRows.push([
        plainCell(sanitizePdfText(row.eco), { style: "tableCell" }),
        plainCell(sanitizePdfText(row.opening_name), { style: "tableCell" }),
        plainCell(String(row.games), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(`${row.wins} / ${row.draws} / ${row.losses}`, {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(
          formatNullableNumber(row.score_pct, 1, "%", row.result_games),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(
          formatNullableNumber(row.avg_accuracy, 1, "%", row.analysed_games),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(formatNullableNumber(row.acpl, 1, "", row.analysed_games), {
          style: "tableCell",
          alignment: "right",
        }),
      ]);
    }
    content.push({
      table: {
        headerRows: 1,
        dontBreakRows: true,
        widths: [36, "*", 52, 62, 50, 52, 44],
        body: openingRows,
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 8],
    });
  }

  content.push({
    text: "Confirmed Weaknesses & Pattern Evidence",
    style: "sectionHeading",
  });
  const weaknesses = input.weaknesses ?? [];
  if (weaknesses.length === 0) {
    const emptyMsg =
      curSamples.analysis_eligible_complete_games < minGames
        ? `No confirmed weaknesses — too little data (${curSamples.analysis_eligible_complete_games} of ${minGames} required analysed games).`
        : "No confirmed weaknesses met the evidence threshold in this window.";
    content.push({ text: emptyMsg, style: "muted" });
  } else {
    const weaknessRows: TableCell[][] = [
      [
        { text: "Pattern", style: "tableHeader" },
        { text: "Dir.", style: "tableHeader" },
        { text: "Count", style: "tableHeader", alignment: "right" },
        { text: "Games", style: "tableHeader", alignment: "right" },
        { text: "Rate / 100", style: "tableHeader", alignment: "right" },
        { text: "EP Lost", style: "tableHeader", alignment: "right" },
        { text: "Trend", style: "tableHeader" },
        { text: "Status", style: "tableHeader" },
      ],
    ];
    for (const row of weaknesses) {
      const verdict = classifyWeaknessLabel(
        row,
        curSamples.analysis_eligible_complete_games,
        minGames,
        minOccurrences,
        minDistinctGames,
      );
      weaknessRows.push([
        plainCell(formatTagLabel(row.tag), { style: "tableCell" }),
        plainCell(sanitizePdfText(row.direction), { style: "tableCell" }),
        plainCell(String(row.count), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(String(row.games_affected), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(
          formatNullableNumber(
            row.rate_per_100_scored_moves,
            2,
            "",
            curSamples.owner_scored_moves_non_book_non_forced,
          ),
          { style: "tableCell", alignment: "right" },
        ),
        plainCell(formatNullableNumber(row.total_expected_points_lost, 2), {
          style: "tableCell",
          alignment: "right",
        }),
        plainCell(sanitizePdfText(row.trend_label), { style: "tableCell" }),
        plainCell(verdict.label, {
          style: "tableCell",
          bold: verdict.isConfirmed,
          color: verdict.isConfirmed ? "#b91c1c" : "#475569",
        }),
      ]);
    }
    content.push({
      table: {
        headerRows: 1,
        dontBreakRows: true,
        widths: ["*", 46, 38, 38, 52, 46, 62, 86],
        body: weaknessRows,
      },
      layout: buildCompactTableLayout(),
      margin: [0, 2, 0, 4],
    });
    content.push({
      text: `Threshold: confirmed weakness requires >= ${minGames} analysed games, >= ${minOccurrences} occurrences, and >= ${minDistinctGames} distinct games. Rows below threshold are labelled "too little data".`,
      style: "muted",
    });
  }

  return {
    pageSize: "A4",
    pageOrientation: "portrait",
    pageMargins: [36, 48, 36, 52],
    defaultStyle: {
      font: ROBOTO_FONT_FAMILY,
      fontSize: 9,
      color: "#1e293b",
    },
    info: {
      title: `ChessLab Progress Report — ${windowLabel}`,
      author: "ChessLab",
      creator: "ChessLab",
      subject: sanitizePdfText(
        input.generated_at
          ? `Progress report generated ${input.generated_at}`
          : `Progress report (${windowLabel})`,
      ),
    },
    header: buildHeader(`Progress Report: ${windowLabel}`),
    footer: buildFooter(),
    content,
    styles: buildCommonStyles(),
  };
}

function isObjectRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function unwrapPdfMake(mod: unknown): PdfMakeRuntime {
  if (isObjectRecord(mod)) {
    // Prefer default export first: Vitest ESM/CJS interop wraps module namespaces
    // in a non-writable Proxy, which breaks pdfmake's internal property setters.
    if (
      isObjectRecord(mod.default) &&
      typeof mod.default.createPdf === "function"
    ) {
      return mod.default as unknown as PdfMakeRuntime;
    }
    if (typeof mod.createPdf === "function") {
      return mod as unknown as PdfMakeRuntime;
    }
  }
  throw new Error("Unable to resolve pdfmake 0.3.x runtime exports.");
}

function unwrapVfs(mod: unknown): TVirtualFileSystem {
  if (isObjectRecord(mod)) {
    if (
      isObjectRecord(mod.default) &&
      typeof mod.default["Roboto-Regular.ttf"] !== "undefined"
    ) {
      return mod.default as TVirtualFileSystem;
    }
    if (typeof mod["Roboto-Regular.ttf"] !== "undefined") {
      return mod as TVirtualFileSystem;
    }
  }
  throw new Error("Unable to resolve bundled pdfmake Roboto VFS fonts.");
}

async function getOfflinePdfMake(): Promise<PdfMakeRuntime> {
  if (initializedPdfMake) {
    return initializedPdfMake;
  }
  if (!initPromise) {
    initPromise = (async () => {
      const [pdfMakeMod, vfsMod] = await Promise.all([
        import("pdfmake"),
        import("pdfmake/build/vfs_fonts.js"),
      ]);
      const pdfMake = unwrapPdfMake(pdfMakeMod);
      const vfs = unwrapVfs(vfsMod);

      // Strictly block any remote URL fetches and arbitrary local disk reads.
      pdfMake.setUrlAccessPolicy?.(() => false);
      pdfMake.setLocalAccessPolicy?.(() => false);

      // pdfmake 0.3.x exposes addVirtualFileSystem() in the browser bundle
      // and sharedVirtualfs in the Node.js build. Populate whichever exists.
      if (typeof pdfMake.addVirtualFileSystem === "function") {
        pdfMake.addVirtualFileSystem(vfs);
      } else if (pdfMake.sharedVirtualfs) {
        for (const [filename, entry] of Object.entries(vfs)) {
          if (typeof entry === "string") {
            pdfMake.sharedVirtualfs.writeFileSync(filename, entry, "base64");
          } else {
            pdfMake.sharedVirtualfs.writeFileSync(
              filename,
              entry.data,
              entry.encoding ?? "base64",
            );
          }
        }
      } else {
        throw new Error(
          "pdfmake virtual file system API is unavailable in this environment.",
        );
      }

      pdfMake.setFonts(ROBOTO_FONTS);
      initializedPdfMake = pdfMake;
      return pdfMake;
    })().catch((err: unknown) => {
      initPromise = null;
      throw err;
    });
  }
  return initPromise;
}

/**
 * Renders any ChessLab pdfmake document definition to raw PDF bytes completely
 * offline using bundled Roboto (`OFL-1.1`) VFS fonts. Zero network calls.
 */
export async function renderPdfBytes(
  docDefinition: TDocumentDefinitions,
): Promise<Uint8Array> {
  const pdfMake = await getOfflinePdfMake();
  const buffer = await pdfMake.createPdf(docDefinition).getBuffer();
  return buffer instanceof Uint8Array
    ? new Uint8Array(buffer.buffer, buffer.byteOffset, buffer.byteLength)
    : new Uint8Array(buffer);
}

export async function renderGameReportPdf(
  input: GameReportInput,
): Promise<Uint8Array> {
  return renderPdfBytes(buildGameReportDefinition(input));
}

export async function renderProgressReportPdf(
  input: ProgressReportInput,
): Promise<Uint8Array> {
  return renderPdfBytes(buildProgressReportDefinition(input));
}
