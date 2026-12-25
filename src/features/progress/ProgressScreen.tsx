// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function ProgressScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Progress</h1>
          <p className="screen-subtitle">
            Long-term trends across game phases, accuracy, time trouble, and
            mistake categories.
          </p>
        </div>
        <span className="phase-badge">Phases 3.4 / 6.3</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No progress data yet"
        message="Progress reports require analysed games with sufficient sample sizes. Opening and chart metrics arrive in Phase 3.4, with full phase and progress reports in Phase 6.3."
      />
    </div>
  );
}
