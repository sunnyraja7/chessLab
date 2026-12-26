// SPDX-License-Identifier: GPL-3.0-or-later

import type { AppHealth, AppInfo } from "../lib/ipc";
import { useTheme } from "../lib/theme";

interface StatusBarProps {
  appInfo: AppInfo | null;
  health: AppHealth | null;
}

const QUEUE_UNAVAILABLE_REASON =
  "Analysis queue engine is scheduled for Phase 2.1.";

/**
 * Persistent bottom status bar (`docs/SPEC.md` Part 9).
 * Queue controls stay honestly disabled with reason until Phase 2.1 ships.
 */
export function StatusBar({ appInfo, health }: StatusBarProps) {
  const { theme } = useTheme();
  const healthDotClass =
    health?.status === "ok"
      ? "status-dot status-dot--ok"
      : health?.status === "degraded"
        ? "status-dot status-dot--warn"
        : "status-dot";

  return (
    <footer className="status-bar">
      <div className="status-group">
        <span className="status-dot" aria-hidden="true" />
        <strong>Queue idle</strong>
        <span className="status-note" title={QUEUE_UNAVAILABLE_REASON}>
          ({QUEUE_UNAVAILABLE_REASON})
        </span>
        <fieldset className="btn-group" aria-label="Queue controls">
          <button
            type="button"
            className="btn btn-compact"
            disabled
            title={QUEUE_UNAVAILABLE_REASON}
            aria-label="Pause queue (unavailable until Phase 2.1)"
          >
            Pause
          </button>
          <button
            type="button"
            className="btn btn-compact"
            disabled
            title={QUEUE_UNAVAILABLE_REASON}
            aria-label="Resume queue (unavailable until Phase 2.1)"
          >
            Resume
          </button>
          <button
            type="button"
            className="btn btn-compact"
            disabled
            title={QUEUE_UNAVAILABLE_REASON}
            aria-label="Cancel queue (unavailable until Phase 2.1)"
          >
            Cancel
          </button>
        </fieldset>
      </div>

      <div className="status-group">
        <span className={healthDotClass} aria-hidden="true" />
        <span className="mono">
          {health
            ? health.db_status !== "ready"
              ? `DB ${health.db_status}`
              : health.status === "ok"
                ? "DB & logs OK"
                : "Logs degraded"
            : "Backend standby"}
        </span>
        <span className="shortcut-pill">Theme: {theme}</span>
        {appInfo && <span className="mono">v{appInfo.version}</span>}
      </div>
    </footer>
  );
}
