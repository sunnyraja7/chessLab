// SPDX-License-Identifier: GPL-3.0-or-later

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EngineUpdateEvent, GameDetail } from "../../lib/ipc";
import { STARTING_FEN } from "../board/ChessBoard";
import { ReviewScreen } from "./ReviewScreen";

const ipcMock = vi.hoisted(() => ({
  libraryQueryGames: vi.fn(),
  libraryGameDetail: vi.fn(),
  statsSwingGraph: vi.fn(),
  statsMaterialChart: vi.fn(),
  statsTimeTrouble: vi.fn(),
  repertoireList: vi.fn(),
  repertoireCompareGame: vi.fn(),
  tablebaseProbe: vi.fn(),
  tablebaseBestMoves: vi.fn(),
  engineAnalyzePosition: vi.fn(),
  engineCancel: vi.fn(),
  listenEngineUpdate: vi.fn(),
  analysisEnqueue: vi.fn(),
  analysisReclassifyRun: vi.fn(),
  pgnExportCollection: vi.fn(),
  notesList: vi.fn(),
  notesSave: vi.fn(),
  notesDelete: vi.fn(),
  bookmarksList: vi.fn(),
  bookmarksSave: vi.fn(),
  bookmarksDelete: vi.fn(),
  tagsList: vi.fn(),
  tagsSet: vi.fn(),
  tagsDelete: vi.fn(),
  variationsList: vi.fn(),
  variationsSave: vi.fn(),
  variationsDelete: vi.fn(),
}));

const pdfMock = vi.hoisted(() => ({
  renderGameReportPdf: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    ...ipcMock,
  };
});
vi.mock("../../lib/pdf", () => pdfMock);

// Provide a lightweight board mock so tests can trigger legal moves deterministically
// without pixel drag simulation in jsdom, while keeping real EvalBar & STARTING_FEN.
vi.mock("../board", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../board")>();
  return {
    ...actual,
    ChessBoard: ({
      fen,
      orientation,
      bestMove,
      playedMove,
      onMove,
    }: {
      fen?: string;
      orientation?: string;
      bestMove?: string | null;
      playedMove?: string | null;
      onMove?: (move: {
        from: string;
        to: string;
        uci: string;
        san: string;
        fen: string;
      }) => void;
    }) => (
      <div
        data-testid="mock-chess-board"
        data-fen={fen}
        data-orientation={orientation}
        data-best-move={bestMove ?? ""}
        data-played-move={playedMove ?? ""}
      >
        <button
          type="button"
          onClick={() =>
            onMove?.({
              from: "d2",
              to: "d4",
              uci: "d2d4",
              san: "d4",
              fen: "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq d3 0 1",
            })
          }
        >
          Mock Play d4
        </button>
      </div>
    ),
  };
});

class MockResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

let engineListener: ((event: EngineUpdateEvent) => void) | null = null;

function makeSampleGameDetail(overrides?: Partial<GameDetail>): GameDetail {
  return {
    id: 7,
    uuid: "uuid-7",
    original_pgn:
      '[Event "Casual"]\n[White "Alice"]\n[Black "Bob"]\n[Result "1-0"]\n\n1. e4 e5 2. Qh5 1-0',
    normalized_pgn: "1. e4 e5 2. Qh5 1-0",
    start_fen: STARTING_FEN,
    white: "Alice",
    black: "Bob",
    white_elo: 1500,
    black_elo: 1480,
    played_date: "2026-12-20",
    utc_time: "12:00:00",
    result: "1-0",
    termination: "Normal",
    user_color: "white",
    platform: "lichess",
    site_link: null,
    time_control: "600+0",
    base_seconds: 600,
    increment_seconds: 0,
    eco: "C20",
    opening_name: "King's Pawn Game",
    ply_count: 3,
    import_source: "paste",
    batch_id: 1,
    moves_hash: "mh",
    identity_hash: "ih",
    content_hash: "ch",
    version_group_id: null,
    is_primary: true,
    analysis_status: "partial",
    current_run_id: 11,
    created_at: "2026-12-20T12:00:00Z",
    updated_at: "2026-12-20T12:05:00Z",
    deleted_at: null,
    tags: [{ game_id: 7, name: "event", value: "club" }],
    moves: [
      {
        ply: 1,
        san: "e4",
        uci: "e2e4",
        fen_before: STARTING_FEN,
        position_key: "pk0",
        clock_after_ms: 595000,
        time_spent_ms: 5000,
        comment: "Good central start",
        nags: null,
        foreign_eval: "+0.30",
        material_white: 39,
        material_black: 39,
      },
      {
        ply: 2,
        san: "e5",
        uci: "e7e5",
        fen_before:
          "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1",
        position_key: "pk1",
        clock_after_ms: 590000,
        time_spent_ms: 10000,
        comment: null,
        nags: null,
        foreign_eval: null,
        material_white: 39,
        material_black: 39,
      },
      {
        ply: 3,
        san: "Qh5",
        uci: "d1h5",
        fen_before:
          "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2",
        position_key: "pk2",
        clock_after_ms: 540000,
        time_spent_ms: 55000,
        comment: null,
        nags: null,
        foreign_eval: null,
        material_white: 39,
        material_black: 39,
      },
    ],
    current_run: {
      id: 11,
      game_id: 7,
      profile: "deep",
      settings_json: "{}",
      engine_name: "Stockfish 19",
      classifier_version: 1,
      status: "partial",
      white_accuracy: 82.4,
      black_accuracy: 91.2,
      white_acpl: 28.5,
      black_acpl: 12.1,
      repertoire_deviation_json: null,
      started_at: "2026-12-20T12:01:00Z",
      finished_at: null,
    },
    move_analyses: [
      {
        run_id: 11,
        ply: 1,
        eval_before_key: "k0",
        eval_played_key: "k1",
        before_cp_white: 25,
        before_mate_white: null,
        after_cp_white: 20,
        after_mate_white: null,
        best_uci: "e2e4",
        loss: 0,
        cpl: 0,
        move_accuracy: 100,
        classification: "best",
        phase: "opening",
        is_critical: false,
        depth: 18,
        nodes: 200000,
        alternatives_json: JSON.stringify({
          lines: [
            {
              multipv: 1,
              depth: 18,
              seldepth: 22,
              score_white: { kind: "cp", value: 25 },
              wdl_white: null,
              nodes: 200000,
              nps: 1000000,
              time_ms: 200,
              tbhits: 0,
              pv_uci: ["e2e4", "e7e5", "g1f3"],
            },
          ],
          verified_4x: true,
        }),
        tags_json: JSON.stringify(["forced"]),
        explanation_json: null,
      },
      {
        run_id: 11,
        ply: 3,
        eval_before_key: "k2",
        eval_played_key: "k3",
        before_cp_white: 30,
        before_mate_white: null,
        after_cp_white: -120,
        after_mate_white: null,
        best_uci: "g1f3",
        loss: 0.18,
        cpl: 150,
        move_accuracy: 44.2,
        classification: "mistake",
        phase: "opening",
        is_critical: true,
        depth: 18,
        nodes: 200000,
        alternatives_json: JSON.stringify({
          lines: [
            {
              multipv: 1,
              depth: 18,
              seldepth: 22,
              score_white: { kind: "cp", value: 30 },
              wdl_white: null,
              nodes: 200000,
              nps: 1000000,
              time_ms: 200,
              tbhits: 0,
              pv_uci: ["g1f3", "b8c6"],
            },
          ],
        }),
        tags_json: JSON.stringify([]),
        explanation_json: JSON.stringify({
          played: "2. Qh5",
          recommended: "2. Nf3",
          why_weaker: "Dropped 18.0 percentage points of winning chances.",
          opponent_line_san: "Nc6 g3 Nf6",
          missed_idea: "No clear tactical reason was detected.",
          position_change: "Black gains easy development with tempo.",
          lesson: "Avoid bringing the queen out early without concrete gain.",
          used_fallback: true,
          confirmed_tags: [],
          classification: "mistake",
        }),
      },
    ],
    motifs: [
      {
        id: 1,
        run_id: 11,
        ply: 3,
        tag: "king_safety",
        direction: "allowed",
        confidence: "possible",
        evidence_json: "{}",
      },
    ],
    notes: [],
    bookmarks: [],
    user_variations: [],
    journal_entries: [],
    linked_puzzles_count: 0,
    ...overrides,
  };
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
  vi.stubGlobal("URL", {
    createObjectURL: vi.fn(() => "blob:mock-url"),
    revokeObjectURL: vi.fn(),
  });
  engineListener = null;

  ipcMock.libraryQueryGames.mockResolvedValue({
    ok: true,
    data: {
      items: [
        {
          id: 7,
          uuid: "uuid-7",
          white: "Alice",
          black: "Bob",
          white_elo: 1500,
          black_elo: 1480,
          played_date: "2026-12-20",
          utc_time: null,
          result: "1-0",
          user_color: "white",
          platform: "lichess",
          time_control: "600+0",
          base_seconds: 600,
          increment_seconds: 0,
          eco: "C20",
          opening_name: "King's Pawn Game",
          ply_count: 3,
          analysis_status: "partial",
          current_run_id: 11,
          owner_accuracy: 82.4,
          owner_acpl: 28.5,
          white_accuracy: 82.4,
          black_accuracy: 79.1,
          blunder_count: 0,
          note_count: 0,
          has_bookmarks: false,
          version_group_id: null,
          is_primary: true,
          created_at: "2026-12-20T12:00:00Z",
          updated_at: "2026-12-20T12:05:00Z",
          deleted_at: null,
        },
      ],
      total: 1,
      page: 1,
      page_size: 100,
    },
  });
  ipcMock.libraryGameDetail.mockResolvedValue({
    ok: true,
    data: makeSampleGameDetail(),
  });
  ipcMock.statsSwingGraph.mockResolvedValue({
    ok: true,
    data: {
      game_id: 7,
      run_id: 11,
      run_status: "partial",
      is_partial: true,
      has_gaps: true,
      points: [
        {
          ply: 1,
          san: "e4",
          is_owner_move: true,
          win_chance_white: 51.8,
          before_cp_white: 25,
          before_mate_white: null,
          cp_white: 20,
          mate_white: null,
          classification: "best",
          swing_abs: 0.01,
          crossed_band: false,
          is_critical: false,
          marker: null,
        },
        {
          ply: 2,
          san: "e5",
          is_owner_move: false,
          win_chance_white: null,
          before_cp_white: null,
          before_mate_white: null,
          cp_white: null,
          mate_white: null,
          classification: null,
          swing_abs: null,
          crossed_band: false,
          is_critical: false,
          marker: null,
        },
        {
          ply: 3,
          san: "Qh5",
          is_owner_move: true,
          win_chance_white: 39.1,
          before_cp_white: 30,
          before_mate_white: null,
          cp_white: -120,
          mate_white: null,
          classification: "mistake",
          swing_abs: 0.18,
          crossed_band: false,
          is_critical: true,
          marker: "mistake",
        },
      ],
    },
  });
  ipcMock.statsMaterialChart.mockResolvedValue({
    ok: true,
    data: {
      game_id: 7,
      perspective: "white",
      points: [
        {
          ply: 1,
          san: "e4",
          material_white: 39,
          material_black: 39,
          balance: 0,
        },
      ],
    },
  });
  ipcMock.statsTimeTrouble.mockResolvedValue({
    ok: true,
    data: {
      has_clock_data: false,
      has_complete_analysis: false,
      is_daily_excluded: false,
      eligible_games: 0,
      eligible_game_ids: [],
      daily_excluded_games: 0,
      no_clock_games: 1,
      threshold_ms: null,
      inside: {
        all_own_clocked_moves: 0,
        scored_own_clocked_moves: 0,
        errors: 0,
        error_rate_all_own_moves_pct: null,
        error_rate_scored_moves_pct: null,
        accuracy: null,
      },
      outside: {
        all_own_clocked_moves: 0,
        scored_own_clocked_moves: 0,
        errors: 0,
        error_rate_all_own_moves_pct: null,
        error_rate_scored_moves_pct: null,
        accuracy: null,
      },
      very_fast_blunders: [],
      long_thinks: [],
      time_spent_ms_by_phase: { opening: 0, middlegame: 0, endgame: 0 },
      message: "No clock data for this game",
      mixed_runs_warning: null,
    },
  });
  ipcMock.repertoireList.mockResolvedValue({
    ok: true,
    data: [
      {
        id: 3,
        name: "White e4 Core",
        color: "white",
        created_at: "2026-01-01",
      },
    ],
  });
  ipcMock.repertoireCompareGame.mockResolvedValue({
    ok: true,
    data: {
      game_id: 7,
      repertoire_id: 3,
      owner_color: "white",
      matched_plies: 2,
      first_deviation_ply: 3,
      deviated_by: "owner",
      deviation_position_key: "pk2",
      deviation_fen: STARTING_FEN,
      played_uci: "d1h5",
      played_san: "Qh5",
      expected_preferred_moves: [
        {
          id: 99,
          repertoire_id: 3,
          position_key: "pk2",
          fen: STARTING_FEN,
          uci: "g1f3",
          san: "Nf3",
          is_preferred: true,
          note: "Main line",
        },
      ],
      expected_all_moves: [],
    },
  });
  ipcMock.tablebaseProbe.mockResolvedValue({
    ok: true,
    data: {
      status: "out_of_range",
      source: "engine_estimate",
      source_label: "Engine estimate",
      piece_count: 32,
      max_pieces: 5,
      reason: "Too many pieces.",
    },
  });
  ipcMock.tablebaseBestMoves.mockResolvedValue({
    ok: true,
    data: {
      status: "out_of_range",
      source: "engine_estimate",
      source_label: "Engine estimate",
      piece_count: 32,
      max_pieces: 5,
      reason: "Too many pieces.",
    },
  });
  ipcMock.listenEngineUpdate.mockImplementation(
    async (cb: (event: EngineUpdateEvent) => void) => {
      engineListener = cb;
      return () => {
        engineListener = null;
      };
    },
  );
  ipcMock.engineAnalyzePosition.mockResolvedValue({
    ok: true,
    data: {
      generation: 5,
      position_key: "pk-live",
      cache_key: "ck-live",
      engine_name: "Stockfish 19",
      engine_version: "19",
      engine_sha256: "abc",
      bestmove: "e7e5",
      ponder: null,
      lines: [
        {
          multipv: 1,
          depth: 16,
          seldepth: 20,
          score_white: { kind: "cp", value: 18 },
          wdl_white: null,
          nodes: 150000,
          nps: 950000,
          time_ms: 150,
          tbhits: 0,
          pv_uci: ["e7e5", "g1f3"],
        },
      ],
      terminal_score_white: null,
      depth: 16,
      seldepth: 20,
      nodes: 150000,
      nps: 950000,
      tbhits: 0,
      time_ms: 150,
      is_terminal: false,
      threads: 2,
      hash_mb: 128,
    },
  });
  ipcMock.engineCancel.mockResolvedValue({ ok: true, data: true });
  ipcMock.analysisEnqueue.mockResolvedValue({
    ok: true,
    data: { id: 55 },
  });
  ipcMock.analysisReclassifyRun.mockResolvedValue({
    ok: true,
    data: {
      run_id: 11,
      game_id: 7,
      classifier_version: 2,
      moves_reclassified: 2,
      white_accuracy: 83.0,
      black_accuracy: 91.2,
      white_acpl: 27.0,
      black_acpl: 12.1,
    },
  });
  ipcMock.pgnExportCollection.mockResolvedValue({
    ok: true,
    data: { pgn: "1. e4 e5 2. Qh5 1-0", game_count: 1, written_path: null },
  });
  pdfMock.renderGameReportPdf.mockResolvedValue(
    new Uint8Array([37, 80, 68, 70]),
  );
  ipcMock.notesSave.mockResolvedValue({
    ok: true,
    data: {
      id: 10,
      game_id: 7,
      ply: 0,
      fen: STARTING_FEN,
      body: "Remember knight development",
      created_at: "2026-12-28",
      updated_at: "2026-12-28",
    },
  });
  ipcMock.notesList.mockResolvedValue({
    ok: true,
    data: [
      {
        id: 10,
        game_id: 7,
        ply: 0,
        fen: STARTING_FEN,
        body: "Remember knight development",
        created_at: "2026-12-28",
        updated_at: "2026-12-28",
      },
    ],
  });
  ipcMock.notesDelete.mockResolvedValue({ ok: true, data: undefined });
  ipcMock.bookmarksSave.mockResolvedValue({
    ok: true,
    data: {
      id: 21,
      game_id: 7,
      ply: 1,
      fen: STARTING_FEN,
      title: "Key moment",
      created_at: "2026-12-28",
    },
  });
  ipcMock.bookmarksList.mockResolvedValue({
    ok: true,
    data: [
      {
        id: 21,
        game_id: 7,
        ply: 1,
        fen: STARTING_FEN,
        title: "Key moment",
        created_at: "2026-12-28",
      },
    ],
  });
  ipcMock.bookmarksDelete.mockResolvedValue({ ok: true, data: undefined });
  ipcMock.tagsSet.mockResolvedValue({
    ok: true,
    data: { game_id: 7, name: "mood", value: "sharp" },
  });
  ipcMock.tagsList.mockResolvedValue({
    ok: true,
    data: [
      { game_id: 7, name: "event", value: "club" },
      { game_id: 7, name: "mood", value: "sharp" },
    ],
  });
  ipcMock.tagsDelete.mockResolvedValue({ ok: true, data: undefined });
  ipcMock.variationsSave.mockResolvedValue({
    ok: true,
    data: {
      id: 77,
      game_id: 7,
      from_ply: 0,
      moves_uci: ["d2d4"],
      comment: "Try d4 instead",
      origin: "user",
      created_at: "2026-12-28",
    },
  });
  ipcMock.variationsList.mockResolvedValue({
    ok: true,
    data: [
      {
        id: 77,
        game_id: 7,
        from_ply: 0,
        moves_uci: ["d2d4"],
        comment: "Try d4 instead",
        origin: "user",
        created_at: "2026-12-28",
      },
    ],
  });
  ipcMock.variationsDelete.mockResolvedValue({ ok: true, data: undefined });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("ReviewScreen", () => {
  it("shows honest empty state with Library and Import navigation when no game is selected", async () => {
    const navEvents: unknown[] = [];
    const listener = (e: Event) => navEvents.push((e as CustomEvent).detail);
    window.addEventListener("chesslab:navigate", listener);

    render(<ReviewScreen />);
    expect(screen.getByRole("heading", { name: "Review" })).toBeTruthy();
    expect(screen.getByText("No game selected for review")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Open Library" }));
    fireEvent.click(screen.getByRole("button", { name: "Import PGN" }));

    window.removeEventListener("chesslab:navigate", listener);
    expect(navEvents).toEqual([{ screen: "library" }, { screen: "import" }]);
  });

  it("renders error state and retries when game detail fails to load", async () => {
    ipcMock.libraryGameDetail.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "NOT_FOUND",
        message: "Game 7 was not found.",
        detail: null,
        recovery: "Select another game.",
      },
    });

    render(<ReviewScreen gameId={7} />);
    expect(await screen.findByText("Game 7 was not found.")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText(/Alice \(1500\) vs Bob/)).toBeTruthy();
  });

  it("displays metadata, partial badge, class counts, gaps in SwingGraph, and foreign eval honesty", async () => {
    render(<ReviewScreen gameId={7} />);

    expect(await screen.findByText(/Alice \(1500\) vs Bob/)).toBeTruthy();
    expect(screen.getByTestId("review-partial-badge")).toBeTruthy();
    expect(screen.getByText(/82\.4%/)).toBeTruthy();
    expect(screen.getByText(/91\.2%/)).toBeTruthy();
    expect(
      screen.getByText(
        "ChessLab accuracy and classification are open methods and differ from Chess.com.",
      ),
    ).toBeTruthy();

    // Verify SwingGraph gap preservation (ply 2 is null).
    await waitFor(() => {
      expect(
        screen.getByTestId("swing-graph").getAttribute("data-gap-count"),
      ).toBe("1");
    });

    // Forced tag overrides ply 1's classification count badge to Forced.
    const countsRegion = screen.getByRole("region", {
      name: "white move classification counts",
    });
    expect(within(countsRegion).getByText("Forced")).toBeTruthy();
    expect(within(countsRegion).getByText("Mistake")).toBeTruthy();

    // Click ply 1 to inspect clock and foreign eval label.
    fireEvent.click(screen.getByRole("button", { name: /e4/ }));
    expect(
      screen.getByText(/Imported PGN eval \(not ChessLab\):/),
    ).toBeTruthy();
    expect(screen.getByText("9:55")).toBeTruthy();
  });

  it("supports isolated Engine line and User variation trees with Return to game and never mutates original game", async () => {
    render(<ReviewScreen gameId={7} initialPly={1} />);
    await screen.findByText(/Alice \(1500\) vs Bob/);

    expect(screen.getByTestId("active-tree-badge").textContent).toBe(
      "Original game (immutable)",
    );
    const returnBtn = screen.getByRole("button", {
      name: "Return to game",
    }) as HTMLButtonElement;
    expect(returnBtn.disabled).toBe(true);

    // Switch to Engine lines tab, check Engine estimate badge, click PV move.
    fireEvent.click(screen.getByRole("tab", { name: "Engine lines" }));
    expect(screen.getByTestId("review-tb-badge").textContent).toBe(
      "Engine estimate",
    );
    fireEvent.click(screen.getByRole("button", { name: "e5" }));
    expect(screen.getByTestId("active-tree-badge").textContent).toBe(
      "Engine line (temporary)",
    );
    expect(returnBtn.disabled).toBe(false);

    // Escape snaps cleanly back to original game.
    fireEvent.keyDown(window, { key: "Escape" });
    expect(screen.getByTestId("active-tree-badge").textContent).toBe(
      "Original game (immutable)",
    );

    // Playing on the board enters unsaved User variation without auto-saving.
    fireEvent.click(screen.getByRole("button", { name: "Mock Play d4" }));
    expect(screen.getByTestId("active-tree-badge").textContent).toBe(
      "User variation (unsaved)",
    );
    expect(ipcMock.variationsSave).not.toHaveBeenCalled();

    // Save explicitly.
    fireEvent.click(screen.getByRole("button", { name: "Save variation" }));
    await waitFor(() => {
      expect(ipcMock.variationsSave).toHaveBeenCalledWith(
        expect.objectContaining({
          game_id: 7,
          moves_uci: ["d2d4"],
          origin: "user",
        }),
      );
    });
    expect(await screen.findByText(/Variation saved separately/)).toBeTruthy();

    // Return to game still shows original move e4.
    fireEvent.click(screen.getByRole("button", { name: "Return to game" }));
    fireEvent.click(screen.getByRole("tab", { name: "Moves" }));
    expect(screen.getByRole("button", { name: /e4/ })).toBeTruthy();
  });

  it("renders 7-part Explanation with honest fallback and distinguishes possible motifs", async () => {
    render(<ReviewScreen gameId={7} initialPly={3} />);
    await screen.findByText(/Alice \(1500\) vs Bob/);

    fireEvent.click(screen.getByRole("tab", { name: "Explanation" }));
    expect(
      screen.getByText(
        "No clear tactical reason was detected. The engine prefers this line:",
      ),
    ).toBeTruthy();
    expect(screen.getByText("1. What you played")).toBeTruthy();
    expect(screen.getByText("2. Should have played")).toBeTruthy();
    expect(screen.getByText("3. Why yours was weaker")).toBeTruthy();
    expect(screen.getByText("4. Opponent line (SAN)")).toBeTruthy();
    expect(screen.getByText("5. Idea you missed")).toBeTruthy();
    expect(screen.getByText("6. Position change")).toBeTruthy();
    expect(screen.getByText("7. What to learn")).toBeTruthy();
    expect(screen.getByText(/king safety \(possible, allowed\)/)).toBeTruthy();
  });

  it("handles Notes, Tags, Time trouble honest empty state, and Repertoire comparison", async () => {
    render(<ReviewScreen gameId={7} />);
    await screen.findByText(/Alice \(1500\) vs Bob/);

    // Notes & Tags tab (no bookmarks section)
    fireEvent.click(screen.getByRole("tab", { name: "Notes & Tags" }));
    expect(
      screen.queryByRole("button", { name: "Bookmark position" }),
    ).toBeNull();
    const noteBox = screen.getByLabelText("Note body");
    // Ensure keyboard shortcuts do not fire while typing inside textarea.
    fireEvent.keyDown(noteBox, { key: "f" });
    expect(
      screen.getByTestId("mock-chess-board").getAttribute("data-orientation"),
    ).toBe("white");

    fireEvent.change(noteBox, {
      target: { value: "Remember knight development" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));
    expect(await screen.findByText("Remember knight development")).toBeTruthy();

    // Delete note uses inline confirmation.
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(ipcMock.notesDelete).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Confirm" }));
    await waitFor(() => {
      expect(ipcMock.notesDelete).toHaveBeenCalledWith(10);
    });

    // Time & Repertoire tab
    fireEvent.click(screen.getByRole("tab", { name: "Time & Repertoire" }));
    expect(screen.getByText("No clock data for this game")).toBeTruthy();
    expect(await screen.findByText(/owner deviated at/)).toBeTruthy();
    expect(screen.getByText("Nf3")).toBeTruthy();
  });

  it("triggers Re-analyse, Reclassify, Export PGN, Export PDF, and live engine stale-event guard", async () => {
    render(<ReviewScreen gameId={7} />);
    await screen.findByText(/Alice \(1500\) vs Bob/);

    fireEvent.click(screen.getByRole("button", { name: "Re-analyse" }));
    expect(await screen.findByText(/Queued game #7/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Reclassify" }));
    expect(await screen.findByText(/Reclassified 2 moves/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Export PDF" }));
    await waitFor(() => {
      expect(pdfMock.renderGameReportPdf).toHaveBeenCalled();
    });

    fireEvent.click(screen.getByRole("button", { name: "Export PGN" }));
    await waitFor(() => {
      expect(ipcMock.pgnExportCollection).toHaveBeenCalledWith({
        gameIds: [7],
        mode: "annotated",
      });
    });

    // Switch to Engine lines and verify Tablebase (exact) badge when Syzygy hits.
    ipcMock.tablebaseProbe.mockResolvedValueOnce({
      ok: true,
      data: {
        status: "found",
        source: "tablebase_exact",
        source_label: "Tablebase (exact)",
        piece_count: 4,
        material: "KR vs KP",
        wdl: "win",
        wdl_after_zeroing: "win",
        wdl_label: "Win",
        dtz: { plies: 8, rounded: false },
        wdl_only: false,
        fifty_move_ambiguous: false,
        halfmove_clock: 0,
        explanation: "Exact win.",
        note: null,
      },
    });
    fireEvent.keyDown(window, { key: "ArrowRight" });
    fireEvent.click(screen.getByRole("tab", { name: "Engine lines" }));
    await waitFor(() => {
      expect(screen.getByTestId("review-tb-badge").textContent).toBe(
        "Tablebase (exact)",
      );
    });

    // Turn on live engine via 'e' shortcut.
    fireEvent.keyDown(window, { key: "e" });
    await waitFor(() => {
      expect(ipcMock.engineAnalyzePosition).toHaveBeenCalled();
    });
    // Ensure stale listener events don't crash or inject bogus score.
    act(() => {
      engineListener?.({
        kind: "search_progress",
        generation: 9999,
        position_key: "wrong",
        depth: 50,
        seldepth: null,
        nodes: 1,
        nps: 1,
        time_ms: 1,
        lines: [],
      });
    });
  });

  it("auto-loads newest game when opened from sidebar and prefers lastReviewedGameId from localStorage", async () => {
    window.localStorage.clear();
    const listItems = [
      {
        id: 10,
        uuid: "u10",
        white: "NewestW",
        black: "NewestB",
        white_elo: null,
        black_elo: null,
        played_date: "2026-12-29",
        utc_time: null,
        result: "1-0",
        user_color: "white",
        platform: "chess.com",
        time_control: "600",
        base_seconds: 600,
        increment_seconds: 0,
        eco: "C25",
        opening_name: "Vienna Game",
        ply_count: 2,
        analysis_status: "complete",
        current_run_id: 11,
        owner_accuracy: 90.5,
        owner_acpl: 44.9,
        white_accuracy: 90.5,
        black_accuracy: 80.3,
        blunder_count: 0,
        note_count: 0,
        has_bookmarks: false,
        version_group_id: null,
        is_primary: true,
        created_at: "2026-12-29T10:00:00Z",
        updated_at: "2026-12-29T10:00:00Z",
        deleted_at: null,
      },
      {
        id: 7,
        uuid: "u7",
        white: "RememberedW",
        black: "RememberedB",
        white_elo: null,
        black_elo: null,
        played_date: "2026-12-28",
        utc_time: null,
        result: "0-1",
        user_color: "white",
        platform: "chess.com",
        time_control: "600",
        base_seconds: 600,
        increment_seconds: 0,
        eco: "C20",
        opening_name: "King's Pawn Game",
        ply_count: 2,
        analysis_status: "complete",
        current_run_id: 12,
        owner_accuracy: 75.4,
        owner_acpl: 102.5,
        white_accuracy: 75.4,
        black_accuracy: 86.1,
        blunder_count: 0,
        note_count: 0,
        has_bookmarks: false,
        version_group_id: null,
        is_primary: true,
        created_at: "2026-12-28T10:00:00Z",
        updated_at: "2026-12-28T10:00:00Z",
        deleted_at: null,
      },
    ];
    ipcMock.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: { items: listItems, total: 2, page: 1, page_size: 100 },
    });
    ipcMock.libraryGameDetail.mockImplementation(async (id: number) => ({
      ok: true,
      data: makeSampleGameDetail({
        id,
        white: id === 10 ? "NewestW" : "RememberedW",
        black: id === 10 ? "NewestB" : "RememberedB",
      }),
    }));

    // No localStorage entry -> auto-loads newest game (id 10).
    const first = render(<ReviewScreen />);
    await waitFor(() => {
      expect(ipcMock.libraryGameDetail).toHaveBeenCalledWith(10);
    });
    first.unmount();

    // Remembered game id 7 -> auto-loads game 7 instead of newest.
    ipcMock.libraryGameDetail.mockClear();
    window.localStorage.setItem("chesslab:lastReviewedGameId", "7");
    render(<ReviewScreen />);
    await waitFor(() => {
      expect(ipcMock.libraryGameDetail).toHaveBeenCalledWith(7);
    });
    window.localStorage.clear();
  });
});
