// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useId, useMemo, useRef, useState } from "react";
import {
  type AppError,
  type Identity,
  type IpcResult,
  identitiesList,
  normalizeAppError,
} from "../../lib/ipc";

export type FetchPlatform = "chess_com" | "lichess";

export type FetchDateRangePreset = "30d" | "3m" | "1y" | "all";

export type FetchTimeControlFilter =
  "all" | "bullet" | "blitz" | "rapid" | "classical" | "daily";

export type FetchAnalysisDepth = "quick" | "deep";

export interface FetchGamesRequest {
  platform: FetchPlatform;
  username: string;
  since_date: string | null;
  until_date: string | null;
  time_control_filter: FetchTimeControlFilter;
}

export interface FetchedGamePreview {
  id: string;
  platform: FetchPlatform;
  url: string;
  played_date: string | null;
  opponent: string;
  my_color: string;
  result: string;
  time_control: string;
  time_class: string;
  pgn: string;
  already_imported: boolean;
}

export interface FetchGamesResult {
  games: FetchedGamePreview[];
  variants_skipped: number;
  total_found: number;
  warning_message: string | null;
}

export interface FetchProgressInfo {
  stage: string;
  current: number;
  total: number;
  games_found: number;
}

export interface FetchCallbackOptions {
  signal: AbortSignal;
  onProgress: (progress: FetchProgressInfo) => void;
}

export interface FetchImportAction {
  analyse: boolean;
  depth: FetchAnalysisDepth | null;
}

export interface FetchImportSummary {
  importedCount: number;
  queuedCount?: number;
  message?: string;
}

export interface FetchGamesPanelProps {
  onFetch?: (
    request: FetchGamesRequest,
    options: FetchCallbackOptions,
  ) => Promise<IpcResult<FetchGamesResult>>;
  onImportGames?: (
    games: FetchedGamePreview[],
    action: FetchImportAction,
  ) => Promise<IpcResult<FetchImportSummary>>;
  onLoadIdentities?: () => Promise<IpcResult<Identity[]>>;
  /** Optional clock override for deterministic date-range calculation in tests. */
  now?: Date;
}

export const CHESSCOM_FRESHNESS_NOTE =
  "New Chess.com games can take a few hours to appear.";

const LARGE_SELECTION_THRESHOLD = 10;

const DATE_RANGE_OPTIONS: { value: FetchDateRangePreset; label: string }[] = [
  { value: "30d", label: "Last 30 days" },
  { value: "3m", label: "Last 3 months" },
  { value: "1y", label: "Last year" },
  { value: "all", label: "All" },
];

const TIME_CONTROL_OPTIONS: {
  value: FetchTimeControlFilter;
  label: string;
}[] = [
  { value: "all", label: "All" },
  { value: "bullet", label: "Bullet" },
  { value: "blitz", label: "Blitz" },
  { value: "rapid", label: "Rapid" },
  { value: "classical", label: "Classical" },
  { value: "daily", label: "Daily" },
];

const inputStyle = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  color: "var(--text-primary)",
};

function formatIsoDate(date: Date): string {
  const year = date.getUTCFullYear();
  const month = String(date.getUTCMonth() + 1).padStart(2, "0");
  const day = String(date.getUTCDate()).padStart(2, "0");
  return `${year}-${month}-${day}`;
}

export function computeDateBounds(
  preset: FetchDateRangePreset,
  now: Date = new Date(),
): { since_date: string | null; until_date: string | null } {
  if (preset === "all") {
    return { since_date: null, until_date: null };
  }
  const end = new Date(
    Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate()),
  );
  const start = new Date(end.getTime());
  if (preset === "30d") {
    start.setUTCDate(start.getUTCDate() - 30);
  } else if (preset === "3m") {
    start.setUTCMonth(start.getUTCMonth() - 3);
  } else if (preset === "1y") {
    start.setUTCFullYear(start.getUTCFullYear() - 1);
  }
  return {
    since_date: formatIsoDate(start),
    until_date: formatIsoDate(end),
  };
}

function matchIdentityUsername(
  identities: Identity[],
  platform: FetchPlatform,
): string | null {
  const match = identities.find((item) => {
    const p = item.platform.trim().toLowerCase();
    if (platform === "chess_com") {
      return p === "chess.com" || p === "chesscom" || p === "chess_com";
    }
    return p === "lichess" || p === "lichess.org";
  });
  return match?.username ?? null;
}

function toFriendlyFetchError(
  error: AppError,
  platform: FetchPlatform,
): string {
  const label = platform === "chess_com" ? "Chess.com" : "Lichess";
  const lower = error.message.toLowerCase();
  const detailLower = (error.detail ?? "").toLowerCase();

  if (error.code === "NOT_FOUND" || detailLower.includes("404")) {
    return `Could not find that ${label} username. Check the spelling and try again.`;
  }
  if (
    detailLower.includes("429") ||
    lower.includes("rate-limit") ||
    lower.includes("rate limit")
  ) {
    return `${label} is temporarily rate-limiting requests. Please wait about a minute and try again.`;
  }
  if (
    lower.includes("offline") ||
    lower.includes("could not reach") ||
    lower.includes("timed out")
  ) {
    return `You appear to be offline or ${label} could not be reached. Check your internet connection and try again.`;
  }
  return error.message;
}

function formatColorLabel(color: string): string {
  const lower = color.toLowerCase();
  if (lower === "white") {
    return "White";
  }
  if (lower === "black") {
    return "Black";
  }
  return "Unknown";
}

function formatTimeControlLabel(game: FetchedGamePreview): string {
  const cls =
    game.time_class && game.time_class !== "unknown"
      ? game.time_class.charAt(0).toUpperCase() + game.time_class.slice(1)
      : "";
  if (cls && game.time_control) {
    return `${cls} (${game.time_control})`;
  }
  return cls || game.time_control || "—";
}

function isAbortError(err: unknown): boolean {
  if (err instanceof DOMException && err.name === "AbortError") {
    return true;
  }
  return err instanceof Error && err.name === "AbortError";
}

export function FetchGamesPanel({
  onFetch,
  onImportGames,
  onLoadIdentities = identitiesList,
  now,
}: FetchGamesPanelProps) {
  const idPrefix = useId();

  const [platform, setPlatform] = useState<FetchPlatform>("chess_com");
  const [username, setUsername] = useState("");
  const [savedIdentities, setSavedIdentities] = useState<Identity[]>([]);
  const [usernameEdited, setUsernameEdited] = useState(false);

  const [dateRange, setDateRange] = useState<FetchDateRangePreset>("3m");
  const [timeControl, setTimeControl] = useState<FetchTimeControlFilter>("all");

  const [fetching, setFetching] = useState(false);
  const [progress, setProgress] = useState<FetchProgressInfo | null>(null);
  const [errorMessage, setErrorMessage] = useState<string | null>(null);
  const [statusNotice, setStatusNotice] = useState<string | null>(null);

  const [result, setResult] = useState<FetchGamesResult | null>(null);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [analysisDepth, setAnalysisDepth] =
    useState<FetchAnalysisDepth>("deep");
  const [importing, setImporting] = useState(false);

  const abortRef = useRef<AbortController | null>(null);
  const mountedRef = useRef(true);
  const prevLargeSelectionRef = useRef<boolean>(false);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      abortRef.current?.abort();
    };
  }, []);

  // Prefill username from saved identities when available.
  useEffect(() => {
    let cancelled = false;
    const load = async () => {
      try {
        const res = await onLoadIdentities();
        if (cancelled || !mountedRef.current || !res.ok) {
          return;
        }
        setSavedIdentities(res.data);
        const prefill = matchIdentityUsername(res.data, "chess_com");
        if (prefill) {
          setUsername((current) => (current.trim() ? current : prefill));
        }
      } catch {
        // Prefill is optional; keep username input editable if unavailable.
      }
    };
    void load();
    return () => {
      cancelled = true;
    };
  }, [onLoadIdentities]);

  const games = result?.games ?? [];

  const selectableNewGames = useMemo(
    () => games.filter((g) => !g.already_imported),
    [games],
  );

  const selectedGames = useMemo(
    () => games.filter((g) => selectedIds.has(g.id)),
    [games, selectedIds],
  );

  const allNewSelected =
    selectableNewGames.length > 0 &&
    selectableNewGames.every((g) => selectedIds.has(g.id));

  // Automatically default Quick when > 10 selected, Deep when <= 10 selected.
  useEffect(() => {
    const isLarge = selectedIds.size > LARGE_SELECTION_THRESHOLD;
    if (isLarge !== prevLargeSelectionRef.current) {
      prevLargeSelectionRef.current = isLarge;
      setAnalysisDepth(isLarge ? "quick" : "deep");
    }
  }, [selectedIds.size]);

  const handlePlatformChange = (next: FetchPlatform) => {
    setPlatform(next);
    setErrorMessage(null);
    if (!usernameEdited) {
      const nextPrefill = matchIdentityUsername(savedIdentities, next);
      if (nextPrefill) {
        setUsername(nextPrefill);
      } else {
        setUsername("");
      }
    }
  };

  const handleFetch = async () => {
    const trimmedUser = username.trim();
    if (!trimmedUser) {
      setErrorMessage("Enter a username before fetching games.");
      return;
    }
    if (!onFetch) {
      setErrorMessage(
        "Online fetching is not connected in this desktop build yet.",
      );
      return;
    }

    abortRef.current?.abort();
    const controller = new AbortController();
    abortRef.current = controller;

    setFetching(true);
    setErrorMessage(null);
    setStatusNotice(null);
    setProgress({
      stage: "Preparing request...",
      current: 0,
      total: 0,
      games_found: 0,
    });

    const { since_date, until_date } = computeDateBounds(dateRange, now);
    const request: FetchGamesRequest = {
      platform,
      username: trimmedUser,
      since_date,
      until_date,
      time_control_filter: timeControl,
    };

    try {
      const res = await onFetch(request, {
        signal: controller.signal,
        onProgress: (info) => {
          if (mountedRef.current && !controller.signal.aborted) {
            setProgress(info);
          }
        },
      });

      if (!mountedRef.current || controller.signal.aborted) {
        return;
      }

      if (!res.ok) {
        if (res.error.detail === "cancelled_by_user") {
          setStatusNotice("Fetch cancelled.");
        } else {
          setErrorMessage(toFriendlyFetchError(res.error, platform));
        }
        return;
      }

      setResult(res.data);
      const initialSelected = new Set(
        res.data.games.filter((g) => !g.already_imported).map((g) => g.id),
      );
      prevLargeSelectionRef.current =
        initialSelected.size > LARGE_SELECTION_THRESHOLD;
      setAnalysisDepth(
        initialSelected.size > LARGE_SELECTION_THRESHOLD ? "quick" : "deep",
      );
      setSelectedIds(initialSelected);
    } catch (err) {
      if (!mountedRef.current) {
        return;
      }
      if (controller.signal.aborted || isAbortError(err)) {
        setStatusNotice("Fetch cancelled.");
      } else {
        const normalized = normalizeAppError(err, "Could not fetch games.");
        setErrorMessage(toFriendlyFetchError(normalized, platform));
      }
    } finally {
      if (mountedRef.current && abortRef.current === controller) {
        abortRef.current = null;
        setFetching(false);
        setProgress(null);
      }
    }
  };

  const handleCancel = () => {
    abortRef.current?.abort();
    abortRef.current = null;
    setFetching(false);
    setProgress(null);
    setStatusNotice("Fetch cancelled.");
  };

  const toggleGame = (gameId: string) => {
    setSelectedIds((prev) => {
      const next = new Set(prev);
      if (next.has(gameId)) {
        next.delete(gameId);
      } else {
        next.add(gameId);
      }
      return next;
    });
  };

  const handleToggleSelectAll = () => {
    if (allNewSelected) {
      setSelectedIds(new Set());
      return;
    }
    const target = selectableNewGames.length > 0 ? selectableNewGames : games;
    setSelectedIds(new Set(target.map((g) => g.id)));
  };

  const handleImport = async (analyse: boolean) => {
    if (selectedGames.length === 0) {
      return;
    }
    if (!onImportGames) {
      setErrorMessage(
        "Importing fetched games is not connected in this build yet.",
      );
      return;
    }

    setImporting(true);
    setErrorMessage(null);
    setStatusNotice(null);

    try {
      const res = await onImportGames(selectedGames, {
        analyse,
        depth: analyse ? analysisDepth : null,
      });
      if (!mountedRef.current) {
        return;
      }
      if (!res.ok) {
        setErrorMessage(res.error.message);
        return;
      }
      const importedSet = new Set(selectedGames.map((g) => g.id));
      setResult((prev) =>
        prev
          ? {
              ...prev,
              games: prev.games.map((g) =>
                importedSet.has(g.id) ? { ...g, already_imported: true } : g,
              ),
            }
          : prev,
      );
      setSelectedIds(new Set());
      const defaultMsg = analyse
        ? `Imported ${res.data.importedCount} game(s) and queued for ${analysisDepth} analysis.`
        : `Imported ${res.data.importedCount} game(s).`;
      setStatusNotice(res.data.message ?? defaultMsg);
    } catch (err) {
      if (!mountedRef.current) {
        return;
      }
      setErrorMessage(
        normalizeAppError(err, "Failed to import games.").message,
      );
    } finally {
      if (mountedRef.current) {
        setImporting(false);
      }
    }
  };

  const progressPercent =
    progress && progress.total > 0
      ? Math.min(100, Math.round((progress.current / progress.total) * 100))
      : undefined;

  return (
    <section className="card" aria-label="Fetch my games">
      <h2 className="card-title">Fetch my games</h2>
      <p className="card-text" style={{ marginBottom: "14px" }}>
        Download your standard chess games directly from Chess.com or Lichess
        into your local library. No login or API key is required.
      </p>

      <div
        style={{
          display: "grid",
          gridTemplateColumns: "repeat(auto-fit, minmax(170px, 1fr))",
          gap: "12px",
          alignItems: "end",
        }}
      >
        <fieldset
          style={{
            border: 0,
            margin: 0,
            padding: 0,
            display: "flex",
            flexDirection: "column",
            gap: "4px",
          }}
        >
          <legend
            style={{
              fontSize: "12px",
              color: "var(--text-secondary)",
              marginBottom: "4px",
            }}
          >
            Platform
          </legend>
          <div className="btn-group">
            <button
              type="button"
              className={
                platform === "chess_com"
                  ? "btn btn-primary btn-compact"
                  : "btn btn-compact"
              }
              aria-pressed={platform === "chess_com"}
              disabled={fetching}
              onClick={() => handlePlatformChange("chess_com")}
            >
              Chess.com
            </button>
            <button
              type="button"
              className={
                platform === "lichess"
                  ? "btn btn-primary btn-compact"
                  : "btn btn-compact"
              }
              aria-pressed={platform === "lichess"}
              disabled={fetching}
              onClick={() => handlePlatformChange("lichess")}
            >
              Lichess
            </button>
          </div>
        </fieldset>

        <label
          htmlFor={`${idPrefix}-username`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Username
          <input
            id={`${idPrefix}-username`}
            type="text"
            value={username}
            disabled={fetching}
            placeholder={
              platform === "chess_com"
                ? "Chess.com username"
                : "Lichess username"
            }
            onChange={(e) => {
              setUsername(e.target.value);
              setUsernameEdited(true);
            }}
            style={inputStyle}
          />
        </label>

        <label
          htmlFor={`${idPrefix}-date-range`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Date range
          <select
            id={`${idPrefix}-date-range`}
            value={dateRange}
            disabled={fetching}
            onChange={(e) =>
              setDateRange(e.target.value as FetchDateRangePreset)
            }
            style={inputStyle}
          >
            {DATE_RANGE_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </label>

        <label
          htmlFor={`${idPrefix}-time-control`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "12px",
            color: "var(--text-secondary)",
          }}
        >
          Time control
          <select
            id={`${idPrefix}-time-control`}
            value={timeControl}
            disabled={fetching}
            onChange={(e) =>
              setTimeControl(e.target.value as FetchTimeControlFilter)
            }
            style={inputStyle}
          >
            {TIME_CONTROL_OPTIONS.map((opt) => (
              <option key={opt.value} value={opt.value}>
                {opt.label}
              </option>
            ))}
          </select>
        </label>
      </div>

      {platform === "chess_com" && (
        <p
          style={{
            marginTop: "10px",
            marginBottom: 0,
            fontSize: "12px",
            color: "var(--text-muted)",
          }}
        >
          {CHESSCOM_FRESHNESS_NOTE}
        </p>
      )}

      <div
        className="btn-group"
        style={{ marginTop: "14px", alignItems: "center" }}
      >
        <button
          type="button"
          className="btn btn-primary"
          disabled={fetching || importing}
          onClick={() => void handleFetch()}
        >
          {fetching ? "Fetching..." : "Fetch games"}
        </button>
        {fetching && (
          <button type="button" className="btn" onClick={handleCancel}>
            Cancel
          </button>
        )}
      </div>

      {fetching && (
        <div style={{ marginTop: "14px" }} aria-live="polite">
          <div
            style={{
              display: "flex",
              justifyContent: "space-between",
              fontSize: "12px",
              color: "var(--text-secondary)",
              marginBottom: "6px",
            }}
          >
            <span>{progress?.stage ?? "Fetching games..."}</span>
            {progress && progress.games_found > 0 && (
              <span>{progress.games_found} found</span>
            )}
          </div>
          <progress
            aria-label="Fetch progress"
            value={progressPercent}
            max={100}
            style={{ width: "100%", height: "8px" }}
          />
        </div>
      )}

      {errorMessage && (
        <div
          role="alert"
          style={{
            marginTop: "14px",
            padding: "10px 12px",
            borderRadius: "var(--radius-sm)",
            border: "1px solid var(--status-error-border)",
            backgroundColor: "var(--status-error-soft)",
            color: "var(--text-primary)",
            fontSize: "13px",
          }}
        >
          {errorMessage}
        </div>
      )}

      {statusNotice && (
        <div
          role="status"
          style={{
            marginTop: "14px",
            padding: "10px 12px",
            borderRadius: "var(--radius-sm)",
            border: "1px solid var(--accent-border)",
            backgroundColor: "var(--accent-soft)",
            color: "var(--text-primary)",
            fontSize: "13px",
          }}
        >
          {statusNotice}
        </div>
      )}

      {result && (
        <div style={{ marginTop: "16px" }}>
          {result.variants_skipped > 0 && (
            <div
              role="status"
              style={{
                marginBottom: "12px",
                padding: "8px 12px",
                borderRadius: "var(--radius-sm)",
                border: "1px solid var(--status-warn-border)",
                backgroundColor: "var(--status-warn-soft)",
                fontSize: "12px",
                color: "var(--text-primary)",
              }}
            >
              Skipped {result.variants_skipped} non-standard variant{" "}
              {result.variants_skipped === 1 ? "game" : "games"}.
            </div>
          )}

          {result.games.length === 0 ? (
            <p className="card-text" style={{ fontSize: "13px" }}>
              No standard chess games matched this username and filter.
            </p>
          ) : (
            <>
              <div
                style={{
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                  flexWrap: "wrap",
                  gap: "10px",
                  marginBottom: "10px",
                }}
              >
                <label
                  htmlFor={`${idPrefix}-select-all`}
                  style={{
                    display: "inline-flex",
                    alignItems: "center",
                    gap: "8px",
                    fontSize: "13px",
                    cursor: "pointer",
                  }}
                >
                  <input
                    id={`${idPrefix}-select-all`}
                    type="checkbox"
                    checked={allNewSelected}
                    onChange={handleToggleSelectAll}
                  />
                  <span>
                    Select all ({selectedIds.size} of {result.games.length}{" "}
                    selected)
                  </span>
                </label>

                <div className="btn-group" style={{ alignItems: "center" }}>
                  <button
                    type="button"
                    className="btn"
                    disabled={importing || selectedGames.length === 0}
                    onClick={() => void handleImport(false)}
                  >
                    Import selected
                  </button>

                  <label
                    htmlFor={`${idPrefix}-analysis-depth`}
                    style={{
                      position: "absolute",
                      width: "1px",
                      height: "1px",
                      overflow: "hidden",
                      clip: "rect(0, 0, 0, 0)",
                    }}
                  >
                    Analysis depth
                  </label>
                  <select
                    id={`${idPrefix}-analysis-depth`}
                    aria-label="Analysis depth"
                    value={analysisDepth}
                    disabled={importing}
                    onChange={(e) =>
                      setAnalysisDepth(e.target.value as FetchAnalysisDepth)
                    }
                    style={inputStyle}
                  >
                    <option value="quick">Quick</option>
                    <option value="deep">Deep</option>
                  </select>

                  <button
                    type="button"
                    className="btn btn-primary"
                    disabled={importing || selectedGames.length === 0}
                    onClick={() => void handleImport(true)}
                  >
                    Import and analyse
                  </button>
                </div>
              </div>

              <div style={{ overflowX: "auto" }}>
                <table
                  style={{
                    width: "100%",
                    borderCollapse: "collapse",
                    fontSize: "13px",
                  }}
                >
                  <thead>
                    <tr
                      style={{
                        borderBottom: "1px solid var(--border-strong)",
                        textAlign: "left",
                        color: "var(--text-secondary)",
                        fontSize: "12px",
                      }}
                    >
                      <th style={{ padding: "8px 6px", width: "36px" }}>
                        <span
                          style={{
                            position: "absolute",
                            width: "1px",
                            height: "1px",
                            overflow: "hidden",
                            clip: "rect(0, 0, 0, 0)",
                          }}
                        >
                          Select
                        </span>
                      </th>
                      <th style={{ padding: "8px 6px" }}>Date</th>
                      <th style={{ padding: "8px 6px" }}>Opponent</th>
                      <th style={{ padding: "8px 6px" }}>My colour</th>
                      <th style={{ padding: "8px 6px" }}>Result</th>
                      <th style={{ padding: "8px 6px" }}>Time control</th>
                      <th style={{ padding: "8px 6px" }}>Status</th>
                    </tr>
                  </thead>
                  <tbody>
                    {result.games.map((game) => {
                      const checked = selectedIds.has(game.id);
                      return (
                        <tr
                          key={game.id}
                          style={{
                            borderBottom: "1px solid var(--border-subtle)",
                          }}
                        >
                          <td style={{ padding: "8px 6px" }}>
                            <input
                              type="checkbox"
                              aria-label={`Select game vs ${game.opponent}`}
                              checked={checked}
                              onChange={() => toggleGame(game.id)}
                            />
                          </td>
                          <td
                            className="mono"
                            style={{ padding: "8px 6px", whiteSpace: "nowrap" }}
                          >
                            {game.played_date ?? "—"}
                          </td>
                          <td style={{ padding: "8px 6px" }}>
                            {game.opponent}
                          </td>
                          <td style={{ padding: "8px 6px" }}>
                            {formatColorLabel(game.my_color)}
                          </td>
                          <td
                            className="mono"
                            style={{ padding: "8px 6px", whiteSpace: "nowrap" }}
                          >
                            {game.result}
                          </td>
                          <td style={{ padding: "8px 6px" }}>
                            {formatTimeControlLabel(game)}
                          </td>
                          <td style={{ padding: "8px 6px" }}>
                            {game.already_imported ? (
                              <span
                                style={{
                                  display: "inline-block",
                                  padding: "2px 8px",
                                  borderRadius: "999px",
                                  fontSize: "11px",
                                  fontWeight: 600,
                                  border: "1px solid var(--border-strong)",
                                  backgroundColor: "var(--bg-surface-elevated)",
                                  color: "var(--text-secondary)",
                                  whiteSpace: "nowrap",
                                }}
                              >
                                Already imported
                              </span>
                            ) : (
                              <span
                                style={{
                                  fontSize: "12px",
                                  color: "var(--text-muted)",
                                }}
                              >
                                New
                              </span>
                            )}
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </>
          )}
        </div>
      )}
    </section>
  );
}
