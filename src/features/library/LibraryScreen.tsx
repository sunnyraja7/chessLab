// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function LibraryScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Library</h1>
          <p className="screen-subtitle">
            Browse, filter, sort, tag, export, and manage imported games and the
            recycle bin.
          </p>
        </div>
        <span className="phase-badge">Phases 1.2 / 3.1</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="Your game library is empty"
        message="No games are stored because the local SQLite database layer is scheduled for Phase 1.2 and full search/filter/export controls arrive in Phase 3.1."
        recovery="No sample games are seeded into CHESSLAB."
      />
    </div>
  );
}
