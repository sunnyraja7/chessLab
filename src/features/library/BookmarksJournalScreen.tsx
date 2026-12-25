// SPDX-License-Identifier: GPL-3.0-or-later

import { ScreenStateView } from "../../components/ScreenStateView";

export function BookmarksJournalScreen() {
  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Bookmarks &amp; Journal</h1>
          <p className="screen-subtitle">
            Saved game positions, personal study notes, variations, and training
            journal entries.
          </p>
        </div>
        <span className="phase-badge">Phases 3.5 / 8.3</span>
      </header>

      <ScreenStateView
        kind="empty"
        title="No bookmarks or journal entries yet"
        message="Position bookmarks, notes, and saved variations arrive in Phase 3.5, with the full study view and training calendar arriving in Phase 8.3."
      />
    </div>
  );
}
