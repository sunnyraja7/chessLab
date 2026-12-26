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

function defaultDbStatus(overrides: Record<string, unknown> = {}) {
  return {
    state: "ready",
    schema_version: 1,
    max_schema_version: 1,
    db_size_bytes: 8192,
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
    ...overrides,
  };
}

function defaultHealth(overrides: Record<string, unknown> = {}) {
  return {
    status: "ok",
    logging_ready: true,
    logging_error: null,
    data_dir: "/tmp/ChessLabData",
    debug_logging: false,
    db_status: "ready",
    db_error: null,
    ...overrides,
  };
}

function defaultPlatform() {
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
}

describe("SettingsScreen", () => {
  it("reports honest IPC_UNAVAILABLE when Tauri runtime is absent", async () => {
    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(await screen.findByText("Diagnostics unavailable")).toBeTruthy();
    expect(await screen.findByText("Database status unavailable")).toBeTruthy();
    expect(await screen.findByText("Backups unavailable")).toBeTruthy();
    expect(await screen.findByText("Licences unavailable")).toBeTruthy();
    expect(
      screen.getAllByText(/IPC_UNAVAILABLE/).length,
    ).toBeGreaterThanOrEqual(4);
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
          return defaultHealth();
        case "db_status":
          return defaultDbStatus();
        case "backup_list":
          return [];
        case "settings_get":
          return { key: "theme", value_json: '"dark"' };
        case "app_platform_info":
          return {
            ...defaultPlatform(),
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
        return defaultHealth({
          status: "degraded",
          logging_ready: false,
          logging_error: "Logs directory read-only",
        });
      }
      if (cmd === "db_status") {
        return defaultDbStatus();
      }
      if (cmd === "backup_list") {
        return [];
      }
      if (cmd === "settings_get") {
        return { key: "theme", value_json: '"dark"' };
      }
      return defaultPlatform();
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
        return defaultHealth();
      }
      if (cmd === "db_status") {
        return defaultDbStatus();
      }
      if (cmd === "backup_list") {
        return [];
      }
      if (cmd === "settings_get") {
        return { key: "theme", value_json: '"dark"' };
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
        return Promise.resolve(defaultHealth());
      }
      if (cmd === "db_status") {
        return Promise.resolve(defaultDbStatus());
      }
      if (cmd === "backup_list") {
        return Promise.resolve([]);
      }
      if (cmd === "settings_get") {
        return Promise.resolve({ key: "theme", value_json: '"dark"' });
      }
      if (cmd === "app_platform_info") {
        return Promise.resolve(defaultPlatform());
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

  it("shows DB recovery/reminder notices, runs integrity check, creates backup, and lists corrupt manifests honestly", async () => {
    enableTauriRuntime();
    let backups: unknown[] = [];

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
          return defaultHealth();
        case "app_platform_info":
          return defaultPlatform();
        case "app_get_licences":
          return { app_license: "GPL-3.0-or-later", entries: [] };
        case "settings_get":
          return { key: "theme", value_json: '"dark"' };
        case "db_status":
          return defaultDbStatus({
            game_count: 25,
            startup_recovery: {
              jobs_requeued: 1,
              runs_marked_partial: 2,
              games_status_synced: 1,
            },
            backup_reminder: {
              should_remind: true,
              days_since_backup: 16,
              games_since_backup: 25,
              last_backup_at: "2026-12-09T00:00:00.000Z",
              total_games: 25,
            },
          });
        case "db_integrity_check":
          return {
            integrity_ok: true,
            integrity_messages: ["ok"],
            foreign_key_errors: 0,
            dangling_current_run_ids: 0,
            checked_at: "2026-12-26T05:00:00.000Z",
          };
        case "backup_list":
          return backups;
        case "backup_create": {
          const manifest = {
            file_name: "chesslab-manual-20261226T050000000Z-abcd1234.db",
            app_version: "0.1.0",
            schema_version: 1,
            created_at: "2026-12-26T05:00:00.000Z",
            kind: "manual",
            sha256:
              "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
            size_bytes: 16384,
            row_counts: { games: 25 },
          };
          backups = [
            {
              file_name: manifest.file_name,
              manifest_file_name:
                "chesslab-manual-20261226T050000000Z-abcd1234.manifest.json",
              manifest,
              status: "valid",
              error: null,
            },
            {
              file_name: "broken",
              manifest_file_name: "broken.manifest.json",
              manifest: null,
              status: "corrupt_manifest",
              error: "Backup manifest JSON is malformed.",
            },
          ];
          return manifest;
        }
        default:
          throw new Error(`Unexpected command ${cmd}`);
      }
    });

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(await screen.findByText("Startup recovery ran")).toBeTruthy();
    expect(
      screen.getByRole("heading", { name: "Backup reminder" }),
    ).toBeTruthy();
    expect(screen.getByText("No backups yet")).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Run integrity check" }),
    );
    expect(await screen.findByText("2026-12-26T05:00:00.000Z")).toBeTruthy();
    expect(screen.getByText("ok")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Create backup" }));
    expect(
      await screen.findByText(
        "Verified backup created: chesslab-manual-20261226T050000000Z-abcd1234.db",
      ),
    ).toBeTruthy();
    expect(
      await screen.findByText("Backup manifest JSON is malformed."),
    ).toBeTruthy();
    expect(screen.getByText("25 game(s)")).toBeTruthy();
  });

  it("surfaces database degradation honestly and displays theme persistence errors", async () => {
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
          return defaultHealth({
            status: "degraded",
            logging_ready: true,
            logging_error: null,
            db_status: "recovery_needed",
            db_error: "The database failed its startup integrity check.",
          });
        case "app_platform_info":
          return defaultPlatform();
        case "app_get_licences":
          return { app_license: "GPL-3.0-or-later", entries: [] };
        case "db_status":
          return defaultDbStatus({
            state: "recovery_needed",
            error: {
              code: "DATABASE_CORRUPT",
              message: "The database failed its startup integrity check.",
              detail: "page 4 bad",
              recovery: "Restore a verified backup.",
            },
          });
        case "backup_list":
          return [];
        case "settings_get":
          return { key: "theme", value_json: '"dark"' };
        case "settings_set":
          throw {
            code: "DATABASE_READ_ONLY",
            message: "The database is read-only and cannot accept writes.",
            detail: "SQLITE_READONLY",
            recovery: "Check folder permissions.",
          };
        default:
          throw new Error(`Unexpected command ${cmd}`);
      }
    });

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    expect(await screen.findByText("Database degraded")).toBeTruthy();
    expect(
      screen.queryByText("Partial diagnostics or degraded logging"),
    ).toBeNull();
    expect(
      screen.getAllByText("The database failed its startup integrity check.")
        .length,
    ).toBeGreaterThanOrEqual(1);

    fireEvent.click(screen.getByRole("button", { name: "Light theme" }));
    expect(await screen.findByText("Theme could not be saved")).toBeTruthy();
    expect(screen.getByText(/DATABASE_READ_ONLY/)).toBeTruthy();
  });
});
