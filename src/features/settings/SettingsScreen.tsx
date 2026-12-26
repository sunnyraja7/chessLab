// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AppError,
  type AppHealth,
  type AppInfo,
  type BackupListEntry,
  createBackup,
  type DbIntegrityReport,
  type DbStatusDto,
  fetchAppHealth,
  fetchAppInfo,
  fetchBackups,
  fetchDbStatus,
  fetchLicences,
  fetchPlatformInfo,
  type LicencesBundle,
  type PlatformInfo,
  runDbIntegrityCheck,
} from "../../lib/ipc";
import { useTheme } from "../../lib/theme";

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 1024) {
    return `${Math.max(0, Math.round(bytes))} B`;
  }
  const kib = bytes / 1024;
  if (kib < 1024) {
    return `${kib.toFixed(1)} KiB`;
  }
  return `${(kib / 1024).toFixed(2)} MiB`;
}

const KEYBOARD_SHORTCUTS = [
  { keys: "← / →", label: "Previous / next move" },
  { keys: "Home / End", label: "Start / end of game" },
  { keys: "F", label: "Flip board" },
  { keys: "E", label: "Toggle engine" },
  { keys: "Esc", label: "Return to game" },
  { keys: "Ctrl+V", label: "Paste PGN or image" },
];

type LoadState<T> =
  | { status: "loading" }
  | { status: "ready"; data: T }
  | { status: "error"; error: AppError };

interface DiagnosticsSnapshot {
  appInfo: AppInfo | null;
  health: AppHealth | null;
  platform: PlatformInfo | null;
  errors: AppError[];
}

export function SettingsScreen() {
  const { theme, setTheme, themePersistError } = useTheme();
  const [diagnostics, setDiagnostics] = useState<
    LoadState<DiagnosticsSnapshot>
  >({
    status: "loading",
  });
  const [dbHealth, setDbHealth] = useState<LoadState<DbStatusDto>>({
    status: "loading",
  });
  const [integrity, setIntegrity] = useState<
    | { status: "idle" }
    | { status: "running" }
    | { status: "ready"; data: DbIntegrityReport }
    | { status: "error"; error: AppError }
  >({ status: "idle" });
  const [backups, setBackups] = useState<LoadState<BackupListEntry[]>>({
    status: "loading",
  });
  const [creatingBackup, setCreatingBackup] = useState(false);
  const [backupActionError, setBackupActionError] = useState<AppError | null>(
    null,
  );
  const [backupSuccess, setBackupSuccess] = useState<string | null>(null);
  const [licences, setLicences] = useState<LoadState<LicencesBundle>>({
    status: "loading",
  });
  const [activeLicenceId, setActiveLicenceId] = useState<string>("");
  const mountedRef = useRef(true);
  const diagnosticsReqRef = useRef(0);
  const dbReqRef = useRef(0);
  const integrityReqRef = useRef(0);
  const backupsReqRef = useRef(0);
  const licencesReqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadDiagnostics = useCallback(async () => {
    const reqId = ++diagnosticsReqRef.current;
    setDiagnostics({ status: "loading" });
    const [infoRes, healthRes, platformRes] = await Promise.all([
      fetchAppInfo(),
      fetchAppHealth(),
      fetchPlatformInfo(),
    ]);

    if (!mountedRef.current || reqId !== diagnosticsReqRef.current) {
      return;
    }

    const errors: AppError[] = [];
    if (!infoRes.ok) errors.push(infoRes.error);
    if (!healthRes.ok) errors.push(healthRes.error);
    if (!platformRes.ok) errors.push(platformRes.error);

    if (!infoRes.ok && !healthRes.ok && !platformRes.ok) {
      setDiagnostics({ status: "error", error: infoRes.error });
      return;
    }

    setDiagnostics({
      status: "ready",
      data: {
        appInfo: infoRes.ok ? infoRes.data : null,
        health: healthRes.ok ? healthRes.data : null,
        platform: platformRes.ok ? platformRes.data : null,
        errors,
      },
    });
  }, []);

  const loadLicences = useCallback(async () => {
    const reqId = ++licencesReqRef.current;
    setLicences({ status: "loading" });
    const result = await fetchLicences();
    if (!mountedRef.current || reqId !== licencesReqRef.current) {
      return;
    }
    if (!result.ok) {
      setLicences({ status: "error", error: result.error });
      return;
    }
    setLicences({ status: "ready", data: result.data });
    setActiveLicenceId((current) => {
      if (result.data.entries.some((entry) => entry.id === current)) {
        return current;
      }
      return result.data.entries[0]?.id ?? "";
    });
  }, []);

  const loadDbStatus = useCallback(async () => {
    const reqId = ++dbReqRef.current;
    setDbHealth({ status: "loading" });
    const result = await fetchDbStatus();
    if (!mountedRef.current || reqId !== dbReqRef.current) {
      return;
    }
    if (!result.ok) {
      setDbHealth({ status: "error", error: result.error });
      return;
    }
    setDbHealth({ status: "ready", data: result.data });
  }, []);

  const handleIntegrityCheck = useCallback(async () => {
    const reqId = ++integrityReqRef.current;
    setIntegrity({ status: "running" });
    const result = await runDbIntegrityCheck();
    if (!mountedRef.current || reqId !== integrityReqRef.current) {
      return;
    }
    if (!result.ok) {
      setIntegrity({ status: "error", error: result.error });
      return;
    }
    setIntegrity({ status: "ready", data: result.data });
  }, []);

  const loadBackups = useCallback(async () => {
    const reqId = ++backupsReqRef.current;
    setBackups({ status: "loading" });
    const result = await fetchBackups();
    if (!mountedRef.current || reqId !== backupsReqRef.current) {
      return;
    }
    if (!result.ok) {
      setBackups({ status: "error", error: result.error });
      return;
    }
    setBackups({ status: "ready", data: result.data });
  }, []);

  const handleCreateBackup = useCallback(async () => {
    setCreatingBackup(true);
    setBackupActionError(null);
    setBackupSuccess(null);
    const result = await createBackup();
    if (!mountedRef.current) {
      return;
    }
    setCreatingBackup(false);
    if (!result.ok) {
      setBackupActionError(result.error);
      return;
    }
    setBackupSuccess(`Verified backup created: ${result.data.file_name}`);
    void loadBackups();
    void loadDbStatus();
  }, [loadBackups, loadDbStatus]);

  useEffect(() => {
    void loadDiagnostics();
    void loadDbStatus();
    void loadBackups();
    void loadLicences();
  }, [loadDiagnostics, loadDbStatus, loadBackups, loadLicences]);

  const activeLicence =
    licences.status === "ready"
      ? (licences.data.entries.find((entry) => entry.id === activeLicenceId) ??
        licences.data.entries[0] ??
        null)
      : null;

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Settings</h1>
          <p className="screen-subtitle">
            Appearance, keyboard reference, local runtime diagnostics, and
            bundled offline licences.
          </p>
        </div>
        <span className="phase-badge">Phase 1.2</span>
      </header>

      <div className="settings-grid">
        <section className="card" aria-labelledby="appearance-heading">
          <h2 id="appearance-heading" className="card-title">
            Appearance
          </h2>
          <p className="card-text">
            Dark theme is active by default and persisted locally in SQLite
            settings.
          </p>
          {themePersistError && (
            <div style={{ marginTop: 12 }}>
              <ScreenStateView
                kind="error"
                title="Theme could not be saved"
                message={themePersistError.message}
                error={themePersistError}
              />
            </div>
          )}
          <fieldset
            className="btn-group"
            aria-label="Theme selection"
            style={{ marginTop: 14 }}
          >
            <button
              type="button"
              className={theme === "dark" ? "btn btn-primary" : "btn"}
              aria-pressed={theme === "dark"}
              onClick={() => setTheme("dark")}
            >
              Dark theme
            </button>
            <button
              type="button"
              className={theme === "light" ? "btn btn-primary" : "btn"}
              aria-pressed={theme === "light"}
              onClick={() => setTheme("light")}
            >
              Light theme
            </button>
          </fieldset>
        </section>

        <section className="card" aria-labelledby="shortcuts-heading">
          <h2 id="shortcuts-heading" className="card-title">
            Keyboard Shortcuts
          </h2>
          <p className="card-text" style={{ marginBottom: 12 }}>
            Global non-Escape shortcuts are suppressed while typing inside text
            inputs.
          </p>
          <ul className="kbd-grid">
            {KEYBOARD_SHORTCUTS.map((item) => (
              <li key={item.keys}>
                <span>{item.label}</span>
                <kbd className="shortcut-pill">{item.keys}</kbd>
              </li>
            ))}
          </ul>
        </section>
      </div>

      <section className="card" aria-labelledby="db-health-heading">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            marginBottom: 12,
          }}
        >
          <h2
            id="db-health-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            Database Health
          </h2>
          <div className="btn-group">
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void loadDbStatus()}
            >
              Refresh DB status
            </button>
            <button
              type="button"
              className="btn btn-primary btn-compact"
              disabled={
                integrity.status === "running" ||
                dbHealth.status !== "ready" ||
                dbHealth.data.state !== "ready"
              }
              onClick={() => void handleIntegrityCheck()}
            >
              {integrity.status === "running"
                ? "Checking…"
                : "Run integrity check"}
            </button>
          </div>
        </div>

        {dbHealth.status === "loading" && (
          <ScreenStateView
            kind="loading"
            title="Reading database status"
            message="Checking SQLite schema version, file size, and backup reminder status."
          />
        )}

        {dbHealth.status === "error" && (
          <ScreenStateView
            kind="error"
            title="Database status unavailable"
            message={dbHealth.error.message}
            error={dbHealth.error}
          />
        )}

        {dbHealth.status === "ready" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            {(dbHealth.data.startup_recovery.jobs_requeued > 0 ||
              dbHealth.data.startup_recovery.runs_marked_partial > 0 ||
              dbHealth.data.startup_recovery.games_status_synced > 0) && (
              <ScreenStateView
                kind="partial"
                title="Startup recovery ran"
                message={`Re-queued ${dbHealth.data.startup_recovery.jobs_requeued} interrupted job(s), marked ${dbHealth.data.startup_recovery.runs_marked_partial} run(s) partial, and synced ${dbHealth.data.startup_recovery.games_status_synced} game status row(s).`}
              />
            )}

            {dbHealth.data.backup_reminder.should_remind && (
              <ScreenStateView
                kind="partial"
                title="Backup reminder"
                message={
                  dbHealth.data.backup_reminder.days_since_backup !== null
                    ? `Last manual backup was ${dbHealth.data.backup_reminder.days_since_backup} day(s) ago (${dbHealth.data.backup_reminder.games_since_backup} game(s) since backup).`
                    : `${dbHealth.data.backup_reminder.games_since_backup} game(s) added since last backup.`
                }
                recovery="Create a verified local backup below to protect your library."
              />
            )}

            {dbHealth.data.error && (
              <ScreenStateView
                kind="error"
                title="Database unavailable"
                message={dbHealth.data.error.message}
                error={dbHealth.data.error}
              />
            )}

            <dl className="diag-list">
              <dt>State</dt>
              <dd>{dbHealth.data.state}</dd>
              <dt>Schema version</dt>
              <dd>
                v{dbHealth.data.schema_version} / v
                {dbHealth.data.max_schema_version}
              </dd>
              <dt>Database size</dt>
              <dd>{formatBytes(dbHealth.data.db_size_bytes)}</dd>
              <dt>Active games</dt>
              <dd>{dbHealth.data.game_count}</dd>
              <dt>Backup reminder</dt>
              <dd>
                {dbHealth.data.backup_reminder.should_remind
                  ? "Recommended"
                  : dbHealth.data.game_count === 0
                    ? "Not needed (0 games)"
                    : "Up to date"}
              </dd>
              <dt>Last manual backup</dt>
              <dd>{dbHealth.data.backup_reminder.last_backup_at ?? "Never"}</dd>
            </dl>

            {integrity.status === "error" && (
              <ScreenStateView
                kind="error"
                title="Integrity check failed"
                message={integrity.error.message}
                error={integrity.error}
              />
            )}

            {integrity.status === "ready" && (
              <dl className="diag-list" aria-label="Integrity check results">
                <dt>Integrity check</dt>
                <dd>
                  {integrity.data.integrity_ok ? "ok" : "issues detected"}
                </dd>
                <dt>Foreign-key errors</dt>
                <dd>{integrity.data.foreign_key_errors}</dd>
                <dt>Dangling current_run_id</dt>
                <dd>{integrity.data.dangling_current_run_ids}</dd>
                <dt>Checked at</dt>
                <dd>{integrity.data.checked_at}</dd>
              </dl>
            )}
          </div>
        )}
      </section>

      <section className="card" aria-labelledby="backups-heading">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            marginBottom: 12,
          }}
        >
          <h2 id="backups-heading" className="card-title" style={{ margin: 0 }}>
            Backups
          </h2>
          <div className="btn-group">
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void loadBackups()}
            >
              Refresh backups
            </button>
            <button
              type="button"
              className="btn btn-primary btn-compact"
              disabled={
                creatingBackup ||
                dbHealth.status !== "ready" ||
                dbHealth.data.state !== "ready"
              }
              onClick={() => void handleCreateBackup()}
            >
              {creatingBackup ? "Creating…" : "Create backup"}
            </button>
          </div>
        </div>

        {backupSuccess && (
          <div
            className="inline-banner"
            role="status"
            style={{ marginBottom: 12 }}
          >
            <span>{backupSuccess}</span>
          </div>
        )}

        {backupActionError && (
          <div style={{ marginBottom: 12 }}>
            <ScreenStateView
              kind="error"
              title="Backup could not be created"
              message={backupActionError.message}
              error={backupActionError}
            />
          </div>
        )}

        {backups.status === "loading" && (
          <ScreenStateView
            kind="loading"
            title="Loading local backups"
            message="Scanning ChessLabData/backups manifests safely."
          />
        )}

        {backups.status === "error" && (
          <ScreenStateView
            kind="error"
            title="Backups unavailable"
            message={backups.error.message}
            error={backups.error}
          />
        )}

        {backups.status === "ready" && backups.data.length === 0 && (
          <ScreenStateView
            kind="empty"
            title="No backups yet"
            message="Create a verified local SQLite backup to store a checksummed snapshot in ChessLabData/backups."
          />
        )}

        {backups.status === "ready" && backups.data.length > 0 && (
          <ul className="backup-list" aria-label="Local backups">
            {backups.data.map((entry) => {
              const manifest = entry.manifest;
              const gameCount = manifest?.row_counts.games ?? null;
              return (
                <li key={entry.manifest_file_name} className="backup-item">
                  <div className="backup-item-header">
                    <span className="mono">{entry.file_name}</span>
                    <div className="btn-group">
                      {manifest && (
                        <span className="shortcut-pill">{manifest.kind}</span>
                      )}
                      <span className="state-tag">{entry.status}</span>
                    </div>
                  </div>
                  {manifest ? (
                    <div className="backup-meta">
                      <span>{manifest.created_at}</span>
                      <span>{formatBytes(manifest.size_bytes)}</span>
                      <span title={manifest.sha256}>
                        sha256:{manifest.sha256.slice(0, 12)}
                      </span>
                      <span>
                        {gameCount !== null
                          ? `${gameCount} game(s)`
                          : "games: n/a"}
                      </span>
                    </div>
                  ) : null}
                  {entry.error && (
                    <p className="state-meta" style={{ marginTop: 4 }}>
                      {entry.error}
                    </p>
                  )}
                </li>
              );
            })}
          </ul>
        )}
      </section>

      <section className="card" aria-labelledby="diagnostics-heading">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            marginBottom: 12,
          }}
        >
          <h2
            id="diagnostics-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            App, Platform &amp; Health
          </h2>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadDiagnostics()}
          >
            Refresh
          </button>
        </div>

        {diagnostics.status === "loading" && (
          <ScreenStateView
            kind="loading"
            title="Reading local runtime diagnostics"
            message="Querying the local Rust core for application metadata, platform paths, and logging health."
          />
        )}

        {diagnostics.status === "error" && (
          <ScreenStateView
            kind="error"
            title="Diagnostics unavailable"
            message={diagnostics.error.message}
            error={diagnostics.error}
            action={
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void loadDiagnostics()}
              >
                Retry diagnostics
              </button>
            }
          />
        )}

        {diagnostics.status === "ready" && (
          <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            {diagnostics.data.health?.status === "degraded" && (
              <ScreenStateView
                kind="partial"
                title={
                  !diagnostics.data.health.logging_ready &&
                  diagnostics.data.health.db_status !== "ready"
                    ? "Local logging and database degraded"
                    : !diagnostics.data.health.logging_ready
                      ? "Partial diagnostics or degraded logging"
                      : "Database degraded"
                }
                message={
                  !diagnostics.data.health.logging_ready
                    ? (diagnostics.data.health.logging_error ??
                      "Local file logging is degraded.")
                    : (diagnostics.data.health.db_error ??
                      `Database status: ${diagnostics.data.health.db_status}.`)
                }
                recovery={
                  !diagnostics.data.health.logging_ready
                    ? "Check permissions on your ChessLabData folder if file logging failed."
                    : "Review Database Health above or restart CHESSLAB after checking ChessLabData."
                }
              />
            )}
            {diagnostics.data.errors[0] && (
              <ScreenStateView
                kind="partial"
                title={
                  diagnostics.data.health?.status === "degraded"
                    ? "Partial diagnostics unavailable"
                    : "Partial diagnostics or degraded logging"
                }
                message={diagnostics.data.errors[0].message}
                error={diagnostics.data.errors[0]}
              />
            )}

            <dl className="diag-list">
              <dt>Application</dt>
              <dd>
                {diagnostics.data.appInfo
                  ? `${diagnostics.data.appInfo.name} ${diagnostics.data.appInfo.version} (${diagnostics.data.appInfo.identifier})`
                  : "Unavailable"}
              </dd>
              <dt>Licence</dt>
              <dd>{diagnostics.data.appInfo?.license ?? "Unavailable"}</dd>
              <dt>Logging status</dt>
              <dd>
                {diagnostics.data.health
                  ? `${diagnostics.data.health.status} (ready: ${String(diagnostics.data.health.logging_ready)}, debug: ${String(diagnostics.data.health.debug_logging)})`
                  : "Unavailable"}
              </dd>
              <dt>Platform</dt>
              <dd>
                {diagnostics.data.platform
                  ? `${diagnostics.data.platform.os} / ${diagnostics.data.platform.arch}`
                  : "Unavailable"}
              </dd>
              <dt>Data folder</dt>
              <dd>{diagnostics.data.platform?.data_dir ?? "Unavailable"}</dd>
              <dt>Logs folder</dt>
              <dd>{diagnostics.data.platform?.logs_dir ?? "Unavailable"}</dd>
              <dt>Database path</dt>
              <dd>{diagnostics.data.platform?.db_path ?? "Unavailable"}</dd>
              <dt>Engine binary</dt>
              <dd>
                {diagnostics.data.platform?.stockfish_binary_name ??
                  "Unavailable"}
              </dd>
              <dt>Power source</dt>
              <dd>
                {diagnostics.data.platform
                  ? `${diagnostics.data.platform.power_status.source}${
                      diagnostics.data.platform.power_status.battery_percent !==
                      null
                        ? ` (${diagnostics.data.platform.power_status.battery_percent}%)`
                        : ""
                    }`
                  : "Unavailable"}
              </dd>
            </dl>
          </div>
        )}
      </section>

      <section className="card" aria-labelledby="licences-heading">
        <div
          style={{
            display: "flex",
            alignItems: "center",
            justifyContent: "space-between",
            gap: 12,
            marginBottom: 12,
          }}
        >
          <h2
            id="licences-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            About → Licences
          </h2>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadLicences()}
          >
            Reload notices
          </button>
        </div>

        {licences.status === "loading" && (
          <ScreenStateView
            kind="loading"
            title="Loading bundled licences"
            message="Reading embedded offline licence texts and third-party notices."
          />
        )}

        {licences.status === "error" && (
          <ScreenStateView
            kind="error"
            title="Licences unavailable"
            message={licences.error.message}
            error={licences.error}
            action={
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void loadLicences()}
              >
                Retry licences
              </button>
            }
          />
        )}

        {licences.status === "ready" && (
          <div>
            <p className="card-text" style={{ marginBottom: 12 }}>
              CHESSLAB application licence:{" "}
              <strong className="mono">{licences.data.app_license}</strong>. All
              notices below are bundled offline and rendered as plain text.
            </p>
            <div
              className="licence-tabs"
              role="tablist"
              aria-label="Bundled licence documents"
            >
              {licences.data.entries.map((entry) => (
                <button
                  key={entry.id}
                  type="button"
                  role="tab"
                  className="licence-tab"
                  aria-selected={activeLicence?.id === entry.id}
                  onClick={() => setActiveLicenceId(entry.id)}
                >
                  {entry.title}
                </button>
              ))}
            </div>
            {activeLicence && (
              <div role="tabpanel" aria-label={activeLicence.title}>
                <p className="state-meta">SPDX: {activeLicence.spdx}</p>
                <pre className="licence-pre">{activeLicence.text}</pre>
              </div>
            )}
          </div>
        )}
      </section>
    </div>
  );
}
