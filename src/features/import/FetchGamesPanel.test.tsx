// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { Identity } from "../../lib/ipc";
import {
  CHESSCOM_FRESHNESS_NOTE,
  type FetchedGamePreview,
  FetchGamesPanel,
  type FetchGamesResult,
} from "./FetchGamesPanel";

function makeGame(
  index: number,
  overrides: Partial<FetchedGamePreview> = {},
): FetchedGamePreview {
  return {
    id: `game-${index}`,
    platform: "chess_com",
    url: `https://www.chess.com/game/live/${1000 + index}`,
    played_date: `2026-01-${String((index % 28) + 1).padStart(2, "0")}`,
    opponent: `Opponent${index}`,
    my_color: index % 2 === 0 ? "white" : "black",
    result: index % 2 === 0 ? "1-0" : "0-1",
    time_control: "600",
    time_class: "rapid",
    pgn: `[Event "Live Chess"]\n[Result "1-0"]\n\n1. e4 e5 1-0`,
    already_imported: false,
    ...overrides,
  };
}

afterEach(() => {
  cleanup();
});

describe("FetchGamesPanel", () => {
  it("prefills username from identitiesList and displays Chess.com freshness note", async () => {
    const identities: Identity[] = [
      { id: 1, platform: "chess.com", username: "SunnyChess" },
      { id: 2, platform: "lichess", username: "SunnyLichess" },
    ];
    const onLoadIdentities = vi
      .fn()
      .mockResolvedValue({ ok: true, data: identities });

    render(<FetchGamesPanel onLoadIdentities={onLoadIdentities} />);

    const usernameInput = (await screen.findByLabelText(
      "Username",
    )) as HTMLInputElement;
    await waitFor(() => {
      expect(usernameInput.value).toBe("SunnyChess");
    });

    expect(screen.getByText(CHESSCOM_FRESHNESS_NOTE)).toBeTruthy();

    const dateSelect = screen.getByLabelText("Date range") as HTMLSelectElement;
    expect(dateSelect.value).toBe("3m");

    // Switching platform swaps to matching Lichess identity and hides Chess.com note.
    fireEvent.click(screen.getByRole("button", { name: "Lichess" }));
    expect(usernameInput.value).toBe("SunnyLichess");
    expect(screen.queryByText(CHESSCOM_FRESHNESS_NOTE)).toBeNull();
  });

  it("renders results, Already imported badge, skipped variants, and defaults Deep for <=10 games", async () => {
    const result: FetchGamesResult = {
      games: [
        makeGame(1, { opponent: "Alpha", already_imported: true }),
        makeGame(2, { opponent: "Beta", already_imported: false }),
        makeGame(3, { opponent: "Gamma", already_imported: false }),
      ],
      variants_skipped: 2,
      total_found: 3,
      warning_message: CHESSCOM_FRESHNESS_NOTE,
    };

    const onFetch = vi.fn().mockResolvedValue({ ok: true, data: result });
    const onImportGames = vi.fn().mockResolvedValue({
      ok: true,
      data: { importedCount: 2 },
    });
    const onLoadIdentities = vi.fn().mockResolvedValue({ ok: true, data: [] });

    render(
      <FetchGamesPanel
        onFetch={onFetch}
        onImportGames={onImportGames}
        onLoadIdentities={onLoadIdentities}
        now={new Date("2026-04-15T12:00:00Z")}
      />,
    );

    fireEvent.change(screen.getByLabelText("Username"), {
      target: { value: "MyPlayer" },
    });
    fireEvent.change(screen.getByLabelText("Time control"), {
      target: { value: "rapid" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));

    expect(
      await screen.findByText(/Skipped 2 non-standard variant games/),
    ).toBeTruthy();
    expect(screen.getByText("Already imported")).toBeTruthy();
    expect(onFetch).toHaveBeenCalledWith(
      {
        platform: "chess_com",
        username: "MyPlayer",
        since_date: "2026-01-15",
        until_date: "2026-04-15",
        time_control_filter: "rapid",
      },
      expect.any(Object),
    );

    // Only the 2 new games are auto-selected (<= 10 defaults to Deep).
    const depthSelect = screen.getByLabelText(
      "Analysis depth",
    ) as HTMLSelectElement;
    expect(depthSelect.value).toBe("deep");

    fireEvent.click(screen.getByRole("button", { name: "Import and analyse" }));
    await waitFor(() => {
      expect(onImportGames).toHaveBeenCalledWith(
        [result.games[1], result.games[2]],
        { analyse: true, depth: "deep" },
      );
    });
    expect(
      await screen.findByText(/Imported 2 game\(s\) and queued for deep/),
    ).toBeTruthy();
  });

  it("auto-defaults analysis depth to Quick when more than 10 games are selected", async () => {
    const games = Array.from({ length: 12 }, (_, i) => makeGame(i + 1));
    const onFetch = vi.fn().mockResolvedValue({
      ok: true,
      data: {
        games,
        variants_skipped: 0,
        total_found: 12,
        warning_message: null,
      },
    });
    const onImportGames = vi.fn().mockResolvedValue({
      ok: true,
      data: { importedCount: 12 },
    });
    const onLoadIdentities = vi.fn().mockResolvedValue({ ok: true, data: [] });

    render(
      <FetchGamesPanel
        onFetch={onFetch}
        onImportGames={onImportGames}
        onLoadIdentities={onLoadIdentities}
      />,
    );

    fireEvent.change(screen.getByLabelText("Username"), {
      target: { value: "ProlificPlayer" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));

    const depthSelect = (await screen.findByLabelText(
      "Analysis depth",
    )) as HTMLSelectElement;
    expect(depthSelect.value).toBe("quick");

    // Deselect all switches back to Deep when selecting <= 10.
    fireEvent.click(screen.getByRole("checkbox", { name: /Select all/ }));
    await waitFor(() => {
      expect(depthSelect.value).toBe("deep");
    });

    // Select all again switches back to Quick.
    fireEvent.click(screen.getByRole("checkbox", { name: /Select all/ }));
    await waitFor(() => {
      expect(depthSelect.value).toBe("quick");
    });

    fireEvent.click(screen.getByRole("button", { name: "Import selected" }));
    await waitFor(() => {
      expect(onImportGames).toHaveBeenCalledWith(games, {
        analyse: false,
        depth: null,
      });
    });
  });

  it("shows progress bar and cancels an in-flight fetch", async () => {
    let abortObserved = false;
    const onFetch = vi.fn<
      NonNullable<Parameters<typeof FetchGamesPanel>[0]["onFetch"]>
    >(
      (_req, options) =>
        new Promise((_resolve, reject) => {
          options.onProgress({
            stage: "Fetching archive 1 of 3...",
            current: 1,
            total: 3,
            games_found: 5,
          });
          options.signal.addEventListener("abort", () => {
            abortObserved = true;
            reject(new DOMException("Aborted", "AbortError"));
          });
        }),
    );
    const onLoadIdentities = vi.fn().mockResolvedValue({ ok: true, data: [] });

    render(
      <FetchGamesPanel onFetch={onFetch} onLoadIdentities={onLoadIdentities} />,
    );

    fireEvent.change(screen.getByLabelText("Username"), {
      target: { value: "SlowFetch" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));

    expect(
      await screen.findByRole("progressbar", { name: "Fetch progress" }),
    ).toBeTruthy();
    expect(screen.getByText("Fetching archive 1 of 3...")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Cancel" }));
    expect(abortObserved).toBe(true);
    expect(await screen.findByText("Fetch cancelled.")).toBeTruthy();
  });

  it("shows friendly errors for unknown user, offline, and rate limit", async () => {
    const onLoadIdentities = vi.fn().mockResolvedValue({ ok: true, data: [] });
    const onFetch = vi
      .fn()
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "NOT_FOUND",
          message: "Chess.com user 'nobody' was not found.",
          detail: "http_404",
          recovery: "Check spelling.",
        },
      })
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "IO",
          message: "Could not reach api.chess.com. You appear to be offline.",
          detail: "connect",
          recovery: "Check internet.",
        },
      })
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "IO",
          message: "Chess.com rate-limited this request.",
          detail: "http_429",
          recovery: "Wait 60s.",
        },
      });

    render(
      <FetchGamesPanel onFetch={onFetch} onLoadIdentities={onLoadIdentities} />,
    );

    fireEvent.change(screen.getByLabelText("Username"), {
      target: { value: "nobody" },
    });

    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));
    expect(
      await screen.findByText(/Could not find that Chess\.com username/),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));
    expect(await screen.findByText(/appear to be offline/)).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Fetch games" }));
    expect(
      await screen.findByText(/temporarily rate-limiting requests/),
    ).toBeTruthy();
  });
});
