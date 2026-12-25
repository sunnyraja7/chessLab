// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function TrainingScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Training</h1>
          <p className="screen-subtitle">
            Personalized puzzles generated from your own mistakes, solved with
            SM-2 spaced repetition.
          </p>
        </div>
        <span className="phase-badge">Phases 5.1–5.3</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No puzzles due yet"
        message="Puzzles are generated only from verified mistakes in your analysed games. Puzzle generation, the solver, and spaced-repetition tracking arrive in Phase 5."
      />
    </div>
  );
}
