// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ThemeProvider } from "../../lib/theme";
import { SettingsScreen } from "./SettingsScreen";

const invokeMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

beforeEach(() => {
  invokeMock.mockReset();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
});

afterEach(() => {
  cleanup();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  delete document.documentElement.dataset.theme;
});

function enableTauriRuntime() {
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
}

describe("SettingsScreen", () => {
  it("reports honest IPC_UNAVAILABLE when Tauri runtime is absent", async () => {
    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(await screen.findByText("Diagnostics unavailable")).toBeTruthy();
    expect(await screen.findByText("Licences unavailable")).toBeTruthy();
    expect(
      screen.getAllByText(/IPC_UNAVAILABLE/).length,
    ).toBeGreaterThanOrEqual(2);
    expect(invokeMock).not.toHaveBeenCalled();
  });

  it("renders IPC diagnostics and bundled licences strictly as plain text", async () => {
    enableTauriRuntime();
    invokeMock.mockImplementation(async (cmd: string) => {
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
            status: "ok",
            logging_ready: true,
            logging_error: null,
            data_dir: "/tmp/ChessLabData",
            debug_logging: false,
          };
        case "app_platform_info":
          return {
            os: "linux",
            arch: "x86_64",
            data_dir: "/tmp/ChessLabData",
            logs_dir: "/tmp/ChessLabData/logs",
            backups_dir: "/tmp/ChessLabData/backups",
            db_path: "/tmp/ChessLabData/chesslab.db",
            stockfish_binary_name: "stockfish-linux-x86-64-universal",
            power_status: {
              on_battery: false,
              source: "AC",
              battery_percent: 95,
              has_battery: true,
            },
          };
        case "app_get_licences":
          return {
            app_license: "GPL-3.0-or-later",
            entries: [
              {
                id: "chesslab-gpl3",
                title: "CHESSLAB — GNU General Public License v3.0",
                spdx: "GPL-3.0-or-later",
                text: "GNU GENERAL PUBLIC LICENSE <img src=x onerror=alert(1)>",
              },
              {
                id: "font-inter",
                title: "Inter Font Family — SIL Open Font License 1.1",
                spdx: "OFL-1.1",
                text: "SIL OPEN FONT LICENSE Version 1.1 (Inter)",
              },
            ],
          };
        default:
          throw new Error(`Unexpected command ${cmd}`);
      }
    });

    const { container } = render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(
      await screen.findByText("CHESSLAB 0.1.0 (app.chesslab.desktop)"),
    ).toBeTruthy();
    expect(screen.getByText("AC (95%)")).toBeTruthy();
    expect(
      await screen.findByText(
        "GNU GENERAL PUBLIC LICENSE <img src=x onerror=alert(1)>",
      ),
    ).toBeTruthy();
    expect(container.querySelector("img")).toBeNull();

    fireEvent.click(
      screen.getByRole("tab", {
        name: "Inter Font Family — SIL Open Font License 1.1",
      }),
    );
    expect(
      screen.getByText("SIL OPEN FONT LICENSE Version 1.1 (Inter)"),
    ).toBeTruthy();
  });

  it("shows licence error state and retries cleanly", async () => {
    enableTauriRuntime();
    let failLicences = true;

    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "app_get_licences") {
        if (failLicences) {
          throw {
            code: "LICENCE_READ_FAILED",
            message: "Licence bundle could not be read.",
            detail: "empty entry",
            recovery: "Reinstall CHESSLAB.",
          };
        }
        return {
          app_license: "GPL-3.0-or-later",
          entries: [
            {
              id: "chesslab-gpl3",
              title: "CHESSLAB GPLv3",
              spdx: "GPL-3.0-or-later",
              text: "GPL v3 text",
            },
          ],
        };
      }
      if (cmd === "app_info") {
        return {
          name: "CHESSLAB",
          version: "0.1.0",
          identifier: "app.chesslab.desktop",
          license: "GPL-3.0-or-later",
        };
      }
      if (cmd === "app_health") {
        return {
          status: "degraded",
          logging_ready: false,
          logging_error: "Logs directory read-only",
          data_dir: "/tmp/ChessLabData",
          debug_logging: false,
        };
      }
      return {
        os: "linux",
        arch: "x86_64",
        data_dir: "/tmp/ChessLabData",
        logs_dir: "/tmp/ChessLabData/logs",
        backups_dir: "/tmp/ChessLabData/backups",
        db_path: "/tmp/ChessLabData/chesslab.db",
        stockfish_binary_name: "stockfish-linux-x86-64-universal",
        power_status: {
          on_battery: false,
          source: "UNKNOWN",
          battery_percent: null,
          has_battery: false,
        },
      };
    });

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(await screen.findByText("Licences unavailable")).toBeTruthy();
    expect(screen.getByText(/LICENCE_READ_FAILED/)).toBeTruthy();
    expect(
      screen.getByText("Partial diagnostics or degraded logging"),
    ).toBeTruthy();
    expect(screen.getByText("Logs directory read-only")).toBeTruthy();

    failLicences = false;
    fireEvent.click(screen.getByRole("button", { name: "Retry licences" }));
    expect(await screen.findByText("GPL v3 text")).toBeTruthy();
  });

  it("shows real errors[0].code and recovery when app_platform_info fails with ok health", async () => {
    enableTauriRuntime();
    invokeMock.mockImplementation(async (cmd: string) => {
      if (cmd === "app_info") {
        return {
          name: "CHESSLAB",
          version: "0.1.0",
          identifier: "app.chesslab.desktop",
          license: "GPL-3.0-or-later",
        };
      }
      if (cmd === "app_health") {
        return {
          status: "ok",
          logging_ready: true,
          logging_error: null,
          data_dir: "/tmp/ChessLabData",
          debug_logging: false,
        };
      }
      if (cmd === "app_platform_info") {
        throw {
          code: "PLATFORM_ERROR",
          message: "Could not locate LOCALAPPDATA.",
          detail: "env missing",
          recovery: "Set a valid LOCALAPPDATA path and restart.",
        };
      }
      return { app_license: "GPL-3.0-or-later", entries: [] };
    });

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(
      await screen.findByText("Could not locate LOCALAPPDATA."),
    ).toBeTruthy();
    expect(screen.getByText(/PLATFORM_ERROR/)).toBeTruthy();
    expect(
      screen.getByText(/Set a valid LOCALAPPDATA path and restart\./),
    ).toBeTruthy();
    expect(
      screen.queryByText(/Check permissions on your ChessLabData folder/),
    ).toBeNull();
  });

  it("ignores stale diagnostic Refresh responses that resolve out of order", async () => {
    enableTauriRuntime();
    const pendingResolvers: Array<(value: unknown) => void> = [];
    let callCount = 0;

    invokeMock.mockImplementation((cmd: string) => {
      if (cmd === "app_info") {
        callCount += 1;
        return new Promise((resolve) => {
          pendingResolvers.push(resolve);
        });
      }
      if (cmd === "app_health") {
        return Promise.resolve({
          status: "ok",
          logging_ready: true,
          logging_error: null,
          data_dir: "/tmp/ChessLabData",
          debug_logging: false,
        });
      }
      if (cmd === "app_platform_info") {
        return Promise.resolve({
          os: "linux",
          arch: "x86_64",
          data_dir: "/tmp/ChessLabData",
          logs_dir: "/tmp/ChessLabData/logs",
          backups_dir: "/tmp/ChessLabData/backups",
          db_path: "/tmp/ChessLabData/chesslab.db",
          stockfish_binary_name: "stockfish-linux-x86-64-universal",
          power_status: {
            on_battery: false,
            source: "UNKNOWN",
            battery_percent: null,
            has_battery: false,
          },
        });
      }
      return Promise.resolve({ app_license: "GPL-3.0-or-later", entries: [] });
    });

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(callCount).toBe(1);
    fireEvent.click(screen.getByRole("button", { name: "Refresh" }));
    expect(callCount).toBe(2);

    // Resolve the newer request first.
    pendingResolvers[1]?.({
      name: "CHESSLAB",
      version: "0.2.0-new",
      identifier: "app.chesslab.desktop",
      license: "GPL-3.0-or-later",
    });
    expect(
      await screen.findByText("CHESSLAB 0.2.0-new (app.chesslab.desktop)"),
    ).toBeTruthy();

    // Now resolve the older request; it must not overwrite the newer version.
    pendingResolvers[0]?.({
      name: "CHESSLAB",
      version: "0.1.0-stale",
      identifier: "app.chesslab.desktop",
      license: "GPL-3.0-or-later",
    });
    await Promise.resolve();
    expect(
      screen.getByText("CHESSLAB 0.2.0-new (app.chesslab.desktop)"),
    ).toBeTruthy();
    expect(screen.queryByText(/0\.1\.0-stale/)).toBeNull();
  });
});
