// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";
import { type DbStatusDto, normalizeAppError } from "../../lib/ipc";

interface DbRecoveryScreenProps {
  status: DbStatusDto;
  onRetry: () => void;
  retrying?: boolean;
}

/**
 * Full-shell refusal and recovery screen rendered when the local SQLite database
 * cannot be opened safely (`schema_too_new`, `recovery_needed`, or `unavailable`).
 */
export function DbRecoveryScreen({
  status,
  onRetry,
  retrying = false,
}: DbRecoveryScreenProps) {
  const isDowngrade =
    status.state === "schema_too_new" ||
    status.error?.code === "MIGRATION_DOWNGRADE";
  const isRecovery = status.state === "recovery_needed";

  const title = isDowngrade
    ? "Database created by a newer version"
    : isRecovery
      ? "Database needs recovery"
      : "Database unavailable";

  const subtitle = isDowngrade
    ? "CHESSLAB refused to open this database to prevent data loss or incompatible schema changes."
    : "CHESSLAB stopped before making changes so your original database file remains preserved.";

  const safeError = status.error
    ? normalizeAppError(status.error, "The local database could not be opened.")
    : {
        code: "INTERNAL" as const,
        message: "The local database could not be opened.",
        detail: `state=${status.state}`,
        recovery: "Restart CHESSLAB after checking your ChessLabData folder.",
      };

  return (
    <div className="recovery-shell">
      <div className="recovery-card">
        <header className="screen-header">
          <div>
            <h1 className="screen-title">{title}</h1>
            <p className="screen-subtitle">{subtitle}</p>
          </div>
          <span className="phase-badge">Database Guard</span>
        </header>

        <ScreenStateView
          kind="error"
          title={
            isDowngrade
              ? "Upgrade required before opening"
              : "Original file left untouched"
          }
          message={safeError.message}
          error={safeError}
          action={
            <button
              type="button"
              className="btn btn-primary"
              disabled={retrying}
              onClick={onRetry}
            >
              {retrying ? "Checking database…" : "Retry"}
            </button>
          }
        />

        <section className="card" aria-label="Database recovery details">
          <h2 className="card-title">Preserved Data Guidance</h2>
          <p className="card-text" style={{ marginBottom: 12 }}>
            Your original database file has been left untouched.{" "}
            {isDowngrade
              ? "Install a newer version of CHESSLAB to continue working with this library."
              : "Close any other process locking ChessLabData, check permissions and disk space, or restart CHESSLAB once resolved. You can also restore a verified .clbackup archive from Settings."}
          </p>
          <dl className="diag-list">
            <dt>Database state</dt>
            <dd>{status.state}</dd>
            <dt>Database path</dt>
            <dd>{status.db_path || "Unavailable"}</dd>
            <dt>Supported schema</dt>
            <dd>v{status.max_schema_version}</dd>
          </dl>
        </section>
      </div>
    </div>
  );
}
