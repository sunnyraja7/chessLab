// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function QueueScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Queue</h1>
          <p className="screen-subtitle">
            Background Stockfish 19 analysis queue with pause, resume, priority,
            batching, and crash recovery.
          </p>
        </div>
        <span className="phase-badge">Phase 2.1</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="Analysis queue is idle"
        message="No analysis jobs exist yet. The persistent priority queue with pause, resume, cancel, and battery-power handling is scheduled for Phase 2.1."
        action={
          <div className="btn-group">
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 2.1"
            >
              Pause queue
            </button>
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 2.1"
            >
              Resume queue
            </button>
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 2.1"
            >
              Cancel all
            </button>
          </div>
        }
      />
    </div>
  );
}
