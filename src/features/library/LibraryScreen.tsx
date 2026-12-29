// SPDX-License-Identifier: GPL-3.0-or-later

import { save } from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { AnalysisProfile } from "../../lib/generated/AnalysisProfile";
import type { ExportMode } from "../../lib/generated/ExportMode";
import type { GameFilter } from "../../lib/generated/GameFilter";
import type { GameListItem } from "../../lib/generated/GameListItem";
import type { GamePage } from "../../lib/generated/GamePage";
import type { GameQuery } from "../../lib/generated/GameQuery";
import type { GameSortColumn } from "../../lib/generated/GameSortColumn";
import type { SortDirection } from "../../lib/generated/SortDirection";
import {
  type AppError,
  analysisEnqueueBatch,
  isTauriRuntimeAvailable,
  libraryExportJson,
  libraryPermanentDelete,
  libraryPurgeExpired,
  libraryQueryGames,
  libraryRestore,
  librarySoftDelete,
  normalizeAppError,
  pgnExportCollection,
} from "../../lib/ipc";

export interface LibraryNavigateTarget {
  screen: string;
  gameId?: number;
  ply?: number;
  fen?: string;
}

export interface LibraryScreenProps {
  onNavigate?: (target: LibraryNavigateTarget) => void;
}

type LibraryTab = "active" | "recycle";

type ConfirmModalState =
  | { kind: "soft_delete"; ids: number[] }
  | { kind: "permanent_delete"; ids: number[] }
  | { kind: "purge_expired" }
  | null;

interface FilterDraft {
  search: string;
  dateFrom: string;
  dateTo: string;
  opening: string;
  eco: string;
  result: string;
  color: string;
  platform: string;
  timeControl: string;
  hasBlunders: "" | "true" | "false";
  analysisStatus: string;
  tag: string;
  primaryOnly: boolean;
}

const EMPTY_FILTERS: FilterDraft = {
  search: "",
  dateFrom: "",
  dateTo: "",
  opening: "",
  eco: "",
  result: "",
  color: "",
  platform: "",
  timeControl: "",
  hasBlunders: "",
  analysisStatus: "",
  tag: "",
  primaryOnly: true,
};

function dispatchNavigate(
  target: LibraryNavigateTarget,
  onNavigate?: (target: LibraryNavigateTarget) => void,
) {
  if (onNavigate) {
    onNavigate(target);
    return;
  }
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", { detail: target }),
  );
}

function buildGameFilter(draft: FilterDraft, tab: LibraryTab): GameFilter {
  return {
    search: draft.search.trim() || null,
    date_from: draft.dateFrom.trim() || null,
    date_to: draft.dateTo.trim() || null,
    opening: draft.opening.trim() || null,
    eco: draft.eco.trim() || null,
    result: draft.result || null,
    color: draft.color || null,
    platform: draft.platform.trim() || null,
    time_control: draft.timeControl.trim() || null,
    has_blunders:
      draft.hasBlunders === "" ? null : draft.hasBlunders === "true",
    analysis_status: draft.analysisStatus || null,
    tag: draft.tag.trim() || null,
    include_deleted: false,
    deleted_only: tab === "recycle",
    primary_only: tab === "active" ? draft.primaryOnly : false,
  };
}

function hasActiveFilterCriteria(draft: FilterDraft): boolean {
  return Boolean(
    draft.search.trim() ||
      draft.dateFrom.trim() ||
      draft.dateTo.trim() ||
      draft.opening.trim() ||
      draft.eco.trim() ||
      draft.result ||
      draft.color ||
      draft.platform.trim() ||
      draft.timeControl.trim() ||
      draft.hasBlunders !== "" ||
      draft.analysisStatus ||
      draft.tag.trim() ||
      !draft.primaryOnly,
  );
}

function formatAccuracy(value: number | null): string {
  if (value === null || !Number.isFinite(value)) {
    return "—";
  }
  return `${value.toFixed(1)}%`;
}

function formatOpeningLabel(
  eco: string | null | undefined,
  openingName: string | null | undefined,
): string {
  const cleanEco = eco?.trim() || "";
  const cleanName = openingName?.trim() || "";
  if (cleanEco && cleanName) {
    return `${cleanEco} ${cleanName}`;
  }
  return cleanEco || cleanName || "—";
}

function formatGameAccuracyCell(game: GameListItem): {
  label: string;
  title?: string;
} {
  if (game.owner_accuracy !== null && Number.isFinite(game.owner_accuracy)) {
    return { label: `${game.owner_accuracy.toFixed(1)}%` };
  }
  if (
    game.analysis_status === "complete" &&
    game.white_accuracy !== null &&
    Number.isFinite(game.white_accuracy) &&
    game.black_accuracy !== null &&
    Number.isFinite(game.black_accuracy)
  ) {
    return {
      label: `W ${game.white_accuracy.toFixed(1)}% / B ${game.black_accuracy.toFixed(1)}%`,
      title:
        "Add your Chess.com or Lichess username in Settings to highlight your own accuracy.",
    };
  }
  return { label: formatAccuracy(game.owner_accuracy) };
}

function daysUntilPurge(deletedAt: string | null): string {
  if (!deletedAt) {
    return "—";
  }
  const parsedMs = Date.parse(deletedAt);
  if (Number.isNaN(parsedMs)) {
    return "—";
  }
  const elapsedDays = Math.floor((Date.now() - parsedMs) / 86_400_000);
  const remaining = Math.max(0, 30 - elapsedDays);
  return `${remaining}d left`;
}

function profileFromKey(key: "quick" | "deep" | "maximum"): AnalysisProfile {
  return { profile: key };
}

function downloadBlobFallback(content: string, fileName: string, mime: string) {
  const blob = new Blob([content], { type: mime });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = fileName;
  document.body.appendChild(link);
  link.click();
  document.body.removeChild(link);
  URL.revokeObjectURL(url);
}

const controlStyle = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "5px 9px",
  color: "var(--text-primary)",
};

const COLUMNS: readonly {
  key: GameSortColumn;
  label: string;
  align?: "left" | "right";
  recycleOnly?: boolean;
}[] = [
  { key: "played_date", label: "Date" },
  { key: "white", label: "White" },
  { key: "black", label: "Black" },
  { key: "result", label: "Result" },
  { key: "opening_name", label: "Opening" },
  { key: "time_control", label: "TC" },
  { key: "platform", label: "Platform" },
  { key: "ply_count", label: "Plies", align: "right" },
  { key: "analysis_status", label: "Status" },
  { key: "accuracy", label: "Accuracy", align: "right" },
  { key: "blunder_count", label: "Blunders", align: "right" },
  { key: "deleted_at", label: "Deleted", recycleOnly: true },
];

export function LibraryScreen({ onNavigate }: LibraryScreenProps = {}) {
  const idPrefix = useId();
  const [tab, setTab] = useState<LibraryTab>("active");
  const [filterDraft, setFilterDraft] = useState<FilterDraft>(EMPTY_FILTERS);
  const [appliedFilters, setAppliedFilters] =
    useState<FilterDraft>(EMPTY_FILTERS);
  const [filtersOpen, setFiltersOpen] = useState(false);

  const [sortBy, setSortBy] = useState<GameSortColumn>("played_date");
  const [sortDir, setSortDir] = useState<SortDirection>("desc");
  const [page, setPage] = useState(1);
  const [pageSize, setPageSize] = useState(50);

  const [pageData, setPageData] = useState<GamePage | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<AppError | null>(null);

  const [selectedIds, setSelectedIds] = useState<number[]>([]);
  const [analysisProfile, setAnalysisProfile] = useState<
    "quick" | "deep" | "maximum"
  >("deep");
  const [exportMode, setExportMode] = useState<ExportMode>("original");
  const [jsonIncludeDeleted, setJsonIncludeDeleted] = useState(true);
  const [jsonIncludeEvals, setJsonIncludeEvals] = useState(false);

  const [actionBusy, setActionBusy] = useState(false);
  const [notice, setNotice] = useState<{
    kind: "info" | "partial" | "error";
    text: string;
  } | null>(null);

  const [confirmModal, setConfirmModal] = useState<ConfirmModalState>(null);
  const [deletePuzzles, setDeletePuzzles] = useState(false);

  const mountedRef = useRef(true);
  const reqIdRef = useRef(0);

  const fetchGames = useCallback(async () => {
    const reqId = ++reqIdRef.current;
    setLoading(true);
    setError(null);

    const query: GameQuery = {
      filter: buildGameFilter(appliedFilters, tab),
      sort_by: sortBy,
      sort_dir: sortDir,
      page,
      page_size: pageSize,
    };

    const res = await libraryQueryGames(query);
    if (!mountedRef.current || reqId !== reqIdRef.current) {
      return;
    }

    if (res.ok) {
      setPageData(res.data);
      setError(null);
    } else {
      setPageData(null);
      setError(res.error);
    }
    setLoading(false);
  }, [appliedFilters, page, pageSize, sortBy, sortDir, tab]);

  useEffect(() => {
    mountedRef.current = true;
    void fetchGames();
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void fetchGames();
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      mountedRef.current = false;
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [fetchGames]);

  const navigate = useCallback(
    (target: LibraryNavigateTarget) => {
      dispatchNavigate(target, onNavigate);
    },
    [onNavigate],
  );

  const switchTab = (nextTab: LibraryTab) => {
    setTab(nextTab);
    setSelectedIds([]);
    setPage(1);
    setConfirmModal(null);
    setNotice(null);
    if (nextTab === "recycle" && sortBy === "played_date") {
      setSortBy("deleted_at");
      setSortDir("desc");
    } else if (nextTab === "active" && sortBy === "deleted_at") {
      setSortBy("played_date");
      setSortDir("desc");
    }
  };

  const handleApplyFilters = (event: React.FormEvent) => {
    event.preventDefault();
    setAppliedFilters({ ...filterDraft });
    setPage(1);
    setSelectedIds([]);
  };

  const handleResetFilters = () => {
    setFilterDraft(EMPTY_FILTERS);
    setAppliedFilters(EMPTY_FILTERS);
    setPage(1);
    setSelectedIds([]);
  };

  const handleToggleSort = (column: GameSortColumn) => {
    if (sortBy === column) {
      setSortDir((prev) => (prev === "asc" ? "desc" : "asc"));
    } else {
      setSortBy(column);
      setSortDir(
        column === "white" ||
          column === "black" ||
          column === "opening_name" ||
          column === "platform"
          ? "asc"
          : "desc",
      );
    }
    setPage(1);
  };

  const items = pageData?.items ?? [];
  const allVisibleSelected =
    items.length > 0 && items.every((row) => selectedIds.includes(row.id));

  const toggleSelectAll = () => {
    if (allVisibleSelected) {
      const visibleSet = new Set(items.map((r) => r.id));
      setSelectedIds((prev) => prev.filter((id) => !visibleSet.has(id)));
    } else {
      setSelectedIds((prev) => {
        const merged = new Set(prev);
        for (const r of items) {
          merged.add(r.id);
        }
        return Array.from(merged);
      });
    }
  };

  const toggleSelectRow = (id: number) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((x) => x !== id) : [...prev, id],
    );
  };

  const handleBatchAnalyse = async () => {
    if (selectedIds.length === 0) {
      return;
    }
    setActionBusy(true);
    setNotice(null);
    const res = await analysisEnqueueBatch(
      selectedIds,
      profileFromKey(analysisProfile),
    );
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(false);
    if (!res.ok) {
      setNotice({
        kind: "error",
        text: `${res.error.code}: ${res.error.message}`,
      });
      return;
    }
    const { enqueued, skipped_active, failed } = res.data;
    if (failed.length > 0) {
      setNotice({
        kind: "partial",
        text: `Enqueued ${enqueued.length}, skipped ${skipped_active.length} already active, failed ${failed.length}.`,
      });
    } else {
      setNotice({
        kind: "info",
        text: `Enqueued ${enqueued.length} game(s) with ${analysisProfile} profile (${skipped_active.length} already queued/running).`,
      });
    }
    setSelectedIds([]);
    void fetchGames();
  };

  const handleRestoreSelected = async (ids: number[]) => {
    if (ids.length === 0) {
      return;
    }
    setActionBusy(true);
    setNotice(null);
    const res = await libraryRestore(ids);
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(false);
    if (!res.ok) {
      setNotice({
        kind: "error",
        text: `${res.error.code}: ${res.error.message}`,
      });
      return;
    }
    setNotice({
      kind: "info",
      text: `Restored ${res.data.games_affected} game(s) and reactivated ${res.data.puzzles_affected} linked puzzle(s).`,
    });
    setSelectedIds([]);
    void fetchGames();
  };

  const handleConfirmAction = async () => {
    if (!confirmModal) {
      return;
    }
    setActionBusy(true);
    setNotice(null);

    if (confirmModal.kind === "soft_delete") {
      const res = await librarySoftDelete(confirmModal.ids);
      if (!mountedRef.current) {
        return;
      }
      setActionBusy(false);
      setConfirmModal(null);
      if (!res.ok) {
        setNotice({
          kind: "error",
          text: `${res.error.code}: ${res.error.message}`,
        });
        return;
      }
      setNotice({
        kind: "info",
        text: `Moved ${res.data.games_affected} game(s) to the Recycle Bin (${res.data.puzzles_affected} puzzle(s) suspended for 30 days).`,
      });
      setSelectedIds([]);
      void fetchGames();
      return;
    }

    if (confirmModal.kind === "permanent_delete") {
      const res = await libraryPermanentDelete(confirmModal.ids, deletePuzzles);
      if (!mountedRef.current) {
        return;
      }
      setActionBusy(false);
      setConfirmModal(null);
      setDeletePuzzles(false);
      if (!res.ok) {
        setNotice({
          kind: "error",
          text: `${res.error.code}: ${res.error.message}`,
        });
        return;
      }
      setNotice({
        kind: "info",
        text: `Permanently deleted ${res.data.games_affected} game(s) (${res.data.puzzles_affected} puzzle(s) ${deletePuzzles ? "removed" : "unlinked"}).${res.data.snapshot_manifest ? ` Snapshot saved: ${res.data.snapshot_manifest.file_name}.` : ""}`,
      });
      setSelectedIds([]);
      void fetchGames();
      return;
    }

    // purge_expired
    const res = await libraryPurgeExpired(deletePuzzles);
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(false);
    setConfirmModal(null);
    setDeletePuzzles(false);
    if (!res.ok) {
      setNotice({
        kind: "error",
        text: `${res.error.code}: ${res.error.message}`,
      });
      return;
    }
    setNotice({
      kind: "info",
      text: `Purged ${res.data.games_affected} expired game(s) older than 30 days (${res.data.puzzles_affected} puzzle(s) affected).`,
    });
    setSelectedIds([]);
    void fetchGames();
  };

  const handleExportPgn = async () => {
    setNotice(null);
    let outputPath: string | null = null;
    if (isTauriRuntimeAvailable()) {
      try {
        const picked = await save({
          title: "Export PGN collection",
          defaultPath: `chesslab-export-${exportMode}.pgn`,
          filters: [{ name: "PGN", extensions: ["pgn"] }],
        });
        if (!picked) {
          return;
        }
        outputPath = picked;
      } catch (err) {
        const safe = normalizeAppError(err, "Unable to open save dialog.");
        setNotice({ kind: "error", text: `${safe.code}: ${safe.message}` });
        return;
      }
    }

    setActionBusy(true);
    const res = await pgnExportCollection({
      gameIds: selectedIds.length > 0 ? selectedIds : null,
      mode: exportMode,
      includeDeleted: false,
      outputPath,
    });
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(false);
    if (!res.ok) {
      setNotice({
        kind: "error",
        text: `${res.error.code}: ${res.error.message}`,
      });
      return;
    }

    if (!res.data.written_path && res.data.pgn) {
      downloadBlobFallback(
        res.data.pgn,
        `chesslab-export-${exportMode}.pgn`,
        "application/x-chess-pgn",
      );
    }

    setNotice({
      kind: "info",
      text: `Exported ${res.data.game_count} game(s) (${exportMode})${res.data.written_path ? ` to ${res.data.written_path}` : ""}.`,
    });
  };

  const handleExportJson = async () => {
    setNotice(null);
    let outputPath: string | null = null;
    if (isTauriRuntimeAvailable()) {
      try {
        const picked = await save({
          title: "Export library as JSON",
          defaultPath: "chesslab-library-export.json",
          filters: [{ name: "JSON", extensions: ["json"] }],
        });
        if (!picked) {
          return;
        }
        outputPath = picked;
      } catch (err) {
        const safe = normalizeAppError(err, "Unable to open save dialog.");
        setNotice({ kind: "error", text: `${safe.code}: ${safe.message}` });
        return;
      }
    }

    setActionBusy(true);
    const res = await libraryExportJson({
      outputPath,
      includeDeleted: jsonIncludeDeleted,
      includeEngineEvals: jsonIncludeEvals,
    });
    if (!mountedRef.current) {
      return;
    }
    setActionBusy(false);
    if (!res.ok) {
      setNotice({
        kind: "error",
        text: `${res.error.code}: ${res.error.message}`,
      });
      return;
    }

    if (!res.data.written_path && res.data.json_preview) {
      downloadBlobFallback(
        res.data.json_preview,
        "chesslab-library-export.json",
        "application/json",
      );
    }

    setNotice({
      kind: "info",
      text: `Exported JSON schema v${res.data.export_schema_version} (${res.data.byte_length.toLocaleString()} bytes)${res.data.written_path ? ` to ${res.data.written_path}` : ""}.`,
    });
  };

  const total = pageData?.total ?? 0;
  const totalPages = Math.max(1, Math.ceil(total / pageSize));
  const startRow = total === 0 ? 0 : (page - 1) * pageSize + 1;
  const endRow = Math.min(total, page * pageSize);

  const visibleColumns = COLUMNS.filter((col) =>
    tab === "recycle" ? true : !col.recycleOnly,
  );

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Library</h1>
          <p className="screen-subtitle">
            Search, filter, sort, enqueue batch analysis, export PGN/JSON, and
            manage the 30-day Recycle Bin.
          </p>
        </div>
        <button
          type="button"
          className="btn btn-primary"
          onClick={() => navigate({ screen: "import" })}
        >
          Import games
        </button>
      </header>

      <div
        role="tablist"
        aria-label="Library view"
        className="licence-tabs"
        style={{ marginBottom: 0 }}
      >
        <button
          type="button"
          role="tab"
          aria-selected={tab === "active"}
          className="licence-tab"
          onClick={() => switchTab("active")}
        >
          Active Library
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={tab === "recycle"}
          className="licence-tab"
          onClick={() => switchTab("recycle")}
        >
          Recycle Bin (30-day)
        </button>
      </div>

      {/* Search & Filters */}
      <form
        className="card"
        onSubmit={handleApplyFilters}
        aria-label="Library search and filters"
        style={{
          display: "flex",
          flexDirection: "column",
          gap: "12px",
          padding: "14px 18px",
        }}
      >
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "10px",
            alignItems: "center",
          }}
        >
          <label
            htmlFor={`${idPrefix}-search`}
            style={{
              position: "absolute",
              width: "1px",
              height: "1px",
              overflow: "hidden",
              clip: "rect(0, 0, 0, 0)",
            }}
          >
            Search players, opening, ECO, or notes
          </label>
          <input
            id={`${idPrefix}-search`}
            type="search"
            placeholder="Search player, opening, ECO, or notes..."
            value={filterDraft.search}
            onChange={(e) =>
              setFilterDraft((prev) => ({ ...prev, search: e.target.value }))
            }
            style={{ ...controlStyle, flex: "1 1 260px", minWidth: "220px" }}
          />
          <button
            type="button"
            className="btn btn-compact"
            aria-expanded={filtersOpen}
            onClick={() => setFiltersOpen((prev) => !prev)}
          >
            {filtersOpen ? "Hide filters" : "More filters"}
          </button>
          <button type="submit" className="btn btn-compact btn-primary">
            Apply
          </button>
          <button
            type="button"
            className="btn btn-compact"
            onClick={handleResetFilters}
            disabled={
              !hasActiveFilterCriteria(filterDraft) &&
              !hasActiveFilterCriteria(appliedFilters)
            }
          >
            Reset
          </button>
        </div>

        {filtersOpen && (
          <div
            style={{
              display: "grid",
              gridTemplateColumns: "repeat(auto-fit, minmax(155px, 1fr))",
              gap: "10px",
              paddingTop: "10px",
              borderTop: "1px solid var(--border-subtle)",
            }}
          >
            <FilterField id={`${idPrefix}-date-from`} label="Date from">
              <input
                id={`${idPrefix}-date-from`}
                type="date"
                value={filterDraft.dateFrom}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, dateFrom: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-date-to`} label="Date to">
              <input
                id={`${idPrefix}-date-to`}
                type="date"
                value={filterDraft.dateTo}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, dateTo: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-eco`} label="ECO">
              <input
                id={`${idPrefix}-eco`}
                type="text"
                placeholder="e.g. C60 or B"
                value={filterDraft.eco}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, eco: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-opening`} label="Opening">
              <input
                id={`${idPrefix}-opening`}
                type="text"
                placeholder="e.g. Sicilian"
                value={filterDraft.opening}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, opening: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-result`} label="Result">
              <select
                id={`${idPrefix}-result`}
                value={filterDraft.result}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, result: e.target.value }))
                }
                style={controlStyle}
              >
                <option value="">Any</option>
                <option value="1-0">1-0</option>
                <option value="0-1">0-1</option>
                <option value="1/2-1/2">1/2-1/2</option>
                <option value="*">*</option>
              </select>
            </FilterField>

            <FilterField id={`${idPrefix}-color`} label="My color">
              <select
                id={`${idPrefix}-color`}
                value={filterDraft.color}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, color: e.target.value }))
                }
                style={controlStyle}
              >
                <option value="">Any</option>
                <option value="white">White</option>
                <option value="black">Black</option>
                <option value="unknown">Unknown</option>
              </select>
            </FilterField>

            <FilterField id={`${idPrefix}-platform`} label="Platform">
              <input
                id={`${idPrefix}-platform`}
                type="text"
                placeholder="e.g. chess.com"
                value={filterDraft.platform}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, platform: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-tc`} label="Time control">
              <input
                id={`${idPrefix}-tc`}
                type="text"
                placeholder="e.g. 600+0"
                value={filterDraft.timeControl}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, timeControl: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            <FilterField id={`${idPrefix}-blunders`} label="Has blunders">
              <select
                id={`${idPrefix}-blunders`}
                value={filterDraft.hasBlunders}
                onChange={(e) =>
                  setFilterDraft((p) => ({
                    ...p,
                    hasBlunders: e.target.value as "" | "true" | "false",
                  }))
                }
                style={controlStyle}
              >
                <option value="">Any</option>
                <option value="true">Has blunders</option>
                <option value="false">No blunders</option>
              </select>
            </FilterField>

            <FilterField id={`${idPrefix}-status`} label="Analysis status">
              <select
                id={`${idPrefix}-status`}
                value={filterDraft.analysisStatus}
                onChange={(e) =>
                  setFilterDraft((p) => ({
                    ...p,
                    analysisStatus: e.target.value,
                  }))
                }
                style={controlStyle}
              >
                <option value="">Any</option>
                <option value="none">None</option>
                <option value="queued">Queued</option>
                <option value="partial">Partial</option>
                <option value="complete">Complete</option>
                <option value="failed">Failed</option>
              </select>
            </FilterField>

            <FilterField id={`${idPrefix}-tag`} label="Tag">
              <input
                id={`${idPrefix}-tag`}
                type="text"
                placeholder="name or name=value"
                value={filterDraft.tag}
                onChange={(e) =>
                  setFilterDraft((p) => ({ ...p, tag: e.target.value }))
                }
                style={controlStyle}
              />
            </FilterField>

            {tab === "active" && (
              <label
                style={{
                  display: "flex",
                  alignItems: "center",
                  gap: "6px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                  alignSelf: "end",
                  paddingBottom: "6px",
                }}
              >
                <input
                  type="checkbox"
                  checked={filterDraft.primaryOnly}
                  onChange={(e) =>
                    setFilterDraft((p) => ({
                      ...p,
                      primaryOnly: e.target.checked,
                    }))
                  }
                />
                Primary versions only
              </label>
            )}
          </div>
        )}
      </form>

      {/* Bulk Actions & Exports */}
      <section
        className="card"
        aria-label="Bulk actions and exports"
        style={{
          padding: "12px 16px",
          display: "flex",
          flexWrap: "wrap",
          gap: "10px",
          alignItems: "center",
          justifyContent: "space-between",
        }}
      >
        <div
          style={{
            display: "flex",
            flexWrap: "wrap",
            gap: "8px",
            alignItems: "center",
          }}
        >
          <span
            className="mono"
            style={{ fontSize: "12px", color: "var(--text-secondary)" }}
          >
            {selectedIds.length} selected
          </span>
          {selectedIds.length > 0 && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setSelectedIds([])}
            >
              Clear
            </button>
          )}

          {tab === "active" ? (
            <>
              <select
                aria-label="Batch analysis profile"
                value={analysisProfile}
                onChange={(e) =>
                  setAnalysisProfile(
                    e.target.value as "quick" | "deep" | "maximum",
                  )
                }
                style={controlStyle}
              >
                <option value="quick">Quick (300k nodes)</option>
                <option value="deep">Deep (2M nodes)</option>
                <option value="maximum">Maximum (12M nodes)</option>
              </select>
              <button
                type="button"
                className="btn btn-compact btn-primary"
                disabled={actionBusy || selectedIds.length === 0}
                onClick={() => void handleBatchAnalyse()}
              >
                Analyse selected
              </button>
              <button
                type="button"
                className="btn btn-compact"
                disabled={actionBusy || selectedIds.length === 0}
                style={{
                  borderColor: "var(--status-error-border)",
                  color: "var(--status-error)",
                }}
                onClick={() =>
                  setConfirmModal({
                    kind: "soft_delete",
                    ids: [...selectedIds],
                  })
                }
              >
                Move to Recycle Bin
              </button>
            </>
          ) : (
            <>
              <button
                type="button"
                className="btn btn-compact btn-primary"
                disabled={actionBusy || selectedIds.length === 0}
                onClick={() => void handleRestoreSelected(selectedIds)}
              >
                Restore selected
              </button>
              <button
                type="button"
                className="btn btn-compact"
                disabled={actionBusy || selectedIds.length === 0}
                style={{
                  borderColor: "var(--status-error-border)",
                  color: "var(--status-error)",
                }}
                onClick={() => {
                  setDeletePuzzles(false);
                  setConfirmModal({
                    kind: "permanent_delete",
                    ids: [...selectedIds],
                  });
                }}
              >
                Delete permanently
              </button>
              <button
                type="button"
                className="btn btn-compact"
                disabled={actionBusy}
                onClick={() => {
                  setDeletePuzzles(false);
                  setConfirmModal({ kind: "purge_expired" });
                }}
              >
                Purge expired (&gt;30d)
              </button>
            </>
          )}
        </div>

        {tab === "active" && (
          <div
            style={{
              display: "flex",
              flexWrap: "wrap",
              gap: "8px",
              alignItems: "center",
            }}
          >
            <select
              aria-label="PGN export mode"
              value={exportMode}
              onChange={(e) => setExportMode(e.target.value as ExportMode)}
              style={controlStyle}
            >
              <option value="original">Original PGN</option>
              <option value="normalized">Normalized PGN</option>
              <option value="annotated">Annotated PGN</option>
            </select>
            <button
              type="button"
              className="btn btn-compact"
              disabled={actionBusy}
              onClick={() => void handleExportPgn()}
            >
              {selectedIds.length > 0
                ? "Export selected PGN"
                : "Export all PGN"}
            </button>
            <label
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: "4px",
                fontSize: "11px",
                color: "var(--text-muted)",
              }}
              title="Include recycled games in JSON export"
            >
              <input
                type="checkbox"
                checked={jsonIncludeDeleted}
                onChange={(e) => setJsonIncludeDeleted(e.target.checked)}
              />
              Deleted
            </label>
            <label
              style={{
                display: "inline-flex",
                alignItems: "center",
                gap: "4px",
                fontSize: "11px",
                color: "var(--text-muted)",
              }}
              title="Include raw engine evaluations cache in JSON export"
            >
              <input
                type="checkbox"
                checked={jsonIncludeEvals}
                onChange={(e) => setJsonIncludeEvals(e.target.checked)}
              />
              Evals
            </label>
            <button
              type="button"
              className="btn btn-compact"
              disabled={actionBusy}
              onClick={() => void handleExportJson()}
            >
              Export JSON
            </button>
          </div>
        )}
      </section>

      {notice && (
        <div
          className={`state-panel ${
            notice.kind === "error"
              ? "state-panel--error"
              : notice.kind === "partial"
                ? "state-panel--partial"
                : ""
          }`}
          role={notice.kind === "error" ? "alert" : "status"}
          style={{ padding: "12px 16px" }}
        >
          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              alignItems: "center",
              gap: "12px",
            }}
          >
            <span style={{ fontSize: "13px" }}>{notice.text}</span>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setNotice(null)}
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      {confirmModal && (
        <div
          className="state-panel state-panel--error"
          role="alertdialog"
          aria-modal="true"
          aria-label={
            confirmModal.kind === "soft_delete"
              ? "Confirm move to Recycle Bin"
              : confirmModal.kind === "permanent_delete"
                ? "Confirm permanent deletion"
                : "Confirm recycle bin purge"
          }
        >
          <div className="state-header">
            <span className="state-tag">Confirm</span>
            <h2 className="state-title">
              {confirmModal.kind === "soft_delete"
                ? `Move ${confirmModal.ids.length} game(s) to the Recycle Bin?`
                : confirmModal.kind === "permanent_delete"
                  ? `Permanently delete ${confirmModal.ids.length} game(s)?`
                  : "Purge games deleted more than 30 days ago?"}
            </h2>
          </div>

          <p className="state-message" style={{ fontSize: "13px" }}>
            {confirmModal.kind === "soft_delete"
              ? "Recycled games are excluded from all statistics and training, and their puzzles are suspended. You can restore them within 30 days."
              : "This action cannot be undone. An automatic local safety snapshot is taken before permanent deletion."}
          </p>

          {(confirmModal.kind === "permanent_delete" ||
            confirmModal.kind === "purge_expired") && (
            <label
              style={{
                display: "flex",
                alignItems: "center",
                gap: "8px",
                fontSize: "13px",
                color: "var(--text-primary)",
                cursor: "pointer",
              }}
            >
              <input
                type="checkbox"
                checked={deletePuzzles}
                onChange={(e) => setDeletePuzzles(e.target.checked)}
              />
              Also delete puzzles generated from these games (otherwise they are
              kept and unlinked)
            </label>
          )}

          <div className="state-actions">
            <button
              type="button"
              className="btn"
              disabled={actionBusy}
              onClick={() => {
                setConfirmModal(null);
                setDeletePuzzles(false);
              }}
            >
              Cancel
            </button>
            <button
              type="button"
              className="btn"
              disabled={actionBusy}
              style={{
                backgroundColor: "var(--status-error)",
                borderColor: "var(--status-error)",
                color: "#ffffff",
                fontWeight: 600,
              }}
              onClick={() => void handleConfirmAction()}
            >
              {confirmModal.kind === "soft_delete"
                ? "Confirm move to Recycle Bin"
                : confirmModal.kind === "permanent_delete"
                  ? "Confirm permanent delete"
                  : "Confirm purge expired"}
            </button>
          </div>
        </div>
      )}

      {loading && (
        <ScreenStateView
          kind="loading"
          title={
            tab === "recycle" ? "Loading Recycle Bin" : "Loading game library"
          }
          message="Running server-side filter, sort, and pagination query."
        />
      )}

      {!loading && error && (
        <ScreenStateView
          kind="error"
          title="Library unavailable"
          message="Unable to query games from the local SQLite database."
          error={error}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void fetchGames()}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && !error && pageData && items.length === 0 && (
        <ScreenStateView
          kind="empty"
          title={
            tab === "recycle"
              ? "Recycle Bin is empty"
              : hasActiveFilterCriteria(appliedFilters)
                ? "No games match your filters"
                : "Your game library is empty"
          }
          message={
            tab === "recycle"
              ? "Deleted games stay here for 30 days before expiring. No games are currently recycled."
              : hasActiveFilterCriteria(appliedFilters)
                ? "Adjust your search term or clear filters to see more games."
                : "No sample games are seeded into CHESSLAB. Import a PGN file or enter moves manually to start building your library."
          }
          action={
            tab === "active" ? (
              hasActiveFilterCriteria(appliedFilters) ? (
                <button
                  type="button"
                  className="btn"
                  onClick={handleResetFilters}
                >
                  Reset filters
                </button>
              ) : (
                <button
                  type="button"
                  className="btn btn-primary"
                  onClick={() => navigate({ screen: "import" })}
                >
                  Import PGN
                </button>
              )
            ) : undefined
          }
        />
      )}

      {!loading && !error && pageData && items.length > 0 && (
        <section className="card" style={{ padding: 0, overflow: "hidden" }}>
          <div style={{ overflowX: "auto" }}>
            <table
              style={{
                width: "100%",
                borderCollapse: "collapse",
                fontSize: "12px",
              }}
            >
              <thead>
                <tr
                  style={{
                    borderBottom: "1px solid var(--border-strong)",
                    backgroundColor: "var(--bg-surface-elevated)",
                    textAlign: "left",
                    color: "var(--text-muted)",
                  }}
                >
                  <th style={{ padding: "8px 10px", width: "34px" }}>
                    <input
                      type="checkbox"
                      aria-label="Select all games on this page"
                      checked={allVisibleSelected}
                      onChange={toggleSelectAll}
                    />
                  </th>
                  {visibleColumns.map((col) => {
                    const isSorted = sortBy === col.key;
                    return (
                      <th
                        key={col.key}
                        aria-sort={
                          isSorted
                            ? sortDir === "asc"
                              ? "ascending"
                              : "descending"
                            : "none"
                        }
                        style={{
                          padding: "8px 10px",
                          textAlign: col.align ?? "left",
                          whiteSpace: "nowrap",
                        }}
                      >
                        <button
                          type="button"
                          onClick={() => handleToggleSort(col.key)}
                          style={{
                            background: "none",
                            border: "none",
                            padding: 0,
                            cursor: "pointer",
                            color: isSorted
                              ? "var(--accent)"
                              : "var(--text-muted)",
                            fontWeight: 600,
                            display: "inline-flex",
                            alignItems: "center",
                            gap: "4px",
                          }}
                        >
                          <span>{col.label}</span>
                          <span aria-hidden="true">
                            {isSorted ? (sortDir === "asc" ? "▲" : "▼") : "↕"}
                          </span>
                        </button>
                      </th>
                    );
                  })}
                  <th style={{ padding: "8px 10px", textAlign: "right" }}>
                    Action
                  </th>
                </tr>
              </thead>
              <tbody>
                {items.map((game) => (
                  <LibraryRow
                    key={game.id}
                    game={game}
                    tab={tab}
                    selected={selectedIds.includes(game.id)}
                    onToggleSelect={() => toggleSelectRow(game.id)}
                    onOpenReview={() =>
                      navigate({ screen: "review", gameId: game.id })
                    }
                    onRestore={() => void handleRestoreSelected([game.id])}
                  />
                ))}
              </tbody>
            </table>
          </div>

          {/* Pagination */}
          <div
            style={{
              display: "flex",
              alignItems: "center",
              justifyContent: "space-between",
              flexWrap: "wrap",
              gap: "12px",
              padding: "10px 14px",
              borderTop: "1px solid var(--border-subtle)",
              fontSize: "12px",
              color: "var(--text-secondary)",
            }}
          >
            <span className="mono">
              Showing {startRow}–{endRow} of {total}
            </span>
            <div style={{ display: "flex", alignItems: "center", gap: "8px" }}>
              <label
                htmlFor={`${idPrefix}-page-size`}
                style={{ fontSize: "12px", color: "var(--text-muted)" }}
              >
                Rows
              </label>
              <select
                id={`${idPrefix}-page-size`}
                value={pageSize}
                onChange={(e) => {
                  setPageSize(Number(e.target.value));
                  setPage(1);
                }}
                style={controlStyle}
              >
                <option value={25}>25</option>
                <option value={50}>50</option>
                <option value={100}>100</option>
              </select>
              <button
                type="button"
                className="btn btn-compact"
                disabled={page <= 1}
                onClick={() => setPage((p) => Math.max(1, p - 1))}
              >
                Previous
              </button>
              <span className="mono">
                Page {page} / {totalPages}
              </span>
              <button
                type="button"
                className="btn btn-compact"
                disabled={page >= totalPages}
                onClick={() => setPage((p) => Math.min(totalPages, p + 1))}
              >
                Next
              </button>
            </div>
          </div>
        </section>
      )}
    </div>
  );
}

function FilterField({
  id,
  label,
  children,
}: {
  id: string;
  label: string;
  children: React.ReactNode;
}) {
  return (
    <label
      htmlFor={id}
      style={{
        display: "flex",
        flexDirection: "column",
        gap: "4px",
        fontSize: "12px",
        color: "var(--text-secondary)",
      }}
    >
      {label}
      {children}
    </label>
  );
}

function LibraryRow({
  game,
  tab,
  selected,
  onToggleSelect,
  onOpenReview,
  onRestore,
}: {
  game: GameListItem;
  tab: LibraryTab;
  selected: boolean;
  onToggleSelect: () => void;
  onOpenReview: () => void;
  onRestore: () => void;
}) {
  return (
    <tr
      style={{
        borderBottom: "1px solid var(--border-subtle)",
        backgroundColor: selected ? "var(--bg-active)" : undefined,
      }}
    >
      <td style={{ padding: "8px 10px" }}>
        <input
          type="checkbox"
          aria-label={`Select game #${game.id}: ${game.white ?? "?"} vs ${game.black ?? "?"}`}
          checked={selected}
          onChange={onToggleSelect}
        />
      </td>
      <td
        className="mono"
        style={{
          padding: "8px 10px",
          whiteSpace: "nowrap",
          color: "var(--text-secondary)",
        }}
      >
        {game.played_date ?? "—"}
      </td>
      <td style={{ padding: "8px 10px", whiteSpace: "nowrap" }}>
        {game.white ?? "?"}
        {game.white_elo !== null ? (
          <span
            className="mono"
            style={{ color: "var(--text-muted)", marginLeft: "4px" }}
          >
            ({game.white_elo})
          </span>
        ) : null}
      </td>
      <td style={{ padding: "8px 10px", whiteSpace: "nowrap" }}>
        {game.black ?? "?"}
        {game.black_elo !== null ? (
          <span
            className="mono"
            style={{ color: "var(--text-muted)", marginLeft: "4px" }}
          >
            ({game.black_elo})
          </span>
        ) : null}
      </td>
      <td className="mono" style={{ padding: "8px 10px" }}>
        {game.result}
      </td>
      <td
        style={{
          padding: "8px 10px",
          maxWidth: "220px",
          overflow: "hidden",
          textOverflow: "ellipsis",
          whiteSpace: "nowrap",
          color: "var(--text-secondary)",
        }}
        title={formatOpeningLabel(game.eco, game.opening_name)}
      >
        {formatOpeningLabel(game.eco, game.opening_name)}
      </td>
      <td
        className="mono"
        style={{
          padding: "8px 10px",
          color: "var(--text-secondary)",
          whiteSpace: "nowrap",
        }}
      >
        {game.time_control ?? "—"}
      </td>
      <td style={{ padding: "8px 10px", color: "var(--text-secondary)" }}>
        {game.platform ?? "—"}
      </td>
      <td className="mono" style={{ padding: "8px 10px", textAlign: "right" }}>
        {game.ply_count}
      </td>
      <td style={{ padding: "8px 10px" }}>
        <span
          className="state-tag"
          style={{
            fontSize: "10px",
            borderColor:
              game.analysis_status === "partial"
                ? "var(--status-warn-border)"
                : game.analysis_status === "complete"
                  ? "var(--accent-border)"
                  : game.analysis_status === "failed"
                    ? "var(--status-error-border)"
                    : "var(--border-strong)",
            color:
              game.analysis_status === "partial"
                ? "var(--status-warn)"
                : game.analysis_status === "complete"
                  ? "var(--accent)"
                  : game.analysis_status === "failed"
                    ? "var(--status-error)"
                    : "var(--text-secondary)",
          }}
        >
          {game.analysis_status}
        </span>
      </td>
      <td
        className="mono"
        style={{
          padding: "8px 10px",
          textAlign: "right",
          whiteSpace: "nowrap",
        }}
        title={formatGameAccuracyCell(game).title}
      >
        {formatGameAccuracyCell(game).label}
      </td>
      <td className="mono" style={{ padding: "8px 10px", textAlign: "right" }}>
        {game.analysis_status === "complete" ? game.blunder_count : "—"}
      </td>
      {tab === "recycle" && (
        <td
          className="mono"
          style={{
            padding: "8px 10px",
            whiteSpace: "nowrap",
            color: "var(--status-warn)",
          }}
          title={game.deleted_at ?? undefined}
        >
          {daysUntilPurge(game.deleted_at)}
        </td>
      )}
      <td
        style={{
          padding: "8px 10px",
          textAlign: "right",
          whiteSpace: "nowrap",
        }}
      >
        {tab === "recycle" ? (
          <button type="button" className="btn btn-compact" onClick={onRestore}>
            Restore
          </button>
        ) : (
          <button
            type="button"
            className="btn btn-compact"
            onClick={onOpenReview}
          >
            Review
          </button>
        )}
      </td>
    </tr>
  );
}
