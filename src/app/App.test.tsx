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

vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(async (cmd: string) => {
    if (cmd === "app_info") {
      return {
        name: "CHESSLAB",
        version: "0.1.0",
        identifier: "app.chesslab.desktop",
        license: "GPL-3.0-or-later",
      };
    }
    return {
      status: "ok",
      logging_ready: true,
      logging_error: null,
      data_dir: "/tmp/ChessLabData",
      debug_logging: false,
    };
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
});
