// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function WeaknessesScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Weaknesses</h1>
          <p className="screen-subtitle">
            Recurring blunder patterns backed by evidence thresholds and exact
            game examples.
          </p>
        </div>
        <span className="phase-badge">Phase 4.2</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No weakness patterns detected yet"
        message="Blunder pattern detection only reports recurring motifs backed by analysed games. This screen activates in Phase 4.2."
      />
    </div>
  );
}
