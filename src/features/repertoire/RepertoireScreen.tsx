// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function RepertoireScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Repertoire</h1>
          <p className="screen-subtitle">
            Maintain your White and Black opening trees and compare games for
            first deviations.
          </p>
        </div>
        <span className="phase-badge">Phase 4.1</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No repertoires created yet"
        message="Position-keyed repertoire management, PGN import, and deviation tracking arrive in Phase 4.1."
      />
    </div>
  );
}
