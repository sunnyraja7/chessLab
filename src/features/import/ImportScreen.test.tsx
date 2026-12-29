// SPDX-License-Identifier: GPL-3.0-or-later

import {
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { ImportBatchReport } from "../../lib/ipc";
import { ImportScreen } from "./ImportScreen";

const importPgnTextMock = vi.fn();
const importPgnFileMock = vi.fn();
const importBatchesListMock = vi.fn();
const libraryRestoreMock = vi.fn();
const dialogOpenMock = vi.fn();

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: (...args: unknown[]) => dialogOpenMock(...args),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    importPgnText: (...args: unknown[]) => importPgnTextMock(...args),
    importPgnFile: (...args: unknown[]) => importPgnFileMock(...args),
    importBatchesList: (...args: unknown[]) => importBatchesListMock(...args),
    libraryRestore: (...args: unknown[]) => libraryRestoreMock(...args),
  };
});

beforeEach(() => {
  importPgnTextMock.mockReset();
  importPgnFileMock.mockReset();
  importBatchesListMock.mockReset();
  libraryRestoreMock.mockReset();
  dialogOpenMock.mockReset();
  importBatchesListMock.mockResolvedValue({ ok: true, data: [] });
});

afterEach(() => {
  cleanup();
});

describe("ImportScreen", () => {
  it("imports pasted PGN text and displays summary counters, duplicates, variants, and malformed retry", async () => {
    const report: ImportBatchReport = {
      batch_id: 7,
      encoding: "utf8",
      found: 5,
      imported: 1,
      exact_duplicates: 1,
      restored: 0,
      possible_variants: 1,
      unsupported_variants: 1,
      failed: 1,
      truncated_by_limit: false,
      limit_error: null,
      items: [
        {
          status: "imported",
          game_number: 1,
          game_id: 101,
          user_color: "white",
        },
        {
          status: "exact_duplicate_skipped",
          game_number: 2,
          existing_game_id: 88,
        },
        {
          status: "content_conflict_needs_decision",
          game_number: 3,
          existing_game_id: 90,
        },
        {
          status: "unsupported_variant",
          game_number: 4,
          variant: "Crazyhouse",
        },
        {
          status: "failed",
          game_number: 5,
          failure: {
            game_number: 5,
            move_number: 2,
            offending_token: "Qxh9",
            reason: "Illegal move token 'Qxh9'.",
            code: "PGN_ILLEGAL_MOVE",
            original_pgn: '[White "A"][Black "B"] 1. e4 e5 2. Qxh9 *',
            encoding: "utf8",
          },
        },
      ],
    };

    const retryReport: ImportBatchReport = {
      batch_id: 8,
      encoding: "utf8",
      found: 1,
      imported: 1,
      exact_duplicates: 0,
      restored: 0,
      possible_variants: 0,
      unsupported_variants: 0,
      failed: 0,
      truncated_by_limit: false,
      limit_error: null,
      items: [
        {
          status: "imported",
          game_number: 1,
          game_id: 102,
          user_color: "white",
        },
      ],
    };

    importPgnTextMock
      .mockResolvedValueOnce({ ok: true, data: report })
      .mockResolvedValueOnce({ ok: true, data: retryReport });

    render(<ImportScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "PGN file / paste" }));
    const textarea = screen.getByLabelText("Paste PGN text");
    fireEvent.change(textarea, {
      target: { value: '[White "A"][Black "B"] 1. e4 e5 *' },
    });
    fireEvent.click(screen.getByRole("button", { name: "Import PGN text" }));

    expect(await screen.findByText("Partial import completed")).toBeTruthy();
    expect(screen.getByText(/Crazyhouse/)).toBeTruthy();
    expect(screen.getByText(/Move 2/)).toBeTruthy();
    expect(screen.getByText(/Token "Qxh9"/)).toBeTruthy();

    // Edit raw PGN and retry failed game
    const retryBox = screen.getByLabelText("Raw PGN (edit and retry)");
    fireEvent.change(retryBox, {
      target: { value: '[White "A"][Black "B"] 1. e4 e5 2. Nf3 *' },
    });
    fireEvent.click(screen.getByRole("button", { name: "Retry edited PGN" }));

    await waitFor(() => {
      expect(importPgnTextMock).toHaveBeenCalledTimes(2);
    });
    expect(importPgnTextMock.mock.calls[1]?.[0]).toContain("2. Nf3");
  });

  it("resolves content conflicts and restores soft-deleted duplicates", async () => {
    const initialReport: ImportBatchReport = {
      batch_id: 11,
      encoding: "utf8",
      found: 2,
      imported: 0,
      exact_duplicates: 0,
      restored: 0,
      possible_variants: 0,
      unsupported_variants: 0,
      failed: 0,
      truncated_by_limit: false,
      limit_error: null,
      items: [
        {
          status: "content_conflict_needs_decision",
          game_number: 1,
          existing_game_id: 55,
        },
        {
          status: "soft_deleted_needs_restore",
          game_number: 2,
          existing_game_id: 66,
          deleted_at: "2026-12-20T00:00:00Z",
        },
      ],
    };

    const mergedReport: ImportBatchReport = {
      ...initialReport,
      batch_id: 12,
      items: [
        {
          status: "merged_into_existing",
          game_number: 1,
          existing_game_id: 55,
          clocks_added: 12,
          comments_added: 3,
        },
      ],
    };

    importPgnTextMock
      .mockResolvedValueOnce({ ok: true, data: initialReport })
      .mockResolvedValueOnce({ ok: true, data: mergedReport });
    libraryRestoreMock.mockResolvedValueOnce({
      ok: true,
      data: {
        games_affected: 1,
        puzzles_affected: 2,
        snapshot_manifest: null,
      },
    });

    render(<ImportScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "PGN file / paste" }));
    fireEvent.change(screen.getByLabelText("Paste PGN text"), {
      target: { value: "1. e4 e5 *" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Import PGN text" }));

    expect(
      await screen.findByRole("button", { name: "Restore game #66" }),
    ).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Restore game #66" }));
    await waitFor(() => {
      expect(libraryRestoreMock).toHaveBeenCalledWith([66]);
    });
    expect(
      await screen.findByText(/Restored game #66 from the Recycle Bin/),
    ).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Merge clocks & comments" }),
    );
    await waitFor(() => {
      expect(importPgnTextMock).toHaveBeenCalledTimes(2);
    });
    expect(importPgnTextMock.mock.calls[1]?.[1]?.content_conflict).toBe(
      "merge_clocks_comments",
    );
  });

  it("picks native PGN file via dialog.open and calls importPgnFile", async () => {
    dialogOpenMock.mockResolvedValueOnce(["/home/user/games.pgn"]);
    importPgnFileMock.mockResolvedValueOnce({
      ok: true,
      data: {
        batch_id: 21,
        encoding: "utf8_bom",
        found: 1,
        imported: 1,
        exact_duplicates: 0,
        restored: 0,
        possible_variants: 0,
        unsupported_variants: 0,
        failed: 0,
        truncated_by_limit: false,
        limit_error: null,
        items: [
          {
            status: "imported",
            game_number: 1,
            game_id: 300,
            user_color: "black",
          },
        ],
      },
    });

    render(<ImportScreen />);
    fireEvent.click(screen.getByRole("tab", { name: "PGN file / paste" }));
    fireEvent.click(screen.getByRole("button", { name: "Choose PGN file" }));

    await waitFor(() => {
      expect(importPgnFileMock).toHaveBeenCalledWith(
        "/home/user/games.pgn",
        expect.objectContaining({ source: "file" }),
      );
    });
    expect(await screen.findByText(/utf8_bom/)).toBeTruthy();
  });

  it("does not render Manual Input or Screenshot Import controls", () => {
    render(<ImportScreen />);
    expect(screen.queryByRole("tab", { name: "Manual Input" })).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Screenshot Import" }),
    ).toBeNull();
    expect(
      screen.queryByRole("button", { name: "Import screenshot" }),
    ).toBeNull();
  });

  it("handles global Ctrl+V paste into PGN textarea", async () => {
    render(<ImportScreen />);
    const pasteEvent = new Event("paste", {
      bubbles: true,
      cancelable: true,
    }) as ClipboardEvent;
    Object.defineProperty(pasteEvent, "clipboardData", {
      value: {
        getData: (type: string) => (type === "text/plain" ? "1. d4 d5 *" : ""),
      },
    });
    window.dispatchEvent(pasteEvent);

    const textarea = (await screen.findByLabelText(
      "Paste PGN text",
    )) as HTMLTextAreaElement;
    expect(textarea.value).toBe("1. d4 d5 *");
  });
});
