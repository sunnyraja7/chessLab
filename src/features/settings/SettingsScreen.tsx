// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AppError,
  type AppHealth,
  type AppInfo,
  fetchAppHealth,
  fetchAppInfo,
  fetchLicences,
  fetchPlatformInfo,
  type LicencesBundle,
  type PlatformInfo,
} from "../../lib/ipc";
import { useTheme } from "../../lib/theme";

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
  const { theme, setTheme } = useTheme();
  const [diagnostics, setDiagnostics] = useState<
    LoadState<DiagnosticsSnapshot>
  >({
    status: "loading",
  });
  const [licences, setLicences] = useState<LoadState<LicencesBundle>>({
    status: "loading",
  });
  const [activeLicenceId, setActiveLicenceId] = useState<string>("");
  const mountedRef = useRef(true);
  const diagnosticsReqRef = useRef(0);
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

  useEffect(() => {
    void loadDiagnostics();
    void loadLicences();
  }, [loadDiagnostics, loadLicences]);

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
        <span className="phase-badge">Phase 1.1</span>
      </header>

      <div className="settings-grid">
        <section className="card" aria-labelledby="appearance-heading">
          <h2 id="appearance-heading" className="card-title">
            Appearance
          </h2>
          <p className="card-text">
            Dark theme is active by default. Persistence across restarts will
            connect to SQLite settings in Phase 1.2.
          </p>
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
                title="Partial diagnostics or degraded logging"
                message={
                  diagnostics.data.health.logging_error ??
                  "Local file logging is degraded."
                }
                recovery="Check permissions on your ChessLabData folder if file logging failed."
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
