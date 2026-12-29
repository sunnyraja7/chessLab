// SPDX-License-Identifier: GPL-3.0-or-later

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AnalysisCacheClearResultDto } from "./generated/AnalysisCacheClearResultDto";
import type { AnalysisCacheStatsDto } from "./generated/AnalysisCacheStatsDto";
import type { AnalysisJob } from "./generated/AnalysisJob";
import type { AnalysisProfile } from "./generated/AnalysisProfile";
import type { AnalysisProgress } from "./generated/AnalysisProgress";
import type { AnalyzePositionRequest } from "./generated/AnalyzePositionRequest";
import type { AppError } from "./generated/AppError";
import type { AppHealth } from "./generated/AppHealth";
import type { AppInfo } from "./generated/AppInfo";
import type { ApplyMoveResultDto } from "./generated/ApplyMoveResultDto";
import type { AppSettingsDto } from "./generated/AppSettingsDto";
import type { AttemptResult } from "./generated/AttemptResult";
import type { BackupKind } from "./generated/BackupKind";
import type { BackupListEntry } from "./generated/BackupListEntry";
import type { BackupManifest } from "./generated/BackupManifest";
import type { BackupReminderStatus } from "./generated/BackupReminderStatus";
import type { BatchEnqueueResult } from "./generated/BatchEnqueueResult";
import type { BeamSearchConfig } from "./generated/BeamSearchConfig";
import type { BoardQuad } from "./generated/BoardQuad";
import type { Bookmark } from "./generated/Bookmark";
import type { BulkActionResult } from "./generated/BulkActionResult";
import type { CalibrationResultDto } from "./generated/CalibrationResultDto";
import type { ClbackupCreateRequest } from "./generated/ClbackupCreateRequest";
import type { ClbackupManifest } from "./generated/ClbackupManifest";
import type { ClbackupRestoreDto } from "./generated/ClbackupRestoreDto";
import type { ClbackupVerifyDto } from "./generated/ClbackupVerifyDto";
import type { ColorSide } from "./generated/ColorSide";
import type { DashboardStats } from "./generated/DashboardStats";
import type { DbIntegrityReport } from "./generated/DbIntegrityReport";
import type { DbStatusDto } from "./generated/DbStatusDto";
import type { EngineInfo } from "./generated/EngineInfo";
import type { EngineReconfigureRequest } from "./generated/EngineReconfigureRequest";
import type { EngineStartRequest } from "./generated/EngineStartRequest";
import type { EngineStatusDto } from "./generated/EngineStatusDto";
import type { EngineUpdateEvent } from "./generated/EngineUpdateEvent";
import type { ErrorCode } from "./generated/ErrorCode";
import type { ExportJsonResultDto } from "./generated/ExportJsonResultDto";
import type { ExportMode } from "./generated/ExportMode";
import type { ExportPgnResultDto } from "./generated/ExportPgnResultDto";
import type { FenValidationDto } from "./generated/FenValidationDto";
import type { GameComparison } from "./generated/GameComparison";
import type { GameDetail } from "./generated/GameDetail";
import type { GamePage } from "./generated/GamePage";
import type { GameQuery } from "./generated/GameQuery";
import type { GameRepertoireComparison } from "./generated/GameRepertoireComparison";
import type { GameTag } from "./generated/GameTag";
import type { Identity } from "./generated/Identity";
import type { IdentityRematchSummary } from "./generated/IdentityRematchSummary";
import type { ImportBatchDto } from "./generated/ImportBatchDto";
import type { ImportBatchReport } from "./generated/ImportBatchReport";
import type { ImportManualMovesRequest } from "./generated/ImportManualMovesRequest";
import type { ImportManualMovesResultDto } from "./generated/ImportManualMovesResultDto";
import type { ImportOptions } from "./generated/ImportOptions";
import type { JournalEntry } from "./generated/JournalEntry";
import type { LegalMovesDto } from "./generated/LegalMovesDto";
import type { LicenceEntry } from "./generated/LicenceEntry";
import type { LicencesBundle } from "./generated/LicencesBundle";
import type { MaterialChart } from "./generated/MaterialChart";
import type { MaterialPhaseDto } from "./generated/MaterialPhaseDto";
import type { MergedMoveList } from "./generated/MergedMoveList";
import type { MoveFragment } from "./generated/MoveFragment";
import type { Note } from "./generated/Note";
import type { OcrPlyCandidates } from "./generated/OcrPlyCandidates";
import type { OpeningMatch } from "./generated/OpeningMatch";
import type { OpeningStatsReport } from "./generated/OpeningStatsReport";
import type { OpponentAnalysis } from "./generated/OpponentAnalysis";
import type { PatternsConfig } from "./generated/PatternsConfig";
import type { PatternsReport } from "./generated/PatternsReport";
import type { PlatformInfo } from "./generated/PlatformInfo";
import type { PlayedRepertoireMove } from "./generated/PlayedRepertoireMove";
import type { PlayRepertoireMoveRequest } from "./generated/PlayRepertoireMoveRequest";
import type { PowerSource } from "./generated/PowerSource";
import type { PowerStatus } from "./generated/PowerStatus";
import type { ProgressReport } from "./generated/ProgressReport";
import type { ProgressWindow } from "./generated/ProgressWindow";
import type { PuzzleRecord } from "./generated/PuzzleRecord";
import type { PuzzleStats } from "./generated/PuzzleStats";
import type { PuzzleStatus } from "./generated/PuzzleStatus";
import type { QueuedPuzzle } from "./generated/QueuedPuzzle";
import type { QueueSummary } from "./generated/QueueSummary";
import type { ReclassifySummary } from "./generated/ReclassifySummary";
import type { ReconstructionResult } from "./generated/ReconstructionResult";
import type { ReconstructMovesRequest } from "./generated/ReconstructMovesRequest";
import type { RecordPuzzleAttemptRequest } from "./generated/RecordPuzzleAttemptRequest";
import type { Repertoire } from "./generated/Repertoire";
import type { RepertoireImportReportDto } from "./generated/RepertoireImportReportDto";
import type { RepertoireImportRequest } from "./generated/RepertoireImportRequest";
import type { RepertoireStats } from "./generated/RepertoireStats";
import type { RepertoireTreeNode } from "./generated/RepertoireTreeNode";
import type { RunNextAnalysisRequest } from "./generated/RunNextAnalysisRequest";
import type { RunNextAnalysisResultDto } from "./generated/RunNextAnalysisResultDto";
import type { SaveBookmarkRequest } from "./generated/SaveBookmarkRequest";
import type { SaveJournalRequest } from "./generated/SaveJournalRequest";
import type { SaveNoteRequest } from "./generated/SaveNoteRequest";
import type { SaveVariationRequest } from "./generated/SaveVariationRequest";
import type { ScoreValue } from "./generated/ScoreValue";
import type { SearchResult } from "./generated/SearchResult";
import type { SettingEntryDto } from "./generated/SettingEntryDto";
import type { SingleInstanceEvent } from "./generated/SingleInstanceEvent";
import type { StartupRecoverySummary } from "./generated/StartupRecoverySummary";
import type { StatsFilter } from "./generated/StatsFilter";
import type { SwingGraph } from "./generated/SwingGraph";
import type { TablebaseBestMovesOutcome } from "./generated/TablebaseBestMovesOutcome";
import type { TablebaseGuidanceDto } from "./generated/TablebaseGuidanceDto";
import type { TablebaseProbeOutcome } from "./generated/TablebaseProbeOutcome";
import type { TablebaseStatus } from "./generated/TablebaseStatus";
import type { ThemeSetting } from "./generated/ThemeSetting";
import type { TimeTroubleReport } from "./generated/TimeTroubleReport";
import type { TimeTroubleRequest } from "./generated/TimeTroubleRequest";
import type { TrainedDataDto } from "./generated/TrainedDataDto";
import type { TrainingCalendar } from "./generated/TrainingCalendar";
import type { UserVariation } from "./generated/UserVariation";
import type { VerificationPayload } from "./generated/VerificationPayload";
import type { VisionConfirmSaveRequest } from "./generated/VisionConfirmSaveRequest";
import type { VisionSaveResultDto } from "./generated/VisionSaveResultDto";

export type {
  AnalysisCacheClearResultDto,
  AnalysisCacheStatsDto,
  AnalysisJob,
  AnalysisProfile,
  AnalysisProgress,
  AnalyzePositionRequest,
  AppError,
  AppHealth,
  AppInfo,
  ApplyMoveResultDto,
  AppSettingsDto,
  AttemptResult,
  BackupKind,
  BackupListEntry,
  BackupManifest,
  BackupReminderStatus,
  BatchEnqueueResult,
  BeamSearchConfig,
  BoardQuad,
  Bookmark,
  BulkActionResult,
  CalibrationResultDto,
  ClbackupCreateRequest,
  ClbackupManifest,
  ClbackupRestoreDto,
  ClbackupVerifyDto,
  ColorSide,
  DashboardStats,
  DbIntegrityReport,
  DbStatusDto,
  EngineInfo,
  EngineReconfigureRequest,
  EngineStartRequest,
  EngineStatusDto,
  EngineUpdateEvent,
  ErrorCode,
  ExportJsonResultDto,
  ExportMode,
  ExportPgnResultDto,
  FenValidationDto,
  GameComparison,
  GameDetail,
  GamePage,
  GameQuery,
  GameRepertoireComparison,
  GameTag,
  Identity,
  IdentityRematchSummary,
  ImportBatchDto,
  ImportBatchReport,
  ImportManualMovesRequest,
  ImportManualMovesResultDto,
  ImportOptions,
  JournalEntry,
  LegalMovesDto,
  LicenceEntry,
  LicencesBundle,
  MaterialChart,
  MaterialPhaseDto,
  MergedMoveList,
  MoveFragment,
  Note,
  OcrPlyCandidates,
  OpeningMatch,
  OpeningStatsReport,
  OpponentAnalysis,
  PatternsConfig,
  PatternsReport,
  PlatformInfo,
  PlayedRepertoireMove,
  PlayRepertoireMoveRequest,
  PowerSource,
  PowerStatus,
  ProgressReport,
  ProgressWindow,
  PuzzleRecord,
  PuzzleStats,
  PuzzleStatus,
  QueuedPuzzle,
  QueueSummary,
  ReclassifySummary,
  ReconstructionResult,
  ReconstructMovesRequest,
  RecordPuzzleAttemptRequest,
  Repertoire,
  RepertoireImportReportDto,
  RepertoireImportRequest,
  RepertoireStats,
  RepertoireTreeNode,
  RunNextAnalysisRequest,
  RunNextAnalysisResultDto,
  SaveBookmarkRequest,
  SaveJournalRequest,
  SaveNoteRequest,
  SaveVariationRequest,
  ScoreValue,
  SearchResult,
  SettingEntryDto,
  SingleInstanceEvent,
  StartupRecoverySummary,
  StatsFilter,
  SwingGraph,
  TablebaseBestMovesOutcome,
  TablebaseGuidanceDto,
  TablebaseProbeOutcome,
  TablebaseStatus,
  ThemeSetting,
  TimeTroubleReport,
  TimeTroubleRequest,
  TrainedDataDto,
  TrainingCalendar,
  UserVariation,
  VerificationPayload,
  VisionConfirmSaveRequest,
  VisionSaveResultDto,
};

export const SINGLE_INSTANCE_EVENT = "app://single-instance";
export const ENGINE_UPDATE_EVENT = "chesslab://engine-update";
export const ANALYSIS_PROGRESS_EVENT = "chesslab://analysis-progress";

export const REDACTED_DETAIL = "[diagnostic detail redacted]";

const ERROR_CODE_MAP: Record<ErrorCode, true> = {
  PGN_MALFORMED: true,
  PGN_ILLEGAL_MOVE: true,
  INVALID_FEN: true,
  ENGINE_MISSING: true,
  ENGINE_CRASH: true,
  ENGINE_TIMEOUT: true,
  ENGINE_PROTOCOL_FAULT: true,
  DISK_FULL: true,
  STORAGE_READ_ONLY: true,
  DATABASE_READ_ONLY: true,
  DATABASE_LOCKED: true,
  DATABASE_CORRUPT: true,
  MIGRATION_FAILED: true,
  MIGRATION_DOWNGRADE: true,
  IMAGE_UNREADABLE: true,
  OCR_FAILED: true,
  TABLEBASE_INVALID: true,
  BACKUP_FAILED: true,
  BACKUP_VERIFY_FAILED: true,
  BACKUP_PATH_INVALID: true,
  RESTORE_FAILED: true,
  SETTINGS_INVALID_KEY: true,
  SETTINGS_INVALID_VALUE: true,
  SECOND_INSTANCE: true,
  PATH_INVALID: true,
  LOGGING_FAILED: true,
  PLATFORM_ERROR: true,
  LICENCE_READ_FAILED: true,
  IPC_UNAVAILABLE: true,
  NOT_FOUND: true,
  INVALID_INPUT: true,
  IO: true,
  INTERNAL: true,
};

const VALID_ERROR_CODES = new Set<ErrorCode>(
  Object.keys(ERROR_CODE_MAP) as ErrorCode[],
);

const STACK_TRACE_SUBSTRINGS = [
  "stack backtrace:",
  "rust_backtrace",
  "panicked at ",
  "traceback (most recent call last):",
];

const STACK_FRAME_LINE_PATTERNS = [
  /^\s+at\s/i,
  /^\s+\d+:/,
  /^\s+file\s+".*",\s*line\s+\d+/i,
];

function containsStackTrace(raw: string): boolean {
  const lower = raw.toLowerCase();
  if (STACK_TRACE_SUBSTRINGS.some((pattern) => lower.includes(pattern))) {
    return true;
  }
  return raw
    .split(/\r?\n|\r|\u2028|\u2029/)
    .some((line) =>
      STACK_FRAME_LINE_PATTERNS.some((pattern) => pattern.test(line)),
    );
}

function sanitizeMessage(raw: string, fallback: string): string {
  if (containsStackTrace(raw)) {
    return fallback;
  }
  const collapsed = raw.replace(/\s+/g, " ").trim();
  if (!collapsed) {
    return fallback;
  }
  const codePoints = Array.from(collapsed);
  return codePoints.length <= 240
    ? collapsed
    : `${codePoints.slice(0, 239).join("")}…`;
}

function sanitizeDetail(raw: string): string | null {
  if (!raw.trim()) {
    return null;
  }
  if (containsStackTrace(raw)) {
    return REDACTED_DETAIL;
  }
  return raw;
}

function isErrorCode(value: unknown): value is ErrorCode {
  return typeof value === "string" && VALID_ERROR_CODES.has(value as ErrorCode);
}

export function isAppError(value: unknown): value is AppError {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const candidate = value as Record<string, unknown>;
  return (
    isErrorCode(candidate.code) &&
    typeof candidate.message === "string" &&
    (candidate.detail === null ||
      candidate.detail === undefined ||
      typeof candidate.detail === "string") &&
    typeof candidate.recovery === "string"
  );
}

/** Normalizes any thrown IPC or runtime error into a safe `AppError` without raw stack traces. */
export function normalizeAppError(
  error: unknown,
  fallbackMessage = "An unexpected error occurred.",
): AppError {
  if (isAppError(error)) {
    return {
      code: error.code,
      message: sanitizeMessage(error.message, fallbackMessage),
      detail:
        typeof error.detail === "string" ? sanitizeDetail(error.detail) : null,
      recovery: sanitizeMessage(
        error.recovery,
        "Retry the action or restart CHESSLAB.",
      ),
    };
  }

  if (error instanceof Error) {
    return {
      code: "INTERNAL",
      message: sanitizeMessage(error.message, fallbackMessage),
      detail: error.name !== "Error" ? sanitizeDetail(error.name) : null,
      recovery:
        "Retry the screen or restart CHESSLAB. Check local logs if the issue persists.",
    };
  }

  if (typeof error === "string") {
    return {
      code: "INTERNAL",
      message: sanitizeMessage(error, fallbackMessage),
      detail: null,
      recovery: "Retry the action or restart CHESSLAB.",
    };
  }

  return {
    code: "INTERNAL",
    message: fallbackMessage,
    detail: null,
    recovery: "Retry the action or restart CHESSLAB.",
  };
}

export function ipcUnavailableError(command: string): AppError {
  return {
    code: "IPC_UNAVAILABLE",
    message: "The CHESSLAB desktop backend is unavailable in this environment.",
    detail: `command=${command}`,
    recovery:
      "Open CHESSLAB inside the desktop application window to communicate with the local Rust core.",
  };
}

export function isTauriRuntimeAvailable(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

export type IpcResult<T> =
  { ok: true; data: T } | { ok: false; error: AppError };

async function callCommand<T>(
  command: string,
  args?: Record<string, unknown>,
): Promise<IpcResult<T>> {
  if (!isTauriRuntimeAvailable()) {
    return { ok: false, error: ipcUnavailableError(command) };
  }
  try {
    const data = await invoke<T>(command, args);
    return { ok: true, data };
  } catch (err) {
    return { ok: false, error: normalizeAppError(err) };
  }
}

// ---------------------------------------------------------------------------
// Shell, DB, settings, backups (11)
// ---------------------------------------------------------------------------

export function fetchAppInfo(): Promise<IpcResult<AppInfo>> {
  return callCommand<AppInfo>("app_info");
}

export function fetchAppHealth(): Promise<IpcResult<AppHealth>> {
  return callCommand<AppHealth>("app_health");
}

export function fetchPlatformInfo(): Promise<IpcResult<PlatformInfo>> {
  return callCommand<PlatformInfo>("app_platform_info");
}

export function fetchLicences(): Promise<IpcResult<LicencesBundle>> {
  return callCommand<LicencesBundle>("app_get_licences");
}

export function fetchDbStatus(): Promise<IpcResult<DbStatusDto>> {
  return callCommand<DbStatusDto>("db_status");
}

export function runDbIntegrityCheck(): Promise<IpcResult<DbIntegrityReport>> {
  return callCommand<DbIntegrityReport>("db_integrity_check");
}

export function fetchSetting(key: string): Promise<IpcResult<SettingEntryDto>> {
  return callCommand<SettingEntryDto>("settings_get", { key });
}

export function updateSetting(
  key: string,
  valueJson: string,
): Promise<IpcResult<SettingEntryDto>> {
  return callCommand<SettingEntryDto>("settings_set", {
    key,
    valueJson,
  });
}

export function fetchAllSettings(): Promise<IpcResult<AppSettingsDto>> {
  return callCommand<AppSettingsDto>("settings_get_all");
}

export function createBackup(): Promise<IpcResult<BackupManifest>> {
  return callCommand<BackupManifest>("backup_create");
}

export function fetchBackups(): Promise<IpcResult<BackupListEntry[]>> {
  return callCommand<BackupListEntry[]>("backup_list");
}

// ---------------------------------------------------------------------------
// Chess explorer, identities, PGN/manual imports, PGN export (13)
// ---------------------------------------------------------------------------

export function explorerValidateFen(
  fen: string,
): Promise<IpcResult<FenValidationDto>> {
  return callCommand<FenValidationDto>("explorer_validate_fen", { fen });
}

export function explorerLegalMoves(
  fen: string,
): Promise<IpcResult<LegalMovesDto>> {
  return callCommand<LegalMovesDto>("explorer_legal_moves", { fen });
}

export function explorerApplyMove(
  fen: string,
  moveStr: string,
): Promise<IpcResult<ApplyMoveResultDto>> {
  return callCommand<ApplyMoveResultDto>("explorer_apply_move", {
    fen,
    moveStr,
  });
}

export function explorerOpeningLookup(
  movesUci: string[],
  startFen?: string | null,
): Promise<IpcResult<OpeningMatch | null>> {
  return callCommand<OpeningMatch | null>("explorer_opening_lookup", {
    movesUci,
    startFen: startFen ?? null,
  });
}

export function explorerMaterialPhase(
  fen: string,
): Promise<IpcResult<MaterialPhaseDto>> {
  return callCommand<MaterialPhaseDto>("explorer_material_phase", { fen });
}

export function identitiesList(): Promise<IpcResult<Identity[]>> {
  return callCommand<Identity[]>("identities_list");
}

export function identitiesAdd(
  platform: string,
  username: string,
): Promise<IpcResult<Identity>> {
  return callCommand<Identity>("identities_add", { platform, username });
}

export function identitiesUpdate(
  id: number,
  platform: string,
  username: string,
): Promise<IpcResult<Identity>> {
  return callCommand<Identity>("identities_update", {
    id,
    platform,
    username,
  });
}

export function identitiesDelete(id: number): Promise<IpcResult<void>> {
  return callCommand<void>("identities_delete", { id });
}

export function identitiesRematch(): Promise<
  IpcResult<IdentityRematchSummary>
> {
  return callCommand<IdentityRematchSummary>("identities_rematch");
}

export function importPgnText(
  pgnText: string,
  options?: ImportOptions | null,
): Promise<IpcResult<ImportBatchReport>> {
  return callCommand<ImportBatchReport>("import_pgn_text", {
    pgnText,
    options: options ?? null,
  });
}

export function importPgnFile(
  filePath: string,
  options?: ImportOptions | null,
): Promise<IpcResult<ImportBatchReport>> {
  return callCommand<ImportBatchReport>("import_pgn_file", {
    filePath,
    options: options ?? null,
  });
}

export function importManualMoves(
  request: ImportManualMovesRequest,
): Promise<IpcResult<ImportManualMovesResultDto>> {
  return callCommand<ImportManualMovesResultDto>("import_manual_moves", {
    request,
  });
}

export function importBatchesList(): Promise<IpcResult<ImportBatchDto[]>> {
  return callCommand<ImportBatchDto[]>("import_batches_list");
}

export function pgnExportCollection(args?: {
  gameIds?: number[] | null;
  mode?: ExportMode | null;
  includeDeleted?: boolean | null;
  outputPath?: string | null;
}): Promise<IpcResult<ExportPgnResultDto>> {
  return callCommand<ExportPgnResultDto>("pgn_export_collection", {
    gameIds: args?.gameIds ?? null,
    mode: args?.mode ?? null,
    includeDeleted: args?.includeDeleted ?? null,
    outputPath: args?.outputPath ?? null,
  });
}

// ---------------------------------------------------------------------------
// Engine & analysis pipeline/queue/cache/reclassify (18)
// ---------------------------------------------------------------------------

export function engineStart(
  request?: EngineStartRequest | null,
): Promise<IpcResult<EngineInfo>> {
  return callCommand<EngineInfo>("engine_start", { request: request ?? null });
}

export function engineStop(): Promise<IpcResult<void>> {
  return callCommand<void>("engine_stop");
}

export function engineStatus(): Promise<IpcResult<EngineStatusDto>> {
  return callCommand<EngineStatusDto>("engine_status");
}

export function engineAnalyzePosition(
  request: AnalyzePositionRequest,
): Promise<IpcResult<SearchResult>> {
  return callCommand<SearchResult>("engine_analyze_position", { request });
}

export function engineCancel(
  generation?: number | null,
): Promise<IpcResult<boolean>> {
  return callCommand<boolean>("engine_cancel", {
    generation: generation ?? null,
  });
}

export function engineReconfigure(
  request: EngineReconfigureRequest,
): Promise<IpcResult<void>> {
  return callCommand<void>("engine_reconfigure", { request });
}

export function analysisEnqueue(
  gameId: number,
  profile?: AnalysisProfile | null,
  priority?: number | null,
): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_enqueue", {
    gameId,
    profile: profile ?? null,
    priority: priority ?? null,
  });
}

export function analysisEnqueueBatch(
  gameIds: number[],
  profile?: AnalysisProfile | null,
  priority?: number | null,
): Promise<IpcResult<BatchEnqueueResult>> {
  return callCommand<BatchEnqueueResult>("analysis_enqueue_batch", {
    gameIds,
    profile: profile ?? null,
    priority: priority ?? null,
  });
}

export function analysisQueueList(): Promise<IpcResult<AnalysisJob[]>> {
  return callCommand<AnalysisJob[]>("analysis_queue_list");
}

export function analysisQueueSummary(): Promise<IpcResult<QueueSummary>> {
  return callCommand<QueueSummary>("analysis_queue_summary");
}

export function analysisPause(jobId: number): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_pause", { jobId });
}

export function analysisResume(jobId: number): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_resume", { jobId });
}

export function analysisCancel(jobId: number): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_cancel", { jobId });
}

export function analysisRetryJob(
  jobId: number,
): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_retry_job", { jobId });
}

export function analysisUpdatePriority(
  jobId: number,
  priority: number,
): Promise<IpcResult<AnalysisJob>> {
  return callCommand<AnalysisJob>("analysis_update_priority", {
    jobId,
    priority,
  });
}

export function analysisRunNext(
  request?: RunNextAnalysisRequest | null,
): Promise<IpcResult<RunNextAnalysisResultDto>> {
  return callCommand<RunNextAnalysisResultDto>("analysis_run_next", {
    request: request ?? null,
  });
}

export function analysisReclassifyRun(
  runId: number,
): Promise<IpcResult<ReclassifySummary>> {
  return callCommand<ReclassifySummary>("analysis_reclassify_run", { runId });
}

export function analysisCacheStats(): Promise<
  IpcResult<AnalysisCacheStatsDto>
> {
  return callCommand<AnalysisCacheStatsDto>("analysis_cache_stats");
}

export function analysisCacheClear(
  clearAll?: boolean | null,
): Promise<IpcResult<AnalysisCacheClearResultDto>> {
  return callCommand<AnalysisCacheClearResultDto>("analysis_cache_clear", {
    clearAll: clearAll ?? null,
  });
}

// ---------------------------------------------------------------------------
// Library, recycle bin, JSON export, annotations, tags, .clbackup (25)
// ---------------------------------------------------------------------------

export function libraryQueryGames(
  query?: GameQuery | null,
): Promise<IpcResult<GamePage>> {
  return callCommand<GamePage>("library_query_games", {
    query: query ?? null,
  });
}

export function libraryGameDetail(
  gameId: number,
): Promise<IpcResult<GameDetail>> {
  return callCommand<GameDetail>("library_game_detail", { gameId });
}

export function librarySoftDelete(
  gameIds: number[],
): Promise<IpcResult<BulkActionResult>> {
  return callCommand<BulkActionResult>("library_soft_delete", { gameIds });
}

export function libraryRestore(
  gameIds: number[],
): Promise<IpcResult<BulkActionResult>> {
  return callCommand<BulkActionResult>("library_restore", { gameIds });
}

export function libraryPermanentDelete(
  gameIds: number[],
  deletePuzzles?: boolean | null,
): Promise<IpcResult<BulkActionResult>> {
  return callCommand<BulkActionResult>("library_permanent_delete", {
    gameIds,
    deletePuzzles: deletePuzzles ?? null,
  });
}

export function libraryPurgeExpired(
  deletePuzzles?: boolean | null,
): Promise<IpcResult<BulkActionResult>> {
  return callCommand<BulkActionResult>("library_purge_expired", {
    deletePuzzles: deletePuzzles ?? null,
  });
}

export function libraryExportJson(args?: {
  outputPath?: string | null;
  includeDeleted?: boolean | null;
  includeEngineEvals?: boolean | null;
}): Promise<IpcResult<ExportJsonResultDto>> {
  return callCommand<ExportJsonResultDto>("library_export_json", {
    outputPath: args?.outputPath ?? null,
    includeDeleted: args?.includeDeleted ?? null,
    includeEngineEvals: args?.includeEngineEvals ?? null,
  });
}

export function notesList(
  gameId?: number | null,
  fen?: string | null,
): Promise<IpcResult<Note[]>> {
  return callCommand<Note[]>("notes_list", {
    gameId: gameId ?? null,
    fen: fen ?? null,
  });
}

export function notesSave(request: SaveNoteRequest): Promise<IpcResult<Note>> {
  return callCommand<Note>("notes_save", { request });
}

export function notesDelete(id: number): Promise<IpcResult<void>> {
  return callCommand<void>("notes_delete", { id });
}

export function bookmarksList(
  gameId?: number | null,
  search?: string | null,
): Promise<IpcResult<Bookmark[]>> {
  return callCommand<Bookmark[]>("bookmarks_list", {
    gameId: gameId ?? null,
    search: search ?? null,
  });
}

export function bookmarksSave(
  request: SaveBookmarkRequest,
): Promise<IpcResult<Bookmark>> {
  return callCommand<Bookmark>("bookmarks_save", { request });
}

export function bookmarksDelete(id: number): Promise<IpcResult<void>> {
  return callCommand<void>("bookmarks_delete", { id });
}

export function variationsList(
  gameId: number,
  fromPly?: number | null,
): Promise<IpcResult<UserVariation[]>> {
  return callCommand<UserVariation[]>("variations_list", {
    gameId,
    fromPly: fromPly ?? null,
  });
}

export function variationsSave(
  request: SaveVariationRequest,
): Promise<IpcResult<UserVariation>> {
  return callCommand<UserVariation>("variations_save", { request });
}

export function variationsDelete(id: number): Promise<IpcResult<void>> {
  return callCommand<void>("variations_delete", { id });
}

export function journalList(args?: {
  gameId?: number | null;
  dateFrom?: string | null;
  dateTo?: string | null;
  search?: string | null;
}): Promise<IpcResult<JournalEntry[]>> {
  return callCommand<JournalEntry[]>("journal_list", {
    gameId: args?.gameId ?? null,
    dateFrom: args?.dateFrom ?? null,
    dateTo: args?.dateTo ?? null,
    search: args?.search ?? null,
  });
}

export function journalSave(
  request: SaveJournalRequest,
): Promise<IpcResult<JournalEntry>> {
  return callCommand<JournalEntry>("journal_save", { request });
}

export function journalDelete(id: number): Promise<IpcResult<void>> {
  return callCommand<void>("journal_delete", { id });
}

export function tagsList(gameId: number): Promise<IpcResult<GameTag[]>> {
  return callCommand<GameTag[]>("tags_list", { gameId });
}

export function tagsSet(
  gameId: number,
  name: string,
  value: string,
): Promise<IpcResult<GameTag>> {
  return callCommand<GameTag>("tags_set", { gameId, name, value });
}

export function tagsDelete(
  gameId: number,
  name: string,
): Promise<IpcResult<void>> {
  return callCommand<void>("tags_delete", { gameId, name });
}

export function clbackupCreate(
  request: ClbackupCreateRequest,
): Promise<IpcResult<ClbackupManifest>> {
  return callCommand<ClbackupManifest>("clbackup_create", { request });
}

export function clbackupVerify(
  archivePath: string,
): Promise<IpcResult<ClbackupVerifyDto>> {
  return callCommand<ClbackupVerifyDto>("clbackup_verify", { archivePath });
}

export function clbackupRestore(
  archivePath: string,
): Promise<IpcResult<ClbackupRestoreDto>> {
  return callCommand<ClbackupRestoreDto>("clbackup_restore", { archivePath });
}

// ---------------------------------------------------------------------------
// Stats, patterns, repertoire, puzzles (27)
// ---------------------------------------------------------------------------

export function statsDashboard(
  filters?: StatsFilter | null,
): Promise<IpcResult<DashboardStats>> {
  return callCommand<DashboardStats>("stats_dashboard", {
    filters: filters ?? null,
  });
}

export function statsProgress(
  window?: ProgressWindow | null,
  filters?: StatsFilter | null,
): Promise<IpcResult<ProgressReport>> {
  return callCommand<ProgressReport>("stats_progress", {
    window: window ?? null,
    filters: filters ?? null,
  });
}

export function statsSwingGraph(
  gameId: number,
  runId?: number | null,
): Promise<IpcResult<SwingGraph>> {
  return callCommand<SwingGraph>("stats_swing_graph", {
    gameId,
    runId: runId ?? null,
  });
}

export function statsMaterialChart(
  gameId: number,
): Promise<IpcResult<MaterialChart>> {
  return callCommand<MaterialChart>("stats_material_chart", { gameId });
}

export function statsTimeTrouble(
  request?: TimeTroubleRequest | null,
): Promise<IpcResult<TimeTroubleReport>> {
  return callCommand<TimeTroubleReport>("stats_time_trouble", {
    request: request ?? null,
  });
}

export function statsOpenings(
  filters?: StatsFilter | null,
): Promise<IpcResult<OpeningStatsReport>> {
  return callCommand<OpeningStatsReport>("stats_openings", {
    filters: filters ?? null,
  });
}

export function statsOpponent(
  opponentName: string,
): Promise<IpcResult<OpponentAnalysis>> {
  return callCommand<OpponentAnalysis>("stats_opponent", { opponentName });
}

export function statsCompareGames(
  gameAId: number,
  gameBId: number,
): Promise<IpcResult<GameComparison>> {
  return callCommand<GameComparison>("stats_compare_games", {
    gameAId,
    gameBId,
  });
}

export function statsTrainingCalendar(
  fromDate: string,
  toDate: string,
): Promise<IpcResult<TrainingCalendar>> {
  return callCommand<TrainingCalendar>("stats_training_calendar", {
    fromDate,
    toDate,
  });
}

export function patternsReport(
  filters?: StatsFilter | null,
  config?: PatternsConfig | null,
): Promise<IpcResult<PatternsReport>> {
  return callCommand<PatternsReport>("patterns_report", {
    filters: filters ?? null,
    config: config ?? null,
  });
}

export function repertoireList(
  color?: ColorSide | null,
): Promise<IpcResult<Repertoire[]>> {
  return callCommand<Repertoire[]>("repertoire_list", {
    color: color ?? null,
  });
}

export function repertoireCreate(
  name: string,
  color: ColorSide,
): Promise<IpcResult<Repertoire>> {
  return callCommand<Repertoire>("repertoire_create", { name, color });
}

export function repertoireRename(
  repertoireId: number,
  newName: string,
): Promise<IpcResult<void>> {
  return callCommand<void>("repertoire_rename", { repertoireId, newName });
}

export function repertoireDelete(
  repertoireId: number,
): Promise<IpcResult<void>> {
  return callCommand<void>("repertoire_delete", { repertoireId });
}

export function repertoireImportPgn(
  request: RepertoireImportRequest,
): Promise<IpcResult<RepertoireImportReportDto>> {
  return callCommand<RepertoireImportReportDto>("repertoire_import_pgn", {
    request,
  });
}

export function repertoireTree(
  repertoireId: number,
  rootFen?: string | null,
  maxDepth?: number | null,
): Promise<IpcResult<RepertoireTreeNode>> {
  return callCommand<RepertoireTreeNode>("repertoire_tree", {
    repertoireId,
    rootFen: rootFen ?? null,
    maxDepth: maxDepth ?? null,
  });
}

export function repertoirePlayMove(
  request: PlayRepertoireMoveRequest,
): Promise<IpcResult<PlayedRepertoireMove>> {
  return callCommand<PlayedRepertoireMove>("repertoire_play_move", { request });
}

export function repertoireSetPreferred(
  moveId: number,
  isPreferred: boolean,
): Promise<IpcResult<void>> {
  return callCommand<void>("repertoire_set_preferred", {
    moveId,
    isPreferred,
  });
}

export function repertoireSetNote(
  moveId: number,
  note: string | null,
): Promise<IpcResult<void>> {
  return callCommand<void>("repertoire_set_note", { moveId, note });
}

export function repertoireDeleteMove(moveId: number): Promise<IpcResult<void>> {
  return callCommand<void>("repertoire_delete_move", { moveId });
}

export function repertoireCompareGame(
  gameId: number,
  repertoireId: number,
): Promise<IpcResult<GameRepertoireComparison>> {
  return callCommand<GameRepertoireComparison>("repertoire_compare_game", {
    gameId,
    repertoireId,
  });
}

export function repertoireStats(
  repertoireId: number,
): Promise<IpcResult<RepertoireStats>> {
  return callCommand<RepertoireStats>("repertoire_stats", { repertoireId });
}

export function puzzlesList(
  status?: PuzzleStatus | null,
): Promise<IpcResult<PuzzleRecord[]>> {
  return callCommand<PuzzleRecord[]>("puzzles_list", {
    status: status ?? null,
  });
}

export function puzzlesDailyQueue(
  todayIso?: string | null,
  newLimit?: number | null,
): Promise<IpcResult<QueuedPuzzle[]>> {
  return callCommand<QueuedPuzzle[]>("puzzles_daily_queue", {
    todayIso: todayIso ?? null,
    newLimit: newLimit ?? null,
  });
}

export function puzzlesRecordAttempt(
  request: RecordPuzzleAttemptRequest,
): Promise<IpcResult<AttemptResult>> {
  return callCommand<AttemptResult>("puzzles_record_attempt", { request });
}

export function puzzlesStats(): Promise<IpcResult<PuzzleStats>> {
  return callCommand<PuzzleStats>("puzzles_stats");
}

export function puzzlesGet(puzzleId: number): Promise<IpcResult<PuzzleRecord>> {
  return callCommand<PuzzleRecord>("puzzles_get", { puzzleId });
}

// ---------------------------------------------------------------------------
// Tablebase & vision/OCR (11)
// ---------------------------------------------------------------------------

export function tablebaseScan(
  dirPath: string,
): Promise<IpcResult<TablebaseStatus>> {
  return callCommand<TablebaseStatus>("tablebase_scan", { dirPath });
}

export function tablebaseProbe(
  fen: string,
): Promise<IpcResult<TablebaseProbeOutcome>> {
  return callCommand<TablebaseProbeOutcome>("tablebase_probe", { fen });
}

export function tablebaseBestMoves(
  fen: string,
): Promise<IpcResult<TablebaseBestMovesOutcome>> {
  return callCommand<TablebaseBestMovesOutcome>("tablebase_best_moves", {
    fen,
  });
}

export function tablebaseGuidance(): Promise<IpcResult<TablebaseGuidanceDto>> {
  return callCommand<TablebaseGuidanceDto>("tablebase_guidance");
}

export function visionLoadTraineddata(): Promise<IpcResult<TrainedDataDto>> {
  return callCommand<TrainedDataDto>("vision_load_traineddata");
}

export function visionDetectAndRecognize(
  imagePath: string,
  confidenceThreshold?: number | null,
): Promise<IpcResult<VerificationPayload>> {
  return callCommand<VerificationPayload>("vision_detect_and_recognize", {
    imagePath,
    confidenceThreshold: confidenceThreshold ?? null,
  });
}

export function visionCalibrateStartpos(
  imagePath: string,
  manualQuad?: BoardQuad | null,
): Promise<IpcResult<CalibrationResultDto>> {
  return callCommand<CalibrationResultDto>("vision_calibrate_startpos", {
    imagePath,
    manualQuad: manualQuad ?? null,
  });
}

export function visionManualWarpRecognize(
  imagePath: string,
  quad: BoardQuad,
  confidenceThreshold?: number | null,
): Promise<IpcResult<VerificationPayload>> {
  return callCommand<VerificationPayload>("vision_manual_warp_recognize", {
    imagePath,
    quad,
    confidenceThreshold: confidenceThreshold ?? null,
  });
}

export function visionReconstructMoves(
  request: ReconstructMovesRequest,
): Promise<IpcResult<ReconstructionResult>> {
  return callCommand<ReconstructionResult>("vision_reconstruct_moves", {
    request,
  });
}

export function visionMergeFragments(
  fragments: MoveFragment[],
): Promise<IpcResult<MergedMoveList>> {
  return callCommand<MergedMoveList>("vision_merge_fragments", { fragments });
}

export function visionConfirmAndSave(
  request: VisionConfirmSaveRequest,
): Promise<IpcResult<VisionSaveResultDto>> {
  return callCommand<VisionSaveResultDto>("vision_confirm_and_save", {
    request,
  });
}

// ---------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------

export async function listenSingleInstance(
  handler: (event: SingleInstanceEvent) => void,
): Promise<UnlistenFn | null> {
  if (!isTauriRuntimeAvailable()) {
    return null;
  }
  return listen<SingleInstanceEvent>(SINGLE_INSTANCE_EVENT, (event) => {
    handler(event.payload);
  });
}

export async function listenEngineUpdate(
  handler: (event: EngineUpdateEvent) => void,
): Promise<UnlistenFn | null> {
  if (!isTauriRuntimeAvailable()) {
    return null;
  }
  return listen<EngineUpdateEvent>(ENGINE_UPDATE_EVENT, (event) => {
    handler(event.payload);
  });
}

export async function listenAnalysisProgress(
  handler: (event: AnalysisProgress) => void,
): Promise<UnlistenFn | null> {
  if (!isTauriRuntimeAvailable()) {
    return null;
  }
  return listen<AnalysisProgress>(ANALYSIS_PROGRESS_EVENT, (event) => {
    handler(event.payload);
  });
}
