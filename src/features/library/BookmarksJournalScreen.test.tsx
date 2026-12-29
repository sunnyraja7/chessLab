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
import type { Bookmark, JournalEntry, TrainingCalendar } from "../../lib/ipc";
import { STARTING_FEN } from "../board";
import { BookmarksJournalScreen } from "./BookmarksJournalScreen";

const ipcMock = vi.hoisted(() => ({
  bookmarksList: vi.fn(),
  bookmarksSave: vi.fn(),
  bookmarksDelete: vi.fn(),
  journalList: vi.fn(),
  journalSave: vi.fn(),
  journalDelete: vi.fn(),
  statsTrainingCalendar: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    bookmarksList: (...args: unknown[]) => ipcMock.bookmarksList(...args),
    bookmarksSave: (...args: unknown[]) => ipcMock.bookmarksSave(...args),
    bookmarksDelete: (...args: unknown[]) => ipcMock.bookmarksDelete(...args),
    journalList: (...args: unknown[]) => ipcMock.journalList(...args),
    journalSave: (...args: unknown[]) => ipcMock.journalSave(...args),
    journalDelete: (...args: unknown[]) => ipcMock.journalDelete(...args),
    statsTrainingCalendar: (...args: unknown[]) =>
      ipcMock.statsTrainingCalendar(...args),
  };
});

const SAMPLE_FEN =
  "r1bqkbnr/pppp1ppp/2n5/4p3/2B1P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3";

const BOOKMARK_1: Bookmark = {
  id: 1,
  game_id: 42,
  ply: 5,
  fen: SAMPLE_FEN,
  title: "Italian development",
  created_at: "2026-12-20T10:15:00Z",
};

const BOOKMARK_2: Bookmark = {
  id: 2,
  game_id: null,
  ply: null,
  fen: STARTING_FEN,
  title: "Start study",
  created_at: "2026-12-21T12:00:00Z",
};

const JOURNAL_1: JournalEntry = {
  id: 10,
  game_id: 7,
  body: "Missed a knight fork on move 18 under time pressure.",
  created_at: "2026-12-19T18:30:00Z",
};

const JOURNAL_2: JournalEntry = {
  id: 11,
  game_id: null,
  body: "Reviewed rook endgames for 25 minutes.",
  created_at: "2026-12-22T09:00:00Z",
};

const CALENDAR_DATA: TrainingCalendar = {
  from_date: "2026-12-01",
  to_date: "2026-12-28",
  total_events: 9,
  active_days: 3,
  longest_streak_days: 2,
  current_streak_days: 1,
  totals_by_kind: {
    puzzle_attempt: 7,
    game_review: 2,
  },
  days: [
    {
      date: "2026-12-20",
      total_count: 3,
      by_kind: { puzzle_attempt: 3 },
    },
    {
      date: "2026-12-21",
      total_count: 2,
      by_kind: { puzzle_attempt: 1, game_review: 1 },
    },
    {
      date: "2026-12-28",
      total_count: 4,
      by_kind: { puzzle_attempt: 3, game_review: 1 },
    },
  ],
};

beforeEach(() => {
  vi.clearAllMocks();
});

afterEach(() => {
  cleanup();
});

describe("BookmarksJournalScreen", () => {
  it("shows honest empty state and handles manual FEN bookmark validation and creation", async () => {
    ipcMock.bookmarksList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.bookmarksSave.mockResolvedValue({ ok: true, data: BOOKMARK_1 });

    render(<BookmarksJournalScreen />);

    expect(
      await screen.findByText("No position bookmarks saved yet"),
    ).toBeTruthy();

    const addButton = screen.getAllByRole("button", {
      name: "Add bookmark",
    })[0];
    if (!addButton) throw new Error("Expected Add bookmark button");
    fireEvent.click(addButton);

    fireEvent.change(screen.getByLabelText(/Position FEN/i), {
      target: { value: "not-a-valid-fen" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save bookmark" }));

    expect(await screen.findByRole("alert")).toBeTruthy();
    expect(ipcMock.bookmarksSave).not.toHaveBeenCalled();

    fireEvent.change(screen.getByLabelText(/Position FEN/i), {
      target: { value: SAMPLE_FEN },
    });
    fireEvent.change(screen.getByLabelText(/Title \(optional\)/i), {
      target: { value: "Italian development" },
    });
    fireEvent.change(screen.getByLabelText(/Game ID \(optional\)/i), {
      target: { value: "42" },
    });
    fireEvent.change(screen.getByLabelText(/Ply \(optional\)/i), {
      target: { value: "5" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save bookmark" }));

    await waitFor(() => {
      expect(ipcMock.bookmarksSave).toHaveBeenCalledWith({
        id: null,
        game_id: 42,
        ply: 5,
        fen: SAMPLE_FEN,
        title: "Italian development",
      });
    });

    expect(await screen.findByText("Bookmark saved.")).toBeTruthy();
    const preview = screen.getByLabelText(/Preview board for/i);
    expect(preview.getAttribute("data-fen")).toBe(SAMPLE_FEN);
    expect(preview.getAttribute("data-readonly")).toBe("true");
  });

  it("supports error state with retry when bookmarksList fails", async () => {
    ipcMock.bookmarksList.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "IPC_UNAVAILABLE",
        message: "Backend unavailable.",
        detail: null,
        recovery: "Launch desktop app.",
      },
    });
    ipcMock.bookmarksList.mockResolvedValueOnce({
      ok: true,
      data: [BOOKMARK_1],
    });

    render(<BookmarksJournalScreen />);

    expect(await screen.findByText("Unable to load bookmarks")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));

    expect(await screen.findByText("Saved positions (1)")).toBeTruthy();
    expect(ipcMock.bookmarksList).toHaveBeenCalledTimes(2);
  });

  it("navigates to Explorer and Review via chesslab:navigate and confirms bookmark deletion", async () => {
    ipcMock.bookmarksList.mockResolvedValue({
      ok: true,
      data: [BOOKMARK_1, BOOKMARK_2],
    });
    ipcMock.bookmarksDelete.mockResolvedValue({ ok: true, data: undefined });

    const navEvents: unknown[] = [];
    const listener = (ev: Event) => {
      navEvents.push((ev as CustomEvent).detail);
    };
    window.addEventListener("chesslab:navigate", listener);

    try {
      render(<BookmarksJournalScreen />);

      expect(await screen.findByText("Saved positions (2)")).toBeTruthy();

      fireEvent.click(screen.getByRole("button", { name: "Open in Explorer" }));
      fireEvent.click(screen.getByRole("button", { name: "Open in Review" }));

      expect(navEvents).toEqual([
        {
          screen: "position-explorer",
          fen: SAMPLE_FEN,
          gameId: 42,
          ply: 5,
        },
        {
          screen: "review",
          gameId: 42,
          ply: 5,
          fen: SAMPLE_FEN,
        },
      ]);

      // Delete requires confirmation
      fireEvent.click(screen.getByRole("button", { name: "Delete bookmark" }));
      const dialog = screen.getByRole("alertdialog", {
        name: "Confirm bookmark deletion",
      });
      fireEvent.click(within(dialog).getByRole("button", { name: "Cancel" }));
      expect(ipcMock.bookmarksDelete).not.toHaveBeenCalled();

      fireEvent.click(screen.getByRole("button", { name: "Delete bookmark" }));
      fireEvent.click(
        within(
          screen.getByRole("alertdialog", {
            name: "Confirm bookmark deletion",
          }),
        ).getByRole("button", { name: "Confirm delete" }),
      );

      await waitFor(() => {
        expect(ipcMock.bookmarksDelete).toHaveBeenCalledWith(1);
      });
      expect(await screen.findByText("Bookmark deleted.")).toBeTruthy();
      expect(screen.getByText("Saved positions (1)")).toBeTruthy();
    } finally {
      window.removeEventListener("chesslab:navigate", listener);
    }
  });

  it("supports Chess Journal empty state, create, edit, search filter, and confirmed delete", async () => {
    ipcMock.bookmarksList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.journalList
      .mockResolvedValueOnce({ ok: true, data: [] })
      .mockResolvedValue({ ok: true, data: [JOURNAL_1] });
    ipcMock.journalSave
      .mockResolvedValueOnce({ ok: true, data: JOURNAL_1 })
      .mockResolvedValueOnce({
        ok: true,
        data: { ...JOURNAL_1, body: "Updated fork note." },
      })
      .mockResolvedValueOnce({ ok: true, data: JOURNAL_2 });
    ipcMock.journalDelete.mockResolvedValue({ ok: true, data: undefined });

    render(<BookmarksJournalScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "Chess Journal" }));

    expect(await screen.findByText("No journal entries yet")).toBeTruthy();

    // Create entry
    fireEvent.change(screen.getByLabelText("Reflection / study note"), {
      target: { value: JOURNAL_1.body },
    });
    fireEvent.change(screen.getByLabelText("Linked Game ID (optional)"), {
      target: { value: "7" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add entry" }));

    await waitFor(() => {
      expect(ipcMock.journalSave).toHaveBeenCalledWith({
        id: null,
        game_id: 7,
        body: JOURNAL_1.body,
      });
    });
    expect(await screen.findByText(JOURNAL_1.body)).toBeTruthy();

    // Edit entry
    fireEvent.click(screen.getByRole("button", { name: "Edit" }));
    expect(
      (screen.getByLabelText("Linked Game ID (optional)") as HTMLInputElement)
        .disabled,
    ).toBe(true);
    fireEvent.change(screen.getByLabelText("Reflection / study note"), {
      target: { value: "Updated fork note." },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save changes" }));

    await waitFor(() => {
      expect(ipcMock.journalSave).toHaveBeenCalledWith({
        id: 10,
        game_id: null,
        body: "Updated fork note.",
      });
    });
    expect(await screen.findByText("Updated fork note.")).toBeTruthy();

    // Search filter
    fireEvent.change(screen.getByPlaceholderText("Search journal entries…"), {
      target: { value: "fork" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Search" }));
    await waitFor(() => {
      expect(ipcMock.journalList).toHaveBeenLastCalledWith({ search: "fork" });
    });

    // Delete with confirmation
    fireEvent.click(screen.getByRole("button", { name: "Delete" }));
    fireEvent.click(screen.getByRole("button", { name: "Confirm delete" }));
    await waitFor(() => {
      expect(ipcMock.journalDelete).toHaveBeenCalledWith(10);
    });
    expect(await screen.findByText("Journal entry deleted.")).toBeTruthy();
  });

  it("renders Training Calendar streaks, accessible heatmap counts, and activity-kind breakdown", async () => {
    ipcMock.bookmarksList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.statsTrainingCalendar.mockResolvedValue({
      ok: true,
      data: CALENDAR_DATA,
    });

    render(<BookmarksJournalScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "Training Calendar" }));

    expect(
      await screen.findByLabelText("Training calendar summary"),
    ).toBeTruthy();
    const summary = screen.getByLabelText("Training calendar summary");
    expect(within(summary).getByText("Active days")).toBeTruthy();
    expect(within(summary).getByText("3")).toBeTruthy();
    expect(within(summary).getByText("2")).toBeTruthy();
    expect(within(summary).getByText("1")).toBeTruthy();
    expect(within(summary).getByText("9")).toBeTruthy();

    const grid = screen.getByRole("table", {
      name: "Training activity heatmap grid",
    });
    expect(grid).toBeTruthy();
    const breakdown = screen.getByLabelText("Breakdown by activity kind");
    expect(within(breakdown).getByText("Puzzle attempt")).toBeTruthy();
    expect(within(breakdown).getByText("7 (78%)")).toBeTruthy();
    expect(within(breakdown).getByText("Game review")).toBeTruthy();
    expect(within(breakdown).getByText("2 (22%)")).toBeTruthy();
  });

  it("shows honest empty state on Training Calendar when total_events is 0", async () => {
    ipcMock.bookmarksList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.statsTrainingCalendar.mockResolvedValue({
      ok: true,
      data: {
        from_date: "2026-12-01",
        to_date: "2026-12-28",
        total_events: 0,
        active_days: 0,
        longest_streak_days: 0,
        current_streak_days: 0,
        totals_by_kind: {},
        days: [],
      },
    });

    render(<BookmarksJournalScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "Training Calendar" }));

    expect(
      await screen.findByText("No training activity logged in this range"),
    ).toBeTruthy();
  });
});
