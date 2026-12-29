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
  AttemptResult,
  PuzzleRecord,
  PuzzleStats,
  QueuedPuzzle,
} from "../../lib/ipc";
import type { BoardMoveEvent, ChessBoardProps } from "../board";

const ipcMock = vi.hoisted(() => ({
  puzzlesDailyQueue: vi.fn(),
  puzzlesList: vi.fn(),
  puzzlesStats: vi.fn(),
  puzzlesRecordAttempt: vi.fn(),
  identitiesRematch: vi.fn(),
}));

const soundsMock = vi.hoisted(() => ({
  playSound: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    puzzlesDailyQueue: ipcMock.puzzlesDailyQueue,
    puzzlesList: ipcMock.puzzlesList,
    puzzlesStats: ipcMock.puzzlesStats,
    puzzlesRecordAttempt: ipcMock.puzzlesRecordAttempt,
    identitiesRematch: ipcMock.identitiesRematch,
  };
});

vi.mock("../../lib/sounds", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/sounds")>();
  return {
    ...actual,
    playSound: soundsMock.playSound,
  };
});

vi.mock("../board/PositionExplorerScreen", () => ({
  PositionExplorerScreen(props: { initialFen?: string | null }) {
    return (
      <div
        data-testid="mock-position-explorer"
        data-initial-fen={props.initialFen ?? ""}
      >
        Free board explorer
      </div>
    );
  },
}));

// Helper to emit moves on the mocked ChessBoard using chess.js for valid SAN/FEN.
let latestBoardProps: ChessBoardProps | null = null;

vi.mock("../board", () => ({
  STARTING_FEN: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
  ChessBoard(props: ChessBoardProps) {
    latestBoardProps = props;
    const playUci = (uci: string) => {
      if (props.readOnly || !props.onMove || !props.fen) {
        return;
      }
      const chess = new Chess(props.fen);
      const from = uci.slice(0, 2);
      const to = uci.slice(2, 4);
      const promotion =
        uci.length >= 5
          ? (uci.slice(4, 5) as "q" | "r" | "b" | "n")
          : undefined;
      const moved = chess.move({ from, to, promotion });
      const evt: BoardMoveEvent = {
        from: from as BoardMoveEvent["from"],
        to: to as BoardMoveEvent["to"],
        promotion,
        uci,
        san: moved.san,
        fen: chess.fen(),
      };
      props.onMove(evt);
    };
    return (
      <div
        data-testid="mock-chessboard"
        data-fen={props.fen}
        data-orientation={props.orientation}
        data-readonly={props.readOnly ? "true" : "false"}
      >
        <button
          type="button"
          data-testid="play-move-e2e4"
          onClick={() => playUci("e2e4")}
        >
          Play e4
        </button>
        <button
          type="button"
          data-testid="play-move-d2d4"
          onClick={() => playUci("d2d4")}
        >
          Play d4
        </button>
        <button
          type="button"
          data-testid="play-move-g1f3"
          onClick={() => playUci("g1f3")}
        >
          Play Nf3
        </button>
        <button
          type="button"
          data-testid="play-move-a2a3"
          onClick={() => playUci("a2a3")}
        >
          Play a3
        </button>
      </div>
    );
  },
}));

import { TrainingScreen } from "./TrainingScreen";

const START_FEN = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const OTHER_FEN =
  "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";

function makeMultiMovePuzzle(
  overrides: Partial<PuzzleRecord> = {},
): PuzzleRecord {
  return {
    id: 42,
    fen: START_FEN,
    side: "white",
    // Solver plays e2e4 (or accepted d2d4), opponent replies e7e5, solver plays g1f3
    solution_json: JSON.stringify({ moves_uci: ["e2e4", "e7e5", "g1f3"] }),
    accepted_json: JSON.stringify({
      root_uci: ["e2e4", "d2d4"],
      by_ply: [["e2e4", "d2d4"], ["g1f3"]],
    }),
    explanation_json: JSON.stringify({
      played: "You played a3.",
      recommended: "Best move was e4.",
      why_weaker: "Expected score dropped by 0.14.",
      opponent_line_san: "1... e5 2. Nf3",
      missed_idea: "Central control.",
      position_change: "White loses initiative.",
      lesson: "Fight for the center early.",
      used_fallback: false,
      confirmed_tags: ["opening_principle"],
      classification: "mistake",
    }),
    themes: "opening,central_control",
    difficulty: 3,
    source_game_id: 7,
    source_ply: 11,
    status: "active",
    sm2: {
      ease: 2.5,
      interval_days: 0,
      repetitions: 0,
      lapses: 1,
      due_date: "2026-12-20",
    },
    created_at: "2026-12-01T10:00:00Z",
    ...overrides,
  };
}

function makeStats(overrides: Partial<PuzzleStats> = {}): PuzzleStats {
  return {
    active_puzzles: 1,
    suspended_puzzles: 0,
    first_tries: 0,
    first_try_clean_solves: 0,
    success_rate_pct: null,
    total_attempts: 0,
    ...overrides,
  };
}

function makeAttemptResult(
  overrides: Partial<AttemptResult> = {},
): AttemptResult {
  return {
    attempt_id: 99,
    puzzle_id: 42,
    outcome: "clean_success",
    next_state: {
      ease: 2.55,
      interval_days: 1,
      repetitions: 1,
      lapses: 1,
      due_date: "2026-12-30",
    },
    repeat_this_session: false,
    attempted_at: "2026-12-29T08:00:00Z",
    ...overrides,
  };
}

beforeEach(() => {
  latestBoardProps = null;
  vi.clearAllMocks();
});

afterEach(() => {
  cleanup();
});

describe("TrainingScreen", () => {
  it("shows honest empty state, disabled Practise now (0 due), collapsible Details, and dash success rate when zero puzzles exist", async () => {
    ipcMock.puzzlesDailyQueue.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesStats.mockResolvedValue({
      ok: true,
      data: makeStats({ active_puzzles: 0, total_attempts: 0 }),
    });

    render(<TrainingScreen />);

    expect(await screen.findByText("No puzzles generated yet")).toBeTruthy();
    const practiseBtn = screen.getByRole("button", {
      name: "Practise now (0 due)",
    }) as HTMLButtonElement;
    expect(practiseBtn.disabled).toBe(true);
    expect(
      screen.getByText(/Solve tactics taken directly from your own/i),
    ).toBeTruthy();

    // Details section starts collapsed
    const detailsEl = screen.getByTestId(
      "training-details",
    ) as HTMLDetailsElement;
    expect(detailsEl.open).toBe(false);
    expect(screen.getByText(/loss ≥ 0\.10/i)).toBeTruthy();
    expect(screen.getByText(/4× search nodes/i)).toBeTruthy();
    expect(screen.getByText("No attempts yet")).toBeTruthy();
    expect(screen.getAllByText("—").length).toBeGreaterThanOrEqual(1);
  });

  it("shows error state when IPC fails and retries successfully", async () => {
    ipcMock.puzzlesDailyQueue.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "INTERNAL",
        message: "Database busy",
        detail: null,
        recovery: "Try again.",
      },
    });
    ipcMock.puzzlesList.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "INTERNAL",
        message: "Database busy",
        detail: null,
        recovery: "Try again.",
      },
    });
    ipcMock.puzzlesStats.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "INTERNAL",
        message: "Database busy",
        detail: null,
        recovery: "Try again.",
      },
    });

    render(<TrainingScreen />);
    expect(
      await screen.findByText("Could not load training puzzles"),
    ).toBeTruthy();

    ipcMock.puzzlesDailyQueue.mockResolvedValueOnce({ ok: true, data: [] });
    ipcMock.puzzlesList.mockResolvedValueOnce({ ok: true, data: [] });
    ipcMock.puzzlesStats.mockResolvedValueOnce({
      ok: true,
      data: makeStats({ active_puzzles: 0 }),
    });
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("No puzzles generated yet")).toBeTruthy();
  });

  it("runs Create puzzles from my games via identitiesRematch and refreshes queue and stats", async () => {
    const newPuzzle = makeMultiMovePuzzle({ id: 101 });
    ipcMock.puzzlesDailyQueue
      .mockResolvedValueOnce({ ok: true, data: [] })
      .mockResolvedValueOnce({
        ok: true,
        data: [{ bucket: "new", puzzle: newPuzzle }],
      });
    ipcMock.puzzlesList
      .mockResolvedValueOnce({ ok: true, data: [] })
      .mockResolvedValueOnce({ ok: true, data: [newPuzzle] });
    ipcMock.puzzlesStats
      .mockResolvedValueOnce({
        ok: true,
        data: makeStats({ active_puzzles: 0 }),
      })
      .mockResolvedValueOnce({
        ok: true,
        data: makeStats({ active_puzzles: 1 }),
      });
    ipcMock.identitiesRematch.mockResolvedValueOnce({
      ok: true,
      data: {
        games_checked: 5,
        games_updated: 2,
        puzzles_created: 3,
        openings_backfilled: 1,
      },
    });

    render(<TrainingScreen />);
    const createBtn = await screen.findByRole("button", {
      name: "Create puzzles from my games",
    });
    fireEvent.click(createBtn);

    await waitFor(() => {
      expect(ipcMock.identitiesRematch).toHaveBeenCalledTimes(1);
    });
    expect(
      await screen.findByText(
        /Created 3 new puzzles from your analysed games \(5 games checked\)\./i,
      ),
    ).toBeTruthy();
    expect(
      await screen.findByRole("button", { name: "Practise now (1 due)" }),
    ).toBeTruthy();
  });

  it("plays multi-move clean solve with opponent auto-reply, plays sounds, records clean attempt, and navigates to source game", async () => {
    const puzzle = makeMultiMovePuzzle();
    const queue: QueuedPuzzle[] = [
      { bucket: "overdue", puzzle },
      {
        bucket: "new",
        puzzle: makeMultiMovePuzzle({
          id: 43,
          sm2: {
            ease: 2.5,
            interval_days: 0,
            repetitions: 0,
            lapses: 0,
            due_date: null,
          },
        }),
      },
    ];
    ipcMock.puzzlesDailyQueue.mockResolvedValue({ ok: true, data: queue });
    ipcMock.puzzlesList.mockResolvedValue({
      ok: true,
      data: queue.map((q) => q.puzzle),
    });
    ipcMock.puzzlesStats.mockResolvedValue({ ok: true, data: makeStats() });
    ipcMock.puzzlesRecordAttempt.mockResolvedValue({
      ok: true,
      data: makeAttemptResult(),
    });

    const navSpy = vi.fn();
    window.addEventListener("chesslab:navigate", navSpy);

    render(<TrainingScreen />);

    const practiseBtn = await screen.findByRole("button", {
      name: "Practise now (2 due)",
    });
    fireEvent.click(practiseBtn);

    expect(await screen.findByText("Puzzle #42")).toBeTruthy();
    expect(screen.getByText(/Overdue 1 · Due 0 · New 1/)).toBeTruthy();
    expect(screen.getByText("3 / 5")).toBeTruthy();
    expect(screen.getByText("2026-12-20")).toBeTruthy();
    expect(screen.getByText("2.50")).toBeTruthy();

    // Solver plays accepted move e2e4 -> auto-reply e7e5 arrives after short timer
    fireEvent.click(screen.getByTestId("play-move-e2e4"));
    expect(soundsMock.playSound).toHaveBeenCalledWith("move");
    await waitFor(
      () => {
        expect(screen.getByText(/Opponent played e5/i)).toBeTruthy();
      },
      { timeout: 1000 },
    );

    // Solver plays second move g1f3 to finish line cleanly
    fireEvent.click(screen.getByTestId("play-move-g1f3"));

    await waitFor(() => {
      expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledTimes(1);
    });
    expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledWith(
      expect.objectContaining({
        puzzle_id: 42,
        solved: true,
        used_hint: false,
        showed_solution: false,
      }),
    );
    expect(soundsMock.playSound).toHaveBeenCalledWith("puzzle_correct");

    expect(await screen.findByText(/Clean solve!/i)).toBeTruthy();
    expect(screen.getByText("2026-12-30")).toBeTruthy();
    expect(screen.getByText("2.55")).toBeTruthy();
    expect(screen.getByText("Fight for the center early.")).toBeTruthy();

    // Source game link emits chesslab:navigate
    fireEvent.click(
      screen.getByRole("button", {
        name: /Open Game #7 \(ply 11\) in Review/i,
      }),
    );
    expect(navSpy).toHaveBeenCalledTimes(1);
    const navEvent = navSpy.mock.calls[0]?.[0] as CustomEvent | undefined;
    expect(navEvent?.detail).toEqual({
      screen: "review",
      gameId: 7,
      ply: 11,
    });

    window.removeEventListener("chesslab:navigate", navSpy);
  });

  it("records wrong first move as fail immediately, plays puzzle_wrong sound, and avoids double-recording", async () => {
    const puzzle = makeMultiMovePuzzle({
      solution_json: JSON.stringify({ moves_uci: ["e2e4"] }),
      accepted_json: JSON.stringify({
        root_uci: ["e2e4"],
        by_ply: [["e2e4"]],
      }),
    });
    ipcMock.puzzlesDailyQueue.mockResolvedValue({
      ok: true,
      data: [{ bucket: "due", puzzle }],
    });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [puzzle] });
    ipcMock.puzzlesStats.mockResolvedValue({ ok: true, data: makeStats() });
    ipcMock.puzzlesRecordAttempt.mockResolvedValue({
      ok: true,
      data: makeAttemptResult({
        outcome: "fail",
        repeat_this_session: true,
        next_state: {
          ease: 2.3,
          interval_days: 0,
          repetitions: 0,
          lapses: 2,
          due_date: "2026-12-30",
        },
      }),
    });

    render(<TrainingScreen />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Practise now (1 due)" }),
    );
    expect(await screen.findByText("Puzzle #42")).toBeTruthy();

    fireEvent.click(screen.getByTestId("play-move-a2a3"));

    await waitFor(() => {
      expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledTimes(1);
    });
    expect(soundsMock.playSound).toHaveBeenCalledWith("puzzle_wrong");
    expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledWith(
      expect.objectContaining({
        puzzle_id: 42,
        solved: false,
        used_hint: false,
        showed_solution: false,
      }),
    );
    expect(
      await screen.findByText(/Scheduled to repeat this session/i),
    ).toBeTruthy();

    // Playing the right move afterwards completes the line without double-recording.
    fireEvent.click(screen.getByTestId("play-move-e2e4"));
    expect(await screen.findByText(/counts as a fail/i)).toBeTruthy();
    expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledTimes(1);
  });

  it("marks used_hint true when Hint is clicked before solving", async () => {
    const puzzle = makeMultiMovePuzzle({
      solution_json: JSON.stringify({ moves_uci: ["e2e4"] }),
      accepted_json: JSON.stringify({
        root_uci: ["e2e4"],
        by_ply: [["e2e4"]],
      }),
    });
    ipcMock.puzzlesDailyQueue.mockResolvedValue({
      ok: true,
      data: [{ bucket: "new", puzzle }],
    });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [puzzle] });
    ipcMock.puzzlesStats.mockResolvedValue({ ok: true, data: makeStats() });
    ipcMock.puzzlesRecordAttempt.mockResolvedValue({
      ok: true,
      data: makeAttemptResult({ outcome: "hint_success" }),
    });

    render(<TrainingScreen />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Practise now (1 due)" }),
    );
    expect(await screen.findByText("Puzzle #42")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Hint" }));
    expect(await screen.findByText(/Hint used:/i)).toBeTruthy();
    expect(latestBoardProps?.autoShapes?.length).toBe(1);

    fireEvent.click(screen.getByTestId("play-move-e2e4"));

    await waitFor(() => {
      expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledTimes(1);
    });
    expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledWith(
      expect.objectContaining({
        puzzle_id: 42,
        solved: true,
        used_hint: true,
        showed_solution: false,
      }),
    );
    expect(await screen.findByText(/Success with hint/i)).toBeTruthy();
  });

  it("treats Show solution as a fail and displays the full solution line", async () => {
    const puzzle = makeMultiMovePuzzle();
    ipcMock.puzzlesDailyQueue.mockResolvedValue({
      ok: true,
      data: [{ bucket: "due", puzzle }],
    });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [puzzle] });
    ipcMock.puzzlesStats.mockResolvedValue({
      ok: true,
      data: makeStats({
        first_tries: 4,
        first_try_clean_solves: 3,
        success_rate_pct: 75.0,
        total_attempts: 5,
      }),
    });
    ipcMock.puzzlesRecordAttempt.mockResolvedValue({
      ok: true,
      data: makeAttemptResult({
        outcome: "fail",
        repeat_this_session: true,
      }),
    });

    render(<TrainingScreen />);
    fireEvent.click(
      await screen.findByRole("button", { name: "Practise now (1 due)" }),
    );
    expect(await screen.findByText("Puzzle #42")).toBeTruthy();
    expect(screen.getAllByText("75.0%").length).toBeGreaterThanOrEqual(1);

    fireEvent.click(screen.getByRole("button", { name: "Show solution" }));

    await waitFor(() => {
      expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledTimes(1);
    });
    expect(ipcMock.puzzlesRecordAttempt).toHaveBeenCalledWith(
      expect.objectContaining({
        puzzle_id: 42,
        solved: false,
        showed_solution: true,
      }),
    );
    expect(await screen.findByText(/Solution revealed/i)).toBeTruthy();
    expect(screen.getByText(/You: e4/)).toBeTruthy();
    expect(screen.getByText(/Opp: e5/)).toBeTruthy();
    expect(screen.getByText(/You: Nf3/)).toBeTruthy();
    expect(screen.getByText("Accepted first moves: e2e4, d2d4")).toBeTruthy();
  });

  it("opens Free practice fallback when practiceFen has no matching active puzzle and does NOT record stats", async () => {
    ipcMock.puzzlesDailyQueue.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesStats.mockResolvedValue({
      ok: true,
      data: makeStats({ active_puzzles: 0 }),
    });

    render(<TrainingScreen />);
    await screen.findByText("No puzzles generated yet");

    window.dispatchEvent(
      new CustomEvent("chesslab:navigate", {
        detail: {
          screen: "training",
          practiceFen: START_FEN,
          practiceGameId: 12,
          practicePly: 5,
        },
      }),
    );

    expect(
      await screen.findByText(
        "Free practice — this position has multiple good answers, so it is not counted in your puzzle statistics.",
      ),
    ).toBeTruthy();

    fireEvent.click(screen.getByTestId("play-move-e2e4"));
    expect(soundsMock.playSound).toHaveBeenCalledWith("move");
    expect(await screen.findByText("e4")).toBeTruthy();
    expect(ipcMock.puzzlesRecordAttempt).not.toHaveBeenCalled();

    // Open in Free board tab forwards current FEN
    fireEvent.click(screen.getByRole("button", { name: "Open in Free board" }));
    const explorer = await screen.findByTestId("mock-position-explorer");
    expect(explorer.getAttribute("data-initial-fen")).toContain("4P3");
  });

  it("matches an active puzzle on practiceFen deep-link and steps through practiceQueue", async () => {
    const matchingPuzzle = makeMultiMovePuzzle({ id: 77, fen: START_FEN });
    ipcMock.puzzlesDailyQueue.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesList.mockResolvedValue({
      ok: true,
      data: [matchingPuzzle],
    });
    ipcMock.puzzlesStats.mockResolvedValue({
      ok: true,
      data: makeStats({ active_puzzles: 1 }),
    });

    render(
      <TrainingScreen
        practiceQueue={[
          { fen: START_FEN, gameId: 7, ply: 1, label: "Position 1" },
          { fen: OTHER_FEN, gameId: 8, ply: 3, label: "Position 2" },
        ]}
      />,
    );

    expect(await screen.findByText("Puzzle #77")).toBeTruthy();
    expect(screen.getByText("1 / 2")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Next position" }));
    expect(await screen.findByTestId("free-practice-view")).toBeTruthy();
    expect(
      screen.getByText(
        "Free practice — this position has multiple good answers, so it is not counted in your puzzle statistics.",
      ),
    ).toBeTruthy();
    expect(screen.getByText("2 / 2")).toBeTruthy();
  });

  it("switches to the Free board tab and passes initialFen", async () => {
    ipcMock.puzzlesDailyQueue.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.puzzlesStats.mockResolvedValue({
      ok: true,
      data: makeStats({ active_puzzles: 0 }),
    });

    render(<TrainingScreen initialFen={OTHER_FEN} />);
    await screen.findByText("No puzzles generated yet");

    fireEvent.click(screen.getByRole("tab", { name: "Free board" }));
    const explorer = await screen.findByTestId("mock-position-explorer");
    expect(explorer.getAttribute("data-initial-fen")).toBe(OTHER_FEN);
  });
});
