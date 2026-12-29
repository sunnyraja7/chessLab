// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { PatternsReport } from "../../lib/ipc";
import { WeaknessesScreen } from "./WeaknessesScreen";

const ipcMocks = vi.hoisted(() => ({
  patternsReport: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    patternsReport: ipcMocks.patternsReport,
  };
});

class MockResizeObserver {
  observe() {}
  unobserve() {}
  disconnect() {}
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
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("WeaknessesScreen", () => {
  it("renders honest error state on IPC_UNAVAILABLE and retries", async () => {
    const empty: PatternsReport = {
      analysed_games: 0,
      owner_scored_moves: 0,
      overall_status: "too_little_data",
      trend_status: "too_little_data",
      trend_games_per_side: 0,
      patterns: [],
      weakest_pattern: null,
      mixed_runs_warning: null,
    };
    ipcMocks.patternsReport
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "IPC_UNAVAILABLE",
          message: "Backend unavailable.",
          detail: null,
          recovery: "Open desktop window.",
        },
      })
      .mockResolvedValueOnce({ ok: true, data: empty });

    render(<WeaknessesScreen />);
    expect(await screen.findByText("Weakness report unavailable")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(
      await screen.findByText("No confirmed motif occurrences yet"),
    ).toBeTruthy();
  });

  it("strictly labels motifs as 'too little data' below 20 analysed games even if backend mislabels them", async () => {
    const report: PatternsReport = {
      analysed_games: 12,
      owner_scored_moves: 280,
      overall_status: "too_little_data",
      trend_status: "too_little_data",
      trend_games_per_side: 6,
      patterns: [
        {
          tag: "knight_fork",
          direction: "allowed",
          // Defense-in-depth test: even with status="weakness", analysed_games=12 < 20!
          status: "weakness",
          count: 8,
          games_affected: 5,
          rate_per_100_scored_moves: 2.86,
          total_expected_points_lost: 2.4,
          trend: {
            status: "available",
            recent_games: 6,
            older_games: 6,
            recent_count: 5,
            older_count: 3,
            recent_rate_per_100: 3.5,
            older_rate_per_100: 2.1,
            delta_rate_per_100: 1.4,
            direction: "worsening",
          },
          evidence: [],
        },
      ],
      weakest_pattern: {
        tag: "knight_fork",
        direction: "allowed",
        count: 8,
        games_affected: 5,
        analysed_games: 12,
        rate_per_100_scored_moves: 2.86,
        total_expected_points_lost: 2.4,
      },
      mixed_runs_warning: null,
    };
    ipcMocks.patternsReport.mockResolvedValue({ ok: true, data: report });

    render(<WeaknessesScreen />);
    const card = await screen.findByTestId("pattern-card-knight_fork");
    expect(card.getAttribute("data-pattern-status")).toBe("too_little_data");
    expect(card.textContent).toContain("too little data");
    expect(card.textContent).toContain("12/20 analysed games");
    // Trend must NOT report "Worsening" with only 6 games per side
    expect(card.textContent).not.toContain("Worsening");
    expect(screen.getByTestId("no-weakness-callout")).toBeTruthy();
    expect(screen.queryByTestId("top-weakness-callout")).toBeNull();
  });

  it("enforces all F2 thresholds (>=20 games, >=5 count, >=3 distinct games, >=20/side trend) and emits clickable evidence navigation", async () => {
    const report: PatternsReport = {
      analysed_games: 44,
      owner_scored_moves: 1100,
      overall_status: "weakness",
      trend_status: "available",
      trend_games_per_side: 22,
      patterns: [
        {
          tag: "hanging_piece",
          direction: "allowed",
          status: "weakness",
          count: 9,
          games_affected: 6,
          rate_per_100_scored_moves: 0.82,
          total_expected_points_lost: 3.15,
          trend: {
            status: "available",
            recent_games: 22,
            older_games: 22,
            recent_count: 3,
            older_count: 6,
            recent_rate_per_100: 0.55,
            older_rate_per_100: 1.09,
            delta_rate_per_100: -0.54,
            direction: "improving",
          },
          evidence: [
            {
              game_id: 42,
              run_id: 420,
              ply: 27,
              fen_before:
                "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
              san: "Nxe5",
              uci: "f3e5",
              played_date: "2026-12-22",
              white: "Alice",
              black: "Opponent",
              user_color: "white",
              loss: 0.38,
              classification: "blunder",
              direction: "allowed",
              evidence_json: "{}",
            },
          ],
        },
        {
          tag: "skewer",
          direction: "missed",
          status: "too_little_data",
          count: 4,
          games_affected: 2,
          rate_per_100_scored_moves: 0.36,
          total_expected_points_lost: 0.9,
          trend: {
            status: "too_little_data",
            recent_games: 18,
            older_games: 18,
            recent_count: 2,
            older_count: 2,
            recent_rate_per_100: null,
            older_rate_per_100: null,
            delta_rate_per_100: null,
            direction: null,
          },
          evidence: [],
        },
      ],
      weakest_pattern: {
        tag: "hanging_piece",
        direction: "allowed",
        count: 9,
        games_affected: 6,
        analysed_games: 44,
        rate_per_100_scored_moves: 0.82,
        total_expected_points_lost: 3.15,
      },
      mixed_runs_warning: {
        profiles: ["deep", "maximum"],
        classifier_versions: [2],
        message: "Mixed profiles in pattern dataset.",
      },
    };
    ipcMocks.patternsReport.mockResolvedValue({ ok: true, data: report });

    const navSpy = vi.fn();
    window.addEventListener("chesslab:navigate", navSpy);

    render(<WeaknessesScreen />);

    // Confirmed weakness callout + card
    expect(await screen.findByTestId("top-weakness-callout")).toBeTruthy();
    expect(screen.getByTestId("weaknesses-mixed-warning")).toBeTruthy();

    const hangingCard = screen.getByTestId("pattern-card-hanging_piece");
    expect(hangingCard.getAttribute("data-pattern-status")).toBe("weakness");
    expect(hangingCard.textContent).toContain("Improving");
    expect(hangingCard.textContent).toContain("-0.54 / 100");
    expect(hangingCard.textContent).toContain("0.82");
    expect(hangingCard.textContent).toContain("3.15");

    // Below-threshold motif stays labelled too little data
    const skewerCard = screen.getByTestId("pattern-card-skewer");
    expect(skewerCard.getAttribute("data-pattern-status")).toBe(
      "too_little_data",
    );
    expect(skewerCard.textContent).toContain("4/5 occurrences");
    expect(skewerCard.textContent).toContain("2/3 distinct games");
    expect(skewerCard.textContent).toContain("18 recent / 18 older");

    // Click evidence button -> navigates to Review at gameId/ply/fen
    fireEvent.click(screen.getByTestId("evidence-42-27"));
    expect(navSpy).toHaveBeenCalledTimes(1);
    const navEvent = navSpy.mock.calls[0]?.[0] as CustomEvent<{
      screen: string;
      gameId: number;
      ply: number;
      fen?: string;
    }>;
    expect(navEvent.detail).toEqual({
      screen: "review",
      gameId: 42,
      ply: 27,
      fen: "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3",
    });

    // Status tab filtering
    fireEvent.click(screen.getByRole("tab", { name: /Confirmed weaknesses/i }));
    expect(screen.getByTestId("pattern-card-hanging_piece")).toBeTruthy();
    expect(screen.queryByTestId("pattern-card-skewer")).toBeNull();

    // Filter reload
    fireEvent.change(screen.getByLabelText("Colour"), {
      target: { value: "black" },
    });
    await waitFor(() => {
      expect(ipcMocks.patternsReport).toHaveBeenLastCalledWith(
        { platform: null, time_control: null, color: "black" },
        { evidence_limit: 10 },
      );
    });

    window.removeEventListener("chesslab:navigate", navSpy);
  });

  it("displays — when owner_scored_moves is zero", async () => {
    const report: PatternsReport = {
      analysed_games: 2,
      owner_scored_moves: 0,
      overall_status: "too_little_data",
      trend_status: "too_little_data",
      trend_games_per_side: 1,
      patterns: [
        {
          tag: "back_rank",
          direction: "allowed",
          status: "too_little_data",
          count: 1,
          games_affected: 1,
          rate_per_100_scored_moves: null,
          total_expected_points_lost: 0.45,
          trend: {
            status: "too_little_data",
            recent_games: 1,
            older_games: 1,
            recent_count: 1,
            older_count: 0,
            recent_rate_per_100: null,
            older_rate_per_100: null,
            delta_rate_per_100: null,
            direction: null,
          },
          evidence: [],
        },
      ],
      weakest_pattern: null,
      mixed_runs_warning: null,
    };
    ipcMocks.patternsReport.mockResolvedValue({ ok: true, data: report });

    render(<WeaknessesScreen />);
    const card = await screen.findByTestId("pattern-card-back_rank");
    expect(card.textContent).toContain("—");
    expect(card.textContent).toContain("too little data");
  });
});
