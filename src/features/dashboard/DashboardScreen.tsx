// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function DashboardScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Dashboard</h1>
          <p className="screen-subtitle">
            Personal overview of imported games, reviewed accuracy, openings,
            and coaching priorities.
          </p>
        </div>
        <span className="phase-badge">Phase 3.3</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No games or statistics yet"
        message="CHESSLAB never displays sample or placeholder statistics. Once the database (Phase 1.2), PGN import (Phase 1.4), and dashboard queries (Phase 3.3) are active, real summaries from your games will appear here."
        recovery="Continue to Settings to verify local diagnostics, themes, and licence notices."
      />
    </div>
  );
}
