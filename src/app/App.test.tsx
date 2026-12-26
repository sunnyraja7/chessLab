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
      case "backup_list":
        return [];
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
  "Position Explorer",
  "Training",
  "Repertoire",
  "Progress",
  "Weaknesses",
  "Bookmarks & Journal",
  "Queue",
  "Settings",
];

afterEach(() => {
  cleanup();
  dbStateOverride = null;
  listenHandlers.clear();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  delete document.documentElement.dataset.theme;
});

describe("App shell", () => {
  it("renders all 12 verbatim SPEC Part 9 navigation screens and lazy-loads empty states", async () => {
    render(<App />);

    const nav = screen.getByRole("navigation", { name: "Main navigation" });
    const buttons = within(nav).getAllByRole("button");
    expect(buttons).toHaveLength(12);

    for (const label of EXPECTED_SCREENS) {
      expect(
        within(nav).getByRole("button", { name: new RegExp(label) }),
      ).toBeTruthy();
    }

    expect(
      within(nav)
        .getByRole("button", { name: /Dashboard/ })
        .getAttribute("aria-current"),
    ).toBe("page");

    expect(
      await screen.findByRole("heading", { name: "Dashboard" }),
    ).toBeTruthy();
    expect(screen.getByText("No games or statistics yet")).toBeTruthy();

    for (const label of [
      "Import",
      "Library",
      "Review",
      "Bookmarks & Journal",
      "Queue",
      "Position Explorer",
      "Training",
      "Repertoire",
      "Progress",
      "Weaknesses",
    ]) {
      fireEvent.click(
        within(nav).getByRole("button", { name: new RegExp(label) }),
      );
      expect(await screen.findByRole("heading", { name: label })).toBeTruthy();
      expect(
        within(nav)
          .getByRole("button", { name: new RegExp(label) })
          .getAttribute("aria-current"),
      ).toBe("page");
    }
  });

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

  it("shows honest idle queue status bar with disabled-with-reason controls", async () => {
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    expect(screen.getByText("Queue idle")).toBeTruthy();
    const controls = screen.getByRole("group", { name: "Queue controls" });
    for (const name of [/Pause queue/, /Resume queue/, /Cancel queue/]) {
      const btn = within(controls).getByRole("button", {
        name,
      }) as HTMLButtonElement;
      expect(btn.disabled).toBe(true);
      expect(btn.title).toContain("Phase 2.1");
    }
  });

  it("does not preventDefault Escape when no notice is shown, and handles Escape while single-instance notice is visible", async () => {
    (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
    render(<App />);
    await screen.findByRole("heading", { name: "Dashboard" });

    // Wait for listenSingleInstance effect registration.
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
});
