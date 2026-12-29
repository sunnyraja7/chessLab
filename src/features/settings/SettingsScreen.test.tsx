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

  it("manages Identities CRUD with delete confirmation", async () => {
    enableTauriRuntime();
    let rows = [{ id: 1, platform: "chess.com", username: "Alice" }];
    invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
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
          case "db_status":
            return defaultDbStatus();
          case "backup_list":
            return [];
          case "settings_get":
            return { key: "theme", value_json: '"dark"' };
          case "identities_list":
            return rows;
          case "identities_add": {
            const added = {
              id: 2,
              platform: String(args?.platform),
              username: String(args?.username),
            };
            rows = [...rows, added];
            return added;
          }
          case "identities_update": {
            const id = Number(args?.id);
            const updated = {
              id,
              platform: String(args?.platform),
              username: String(args?.username),
            };
            rows = rows.map((r) => (r.id === id ? updated : r));
            return updated;
          }
          case "identities_rematch":
            return {
              games_checked: 2,
              games_updated: 2,
              puzzles_created: 1,
              openings_backfilled: 0,
            };
          case "identities_delete":
            rows = rows.filter((r) => r.id !== Number(args?.id));
            return null;
          default:
            throw new Error(`Unexpected command ${cmd}`);
        }
      },
    );

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    fireEvent.click(screen.getByRole("tab", { name: "Identities" }));
    expect(await screen.findByText("Alice")).toBeTruthy();

    fireEvent.change(screen.getByLabelText("Username"), {
      target: { value: "Bob" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add identity" }));
    expect(await screen.findByText("Bob")).toBeTruthy();

    // Edit identity and verify rematch summary notice appears.
    const editButtons = screen.getAllByRole("button", { name: "Edit" });
    fireEvent.click(editButtons[1] as HTMLElement);
    fireEvent.change(screen.getByLabelText("Edit identity username"), {
      target: { value: "Bobby" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Save" }));
    expect(await screen.findByText("Bobby")).toBeTruthy();
    expect(
      await screen.findByText(
        /Re-matched 2 game\(s\) and created 1 puzzle\(s\)\./,
      ),
    ).toBeTruthy();

    const deleteButtons = screen.getAllByRole("button", { name: "Delete" });
    fireEvent.click(deleteButtons[0] as HTMLElement);
    fireEvent.click(screen.getByRole("button", { name: "Confirm delete" }));
    expect(
      await screen.findByText(
        "Identity removed and existing games re-matched.",
      ),
    ).toBeTruthy();
  });

  it("configures Engine, scans Syzygy tablebases, handles threshold SETTINGS_INVALID_KEY, and verifies/restores .clbackup", async () => {
    enableTauriRuntime();
    invokeMock.mockImplementation(
      async (cmd: string, args?: Record<string, unknown>) => {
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
          case "db_status":
            return defaultDbStatus();
          case "backup_list":
            return [];
          case "settings_get":
            if (args?.key === "pause_on_battery") {
              return { key: "pause_on_battery", value_json: "false" };
            }
            if (
              args?.key === "classification_config" ||
              args?.key === "time_trouble_config"
            ) {
              throw {
                code: "SETTINGS_INVALID_KEY",
                message: "Unknown setting key.",
                detail: String(args.key),
                recovery: "Use a supported setting key.",
              };
            }
            return { key: "theme", value_json: '"dark"' };
          case "settings_set":
            if (args?.key === "pause_on_battery") {
              return {
                key: "pause_on_battery",
                value_json: String(args.valueJson),
              };
            }
            throw {
              code: "SETTINGS_INVALID_KEY",
              message: "Unknown setting key.",
              detail: String(args?.key),
              recovery: "Backend allowlist required.",
            };
          case "engine_status":
            return {
              state: "idle",
              binary_path: "/opt/stockfish",
              binary_exists: true,
              info: {
                id_name: "Stockfish 19",
                engine_version: "19",
                id_author: "Stockfish devs",
                binary_sha256: "abcdef0123456789",
                options: [],
                has_threads: true,
                has_hash: true,
                has_multipv: true,
                has_syzygy_path: true,
                has_show_wdl: true,
              },
            };
          case "engine_reconfigure":
            return null;
          case "tablebase_guidance":
            return {
              auto_download_enabled: false,
              manual_download_note: "Download manually only.",
              summary: "3-5 piece ~1 GB; 6 piece ~150 GB.",
              entries: [
                {
                  piece_range: "3-5",
                  approximate_size: "~1 GB",
                  practical_for_home: true,
                  note: "Recommended",
                },
              ],
            };
          case "tablebase_scan":
            return {
              path: "/data/syzygy",
              enabled: true,
              disabled_reason: null,
              wdl_file_count: 145,
              dtz_file_count: 0,
              unique_materials: 145,
              wdl_only: true,
              dtz_availability: "missing",
              missing_dtz_tables: ["KQvK"],
              max_pieces: 5,
              piece_sets: [
                {
                  piece_count: 3,
                  wdl_files: 5,
                  dtz_files: 0,
                  unique_materials: 5,
                  materials_with_both: 0,
                  missing_dtz_count: 5,
                },
              ],
              valid_files: [],
              invalid_files: [],
              tb_set_id: "tb1234567890abcdef",
              ignored_entry_count: 0,
            };
          case "clbackup_verify":
            return {
              manifest: {
                format: "clbackup",
                archive_version: 1,
                app_version: "0.1.0",
                schema_version: 1,
                created_at: "2026-12-28T00:00:00Z",
                db_file: "chesslab.db",
                db_sha256: "0123456789abcdef0123",
                db_size_bytes: 2048,
                row_counts: { games: 12 },
                included_screenshots: false,
                screenshot_files: [],
                included_repertoires: false,
                repertoires_file: null,
              },
              schema_version: 1,
              db_sha256: "0123456789abcdef0123",
              db_size_bytes: 2048,
              row_counts: { games: 12 },
              entry_count: 2,
            };
          case "clbackup_restore":
            return {
              manifest: {
                format: "clbackup",
                archive_version: 1,
                app_version: "0.1.0",
                schema_version: 1,
                created_at: "2026-12-28T00:00:00Z",
                db_file: "chesslab.db",
                db_sha256: "0123456789abcdef0123",
                db_size_bytes: 2048,
                row_counts: { games: 12 },
                included_screenshots: false,
                screenshot_files: [],
                included_repertoires: false,
                repertoires_file: null,
              },
              safety_backup: null,
              safety_backup_file_name: "safety.db",
              restored_db_path: "/tmp/chesslab.db",
              restored_screenshots_count: 0,
              has_repertoires_backup: false,
              warnings: [],
              db_reopened: true,
            };
          default:
            throw new Error(`Unexpected command ${cmd}`);
        }
      },
    );

    render(
      <ThemeProvider>
        <SettingsScreen />
      </ThemeProvider>,
    );

    // Engine tab
    fireEvent.click(screen.getByRole("tab", { name: "Engine" }));
    expect(await screen.findByText(/Stockfish 19/)).toBeTruthy();
    fireEvent.click(
      screen.getByLabelText(
        "Pause batch analysis automatically while on battery power",
      ),
    );
    expect(await screen.findByText("Pause on battery enabled.")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Apply options (reconfigure)" }),
    );
    expect(
      await screen.findByText("Engine options reconfigured live."),
    ).toBeTruthy();

    // Syzygy tab
    fireEvent.click(screen.getByRole("tab", { name: "Syzygy Tablebases" }));
    expect(
      await screen.findByText("3-5 piece ~1 GB; 6 piece ~150 GB."),
    ).toBeTruthy();
    fireEvent.change(screen.getByLabelText("Syzygy folder path"), {
      target: { value: "/data/syzygy" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Scan tablebases" }));
    expect(await screen.findByText(/WDL only:/)).toBeTruthy();

    // Classification & Time Trouble tab
    fireEvent.click(
      screen.getByRole("tab", { name: "Classification & Time Trouble" }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Save classification config" }),
    );
    expect(await screen.findByText(/SETTINGS_INVALID_KEY/)).toBeTruthy();

    // .clbackup tab
    fireEvent.click(
      screen.getByRole("tab", { name: "Backup & Export (.clbackup)" }),
    );
    fireEvent.change(
      screen.getByLabelText("Archive path to verify or restore"),
      { target: { value: "/tmp/backup.clbackup" } },
    );
    fireEvent.click(screen.getByRole("button", { name: "Verify archive" }));
    expect(await screen.findByText(/Archive verified/)).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Restore this backup…" }),
    );
    expect(screen.getByText("Confirm database restore")).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Confirm restore now" }),
    );
    expect(await screen.findByText(/Restore complete/)).toBeTruthy();
  });
});
