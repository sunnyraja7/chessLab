// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function PositionExplorerScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Position Explorer</h1>
          <p className="screen-subtitle">
            Explore legal moves, opening classifications, transpositions, live
            engine lines, and local Syzygy tablebases.
          </p>
        </div>
        <span className="phase-badge">Phases 1.3 / 1.5 / 6.1</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="Board explorer not yet active"
        message="The @lichess-org/chessground board with Wikimedia cburnett pieces, FEN validation, and opening book lookup arrives in Phase 1.3. Live Stockfish 19 analysis arrives in Phase 1.5."
      />
    </div>
  );
}
