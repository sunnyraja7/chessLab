// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function ReviewScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Review</h1>
          <p className="screen-subtitle">
            Move-by-move game review with evaluation bar, Stockfish 19 lines,
            classifications, plain-English explanations, swing graph, and
            material chart.
          </p>
        </div>
        <span className="phase-badge">Phase 2.4</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No game selected for review"
        message="The analysis board arrives in Phase 1.3, the Stockfish 19 engine actor in Phase 1.5, and full move review with classifications and explanations in Phase 2.4."
        recovery="No fabricated evaluations or sample game moves are displayed."
      />
    </div>
  );
}
