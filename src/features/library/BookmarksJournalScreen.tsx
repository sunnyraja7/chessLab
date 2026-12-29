// SPDX-License-Identifier: GPL-3.0-or-later

import { Chess } from "chess.js";
import {
  type CSSProperties,
  type FormEvent,
  useCallback,
  useEffect,
  useMemo,
  useState,
} from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AppError,
  type Bookmark,
  bookmarksDelete,
  bookmarksList,
  bookmarksSave,
  type JournalEntry,
  journalDelete,
  journalList,
  journalSave,
  statsTrainingCalendar,
  type TrainingCalendar,
} from "../../lib/ipc";
import { ChessBoard, STARTING_FEN } from "../board";

type TabId = "bookmarks" | "journal" | "calendar";
type CalendarPreset = 30 | 84 | 180;

const TABS: readonly { id: TabId; label: string }[] = [
  { id: "bookmarks", label: "Bookmarks" },
  { id: "journal", label: "Chess Journal" },
  { id: "calendar", label: "Training Calendar" },
];

const WEEKDAY_LABELS = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];

const ACTIVITY_LABELS: Record<string, string> = {
  puzzle_attempt: "Puzzle attempt",
  game_review: "Game review",
  game_analysis: "Game analysis",
  repertoire_practice: "Repertoire practice",
  journal_entry: "Journal entry",
};

const TOOLBAR_STYLE: CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  alignItems: "center",
  justifyContent: "space-between",
  gap: 10,
};

const ROW_STYLE: CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  alignItems: "center",
  gap: 8,
};

const FIELD_STYLE: CSSProperties = {
  display: "flex",
  flexDirection: "column",
  gap: 4,
  minWidth: 0,
};

const LABEL_STYLE: CSSProperties = {
  fontSize: 12,
  fontWeight: 600,
  color: "var(--text-secondary)",
};

const INPUT_STYLE: CSSProperties = {
  backgroundColor: "var(--bg-code)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "7px 10px",
  fontSize: 13,
  color: "var(--text-primary)",
  minWidth: 0,
};

const SPLIT_GRID_STYLE: CSSProperties = {
  display: "grid",
  gridTemplateColumns: "minmax(260px, 1fr) minmax(300px, 1.15fr)",
  gap: 16,
  alignItems: "start",
};

const STAT_GRID_STYLE: CSSProperties = {
  display: "grid",
  gridTemplateColumns: "repeat(auto-fit, minmax(160px, 1fr))",
  gap: 12,
};

const STAT_VALUE_STYLE: CSSProperties = {
  margin: "4px 0 0",
  fontSize: 22,
  fontWeight: 700,
  fontFamily: "var(--font-mono)",
  color: "var(--text-primary)",
};

const STAT_LABEL_STYLE: CSSProperties = {
  margin: 0,
  fontSize: 12,
  fontWeight: 600,
  color: "var(--text-muted)",
};

function navigateTo(detail: {
  screen: "review" | "position-explorer";
  gameId?: number;
  ply?: number;
  fen?: string;
}) {
  window.dispatchEvent(new CustomEvent("chesslab:navigate", { detail }));
}

function isValidFen(raw: string): boolean {
  const trimmed = raw.trim();
  if (!trimmed) {
    return false;
  }
  try {
    new Chess(trimmed);
    return true;
  } catch {
    return false;
  }
}

function formatTimestamp(iso: string): string {
  const parsed = new Date(iso);
  if (Number.isNaN(parsed.getTime())) {
    return iso;
  }
  return parsed.toLocaleString(undefined, {
    year: "numeric",
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function formatIsoDateUtc(date: Date): string {
  const y = date.getUTCFullYear();
  const m = String(date.getUTCMonth() + 1).padStart(2, "0");
  const d = String(date.getUTCDate()).padStart(2, "0");
  return `${y}-${m}-${d}`;
}

function parseIsoDateUtc(iso: string): Date | null {
  const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(iso.trim());
  if (!match) {
    return null;
  }
  const y = Number(match[1]);
  const m = Number(match[2]);
  const d = Number(match[3]);
  const dt = new Date(Date.UTC(y, m - 1, d));
  if (
    dt.getUTCFullYear() !== y ||
    dt.getUTCMonth() !== m - 1 ||
    dt.getUTCDate() !== d
  ) {
    return null;
  }
  return dt;
}

function defaultDateRange(days: number): { from: string; to: string } {
  const now = new Date();
  const end = new Date(
    Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()),
  );
  const start = new Date(end.getTime() - (days - 1) * 86_400_000);
  return { from: formatIsoDateUtc(start), to: formatIsoDateUtc(end) };
}

function parseOptionalInt(
  raw: string,
  min: number,
  label: string,
): { ok: true; value: number | null } | { ok: false; error: string } {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { ok: true, value: null };
  }
  if (!/^\d+$/.test(trimmed)) {
    return { ok: false, error: `${label} must be a whole number.` };
  }
  const value = Number.parseInt(trimmed, 10);
  if (!Number.isSafeInteger(value) || value < min) {
    return { ok: false, error: `${label} must be at least ${min}.` };
  }
  return { ok: true, value };
}

function formatActivityKind(kind: string): string {
  const known = ACTIVITY_LABELS[kind];
  if (known) {
    return known;
  }
  const spaced = kind.replaceAll("_", " ").trim();
  if (!spaced) {
    return "Activity";
  }
  return spaced.charAt(0).toUpperCase() + spaced.slice(1);
}

function heatmapTier(count: number): 0 | 1 | 2 | 3 | 4 {
  if (count <= 0) return 0;
  if (count === 1) return 1;
  if (count <= 3) return 2;
  if (count <= 5) return 3;
  return 4;
}

function tierStyles(tier: 0 | 1 | 2 | 3 | 4, selected: boolean): CSSProperties {
  const border = selected
    ? "2px solid var(--focus-ring)"
    : tier === 0
      ? "1px solid var(--border-subtle)"
      : "1px solid var(--accent-border)";
  if (tier === 0) {
    return {
      backgroundColor: "var(--bg-surface-elevated)",
      color: "var(--text-muted)",
      border,
    };
  }
  if (tier === 1) {
    return {
      backgroundColor: "var(--accent-soft)",
      color: "var(--text-primary)",
      border,
    };
  }
  if (tier === 2) {
    return {
      backgroundColor: "var(--bg-active)",
      color: "var(--text-primary)",
      border,
    };
  }
  if (tier === 3) {
    return {
      backgroundColor: "var(--accent-border)",
      color: "var(--text-primary)",
      border,
    };
  }
  return {
    backgroundColor: "var(--accent)",
    color: "var(--text-inverse)",
    border,
  };
}

function BookmarksTab() {
  const [bookmarks, setBookmarks] = useState<Bookmark[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [searchInput, setSearchInput] = useState("");
  const [activeSearch, setActiveSearch] = useState("");
  const [selectedId, setSelectedId] = useState<number | null>(null);
  const [addOpen, setAddOpen] = useState(false);
  const [formFen, setFormFen] = useState(STARTING_FEN);
  const [formTitle, setFormTitle] = useState("");
  const [formGameId, setFormGameId] = useState("");
  const [formPly, setFormPly] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<number | null>(null);
  const [deletingId, setDeletingId] = useState<number | null>(null);
  const [editingTitle, setEditingTitle] = useState(false);
  const [titleDraft, setTitleDraft] = useState("");
  const [notice, setNotice] = useState<string | null>(null);

  const loadBookmarks = useCallback(async (search: string) => {
    setLoading(true);
    setError(null);
    const trimmed = search.trim();
    const res = await bookmarksList(null, trimmed || null);
    if (!res.ok) {
      setError(res.error);
      setLoading(false);
      return;
    }
    setBookmarks(res.data);
    setSelectedId((prev) => {
      if (prev !== null && res.data.some((b) => b.id === prev)) {
        return prev;
      }
      return res.data[0]?.id ?? null;
    });
    setLoading(false);
  }, []);

  useEffect(() => {
    void loadBookmarks(activeSearch);
  }, [activeSearch, loadBookmarks]);

  const selected = useMemo(
    () => bookmarks.find((item) => item.id === selectedId) ?? null,
    [bookmarks, selectedId],
  );

  useEffect(() => {
    setConfirmDeleteId(null);
    setEditingTitle(false);
    setTitleDraft(selected?.title ?? "");
  }, [selected]);

  const handleSearchSubmit = (event: FormEvent) => {
    event.preventDefault();
    setActiveSearch(searchInput);
  };

  const handleCreateBookmark = async (event: FormEvent) => {
    event.preventDefault();
    setFormError(null);
    setNotice(null);

    const fen = formFen.trim();
    if (!isValidFen(fen)) {
      setFormError(
        "Enter a valid FEN string (six space-separated fields representing a legal position).",
      );
      return;
    }
    const parsedGameId = parseOptionalInt(formGameId, 1, "Game ID");
    if (!parsedGameId.ok) {
      setFormError(parsedGameId.error);
      return;
    }
    const parsedPly = parseOptionalInt(formPly, 0, "Ply");
    if (!parsedPly.ok) {
      setFormError(parsedPly.error);
      return;
    }

    setSaving(true);
    const res = await bookmarksSave({
      id: null,
      game_id: parsedGameId.value,
      ply: parsedPly.value,
      fen,
      title: formTitle.trim() || null,
    });
    setSaving(false);

    if (!res.ok) {
      setFormError(`${res.error.message} (${res.error.code})`);
      return;
    }

    setBookmarks((prev) => [res.data, ...prev]);
    setSelectedId(res.data.id);
    setFormTitle("");
    setFormGameId("");
    setFormPly("");
    setFormFen(STARTING_FEN);
    setAddOpen(false);
    setNotice("Bookmark saved.");
  };

  const handleSaveTitle = async (event: FormEvent) => {
    event.preventDefault();
    if (!selected) return;
    setSaving(true);
    setNotice(null);
    const res = await bookmarksSave({
      id: selected.id,
      game_id: selected.game_id,
      ply: selected.ply,
      fen: selected.fen,
      title: titleDraft.trim() || null,
    });
    setSaving(false);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setBookmarks((prev) =>
      prev.map((item) => (item.id === res.data.id ? res.data : item)),
    );
    setEditingTitle(false);
    setNotice("Bookmark title updated.");
  };

  const handleConfirmDelete = async (id: number) => {
    setDeletingId(id);
    setNotice(null);
    const res = await bookmarksDelete(id);
    setDeletingId(null);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setConfirmDeleteId(null);
    setBookmarks((prev) => {
      const next = prev.filter((item) => item.id !== id);
      setSelectedId((curr) => (curr === id ? (next[0]?.id ?? null) : curr));
      return next;
    });
    setNotice("Bookmark deleted.");
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div style={TOOLBAR_STYLE}>
        <form onSubmit={handleSearchSubmit} style={ROW_STYLE}>
          <label
            htmlFor="bookmark-search"
            style={{ position: "absolute", left: -9999 }}
          >
            Search bookmarks
          </label>
          <input
            id="bookmark-search"
            type="search"
            style={{ ...INPUT_STYLE, minWidth: 240 }}
            placeholder="Filter by title or FEN…"
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
          <button type="submit" className="btn btn-compact">
            Search
          </button>
          {activeSearch && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => {
                setSearchInput("");
                setActiveSearch("");
              }}
            >
              Clear filter
            </button>
          )}
        </form>

        <div style={ROW_STYLE}>
          <button
            type="button"
            className="btn btn-primary btn-compact"
            onClick={() => {
              setAddOpen((open) => !open);
              setFormError(null);
            }}
          >
            {addOpen ? "Close form" : "Add bookmark"}
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadBookmarks(activeSearch)}
            disabled={loading}
          >
            Refresh
          </button>
        </div>
      </div>

      {notice && (
        <div className="inline-banner" role="status">
          <span>{notice}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setNotice(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {addOpen && (
        <form
          className="card"
          onSubmit={(e) => void handleCreateBookmark(e)}
          aria-label="Add manual FEN bookmark"
          style={{ display: "flex", flexDirection: "column", gap: 12 }}
        >
          <h2 className="card-title" style={{ marginBottom: 0 }}>
            Add manual FEN bookmark
          </h2>
          <div style={FIELD_STYLE}>
            <label htmlFor="bookmark-fen" style={LABEL_STYLE}>
              Position FEN (required)
            </label>
            <input
              id="bookmark-fen"
              type="text"
              className="mono"
              style={INPUT_STYLE}
              value={formFen}
              onChange={(e) => setFormFen(e.target.value)}
              required
            />
          </div>
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "minmax(180px, 2fr) 1fr 1fr",
              gap: 10,
            }}
          >
            <div style={FIELD_STYLE}>
              <label htmlFor="bookmark-title" style={LABEL_STYLE}>
                Title (optional)
              </label>
              <input
                id="bookmark-title"
                type="text"
                style={INPUT_STYLE}
                placeholder="e.g. Missed tactic on e6"
                value={formTitle}
                onChange={(e) => setFormTitle(e.target.value)}
              />
            </div>
            <div style={FIELD_STYLE}>
              <label htmlFor="bookmark-game-id" style={LABEL_STYLE}>
                Game ID (optional)
              </label>
              <input
                id="bookmark-game-id"
                type="number"
                min={1}
                style={INPUT_STYLE}
                placeholder="e.g. 42"
                value={formGameId}
                onChange={(e) => setFormGameId(e.target.value)}
              />
            </div>
            <div style={FIELD_STYLE}>
              <label htmlFor="bookmark-ply" style={LABEL_STYLE}>
                Ply (optional)
              </label>
              <input
                id="bookmark-ply"
                type="number"
                min={0}
                style={INPUT_STYLE}
                placeholder="e.g. 24"
                value={formPly}
                onChange={(e) => setFormPly(e.target.value)}
              />
            </div>
          </div>

          {formError && (
            <p
              role="alert"
              style={{
                margin: 0,
                fontSize: 13,
                color: "var(--status-error)",
              }}
            >
              {formError}
            </p>
          )}

          <div className="btn-group">
            <button
              type="submit"
              className="btn btn-primary btn-compact"
              disabled={saving}
            >
              {saving ? "Saving…" : "Save bookmark"}
            </button>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => {
                setAddOpen(false);
                setFormError(null);
              }}
            >
              Cancel
            </button>
          </div>
        </form>
      )}

      {loading && (
        <ScreenStateView
          kind="loading"
          title="Loading bookmarks"
          message="Reading saved position bookmarks from the local database."
        />
      )}

      {!loading && error && (
        <ScreenStateView
          kind="error"
          title="Unable to load bookmarks"
          message={error.message}
          error={error}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void loadBookmarks(activeSearch)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && !error && bookmarks.length === 0 && (
        <ScreenStateView
          kind="empty"
          title={
            activeSearch.trim()
              ? "No bookmarks match this filter"
              : "No position bookmarks saved yet"
          }
          message={
            activeSearch.trim()
              ? "Try a different search term or clear the filter to view all saved bookmarks."
              : "Save critical positions while reviewing games, exploring FENs, or use Add bookmark above to store any position manually."
          }
          action={
            <div className="btn-group">
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => setAddOpen(true)}
              >
                Add bookmark
              </button>
              {activeSearch.trim() && (
                <button
                  type="button"
                  className="btn"
                  onClick={() => {
                    setSearchInput("");
                    setActiveSearch("");
                  }}
                >
                  Clear filter
                </button>
              )}
            </div>
          }
        />
      )}

      {!loading && !error && bookmarks.length > 0 && (
        <div style={SPLIT_GRID_STYLE}>
          <section
            className="card"
            aria-label="Saved bookmarks list"
            style={{ padding: 14 }}
          >
            <h2 className="card-title" style={{ marginBottom: 10 }}>
              Saved positions ({bookmarks.length})
            </h2>
            <ul className="backup-list">
              {bookmarks.map((bm) => {
                const isSelected = bm.id === selectedId;
                return (
                  <li key={bm.id}>
                    <button
                      type="button"
                      onClick={() => setSelectedId(bm.id)}
                      aria-pressed={isSelected}
                      style={{
                        width: "100%",
                        textAlign: "left",
                        padding: "10px 12px",
                        borderRadius: "var(--radius-sm)",
                        cursor: "pointer",
                        backgroundColor: isSelected
                          ? "var(--bg-active)"
                          : "var(--bg-surface-elevated)",
                        border: isSelected
                          ? "1px solid var(--accent-border)"
                          : "1px solid var(--border-subtle)",
                        display: "flex",
                        flexDirection: "column",
                        gap: 4,
                      }}
                    >
                      <span
                        style={{
                          fontWeight: 600,
                          fontSize: 13,
                          color: "var(--text-primary)",
                        }}
                      >
                        {bm.title?.trim() || "Untitled bookmark"}
                      </span>
                      <span
                        className="mono"
                        style={{
                          fontSize: 11,
                          color: "var(--text-secondary)",
                          overflow: "hidden",
                          textOverflow: "ellipsis",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {bm.fen}
                      </span>
                      <span
                        style={{
                          fontSize: 11,
                          color: "var(--text-muted)",
                        }}
                      >
                        {bm.game_id !== null
                          ? `Game #${bm.game_id}${bm.ply !== null ? ` · Ply ${bm.ply}` : ""}`
                          : "Standalone FEN"}
                        {" · "}
                        {formatTimestamp(bm.created_at)}
                      </span>
                    </button>
                  </li>
                );
              })}
            </ul>
          </section>

          <section className="card" aria-label="Selected bookmark preview">
            {selected ? (
              <div
                style={{ display: "flex", flexDirection: "column", gap: 14 }}
              >
                <div style={TOOLBAR_STYLE}>
                  <h2 className="card-title" style={{ marginBottom: 0 }}>
                    {selected.title?.trim() || "Untitled bookmark"}
                  </h2>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => setEditingTitle((open) => !open)}
                  >
                    {editingTitle ? "Cancel rename" : "Edit title"}
                  </button>
                </div>

                {editingTitle && (
                  <form
                    onSubmit={(e) => void handleSaveTitle(e)}
                    style={ROW_STYLE}
                  >
                    <label
                      htmlFor="edit-bookmark-title"
                      style={{ position: "absolute", left: -9999 }}
                    >
                      Bookmark title
                    </label>
                    <input
                      id="edit-bookmark-title"
                      type="text"
                      style={{ ...INPUT_STYLE, flex: 1 }}
                      value={titleDraft}
                      onChange={(e) => setTitleDraft(e.target.value)}
                    />
                    <button
                      type="submit"
                      className="btn btn-primary btn-compact"
                      disabled={saving}
                    >
                      Save
                    </button>
                  </form>
                )}

                <div style={{ display: "flex", justifyContent: "center" }}>
                  {isValidFen(selected.fen) ? (
                    <ChessBoard
                      fen={selected.fen}
                      readOnly
                      drawable={false}
                      animate={false}
                      maxSize={280}
                      ariaLabel={`Preview board for ${selected.title?.trim() || "bookmark"}`}
                    />
                  ) : (
                    <ScreenStateView
                      kind="error"
                      title="Invalid FEN"
                      message="This bookmark's stored FEN could not be rendered on the preview board."
                    />
                  )}
                </div>

                <dl className="diag-list">
                  <dt>FEN</dt>
                  <dd>{selected.fen}</dd>
                  <dt>Source</dt>
                  <dd>
                    {selected.game_id !== null
                      ? `Game #${selected.game_id}${selected.ply !== null ? ` · Ply ${selected.ply}` : ""}`
                      : "Standalone position"}
                  </dd>
                  <dt>Saved</dt>
                  <dd>{formatTimestamp(selected.created_at)}</dd>
                </dl>

                <div className="btn-group">
                  <button
                    type="button"
                    className="btn btn-primary btn-compact"
                    onClick={() =>
                      navigateTo({
                        screen: "position-explorer",
                        fen: selected.fen,
                        gameId: selected.game_id ?? undefined,
                        ply: selected.ply ?? undefined,
                      })
                    }
                  >
                    Open in Explorer
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    disabled={selected.game_id === null}
                    title={
                      selected.game_id === null
                        ? "This bookmark is not linked to a stored game."
                        : `Open Game #${selected.game_id} in Review`
                    }
                    onClick={() => {
                      if (selected.game_id === null) return;
                      navigateTo({
                        screen: "review",
                        gameId: selected.game_id,
                        ply: selected.ply ?? undefined,
                        fen: selected.fen,
                      });
                    }}
                  >
                    Open in Review
                  </button>
                  {confirmDeleteId !== selected.id && (
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => setConfirmDeleteId(selected.id)}
                      style={{
                        borderColor: "var(--status-error-border)",
                        color: "var(--status-error)",
                      }}
                    >
                      Delete bookmark
                    </button>
                  )}
                </div>

                {confirmDeleteId === selected.id && (
                  <div
                    className="state-panel state-panel--error"
                    role="alertdialog"
                    aria-label="Confirm bookmark deletion"
                    style={{ padding: 14 }}
                  >
                    <p className="state-message">
                      Delete bookmark &ldquo;
                      {selected.title?.trim() || "Untitled bookmark"}&rdquo;?
                      This does not affect any game.
                    </p>
                    <div className="btn-group">
                      <button
                        type="button"
                        className="btn btn-compact"
                        disabled={deletingId === selected.id}
                        style={{
                          borderColor: "var(--status-error-border)",
                          backgroundColor: "var(--status-error-soft)",
                          color: "var(--status-error)",
                        }}
                        onClick={() => void handleConfirmDelete(selected.id)}
                      >
                        {deletingId === selected.id
                          ? "Deleting…"
                          : "Confirm delete"}
                      </button>
                      <button
                        type="button"
                        className="btn btn-compact"
                        onClick={() => setConfirmDeleteId(null)}
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}
              </div>
            ) : (
              <p className="card-text">
                Select a bookmark from the list to preview the position.
              </p>
            )}
          </section>
        </div>
      )}
    </div>
  );
}

function JournalTab() {
  const [entries, setEntries] = useState<JournalEntry[]>([]);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [searchInput, setSearchInput] = useState("");
  const [activeSearch, setActiveSearch] = useState("");
  const [editingId, setEditingId] = useState<number | null>(null);
  const [bodyDraft, setBodyDraft] = useState("");
  const [gameIdDraft, setGameIdDraft] = useState("");
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [confirmDeleteId, setConfirmDeleteId] = useState<number | null>(null);
  const [deletingId, setDeletingId] = useState<number | null>(null);
  const [sortOrder, setSortOrder] = useState<"newest" | "oldest">("newest");
  const [notice, setNotice] = useState<string | null>(null);

  const loadJournal = useCallback(async (search: string) => {
    setLoading(true);
    setError(null);
    const trimmed = search.trim();
    const res = await journalList({ search: trimmed || null });
    if (!res.ok) {
      setError(res.error);
      setLoading(false);
      return;
    }
    setEntries(res.data);
    setLoading(false);
  }, []);

  useEffect(() => {
    void loadJournal(activeSearch);
  }, [activeSearch, loadJournal]);

  const orderedEntries = useMemo(() => {
    const copy = [...entries];
    copy.sort((a, b) => {
      const cmp = a.created_at.localeCompare(b.created_at) || a.id - b.id;
      return sortOrder === "newest" ? -cmp : cmp;
    });
    return copy;
  }, [entries, sortOrder]);

  const resetForm = () => {
    setEditingId(null);
    setBodyDraft("");
    setGameIdDraft("");
    setFormError(null);
  };

  const handleSearchSubmit = (event: FormEvent) => {
    event.preventDefault();
    setActiveSearch(searchInput);
  };

  const handleSaveEntry = async (event: FormEvent) => {
    event.preventDefault();
    setFormError(null);
    setNotice(null);

    const body = bodyDraft.trim();
    if (!body) {
      setFormError("Journal entry text cannot be empty.");
      return;
    }

    const parsedGameId =
      editingId === null
        ? parseOptionalInt(gameIdDraft, 1, "Game ID")
        : { ok: true as const, value: null };
    if (!parsedGameId.ok) {
      setFormError(parsedGameId.error);
      return;
    }

    setSaving(true);
    const res = await journalSave({
      id: editingId,
      game_id: editingId === null ? parsedGameId.value : null,
      body,
    });
    setSaving(false);

    if (!res.ok) {
      setFormError(`${res.error.message} (${res.error.code})`);
      return;
    }

    if (editingId === null) {
      setEntries((prev) => [res.data, ...prev]);
      setNotice("Journal entry added.");
    } else {
      setEntries((prev) =>
        prev.map((entry) => (entry.id === res.data.id ? res.data : entry)),
      );
      setNotice("Journal entry updated.");
    }
    resetForm();
  };

  const handleStartEdit = (entry: JournalEntry) => {
    setEditingId(entry.id);
    setBodyDraft(entry.body);
    setGameIdDraft(entry.game_id !== null ? String(entry.game_id) : "");
    setFormError(null);
    setConfirmDeleteId(null);
  };

  const handleConfirmDelete = async (id: number) => {
    setDeletingId(id);
    setNotice(null);
    const res = await journalDelete(id);
    setDeletingId(null);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setConfirmDeleteId(null);
    setEntries((prev) => prev.filter((entry) => entry.id !== id));
    if (editingId === id) {
      resetForm();
    }
    setNotice("Journal entry deleted.");
  };

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <form
        className="card"
        onSubmit={(e) => void handleSaveEntry(e)}
        aria-label={
          editingId === null ? "New journal entry" : "Edit journal entry"
        }
        style={{ display: "flex", flexDirection: "column", gap: 12 }}
      >
        <h2 className="card-title" style={{ marginBottom: 0 }}>
          {editingId === null
            ? "Write a journal entry"
            : `Editing entry #${editingId}`}
        </h2>
        <div style={FIELD_STYLE}>
          <label htmlFor="journal-body" style={LABEL_STYLE}>
            Reflection / study note
          </label>
          <textarea
            id="journal-body"
            rows={4}
            style={{ ...INPUT_STYLE, resize: "vertical" }}
            placeholder="Record takeaways, calculation slips, time management notes, or study goals…"
            value={bodyDraft}
            onChange={(e) => setBodyDraft(e.target.value)}
            required
          />
        </div>
        <div style={ROW_STYLE}>
          <div style={{ ...FIELD_STYLE, width: 200 }}>
            <label htmlFor="journal-game-id" style={LABEL_STYLE}>
              Linked Game ID (optional)
            </label>
            <input
              id="journal-game-id"
              type="number"
              min={1}
              style={INPUT_STYLE}
              placeholder="e.g. 12"
              value={gameIdDraft}
              disabled={editingId !== null}
              onChange={(e) => setGameIdDraft(e.target.value)}
            />
          </div>
          {editingId !== null && (
            <span
              style={{
                fontSize: 12,
                color: "var(--text-muted)",
                alignSelf: "flex-end",
                paddingBottom: 8,
              }}
            >
              Linked game ID is preserved when editing an existing entry.
            </span>
          )}
        </div>

        {formError && (
          <p
            role="alert"
            style={{
              margin: 0,
              fontSize: 13,
              color: "var(--status-error)",
            }}
          >
            {formError}
          </p>
        )}

        <div className="btn-group">
          <button
            type="submit"
            className="btn btn-primary btn-compact"
            disabled={saving}
          >
            {saving
              ? "Saving…"
              : editingId === null
                ? "Add entry"
                : "Save changes"}
          </button>
          {(editingId !== null || bodyDraft || gameIdDraft) && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={resetForm}
            >
              Cancel
            </button>
          )}
        </div>
      </form>

      <div style={TOOLBAR_STYLE}>
        <form onSubmit={handleSearchSubmit} style={ROW_STYLE}>
          <label
            htmlFor="journal-search"
            style={{ position: "absolute", left: -9999 }}
          >
            Search journal
          </label>
          <input
            id="journal-search"
            type="search"
            style={{ ...INPUT_STYLE, minWidth: 240 }}
            placeholder="Search journal entries…"
            value={searchInput}
            onChange={(e) => setSearchInput(e.target.value)}
          />
          <button type="submit" className="btn btn-compact">
            Search
          </button>
          {activeSearch && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => {
                setSearchInput("");
                setActiveSearch("");
              }}
            >
              Clear filter
            </button>
          )}
        </form>

        <div style={ROW_STYLE}>
          <label htmlFor="journal-sort" style={LABEL_STYLE}>
            Order
          </label>
          <select
            id="journal-sort"
            style={INPUT_STYLE}
            value={sortOrder}
            onChange={(e) =>
              setSortOrder(e.target.value === "oldest" ? "oldest" : "newest")
            }
          >
            <option value="newest">Newest first</option>
            <option value="oldest">Oldest first</option>
          </select>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadJournal(activeSearch)}
            disabled={loading}
          >
            Refresh
          </button>
        </div>
      </div>

      {notice && (
        <div className="inline-banner" role="status">
          <span>{notice}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setNotice(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {loading && (
        <ScreenStateView
          kind="loading"
          title="Loading journal"
          message="Reading chess journal entries from the local database."
        />
      )}

      {!loading && error && (
        <ScreenStateView
          kind="error"
          title="Unable to load journal"
          message={error.message}
          error={error}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void loadJournal(activeSearch)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && !error && orderedEntries.length === 0 && (
        <ScreenStateView
          kind="empty"
          title={
            activeSearch.trim()
              ? "No journal entries match this search"
              : "No journal entries yet"
          }
          message={
            activeSearch.trim()
              ? "Try another keyword or clear your filter to see all journal entries."
              : "Use the form above to record study notes, post-game reflections, and improvement milestones."
          }
          action={
            activeSearch.trim() ? (
              <button
                type="button"
                className="btn"
                onClick={() => {
                  setSearchInput("");
                  setActiveSearch("");
                }}
              >
                Clear filter
              </button>
            ) : undefined
          }
        />
      )}

      {!loading && !error && orderedEntries.length > 0 && (
        <ul className="backup-list" aria-label="Chess journal entries">
          {orderedEntries.map((entry) => (
            <li key={entry.id} className="backup-item">
              <div className="backup-item-header">
                <div style={ROW_STYLE}>
                  <span
                    className="mono"
                    style={{ fontSize: 12, color: "var(--text-muted)" }}
                  >
                    {formatTimestamp(entry.created_at)}
                  </span>
                  {entry.game_id !== null && (
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() =>
                        navigateTo({
                          screen: "review",
                          gameId: entry.game_id ?? undefined,
                        })
                      }
                    >
                      Game #{entry.game_id} · Open in Review
                    </button>
                  )}
                </div>
                <div className="btn-group">
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => handleStartEdit(entry)}
                  >
                    Edit
                  </button>
                  {confirmDeleteId !== entry.id && (
                    <button
                      type="button"
                      className="btn btn-compact"
                      style={{
                        borderColor: "var(--status-error-border)",
                        color: "var(--status-error)",
                      }}
                      onClick={() => setConfirmDeleteId(entry.id)}
                    >
                      Delete
                    </button>
                  )}
                </div>
              </div>

              <p
                style={{
                  margin: "10px 0 0",
                  whiteSpace: "pre-wrap",
                  color: "var(--text-primary)",
                  fontSize: 14,
                }}
              >
                {entry.body}
              </p>

              {confirmDeleteId === entry.id && (
                <div
                  className="state-panel state-panel--error"
                  role="alertdialog"
                  aria-label="Confirm journal entry deletion"
                  style={{ marginTop: 10, padding: 12 }}
                >
                  <p className="state-message">
                    Delete this journal entry permanently?
                  </p>
                  <div className="btn-group">
                    <button
                      type="button"
                      className="btn btn-compact"
                      disabled={deletingId === entry.id}
                      style={{
                        borderColor: "var(--status-error-border)",
                        backgroundColor: "var(--status-error-soft)",
                        color: "var(--status-error)",
                      }}
                      onClick={() => void handleConfirmDelete(entry.id)}
                    >
                      {deletingId === entry.id ? "Deleting…" : "Confirm delete"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => setConfirmDeleteId(null)}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              )}
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

interface CalendarCell {
  date: string;
  count: number;
  byKind: Record<string, number>;
  inRange: boolean;
}

function buildCalendarWeeks(
  fromDate: string,
  toDate: string,
  calendar: TrainingCalendar | null,
): CalendarCell[][] {
  const start = parseIsoDateUtc(fromDate);
  const end = parseIsoDateUtc(toDate);
  if (!start || !end || start > end) {
    return [];
  }

  const dayMap = new Map<
    string,
    { total: number; byKind: Record<string, number> }
  >();
  if (calendar) {
    for (const day of calendar.days) {
      const normalized: Record<string, number> = {};
      for (const [k, v] of Object.entries(day.by_kind)) {
        if (v !== undefined) {
          normalized[k] = v;
        }
      }
      dayMap.set(day.date, { total: day.total_count, byKind: normalized });
    }
  }

  const cells: CalendarCell[] = [];
  const padStart = start.getUTCDay();
  for (let i = 0; i < padStart; i++) {
    cells.push({
      date: `pad-start-${i}`,
      count: 0,
      byKind: {},
      inRange: false,
    });
  }

  let cursor = start.getTime();
  const endMs = end.getTime();
  while (cursor <= endMs) {
    const iso = formatIsoDateUtc(new Date(cursor));
    const found = dayMap.get(iso);
    cells.push({
      date: iso,
      count: found?.total ?? 0,
      byKind: found?.byKind ?? {},
      inRange: true,
    });
    cursor += 86_400_000;
  }

  const remainder = cells.length % 7;
  if (remainder !== 0) {
    for (let i = 0; i < 7 - remainder; i++) {
      cells.push({
        date: `pad-end-${i}`,
        count: 0,
        byKind: {},
        inRange: false,
      });
    }
  }

  const weeks: CalendarCell[][] = [];
  for (let i = 0; i < cells.length; i += 7) {
    weeks.push(cells.slice(i, i + 7));
  }
  return weeks;
}

function CalendarTab() {
  const initialRange = useMemo(() => defaultDateRange(84), []);
  const [fromDate, setFromDate] = useState(initialRange.from);
  const [toDate, setToDate] = useState(initialRange.to);
  const [calendar, setCalendar] = useState<TrainingCalendar | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);
  const [selectedDay, setSelectedDay] = useState<string | null>(null);
  const [rangeError, setRangeError] = useState<string | null>(null);

  const loadCalendar = useCallback(async (from: string, to: string) => {
    const start = parseIsoDateUtc(from);
    const end = parseIsoDateUtc(to);
    if (!start || !end) {
      setRangeError("Enter valid YYYY-MM-DD dates.");
      return;
    }
    if (start > end) {
      setRangeError("Start date must not be after end date.");
      return;
    }
    setRangeError(null);
    setLoading(true);
    setError(null);
    const res = await statsTrainingCalendar(from, to);
    if (!res.ok) {
      setError(res.error);
      setLoading(false);
      return;
    }
    setCalendar(res.data);
    setSelectedDay((prev) => {
      if (prev && res.data.days.some((d) => d.date === prev)) {
        return prev;
      }
      return res.data.days[res.data.days.length - 1]?.date ?? null;
    });
    setLoading(false);
  }, []);

  useEffect(() => {
    void loadCalendar(fromDate, toDate);
  }, [fromDate, toDate, loadCalendar]);

  const applyPreset = (days: CalendarPreset) => {
    const next = defaultDateRange(days);
    setFromDate(next.from);
    setToDate(next.to);
  };

  const weeks = useMemo(
    () => buildCalendarWeeks(fromDate, toDate, calendar),
    [fromDate, toDate, calendar],
  );

  const selectedDayRecord = useMemo(
    () => calendar?.days.find((d) => d.date === selectedDay) ?? null,
    [calendar, selectedDay],
  );

  const kindEntries = useMemo(() => {
    if (!calendar) return [];
    return Object.entries(calendar.totals_by_kind)
      .filter((entry): entry is [string, number] => entry[1] !== undefined)
      .sort((a, b) => b[1] - a[1] || a[0].localeCompare(b[0]));
  }, [calendar]);

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div style={TOOLBAR_STYLE}>
        <div className="btn-group">
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => applyPreset(30)}
          >
            Last 30 days
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => applyPreset(84)}
          >
            Last 12 weeks
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => applyPreset(180)}
          >
            Last 6 months
          </button>
        </div>

        <div style={ROW_STYLE}>
          <label htmlFor="calendar-from" style={LABEL_STYLE}>
            From
          </label>
          <input
            id="calendar-from"
            type="date"
            style={INPUT_STYLE}
            value={fromDate}
            onChange={(e) => setFromDate(e.target.value)}
          />
          <label htmlFor="calendar-to" style={LABEL_STYLE}>
            To
          </label>
          <input
            id="calendar-to"
            type="date"
            style={INPUT_STYLE}
            value={toDate}
            onChange={(e) => setToDate(e.target.value)}
          />
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => void loadCalendar(fromDate, toDate)}
            disabled={loading}
          >
            Refresh
          </button>
        </div>
      </div>

      {rangeError && (
        <p
          role="alert"
          style={{ margin: 0, fontSize: 13, color: "var(--status-error)" }}
        >
          {rangeError}
        </p>
      )}

      {loading && (
        <ScreenStateView
          kind="loading"
          title="Loading training calendar"
          message="Computing active days, streaks, and activity totals locally."
        />
      )}

      {!loading && error && (
        <ScreenStateView
          kind="error"
          title="Unable to load training calendar"
          message={error.message}
          error={error}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void loadCalendar(fromDate, toDate)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && !error && calendar && (
        <>
          <section
            style={STAT_GRID_STYLE}
            aria-label="Training calendar summary"
          >
            <div className="card" style={{ padding: 14 }}>
              <p style={STAT_LABEL_STYLE}>Active days</p>
              <p style={STAT_VALUE_STYLE}>{calendar.active_days}</p>
            </div>
            <div className="card" style={{ padding: 14 }}>
              <p style={STAT_LABEL_STYLE}>Current streak</p>
              <p style={STAT_VALUE_STYLE}>
                {calendar.current_streak_days}{" "}
                <span
                  style={{
                    fontSize: 13,
                    fontWeight: 500,
                    color: "var(--text-muted)",
                  }}
                >
                  {calendar.current_streak_days === 1 ? "day" : "days"}
                </span>
              </p>
            </div>
            <div className="card" style={{ padding: 14 }}>
              <p style={STAT_LABEL_STYLE}>Longest streak</p>
              <p style={STAT_VALUE_STYLE}>
                {calendar.longest_streak_days}{" "}
                <span
                  style={{
                    fontSize: 13,
                    fontWeight: 500,
                    color: "var(--text-muted)",
                  }}
                >
                  {calendar.longest_streak_days === 1 ? "day" : "days"}
                </span>
              </p>
            </div>
            <div className="card" style={{ padding: 14 }}>
              <p style={STAT_LABEL_STYLE}>Total activities</p>
              <p style={STAT_VALUE_STYLE}>{calendar.total_events}</p>
            </div>
          </section>

          {calendar.total_events === 0 && (
            <ScreenStateView
              kind="empty"
              title="No training activity logged in this range"
              message="Completed puzzle attempts and logged training sessions between these dates will appear in the heatmap below."
            />
          )}

          <section className="card" aria-label="Daily activity heatmap">
            <div style={{ ...TOOLBAR_STYLE, marginBottom: 12 }}>
              <h2 className="card-title" style={{ marginBottom: 0 }}>
                Daily activity ({calendar.from_date} to {calendar.to_date})
              </h2>
              <div
                style={{
                  ...ROW_STYLE,
                  fontSize: 11,
                  color: "var(--text-muted)",
                }}
              >
                <span>Legend:</span>
                {(
                  [
                    [0, "0"],
                    [1, "1"],
                    [2, "2–3"],
                    [3, "4–5"],
                    [4, "6+"],
                  ] as const
                ).map(([tier, label]) => (
                  <span
                    key={tier}
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 4,
                    }}
                  >
                    <span
                      aria-hidden="true"
                      style={{
                        ...tierStyles(tier, false),
                        display: "inline-block",
                        width: 14,
                        height: 14,
                        borderRadius: 3,
                      }}
                    />
                    <span>{label}</span>
                  </span>
                ))}
              </div>
            </div>

            <div style={{ overflowX: "auto", paddingBottom: 4 }}>
              <table
                aria-label="Training activity heatmap grid"
                style={{
                  borderCollapse: "separate",
                  borderSpacing: 4,
                  width: "fit-content",
                }}
              >
                <tbody>
                  {WEEKDAY_LABELS.map((dayLabel, rowIdx) => (
                    <tr key={dayLabel}>
                      <th
                        scope="row"
                        style={{
                          fontSize: 11,
                          fontWeight: 500,
                          textAlign: "left",
                          color: "var(--text-muted)",
                          paddingRight: 6,
                          fontFamily: "var(--font-mono)",
                        }}
                      >
                        {dayLabel}
                      </th>
                      {weeks.map((week) => {
                        const cell = week[rowIdx];
                        if (!cell?.inRange) {
                          return (
                            <td
                              key={cell?.date ?? `empty-${rowIdx}`}
                              style={{ width: 26, height: 26, padding: 0 }}
                              aria-hidden="true"
                            />
                          );
                        }
                        const tier = heatmapTier(cell.count);
                        const isSelected = selectedDay === cell.date;
                        const label = `${cell.date}: ${cell.count} ${cell.count === 1 ? "activity" : "activities"}`;
                        return (
                          <td
                            key={cell.date}
                            style={{ width: 26, height: 26, padding: 0 }}
                          >
                            <button
                              type="button"
                              aria-label={label}
                              aria-pressed={isSelected}
                              title={label}
                              onClick={() => setSelectedDay(cell.date)}
                              style={{
                                ...tierStyles(tier, isSelected),
                                width: 26,
                                height: 26,
                                padding: 0,
                                borderRadius: 4,
                                fontSize: 10,
                                fontWeight: cell.count > 0 ? 700 : 400,
                                fontFamily: "var(--font-mono)",
                                cursor: "pointer",
                                display: "inline-flex",
                                alignItems: "center",
                                justifyContent: "center",
                              }}
                            >
                              {cell.count}
                            </button>
                          </td>
                        );
                      })}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>

            <div
              style={{
                marginTop: 12,
                paddingTop: 10,
                borderTop: "1px solid var(--border-subtle)",
                fontSize: 13,
                color: "var(--text-secondary)",
              }}
            >
              {selectedDayRecord ? (
                <div style={ROW_STYLE}>
                  <strong className="mono">{selectedDayRecord.date}</strong>
                  <span>
                    {selectedDayRecord.total_count}{" "}
                    {selectedDayRecord.total_count === 1
                      ? "activity"
                      : "activities"}
                  </span>
                  {Object.entries(selectedDayRecord.by_kind).map(
                    ([kind, count]) =>
                      count !== undefined ? (
                        <span key={kind} className="shortcut-pill">
                          {formatActivityKind(kind)}: {count}
                        </span>
                      ) : null,
                  )}
                </div>
              ) : selectedDay ? (
                <span>
                  <strong className="mono">{selectedDay}</strong>: 0 activities
                </span>
              ) : (
                <span>
                  Select any day square to inspect its activity breakdown.
                </span>
              )}
            </div>
          </section>

          <section className="card" aria-label="Breakdown by activity kind">
            <h2 className="card-title">Breakdown by activity kind</h2>
            {kindEntries.length === 0 ? (
              <p className="card-text">
                No activity categories recorded in this date range (—).
              </p>
            ) : (
              <div
                style={{ display: "flex", flexDirection: "column", gap: 10 }}
              >
                {kindEntries.map(([kind, count]) => {
                  const pct =
                    calendar.total_events > 0
                      ? (count / calendar.total_events) * 100
                      : 0;
                  return (
                    <div
                      key={kind}
                      style={{
                        display: "grid",
                        gridTemplateColumns: "minmax(150px, 220px) 1fr auto",
                        gap: 12,
                        alignItems: "center",
                      }}
                    >
                      <span
                        style={{
                          fontSize: 13,
                          fontWeight: 500,
                          color: "var(--text-primary)",
                        }}
                      >
                        {formatActivityKind(kind)}
                      </span>
                      <div
                        aria-hidden="true"
                        style={{
                          height: 10,
                          borderRadius: 999,
                          backgroundColor: "var(--bg-code)",
                          border: "1px solid var(--border-subtle)",
                          overflow: "hidden",
                        }}
                      >
                        <div
                          style={{
                            width: `${pct.toFixed(1)}%`,
                            height: "100%",
                            backgroundColor: "var(--accent)",
                          }}
                        />
                      </div>
                      <span
                        className="mono"
                        style={{
                          fontSize: 12,
                          color: "var(--text-secondary)",
                          whiteSpace: "nowrap",
                        }}
                      >
                        {count} ({pct.toFixed(0)}%)
                      </span>
                    </div>
                  );
                })}
              </div>
            )}
          </section>
        </>
      )}
    </div>
  );
}

export function BookmarksJournalScreen() {
  const [activeTab, setActiveTab] = useState<TabId>("bookmarks");

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Bookmarks &amp; Journal</h1>
          <p className="screen-subtitle">
            Study saved position bookmarks, maintain your chronological chess
            journal, and review training consistency on the activity calendar.
          </p>
        </div>
        <span className="phase-badge">Phases 3.5 / 8.3</span>
      </header>

      <div
        className="licence-tabs"
        role="tablist"
        aria-label="Bookmarks and journal sections"
      >
        {TABS.map((tab) => (
          <button
            key={tab.id}
            id={`bj-tab-${tab.id}`}
            type="button"
            role="tab"
            className="licence-tab"
            aria-selected={activeTab === tab.id}
            aria-controls={`bj-panel-${tab.id}`}
            onClick={() => setActiveTab(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      <div
        id={`bj-panel-${activeTab}`}
        role="tabpanel"
        aria-labelledby={`bj-tab-${activeTab}`}
      >
        {activeTab === "bookmarks" && <BookmarksTab />}
        {activeTab === "journal" && <JournalTab />}
        {activeTab === "calendar" && <CalendarTab />}
      </div>
    </div>
  );
}
