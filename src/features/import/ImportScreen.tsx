// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function ImportScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Import</h1>
          <p className="screen-subtitle">
            Import PGN files, pasted PGN text, manual FEN/SAN/UCI positions, or
            chessboard screenshots.
          </p>
        </div>
        <span className="phase-badge">Phases 1.3–1.4 / 7</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="Import pipeline not yet enabled"
        message="Streaming PGN import with duplicate detection and player identity setup arrives in Phase 1.4; manual FEN setup arrives in Phase 1.3; screenshot import arrives in Phase 7."
        recovery="Wait for the Phase 1.3–1.4 backend commands before importing games."
        action={
          <div className="btn-group">
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 1.4"
            >
              Import PGN file
            </button>
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 1.3"
            >
              Enter FEN / Manual setup
            </button>
            <button
              type="button"
              className="btn"
              disabled
              title="Available in Phase 7"
            >
              Import screenshot
            </button>
          </div>
        }
      />
    </div>
  );
}
