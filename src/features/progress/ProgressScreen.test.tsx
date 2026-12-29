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
import type { AggregateStats } from "../../lib/generated/AggregateStats";
import type { ClassCounts } from "../../lib/generated/ClassCounts";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type {
  GameComparison,
  GamePage,
  OpeningStatsReport,
  OpponentAnalysis,
  ProgressReport,
  TimeTroubleReport,
} from "../../lib/ipc";
import { ProgressScreen } from "./ProgressScreen";

const ipcMocks = vi.hoisted(() => ({
  statsProgress: vi.fn(),
  statsOpenings: vi.fn(),
  statsTimeTrouble: vi.fn(),
  statsCompareGames: vi.fn(),
  statsOpponent: vi.fn(),
  libraryQueryGames: vi.fn(),
  patternsReport: vi.fn(),
}));

const pdfMocks = vi.hoisted(() => ({
  renderProgressReportPdf: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    statsProgress: ipcMocks.statsProgress,
    statsOpenings: ipcMocks.statsOpenings,
    statsTimeTrouble: ipcMocks.statsTimeTrouble,
    statsCompareGames: ipcMocks.statsCompareGames,
    statsOpponent: ipcMocks.statsOpponent,
    libraryQueryGames: ipcMocks.libraryQueryGames,
    patternsReport: ipcMocks.patternsReport,
  };
});

vi.mock("../../lib/pdf", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/pdf")>();
  return {
    ...actual,
    renderProgressReportPdf: pdfMocks.renderProgressReportPdf,
  };
});

class MockResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
}

function zeroCounts(): ClassCounts {
  return {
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
}

function makeEmptyTimeTrouble(
  overrides: Partial<TimeTroubleReport> = {},
): TimeTroubleReport {
  return {
    has_clock_data: false,
    has_complete_analysis: false,
    is_daily_excluded: false,
    eligible_games: 0,
    eligible_game_ids: [],
    daily_excluded_games: 0,
    no_clock_games: 0,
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
    message: "No clock data for these games.",
    mixed_runs_warning: null,
    ...overrides,
  };
}

function makeAggregate(
  overrides: Partial<AggregateStats> = {},
): AggregateStats {
  return {
    sample_sizes: {
      in_scope_games: 0,
      in_scope_game_ids: [],
      result_eligible_games: 0,
      analysis_eligible_complete_games: 0,
      partial_runs_in_scope: 0,
      owner_total_moves_complete_runs: 0,
      owner_scored_moves_non_book_non_forced: 0,
      time_trouble_eligible_games: 0,
    },
    wins: 0,
    draws: 0,
    losses: 0,
    win_pct: null,
    draw_pct: null,
    loss_pct: null,
    score_pct: null,
    analysed_pct: null,
    per_game_accuracy: {},
    avg_accuracy: null,
    acpl: null,
    class_counts_all: zeroCounts(),
    class_counts_scored: zeroCounts(),
    errors_per_game_complete: null,
    blunders_per_game_complete: null,
    mistakes_per_game_complete: null,
    inaccuracies_per_game_complete: null,
    rates_per_100_scored_moves: {
      brilliant: null,
      great: null,
      missed_win: null,
      best: null,
      excellent: null,
      good: null,
      inaccuracy: null,
      mistake: null,
      blunder: null,
    },
    phase_stats: {
      opening: {
        scored_move_count: 0,
        accuracy: null,
        acpl: null,
        mistakes: 0,
        blunders: 0,
        missed_wins: 0,
        inaccuracies: 0,
      },
      middlegame: {
        scored_move_count: 0,
        accuracy: null,
        acpl: null,
        mistakes: 0,
        blunders: 0,
        missed_wins: 0,
        inaccuracies: 0,
      },
      endgame: {
        scored_move_count: 0,
        accuracy: null,
        acpl: null,
        mistakes: 0,
        blunders: 0,
        missed_wins: 0,
        inaccuracies: 0,
      },
    },
    time_trouble: makeEmptyTimeTrouble(),
    mixed_runs_warning: null,
    ...overrides,
  };
}

function makeSampleGame(
  id: number,
  overrides: Partial<GameListItem> = {},
): GameListItem {
  return {
    id,
    uuid: `uuid-${id}`,
    white: "Alice",
    black: "Bob",
    white_elo: 1500,
    black_elo: 1520,
    played_date: "2026-12-20",
    utc_time: "12:00:00",
    result: "1-0",
    user_color: "white",
    platform: "lichess",
    time_control: "600+0",
    base_seconds: 600,
    increment_seconds: 0,
    eco: "C50",
    opening_name: "Italian Game",
    ply_count: 60,
    analysis_status: "complete",
    current_run_id: id * 10,
    owner_accuracy: 84.5,
    owner_acpl: 28.0,
    white_accuracy: 84.5,
    black_accuracy: 78.2,
    blunder_count: 1,
    note_count: 0,
    has_bookmarks: false,
    version_group_id: null,
    is_primary: true,
    created_at: "2026-12-20T12:00:00Z",
    updated_at: "2026-12-20T12:00:00Z",
    deleted_at: null,
    ...overrides,
  };
}

function makePopulatedProgress(): ProgressReport {
  return {
    window: { last_games: 50 },
    filters: { platform: null, time_control: null, color: null },
    current_range: ["2026-12-01", "2026-12-28"],
    preceding_range: ["2026-11-01", "2026-11-30"],
    undated_excluded_count: 3,
    current: makeAggregate({
      sample_sizes: {
        in_scope_games: 10,
        in_scope_game_ids: [1, 2, 3],
        result_eligible_games: 10,
        analysis_eligible_complete_games: 8,
        partial_runs_in_scope: 1,
        owner_total_moves_complete_runs: 240,
        owner_scored_moves_non_book_non_forced: 200,
        time_trouble_eligible_games: 6,
      },
      wins: 6,
      draws: 1,
      losses: 3,
      win_pct: 60,
      draw_pct: 10,
      loss_pct: 30,
      score_pct: 65,
      analysed_pct: 80,
      avg_accuracy: 82.4,
      acpl: 34.5,
      blunders_per_game_complete: 1.25,
      mistakes_per_game_complete: 2.5,
      inaccuracies_per_game_complete: 3.0,
      rates_per_100_scored_moves: {
        brilliant: 0.5,
        great: 1.0,
        missed_win: 0.5,
        best: 40,
        excellent: 20,
        good: 15,
        inaccuracy: 12,
        mistake: 10,
        blunder: 5,
      },
      phase_stats: {
        opening: {
          scored_move_count: 40,
          accuracy: 91.2,
          acpl: 16.0,
          mistakes: 1,
          blunders: 0,
          missed_wins: 0,
          inaccuracies: 2,
        },
        middlegame: {
          scored_move_count: 160,
          accuracy: 78.6,
          acpl: 41.2,
          mistakes: 19,
          blunders: 10,
          missed_wins: 1,
          inaccuracies: 22,
        },
        endgame: {
          scored_move_count: 0,
          accuracy: null,
          acpl: null,
          mistakes: 0,
          blunders: 0,
          missed_wins: 0,
          inaccuracies: 0,
        },
      },
    }),
    preceding: makeAggregate({
      sample_sizes: {
        in_scope_games: 10,
        in_scope_game_ids: [11, 12],
        result_eligible_games: 10,
        analysis_eligible_complete_games: 5,
        partial_runs_in_scope: 0,
        owner_total_moves_complete_runs: 150,
        owner_scored_moves_non_book_non_forced: 120,
        time_trouble_eligible_games: 4,
      },
      wins: 4,
      draws: 2,
      losses: 4,
      win_pct: 40,
      draw_pct: 20,
      loss_pct: 40,
      score_pct: 50,
      analysed_pct: 50,
      avg_accuracy: 76.0,
      acpl: 48.0,
      blunders_per_game_complete: 2.0,
      mistakes_per_game_complete: 3.0,
      inaccuracies_per_game_complete: 4.0,
      rates_per_100_scored_moves: {
        brilliant: 0,
        great: 0.5,
        missed_win: 0,
        best: 35,
        excellent: 18,
        good: 15,
        inaccuracy: 16.6,
        mistake: 12.5,
        blunder: 8.3,
      },
      phase_stats: {
        opening: {
          scored_move_count: 30,
          accuracy: 88.0,
          acpl: 22.0,
          mistakes: 2,
          blunders: 1,
          missed_wins: 0,
          inaccuracies: 3,
        },
        middlegame: {
          scored_move_count: 90,
          accuracy: 71.0,
          acpl: 55.0,
          mistakes: 13,
          blunders: 9,
          missed_wins: 0,
          inaccuracies: 17,
        },
        endgame: {
          scored_move_count: 0,
          accuracy: null,
          acpl: null,
          mistakes: 0,
          blunders: 0,
          missed_wins: 0,
          inaccuracies: 0,
        },
      },
    }),
    mixed_runs_warning: {
      profiles: ["quick", "deep"],
      classifier_versions: [1, 2],
      message: "Games mix quick and deep analysis profiles.",
    },
  };
}

function makeOpeningsReport(): OpeningStatsReport {
  return {
    openings: [
      {
        eco: "C50",
        opening_name: "Italian Game",
        games: 4,
        result_games: 4,
        analysed_games: 3,
        wins: 3,
        draws: 0,
        losses: 1,
        win_pct: 75,
        draw_pct: 0,
        loss_pct: 25,
        score_pct: 75,
        avg_accuracy: 86.2,
        acpl: 24.5,
      },
    ],
    sample_size: {
      in_scope_games: 10,
      in_scope_game_ids: [1, 2, 3],
      result_eligible_games: 10,
      analysis_eligible_complete_games: 8,
      partial_runs_in_scope: 1,
      owner_total_moves_complete_runs: 240,
      owner_scored_moves_non_book_non_forced: 200,
      time_trouble_eligible_games: 6,
    },
    mixed_runs_warning: null,
  };
}

function makeClockTimeTrouble(): TimeTroubleReport {
  return {
    has_clock_data: true,
    has_complete_analysis: true,
    is_daily_excluded: false,
    eligible_games: 6,
    eligible_game_ids: [1, 2],
    daily_excluded_games: 1,
    no_clock_games: 3,
    threshold_ms: 60000,
    inside: {
      all_own_clocked_moves: 20,
      scored_own_clocked_moves: 18,
      errors: 6,
      error_rate_all_own_moves_pct: 30,
      error_rate_scored_moves_pct: 33.3,
      accuracy: 61.5,
    },
    outside: {
      all_own_clocked_moves: 100,
      scored_own_clocked_moves: 90,
      errors: 10,
      error_rate_all_own_moves_pct: 10,
      error_rate_scored_moves_pct: 11.1,
      accuracy: 85.4,
    },
    very_fast_blunders: [{ game_id: 1, ply: 23, time_spent_ms: 1200 }],
    long_thinks: [
      { game_id: 2, ply: 17, time_spent_ms: 95000, threshold_ms: 90000 },
    ],
    time_spent_ms_by_phase: {
      opening: 45000,
      middlegame: 240000,
      endgame: 80000,
    },
    message: null,
    mixed_runs_warning: null,
  };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(640);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(240);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    width: 640,
    height: 240,
    top: 0,
    left: 0,
    bottom: 240,
    right: 640,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });

  const libPage: GamePage = {
    items: [
      makeSampleGame(1, { black: "RivalOne" }),
      makeSampleGame(2, {
        white: "RivalTwo",
        black: "Alice",
        user_color: "black",
        result: "0-1",
      }),
    ],
    total: 2,
    page: 1,
    page_size: 100,
  };

  ipcMocks.libraryQueryGames.mockResolvedValue({ ok: true, data: libPage });
  ipcMocks.statsOpenings.mockResolvedValue({
    ok: true,
    data: makeOpeningsReport(),
  });
  ipcMocks.statsTimeTrouble.mockResolvedValue({
    ok: true,
    data: makeClockTimeTrouble(),
  });
  ipcMocks.patternsReport.mockResolvedValue({
    ok: true,
    data: {
      analysed_games: 8,
      owner_scored_moves: 200,
      overall_status: "too_little_data",
      trend_status: "too_little_data",
      trend_games_per_side: 4,
      patterns: [],
      weakest_pattern: null,
      mixed_runs_warning: null,
    },
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("ProgressScreen", () => {
  it("renders honest error state on IPC failure and supports retry", async () => {
    ipcMocks.statsProgress
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "IPC_UNAVAILABLE",
          message: "Desktop backend unavailable.",
          detail: "command=stats_progress",
          recovery: "Open inside desktop app.",
        },
      })
      .mockResolvedValueOnce({ ok: true, data: makePopulatedProgress() });

    render(<ProgressScreen />);
    expect(await screen.findByText("Progress report unavailable")).toBeTruthy();
    expect(screen.getByText(/IPC_UNAVAILABLE/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findAllByText("82.4%")).toBeTruthy();
  });

  it("shows honest empty state with undated excluded count and no fake zero averages", async () => {
    const emptyReport: ProgressReport = {
      window: { last_days: 30 },
      filters: { platform: null, time_control: null, color: null },
      current_range: ["2026-11-29", "2026-12-28"],
      preceding_range: null,
      undated_excluded_count: 4,
      current: makeAggregate(),
      preceding: null,
      mixed_runs_warning: null,
    };
    ipcMocks.statsProgress.mockResolvedValue({ ok: true, data: emptyReport });
    ipcMocks.statsOpenings.mockResolvedValue({
      ok: true,
      data: {
        openings: [],
        sample_size: emptyReport.current.sample_sizes,
        mixed_runs_warning: null,
      },
    });
    ipcMocks.statsTimeTrouble.mockResolvedValue({
      ok: true,
      data: makeEmptyTimeTrouble(),
    });

    render(<ProgressScreen />);
    expect(await screen.findByText("No games in this window")).toBeTruthy();
    expect(screen.getByTestId("undated-excluded-count").textContent).toContain(
      "4",
    );
  });

  it("displays metrics, — for zero denominators, mixed-profile warning, openings, and time trouble", async () => {
    ipcMocks.statsProgress.mockResolvedValue({
      ok: true,
      data: makePopulatedProgress(),
    });

    const navSpy = vi.fn();
    window.addEventListener("chesslab:navigate", navSpy);

    render(<ProgressScreen />);

    expect(await screen.findAllByText("82.4%")).toBeTruthy();
    expect(screen.getByTestId("undated-excluded-count").textContent).toContain(
      "3",
    );
    expect(screen.getByTestId("mixed-runs-warning")).toBeTruthy();
    expect(screen.getByText(/Partial analysis excluded/i)).toBeTruthy();
    expect(screen.getByText("Italian Game")).toBeTruthy();
    expect(screen.getByText("61.5%")).toBeTruthy();
    expect(screen.getByText("85.4%")).toBeTruthy();
    expect(screen.getByText(/Very fast blunders/i).textContent).toContain("1");

    // Endgame has 0 scored moves -> displays — instead of 0.0%
    const phaseSection = screen.getByRole("region", {
      name: "Phase performance table",
    });
    const endgameRow = within(phaseSection).getByText("Endgame").closest("tr");
    expect(endgameRow?.textContent).toContain("—");

    // Queue button from mixed-profile warning dispatches chesslab:navigate
    fireEvent.click(
      screen.getByRole("button", { name: /Open Queue to re-analyse/i }),
    );
    expect(navSpy).toHaveBeenCalledTimes(1);
    const ev = navSpy.mock.calls[0]?.[0] as CustomEvent<{ screen: string }>;
    expect(ev.detail.screen).toBe("queue");
    window.removeEventListener("chesslab:navigate", navSpy);
  });

  it("switches windows and applies filters through statsProgress", async () => {
    ipcMocks.statsProgress.mockResolvedValue({
      ok: true,
      data: makePopulatedProgress(),
    });

    render(<ProgressScreen />);
    await screen.findAllByText("82.4%");

    fireEvent.click(screen.getByRole("button", { name: "Last 7 days" }));
    await waitFor(() => {
      expect(ipcMocks.statsProgress).toHaveBeenLastCalledWith(
        { last_days: 7 },
        { platform: null, time_control: null, color: null },
      );
    });

    fireEvent.change(screen.getByLabelText("Platform"), {
      target: { value: "lichess" },
    });
    fireEvent.change(screen.getByLabelText("Colour"), {
      target: { value: "white" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply filters" }));

    await waitFor(() => {
      expect(ipcMocks.statsProgress).toHaveBeenLastCalledWith(
        { last_days: 7 },
        { platform: "lichess", time_control: null, color: "white" },
      );
    });

    fireEvent.click(screen.getByRole("button", { name: "All time" }));
    await waitFor(() => {
      expect(ipcMocks.statsProgress).toHaveBeenLastCalledWith("all_time", {
        platform: "lichess",
        time_control: null,
        color: "white",
      });
    });
  });

  it("exports an offline PDF report via renderProgressReportPdf", async () => {
    ipcMocks.statsProgress.mockResolvedValue({
      ok: true,
      data: makePopulatedProgress(),
    });
    pdfMocks.renderProgressReportPdf.mockResolvedValue(
      new Uint8Array([37, 80, 68, 70]),
    );
    const createObjSpy = vi
      .spyOn(URL, "createObjectURL")
      .mockReturnValue("blob:mock-pdf");
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
    const clickSpy = vi
      .spyOn(HTMLAnchorElement.prototype, "click")
      .mockImplementation(() => {});

    render(<ProgressScreen />);
    await screen.findAllByText("82.4%");

    fireEvent.click(screen.getByRole("button", { name: "Export PDF Report" }));
    await waitFor(() => {
      expect(pdfMocks.renderProgressReportPdf).toHaveBeenCalledTimes(1);
    });
    expect(createObjSpy).toHaveBeenCalledTimes(1);
    expect(clickSpy).toHaveBeenCalledTimes(1);
    expect(
      await screen.findByText(/Exported chesslab-progress-last-50-games\.pdf/i),
    ).toBeTruthy();
  });

  it("runs Compare Two Games and Opponent Analysis tabs with navigation", async () => {
    ipcMocks.statsProgress.mockResolvedValue({
      ok: true,
      data: makePopulatedProgress(),
    });

    const comparison: GameComparison = {
      same_start_fen: true,
      shared_opening_plies: 7,
      divergence: {
        ply: 8,
        game_a_uci: "e8g8",
        game_a_san: "O-O",
        game_b_uci: "d7d6",
        game_b_san: "d6",
      },
      game_a: {
        game_id: 1,
        white: "Alice",
        black: "RivalOne",
        played_date: "2026-12-20",
        result: "1-0",
        user_color: "white",
        eco: "C50",
        opening_name: "Italian Game",
        ply_count: 60,
        analysis_status: "complete",
        is_complete: true,
        is_partial: false,
        profile: "deep",
        classifier_version: 2,
        owner_accuracy: 88.1,
        owner_acpl: 22.0,
        owner_scored_moves: 25,
        class_counts_all: zeroCounts(),
        mistakes: 1,
        blunders: 0,
        missed_wins: 0,
        inaccuracies: 2,
      },
      game_b: {
        game_id: 2,
        white: "RivalTwo",
        black: "Alice",
        played_date: "2026-12-19",
        result: "0-1",
        user_color: "black",
        eco: "C50",
        opening_name: "Italian Game",
        ply_count: 54,
        analysis_status: "complete",
        is_complete: true,
        is_partial: false,
        profile: "deep",
        classifier_version: 2,
        owner_accuracy: 79.4,
        owner_acpl: 38.5,
        owner_scored_moves: 22,
        class_counts_all: zeroCounts(),
        mistakes: 2,
        blunders: 1,
        missed_wins: 1,
        inaccuracies: 3,
      },
      mixed_runs_warning: null,
    };

    const opponentData: OpponentAnalysis = {
      opponent_name: "RivalOne",
      sample_size: {
        in_scope_games: 3,
        in_scope_game_ids: [1, 3, 4],
        result_eligible_games: 3,
        analysis_eligible_complete_games: 2,
        partial_runs_in_scope: 0,
        owner_total_moves_complete_runs: 60,
        owner_scored_moves_non_book_non_forced: 50,
        time_trouble_eligible_games: 2,
      },
      stats: makeAggregate({
        sample_sizes: {
          in_scope_games: 3,
          in_scope_game_ids: [1, 3, 4],
          result_eligible_games: 3,
          analysis_eligible_complete_games: 2,
          partial_runs_in_scope: 0,
          owner_total_moves_complete_runs: 60,
          owner_scored_moves_non_book_non_forced: 50,
          time_trouble_eligible_games: 2,
        },
        wins: 2,
        draws: 0,
        losses: 1,
        score_pct: 66.7,
        avg_accuracy: 85.0,
        acpl: 26.0,
      }),
      as_white: {
        games: 2,
        result_games: 2,
        analysed_games: 1,
        wins: 2,
        draws: 0,
        losses: 0,
        score_pct: 100,
        avg_accuracy: 90.0,
        acpl: 15.0,
      },
      as_black: {
        games: 1,
        result_games: 1,
        analysed_games: 1,
        wins: 0,
        draws: 0,
        losses: 1,
        score_pct: 0,
        avg_accuracy: 80.0,
        acpl: 37.0,
      },
      top_openings: makeOpeningsReport().openings,
      recent_games: [
        {
          game_id: 1,
          white: "Alice",
          black: "RivalOne",
          played_date: "2026-12-20",
          utc_time: null,
          result: "1-0",
          user_color: "white",
          platform: "lichess",
          time_control: "600+0",
          eco: "C50",
          opening_name: "Italian Game",
          analysis_status: "complete",
          is_partial: false,
          owner_accuracy: 88.1,
        },
      ],
    };

    ipcMocks.statsCompareGames.mockResolvedValue({
      ok: true,
      data: comparison,
    });
    ipcMocks.statsOpponent.mockResolvedValue({ ok: true, data: opponentData });

    const navSpy = vi.fn();
    window.addEventListener("chesslab:navigate", navSpy);

    render(<ProgressScreen />);
    await screen.findAllByText("82.4%");

    // Compare Two Games
    fireEvent.click(screen.getByRole("tab", { name: "Compare Two Games" }));
    fireEvent.change(screen.getByLabelText("Game A"), {
      target: { value: "1" },
    });
    fireEvent.change(screen.getByLabelText("Game B"), {
      target: { value: "1" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Compare games" }));
    expect(
      await screen.findByText("Choose two different games to compare."),
    ).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Game B"), {
      target: { value: "2" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Compare games" }));

    expect(await screen.findByText("88.1%")).toBeTruthy();
    expect(screen.getByText(/Ply 8/)).toBeTruthy();
    expect(screen.getByText(/O-O/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Review #1" }));
    expect(navSpy).toHaveBeenCalledTimes(1);
    const cmpEv = navSpy.mock.calls[0]?.[0] as CustomEvent<{
      screen: string;
      gameId: number;
      ply: number;
    }>;
    expect(cmpEv.detail).toEqual({ screen: "review", gameId: 1, ply: 8 });

    // Opponent Analysis
    fireEvent.click(screen.getByRole("tab", { name: "Opponent Analysis" }));
    fireEvent.change(screen.getByLabelText("Opponent name"), {
      target: { value: "RivalOne" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Analyse opponent" }));

    expect(await screen.findByText(/Stored in-scope: 3/)).toBeTruthy();
    expect(screen.getByText("100.0%")).toBeTruthy();
    expect(screen.getByText("66.7%")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Open" }));
    expect(navSpy).toHaveBeenCalledTimes(2);
    const oppEv = navSpy.mock.calls[1]?.[0] as CustomEvent<{
      screen: string;
      gameId: number;
      ply: number;
    }>;
    expect(oppEv.detail).toEqual({ screen: "review", gameId: 1, ply: 0 });
    window.removeEventListener("chesslab:navigate", navSpy);
  });
});
