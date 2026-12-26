// SPDX-License-Identifier: GPL-3.0-or-later

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type { AppError } from "./generated/AppError";
import type { AppHealth } from "./generated/AppHealth";
import type { AppInfo } from "./generated/AppInfo";
import type { AppSettingsDto } from "./generated/AppSettingsDto";
import type { BackupKind } from "./generated/BackupKind";
import type { BackupListEntry } from "./generated/BackupListEntry";
import type { BackupManifest } from "./generated/BackupManifest";
import type { BackupReminderStatus } from "./generated/BackupReminderStatus";
import type { DbIntegrityReport } from "./generated/DbIntegrityReport";
import type { DbStatusDto } from "./generated/DbStatusDto";
import type { ErrorCode } from "./generated/ErrorCode";
import type { LicenceEntry } from "./generated/LicenceEntry";
import type { LicencesBundle } from "./generated/LicencesBundle";
import type { PlatformInfo } from "./generated/PlatformInfo";
import type { PowerSource } from "./generated/PowerSource";
import type { PowerStatus } from "./generated/PowerStatus";
import type { SettingEntryDto } from "./generated/SettingEntryDto";
import type { SingleInstanceEvent } from "./generated/SingleInstanceEvent";
import type { StartupRecoverySummary } from "./generated/StartupRecoverySummary";
import type { ThemeSetting } from "./generated/ThemeSetting";

export type {
  AppError,
  AppHealth,
  AppInfo,
  AppSettingsDto,
  BackupKind,
  BackupListEntry,
  BackupManifest,
  BackupReminderStatus,
  DbIntegrityReport,
  DbStatusDto,
  ErrorCode,
  LicenceEntry,
  LicencesBundle,
  PlatformInfo,
  PowerSource,
  PowerStatus,
  SettingEntryDto,
  SingleInstanceEvent,
  StartupRecoverySummary,
  ThemeSetting,
};

export const SINGLE_INSTANCE_EVENT = "app://single-instance";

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
