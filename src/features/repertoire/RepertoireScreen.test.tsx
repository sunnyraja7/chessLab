// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { Chess } from "chess.js";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  GameRepertoireComparison,
  Repertoire,
  RepertoireImportReportDto,
  RepertoireStats,
  RepertoireTreeNode,
} from "../../lib/ipc";
import type { BoardMoveEvent, ChessBoardProps } from "../board";

const ipcMock = vi.hoisted(() => ({
  repertoireList: vi.fn(),
  repertoireCreate: vi.fn(),
  repertoireRename: vi.fn(),
  repertoireDelete: vi.fn(),
  repertoireImportPgn: vi.fn(),
  repertoireTree: vi.fn(),
  repertoirePlayMove: vi.fn(),
  repertoireSetPreferred: vi.fn(),
  repertoireSetNote: vi.fn(),
  repertoireDeleteMove: vi.fn(),
  repertoireCompareGame: vi.fn(),
  repertoireStats: vi.fn(),
  libraryQueryGames: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    ...ipcMock,
  };
});

vi.mock("../board", () => ({
  STARTING_FEN: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
  ChessBoard(props: ChessBoardProps) {
    const play = (uci: string) => {
      if (!props.onMove || !props.fen) {
        return;
      }
      const chess = new Chess(props.fen);
      const from = uci.slice(0, 2);
      const to = uci.slice(2, 4);
      const moved = chess.move({ from, to });
      const evt: BoardMoveEvent = {
        from: from as BoardMoveEvent["from"],
        to: to as BoardMoveEvent["to"],
        uci,
        san: moved.san,
        fen: chess.fen(),
      };
      props.onMove(evt);
    };
    return (
      <div
        data-testid="mock-repertoire-board"
        data-fen={props.fen}
        data-orientation={props.orientation}
      >
        <button
          type="button"
          data-testid="board-play-e4"
          onClick={() => play("e2e4")}
        >
          Board e4
        </button>
      </div>
    );
  },
}));

import { RepertoireScreen } from "./RepertoireScreen";

const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const START_KEY = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
const AFTER_E4_FEN =
  "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const AFTER_E4_KEY = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -";

function makeRep(overrides: Partial<Repertoire> = {}): Repertoire {
  return {
    id: 1,
    name: "Main White",
    color: "white",
    created_at: "2026-12-01T00:00:00Z",
    ...overrides,
  };
}

function makeTree(): RepertoireTreeNode {
  return {
    position_key: START_KEY,
    fen: START_FEN,
    is_cycle: false,
    edges: [
      {
        mv: {
          id: 10,
          repertoire_id: 1,
          position_key: START_KEY,
          fen: START_FEN,
          uci: "e2e4",
          san: "e4",
          is_preferred: false,
          note: "Main choice",
        },
        child: {
          position_key: AFTER_E4_KEY,
          fen: AFTER_E4_FEN,
          is_cycle: false,
          edges: [],
        },
      },
    ],
  };
}

function makeStats(): RepertoireStats {
  return {
    repertoire_id: 1,
    name: "Main White",
    color: "white",
    total_games: 10,
    total_result_games: 9,
    avg_opening_accuracy: 84.5,
    opening_accuracy_games: 8,
    frequent_variations: [
      { position_key: AFTER_E4_KEY, uci: "c7c5", san: "c5", games: 6 },
    ],
    common_deviations: [
      {
        position_key: AFTER_E4_KEY,
        played_uci: "e7e6",
        played_san: "e6",
        deviated_by: "opponent",
        expected_preferred_san: ["c5"],
        games: 3,
      },
    ],
    lines: [
      {
        move_id: 10,
        position_key: START_KEY,
        fen: START_FEN,
        uci: "e2e4",
        san: "e4",
        is_preferred: true,
        note: "Main choice",
        games: 6,
        result_games: 6,
        wins: 2,
        draws: 0,
        losses: 4,
        unfinished: 0,
        win_pct: 33.3,
        draw_pct: 0.0,
        loss_pct: 66.7,
        score_pct: 33.3,
        avg_opening_accuracy: 78.2,
        opening_accuracy_games: 6,
        frequent_variations: [],
        common_deviations: [],
        is_weak_line: true,
      },
      {
        move_id: 11,
        position_key: START_KEY,
        fen: START_FEN,
        uci: "d2d4",
        san: "d4",
        is_preferred: false,
        note: null,
        games: 4,
        result_games: 4,
        wins: 0,
        draws: 0,
        losses: 4,
        unfinished: 0,
        win_pct: 0.0,
        draw_pct: 0.0,
        loss_pct: 100.0,
        score_pct: 0.0,
        avg_opening_accuracy: null,
        opening_accuracy_games: 0,
        frequent_variations: [],
        common_deviations: [],
        // Even if flagged true upstream, UI MUST NOT label <5 games as a weak line.
        is_weak_line: true,
      },
    ],
    weak_line_count: 1,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  ipcMock.libraryQueryGames.mockResolvedValue({
    ok: true,
    data: { items: [], total: 0, page: 1, page_size: 100 },
  });
});

afterEach(() => {
  cleanup();
});

describe("RepertoireScreen", () => {
  it("shows honest empty state and separates White/Black tabs", async () => {
    ipcMock.repertoireList.mockResolvedValue({ ok: true, data: [] });

    render(<RepertoireScreen />);

    expect(
      await screen.findByText("No white repertoire created yet"),
    ).toBeTruthy();
    expect(ipcMock.repertoireList).toHaveBeenCalledWith("white");

    fireEvent.click(screen.getByRole("tab", { name: "Black Repertoire" }));

    await waitFor(() => {
      expect(ipcMock.repertoireList).toHaveBeenCalledWith("black");
    });
    expect(
      await screen.findByText("No black repertoire created yet"),
    ).toBeTruthy();
  });

  it("creates, renames, and deletes a repertoire with explicit confirmation", async () => {
    const created = makeRep();
    ipcMock.repertoireList
      .mockResolvedValueOnce({ ok: true, data: [] })
      .mockResolvedValueOnce({ ok: true, data: [created] })
      .mockResolvedValueOnce({
        ok: true,
        data: [{ ...created, name: "Renamed White" }],
      })
      .mockResolvedValueOnce({ ok: true, data: [] });

    ipcMock.repertoireCreate.mockResolvedValue({ ok: true, data: created });
    ipcMock.repertoireRename.mockResolvedValue({ ok: true, data: undefined });
    ipcMock.repertoireDelete.mockResolvedValue({ ok: true, data: undefined });
    ipcMock.repertoireTree.mockResolvedValue({ ok: true, data: makeTree() });
    ipcMock.repertoireStats.mockResolvedValue({ ok: true, data: makeStats() });

    render(<RepertoireScreen />);
    expect(
      await screen.findByText("No white repertoire created yet"),
    ).toBeTruthy();

    fireEvent.change(
      screen.getByRole("textbox", { name: "New white repertoire name" }),
      { target: { value: "Main White" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "Create" }));

    await waitFor(() => {
      expect(ipcMock.repertoireCreate).toHaveBeenCalledWith(
        "Main White",
        "white",
      );
    });
    expect(await screen.findByText(/Selected:/)).toBeTruthy();

    // Rename
    fireEvent.click(screen.getByRole("button", { name: "Rename" }));
    fireEvent.change(
      screen.getByRole("textbox", { name: "Rename repertoire" }),
      {
        target: { value: "Renamed White" },
      },
    );
    fireEvent.click(screen.getByRole("button", { name: "Save name" }));
    await waitFor(() => {
      expect(ipcMock.repertoireRename).toHaveBeenCalledWith(1, "Renamed White");
    });

    // Delete requires confirmation
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    expect(ipcMock.repertoireDelete).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(ipcMock.repertoireDelete).not.toHaveBeenCalled();

    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    fireEvent.click(screen.getByRole("button", { name: "Confirm delete" }));
    await waitFor(() => {
      expect(ipcMock.repertoireDelete).toHaveBeenCalledWith(1);
    });
  });

  it("imports PGN variations, edits preferred/note/moves, enforces >=5 game weak-line threshold, and compares games", async () => {
    const rep = makeRep();
    const report: RepertoireImportReportDto = {
      games_found: 2,
      games_imported: 1,
      games_skipped: 1,
      moves_processed: 14,
      errors: [{ game_number: 2, reason: "Illegal move Qh5" }],
    };
    const comparison: GameRepertoireComparison = {
      game_id: 55,
      repertoire_id: 1,
      owner_color: "white",
      matched_plies: 3,
      first_deviation_ply: 4,
      deviated_by: "opponent",
      deviation_position_key: AFTER_E4_KEY,
      deviation_fen: AFTER_E4_FEN,
      played_uci: "e7e6",
      played_san: "e6",
      expected_preferred_moves: [
        {
          id: 21,
          repertoire_id: 1,
          position_key: AFTER_E4_KEY,
          fen: AFTER_E4_FEN,
          uci: "c7c5",
          san: "c5",
          is_preferred: true,
          note: null,
        },
      ],
      expected_all_moves: [],
    };

    ipcMock.repertoireList.mockResolvedValue({ ok: true, data: [rep] });
    ipcMock.repertoireTree.mockResolvedValue({ ok: true, data: makeTree() });
    ipcMock.repertoireStats.mockResolvedValue({ ok: true, data: makeStats() });
    ipcMock.repertoirePlayMove.mockResolvedValue({
      ok: true,
      data: {
        mv: {
          id: 10,
          repertoire_id: 1,
          position_key: START_KEY,
          fen: START_FEN,
          uci: "e2e4",
          san: "e4",
          is_preferred: false,
          note: "Main choice",
        },
        resulting_fen: AFTER_E4_FEN,
        resulting_position_key: AFTER_E4_KEY,
      },
    });
    ipcMock.repertoireSetPreferred.mockResolvedValue({
      ok: true,
      data: undefined,
    });
    ipcMock.repertoireSetNote.mockResolvedValue({
      ok: true,
      data: undefined,
    });
    ipcMock.repertoireDeleteMove.mockResolvedValue({
      ok: true,
      data: undefined,
    });
    ipcMock.repertoireImportPgn.mockResolvedValue({ ok: true, data: report });
    ipcMock.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: {
        items: [
          {
            id: 55,
            uuid: "u55",
            white: "Alice",
            black: "Bob",
            white_elo: 1600,
            black_elo: 1580,
            played_date: "2026-12-10",
            utc_time: null,
            result: "1-0",
            user_color: "white",
            platform: "local",
            time_control: "600+0",
            base_seconds: 600,
            increment_seconds: 0,
            eco: "B20",
            opening_name: "Sicilian",
            ply_count: 42,
            analysis_status: "complete",
            current_run_id: 1,
            owner_accuracy: 85,
            owner_acpl: 25,
            white_accuracy: 85,
            black_accuracy: 76,
            blunder_count: 1,
            note_count: 0,
            has_bookmarks: false,
            version_group_id: null,
            is_primary: true,
            created_at: "2026-12-10T00:00:00Z",
            updated_at: "2026-12-10T00:00:00Z",
            deleted_at: null,
          },
        ],
        total: 1,
        page: 1,
        page_size: 100,
      },
    });
    ipcMock.repertoireCompareGame.mockResolvedValue({
      ok: true,
      data: comparison,
    });

    const navSpy = vi.fn();
    window.addEventListener("chesslab:navigate", navSpy);

    render(<RepertoireScreen />);
    expect(await screen.findByText("Moves at This Position")).toBeTruthy();

    // Mark preferred & save note
    fireEvent.click(
      await screen.findByRole("button", { name: "Mark preferred" }),
    );
    await waitFor(() => {
      expect(ipcMock.repertoireSetPreferred).toHaveBeenCalledWith(10, true);
    });

    fireEvent.change(screen.getByRole("textbox", { name: "Note for e4" }), {
      target: { value: "Play boldly" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save note" }));
    await waitFor(() => {
      expect(ipcMock.repertoireSetNote).toHaveBeenCalledWith(10, "Play boldly");
    });

    // Play a move via board
    fireEvent.click(screen.getByTestId("board-play-e4"));
    await waitFor(() => {
      expect(ipcMock.repertoirePlayMove).toHaveBeenCalledWith({
        repertoire_id: 1,
        fen_before: START_FEN,
        move_str: "e2e4",
        is_preferred: false,
        note: null,
      });
    });

    // Go back & confirm move deletion
    fireEvent.click(screen.getByRole("button", { name: "Back" }));
    fireEvent.click(screen.getByRole("button", { name: "Remove move" }));
    expect(ipcMock.repertoireDeleteMove).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: "Confirm remove" }));
    await waitFor(() => {
      expect(ipcMock.repertoireDeleteMove).toHaveBeenCalledWith(10);
    });

    // Import PGN tab
    fireEvent.click(screen.getByRole("tab", { name: "Import PGN" }));
    fireEvent.change(
      screen.getByRole("textbox", { name: "Repertoire PGN text" }),
      { target: { value: "1. e4 c5 2. Nf3 *" } },
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Import PGN into repertoire" }),
    );
    await waitFor(() => {
      expect(ipcMock.repertoireImportPgn).toHaveBeenCalled();
    });
    expect(await screen.findByText(/Illegal move Qh5/)).toBeTruthy();

    // Line Stats tab — verify >=5 games weak-line honesty!
    fireEvent.click(screen.getByRole("tab", { name: "Line Stats" }));
    expect(await screen.findByText("Weak line")).toBeTruthy();
    expect(screen.getByText("Too little data (<5 games)")).toBeTruthy();
    // Only ONE line has >=5 games; d4 (4 games) must NOT produce a second Weak line badge.
    expect(screen.getAllByText("Weak line")).toHaveLength(1);
    expect(screen.getAllByText("—").length).toBeGreaterThanOrEqual(1);

    // Compare Game tab
    fireEvent.click(screen.getByRole("tab", { name: "Compare Game" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "Compare game" }),
    );
    await waitFor(() => {
      expect(ipcMock.repertoireCompareGame).toHaveBeenCalledWith(55, 1);
    });
    expect(await screen.findByText("Ply 4")).toBeTruthy();
    expect(screen.getByText("Opponent left book")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Open Game #55 in Review" }),
    );
    const navEvent = navSpy.mock.calls[0]?.[0] as CustomEvent | undefined;
    expect(navEvent?.detail).toEqual({
      screen: "review",
      gameId: 55,
      ply: 4,
    });

    window.removeEventListener("chesslab:navigate", navSpy);
  });
});
