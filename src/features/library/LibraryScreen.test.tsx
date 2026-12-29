// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { GamePage } from "../../lib/ipc";
import { LibraryScreen } from "./LibraryScreen";

const libraryQueryGamesMock = vi.fn();
const analysisEnqueueBatchMock = vi.fn();
const librarySoftDeleteMock = vi.fn();
const libraryRestoreMock = vi.fn();
const libraryPermanentDeleteMock = vi.fn();
const libraryPurgeExpiredMock = vi.fn();
const pgnExportCollectionMock = vi.fn();
const libraryExportJsonMock = vi.fn();
const dialogSaveMock = vi.fn();

vi.mock("@tauri-apps/plugin-dialog", () => ({
  save: (...args: unknown[]) => dialogSaveMock(...args),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    libraryQueryGames: (...args: unknown[]) => libraryQueryGamesMock(...args),
    analysisEnqueueBatch: (...args: unknown[]) =>
      analysisEnqueueBatchMock(...args),
    librarySoftDelete: (...args: unknown[]) => librarySoftDeleteMock(...args),
    libraryRestore: (...args: unknown[]) => libraryRestoreMock(...args),
    libraryPermanentDelete: (...args: unknown[]) =>
      libraryPermanentDeleteMock(...args),
    libraryPurgeExpired: (...args: unknown[]) =>
      libraryPurgeExpiredMock(...args),
    pgnExportCollection: (...args: unknown[]) =>
      pgnExportCollectionMock(...args),
    libraryExportJson: (...args: unknown[]) => libraryExportJsonMock(...args),
  };
});

function sampleGame(overrides: Partial<GameListItem> = {}): GameListItem {
  return {
    id: 1,
    uuid: "uuid-1",
    white: "Alice",
    black: "Bob",
    white_elo: 1650,
    black_elo: 1620,
    played_date: "2026-12-10",
    utc_time: "12:00:00",
    result: "1-0",
    user_color: "white",
    platform: "lichess",
    time_control: "600+0",
    base_seconds: 600,
    increment_seconds: 0,
    eco: "C50",
    opening_name: "Italian Game",
    ply_count: 54,
    analysis_status: "complete",
    current_run_id: 10,
    owner_accuracy: 82.5,
    owner_acpl: 34.0,
    white_accuracy: 82.5,
    black_accuracy: 77.1,
    blunder_count: 1,
    note_count: 2,
    has_bookmarks: true,
    version_group_id: null,
    is_primary: true,
    created_at: "2026-12-10T12:05:00Z",
    updated_at: "2026-12-10T12:10:00Z",
    deleted_at: null,
    ...overrides,
  };
}

function emptyPage(): GamePage {
  return { items: [], total: 0, page: 1, page_size: 50 };
}

beforeEach(() => {
  libraryQueryGamesMock.mockReset();
  analysisEnqueueBatchMock.mockReset();
  librarySoftDeleteMock.mockReset();
  libraryRestoreMock.mockReset();
  libraryPermanentDeleteMock.mockReset();
  libraryPurgeExpiredMock.mockReset();
  pgnExportCollectionMock.mockReset();
  libraryExportJsonMock.mockReset();
  dialogSaveMock.mockReset();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

afterEach(() => {
  cleanup();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

describe("LibraryScreen", () => {
  it("shows empty state when library has no games", async () => {
    libraryQueryGamesMock.mockResolvedValue({ ok: true, data: emptyPage() });
    render(<LibraryScreen />);
    expect(await screen.findByText("Your game library is empty")).toBeTruthy();
  });

  it("shows error state and retries cleanly", async () => {
    libraryQueryGamesMock
      .mockResolvedValueOnce({
        ok: false,
        error: {
          code: "DATABASE_READ_ONLY",
          message: "Database is read-only.",
          detail: null,
          recovery: "Check directory permissions.",
        },
      })
      .mockResolvedValueOnce({ ok: true, data: emptyPage() });

    render(<LibraryScreen />);
    expect(await screen.findByText("Library unavailable")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Your game library is empty")).toBeTruthy();
  });

  it("supports server-side search, filters, sorting, bulk batch analysis, and PGN/JSON exports", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    const game = sampleGame();
    libraryQueryGamesMock.mockResolvedValue({
      ok: true,
      data: { items: [game], total: 1, page: 1, page_size: 50 },
    });
    analysisEnqueueBatchMock.mockResolvedValueOnce({
      ok: true,
      data: {
        enqueued: [
          {
            id: 9,
            game_id: 1,
            profile_json: '{"profile":"quick"}',
            priority: 0,
            status: "queued",
            next_ply: 0,
            attempts: 0,
            last_error: null,
            created_at: "2026-12-28T00:00:00Z",
            updated_at: "2026-12-28T00:00:00Z",
          },
        ],
        skipped_active: [],
        failed: [],
      },
    });
    dialogSaveMock
      .mockResolvedValueOnce("/tmp/export.pgn")
      .mockResolvedValueOnce("/tmp/export.json");
    pgnExportCollectionMock.mockResolvedValueOnce({
      ok: true,
      data: { pgn: "...", game_count: 1, written_path: "/tmp/export.pgn" },
    });
    libraryExportJsonMock.mockResolvedValueOnce({
      ok: true,
      data: {
        format: "chesslab-export",
        export_schema_version: 1,
        db_schema_version: 1,
        app_version: "0.1.0",
        exported_at: "2026-12-28T00:00:00Z",
        row_counts: { games: 1 },
        written_path: "/tmp/export.json",
        byte_length: 1024,
        json_preview: null,
      },
    });

    render(<LibraryScreen />);
    expect(await screen.findByText("Alice")).toBeTruthy();
    expect(screen.getByText("82.5%")).toBeTruthy();

    // Open filters and search
    fireEvent.click(screen.getByRole("button", { name: "More filters" }));
    fireEvent.change(
      screen.getByPlaceholderText("Search player, opening, ECO, or notes..."),
      { target: { value: "Italian" } },
    );
    fireEvent.change(screen.getByLabelText("Has blunders"), {
      target: { value: "true" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Apply" }));

    await waitFor(() => {
      const lastCall = libraryQueryGamesMock.mock.calls.at(-1)?.[0];
      expect(lastCall?.filter?.search).toBe("Italian");
      expect(lastCall?.filter?.has_blunders).toBe(true);
    });

    // Sort by Accuracy
    fireEvent.click(screen.getByRole("button", { name: /Accuracy/ }));
    await waitFor(() => {
      const lastCall = libraryQueryGamesMock.mock.calls.at(-1)?.[0];
      expect(lastCall?.sort_by).toBe("accuracy");
    });

    // Select row and enqueue batch analysis with Quick profile
    fireEvent.click(screen.getByLabelText("Select game #1: Alice vs Bob"));
    fireEvent.change(screen.getByLabelText("Batch analysis profile"), {
      target: { value: "quick" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Analyse selected" }));

    await waitFor(() => {
      expect(analysisEnqueueBatchMock).toHaveBeenCalledWith([1], {
        profile: "quick",
      });
    });

    // Export annotated PGN & JSON
    fireEvent.change(screen.getByLabelText("PGN export mode"), {
      target: { value: "annotated" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Export all PGN" }));
    await waitFor(() => {
      expect(pgnExportCollectionMock).toHaveBeenCalledWith({
        gameIds: null,
        mode: "annotated",
        includeDeleted: false,
        outputPath: "/tmp/export.pgn",
      });
    });

    fireEvent.click(screen.getByRole("button", { name: "Export JSON" }));
    await waitFor(() => {
      expect(libraryExportJsonMock).toHaveBeenCalledWith({
        outputPath: "/tmp/export.json",
        includeDeleted: true,
        includeEngineEvals: false,
      });
    });
  });

  it("requires confirmation for soft delete and asks deletePuzzles on Recycle Bin permanent delete & purge", async () => {
    const recycled = sampleGame({
      id: 77,
      white: "OldWhite",
      black: "OldBlack",
      deleted_at: "2026-12-25T00:00:00Z",
    });

    libraryQueryGamesMock.mockImplementation(async (query) => {
      if (query?.filter?.deleted_only) {
        return {
          ok: true,
          data: { items: [recycled], total: 1, page: 1, page_size: 50 },
        };
      }
      return {
        ok: true,
        data: { items: [sampleGame()], total: 1, page: 1, page_size: 50 },
      };
    });

    librarySoftDeleteMock.mockResolvedValueOnce({
      ok: true,
      data: { games_affected: 1, puzzles_affected: 2, snapshot_manifest: null },
    });
    libraryPermanentDeleteMock.mockResolvedValueOnce({
      ok: true,
      data: { games_affected: 1, puzzles_affected: 2, snapshot_manifest: null },
    });
    libraryPurgeExpiredMock.mockResolvedValueOnce({
      ok: true,
      data: { games_affected: 0, puzzles_affected: 0, snapshot_manifest: null },
    });

    render(<LibraryScreen />);
    expect(await screen.findByText("Alice")).toBeTruthy();

    // Soft delete requires confirmation
    fireEvent.click(screen.getByLabelText("Select game #1: Alice vs Bob"));
    fireEvent.click(
      screen.getByRole("button", { name: "Move to Recycle Bin" }),
    );
    expect(librarySoftDeleteMock).not.toHaveBeenCalled();
    expect(screen.getByRole("alertdialog")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Confirm move to Recycle Bin" }),
    );
    await waitFor(() => {
      expect(librarySoftDeleteMock).toHaveBeenCalledWith([1]);
    });

    // Switch to Recycle Bin tab
    fireEvent.click(screen.getByRole("tab", { name: /Recycle Bin/ }));
    expect(await screen.findByText("OldWhite")).toBeTruthy();

    // Permanent delete asks deletePuzzles boolean confirmation
    fireEvent.click(
      screen.getByLabelText("Select game #77: OldWhite vs OldBlack"),
    );
    fireEvent.click(screen.getByRole("button", { name: "Delete permanently" }));
    expect(libraryPermanentDeleteMock).not.toHaveBeenCalled();

    const checkbox = screen.getByLabelText(
      /Also delete puzzles generated from these games/,
    ) as HTMLInputElement;
    expect(checkbox.checked).toBe(false);
    fireEvent.click(checkbox);
    expect(checkbox.checked).toBe(true);

    fireEvent.click(
      screen.getByRole("button", { name: "Confirm permanent delete" }),
    );
    await waitFor(() => {
      expect(libraryPermanentDeleteMock).toHaveBeenCalledWith([77], true);
    });

    // Purge expired also prompts with deletePuzzles boolean
    fireEvent.click(screen.getByRole("button", { name: /Purge expired/ }));
    fireEvent.click(
      screen.getByRole("button", { name: "Confirm purge expired" }),
    );
    await waitFor(() => {
      expect(libraryPurgeExpiredMock).toHaveBeenCalledWith(false);
    });
  });

  it("displays W/B accuracy for complete games with unknown owner color and never renders 'C25 —'", async () => {
    const g = sampleGame({
      id: 2,
      white: "4roti",
      black: "DefensibleComp",
      user_color: null,
      eco: "C25",
      opening_name: null,
      analysis_status: "complete",
      owner_accuracy: null,
      white_accuracy: 90.5,
      black_accuracy: 80.3,
    });
    libraryQueryGamesMock.mockResolvedValue({
      ok: true,
      data: { items: [g], total: 1, page: 1, page_size: 50 },
    });

    render(<LibraryScreen />);
    expect(await screen.findByText("W 90.5% / B 80.3%")).toBeTruthy();
    expect(screen.getByText("C25")).toBeTruthy();
    expect(screen.queryByText(/C25\s*—/)).toBeNull();
  });
});
