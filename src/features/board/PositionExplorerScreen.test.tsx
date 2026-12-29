// SPDX-License-Identifier: GPL-3.0-or-later

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { EngineUpdateEvent } from "../../lib/ipc";
import { STARTING_FEN } from "./ChessBoard";
import { PositionExplorerScreen } from "./PositionExplorerScreen";

const ipcMock = vi.hoisted(() => ({
  explorerValidateFen: vi.fn(),
  explorerOpeningLookup: vi.fn(),
  explorerMaterialPhase: vi.fn(),
  tablebaseProbe: vi.fn(),
  tablebaseBestMoves: vi.fn(),
  engineAnalyzePosition: vi.fn(),
  engineCancel: vi.fn(),
  listenEngineUpdate: vi.fn(),
  bookmarksSave: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    explorerValidateFen: ipcMock.explorerValidateFen,
    explorerOpeningLookup: ipcMock.explorerOpeningLookup,
    explorerMaterialPhase: ipcMock.explorerMaterialPhase,
    tablebaseProbe: ipcMock.tablebaseProbe,
    tablebaseBestMoves: ipcMock.tablebaseBestMoves,
    engineAnalyzePosition: ipcMock.engineAnalyzePosition,
    engineCancel: ipcMock.engineCancel,
    listenEngineUpdate: ipcMock.listenEngineUpdate,
    bookmarksSave: ipcMock.bookmarksSave,
  };
});

class MockResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

let engineListener: ((event: EngineUpdateEvent) => void) | null = null;

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
  engineListener = null;

  ipcMock.explorerValidateFen.mockResolvedValue({
    ok: true,
    data: {
      valid: true,
      status: {
        fen: STARTING_FEN,
        position_key: "startpos",
        side_to_move: "white",
        in_check: false,
        checkers: [],
        is_checkmate: false,
        is_stalemate: false,
        is_insufficient_material: false,
        halfmoves: 0,
        fullmoves: 1,
        legal_move_count: 20,
        repetition_count: 1,
        is_threefold_claimable: false,
        is_fivefold_draw: false,
        is_fifty_move_claimable: false,
        is_seventy_five_move_draw: false,
        outcome: { kind: "ongoing" },
        claimable_draws: [],
      },
      error: null,
    },
  });
  ipcMock.explorerOpeningLookup.mockResolvedValue({
    ok: true,
    data: {
      eco: "C60",
      name: "Ruy Lopez",
      ply: 5,
      position_key: "ruy",
    },
  });
  ipcMock.explorerMaterialPhase.mockResolvedValue({
    ok: true,
    data: {
      material_white: 39,
      material_black: 39,
      material_balance_white: 0,
      phase_points: 24,
      max_phase_points: 24,
      opening_match: null,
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
      reason: "More than 5 pieces remain on the board.",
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
      reason: "More than 5 pieces remain on the board.",
    },
  });
  ipcMock.engineAnalyzePosition.mockResolvedValue({
    ok: true,
    data: {
      generation: 10,
      position_key: "pos-10",
      cache_key: "cache-10",
      engine_name: "Stockfish 19",
      engine_version: "19",
      engine_sha256: "abc",
      bestmove: "e2e4",
      ponder: "e7e5",
      lines: [
        {
          multipv: 1,
          depth: 18,
          seldepth: 24,
          score_white: { kind: "cp", value: 32 },
          wdl_white: null,
          nodes: 250000,
          nps: 1200000,
          time_ms: 210,
          tbhits: 0,
          pv_uci: ["e2e4", "e7e5", "g1f3"],
        },
      ],
      terminal_score_white: null,
      depth: 18,
      seldepth: 24,
      nodes: 250000,
      nps: 1200000,
      tbhits: 0,
      time_ms: 210,
      is_terminal: false,
      threads: 2,
      hash_mb: 128,
    },
  });
  ipcMock.engineCancel.mockResolvedValue({ ok: true, data: true });
  ipcMock.listenEngineUpdate.mockImplementation(
    async (cb: (event: EngineUpdateEvent) => void) => {
      engineListener = cb;
      return () => {
        engineListener = null;
      };
    },
  );
  ipcMock.bookmarksSave.mockResolvedValue({
    ok: true,
    data: {
      id: 42,
      game_id: null,
      ply: null,
      fen: STARTING_FEN,
      title: "Opening tabiya",
      created_at: "2026-12-28T00:00:00Z",
    },
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

describe("PositionExplorerScreen", () => {
  it("renders heading, opening match, material phase, and Engine estimate badge", async () => {
    render(<PositionExplorerScreen />);

    expect(
      screen.getByRole("heading", { name: "Position Explorer" }),
    ).toBeTruthy();
    expect(await screen.findByText(/C60 — Ruy Lopez/)).toBeTruthy();
    expect(screen.getByText(/White 39 · Black 39 \(balance 0\)/)).toBeTruthy();
    expect(screen.getByText(/24 \/ 24 non-pawn points/)).toBeTruthy();
    expect(screen.getByTestId("explorer-source-badge").textContent).toBe(
      "Engine estimate",
    );
    expect(screen.getByTestId("explorer-tb-badge").textContent).toBe(
      "Engine estimate",
    );
  });

  it("validates FEN via backend and displays rejection error for illegal positions", async () => {
    ipcMock.explorerValidateFen.mockResolvedValueOnce({
      ok: true,
      data: {
        valid: false,
        status: null,
        error: "Expected exactly one White king.",
      },
    });

    render(<PositionExplorerScreen />);
    const input = screen.getByLabelText("FEN") as HTMLInputElement;
    fireEvent.change(input, { target: { value: "8/8/8/8/8/8/8/8 w - - 0 1" } });
    fireEvent.click(screen.getByRole("button", { name: "Load FEN" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(screen.getByText("Expected exactly one White king.")).toBeTruthy();
  });

  it("falls back to client-side syntax validation when IPC is unavailable", async () => {
    ipcMock.explorerValidateFen.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "IPC_UNAVAILABLE",
        message: "Backend unavailable",
        detail: null,
        recovery: "Open desktop app",
      },
    });

    render(<PositionExplorerScreen />);
    const input = screen.getByLabelText("FEN");
    fireEvent.change(input, { target: { value: "not-a-valid-fen" } });
    fireEvent.click(screen.getByRole("button", { name: "Load FEN" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
  });

  it("toggles PositionSetup editor on and off", async () => {
    render(<PositionExplorerScreen />);
    expect(screen.queryByTestId("position-setup")).toBeNull();

    fireEvent.click(screen.getByRole("button", { name: "Position setup" }));
    expect(screen.getByTestId("position-setup")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Hide board setup" }));
    expect(screen.queryByTestId("position-setup")).toBeNull();
  });

  it("displays Tablebase (exact) badge, cursed win/50-move warning, and clickable best moves", async () => {
    const tbFen = "8/8/8/8/8/5k2/4p3/4K3 w - - 98 60";
    ipcMock.tablebaseProbe.mockResolvedValue({
      ok: true,
      data: {
        status: "found",
        source: "tablebase_exact",
        source_label: "Tablebase (exact)",
        piece_count: 3,
        material: "KP vs K",
        wdl: "cursed_win",
        wdl_after_zeroing: "win",
        wdl_label: "Cursed win",
        dtz: { plies: 12, rounded: true },
        wdl_only: false,
        fifty_move_ambiguous: true,
        halfmove_clock: 98,
        explanation: "Winning position drawn under the 50-move rule.",
        note: null,
      },
    });
    ipcMock.tablebaseBestMoves.mockResolvedValue({
      ok: true,
      data: {
        status: "found",
        source: "tablebase_exact",
        source_label: "Tablebase (exact)",
        moves: [
          {
            uci: "e1d2",
            san: "Kd2",
            wdl: "draw",
            wdl_label: "Draw",
            dtz: { plies: 0, rounded: false },
            zeroing: false,
            immediate_mate: false,
            explanation: "Draws immediately",
          },
        ],
      },
    });

    render(<PositionExplorerScreen initialFen={tbFen} />);

    await waitFor(() => {
      expect(screen.getByTestId("explorer-source-badge").textContent).toBe(
        "Tablebase (exact)",
      );
    });
    expect(screen.getByTestId("explorer-tb-badge").textContent).toBe(
      "Tablebase (exact)",
    );
    expect(screen.getByText(/Cursed win \(50-move draw\)/)).toBeTruthy();
    expect(
      screen.getByText(/50-move boundary is ambiguous due to DTZ rounding/),
    ).toBeTruthy();
    expect(screen.getByRole("button", { name: /Kd2/ })).toBeTruthy();
  });

  it("toggles live engine, plays PV moves, ignores stale generation events, and skips shortcuts inside inputs", async () => {
    render(<PositionExplorerScreen />);
    await waitFor(() => {
      expect(ipcMock.listenEngineUpdate).toHaveBeenCalled();
    });

    // Pressing 'e' inside FEN input must NOT toggle engine.
    const fenInput = screen.getByLabelText("FEN");
    fireEvent.keyDown(fenInput, { key: "e" });
    expect(ipcMock.engineAnalyzePosition).not.toHaveBeenCalled();

    // Pressing 'e' globally starts live engine.
    fireEvent.keyDown(window, { key: "e" });
    expect(await screen.findByText(/#1 \+0\.3/)).toBeTruthy();
    expect(ipcMock.engineAnalyzePosition).toHaveBeenCalledTimes(1);

    // Stale generation update is ignored.
    act(() => {
      engineListener?.({
        kind: "search_progress",
        generation: 999,
        position_key: "stale",
        depth: 40,
        seldepth: 50,
        nodes: 9999999,
        nps: 5000000,
        time_ms: 1000,
        lines: [
          {
            multipv: 1,
            depth: 40,
            seldepth: 50,
            score_white: { kind: "cp", value: 900 },
            wdl_white: null,
            nodes: 9999999,
            nps: 5000000,
            time_ms: 1000,
            tbhits: 0,
            pv_uci: ["a2a4"],
          },
        ],
      });
    });
    expect(screen.queryByText(/#1 \+9\.0/)).toBeNull();

    // Clicking "Play e4" advances sandbox ply to 1.
    fireEvent.click(screen.getByRole("button", { name: "Play e4" }));
    expect(screen.getByText(/Ply 1\/1/)).toBeTruthy();

    // ArrowLeft steps back to ply 0, ArrowRight forward to ply 1.
    fireEvent.keyDown(window, { key: "ArrowLeft" });
    expect(screen.getByText(/Ply 0\/1/)).toBeTruthy();
    fireEvent.keyDown(window, { key: "ArrowRight" });
    expect(screen.getByText(/Ply 1\/1/)).toBeTruthy();

    // Stopping engine cancels active generation.
    fireEvent.click(screen.getByRole("button", { name: "Stop engine" }));
    expect(ipcMock.engineCancel).toHaveBeenCalled();
  });

  it("saves a bookmark for the current position and listens to chesslab:navigate events", async () => {
    render(<PositionExplorerScreen />);
    const titleInput = screen.getByLabelText("Bookmark title");
    fireEvent.change(titleInput, { target: { value: "Opening tabiya" } });
    fireEvent.click(screen.getByRole("button", { name: "Save bookmark" }));

    expect(
      await screen.findByText('Bookmarked "Opening tabiya".'),
    ).toBeTruthy();
    expect(ipcMock.bookmarksSave).toHaveBeenCalledWith({
      id: null,
      game_id: null,
      ply: null,
      fen: STARTING_FEN,
      title: "Opening tabiya",
    });

    const targetFen =
      "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq e6 0 2";
    act(() => {
      window.dispatchEvent(
        new CustomEvent("chesslab:navigate", {
          detail: { screen: "position-explorer", fen: targetFen },
        }),
      );
    });
    expect(
      await screen.findByText("Loaded position from navigation link."),
    ).toBeTruthy();
  });
});
