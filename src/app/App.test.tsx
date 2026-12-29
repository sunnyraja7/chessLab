// SPDX-License-Identifier: GPL-3.0-or-later

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  within,
} from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { App } from "./App";

const listenHandlers = new Map<string, (event: { payload: unknown }) => void>();

vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(
    async (event: string, cb: (event: { payload: unknown }) => void) => {
      listenHandlers.set(event, cb);
      return () => {
        listenHandlers.delete(event);
      };
    },
  ),
}));

let dbStateOverride: Record<string, unknown> | null = null;
let identitiesListOverride: Array<{
  id: number;
  platform: string;
  username: string;
}> | null = null;
const identitiesAdded: Array<{ platform: string; username: string }> = [];
const pausedJobs: number[] = [];

function defaultDbStatus() {
  return {
    state: "ready",
    schema_version: 1,
    max_schema_version: 1,
    db_size_bytes: 4096,
    db_path: "/tmp/ChessLabData/chesslab.db",
    game_count: 0,
    startup_recovery: {
      jobs_requeued: 0,
      runs_marked_partial: 0,
      games_status_synced: 0,
    },
    backup_reminder: {
      should_remind: false,
      days_since_backup: null,
      games_since_backup: 0,
      last_backup_at: null,
      total_games: 0,
    },
    error: null,
  };
}

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string, args?: Record<string, unknown>) => {
    switch (cmd) {
      case "app_info":
        return {
          name: "CHESSLAB",
          version: "0.1.0",
          identifier: "app.chesslab.desktop",
          license: "GPL-3.0-or-later",
        };
      case "app_health":
        return {
          status: dbStateOverride ? "degraded" : "ok",
          logging_ready: true,
          logging_error: null,
          data_dir: "/tmp/ChessLabData",
          debug_logging: false,
          db_status: dbStateOverride ? String(dbStateOverride.state) : "ready",
          db_error: dbStateOverride ? "Database unavailable" : null,
        };
      case "db_status":
        return dbStateOverride ?? defaultDbStatus();
      case "settings_get":
        return {
          key: String(args?.key ?? "theme"),
          value_json: '"dark"',
        };
      case "settings_set":
        return {
          key: String(args?.key ?? "theme"),
          value_json: String(args?.valueJson ?? '"dark"'),
        };
      case "identities_list":
        return (
          identitiesListOverride ?? [
            { id: 1, platform: "chess.com", username: "4roti" },
          ]
        );
      case "identities_add": {
        const plat = String(args?.platform ?? "chess.com");
        const user = String(args?.username ?? "");
        identitiesAdded.push({ platform: plat, username: user });
        return { id: 99, platform: plat, username: user };
      }
      case "identities_rematch":
        return {
          games_checked: 2,
          games_updated: 2,
          puzzles_created: 1,
          openings_backfilled: 0,
        };
      case "backup_list":
        return [];
      case "analysis_queue_summary":
        return {
          queued: 0,
          running: 1,
          paused: 0,
          done: 0,
          failed: 0,
          cancelled: 0,
          total: 1,
        };
      case "analysis_queue_list":
        return [
          {
            id: 77,
            game_id: 9,
            profile_json: '{"profile":"deep"}',
            priority: 1,
            status: "running",
            next_ply: 5,
            attempts: 1,
            last_error: null,
            created_at: "2026-12-28T00:00:00Z",
            updated_at: "2026-12-28T00:00:00Z",
          },
        ];
      case "analysis_pause":
        pausedJobs.push(Number(args?.jobId));
        return {
          id: Number(args?.jobId),
          game_id: 9,
          profile_json: '{"profile":"deep"}',
          priority: 1,
          status: "paused",
          next_ply: 5,
          attempts: 1,
          last_error: null,
          created_at: "2026-12-28T00:00:00Z",
          updated_at: "2026-12-28T00:00:01Z",
        };
      case "engine_status":
        return {
          state: "idle",
          binary_path: "/opt/stockfish",
          binary_exists: true,
          info: null,
        };
      default:
        return null;
    }
  }),
}));

const EXPECTED_SCREENS = [
  "Dashboard",
  "Import",
  "Library",
  "Review",
  "Training",
  "My Insights",
  "Queue",
  "Settings",
];

afterEach(() => {
  cleanup();
  dbStateOverride = null;
  identitiesListOverride = null;
  identitiesAdded.length = 0;
  pausedJobs.length = 0;
  window.sessionStorage.clear();
  listenHandlers.clear();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  delete document.documentElement.dataset.theme;
});

describe("App shell", () => {
  it("renders the 8 primary navigation screens sequentially and lazy-loads views", async () => {
    render(<App />);

    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    const buttons = within(nav).getAllByRole("button");
    expect(buttons).toHaveLength(8);

    for (const [index, label] of EXPECTED_SCREENS.entries()) {
      const btn = within(nav).getByRole("button", { name: label });
      const glyph = String(index + 1).padStart(2, "0");
      expect(btn.textContent).toContain(glyph);
    }

    expect(
      within(nav)
        .getByRole("button", { name: "Dashboard" })
        .getAttribute("aria-current"),
    ).toBe("page");

    expect(
      await screen.findByRole("heading", { name: "Dashboard" }),
    ).toBeTruthy();
    expect(screen.getByText("Ctrl+V: Paste")).toBeTruthy();

    for (const label of [
      "Import",
      "Library",
      "Review",
      "Training",
      "My Insights",
      "Queue",
    ]) {
      fireEvent.click(within(nav).getByRole("button", { name: label }));
      expect(
        await screen.findByRole("heading", { name: label }, { timeout: 15000 }),
      ).toBeTruthy();
      expect(
        within(nav)
          .getByRole("button", { name: label })
          .getAttribute("aria-current"),
      ).toBe("page");
    }
  }, 30_000);

  it("defaults to dark theme and switches cleanly to light theme from Settings", async () => {
    render(<App />);
    expect(document.documentElement.dataset.theme).toBe("dark");
    expect(screen.getByText("Theme: dark")).toBeTruthy();

    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    fireEvent.click(within(nav).getByRole("button", { name: /Settings/ }));

    const lightButton = await screen.findByRole("button", {
      name: "Light theme",
    });
    fireEvent.click(lightButton);

    expect(document.documentElement.dataset.theme).toBe("light");
    expect(lightButton.getAttribute("aria-pressed")).toBe("true");
    expect(screen.getByText("Theme: light")).toBeTruthy();
  });

  it("shows idle status bar with offline badge outside Tauri and disables controls honestly", async () => {
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    expect(screen.getByText("Queue idle")).toBeTruthy();
    expect(screen.getByText("Offline — local only")).toBeTruthy();
    expect(screen.getByText("Engine: standby")).toBeTruthy();
    const controls = screen.getByRole("group", { name: "Queue controls" });
    for (const name of [/Pause queue/, /Resume queue/, /Cancel queue/]) {
      const btn = within(controls).getByRole("button", {
        name,
      }) as HTMLButtonElement;
      expect(btn.disabled).toBe(true);
    }
  });

  it("streams live analysis progress, backup reminder dot, and Pause control in StatusBar", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    dbStateOverride = null;
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    await act(async () => {
      await Promise.resolve();
    });

    const progressListener = listenHandlers.get("chesslab://analysis-progress");
    expect(progressListener).toBeDefined();
    act(() => {
      progressListener?.({
        payload: {
          job_id: 77,
          run_id: 1,
          game_id: 9,
          profile_label: "Deep",
          stage: "running",
          done_plies: 10,
          position_index: 10,
          total_plies: 40,
          current_ply: 11,
          depth: 18,
          nodes: 500000,
          nps: 1000000,
          elapsed_ms: 5000,
          eta_seconds: 15,
          cache_hit: false,
          message: null,
        },
      });
    });

    expect(await screen.findByText("Analysing #9")).toBeTruthy();
    expect(screen.getByText(/Position 10 of 40 \(25%\)/)).toBeTruthy();
    expect(screen.getByText(/ETA 15s/)).toBeTruthy();
    expect(screen.getByText("Engine: idle")).toBeTruthy();

    const pauseBtn = screen.getByRole("button", { name: "Pause queue" });
    fireEvent.click(pauseBtn);
    await act(async () => {
      await Promise.resolve();
    });
    expect(pausedJobs).toContain(77);
  });

  it("navigates across screens on chesslab:navigate events including review and position-explorer", async () => {
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    act(() => {
      window.dispatchEvent(
        new CustomEvent("chesslab:navigate", {
          detail: { screen: "review", gameId: 42, ply: 7 },
        }),
      );
    });
    expect(await screen.findByRole("heading", { name: "Review" })).toBeTruthy();

    act(() => {
      window.dispatchEvent(
        new CustomEvent("chesslab:navigate", {
          detail: {
            screen: "position-explorer",
            fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
          },
        }),
      );
    });
    expect(
      await screen.findByRole("heading", { name: "Training" }),
    ).toBeTruthy();
    expect(
      await screen.findByRole("heading", { name: "Position Explorer" }),
    ).toBeTruthy();

    act(() => {
      window.dispatchEvent(
        new CustomEvent("chesslab:navigate", {
          detail: { screen: "progress" },
        }),
      );
    });
    expect(
      await screen.findByRole("heading", { name: "My Insights" }),
    ).toBeTruthy();
  });

  it("does not preventDefault Escape when no notice is shown, and handles Escape while single-instance notice is visible", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    await act(async () => {
      await Promise.resolve();
    });

    const beforeEvent = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    window.dispatchEvent(beforeEvent);
    expect(beforeEvent.defaultPrevented).toBe(false);

    const listener = listenHandlers.get("app://single-instance");
    expect(listener).toBeDefined();
    act(() => {
      listener?.({ payload: { focus_requested: true, arg_count: 1 } });
    });

    expect(
      screen.getByText(
        "Another CHESSLAB launch request was received and focused on this window.",
      ),
    ).toBeTruthy();

    const dismissEvent = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    act(() => {
      window.dispatchEvent(dismissEvent);
    });
    expect(dismissEvent.defaultPrevented).toBe(true);
    expect(
      screen.queryByText(
        "Another CHESSLAB launch request was received and focused on this window.",
      ),
    ).toBeNull();

    const afterEvent = new KeyboardEvent("keydown", {
      key: "Escape",
      cancelable: true,
    });
    window.dispatchEvent(afterEvent);
    expect(afterEvent.defaultPrevented).toBe(false);
  });

  it("renders DbRecoveryScreen on schema_too_new and recovers into the shell on Retry", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    dbStateOverride = {
      ...defaultDbStatus(),
      state: "schema_too_new",
      schema_version: 0,
      max_schema_version: 1,
      error: {
        code: "MIGRATION_DOWNGRADE",
        message: "This database was created by a newer CHESSLAB version.",
        detail: "database schema version 2 > supported 1",
        recovery: "Install the newer version to open it safely.",
      },
    };

    render(<App />);

    expect(
      await screen.findByRole("heading", {
        name: "Database created by a newer version",
      }),
    ).toBeTruthy();
    expect(screen.getByText(/MIGRATION_DOWNGRADE/)).toBeTruthy();
    expect(
      screen.getByText(/Your original database file has been left untouched/),
    ).toBeTruthy();
    expect(screen.getByText("DB schema_too_new")).toBeTruthy();

    dbStateOverride = null;
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(
      await screen.findByRole("heading", { name: "Dashboard" }),
    ).toBeTruthy();
    expect(screen.getByText("DB & logs OK")).toBeTruthy();
  });

  it("prompts for Chess.com and Lichess usernames on first run and shows banner when empty", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    identitiesListOverride = [];

    render(<App />);

    expect(
      await screen.findByRole("heading", {
        name: "Welcome to CHESSLAB — set your usernames",
      }),
    ).toBeTruthy();
    expect(
      screen.getByRole("region", { name: "Set up your chess usernames" }),
    ).toBeTruthy();

    // Skipping hides the modal while keeping the banner visible.
    fireEvent.click(screen.getByRole("button", { name: "Skip for now" }));
    expect(
      screen.queryByRole("heading", {
        name: "Welcome to CHESSLAB — set your usernames",
      }),
    ).toBeNull();
    expect(
      screen.getByRole("region", { name: "Set up your chess usernames" }),
    ).toBeTruthy();

    // Re-open from banner, save Chess.com username, and verify banner clears.
    fireEvent.click(screen.getByRole("button", { name: "Set up usernames" }));
    fireEvent.change(screen.getByLabelText("Chess.com username"), {
      target: { value: "4roti" },
    });
    identitiesListOverride = [
      { id: 1, platform: "chess.com", username: "4roti" },
    ];
    fireEvent.click(screen.getByRole("button", { name: "Save & match games" }));

    expect(
      await screen.findByText(
        /Saved 4roti \(Chess\.com\)\. Re-matched 2 game\(s\) and created 1 puzzle\(s\)\./,
      ),
    ).toBeTruthy();
    expect(identitiesAdded).toEqual([
      { platform: "chess.com", username: "4roti" },
    ]);
    expect(
      screen.queryByRole("region", { name: "Set up your chess usernames" }),
    ).toBeNull();
  });
});
