// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { DashboardStats, PuzzleStats, QueueSummary } from "../../lib/ipc";
import { DashboardScreen } from "./DashboardScreen";

const statsDashboardMock = vi.fn();
const puzzlesStatsMock = vi.fn();
const analysisQueueSummaryMock = vi.fn();

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    statsDashboard: (...args: unknown[]) => statsDashboardMock(...args),
    puzzlesStats: (...args: unknown[]) => puzzlesStatsMock(...args),
    analysisQueueSummary: (...args: unknown[]) =>
      analysisQueueSummaryMock(...args),
  };
});

function emptyClassCounts() {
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

function emptyDashboard(): DashboardStats {
  return {
    total_imported: 0,
    in_scope: 0,
    analysed: 0,
    pending: 0,
    partial: 0,
    stats: {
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
      class_counts_all: emptyClassCounts(),
      class_counts_scored: emptyClassCounts(),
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
      time_trouble: {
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
        time_spent_ms_by_phase: {
          opening: 0,
          middlegame: 0,
          endgame: 0,
        },
        message: "No clock data for this game.",
        mixed_runs_warning: null,
      },
      mixed_runs_warning: null,
    },
    recent_games: [],
    weakness_callout: null,
  };
}

function defaultPuzzleStats(): PuzzleStats {
  return {
    active_puzzles: 0,
    suspended_puzzles: 0,
    first_tries: 0,
    first_try_clean_solves: 0,
    success_rate_pct: null,
    total_attempts: 0,
  };
}

function defaultQueueSummary(): QueueSummary {
  return {
    queued: 0,
    running: 0,
    paused: 0,
    done: 0,
    failed: 0,
    cancelled: 0,
    total: 0,
  };
}

beforeEach(() => {
  statsDashboardMock.mockReset();
  puzzlesStatsMock.mockReset();
  analysisQueueSummaryMock.mockReset();
  puzzlesStatsMock.mockResolvedValue({ ok: true, data: defaultPuzzleStats() });
  analysisQueueSummaryMock.mockResolvedValue({
    ok: true,
    data: defaultQueueSummary(),
  });
});

afterEach(() => {
  cleanup();
});

describe("DashboardScreen", () => {
  it("shows loading state while fetching dashboard statistics", () => {
    statsDashboardMock.mockReturnValue(new Promise(() => {}));
    render(<DashboardScreen />);
    expect(screen.getByText("Loading dashboard statistics")).toBeTruthy();
  });

  it("shows error state and recovers cleanly on Retry", async () => {
    statsDashboardMock
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "DATABASE_LOCKED",
          message: "Database is temporarily busy.",
          detail: "SQLITE_BUSY",
          recovery: "Wait a moment and retry.",
        },
      })
      .mockResolvedValueOnce({ ok: true, data: emptyDashboard() });

    render(<DashboardScreen />);
    expect(
      await screen.findByText("Dashboard statistics unavailable"),
    ).toBeTruthy();
    expect(screen.getByText(/DATABASE_LOCKED/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("No games or statistics yet")).toBeTruthy();
  });

  it("renders honest empty state with dashes instead of fake zeros", async () => {
    statsDashboardMock.mockResolvedValue({ ok: true, data: emptyDashboard() });

    render(<DashboardScreen />);
    expect(await screen.findByText("No games or statistics yet")).toBeTruthy();
    expect(screen.getByText("Not enough data")).toBeTruthy();

    const kpiSection = screen.getByLabelText("Key metrics");
    const dashes = within(kpiSection).getAllByText("—");
    expect(dashes.length).toBeGreaterThanOrEqual(5);

    const continueBtn = screen.getByRole("button", {
      name: /Continue unfinished analysis/,
    }) as HTMLButtonElement;
    expect(continueBtn.disabled).toBe(true);
  });

  it("renders real stats, ClassificationBadge counts, mixed-profile warning, weakness callout, and navigation", async () => {
    const populated: DashboardStats = {
      ...emptyDashboard(),
      total_imported: 25,
      in_scope: 24,
      analysed: 20,
      pending: 3,
      partial: 1,
      stats: {
        ...emptyDashboard().stats,
        sample_sizes: {
          in_scope_games: 24,
          in_scope_game_ids: [1, 2],
          result_eligible_games: 24,
          analysis_eligible_complete_games: 20,
          partial_runs_in_scope: 1,
          owner_total_moves_complete_runs: 600,
          owner_scored_moves_non_book_non_forced: 500,
          time_trouble_eligible_games: 18,
        },
        wins: 12,
        draws: 4,
        losses: 8,
        win_pct: 50.0,
        draw_pct: 16.7,
        loss_pct: 33.3,
        score_pct: 58.3,
        analysed_pct: 83.3,
        avg_accuracy: 78.4,
        acpl: 41.2,
        class_counts_all: {
          ...emptyClassCounts(),
          blunder: 14,
          mistake: 28,
          inaccuracy: 42,
          brilliant: 2,
          best: 190,
        },
        rates_per_100_scored_moves: {
          ...emptyDashboard().stats.rates_per_100_scored_moves,
          blunder: 2.8,
          mistake: 5.6,
          inaccuracy: 8.4,
          brilliant: 0.4,
          best: 38.0,
        },
        blunders_per_game_complete: 0.7,
        mistakes_per_game_complete: 1.4,
        inaccuracies_per_game_complete: 2.1,
        mixed_runs_warning: {
          profiles: ["quick", "deep"],
          classifier_versions: [1, 2],
          message: "Runs mix quick and deep profiles.",
        },
      },
      weakness_callout: {
        tag: "hanging_piece",
        direction: "allowed",
        count: 9,
        games_affected: 7,
        analysed_games: 20,
        rate_per_100_scored_moves: 1.8,
        total_expected_points_lost: 2.45,
      },
      recent_games: [
        {
          game_id: 42,
          white: "Owner",
          black: "Rival",
          played_date: "2026-12-20",
          utc_time: "18:00:00",
          result: "1-0",
          user_color: "white",
          platform: "lichess",
          time_control: "600+0",
          eco: "C60",
          opening_name: "Ruy Lopez",
          analysis_status: "complete",
          is_partial: false,
          owner_accuracy: 84.2,
        },
      ],
    };

    statsDashboardMock.mockResolvedValue({ ok: true, data: populated });
    puzzlesStatsMock.mockResolvedValue({
      ok: true,
      data: {
        active_puzzles: 6,
        suspended_puzzles: 1,
        first_tries: 10,
        first_try_clean_solves: 7,
        success_rate_pct: 70.0,
        total_attempts: 14,
      },
    });
    analysisQueueSummaryMock.mockResolvedValue({
      ok: true,
      data: { ...defaultQueueSummary(), queued: 2 },
    });

    const navEvents: unknown[] = [];
    const listener = (e: Event) => {
      navEvents.push((e as CustomEvent).detail);
    };
    window.addEventListener("chesslab:navigate", listener);

    render(<DashboardScreen />);

    expect(await screen.findByText("78.4%")).toBeTruthy();
    expect(screen.getByText("41.2")).toBeTruthy();
    expect(screen.getByText("58.3%")).toBeTruthy();
    expect(screen.getByText(/Runs mix quick and deep profiles/)).toBeTruthy();
    expect(screen.getByText(/Hanging piece \(Allowed\)/)).toBeTruthy();
    expect(screen.getByTestId("class-icon-blunder")).toBeTruthy();
    expect(screen.getByTestId("class-icon-brilliant")).toBeTruthy();
    expect(screen.getByText("70.0%")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Owner vs Rival" }));
    expect(navEvents).toContainEqual({ screen: "review", gameId: 42 });

    fireEvent.click(screen.getByRole("button", { name: "Import screenshot" }));
    expect(navEvents).toContainEqual({ screen: "vision" });

    window.removeEventListener("chesslab:navigate", listener);
  });

  it("shows imported games in Recent games even when owner color is unknown and formats ECO cleanly", async () => {
    const unmatched: DashboardStats = {
      ...emptyDashboard(),
      total_imported: 2,
      in_scope: 0,
      recent_games: [
        {
          game_id: 1,
          white: "4roti",
          black: "Imchassxxs",
          played_date: "2026-12-29",
          utc_time: null,
          result: "0-1",
          user_color: null,
          platform: "chess.com",
          time_control: "600",
          eco: "C20",
          opening_name: null,
          analysis_status: "complete",
          is_partial: false,
          owner_accuracy: null,
        },
        {
          game_id: 2,
          white: "4roti",
          black: "DefensibleComp",
          played_date: "2026-12-29",
          utc_time: null,
          result: "1-0",
          user_color: null,
          platform: "chess.com",
          time_control: "600",
          eco: "C25",
          opening_name: "Vienna Game",
          analysis_status: "complete",
          is_partial: false,
          owner_accuracy: null,
        },
      ],
    };

    statsDashboardMock.mockResolvedValue({ ok: true, data: unmatched });
    render(<DashboardScreen />);

    expect(
      await screen.findByRole("button", { name: "4roti vs Imchassxxs" }),
    ).toBeTruthy();
    expect(
      screen.getByRole("button", { name: "4roti vs DefensibleComp" }),
    ).toBeTruthy();
    expect(screen.queryByText("No games imported yet.")).toBeNull();
    expect(screen.getAllByText("Unknown").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText("C20")).toBeTruthy();
    expect(screen.queryByText(/C20\s*—/)).toBeNull();
    expect(screen.getByText("C25 Vienna Game")).toBeTruthy();
  });
});
