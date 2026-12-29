// SPDX-License-Identifier: GPL-3.0-or-later

import { open } from "@tauri-apps/plugin-dialog";
import {
  type DragEvent,
  useCallback,
  useEffect,
  useId,
  useRef,
  useState,
} from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { ContentConflictPolicy } from "../../lib/generated/ContentConflictPolicy";
import type { GameParseFailure } from "../../lib/generated/GameParseFailure";
import type { ImportItemOutcome } from "../../lib/generated/ImportItemOutcome";
import type { ImportLimits } from "../../lib/generated/ImportLimits";
import type { ImportManualMovesResultDto } from "../../lib/generated/ImportManualMovesResultDto";
import type { PossibleDuplicatePolicy } from "../../lib/generated/PossibleDuplicatePolicy";
import type { SoftDeletedPolicy } from "../../lib/generated/SoftDeletedPolicy";
import {
  type AppError,
  explorerValidateFen,
  type ImportBatchDto,
  type ImportBatchReport,
  type ImportOptions,
  importBatchesList,
  importManualMoves,
  importPgnFile,
  importPgnText,
  libraryRestore,
  normalizeAppError,
} from "../../lib/ipc";
import { PositionSetup, STARTING_FEN } from "../board";

export interface ImportNavigateTarget {
  screen: string;
  gameId?: number;
  ply?: number;
  fen?: string;
}

export interface ImportScreenProps {
  onNavigate?: (target: ImportNavigateTarget) => void;
}

const DEFAULT_IMPORT_LIMITS: ImportLimits = {
  max_file_bytes: 100 * 1024 * 1024,
  max_game_bytes: 1024 * 1024,
  max_games_per_batch: 100_000,
  max_variation_depth: 256,
  max_tag_line_bytes: 8_192,
  max_comment_bytes: 65_536,
  max_plies_per_game: 1_000,
};

type ImportTab = "pgn" | "manual";

type LastImportSource =
  | { kind: "text"; text: string; source: string; fileName: string | null }
  | { kind: "file"; filePath: string };

function dispatchNavigate(
  target: ImportNavigateTarget,
  onNavigate?: (target: ImportNavigateTarget) => void,
) {
  if (onNavigate) {
    onNavigate(target);
    return;
  }
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", { detail: target }),
  );
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName.toLowerCase();
  return (
    tag === "input" ||
    tag === "textarea" ||
    tag === "select" ||
    target.isContentEditable
  );
}

function readFileAsText(file: File): Promise<string> {
  if (typeof file.text === "function") {
    return file.text();
  }
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result ?? ""));
    reader.onerror = () =>
      reject(reader.error ?? new Error("Unable to read dropped file."));
    reader.readAsText(file);
  });
}

function summarizeReport(reports: ImportBatchReport[]) {
  return reports.reduce(
    (acc, r) => ({
      found: acc.found + r.found,
      imported: acc.imported + r.imported,
      exactDuplicates: acc.exactDuplicates + r.exact_duplicates,
      restored: acc.restored + r.restored,
      possibleVariants: acc.possibleVariants + r.possible_variants,
      unsupportedVariants: acc.unsupportedVariants + r.unsupported_variants,
      failed: acc.failed + r.failed,
    }),
    {
      found: 0,
      imported: 0,
      exactDuplicates: 0,
      restored: 0,
      possibleVariants: 0,
      unsupportedVariants: 0,
      failed: 0,
    },
  );
}

const inputStyle = {
  backgroundColor: "var(--bg-surface-elevated)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  color: "var(--text-primary)",
};

export function ImportScreen({ onNavigate }: ImportScreenProps = {}) {
  const idPrefix = useId();
  const [activeTab, setActiveTab] = useState<ImportTab>("pgn");

  // PGN import state
  const [pgnText, setPgnText] = useState("");
  const [pasteNotice, setPasteNotice] = useState<string | null>(null);
  const [isDragging, setIsDragging] = useState(false);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<AppError | null>(null);
  const [reports, setReports] = useState<ImportBatchReport[]>([]);
  const [lastSources, setLastSources] = useState<LastImportSource[]>([]);

  // Conflict & duplicate policy defaults
  const [contentConflictPolicy, setContentConflictPolicy] =
    useState<ContentConflictPolicy>("prompt");
  const [possibleDuplicatePolicy, setPossibleDuplicatePolicy] =
    useState<PossibleDuplicatePolicy>("prompt");
  const [softDeletedPolicy, setSoftDeletedPolicy] =
    useState<SoftDeletedPolicy>("prompt");
  const [fallbackUserColor, setFallbackUserColor] = useState<string>("");

  // Raw PGN retry drafts keyed by `${batchId}:${gameNumber}`
  const [retryDrafts, setRetryDrafts] = useState<Record<string, string>>({});
  const [retryingKey, setRetryingKey] = useState<string | null>(null);
  const [resolvingConflict, setResolvingConflict] = useState(false);
  const [resolutionNotice, setResolutionNotice] = useState<string | null>(null);

  // Recent batches history
  const [batches, setBatches] = useState<ImportBatchDto[]>([]);
  const [batchesError, setBatchesError] = useState<AppError | null>(null);

  // Manual input state
  const [manualFen, setManualFen] = useState(STARTING_FEN);
  const [fenServerError, setFenServerError] = useState<string | null>(null);
  const [fenValidationNote, setFenValidationNote] = useState<string | null>(
    null,
  );
  const [manualNotation, setManualNotation] = useState<"san" | "uci">("san");
  const [manualMovesText, setManualMovesText] = useState("");
  const [manualWhite, setManualWhite] = useState("");
  const [manualBlack, setManualBlack] = useState("");
  const [manualResult, setManualResult] = useState("*");
  const [manualDate, setManualDate] = useState("");
  const [manualColor, setManualColor] = useState("");
  const [manualBusy, setManualBusy] = useState(false);
  const [manualError, setManualError] = useState<AppError | null>(null);
  const [manualResultDto, setManualResultDto] =
    useState<ImportManualMovesResultDto | null>(null);

  const mountedRef = useRef(true);

  const loadBatches = useCallback(async () => {
    const res = await importBatchesList();
    if (!mountedRef.current) {
      return;
    }
    if (res.ok) {
      setBatches(res.data);
      setBatchesError(null);
    } else {
      setBatchesError(res.error);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void loadBatches();
    return () => {
      mountedRef.current = false;
    };
  }, [loadBatches]);

  // Global Ctrl+V / Cmd+V paste handler for PGN text when not inside a text control
  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (activeTab !== "pgn" || isEditableElement(event.target)) {
        return;
      }
      const text = event.clipboardData?.getData("text/plain");
      if (text?.trim()) {
        event.preventDefault();
        setPgnText(text);
        setPasteNotice(
          `Pasted ${text.length.toLocaleString()} characters from clipboard. Review and click Import PGN text.`,
        );
      }
    };
    window.addEventListener("paste", onPaste);
    return () => window.removeEventListener("paste", onPaste);
  }, [activeTab]);

  const navigate = useCallback(
    (target: ImportNavigateTarget) => {
      dispatchNavigate(target, onNavigate);
    },
    [onNavigate],
  );

  const buildOptions = useCallback(
    (
      source: string,
      fileName: string | null,
      overrides?: Partial<
        Pick<
          ImportOptions,
          "content_conflict" | "possible_duplicate" | "soft_deleted"
        >
      >,
    ): ImportOptions => ({
      source,
      file_name: fileName,
      limits: DEFAULT_IMPORT_LIMITS,
      content_conflict: overrides?.content_conflict ?? contentConflictPolicy,
      possible_duplicate:
        overrides?.possible_duplicate ?? possibleDuplicatePolicy,
      soft_deleted: overrides?.soft_deleted ?? softDeletedPolicy,
      fallback_user_color: fallbackUserColor || null,
    }),
    [
      contentConflictPolicy,
      fallbackUserColor,
      possibleDuplicatePolicy,
      softDeletedPolicy,
    ],
  );

  const seedRetryDrafts = (incomingReports: ImportBatchReport[]) => {
    setRetryDrafts((prev) => {
      const next = { ...prev };
      for (const report of incomingReports) {
        for (const item of report.items) {
          if (item.status === "failed") {
            const key = `${report.batch_id}:${item.game_number}`;
            if (next[key] === undefined) {
              next[key] = item.failure.original_pgn;
            }
          }
        }
      }
      return next;
    });
  };

  const handleImportPgnText = async () => {
    if (!pgnText.trim()) {
      setError({
        code: "INVALID_INPUT",
        message: "Paste PGN text before importing.",
        detail: null,
        recovery:
          "Paste one or more games into the PGN textarea or drop a file.",
      });
      return;
    }
    setBusy(true);
    setError(null);
    setResolutionNotice(null);
    const opts = buildOptions("paste", null);
    const res = await importPgnText(pgnText, opts);
    if (!mountedRef.current) {
      return;
    }
    setBusy(false);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setReports([res.data]);
    setLastSources([
      { kind: "text", text: pgnText, source: "paste", fileName: null },
    ]);
    seedRetryDrafts([res.data]);
    void loadBatches();
  };

  const handlePickFiles = async () => {
    setError(null);
    setResolutionNotice(null);
    let selected: string | string[] | null = null;
    try {
      selected = await open({
        title: "Select PGN files to import",
        multiple: true,
        filters: [{ name: "PGN files", extensions: ["pgn", "txt"] }],
      });
    } catch (err) {
      setError(
        normalizeAppError(
          err,
          "Unable to open the native file dialog in this environment.",
        ),
      );
      return;
    }

    if (!selected) {
      return;
    }
    const paths = Array.isArray(selected) ? selected : [selected];
    if (paths.length === 0) {
      return;
    }

    setBusy(true);
    const nextReports: ImportBatchReport[] = [];
    const nextSources: LastImportSource[] = [];
    for (const filePath of paths) {
      const opts = buildOptions("file", null);
      const res = await importPgnFile(filePath, opts);
      if (!mountedRef.current) {
        return;
      }
      if (!res.ok) {
        setError(res.error);
        continue;
      }
      nextReports.push(res.data);
      nextSources.push({ kind: "file", filePath });
    }
    setBusy(false);
    if (nextReports.length > 0) {
      setReports(nextReports);
      setLastSources(nextSources);
      seedRetryDrafts(nextReports);
      void loadBatches();
    }
  };

  const handleDrop = async (event: DragEvent<HTMLElement>) => {
    event.preventDefault();
    setIsDragging(false);
    const files = Array.from(event.dataTransfer.files);
    if (files.length === 0) {
      return;
    }
    setBusy(true);
    setError(null);
    setResolutionNotice(null);

    const nextReports: ImportBatchReport[] = [];
    const nextSources: LastImportSource[] = [];
    let lastContent = "";

    for (const file of files) {
      try {
        const text = await readFileAsText(file);
        lastContent = text;
        const opts = buildOptions("drag_drop", file.name);
        const res = await importPgnText(text, opts);
        if (!mountedRef.current) {
          return;
        }
        if (!res.ok) {
          setError(res.error);
          continue;
        }
        nextReports.push(res.data);
        nextSources.push({
          kind: "text",
          text,
          source: "drag_drop",
          fileName: file.name,
        });
      } catch (err) {
        setError(
          normalizeAppError(err, `Failed to read dropped file ${file.name}.`),
        );
      }
    }
    setBusy(false);
    if (lastContent && files.length === 1) {
      setPgnText(lastContent);
    }
    if (nextReports.length > 0) {
      setReports(nextReports);
      setLastSources(nextSources);
      seedRetryDrafts(nextReports);
      void loadBatches();
    }
  };

  const handleReimportWithPolicy = async (
    reportIndex: number,
    overrides: Partial<
      Pick<
        ImportOptions,
        "content_conflict" | "possible_duplicate" | "soft_deleted"
      >
    >,
    label: string,
  ) => {
    const src = lastSources[reportIndex];
    if (!src) {
      return;
    }
    setResolvingConflict(true);
    setError(null);
    setResolutionNotice(null);

    const res =
      src.kind === "file"
        ? await importPgnFile(
            src.filePath,
            buildOptions("file", null, overrides),
          )
        : await importPgnText(
            src.text,
            buildOptions(src.source, src.fileName, overrides),
          );
    if (!mountedRef.current) {
      return;
    }
    setResolvingConflict(false);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setReports((prev) =>
      prev.map((entry, idx) => (idx === reportIndex ? res.data : entry)),
    );
    seedRetryDrafts([res.data]);
    setResolutionNotice(`Applied conflict policy: ${label}.`);
    void loadBatches();
  };

  const handleRestoreSoftDeleted = async (
    reportIndex: number,
    gameNumber: number,
    existingGameId: number,
  ) => {
    setResolvingConflict(true);
    setError(null);
    setResolutionNotice(null);
    const res = await libraryRestore([existingGameId]);
    if (!mountedRef.current) {
      return;
    }
    setResolvingConflict(false);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setReports((prev) =>
      prev.map((report, idx) => {
        if (idx !== reportIndex) {
          return report;
        }
        return {
          ...report,
          restored: report.restored + 1,
          items: report.items.map((item) =>
            item.status === "soft_deleted_needs_restore" &&
            item.game_number === gameNumber
              ? {
                  status: "restored",
                  game_number: gameNumber,
                  game_id: existingGameId,
                }
              : item,
          ),
        };
      }),
    );
    setResolutionNotice(
      `Restored game #${existingGameId} from the Recycle Bin.`,
    );
  };

  const handleRetryFailedGame = async (
    reportIndex: number,
    batchId: number,
    gameNumber: number,
  ) => {
    const key = `${batchId}:${gameNumber}`;
    const draft = retryDrafts[key] ?? "";
    if (!draft.trim()) {
      return;
    }
    setRetryingKey(key);
    setError(null);
    const res = await importPgnText(draft, buildOptions("retry", null));
    if (!mountedRef.current) {
      return;
    }
    setRetryingKey(null);
    if (!res.ok) {
      setError(res.error);
      return;
    }
    setReports((prev) => [
      ...prev.slice(0, reportIndex + 1),
      res.data,
      ...prev.slice(reportIndex + 1),
    ]);
    setLastSources((prev) => [
      ...prev.slice(0, reportIndex + 1),
      { kind: "text", text: draft, source: "retry", fileName: null },
      ...prev.slice(reportIndex + 1),
    ]);
    seedRetryDrafts([res.data]);
    void loadBatches();
  };

  const handleValidateManualFen = async (fen: string) => {
    setManualFen(fen);
    setFenServerError(null);
    setFenValidationNote(null);
    const res = await explorerValidateFen(fen);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setFenServerError(res.error.message);
      return;
    }
    if (!res.data.valid) {
      setFenServerError(res.data.error ?? "Invalid FEN.");
    } else {
      setFenValidationNote("Authoritative Rust check passed: legal FEN.");
    }
  };

  const handleImportManualMoves = async (event: React.FormEvent) => {
    event.preventDefault();
    setManualError(null);
    setManualResultDto(null);
    setFenServerError(null);

    if (!manualMovesText.trim()) {
      setManualError({
        code: "INVALID_INPUT",
        message: "Enter one or more SAN or UCI moves before importing.",
        detail: null,
        recovery: "Type moves like `1. e4 e5 2. Nf3 Nc6` or `e2e4 e7e5`.",
      });
      return;
    }

    setManualBusy(true);
    const res = await importManualMoves({
      start_fen: manualFen.trim() || null,
      moves_text: manualMovesText,
      notation: manualNotation,
      white: manualWhite.trim() || null,
      black: manualBlack.trim() || null,
      result: manualResult,
      played_date: manualDate.trim() || null,
      fallback_user_color: manualColor || null,
    });
    if (!mountedRef.current) {
      return;
    }
    setManualBusy(false);
    if (!res.ok) {
      if (res.error.code === "INVALID_FEN") {
        setFenServerError(res.error.message);
      }
      setManualError(res.error);
      return;
    }
    setManualResultDto(res.data);
    void loadBatches();
  };

  const totals = summarizeReport(reports);
  const firstImportedGameId = reports
    .flatMap((r) => r.items)
    .find(
      (i) =>
        i.status === "imported" || i.status === "imported_separate_version",
    );
  const manualImportedItem = manualResultDto?.import_report.items.find(
    (i) => i.status === "imported" || i.status === "imported_separate_version",
  );

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Import</h1>
          <p className="screen-subtitle">
            Import multi-game PGN files, paste text (including Ctrl+V), enter
            positions and move lists manually, or jump to screenshot capture.
          </p>
        </div>
        <button
          type="button"
          className="btn"
          onClick={() => navigate({ screen: "vision" })}
        >
          Screenshot Import
        </button>
      </header>

      <div
        role="tablist"
        aria-label="Import method"
        className="licence-tabs"
        style={{ marginBottom: 0 }}
      >
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "pgn"}
          className="licence-tab"
          onClick={() => setActiveTab("pgn")}
        >
          PGN Import
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={activeTab === "manual"}
          className="licence-tab"
          onClick={() => setActiveTab("manual")}
        >
          Manual Input
        </button>
      </div>

      {activeTab === "pgn" && (
        <>
          <section className="card" aria-label="PGN import controls">
            <section
              aria-label="PGN file drop zone"
              onDragOver={(e) => {
                e.preventDefault();
                setIsDragging(true);
              }}
              onDragLeave={() => setIsDragging(false)}
              onDrop={(e) => void handleDrop(e)}
              style={{
                border: isDragging
                  ? "2px dashed var(--accent)"
                  : "1px dashed var(--border-strong)",
                backgroundColor: isDragging
                  ? "var(--accent-soft)"
                  : "var(--bg-surface-elevated)",
                borderRadius: "var(--radius-md)",
                padding: "16px",
                marginBottom: "14px",
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                flexWrap: "wrap",
                gap: "12px",
              }}
            >
              <div>
                <strong style={{ fontSize: "14px" }}>
                  Drop .pgn files here or choose files
                </strong>
                <p
                  className="card-text"
                  style={{ fontSize: "12px", marginTop: "4px" }}
                >
                  Supports UTF-8 (with or without BOM) and Windows-1252. Each
                  game imports in its own transaction — one malformed game never
                  aborts the batch. Press{" "}
                  <kbd className="shortcut-pill">Ctrl+V</kbd> anywhere on this
                  tab to paste PGN text.
                </p>
              </div>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn"
                  disabled={busy}
                  onClick={() => void handlePickFiles()}
                >
                  Choose PGN file
                </button>
                <button
                  type="button"
                  className="btn"
                  onClick={() => navigate({ screen: "vision" })}
                >
                  Import screenshot
                </button>
              </div>
            </section>

            {pasteNotice && (
              <div
                className="inline-banner"
                role="status"
                style={{ marginBottom: "12px" }}
              >
                <span>{pasteNotice}</span>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => setPasteNotice(null)}
                >
                  Dismiss
                </button>
              </div>
            )}

            <label
              htmlFor={`${idPrefix}-pgn-text`}
              style={{
                display: "block",
                fontSize: "13px",
                fontWeight: 600,
                marginBottom: "6px",
              }}
            >
              Paste PGN text
            </label>
            <textarea
              id={`${idPrefix}-pgn-text`}
              rows={8}
              value={pgnText}
              onChange={(e) => setPgnText(e.target.value)}
              placeholder={
                '[Event "Casual"]\n[White "Alice"]\n[Black "Bob"]\n[Result "1-0"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 1-0'
              }
              className="mono"
              style={{
                ...inputStyle,
                width: "100%",
                fontSize: "12px",
                resize: "vertical",
                lineHeight: 1.45,
              }}
            />

            <fieldset
              style={{
                border: "1px solid var(--border-subtle)",
                borderRadius: "var(--radius-sm)",
                padding: "12px 14px",
                marginTop: "14px",
                display: "grid",
                gridTemplateColumns: "repeat(auto-fit, minmax(190px, 1fr))",
                gap: "12px",
              }}
            >
              <legend
                style={{
                  fontSize: "12px",
                  fontWeight: 600,
                  color: "var(--text-secondary)",
                  padding: "0 6px",
                }}
              >
                Duplicate &amp; identity options
              </legend>

              <label
                htmlFor={`${idPrefix}-conflict`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Content conflict (same game, different notes/clocks)
                <select
                  id={`${idPrefix}-conflict`}
                  value={contentConflictPolicy}
                  onChange={(e) =>
                    setContentConflictPolicy(
                      e.target.value as ContentConflictPolicy,
                    )
                  }
                  style={inputStyle}
                >
                  <option value="prompt">Ask before deciding</option>
                  <option value="keep_existing">Keep existing</option>
                  <option value="merge_clocks_comments">
                    Merge clocks &amp; comments
                  </option>
                  <option value="separate_version">
                    Import as separate version
                  </option>
                </select>
              </label>

              <label
                htmlFor={`${idPrefix}-possible-dup`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Possible duplicate (same moves only)
                <select
                  id={`${idPrefix}-possible-dup`}
                  value={possibleDuplicatePolicy}
                  onChange={(e) =>
                    setPossibleDuplicatePolicy(
                      e.target.value as PossibleDuplicatePolicy,
                    )
                  }
                  style={inputStyle}
                >
                  <option value="prompt">Ask before deciding</option>
                  <option value="skip">Skip</option>
                  <option value="import_anyway">Import anyway</option>
                </select>
              </label>

              <label
                htmlFor={`${idPrefix}-soft-del`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Matches recycled game
                <select
                  id={`${idPrefix}-soft-del`}
                  value={softDeletedPolicy}
                  onChange={(e) =>
                    setSoftDeletedPolicy(e.target.value as SoftDeletedPolicy)
                  }
                  style={inputStyle}
                >
                  <option value="prompt">Ask to restore</option>
                  <option value="restore">Restore automatically</option>
                  <option value="skip">Skip</option>
                </select>
              </label>

              <label
                htmlFor={`${idPrefix}-fallback-color`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Fallback owner color (if no identity matches)
                <select
                  id={`${idPrefix}-fallback-color`}
                  value={fallbackUserColor}
                  onChange={(e) => setFallbackUserColor(e.target.value)}
                  style={inputStyle}
                >
                  <option value="">Leave unknown</option>
                  <option value="white">White</option>
                  <option value="black">Black</option>
                </select>
              </label>
            </fieldset>

            <div
              className="btn-group"
              style={{ marginTop: "14px", alignItems: "center" }}
            >
              <button
                type="button"
                className="btn btn-primary"
                disabled={busy}
                onClick={() => void handleImportPgnText()}
              >
                {busy ? "Importing..." : "Import PGN text"}
              </button>
              <button
                type="button"
                className="btn"
                disabled={busy || !pgnText}
                onClick={() => {
                  setPgnText("");
                  setPasteNotice(null);
                }}
              >
                Clear text
              </button>
            </div>
          </section>

          {busy && (
            <ScreenStateView
              kind="loading"
              title="Importing games"
              message="Parsing, validating every move strictly with shakmaty, detecting duplicates, and storing transactions locally."
            />
          )}

          {error && (
            <ScreenStateView
              kind="error"
              title="Import failed"
              message="CHESSLAB could not complete the import request."
              error={error}
            />
          )}

          {resolutionNotice && (
            <div className="inline-banner" role="status">
              <span>{resolutionNotice}</span>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => setResolutionNotice(null)}
              >
                Dismiss
              </button>
            </div>
          )}

          {reports.length > 0 && (
            <section
              className="card"
              aria-label="Import summary"
              style={{ display: "flex", flexDirection: "column", gap: "14px" }}
            >
              <div
                style={{
                  display: "flex",
                  justifyContent: "space-between",
                  alignItems: "center",
                  flexWrap: "wrap",
                  gap: "10px",
                }}
              >
                <h2 className="card-title" style={{ margin: 0 }}>
                  Import summary
                </h2>
                <div className="btn-group">
                  {firstImportedGameId && (
                    <button
                      type="button"
                      className="btn btn-compact btn-primary"
                      onClick={() =>
                        navigate({
                          screen: "review",
                          gameId: firstImportedGameId.game_id,
                        })
                      }
                    >
                      Review imported game
                    </button>
                  )}
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => navigate({ screen: "library" })}
                  >
                    Open library
                  </button>
                </div>
              </div>

              {(totals.failed > 0 ||
                totals.possibleVariants > 0 ||
                totals.unsupportedVariants > 0) &&
                totals.imported > 0 && (
                  <ScreenStateView
                    kind="partial"
                    title="Partial import completed"
                    message={`${totals.imported} game(s) imported, while ${totals.failed} failed, ${totals.possibleVariants} need duplicate review, and ${totals.unsupportedVariants} were unsupported variants.`}
                    recovery="Resolve duplicates or edit and retry any malformed PGN below."
                  />
                )}

              <div
                style={{
                  display: "grid",
                  gridTemplateColumns: "repeat(auto-fit, minmax(120px, 1fr))",
                  gap: "10px",
                }}
              >
                <SummaryTile label="Found" value={totals.found} />
                <SummaryTile label="Imported" value={totals.imported} accent />
                <SummaryTile
                  label="Exact duplicates"
                  value={totals.exactDuplicates}
                />
                <SummaryTile label="Restored" value={totals.restored} />
                <SummaryTile
                  label="Possible variants"
                  value={totals.possibleVariants}
                  warn={totals.possibleVariants > 0}
                />
                <SummaryTile
                  label="Unsupported variants"
                  value={totals.unsupportedVariants}
                  warn={totals.unsupportedVariants > 0}
                />
                <SummaryTile
                  label="Failed"
                  value={totals.failed}
                  err={totals.failed > 0}
                />
              </div>

              {reports.map((report, reportIdx) => {
                const conflicts = report.items.filter(
                  (
                    i,
                  ): i is Extract<
                    ImportItemOutcome,
                    { status: "content_conflict_needs_decision" }
                  > => i.status === "content_conflict_needs_decision",
                );
                const possibleDups = report.items.filter(
                  (
                    i,
                  ): i is Extract<
                    ImportItemOutcome,
                    { status: "possible_duplicate_needs_decision" }
                  > => i.status === "possible_duplicate_needs_decision",
                );
                const softDeletedItems = report.items.filter(
                  (
                    i,
                  ): i is Extract<
                    ImportItemOutcome,
                    { status: "soft_deleted_needs_restore" }
                  > => i.status === "soft_deleted_needs_restore",
                );
                const unsupported = report.items.filter(
                  (
                    i,
                  ): i is Extract<
                    ImportItemOutcome,
                    { status: "unsupported_variant" }
                  > => i.status === "unsupported_variant",
                );
                const failedItems = report.items.filter(
                  (i): i is Extract<ImportItemOutcome, { status: "failed" }> =>
                    i.status === "failed",
                );

                return (
                  <div
                    key={report.batch_id}
                    style={{
                      display: "flex",
                      flexDirection: "column",
                      gap: "12px",
                      paddingTop: "8px",
                      borderTop: "1px solid var(--border-subtle)",
                    }}
                  >
                    <p
                      className="mono"
                      style={{
                        margin: 0,
                        fontSize: "12px",
                        color: "var(--text-muted)",
                      }}
                    >
                      Batch #{report.batch_id} · Encoding: {report.encoding}
                      {report.truncated_by_limit
                        ? ` · Truncated: ${report.limit_error ?? "import limit reached"}`
                        : ""}
                    </p>

                    {conflicts.length > 0 && (
                      <section
                        className="state-panel state-panel--partial"
                        aria-label="Content conflict resolver"
                        style={{ padding: "14px" }}
                      >
                        <div className="state-header">
                          <span className="state-tag">Conflict</span>
                          <h3
                            className="state-title"
                            style={{ fontSize: "14px" }}
                          >
                            {conflicts.length} game
                            {conflicts.length === 1 ? "" : "s"} match an
                            existing game with different clocks, comments, or
                            variations
                          </h3>
                        </div>
                        <p
                          className="state-message"
                          style={{ fontSize: "12px" }}
                        >
                          Game numbers:{" "}
                          {conflicts
                            .map(
                              (c) =>
                                `#${c.game_number} (existing #${c.existing_game_id})`,
                            )
                            .join(", ")}
                        </p>
                        <div className="btn-group">
                          <button
                            type="button"
                            className="btn btn-compact"
                            disabled={
                              resolvingConflict || !lastSources[reportIdx]
                            }
                            onClick={() =>
                              void handleReimportWithPolicy(
                                reportIdx,
                                { content_conflict: "keep_existing" },
                                "keep_existing",
                              )
                            }
                          >
                            Keep existing
                          </button>
                          <button
                            type="button"
                            className="btn btn-compact btn-primary"
                            disabled={
                              resolvingConflict || !lastSources[reportIdx]
                            }
                            onClick={() =>
                              void handleReimportWithPolicy(
                                reportIdx,
                                { content_conflict: "merge_clocks_comments" },
                                "merge_clocks_comments",
                              )
                            }
                          >
                            Merge clocks &amp; comments
                          </button>
                          <button
                            type="button"
                            className="btn btn-compact"
                            disabled={
                              resolvingConflict || !lastSources[reportIdx]
                            }
                            onClick={() =>
                              void handleReimportWithPolicy(
                                reportIdx,
                                { content_conflict: "separate_version" },
                                "separate_version",
                              )
                            }
                          >
                            Import as separate version
                          </button>
                        </div>
                      </section>
                    )}

                    {possibleDups.length > 0 && (
                      <section
                        className="state-panel state-panel--partial"
                        aria-label="Possible duplicate resolver"
                        style={{ padding: "14px" }}
                      >
                        <div className="state-header">
                          <span className="state-tag">Possible duplicate</span>
                          <h3
                            className="state-title"
                            style={{ fontSize: "14px" }}
                          >
                            {possibleDups.length} game
                            {possibleDups.length === 1 ? "" : "s"} share the
                            same move sequence only
                          </h3>
                        </div>
                        <p
                          className="state-message"
                          style={{ fontSize: "12px" }}
                        >
                          {possibleDups
                            .map(
                              (d) =>
                                `Game #${d.game_number} (matches IDs ${d.existing_game_ids.join(", ")})`,
                            )
                            .join(" · ")}
                        </p>
                        <div className="btn-group">
                          <button
                            type="button"
                            className="btn btn-compact"
                            disabled={
                              resolvingConflict || !lastSources[reportIdx]
                            }
                            onClick={() =>
                              void handleReimportWithPolicy(
                                reportIdx,
                                { possible_duplicate: "skip" },
                                "skip",
                              )
                            }
                          >
                            Skip possible duplicates
                          </button>
                          <button
                            type="button"
                            className="btn btn-compact btn-primary"
                            disabled={
                              resolvingConflict || !lastSources[reportIdx]
                            }
                            onClick={() =>
                              void handleReimportWithPolicy(
                                reportIdx,
                                { possible_duplicate: "import_anyway" },
                                "import_anyway",
                              )
                            }
                          >
                            Import anyway
                          </button>
                        </div>
                      </section>
                    )}

                    {softDeletedItems.length > 0 && (
                      <section
                        className="state-panel state-panel--partial"
                        aria-label="Soft-deleted game restore"
                        style={{ padding: "14px" }}
                      >
                        <div className="state-header">
                          <span className="state-tag">In Recycle Bin</span>
                          <h3
                            className="state-title"
                            style={{ fontSize: "14px" }}
                          >
                            {softDeletedItems.length} matching game
                            {softDeletedItems.length === 1 ? " is" : "s are"}{" "}
                            currently in the Recycle Bin
                          </h3>
                        </div>
                        <ul
                          style={{
                            listStyle: "none",
                            margin: 0,
                            padding: 0,
                            display: "flex",
                            flexDirection: "column",
                            gap: "8px",
                          }}
                        >
                          {softDeletedItems.map((item) => (
                            <li
                              key={`${item.game_number}-${item.existing_game_id}`}
                              style={{
                                display: "flex",
                                alignItems: "center",
                                justifyContent: "space-between",
                                gap: "10px",
                                flexWrap: "wrap",
                                fontSize: "12px",
                              }}
                            >
                              <span>
                                Game #{item.game_number} matches deleted game #
                                {item.existing_game_id} (deleted{" "}
                                <span className="mono">{item.deleted_at}</span>)
                              </span>
                              <button
                                type="button"
                                className="btn btn-compact btn-primary"
                                disabled={resolvingConflict}
                                onClick={() =>
                                  void handleRestoreSoftDeleted(
                                    reportIdx,
                                    item.game_number,
                                    item.existing_game_id,
                                  )
                                }
                              >
                                Restore game #{item.existing_game_id}
                              </button>
                            </li>
                          ))}
                        </ul>
                      </section>
                    )}

                    {unsupported.length > 0 && (
                      <div
                        className="state-panel state-panel--partial"
                        style={{ padding: "12px 14px" }}
                      >
                        <div className="state-header">
                          <span className="state-tag">Unsupported variant</span>
                          <h3
                            className="state-title"
                            style={{ fontSize: "14px" }}
                          >
                            Skipped non-standard chess variants
                          </h3>
                        </div>
                        <ul
                          style={{
                            margin: 0,
                            paddingLeft: "18px",
                            fontSize: "12px",
                            color: "var(--text-secondary)",
                          }}
                        >
                          {unsupported.map((u) => (
                            <li key={u.game_number}>
                              Game #{u.game_number}: {u.variant}
                            </li>
                          ))}
                        </ul>
                      </div>
                    )}

                    {failedItems.length > 0 && (
                      <section
                        style={{
                          display: "flex",
                          flexDirection: "column",
                          gap: "10px",
                        }}
                        aria-label="Failed games"
                      >
                        <h3
                          style={{
                            margin: 0,
                            fontSize: "14px",
                            color: "var(--status-error)",
                          }}
                        >
                          Failed games (never auto-repaired — edit and retry)
                        </h3>
                        {failedItems.map((item) => (
                          <FailedGameRetryCard
                            key={`${report.batch_id}:${item.game_number}`}
                            failure={item.failure}
                            draft={
                              retryDrafts[
                                `${report.batch_id}:${item.game_number}`
                              ] ?? item.failure.original_pgn
                            }
                            busy={
                              retryingKey ===
                              `${report.batch_id}:${item.game_number}`
                            }
                            onDraftChange={(val) =>
                              setRetryDrafts((prev) => ({
                                ...prev,
                                [`${report.batch_id}:${item.game_number}`]: val,
                              }))
                            }
                            onRetry={() =>
                              void handleRetryFailedGame(
                                reportIdx,
                                report.batch_id,
                                item.game_number,
                              )
                            }
                          />
                        ))}
                      </section>
                    )}
                  </div>
                );
              })}
            </section>
          )}

          {/* Recent Import Batches */}
          <section className="card" aria-label="Recent import batches">
            <h2 className="card-title">Recent import batches</h2>
            {batchesError ? (
              <p className="card-text" style={{ fontSize: "12px" }}>
                Import history unavailable ({batchesError.code}).
              </p>
            ) : batches.length === 0 ? (
              <p className="card-text" style={{ fontSize: "13px" }}>
                No import batches recorded yet.
              </p>
            ) : (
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
                        textAlign: "left",
                        color: "var(--text-muted)",
                      }}
                    >
                      <th style={{ padding: "6px 8px" }}>Batch</th>
                      <th style={{ padding: "6px 8px" }}>Source</th>
                      <th style={{ padding: "6px 8px" }}>File</th>
                      <th style={{ padding: "6px 8px" }}>When</th>
                      <th style={{ padding: "6px 8px", textAlign: "right" }}>
                        Found
                      </th>
                      <th style={{ padding: "6px 8px", textAlign: "right" }}>
                        Imported
                      </th>
                      <th style={{ padding: "6px 8px", textAlign: "right" }}>
                        Dups
                      </th>
                      <th style={{ padding: "6px 8px", textAlign: "right" }}>
                        Failed
                      </th>
                    </tr>
                  </thead>
                  <tbody>
                    {batches.slice(0, 10).map((b) => (
                      <tr
                        key={b.id}
                        style={{
                          borderBottom: "1px solid var(--border-subtle)",
                        }}
                      >
                        <td className="mono" style={{ padding: "6px 8px" }}>
                          #{b.id}
                        </td>
                        <td style={{ padding: "6px 8px" }}>{b.source}</td>
                        <td style={{ padding: "6px 8px" }}>
                          {b.file_name ?? "—"}
                        </td>
                        <td
                          className="mono"
                          style={{
                            padding: "6px 8px",
                            color: "var(--text-secondary)",
                          }}
                        >
                          {b.created_at}
                        </td>
                        <td
                          className="mono"
                          style={{ padding: "6px 8px", textAlign: "right" }}
                        >
                          {b.found ?? "—"}
                        </td>
                        <td
                          className="mono"
                          style={{ padding: "6px 8px", textAlign: "right" }}
                        >
                          {b.imported ?? "—"}
                        </td>
                        <td
                          className="mono"
                          style={{ padding: "6px 8px", textAlign: "right" }}
                        >
                          {b.duplicates ?? "—"}
                        </td>
                        <td
                          className="mono"
                          style={{ padding: "6px 8px", textAlign: "right" }}
                        >
                          {b.failed ?? "—"}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </>
      )}

      {activeTab === "manual" && (
        <section
          className="card"
          aria-label="Manual position and move import"
          style={{ display: "flex", flexDirection: "column", gap: "18px" }}
        >
          <div>
            <h2 className="card-title">Starting position setup (FEN)</h2>
            <p
              className="card-text"
              style={{ fontSize: "13px", marginBottom: "10px" }}
            >
              Build any legal starting position or paste a FEN. Final legality
              is always verified by Rust <code>shakmaty</code>.
            </p>
            <PositionSetup
              initialFen={manualFen}
              serverError={fenServerError}
              onChange={(fen) => {
                setManualFen(fen);
                setFenValidationNote(null);
                setFenServerError(null);
              }}
              onApply={(fen) => void handleValidateManualFen(fen)}
            />
            {fenValidationNote && (
              <p
                style={{
                  margin: "8px 0 0",
                  fontSize: "12px",
                  color: "var(--status-ok)",
                }}
              >
                {fenValidationNote}
              </p>
            )}
          </div>

          <form
            onSubmit={(e) => void handleImportManualMoves(e)}
            style={{
              display: "flex",
              flexDirection: "column",
              gap: "12px",
              paddingTop: "14px",
              borderTop: "1px solid var(--border-subtle)",
            }}
          >
            <h2 className="card-title" style={{ margin: 0 }}>
              Move list (SAN or UCI)
            </h2>

            <div
              style={{
                display: "grid",
                gridTemplateColumns: "repeat(auto-fit, minmax(160px, 1fr))",
                gap: "10px",
              }}
            >
              <label
                htmlFor={`${idPrefix}-notation`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Notation
                <select
                  id={`${idPrefix}-notation`}
                  value={manualNotation}
                  onChange={(e) =>
                    setManualNotation(e.target.value as "san" | "uci")
                  }
                  style={inputStyle}
                >
                  <option value="san">SAN (e.g. e4 e5 Nf3)</option>
                  <option value="uci">UCI (e.g. e2e4 e7e5 g1f3)</option>
                </select>
              </label>

              <label
                htmlFor={`${idPrefix}-white`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                White
                <input
                  id={`${idPrefix}-white`}
                  type="text"
                  placeholder="White"
                  value={manualWhite}
                  onChange={(e) => setManualWhite(e.target.value)}
                  style={inputStyle}
                />
              </label>

              <label
                htmlFor={`${idPrefix}-black`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Black
                <input
                  id={`${idPrefix}-black`}
                  type="text"
                  placeholder="Black"
                  value={manualBlack}
                  onChange={(e) => setManualBlack(e.target.value)}
                  style={inputStyle}
                />
              </label>

              <label
                htmlFor={`${idPrefix}-result`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Result
                <select
                  id={`${idPrefix}-result`}
                  value={manualResult}
                  onChange={(e) => setManualResult(e.target.value)}
                  style={inputStyle}
                >
                  <option value="*">* (unfinished)</option>
                  <option value="1-0">1-0 (White wins)</option>
                  <option value="0-1">0-1 (Black wins)</option>
                  <option value="1/2-1/2">1/2-1/2 (Draw)</option>
                </select>
              </label>

              <label
                htmlFor={`${idPrefix}-date`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                Date (optional)
                <input
                  id={`${idPrefix}-date`}
                  type="date"
                  value={manualDate}
                  onChange={(e) => setManualDate(e.target.value)}
                  style={inputStyle}
                />
              </label>

              <label
                htmlFor={`${idPrefix}-manual-color`}
                style={{
                  display: "flex",
                  flexDirection: "column",
                  gap: "4px",
                  fontSize: "12px",
                  color: "var(--text-secondary)",
                }}
              >
                My color (fallback)
                <select
                  id={`${idPrefix}-manual-color`}
                  value={manualColor}
                  onChange={(e) => setManualColor(e.target.value)}
                  style={inputStyle}
                >
                  <option value="">Leave unknown</option>
                  <option value="white">White</option>
                  <option value="black">Black</option>
                </select>
              </label>
            </div>

            <label
              htmlFor={`${idPrefix}-moves`}
              style={{
                display: "flex",
                flexDirection: "column",
                gap: "4px",
                fontSize: "12px",
                color: "var(--text-secondary)",
              }}
            >
              Moves ({manualNotation.toUpperCase()})
              <textarea
                id={`${idPrefix}-moves`}
                rows={4}
                className="mono"
                value={manualMovesText}
                onChange={(e) => setManualMovesText(e.target.value)}
                placeholder={
                  manualNotation === "san"
                    ? "1. e4 e5 2. Nf3 Nc6 3. Bc4"
                    : "e2e4 e7e5 g1f3 b8c6 f1c4"
                }
                style={{ ...inputStyle, fontSize: "12px", resize: "vertical" }}
              />
            </label>

            <div className="btn-group">
              <button
                type="submit"
                className="btn btn-primary"
                disabled={manualBusy}
              >
                {manualBusy
                  ? "Validating & importing..."
                  : "Validate & import game"}
              </button>
              <button
                type="button"
                className="btn"
                onClick={() =>
                  navigate({ screen: "position-explorer", fen: manualFen })
                }
              >
                Open FEN in Explorer
              </button>
            </div>
          </form>

          {manualError && (
            <ScreenStateView
              kind="error"
              title="Manual import rejected"
              message="The position or move list did not pass authoritative legality checks."
              error={manualError}
            />
          )}

          {manualResultDto && (
            <div
              className="state-panel"
              role="status"
              style={{
                borderColor: "var(--accent-border)",
                backgroundColor: "var(--accent-soft)",
              }}
            >
              <div className="state-header">
                <span
                  className="state-tag"
                  style={{
                    color: "var(--accent)",
                    borderColor: "var(--accent-border)",
                  }}
                >
                  Imported
                </span>
                <h3 className="state-title" style={{ fontSize: "14px" }}>
                  Validated {manualResultDto.parsed.moves.length} plies
                </h3>
              </div>
              <p className="state-meta">
                Final FEN: {manualResultDto.parsed.final_fen}
              </p>
              <pre
                className="licence-pre"
                style={{ maxHeight: "140px", margin: 0 }}
              >
                {manualResultDto.parsed.normalized_pgn}
              </pre>
              {manualImportedItem && (
                <div className="state-actions">
                  <button
                    type="button"
                    className="btn btn-compact btn-primary"
                    onClick={() =>
                      navigate({
                        screen: "review",
                        gameId: manualImportedItem.game_id,
                      })
                    }
                  >
                    Review game #{manualImportedItem.game_id}
                  </button>
                </div>
              )}
            </div>
          )}
        </section>
      )}
    </div>
  );
}

function SummaryTile({
  label,
  value,
  accent,
  warn,
  err,
}: {
  label: string;
  value: number;
  accent?: boolean;
  warn?: boolean;
  err?: boolean;
}) {
  const color = err
    ? "var(--status-error)"
    : warn
      ? "var(--status-warn)"
      : accent
        ? "var(--accent)"
        : "var(--text-primary)";
  return (
    <div
      style={{
        padding: "10px 12px",
        borderRadius: "var(--radius-sm)",
        border: "1px solid var(--border-subtle)",
        backgroundColor: "var(--bg-surface-elevated)",
      }}
    >
      <div style={{ fontSize: "11px", color: "var(--text-muted)" }}>
        {label}
      </div>
      <div
        className="mono"
        style={{ fontSize: "20px", fontWeight: 700, color }}
      >
        {value}
      </div>
    </div>
  );
}

function FailedGameRetryCard({
  failure,
  draft,
  busy,
  onDraftChange,
  onRetry,
}: {
  failure: GameParseFailure;
  draft: string;
  busy: boolean;
  onDraftChange: (value: string) => void;
  onRetry: () => void;
}) {
  const id = useId();
  return (
    <div className="state-panel state-panel--error" style={{ padding: "14px" }}>
      <div className="state-header">
        <span className="state-tag">{failure.code}</span>
        <strong style={{ fontSize: "13px" }}>
          Game #{failure.game_number}
          {failure.move_number !== null ? ` · Move ${failure.move_number}` : ""}
          {failure.offending_token
            ? ` · Token "${failure.offending_token}"`
            : ""}
        </strong>
      </div>
      <p className="state-message" style={{ fontSize: "13px" }}>
        {failure.reason}
      </p>
      <label
        htmlFor={id}
        style={{ fontSize: "12px", color: "var(--text-secondary)" }}
      >
        Raw PGN (edit and retry)
      </label>
      <textarea
        id={id}
        rows={5}
        value={draft}
        onChange={(e) => onDraftChange(e.target.value)}
        className="mono"
        style={{
          ...inputStyle,
          width: "100%",
          fontSize: "12px",
          resize: "vertical",
        }}
      />
      <div className="state-actions">
        <button
          type="button"
          className="btn btn-compact btn-primary"
          disabled={busy || !draft.trim()}
          onClick={onRetry}
        >
          {busy ? "Retrying..." : "Retry edited PGN"}
        </button>
      </div>
    </div>
  );
}
