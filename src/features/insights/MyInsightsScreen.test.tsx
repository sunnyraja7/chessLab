// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GameDetail } from "../../lib/generated/GameDetail";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { GameMoveEntry } from "../../lib/generated/GameMoveEntry";
import type { MoveAnalysisEntry } from "../../lib/generated/MoveAnalysisEntry";
import type { GameComparison, GamePage, OpponentAnalysis } from "../../lib/ipc";
import { MyInsightsScreen } from "./MyInsightsScreen";

const ipcMocks = vi.hoisted(() => ({
  libraryQueryGames: vi.fn(),
  libraryGameDetail: vi.fn(),
  statsCompareGames: vi.fn(),
  statsOpponent: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    libraryQueryGames: ipcMocks.libraryQueryGames,
    libraryGameDetail: ipcMocks.libraryGameDetail,
    statsCompareGames: ipcMocks.statsCompareGames,
    statsOpponent: ipcMocks.statsOpponent,
  };
});

vi.mock("../progress/ProgressScreen", () => ({
  ProgressScreen: () => (
    <div data-testid="mock-progress-screen">Progress Content</div>
  ),
}));

vi.mock("../patterns/WeaknessesScreen", () => ({
  WeaknessesScreen: () => (
    <div data-testid="mock-weaknesses-screen">Weaknesses Content</div>
  ),
}));

vi.mock("../board/ChessBoard", () => ({
  STARTING_FEN: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
  ChessBoard: (props: {
    fen?: string;
    orientation?: string;
    readOnly?: boolean;
    coordinates?: boolean;
    drawable?: boolean;
    maxSize?: number | string;
    lastMove?: readonly [string, string] | null;
  }) => (
    <div
      data-testid="mock-chess-board"
      data-fen={props.fen ?? ""}
      data-orientation={props.orientation ?? ""}
      data-readonly={props.readOnly ? "true" : "false"}
      data-coordinates={props.coordinates ? "true" : "false"}
      data-drawable={props.drawable ? "true" : "false"}
      data-max-size={String(props.maxSize ?? "")}
      data-last-move={props.lastMove ? props.lastMove.join(",") : ""}
    />
  ),
}));

const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const AFTER_E4_FEN =
  "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const AFTER_E5_FEN =
  "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
const AFTER_NF3_FEN =
  "rnbqkbnr/pppp1ppp/8/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 1 2";
const AFTER_NC6_FEN =
  "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3";
const AFTER_BB5_FEN =
  "r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3";
const AFTER_A6_FEN =
  "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4";

function makeListItem(overrides: Partial<GameListItem> = {}): GameListItem {
  return {
    id: 1,
    uuid: "uuid-1",
    white: "Sunny",
    black: "Rival",
    white_elo: 1500,
    black_elo: 1510,
    played_date: "2026-05-10",
    utc_time: "12:00:00",
    result: "1-0",
    user_color: "white",
    platform: "lichess",
    time_control: "600+0",
    base_seconds: 600,
    increment_seconds: 0,
    eco: "C60",
    opening_name: "Ruy Lopez",
    ply_count: 10,
    analysis_status: "complete",
    current_run_id: 100,
    owner_accuracy: 85.5,
    owner_acpl: 22.0,
    white_accuracy: 85.5,
    black_accuracy: 78.2,
    blunder_count: 1,
    note_count: 0,
    has_bookmarks: false,
    version_group_id: null,
    is_primary: true,
    created_at: "2026-05-10T12:00:00Z",
    updated_at: "2026-05-10T12:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

function makeMove(
  ply: number,
  san: string,
  uci: string,
  fenBefore: string,
): GameMoveEntry {
  return {
    ply,
    san,
    uci,
    fen_before: fenBefore,
    position_key: `key-${ply}`,
    clock_after_ms: null,
    time_spent_ms: null,
    comment: null,
    nags: null,
    foreign_eval: null,
    material_white: 39,
    material_black: 39,
  };
}

function makeAnalysis(
  runId: number,
  ply: number,
  classification: string,
  overrides: Partial<MoveAnalysisEntry> = {},
): MoveAnalysisEntry {
  return {
    run_id: runId,
    ply,
    eval_before_key: null,
    eval_played_key: null,
    before_cp_white: 20,
    before_mate_white: null,
    after_cp_white: 15,
    after_mate_white: null,
    best_uci: "g1f3",
    loss: 0.01,
    cpl: 5,
    move_accuracy: 95,
    classification,
    phase: "opening",
    is_critical: false,
    depth: 18,
    nodes: 100000,
    alternatives_json: null,
    tags_json: null,
    explanation_json: null,
    ...overrides,
  };
}

function makeGameDetail(overrides: Partial<GameDetail> = {}): GameDetail {
  return {
    id: 1,
    uuid: "uuid-1",
    original_pgn: "1. e4 e5",
    normalized_pgn: "1. e4 e5",
    start_fen: START_FEN,
    white: "Sunny",
    black: "Rival",
    white_elo: 1500,
    black_elo: 1510,
    played_date: "2026-05-10",
    utc_time: "12:00:00",
    result: "1-0",
    termination: "Normal",
    user_color: "white",
    platform: "lichess",
    site_link: null,
    time_control: "600+0",
    base_seconds: 600,
    increment_seconds: 0,
    eco: "C60",
    opening_name: "Ruy Lopez",
    ply_count: 7,
    import_source: "pgn",
    batch_id: 1,
    moves_hash: "mh",
    identity_hash: "ih",
    content_hash: "ch",
    version_group_id: null,
    is_primary: true,
    analysis_status: "complete",
    current_run_id: 100,
    created_at: "2026-05-10T12:00:00Z",
    updated_at: "2026-05-10T12:00:00Z",
    deleted_at: null,
    tags: [],
    moves: [],
    current_run: null,
    move_analyses: [],
    motifs: [],
    notes: [],
    bookmarks: [],
    user_variations: [],
    journal_entries: [],
    linked_puzzles_count: 0,
    ...overrides,
  };
}

function makePage(items: GameListItem[], total?: number): GamePage {
  return {
    items,
    total: total ?? items.length,
    page: 1,
    page_size: 50,
  };
}

function makeSampleGame1(): GameDetail {
  return makeGameDetail({
    id: 1,
    white: "Sunny",
    black: "Alpha",
    played_date: "2026-05-10",
    result: "1-0",
    user_color: "white",
    current_run_id: 100,
    moves: [
      makeMove(1, "e4", "e2e4", START_FEN),
      makeMove(2, "e5", "e7e5", AFTER_E4_FEN),
      makeMove(3, "Nf3", "g1f3", AFTER_E5_FEN),
      makeMove(4, "Nc6", "b8c6", AFTER_NF3_FEN),
      makeMove(5, "Bb5", "f1b5", AFTER_NC6_FEN),
      makeMove(6, "a6", "a7a6", AFTER_BB5_FEN),
      makeMove(7, "Ba4", "b5a4", AFTER_A6_FEN),
    ],
    move_analyses: [
      // White (owner) best -> MUST be excluded from Best moments!
      makeAnalysis(100, 1, "best", { best_uci: "e2e4", phase: "opening" }),
      // Black (opponent) brilliant -> MUST be excluded!
      makeAnalysis(100, 2, "brilliant", { best_uci: "e7e5", phase: "opening" }),
      // White (owner) brilliant -> INCLUDED
      makeAnalysis(100, 3, "brilliant", {
        best_uci: "g1f3",
        phase: "opening",
        explanation_json: JSON.stringify({
          lesson: "Strong knight sacrifice keeps the attack alive.",
        }),
      }),
      // Black (opponent) blunder -> MUST be excluded from Mistakes!
      makeAnalysis(100, 4, "blunder", {
        best_uci: "g8f6",
        phase: "opening",
        explanation_json: JSON.stringify({
          why_weaker: "Opponent blunder should never appear.",
        }),
      }),
      // White (owner) great -> INCLUDED
      makeAnalysis(100, 5, "great", {
        best_uci: "f1b5",
        phase: "middlegame",
      }),
      // White (owner) blunder -> INCLUDED
      makeAnalysis(100, 7, "blunder", {
        best_uci: "b5c6",
        phase: "endgame",
        explanation_json: JSON.stringify({
          why_weaker: "Missed the clean capture on c6.",
          lesson: "Check forcing captures first.",
        }),
      }),
      // Stale run row (run_id 99) -> MUST be ignored in favour of run_id 100!
      makeAnalysis(99, 1, "blunder", {
        best_uci: "d2d4",
        phase: "opening",
      }),
    ],
  });
}

function makeSampleGame2(): GameDetail {
  return makeGameDetail({
    id: 2,
    white: "Beta",
    black: "Sunny",
    played_date: "2026-04-02",
    result: "0-1",
    user_color: "black",
    current_run_id: 200,
    moves: [
      makeMove(1, "e4", "e2e4", START_FEN),
      makeMove(2, "e5", "e7e5", AFTER_E4_FEN),
      makeMove(3, "Nf3", "g1f3", AFTER_E5_FEN),
      makeMove(4, "Nc6", "b8c6", AFTER_NF3_FEN),
      makeMove(5, "Bb5", "f1b5", AFTER_NC6_FEN),
      makeMove(6, "a6", "a7a6", AFTER_BB5_FEN),
    ],
    move_analyses: [
      // White (opponent) mistake -> excluded!
      makeAnalysis(200, 1, "mistake", { best_uci: "d2d4", phase: "opening" }),
      // Black (owner) excellent -> INCLUDED in Best moments
      makeAnalysis(200, 2, "excellent", {
        best_uci: "c7c5",
        phase: "opening",
        explanation_json: JSON.stringify({
          why_weaker: "Almost equal to the engine preference.",
        }),
      }),
      // Black (owner) mistake -> INCLUDED in Mistakes
      makeAnalysis(200, 4, "mistake", {
        best_uci: "g8f6",
        phase: "opening",
        explanation_json: JSON.stringify({
          why_weaker: "Dropped initiative in the centre.",
        }),
      }),
      // Black (owner) missed_win -> INCLUDED in Mistakes
      makeAnalysis(200, 6, "missed_win", {
        best_uci: "g8f6",
        phase: "middlegame",
        explanation_json: JSON.stringify({
          lesson: "Look for forcing moves when ahead.",
        }),
      }),
    ],
  });
}

describe("MyInsightsScreen", () => {
  beforeEach(() => {
    ipcMocks.libraryQueryGames.mockReset();
    ipcMocks.libraryGameDetail.mockReset();
    ipcMocks.statsCompareGames.mockReset();
    ipcMocks.statsOpponent.mockReset();
  });

  afterEach(() => {
    cleanup();
  });

  it("renders all 6 tabs with plain-English labels and switches cleanly", async () => {
    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: makePage([]),
    });

    render(<MyInsightsScreen />);

    expect(screen.getByRole("heading", { name: "My Insights" })).toBeTruthy();

    // Verify no developer jargon appears in the header or tab bar.
    const text = document.body.textContent ?? "";
    expect(text).not.toMatch(/Phase 8|F2 rule|F5\b/);

    const tablist = screen.getByRole("tablist", {
      name: "My Insights sections",
    });
    const tabs = within(tablist).getAllByRole("tab");
    expect(tabs.map((t) => t.textContent)).toEqual([
      "Progress",
      "Weaknesses",
      "Best moments",
      "Mistakes",
      "Compare games",
      "Opponents",
    ]);

    expect(screen.getByTestId("mock-progress-screen")).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: "Weaknesses" }));
    expect(screen.getByTestId("mock-weaknesses-screen")).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: "Best moments" }));
    await waitFor(() => {
      expect(screen.getByText("No analysed games yet")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Mistakes" }));
    await waitFor(() => {
      expect(screen.getByText("No analysed games yet")).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Compare games" }));
    expect(screen.getByRole("button", { name: "Compare games" })).toBeTruthy();

    fireEvent.click(screen.getByRole("tab", { name: "Opponents" }));
    expect(screen.getByRole("button", { name: "Check opponent" })).toBeTruthy();
  });

  it("shows only owner brilliant, great, and excellent moves on Best moments and excludes best & opponent moves", async () => {
    const game1 = makeSampleGame1();
    const game2 = makeSampleGame2();
    const gameUnknown = makeGameDetail({
      id: 3,
      user_color: null,
      moves: [makeMove(1, "e4", "e2e4", START_FEN)],
      move_analyses: [makeAnalysis(300, 1, "brilliant")],
    });

    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: makePage([
        makeListItem({ id: 1, played_date: "2026-05-10" }),
        makeListItem({ id: 2, played_date: "2026-04-02", user_color: "black" }),
        makeListItem({ id: 3, played_date: "2026-03-01", user_color: null }),
      ]),
    });
    ipcMocks.libraryGameDetail.mockImplementation(async (id: number) => {
      if (id === 1) return { ok: true, data: game1 };
      if (id === 2) return { ok: true, data: game2 };
      return { ok: true, data: gameUnknown };
    });

    render(<MyInsightsScreen initialTab="best-moments" />);

    await waitFor(() => {
      expect(screen.getByTestId("insight-move-row-1-3")).toBeTruthy();
    });

    // Included: owner brilliant (1-3), owner great (1-5), owner excellent (2-2)
    expect(screen.getByTestId("insight-move-row-1-3")).toBeTruthy();
    expect(screen.getByTestId("insight-move-row-1-5")).toBeTruthy();
    expect(screen.getByTestId("insight-move-row-2-2")).toBeTruthy();

    // Excluded: owner ordinary best (1-1), opponent brilliant (1-2), unknown-side game (3-1)
    expect(screen.queryByTestId("insight-move-row-1-1")).toBeNull();
    expect(screen.queryByTestId("insight-move-row-1-2")).toBeNull();
    expect(screen.queryByTestId("insight-move-row-3-1")).toBeNull();

    // Honest sample size & skipped unknown-side note
    const sampleNote = screen.getByTestId("insights-sample-note").textContent;
    expect(sampleNote).toContain("3 completely analysed games");
    expect(sampleNote).toContain("Skipped 1 game");

    // Check read-only compact board props
    const row1 = screen.getByTestId("insight-move-row-1-3");
    const board = within(row1).getByTestId("mock-chess-board");
    expect(board.getAttribute("data-readonly")).toBe("true");
    expect(board.getAttribute("data-coordinates")).toBe("false");
    expect(board.getAttribute("data-drawable")).toBe("false");
    expect(board.getAttribute("data-max-size")).toBe("140");
    expect(board.getAttribute("data-last-move")).toBe("g1,f3");

    // Honest fallback when no explanation JSON is stored (1-5)
    expect(
      within(screen.getByTestId("insight-move-row-1-5")).getByText(
        "No explanation saved for this move yet.",
      ),
    ).toBeTruthy();

    // Best move UCI -> SAN conversion check on 2-2 (c7c5 -> c5)
    expect(
      within(screen.getByTestId("insight-move-row-2-2")).getByText("c5"),
    ).toBeTruthy();

    // Filter chips work
    fireEvent.click(screen.getByRole("button", { name: "Brilliant" }));
    expect(screen.getByTestId("insight-move-row-1-3")).toBeTruthy();
    expect(screen.queryByTestId("insight-move-row-1-5")).toBeNull();
    expect(screen.queryByTestId("insight-move-row-2-2")).toBeNull();
  });

  it("filters Mistakes by type, phase, and date and emits navigation events cleanly", async () => {
    const game1 = makeSampleGame1();
    const game2 = makeSampleGame2();

    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: makePage([
        makeListItem({ id: 1, played_date: "2026-05-10" }),
        makeListItem({ id: 2, played_date: "2026-04-02", user_color: "black" }),
      ]),
    });
    ipcMocks.libraryGameDetail.mockImplementation(async (id: number) =>
      id === 1 ? { ok: true, data: game1 } : { ok: true, data: game2 },
    );

    const events: unknown[] = [];
    const listener = (ev: Event) => {
      events.push((ev as CustomEvent).detail);
    };
    window.addEventListener("chesslab:navigate", listener);

    try {
      render(<MyInsightsScreen initialTab="mistakes" />);

      await waitFor(() => {
        expect(screen.getByTestId("insight-move-row-1-7")).toBeTruthy();
      });

      // Included: owner blunder (1-7), owner mistake (2-4), owner missed_win (2-6)
      expect(screen.getByTestId("insight-move-row-1-7")).toBeTruthy();
      expect(screen.getByTestId("insight-move-row-2-4")).toBeTruthy();
      expect(screen.getByTestId("insight-move-row-2-6")).toBeTruthy();

      // Excluded: opponent blunder (1-4), opponent mistake (2-1), stale run blunder (1-1)
      expect(screen.queryByTestId("insight-move-row-1-4")).toBeNull();
      expect(screen.queryByTestId("insight-move-row-2-1")).toBeNull();
      expect(screen.queryByTestId("insight-move-row-1-1")).toBeNull();

      // Check row action buttons emit expected events
      const blunderRow = screen.getByTestId("insight-move-row-1-7");
      fireEvent.click(
        within(blunderRow).getByRole("button", { name: "Open in Review" }),
      );
      fireEvent.click(
        within(blunderRow).getByRole("button", { name: "Open on free board" }),
      );
      fireEvent.click(
        within(blunderRow).getByRole("button", { name: "Practise this" }),
      );

      expect(events[0]).toEqual({ screen: "review", gameId: 1, ply: 7 });
      expect(events[1]).toEqual({
        screen: "training",
        tab: "free-board",
        fen: AFTER_A6_FEN,
      });
      expect(events[2]).toEqual({
        screen: "training",
        practiceFen: AFTER_A6_FEN,
        practiceGameId: 1,
        practicePly: 7,
      });

      // Filter by type: missed_win
      fireEvent.change(screen.getByLabelText("Move type"), {
        target: { value: "missed_win" },
      });
      expect(screen.getByTestId("insight-move-row-2-6")).toBeTruthy();
      expect(screen.queryByTestId("insight-move-row-1-7")).toBeNull();
      expect(screen.queryByTestId("insight-move-row-2-4")).toBeNull();

      // Practise all shown emits filtered queue
      fireEvent.click(
        screen.getByRole("button", { name: "Practise all shown (1)" }),
      );
      expect(events[3]).toEqual({
        screen: "training",
        practiceFen: AFTER_BB5_FEN,
        practiceGameId: 2,
        practicePly: 6,
        practiceQueue: [
          {
            fen: AFTER_BB5_FEN,
            gameId: 2,
            ply: 6,
            bestUci: "g8f6",
            classification: "missed_win",
          },
        ],
      });

      // Reset and filter by stage: endgame
      fireEvent.click(screen.getByRole("button", { name: "Reset" }));
      fireEvent.change(screen.getByLabelText("Stage"), {
        target: { value: "endgame" },
      });
      expect(screen.getByTestId("insight-move-row-1-7")).toBeTruthy();
      expect(screen.queryByTestId("insight-move-row-2-4")).toBeNull();

      // Reset and filter by date range
      fireEvent.click(screen.getByRole("button", { name: "Reset" }));
      fireEvent.change(screen.getByLabelText("From date"), {
        target: { value: "2026-05-01" },
      });
      fireEvent.change(screen.getByLabelText("To date"), {
        target: { value: "2026-05-31" },
      });
      expect(screen.getByTestId("insight-move-row-1-7")).toBeTruthy();
      expect(screen.queryByTestId("insight-move-row-2-4")).toBeNull();
      expect(screen.queryByTestId("insight-move-row-2-6")).toBeNull();
    } finally {
      window.removeEventListener("chesslab:navigate", listener);
    }
  });

  it("paginates Mistakes at 10 rows per page", async () => {
    const moves: GameMoveEntry[] = [];
    const analyses: MoveAnalysisEntry[] = [];
    for (let i = 0; i < 12; i++) {
      const ply = i * 2 + 1;
      moves.push(makeMove(ply, "e4", "e2e4", START_FEN));
      analyses.push(
        makeAnalysis(500, ply, "mistake", {
          best_uci: "d2d4",
          phase: "middlegame",
        }),
      );
    }

    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: makePage([makeListItem({ id: 9, current_run_id: 500 })]),
    });
    ipcMocks.libraryGameDetail.mockResolvedValue({
      ok: true,
      data: makeGameDetail({
        id: 9,
        user_color: "white",
        current_run_id: 500,
        moves,
        move_analyses: analyses,
      }),
    });

    render(<MyInsightsScreen initialTab="mistakes" />);

    await waitFor(() => {
      expect(
        screen.getByTestId("mistakes-pagination-summary").textContent,
      ).toContain("Showing 1–10 of 12 · Page 1 of 2");
    });

    expect(screen.getAllByTestId(/^insight-move-row-/)).toHaveLength(10);

    const pagination = screen.getByTestId("mistakes-pagination");
    fireEvent.click(within(pagination).getByRole("button", { name: "Next" }));

    expect(
      screen.getByTestId("mistakes-pagination-summary").textContent,
    ).toContain("Showing 11–12 of 12 · Page 2 of 2");
    expect(screen.getAllByTestId(/^insight-move-row-/)).toHaveLength(2);

    fireEvent.click(
      within(pagination).getByRole("button", { name: "Previous" }),
    );
    expect(screen.getAllByTestId(/^insight-move-row-/)).toHaveLength(10);
  });

  it("supports Compare games and Opponents standalone tabs", async () => {
    const comp: GameComparison = {
      same_start_fen: true,
      shared_opening_plies: 4,
      divergence: {
        ply: 5,
        game_a_san: "Bb5",
        game_a_uci: "f1b5",
        game_b_san: "Bc4",
        game_b_uci: "f1c4",
      },
      game_a: {
        game_id: 1,
        white: "Sunny",
        black: "Alpha",
        played_date: "2026-05-10",
        result: "1-0",
        user_color: "white",
        eco: "C60",
        opening_name: "Ruy Lopez",
        ply_count: 40,
        analysis_status: "complete",
        is_complete: true,
        is_partial: false,
        profile: "standard",
        classifier_version: 1,
        owner_accuracy: 88.2,
        owner_acpl: 18.4,
        owner_scored_moves: 20,
        class_counts_all: {
          book: 0,
          forced: 0,
          brilliant: 0,
          great: 0,
          missed_win: 0,
          best: 10,
          excellent: 5,
          good: 2,
          inaccuracy: 2,
          mistake: 1,
          blunder: 0,
        },
        blunders: 0,
        mistakes: 1,
        inaccuracies: 2,
        missed_wins: 0,
      },
      game_b: {
        game_id: 2,
        white: "Sunny",
        black: "Beta",
        played_date: "2026-04-02",
        result: "0-1",
        user_color: "white",
        eco: "C50",
        opening_name: "Italian Game",
        ply_count: 50,
        analysis_status: "complete",
        is_complete: true,
        is_partial: false,
        profile: "standard",
        classifier_version: 1,
        owner_accuracy: 74.1,
        owner_acpl: 42.0,
        owner_scored_moves: 25,
        class_counts_all: {
          book: 0,
          forced: 0,
          brilliant: 0,
          great: 0,
          missed_win: 1,
          best: 8,
          excellent: 4,
          good: 6,
          inaccuracy: 1,
          mistake: 3,
          blunder: 2,
        },
        blunders: 2,
        mistakes: 3,
        inaccuracies: 1,
        missed_wins: 1,
      },
      mixed_runs_warning: null,
    };

    const opp: OpponentAnalysis = {
      opponent_name: "Alpha",
      sample_size: {
        in_scope_games: 2,
        in_scope_game_ids: [1, 2],
        result_eligible_games: 2,
        analysis_eligible_complete_games: 1,
        partial_runs_in_scope: 0,
        owner_total_moves_complete_runs: 20,
        owner_scored_moves_non_book_non_forced: 16,
        time_trouble_eligible_games: 0,
      },
      stats: {
        wins: 1,
        draws: 1,
        losses: 0,
        score_pct: 75.0,
        avg_accuracy: 88.2,
      } as OpponentAnalysis["stats"],
      as_white: {
        games: 1,
        result_games: 1,
        analysed_games: 1,
        wins: 1,
        draws: 0,
        losses: 0,
        score_pct: 100,
        avg_accuracy: 88.2,
        acpl: 18.4,
      },
      as_black: {
        games: 1,
        result_games: 1,
        analysed_games: 0,
        wins: 0,
        draws: 1,
        losses: 0,
        score_pct: 50,
        avg_accuracy: null,
        acpl: null,
      },
      top_openings: [],
      recent_games: [],
    };

    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: makePage([
        makeListItem({ id: 1, black: "Alpha" }),
        makeListItem({ id: 2, black: "Beta" }),
      ]),
    });
    ipcMocks.statsCompareGames.mockResolvedValue({ ok: true, data: comp });
    ipcMocks.statsOpponent.mockResolvedValue({ ok: true, data: opp });

    render(<MyInsightsScreen initialTab="compare" />);

    await waitFor(() => {
      expect(screen.getByLabelText("Game A")).toBeTruthy();
    });
    fireEvent.change(screen.getByLabelText("Game A"), {
      target: { value: "1" },
    });
    fireEvent.change(screen.getByLabelText("Game B"), {
      target: { value: "2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Compare games" }));

    await waitFor(() => {
      expect(screen.getByText("88.2%")).toBeTruthy();
      expect(screen.getByText("74.1%")).toBeTruthy();
      expect(screen.getByText(/Bb5/)).toBeTruthy();
    });

    fireEvent.click(screen.getByRole("tab", { name: "Opponents" }));
    fireEvent.change(screen.getByLabelText("Opponent name"), {
      target: { value: "Alpha" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Check opponent" }));

    await waitFor(() => {
      expect(screen.getByText("75.0%")).toBeTruthy();
      expect(screen.getByText("2 total · 1 analysed")).toBeTruthy();
    });
  });

  it("filters Best moments by engine model profile (Quick 300k vs Deep 2M)", async () => {
    const gQuick = makeListItem({ id: 10, white: "Sunny", black: "QuickOpp" });
    const gDeep = makeListItem({ id: 20, white: "Sunny", black: "DeepOpp" });
    const dQuick = makeGameDetail({
      id: 10,
      user_color: "white",
      white: "Sunny",
      black: "QuickOpp",
      current_run_id: 100,
      moves: [makeMove(1, "e4", "e2e4", START_FEN)],
      move_analyses: [makeAnalysis(100, 1, "brilliant", { best_uci: "e2e4" })],
      current_run: {
        id: 100,
        game_id: 10,
        profile: "quick",
        settings_json: "{}",
        engine_name: "Stockfish 19",
        classifier_version: 1,
        status: "complete",
        white_accuracy: 90,
        black_accuracy: 70,
        white_acpl: 15,
        black_acpl: 45,
        repertoire_deviation_json: null,
        started_at: "2026-05-10T00:00:00Z",
        finished_at: "2026-05-10T00:01:00Z",
      },
    });
    const dDeep = makeGameDetail({
      id: 20,
      user_color: "white",
      white: "Sunny",
      black: "DeepOpp",
      current_run_id: 200,
      moves: [makeMove(1, "d4", "d2d4", START_FEN)],
      move_analyses: [makeAnalysis(200, 1, "great", { best_uci: "d2d4" })],
      current_run: {
        id: 200,
        game_id: 20,
        profile: "deep",
        settings_json: "{}",
        engine_name: "Stockfish 19",
        classifier_version: 1,
        status: "complete",
        white_accuracy: 92,
        black_accuracy: 72,
        white_acpl: 12,
        black_acpl: 40,
        repertoire_deviation_json: null,
        started_at: "2026-05-11T00:00:00Z",
        finished_at: "2026-05-11T00:02:00Z",
      },
    });

    ipcMocks.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: {
        items: [gQuick, gDeep],
        total: 2,
        page: 1,
        page_size: 50,
      } satisfies GamePage,
    });
    ipcMocks.libraryGameDetail.mockImplementation(async (id: number) => ({
      ok: true,
      data: id === 10 ? dQuick : dDeep,
    }));

    render(<MyInsightsScreen initialTab="best-moments" />);
    expect(await screen.findByText(/QuickOpp/)).toBeTruthy();
    expect(screen.getByText(/DeepOpp/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Quick (300k)" }));
    expect(screen.getByText(/QuickOpp/)).toBeTruthy();
    expect(screen.queryByText(/DeepOpp/)).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Deep (2M)" }));
    expect(screen.getByText(/DeepOpp/)).toBeTruthy();
    expect(screen.queryByText(/QuickOpp/)).toBeNull();
  });
});
