// SPDX-License-Identifier: GPL-3.0-or-later

import {
  open as openDialog,
  save as saveDialog,
} from "@tauri-apps/plugin-dialog";
import { useCallback, useEffect, useId, useRef, useState } from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AnalysisProfile,
  type AppError,
  type AppHealth,
  type AppInfo,
  type BackupListEntry,
  type ClbackupManifest,
  type ClbackupVerifyDto,
  clbackupCreate,
  clbackupRestore,
  clbackupVerify,
  createBackup,
  type DbIntegrityReport,
  type DbStatusDto,
  type EngineStatusDto,
  type ExportJsonResultDto,
  type ExportMode,
  type ExportPgnResultDto,
  engineReconfigure,
  engineStart,
  engineStatus,
  engineStop,
  fetchAppHealth,
  fetchAppInfo,
  fetchBackups,
  fetchDbStatus,
  fetchLicences,
  fetchPlatformInfo,
  fetchSetting,
  type Identity,
  identitiesAdd,
  identitiesDelete,
  identitiesList,
  identitiesRematch,
  identitiesUpdate,
  isTauriRuntimeAvailable,
  type LicencesBundle,
  libraryExportJson,
  type PlatformInfo,
  pgnExportCollection,
  runDbIntegrityCheck,
  type TablebaseGuidanceDto,
  type TablebaseStatus,
  tablebaseGuidance,
  tablebaseScan,
  updateSetting,
} from "../../lib/ipc";
import {
  getSoundSettings,
  playSound,
  prefersReducedMotion,
  setSoundMuted,
  setSoundVolume,
} from "../../lib/sounds";
import { BOARD_THEMES, useTheme } from "../../lib/theme";

type SettingsTabId =
  "general" | "identities" | "engine" | "tablebase" | "thresholds" | "clbackup";

const SETTINGS_TABS: ReadonlyArray<{ id: SettingsTabId; label: string }> = [
  { id: "general", label: "General & Diagnostics" },
  { id: "identities", label: "Identities" },
  { id: "engine", label: "Engine" },
  { id: "tablebase", label: "Syzygy Tablebases" },
  { id: "thresholds", label: "Classification & Time Trouble" },
  { id: "clbackup", label: "Backup & Export (.clbackup)" },
];

const DEFAULT_CLASSIFICATION_CONFIG = {
  classifier_version: 1,
  book_max_loss: 0.05,
  brilliant_max_loss: 0.02,
  brilliant_min_sacrifice_points: 2,
  brilliant_min_expected_score: 0.5,
  brilliant_max_non_sac_expected_score: 0.95,
  great_min_gap: 0.15,
  band_losing_upper: 0.35,
  band_winning_lower: 0.65,
  missed_win_min_best: 0.8,
  missed_win_max_played: 0.65,
  missed_win_min_loss: 0.15,
  missed_opportunity_prev_loss: 0.1,
  best_max_loss: 0.002,
  excellent_max_loss: 0.02,
  good_max_loss: 0.05,
  inaccuracy_max_loss: 0.1,
  mistake_max_loss: 0.2,
};

const DEFAULT_TIME_TROUBLE_CONFIG = {
  threshold_fraction: 0.1,
  threshold_min_ms: 20_000,
  very_fast_blunder_ms: 2_000,
  long_think_ratio: 0.15,
  long_think_min_ms: null,
};

function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 1024) {
    return `${Math.max(0, Math.round(bytes))} B`;
  }
  const kib = bytes / 1024;
  if (kib < 1024) {
    return `${kib.toFixed(1)} KiB`;
  }
  return `${(kib / 1024).toFixed(2)} MiB`;
}

const KEYBOARD_SHORTCUTS = [
  { keys: "← / →", label: "Previous / next move" },
  { keys: "Home / End", label: "Start / end of game" },
  { keys: "F", label: "Flip board" },
  { keys: "E", label: "Toggle engine" },
  { keys: "Esc", label: "Return to game" },
  { keys: "Ctrl+V", label: "Paste PGN" },
];

type LoadState<T> =
  | { status: "loading" }
  | { status: "ready"; data: T }
  | { status: "error"; error: AppError };

interface DiagnosticsSnapshot {
  appInfo: AppInfo | null;
  health: AppHealth | null;
  platform: PlatformInfo | null;
  errors: AppError[];
}

export function SettingsScreen() {
  const idPrefix = useId();
  const { theme, setTheme, themePersistError, boardTheme, setBoardTheme } =
    useTheme();
  const [soundMuted, setSoundMutedState] = useState(
    () => getSoundSettings().muted,
  );
  const [soundVolume, setSoundVolumeState] = useState(
    () => getSoundSettings().volume,
  );
  const reducedMotionActive = prefersReducedMotion();
  const [activeTab, setActiveTab] = useState<SettingsTabId>("general");

  // Existing General & Diagnostics state
  const [diagnostics, setDiagnostics] = useState<
    LoadState<DiagnosticsSnapshot>
  >({
    status: "loading",
  });
  const [dbHealth, setDbHealth] = useState<LoadState<DbStatusDto>>({
    status: "loading",
  });
  const [integrity, setIntegrity] = useState<
    | { status: "idle" }
    | { status: "running" }
    | { status: "ready"; data: DbIntegrityReport }
    | { status: "error"; error: AppError }
  >({ status: "idle" });
  const [backups, setBackups] = useState<LoadState<BackupListEntry[]>>({
    status: "loading",
  });
  const [creatingBackup, setCreatingBackup] = useState(false);
  const [backupActionError, setBackupActionError] = useState<AppError | null>(
    null,
  );
  const [backupSuccess, setBackupSuccess] = useState<string | null>(null);
  const [licences, setLicences] = useState<LoadState<LicencesBundle>>({
    status: "loading",
  });
  const [activeLicenceId, setActiveLicenceId] = useState<string>("");

  // Identities tab state
  const [identities, setIdentities] = useState<LoadState<Identity[]> | null>(
    null,
  );
  const [newPlatform, setNewPlatform] = useState("chess.com");
  const [newUsername, setNewUsername] = useState("");
  const [identityError, setIdentityError] = useState<AppError | null>(null);
  const [identityNotice, setIdentityNotice] = useState<string | null>(null);
  const [pendingDeleteIdentityId, setPendingDeleteIdentityId] = useState<
    number | null
  >(null);
  const [editingIdentityId, setEditingIdentityId] = useState<number | null>(
    null,
  );
  const [editIdentityPlatform, setEditIdentityPlatform] = useState("chess.com");
  const [editIdentityUsername, setEditIdentityUsername] = useState("");

  // Engine tab state
  const [engineInfo, setEngineInfo] =
    useState<LoadState<EngineStatusDto> | null>(null);
  const [profilePreset, setProfilePreset] = useState<
    "quick" | "deep" | "maximum" | "custom"
  >("deep");
  const [customLimitType, setCustomLimitType] = useState<
    "nodes" | "depth" | "movetime_ms"
  >("nodes");
  const [customLimitValue, setCustomLimitValue] = useState(2_000_000);
  const [customMultipv, setCustomMultipv] = useState(3);
  const [engineThreads, setEngineThreads] = useState(2);
  const [engineHashMb, setEngineHashMb] = useState(256);
  const [engineCustomPath, setEngineCustomPath] = useState("");
  const [pauseOnBattery, setPauseOnBattery] = useState(false);
  const [engineBusy, setEngineBusy] = useState(false);
  const [engineError, setEngineError] = useState<AppError | null>(null);
  const [engineNotice, setEngineNotice] = useState<string | null>(null);

  // Syzygy Tablebases tab state
  const [tbGuidance, setTbGuidance] =
    useState<LoadState<TablebaseGuidanceDto> | null>(null);
  const [tbDirPath, setTbDirPath] = useState("");
  const [tbStatus, setTbStatus] = useState<TablebaseStatus | null>(null);
  const [tbScanning, setTbScanning] = useState(false);
  const [tbError, setTbError] = useState<AppError | null>(null);
  const [tbNotice, setTbNotice] = useState<string | null>(null);

  // Classification & Time Trouble tab state
  const [classificationJson, setClassificationJson] = useState(() =>
    JSON.stringify(DEFAULT_CLASSIFICATION_CONFIG, null, 2),
  );
  const [timeTroubleJson, setTimeTroubleJson] = useState(() =>
    JSON.stringify(DEFAULT_TIME_TROUBLE_CONFIG, null, 2),
  );
  const [thresholdsError, setThresholdsError] = useState<AppError | null>(null);
  const [thresholdsNotice, setThresholdsNotice] = useState<string | null>(null);
  const [thresholdsSaving, setThresholdsSaving] = useState(false);

  // Full .clbackup & Export tab state
  const [clOutputPath, setClOutputPath] = useState("");
  const [clIncludeScreenshots, setClIncludeScreenshots] = useState(true);
  const [clIncludeRepertoires, setClIncludeRepertoires] = useState(true);
  const [clCreated, setClCreated] = useState<ClbackupManifest | null>(null);
  const [clArchivePath, setClArchivePath] = useState("");
  const [clVerifyResult, setClVerifyResult] =
    useState<ClbackupVerifyDto | null>(null);
  const [clConfirmRestore, setClConfirmRestore] = useState(false);
  const [clBusy, setClBusy] = useState<string | null>(null);
  const [clError, setClError] = useState<AppError | null>(null);
  const [clNotice, setClNotice] = useState<string | null>(null);
  const [pgnExportMode, setPgnExportMode] = useState<ExportMode>("original");
  const [pgnIncludeDeleted, setPgnIncludeDeleted] = useState(false);
  const [pgnExportPath, setPgnExportPath] = useState("");
  const [pgnExportResult, setPgnExportResult] =
    useState<ExportPgnResultDto | null>(null);
  const [jsonIncludeDeleted, setJsonIncludeDeleted] = useState(false);
  const [jsonIncludeEvals, setJsonIncludeEvals] = useState(false);
  const [jsonExportPath, setJsonExportPath] = useState("");
  const [jsonExportResult, setJsonExportResult] =
    useState<ExportJsonResultDto | null>(null);

  const mountedRef = useRef(true);
  const diagnosticsReqRef = useRef(0);
  const dbReqRef = useRef(0);
  const integrityReqRef = useRef(0);
  const backupsReqRef = useRef(0);
  const licencesReqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const loadDiagnostics = useCallback(async () => {
    const reqId = ++diagnosticsReqRef.current;
    setDiagnostics({ status: "loading" });
    const [infoRes, healthRes, platformRes] = await Promise.all([
      fetchAppInfo(),
      fetchAppHealth(),
      fetchPlatformInfo(),
    ]);

    if (!mountedRef.current || reqId !== diagnosticsReqRef.current) {
      return;
    }

    const errors: AppError[] = [];
    if (!infoRes.ok) errors.push(infoRes.error);
    if (!healthRes.ok) errors.push(healthRes.error);
    if (!platformRes.ok) errors.push(platformRes.error);

    if (!infoRes.ok && !healthRes.ok && !platformRes.ok) {
      setDiagnostics({ status: "error", error: infoRes.error });
      return;
    }

    setDiagnostics({
      status: "ready",
      data: {
        appInfo: infoRes.ok ? infoRes.data : null,
        health: healthRes.ok ? healthRes.data : null,
        platform: platformRes.ok ? platformRes.data : null,
        errors,
      },
    });
  }, []);

  const loadLicences = useCallback(async () => {
    const reqId = ++licencesReqRef.current;
    setLicences({ status: "loading" });
    const result = await fetchLicences();
    if (!mountedRef.current || reqId !== licencesReqRef.current) {
      return;
    }
    if (!result.ok) {
      setLicences({ status: "error", error: result.error });
      return;
    }
    setLicences({ status: "ready", data: result.data });
    setActiveLicenceId((current) => {
      if (result.data.entries.some((entry) => entry.id === current)) {
        return current;
      }
      return result.data.entries[0]?.id ?? "";
    });
  }, []);

  const loadDbStatus = useCallback(async () => {
    const reqId = ++dbReqRef.current;
    setDbHealth({ status: "loading" });
    const result = await fetchDbStatus();
    if (!mountedRef.current || reqId !== dbReqRef.current) {
      return;
    }
    if (!result.ok) {
      setDbHealth({ status: "error", error: result.error });
      return;
    }
    setDbHealth({ status: "ready", data: result.data });
  }, []);

  const handleIntegrityCheck = useCallback(async () => {
    const reqId = ++integrityReqRef.current;
    setIntegrity({ status: "running" });
    const result = await runDbIntegrityCheck();
    if (!mountedRef.current || reqId !== integrityReqRef.current) {
      return;
    }
    if (!result.ok) {
      setIntegrity({ status: "error", error: result.error });
      return;
    }
    setIntegrity({ status: "ready", data: result.data });
  }, []);

  const loadBackups = useCallback(async () => {
    const reqId = ++backupsReqRef.current;
    setBackups({ status: "loading" });
    const result = await fetchBackups();
    if (!mountedRef.current || reqId !== backupsReqRef.current) {
      return;
    }
    if (!result.ok) {
      setBackups({ status: "error", error: result.error });
      return;
    }
    setBackups({ status: "ready", data: result.data });
  }, []);

  const handleCreateBackup = useCallback(async () => {
    setCreatingBackup(true);
    setBackupActionError(null);
    setBackupSuccess(null);
    const result = await createBackup();
    if (!mountedRef.current) {
      return;
    }
    setCreatingBackup(false);
    if (!result.ok) {
      setBackupActionError(result.error);
      return;
    }
    setBackupSuccess(`Verified backup created: ${result.data.file_name}`);
    void loadBackups();
    void loadDbStatus();
  }, [loadBackups, loadDbStatus]);

  useEffect(() => {
    void loadDiagnostics();
    void loadDbStatus();
    void loadBackups();
    void loadLicences();
  }, [loadDiagnostics, loadDbStatus, loadBackups, loadLicences]);

  // Lazy tab loaders so initial General tab never invokes extra IPC commands.
  const loadIdentities = useCallback(async () => {
    setIdentities({ status: "loading" });
    const res = await identitiesList();
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setIdentities({ status: "error", error: res.error });
      return;
    }
    setIdentities({ status: "ready", data: res.data });
  }, []);

  const loadEngineTab = useCallback(async () => {
    setEngineInfo({ status: "loading" });
    const [statusRes, batteryRes] = await Promise.all([
      engineStatus(),
      fetchSetting("pause_on_battery"),
    ]);
    if (!mountedRef.current) {
      return;
    }
    if (batteryRes.ok) {
      try {
        setPauseOnBattery(JSON.parse(batteryRes.data.value_json) === true);
      } catch {
        // Leave default false if unreadable.
      }
    }
    if (!statusRes.ok) {
      setEngineInfo({ status: "error", error: statusRes.error });
      return;
    }
    setEngineInfo({ status: "ready", data: statusRes.data });
  }, []);

  const loadTablebaseTab = useCallback(async () => {
    setTbGuidance({ status: "loading" });
    const res = await tablebaseGuidance();
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setTbGuidance({ status: "error", error: res.error });
      return;
    }
    setTbGuidance({ status: "ready", data: res.data });
  }, []);

  const loadThresholdsTab = useCallback(async () => {
    const [clsRes, ttRes] = await Promise.all([
      fetchSetting("classification_config"),
      fetchSetting("time_trouble_config"),
    ]);
    if (!mountedRef.current) {
      return;
    }
    if (clsRes.ok) {
      try {
        setClassificationJson(
          JSON.stringify(JSON.parse(clsRes.data.value_json), null, 2),
        );
      } catch {
        setClassificationJson(clsRes.data.value_json);
      }
    }
    if (ttRes.ok) {
      try {
        setTimeTroubleJson(
          JSON.stringify(JSON.parse(ttRes.data.value_json), null, 2),
        );
      } catch {
        setTimeTroubleJson(ttRes.data.value_json);
      }
    }
  }, []);

  useEffect(() => {
    if (activeTab === "identities" && identities === null) {
      void loadIdentities();
    } else if (activeTab === "engine" && engineInfo === null) {
      void loadEngineTab();
    } else if (activeTab === "tablebase" && tbGuidance === null) {
      void loadTablebaseTab();
    } else if (activeTab === "thresholds") {
      void loadThresholdsTab();
    }
  }, [
    activeTab,
    identities,
    engineInfo,
    tbGuidance,
    loadIdentities,
    loadEngineTab,
    loadTablebaseTab,
    loadThresholdsTab,
  ]);

  const handleAddIdentity = useCallback(async () => {
    const trimmedUser = newUsername.trim();
    const trimmedPlat = newPlatform.trim();
    if (!trimmedPlat || !trimmedUser) {
      setIdentityError({
        code: "INVALID_INPUT",
        message: "Enter both a platform and a username.",
        detail: null,
        recovery: "Select a platform and enter your account username.",
      });
      return;
    }
    setIdentityError(null);
    setIdentityNotice(null);
    const res = await identitiesAdd(trimmedPlat, trimmedUser);
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setIdentityError(res.error);
      return;
    }
    setNewUsername("");
    const rematchRes = await identitiesRematch();
    const extra = rematchRes.ok
      ? ` Re-matched ${rematchRes.data.games_updated} game(s) and created ${rematchRes.data.puzzles_created} puzzle(s).`
      : "";
    setIdentityNotice(
      `Added identity ${res.data.username} (${res.data.platform}).${extra}`,
    );
    window.dispatchEvent(new CustomEvent("chesslab:identities-changed"));
    void loadIdentities();
  }, [newPlatform, newUsername, loadIdentities]);

  const handleSaveIdentityEdit = useCallback(
    async (id: number) => {
      const trimmedUser = editIdentityUsername.trim();
      const trimmedPlat = editIdentityPlatform.trim();
      if (!trimmedPlat || !trimmedUser) {
        setIdentityError({
          code: "INVALID_INPUT",
          message: "Enter both a platform and a username.",
          detail: null,
          recovery: "Select a platform and enter your account username.",
        });
        return;
      }
      setIdentityError(null);
      setIdentityNotice(null);
      const res = await identitiesUpdate(id, trimmedPlat, trimmedUser);
      if (!mountedRef.current) {
        return;
      }
      if (!res.ok) {
        setIdentityError(res.error);
        return;
      }
      setEditingIdentityId(null);
      const rematchRes = await identitiesRematch();
      const extra = rematchRes.ok
        ? ` Re-matched ${rematchRes.data.games_updated} game(s) and created ${rematchRes.data.puzzles_created} puzzle(s).`
        : "";
      setIdentityNotice(
        `Updated identity to ${res.data.username} (${res.data.platform}).${extra}`,
      );
      window.dispatchEvent(new CustomEvent("chesslab:identities-changed"));
      void loadIdentities();
    },
    [editIdentityPlatform, editIdentityUsername, loadIdentities],
  );

  const handleDeleteIdentity = useCallback(
    async (id: number) => {
      setIdentityError(null);
      setIdentityNotice(null);
      const res = await identitiesDelete(id);
      if (!mountedRef.current) {
        return;
      }
      setPendingDeleteIdentityId(null);
      if (!res.ok) {
        setIdentityError(res.error);
        return;
      }
      setIdentityNotice("Identity removed and existing games re-matched.");
      window.dispatchEvent(new CustomEvent("chesslab:identities-changed"));
      void loadIdentities();
    },
    [loadIdentities],
  );

  const handleBatteryToggle = useCallback(async (enabled: boolean) => {
    setPauseOnBattery(enabled);
    setEngineError(null);
    setEngineNotice(null);
    const res = await updateSetting(
      "pause_on_battery",
      JSON.stringify(enabled),
    );
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok) {
      setPauseOnBattery(!enabled);
      setEngineError(res.error);
      return;
    }
    setEngineNotice(`Pause on battery ${enabled ? "enabled" : "disabled"}.`);
  }, []);

  const handlePickEngineBinary = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    const picked = await openDialog({ multiple: false });
    if (typeof picked === "string") {
      setEngineCustomPath(picked);
    }
  }, []);

  const handleEngineControl = useCallback(
    async (action: "start" | "stop" | "restart" | "reconfigure") => {
      setEngineBusy(true);
      setEngineError(null);
      setEngineNotice(null);

      if (action === "stop") {
        const res = await engineStop();
        if (!mountedRef.current) return;
        setEngineBusy(false);
        if (!res.ok) {
          setEngineError(res.error);
          return;
        }
        setEngineNotice("Engine stopped.");
        void loadEngineTab();
        return;
      }

      if (action === "restart") {
        await engineStop();
        const startRes = await engineStart({
          binary_path: engineCustomPath.trim() || null,
          threads: engineThreads,
          hash_mb: engineHashMb,
          syzygy_path: tbDirPath.trim() || null,
        });
        if (!mountedRef.current) return;
        setEngineBusy(false);
        if (!startRes.ok) {
          setEngineError(startRes.error);
          return;
        }
        setEngineNotice(`Engine restarted: ${startRes.data.id_name}`);
        void loadEngineTab();
        return;
      }

      if (action === "start") {
        const startRes = await engineStart({
          binary_path: engineCustomPath.trim() || null,
          threads: engineThreads,
          hash_mb: engineHashMb,
          syzygy_path: tbDirPath.trim() || null,
        });
        if (!mountedRef.current) return;
        setEngineBusy(false);
        if (!startRes.ok) {
          setEngineError(startRes.error);
          return;
        }
        setEngineNotice(`Engine started: ${startRes.data.id_name}`);
        void loadEngineTab();
        return;
      }

      const reconfRes = await engineReconfigure({
        threads: engineThreads,
        hash_mb: engineHashMb,
        syzygy_path: tbDirPath.trim() || null,
        show_wdl: true,
      });
      if (!mountedRef.current) return;
      setEngineBusy(false);
      if (!reconfRes.ok) {
        setEngineError(reconfRes.error);
        return;
      }
      setEngineNotice("Engine options reconfigured live.");
      void loadEngineTab();
    },
    [engineCustomPath, engineThreads, engineHashMb, tbDirPath, loadEngineTab],
  );

  const handleSaveEnginePrefs = useCallback(async () => {
    setEngineError(null);
    setEngineNotice(null);
    const profilePayload: AnalysisProfile =
      profilePreset === "custom"
        ? {
            profile: "custom",
            limit: { type: customLimitType, value: customLimitValue },
            multipv: customMultipv,
          }
        : { profile: profilePreset };

    const results = await Promise.all([
      updateSetting("engine_profile", JSON.stringify(profilePayload)),
      updateSetting("engine_threads", JSON.stringify(engineThreads)),
      updateSetting("engine_hash_mb", JSON.stringify(engineHashMb)),
      updateSetting(
        "engine_custom_path",
        JSON.stringify(engineCustomPath.trim() || null),
      ),
    ]);
    if (!mountedRef.current) {
      return;
    }
    const failed = results.find((r) => !r.ok);
    if (failed && !failed.ok) {
      setEngineError(failed.error);
      return;
    }
    setEngineNotice("Engine preferences saved.");
  }, [
    profilePreset,
    customLimitType,
    customLimitValue,
    customMultipv,
    engineThreads,
    engineHashMb,
    engineCustomPath,
  ]);

  const handlePickTablebaseDir = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    const picked = await openDialog({ directory: true, multiple: false });
    if (typeof picked === "string") {
      setTbDirPath(picked);
    }
  }, []);

  const handleScanTablebase = useCallback(async () => {
    const trimmed = tbDirPath.trim();
    if (!trimmed) {
      setTbError({
        code: "PATH_INVALID",
        message: "Choose or enter a local Syzygy folder path first.",
        detail: null,
        recovery:
          "Click Browse folder or paste the directory containing .rtbw/.rtbz files.",
      });
      return;
    }
    setTbScanning(true);
    setTbError(null);
    setTbNotice(null);
    const res = await tablebaseScan(trimmed);
    if (!mountedRef.current) {
      return;
    }
    setTbScanning(false);
    if (!res.ok) {
      setTbError(res.error);
      return;
    }
    setTbStatus(res.data);
    if (res.data.enabled) {
      const persistRes = await updateSetting(
        "syzygy_path",
        JSON.stringify(res.data.path),
      );
      if (mountedRef.current && !persistRes.ok) {
        setTbNotice(
          `Loaded ${res.data.wdl_file_count} WDL / ${res.data.dtz_file_count} DTZ file(s) for this session (note: persisting syzygy_path returned ${persistRes.error.code}).`,
        );
      } else {
        setTbNotice(
          `Tablebases enabled: ${res.data.wdl_file_count} WDL, ${res.data.dtz_file_count} DTZ file(s).`,
        );
      }
    }
  }, [tbDirPath]);

  const handleSaveThreshold = useCallback(
    async (
      key: "classification_config" | "time_trouble_config",
      rawJson: string,
    ) => {
      setThresholdsError(null);
      setThresholdsNotice(null);
      let parsed: unknown;
      try {
        parsed = JSON.parse(rawJson);
      } catch (err) {
        setThresholdsError({
          code: "SETTINGS_INVALID_VALUE",
          message: `Invalid JSON for ${key}.`,
          detail: err instanceof Error ? err.message : null,
          recovery: "Fix the JSON syntax or click Reset to defaults.",
        });
        return;
      }
      setThresholdsSaving(true);
      const res = await updateSetting(key, JSON.stringify(parsed));
      if (!mountedRef.current) {
        return;
      }
      setThresholdsSaving(false);
      if (!res.ok) {
        setThresholdsError(res.error);
        return;
      }
      setThresholdsNotice(`Saved ${key} to local SQLite settings.`);
    },
    [],
  );

  const handlePickSavePath = useCallback(
    async (defaultName: string, ext: string, setter: (val: string) => void) => {
      if (!isTauriRuntimeAvailable()) {
        return;
      }
      const picked = await saveDialog({
        defaultPath: defaultName,
        filters: [{ name: ext.toUpperCase(), extensions: [ext] }],
      });
      if (typeof picked === "string") {
        setter(picked);
      }
    },
    [],
  );

  const handlePickOpenArchive = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    const picked = await openDialog({
      multiple: false,
      filters: [{ name: "CHESSLAB backup", extensions: ["clbackup", "zip"] }],
    });
    if (typeof picked === "string") {
      setClArchivePath(picked);
      setClVerifyResult(null);
      setClConfirmRestore(false);
    }
  }, []);

  const handleClbackupCreate = useCallback(async () => {
    if (!clOutputPath.trim()) {
      setClError({
        code: "BACKUP_PATH_INVALID",
        message: "Choose an output path for the .clbackup archive.",
        detail: null,
        recovery:
          "Click Save as or type a destination path ending in .clbackup.",
      });
      return;
    }
    setClBusy("create");
    setClError(null);
    setClNotice(null);
    const res = await clbackupCreate({
      output_path: clOutputPath.trim(),
      include_screenshots: clIncludeScreenshots,
      include_repertoires: clIncludeRepertoires,
    });
    if (!mountedRef.current) return;
    setClBusy(null);
    if (!res.ok) {
      setClError(res.error);
      return;
    }
    setClCreated(res.data);
    setClNotice(
      `Created verified .clbackup archive (${res.data.schema_version} schema, ${formatBytes(res.data.db_size_bytes)} DB).`,
    );
    void loadDbStatus();
  }, [clOutputPath, clIncludeScreenshots, clIncludeRepertoires, loadDbStatus]);

  const handleClbackupVerify = useCallback(async () => {
    if (!clArchivePath.trim()) {
      setClError({
        code: "BACKUP_PATH_INVALID",
        message: "Choose a .clbackup archive to verify.",
        detail: null,
        recovery: "Browse for a backup archive before verifying.",
      });
      return;
    }
    setClBusy("verify");
    setClError(null);
    setClNotice(null);
    const res = await clbackupVerify(clArchivePath.trim());
    if (!mountedRef.current) return;
    setClBusy(null);
    if (!res.ok) {
      setClVerifyResult(null);
      setClError(res.error);
      return;
    }
    setClVerifyResult(res.data);
    setClNotice(
      `Archive verified: ${res.data.entry_count} entries, schema v${res.data.schema_version}.`,
    );
  }, [clArchivePath]);

  const handleClbackupRestore = useCallback(async () => {
    if (!clArchivePath.trim()) {
      return;
    }
    setClBusy("restore");
    setClError(null);
    setClNotice(null);
    const res = await clbackupRestore(clArchivePath.trim());
    if (!mountedRef.current) return;
    setClBusy(null);
    setClConfirmRestore(false);
    if (!res.ok) {
      setClError(res.error);
      return;
    }
    setClNotice(
      `Restore complete (reopened: ${String(res.data.db_reopened)}). Safety backup: ${res.data.safety_backup_file_name ?? "none"}.`,
    );
    void loadDbStatus();
    void loadBackups();
  }, [clArchivePath, loadDbStatus, loadBackups]);

  const handleExportPgn = useCallback(async () => {
    setClBusy("pgn");
    setClError(null);
    const res = await pgnExportCollection({
      mode: pgnExportMode,
      includeDeleted: pgnIncludeDeleted,
      outputPath: pgnExportPath.trim() || null,
    });
    if (!mountedRef.current) return;
    setClBusy(null);
    if (!res.ok) {
      setClError(res.error);
      return;
    }
    setPgnExportResult(res.data);
    setClNotice(
      `Exported ${res.data.game_count} game(s) to PGN${res.data.written_path ? ` (${res.data.written_path})` : ""}.`,
    );
  }, [pgnExportMode, pgnIncludeDeleted, pgnExportPath]);

  const handleExportJson = useCallback(async () => {
    setClBusy("json");
    setClError(null);
    const res = await libraryExportJson({
      includeDeleted: jsonIncludeDeleted,
      includeEngineEvals: jsonIncludeEvals,
      outputPath: jsonExportPath.trim() || null,
    });
    if (!mountedRef.current) return;
    setClBusy(null);
    if (!res.ok) {
      setClError(res.error);
      return;
    }
    setJsonExportResult(res.data);
    setClNotice(
      `Exported JSON snapshot (${formatBytes(res.data.byte_length)})${res.data.written_path ? ` to ${res.data.written_path}` : ""}.`,
    );
  }, [jsonIncludeDeleted, jsonIncludeEvals, jsonExportPath]);

  const activeLicence =
    licences.status === "ready"
      ? (licences.data.entries.find((entry) => entry.id === activeLicenceId) ??
        licences.data.entries[0] ??
        null)
      : null;

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Settings</h1>
          <p className="screen-subtitle">
            Appearance, identities, Stockfish engine options, Syzygy tablebases,
            thresholds, .clbackup backups, diagnostics, and offline licences.
          </p>
        </div>
        <span className="pill pill--ok">Local-only</span>
      </header>

      <div className="tab-bar" role="tablist" aria-label="Settings sections">
        {SETTINGS_TABS.map((tab) => (
          <button
            key={tab.id}
            type="button"
            role="tab"
            className="tab-btn"
            aria-selected={activeTab === tab.id}
            onClick={() => setActiveTab(tab.id)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      {/* TAB 1: General & Diagnostics (ALL existing sections preserved verbatim) */}
      {activeTab === "general" && (
        <div
          className="stack-md"
          role="tabpanel"
          aria-label="General & Diagnostics"
        >
          <div className="settings-grid">
            <section className="card" aria-labelledby="appearance-heading">
              <h2 id="appearance-heading" className="card-title">
                Appearance
              </h2>
              <p className="card-text">
                Dark theme is active by default and persisted locally in SQLite
                settings.
              </p>
              {themePersistError && (
                <div style={{ marginTop: 12 }}>
                  <ScreenStateView
                    kind="error"
                    title="Theme could not be saved"
                    message={themePersistError.message}
                    error={themePersistError}
                  />
                </div>
              )}
              <fieldset
                className="btn-group"
                aria-label="Theme selection"
                style={{ marginTop: 14 }}
              >
                <button
                  type="button"
                  className={theme === "dark" ? "btn btn-primary" : "btn"}
                  aria-pressed={theme === "dark"}
                  onClick={() => setTheme("dark")}
                >
                  Dark theme
                </button>
                <button
                  type="button"
                  className={theme === "light" ? "btn btn-primary" : "btn"}
                  aria-pressed={theme === "light"}
                  onClick={() => setTheme("light")}
                >
                  Light theme
                </button>
              </fieldset>

              <fieldset
                aria-label="Board theme selection"
                style={{
                  marginTop: 16,
                  paddingTop: 12,
                  borderTop: "1px solid var(--border-subtle)",
                  borderLeft: "none",
                  borderRight: "none",
                  borderBottom: "none",
                }}
              >
                <legend
                  className="form-label"
                  style={{ marginBottom: 8, padding: 0 }}
                >
                  Board theme
                </legend>
                <div className="btn-group" style={{ flexWrap: "wrap" }}>
                  {BOARD_THEMES.map((bt) => (
                    <button
                      key={bt.id}
                      type="button"
                      className={
                        boardTheme === bt.id ? "btn btn-primary" : "btn"
                      }
                      aria-pressed={boardTheme === bt.id}
                      onClick={() => setBoardTheme(bt.id)}
                      style={{
                        display: "inline-flex",
                        alignItems: "center",
                        gap: 8,
                      }}
                    >
                      <span
                        aria-hidden="true"
                        style={{
                          width: 18,
                          height: 18,
                          borderRadius: 4,
                          border: "1px solid rgba(0,0,0,0.25)",
                          background: `conic-gradient(${bt.darkHex} 90deg, ${bt.lightHex} 90deg 180deg, ${bt.darkHex} 180deg 270deg, ${bt.lightHex} 270deg)`,
                          display: "inline-block",
                        }}
                      />
                      <span>{bt.label}</span>
                    </button>
                  ))}
                </div>
              </fieldset>

              <div
                style={{
                  marginTop: 16,
                  paddingTop: 12,
                  borderTop: "1px solid var(--border-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 10,
                }}
              >
                <span className="form-label">Sound &amp; motion</span>
                <div
                  className="inline-row"
                  style={{ flexWrap: "wrap", gap: 12 }}
                >
                  <label className="checkbox-row">
                    <input
                      type="checkbox"
                      checked={!soundMuted}
                      onChange={(e) => {
                        const nextMuted = !e.target.checked;
                        setSoundMutedState(nextMuted);
                        setSoundMuted(nextMuted);
                      }}
                    />
                    <span>Enable move sounds</span>
                  </label>
                  <label
                    htmlFor={`${idPrefix}-sound-volume`}
                    style={{
                      display: "inline-flex",
                      alignItems: "center",
                      gap: 8,
                      fontSize: 12,
                      color: "var(--text-secondary)",
                    }}
                  >
                    <span>Volume ({Math.round(soundVolume * 100)}%)</span>
                    <input
                      id={`${idPrefix}-sound-volume`}
                      type="range"
                      min={0}
                      max={100}
                      step={5}
                      disabled={soundMuted}
                      value={Math.round(soundVolume * 100)}
                      onChange={(e) => {
                        const nextVol = Number(e.target.value) / 100;
                        setSoundVolumeState(nextVol);
                        setSoundVolume(nextVol);
                      }}
                    />
                  </label>
                  <button
                    type="button"
                    className="btn btn-compact"
                    disabled={soundMuted || soundVolume <= 0}
                    onClick={() => playSound("move")}
                  >
                    Test sound
                  </button>
                </div>
                <p className="form-hint" style={{ margin: 0 }}>
                  Sounds are generated offline with your computer&apos;s audio
                  engine — zero copyrighted sound files. Animation status:{" "}
                  {reducedMotionActive
                    ? "Reduced motion enabled (following Windows setting)."
                    : "Smooth 200 ms piece & eval bar transitions enabled."}
                </p>
              </div>
            </section>

            <section className="card" aria-labelledby="shortcuts-heading">
              <h2 id="shortcuts-heading" className="card-title">
                Keyboard Shortcuts
              </h2>
              <p className="card-text" style={{ marginBottom: 12 }}>
                Global non-Escape shortcuts are suppressed while typing inside
                text inputs.
              </p>
              <ul className="kbd-grid">
                {KEYBOARD_SHORTCUTS.map((item) => (
                  <li key={item.keys}>
                    <span>{item.label}</span>
                    <kbd className="shortcut-pill">{item.keys}</kbd>
                  </li>
                ))}
              </ul>
            </section>
          </div>

          <section className="card" aria-labelledby="db-health-heading">
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 12,
                marginBottom: 12,
              }}
            >
              <h2
                id="db-health-heading"
                className="card-title"
                style={{ margin: 0 }}
              >
                Database Health
              </h2>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => void loadDbStatus()}
                >
                  Refresh DB status
                </button>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={
                    integrity.status === "running" ||
                    dbHealth.status !== "ready" ||
                    dbHealth.data.state !== "ready"
                  }
                  onClick={() => void handleIntegrityCheck()}
                >
                  {integrity.status === "running"
                    ? "Checking…"
                    : "Run integrity check"}
                </button>
              </div>
            </div>

            {dbHealth.status === "loading" && (
              <ScreenStateView
                kind="loading"
                title="Reading database status"
                message="Checking SQLite schema version, file size, and backup reminder status."
              />
            )}

            {dbHealth.status === "error" && (
              <ScreenStateView
                kind="error"
                title="Database status unavailable"
                message={dbHealth.error.message}
                error={dbHealth.error}
              />
            )}

            {dbHealth.status === "ready" && (
              <div
                style={{ display: "flex", flexDirection: "column", gap: 14 }}
              >
                {(dbHealth.data.startup_recovery.jobs_requeued > 0 ||
                  dbHealth.data.startup_recovery.runs_marked_partial > 0 ||
                  dbHealth.data.startup_recovery.games_status_synced > 0) && (
                  <ScreenStateView
                    kind="partial"
                    title="Startup recovery ran"
                    message={`Re-queued ${dbHealth.data.startup_recovery.jobs_requeued} interrupted job(s), marked ${dbHealth.data.startup_recovery.runs_marked_partial} run(s) partial, and synced ${dbHealth.data.startup_recovery.games_status_synced} game status row(s).`}
                  />
                )}

                {dbHealth.data.backup_reminder.should_remind && (
                  <ScreenStateView
                    kind="partial"
                    title="Backup reminder"
                    message={
                      dbHealth.data.backup_reminder.days_since_backup !== null
                        ? `Last manual backup was ${dbHealth.data.backup_reminder.days_since_backup} day(s) ago (${dbHealth.data.backup_reminder.games_since_backup} game(s) since backup).`
                        : `${dbHealth.data.backup_reminder.games_since_backup} game(s) added since last backup.`
                    }
                    recovery="Create a verified local backup below to protect your library."
                  />
                )}

                {dbHealth.data.error && (
                  <ScreenStateView
                    kind="error"
                    title="Database unavailable"
                    message={dbHealth.data.error.message}
                    error={dbHealth.data.error}
                  />
                )}

                <dl className="diag-list">
                  <dt>State</dt>
                  <dd>{dbHealth.data.state}</dd>
                  <dt>Schema version</dt>
                  <dd>
                    v{dbHealth.data.schema_version} / v
                    {dbHealth.data.max_schema_version}
                  </dd>
                  <dt>Database size</dt>
                  <dd>{formatBytes(dbHealth.data.db_size_bytes)}</dd>
                  <dt>Active games</dt>
                  <dd>{dbHealth.data.game_count}</dd>
                  <dt>Backup reminder</dt>
                  <dd>
                    {dbHealth.data.backup_reminder.should_remind
                      ? "Recommended"
                      : dbHealth.data.game_count === 0
                        ? "Not needed (0 games)"
                        : "Up to date"}
                  </dd>
                  <dt>Last manual backup</dt>
                  <dd>
                    {dbHealth.data.backup_reminder.last_backup_at ?? "Never"}
                  </dd>
                </dl>

                {integrity.status === "error" && (
                  <ScreenStateView
                    kind="error"
                    title="Integrity check failed"
                    message={integrity.error.message}
                    error={integrity.error}
                  />
                )}

                {integrity.status === "ready" && (
                  <dl
                    className="diag-list"
                    aria-label="Integrity check results"
                  >
                    <dt>Integrity check</dt>
                    <dd>
                      {integrity.data.integrity_ok ? "ok" : "issues detected"}
                    </dd>
                    <dt>Foreign-key errors</dt>
                    <dd>{integrity.data.foreign_key_errors}</dd>
                    <dt>Dangling current_run_id</dt>
                    <dd>{integrity.data.dangling_current_run_ids}</dd>
                    <dt>Checked at</dt>
                    <dd>{integrity.data.checked_at}</dd>
                  </dl>
                )}
              </div>
            )}
          </section>

          <section className="card" aria-labelledby="backups-heading">
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 12,
                marginBottom: 12,
              }}
            >
              <h2
                id="backups-heading"
                className="card-title"
                style={{ margin: 0 }}
              >
                Backups
              </h2>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => void loadBackups()}
                >
                  Refresh backups
                </button>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={
                    creatingBackup ||
                    dbHealth.status !== "ready" ||
                    dbHealth.data.state !== "ready"
                  }
                  onClick={() => void handleCreateBackup()}
                >
                  {creatingBackup ? "Creating…" : "Create backup"}
                </button>
              </div>
            </div>

            {backupSuccess && (
              <div
                className="inline-banner"
                role="status"
                style={{ marginBottom: 12 }}
              >
                <span>{backupSuccess}</span>
              </div>
            )}

            {backupActionError && (
              <div style={{ marginBottom: 12 }}>
                <ScreenStateView
                  kind="error"
                  title="Backup could not be created"
                  message={backupActionError.message}
                  error={backupActionError}
                />
              </div>
            )}

            {backups.status === "loading" && (
              <ScreenStateView
                kind="loading"
                title="Loading local backups"
                message="Scanning ChessLabData/backups manifests safely."
              />
            )}

            {backups.status === "error" && (
              <ScreenStateView
                kind="error"
                title="Backups unavailable"
                message={backups.error.message}
                error={backups.error}
              />
            )}

            {backups.status === "ready" && backups.data.length === 0 && (
              <ScreenStateView
                kind="empty"
                title="No backups yet"
                message="Create a verified local SQLite backup to store a checksummed snapshot in ChessLabData/backups."
              />
            )}

            {backups.status === "ready" && backups.data.length > 0 && (
              <ul className="backup-list" aria-label="Local backups">
                {backups.data.map((entry) => {
                  const manifest = entry.manifest;
                  const gameCount = manifest?.row_counts.games ?? null;
                  return (
                    <li key={entry.manifest_file_name} className="backup-item">
                      <div className="backup-item-header">
                        <span className="mono">{entry.file_name}</span>
                        <div className="btn-group">
                          {manifest && (
                            <span className="shortcut-pill">
                              {manifest.kind}
                            </span>
                          )}
                          <span className="state-tag">{entry.status}</span>
                        </div>
                      </div>
                      {manifest ? (
                        <div className="backup-meta">
                          <span>{manifest.created_at}</span>
                          <span>{formatBytes(manifest.size_bytes)}</span>
                          <span title={manifest.sha256}>
                            sha256:{manifest.sha256.slice(0, 12)}
                          </span>
                          <span>
                            {gameCount !== null
                              ? `${gameCount} game(s)`
                              : "games: n/a"}
                          </span>
                        </div>
                      ) : null}
                      {entry.error && (
                        <p className="state-meta" style={{ marginTop: 4 }}>
                          {entry.error}
                        </p>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </section>

          <section className="card" aria-labelledby="diagnostics-heading">
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 12,
                marginBottom: 12,
              }}
            >
              <h2
                id="diagnostics-heading"
                className="card-title"
                style={{ margin: 0 }}
              >
                App, Platform &amp; Health
              </h2>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => void loadDiagnostics()}
              >
                Refresh
              </button>
            </div>

            {diagnostics.status === "loading" && (
              <ScreenStateView
                kind="loading"
                title="Reading local runtime diagnostics"
                message="Querying the local Rust core for application metadata, platform paths, and logging health."
              />
            )}

            {diagnostics.status === "error" && (
              <ScreenStateView
                kind="error"
                title="Diagnostics unavailable"
                message={diagnostics.error.message}
                error={diagnostics.error}
                action={
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => void loadDiagnostics()}
                  >
                    Retry diagnostics
                  </button>
                }
              />
            )}

            {diagnostics.status === "ready" && (
              <div
                style={{ display: "flex", flexDirection: "column", gap: 14 }}
              >
                {diagnostics.data.health?.status === "degraded" && (
                  <ScreenStateView
                    kind="partial"
                    title={
                      !diagnostics.data.health.logging_ready &&
                      diagnostics.data.health.db_status !== "ready"
                        ? "Local logging and database degraded"
                        : !diagnostics.data.health.logging_ready
                          ? "Partial diagnostics or degraded logging"
                          : "Database degraded"
                    }
                    message={
                      !diagnostics.data.health.logging_ready
                        ? (diagnostics.data.health.logging_error ??
                          "Local file logging is degraded.")
                        : (diagnostics.data.health.db_error ??
                          `Database status: ${diagnostics.data.health.db_status}.`)
                    }
                    recovery={
                      !diagnostics.data.health.logging_ready
                        ? "Check permissions on your ChessLabData folder if file logging failed."
                        : "Review Database Health above or restart CHESSLAB after checking ChessLabData."
                    }
                  />
                )}
                {diagnostics.data.errors[0] && (
                  <ScreenStateView
                    kind="partial"
                    title={
                      diagnostics.data.health?.status === "degraded"
                        ? "Partial diagnostics unavailable"
                        : "Partial diagnostics or degraded logging"
                    }
                    message={diagnostics.data.errors[0].message}
                    error={diagnostics.data.errors[0]}
                  />
                )}

                <dl className="diag-list">
                  <dt>Application</dt>
                  <dd>
                    {diagnostics.data.appInfo
                      ? `${diagnostics.data.appInfo.name} ${diagnostics.data.appInfo.version} (${diagnostics.data.appInfo.identifier})`
                      : "Unavailable"}
                  </dd>
                  <dt>Licence</dt>
                  <dd>{diagnostics.data.appInfo?.license ?? "Unavailable"}</dd>
                  <dt>Logging status</dt>
                  <dd>
                    {diagnostics.data.health
                      ? `${diagnostics.data.health.status} (ready: ${String(diagnostics.data.health.logging_ready)}, debug: ${String(diagnostics.data.health.debug_logging)})`
                      : "Unavailable"}
                  </dd>
                  <dt>Platform</dt>
                  <dd>
                    {diagnostics.data.platform
                      ? `${diagnostics.data.platform.os} / ${diagnostics.data.platform.arch}`
                      : "Unavailable"}
                  </dd>
                  <dt>Data folder</dt>
                  <dd>
                    {diagnostics.data.platform?.data_dir ?? "Unavailable"}
                  </dd>
                  <dt>Logs folder</dt>
                  <dd>
                    {diagnostics.data.platform?.logs_dir ?? "Unavailable"}
                  </dd>
                  <dt>Database path</dt>
                  <dd>{diagnostics.data.platform?.db_path ?? "Unavailable"}</dd>
                  <dt>Engine binary</dt>
                  <dd>
                    {diagnostics.data.platform?.stockfish_binary_name ??
                      "Unavailable"}
                  </dd>
                  <dt>Power source</dt>
                  <dd>
                    {diagnostics.data.platform
                      ? `${diagnostics.data.platform.power_status.source}${
                          diagnostics.data.platform.power_status
                            .battery_percent !== null
                            ? ` (${diagnostics.data.platform.power_status.battery_percent}%)`
                            : ""
                        }`
                      : "Unavailable"}
                  </dd>
                </dl>
              </div>
            )}
          </section>

          <section className="card" aria-labelledby="licences-heading">
            <div
              style={{
                display: "flex",
                alignItems: "center",
                justifyContent: "space-between",
                gap: 12,
                marginBottom: 12,
              }}
            >
              <h2
                id="licences-heading"
                className="card-title"
                style={{ margin: 0 }}
              >
                About → Licences
              </h2>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => void loadLicences()}
              >
                Reload notices
              </button>
            </div>

            {licences.status === "loading" && (
              <ScreenStateView
                kind="loading"
                title="Loading bundled licences"
                message="Reading embedded offline licence texts and third-party notices."
              />
            )}

            {licences.status === "error" && (
              <ScreenStateView
                kind="error"
                title="Licences unavailable"
                message={licences.error.message}
                error={licences.error}
                action={
                  <button
                    type="button"
                    className="btn btn-primary"
                    onClick={() => void loadLicences()}
                  >
                    Retry licences
                  </button>
                }
              />
            )}

            {licences.status === "ready" && (
              <div>
                <p className="card-text" style={{ marginBottom: 12 }}>
                  CHESSLAB application licence:{" "}
                  <strong className="mono">{licences.data.app_license}</strong>.
                  All notices below are bundled offline and rendered as plain
                  text.
                </p>
                <div
                  className="licence-tabs"
                  role="tablist"
                  aria-label="Bundled licence documents"
                >
                  {licences.data.entries.map((entry) => (
                    <button
                      key={entry.id}
                      type="button"
                      role="tab"
                      className="licence-tab"
                      aria-selected={activeLicence?.id === entry.id}
                      onClick={() => setActiveLicenceId(entry.id)}
                    >
                      {entry.title}
                    </button>
                  ))}
                </div>
                {activeLicence && (
                  <div role="tabpanel" aria-label={activeLicence.title}>
                    <p className="state-meta">SPDX: {activeLicence.spdx}</p>
                    <pre className="licence-pre">{activeLicence.text}</pre>
                  </div>
                )}
              </div>
            )}
          </section>
        </div>
      )}

      {/* TAB 2: Identities */}
      {activeTab === "identities" && (
        <section
          className="card stack-md"
          role="tabpanel"
          aria-label="Identities"
        >
          <div className="inline-row-between">
            <div>
              <h2 className="card-title" style={{ margin: 0 }}>
                Your Chess Identities
              </h2>
              <p className="form-hint" style={{ marginTop: 4 }}>
                Used during import to identify which colour you played. Games
                without a matching identity stay stored and analysable, excluded
                from personal statistics.
              </p>
            </div>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void loadIdentities()}
            >
              Refresh
            </button>
          </div>

          {identityError && (
            <ScreenStateView
              kind="error"
              title="Identity action failed"
              message={identityError.message}
              error={identityError}
            />
          )}

          {identityNotice && (
            <div className="success-banner" role="status">
              <span>{identityNotice}</span>
            </div>
          )}

          <div className="form-grid">
            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-id-platform`}>
                Platform
              </label>
              <select
                id={`${idPrefix}-id-platform`}
                className="select"
                value={newPlatform}
                onChange={(e) => setNewPlatform(e.target.value)}
              >
                <option value="chess.com">Chess.com</option>
                <option value="lichess">Lichess</option>
                <option value="otb">Over the board</option>
                <option value="other">Other</option>
              </select>
            </div>
            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-id-username`}>
                Username
              </label>
              <input
                id={`${idPrefix}-id-username`}
                type="text"
                className="input"
                placeholder="e.g. my_username"
                value={newUsername}
                onChange={(e) => setNewUsername(e.target.value)}
              />
            </div>
            <div className="form-field" style={{ justifyContent: "flex-end" }}>
              <button
                type="button"
                className="btn btn-primary"
                onClick={() => void handleAddIdentity()}
              >
                Add identity
              </button>
            </div>
          </div>

          {(!identities || identities.status === "loading") && (
            <ScreenStateView
              kind="loading"
              title="Loading identities"
              message="Reading saved player identities from SQLite."
            />
          )}

          {identities?.status === "error" && (
            <ScreenStateView
              kind="error"
              title="Identities unavailable"
              message={identities.error.message}
              error={identities.error}
            />
          )}

          {identities?.status === "ready" && identities.data.length === 0 && (
            <ScreenStateView
              kind="empty"
              title="No identities added yet"
              message="Add your Chess.com, Lichess, or OTB player name so CHESSLAB can detect your side automatically."
            />
          )}

          {identities?.status === "ready" && identities.data.length > 0 && (
            <div className="table-wrap">
              <table className="data-table">
                <thead>
                  <tr>
                    <th>Platform</th>
                    <th>Username</th>
                    <th>Actions</th>
                  </tr>
                </thead>
                <tbody>
                  {identities.data.map((ident) => (
                    <tr key={ident.id}>
                      <td className="mono">
                        {editingIdentityId === ident.id ? (
                          <select
                            className="select"
                            aria-label="Edit identity platform"
                            value={editIdentityPlatform}
                            onChange={(e) =>
                              setEditIdentityPlatform(e.target.value)
                            }
                          >
                            <option value="chess.com">Chess.com</option>
                            <option value="lichess">Lichess</option>
                            <option value="otb">Over the board</option>
                            <option value="other">Other</option>
                          </select>
                        ) : (
                          ident.platform
                        )}
                      </td>
                      <td>
                        {editingIdentityId === ident.id ? (
                          <input
                            type="text"
                            className="input"
                            aria-label="Edit identity username"
                            value={editIdentityUsername}
                            onChange={(e) =>
                              setEditIdentityUsername(e.target.value)
                            }
                          />
                        ) : (
                          <strong>{ident.username}</strong>
                        )}
                      </td>
                      <td>
                        {editingIdentityId === ident.id ? (
                          <div className="btn-group">
                            <button
                              type="button"
                              className="btn btn-compact btn-primary"
                              onClick={() =>
                                void handleSaveIdentityEdit(ident.id)
                              }
                            >
                              Save
                            </button>
                            <button
                              type="button"
                              className="btn btn-compact"
                              onClick={() => setEditingIdentityId(null)}
                            >
                              Cancel
                            </button>
                          </div>
                        ) : pendingDeleteIdentityId === ident.id ? (
                          <div className="btn-group">
                            <button
                              type="button"
                              className="btn btn-compact btn-danger"
                              onClick={() =>
                                void handleDeleteIdentity(ident.id)
                              }
                            >
                              Confirm delete
                            </button>
                            <button
                              type="button"
                              className="btn btn-compact"
                              onClick={() => setPendingDeleteIdentityId(null)}
                            >
                              Cancel
                            </button>
                          </div>
                        ) : (
                          <div className="btn-group">
                            <button
                              type="button"
                              className="btn btn-compact"
                              onClick={() => {
                                setEditingIdentityId(ident.id);
                                setEditIdentityPlatform(ident.platform);
                                setEditIdentityUsername(ident.username);
                              }}
                            >
                              Edit
                            </button>
                            <button
                              type="button"
                              className="btn btn-compact btn-danger"
                              onClick={() =>
                                setPendingDeleteIdentityId(ident.id)
                              }
                            >
                              Delete
                            </button>
                          </div>
                        )}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}

      {/* TAB 3: Engine */}
      {activeTab === "engine" && (
        <section className="card stack-md" role="tabpanel" aria-label="Engine">
          <div className="inline-row-between">
            <div>
              <h2 className="card-title" style={{ margin: 0 }}>
                Stockfish Engine Configuration
              </h2>
              <p className="form-hint" style={{ marginTop: 4 }}>
                One supervised UCI child process managed by Rust. Changing the
                executable runs a handshake verification test.
              </p>
            </div>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => void loadEngineTab()}
            >
              Refresh status
            </button>
          </div>

          {engineError && (
            <ScreenStateView
              kind="error"
              title="Engine action failed"
              message={engineError.message}
              error={engineError}
            />
          )}

          {engineNotice && (
            <div className="success-banner" role="status">
              <span>{engineNotice}</span>
            </div>
          )}

          {engineInfo?.status === "loading" && (
            <ScreenStateView
              kind="loading"
              title="Reading engine status"
              message="Querying the local engine supervisor."
            />
          )}

          {engineInfo?.status === "error" && (
            <ScreenStateView
              kind="error"
              title="Engine status unavailable"
              message={engineInfo.error.message}
              error={engineInfo.error}
            />
          )}

          {engineInfo?.status === "ready" && (
            <dl className="diag-list">
              <dt>State</dt>
              <dd>{engineInfo.data.state}</dd>
              <dt>Binary present</dt>
              <dd>{String(engineInfo.data.binary_exists)}</dd>
              <dt>Binary path</dt>
              <dd>{engineInfo.data.binary_path ?? "Not configured"}</dd>
              {engineInfo.data.info && (
                <>
                  <dt>Engine ID</dt>
                  <dd>
                    {engineInfo.data.info.id_name} (
                    {engineInfo.data.info.engine_version})
                  </dd>
                  <dt>SHA-256</dt>
                  <dd>{engineInfo.data.info.binary_sha256.slice(0, 16)}…</dd>
                </>
              )}
            </dl>
          )}

          <div className="form-grid">
            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-eng-profile`}>
                Analysis profile
              </label>
              <select
                id={`${idPrefix}-eng-profile`}
                className="select"
                value={profilePreset}
                onChange={(e) =>
                  setProfilePreset(
                    e.target.value as "quick" | "deep" | "maximum" | "custom",
                  )
                }
              >
                <option value="quick">Quick (300,000 nodes, MultiPV 2)</option>
                <option value="deep">
                  Deep — default (2M nodes, MultiPV 3)
                </option>
                <option value="maximum">Maximum (12M nodes, MultiPV 4)</option>
                <option value="custom">Custom</option>
              </select>
            </div>

            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-eng-threads`}>
                Threads
              </label>
              <input
                id={`${idPrefix}-eng-threads`}
                type="number"
                min={1}
                max={64}
                className="input"
                value={engineThreads}
                onChange={(e) =>
                  setEngineThreads(Math.max(1, Number(e.target.value) || 1))
                }
              />
            </div>

            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-eng-hash`}>
                Hash (MB)
              </label>
              <input
                id={`${idPrefix}-eng-hash`}
                type="number"
                min={16}
                max={16384}
                step={16}
                className="input"
                value={engineHashMb}
                onChange={(e) =>
                  setEngineHashMb(Math.max(16, Number(e.target.value) || 64))
                }
              />
            </div>

            {profilePreset === "custom" && (
              <>
                <div className="form-field">
                  <label
                    className="form-label"
                    htmlFor={`${idPrefix}-eng-ltype`}
                  >
                    Custom limit type
                  </label>
                  <select
                    id={`${idPrefix}-eng-ltype`}
                    className="select"
                    value={customLimitType}
                    onChange={(e) =>
                      setCustomLimitType(
                        e.target.value as "nodes" | "depth" | "movetime_ms",
                      )
                    }
                  >
                    <option value="nodes">Nodes</option>
                    <option value="depth">Depth</option>
                    <option value="movetime_ms">Move time (ms)</option>
                  </select>
                </div>
                <div className="form-field">
                  <label
                    className="form-label"
                    htmlFor={`${idPrefix}-eng-lval`}
                  >
                    Custom limit value
                  </label>
                  <input
                    id={`${idPrefix}-eng-lval`}
                    type="number"
                    min={1}
                    className="input"
                    value={customLimitValue}
                    onChange={(e) =>
                      setCustomLimitValue(
                        Math.max(1, Number(e.target.value) || 1),
                      )
                    }
                  />
                </div>
                <div className="form-field">
                  <label className="form-label" htmlFor={`${idPrefix}-eng-mpv`}>
                    MultiPV lines (1–8)
                  </label>
                  <input
                    id={`${idPrefix}-eng-mpv`}
                    type="number"
                    min={1}
                    max={8}
                    className="input"
                    value={customMultipv}
                    onChange={(e) =>
                      setCustomMultipv(
                        Math.max(1, Math.min(8, Number(e.target.value) || 1)),
                      )
                    }
                  />
                </div>
              </>
            )}

            <div className="form-field form-field--full">
              <label className="form-label" htmlFor={`${idPrefix}-eng-path`}>
                Custom UCI executable path (optional override)
              </label>
              <div className="inline-row">
                <input
                  id={`${idPrefix}-eng-path`}
                  type="text"
                  className="input mono"
                  style={{ flex: 1 }}
                  placeholder="Leave blank to use bundled Stockfish"
                  value={engineCustomPath}
                  onChange={(e) => setEngineCustomPath(e.target.value)}
                />
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => void handlePickEngineBinary()}
                >
                  Browse executable
                </button>
              </div>
              <span className="form-hint">
                Warning: Only use trusted local UCI binaries. CHESSLAB verifies
                the binary with a uci / uciok handshake before searching.
              </span>
            </div>
          </div>

          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={pauseOnBattery}
              onChange={(e) => void handleBatteryToggle(e.target.checked)}
            />
            <span>
              Pause batch analysis automatically while on battery power
            </span>
          </label>

          <div className="btn-group">
            <button
              type="button"
              className="btn btn-primary"
              disabled={engineBusy}
              onClick={() => void handleEngineControl("start")}
            >
              Start engine
            </button>
            <button
              type="button"
              className="btn"
              disabled={engineBusy}
              onClick={() => void handleEngineControl("stop")}
            >
              Stop engine
            </button>
            <button
              type="button"
              className="btn"
              disabled={engineBusy}
              onClick={() => void handleEngineControl("restart")}
            >
              Restart engine
            </button>
            <button
              type="button"
              className="btn"
              disabled={engineBusy}
              onClick={() => void handleEngineControl("reconfigure")}
            >
              Apply options (reconfigure)
            </button>
            <button
              type="button"
              className="btn"
              disabled={engineBusy}
              onClick={() => void handleSaveEnginePrefs()}
            >
              Save preferences
            </button>
          </div>
        </section>
      )}

      {/* TAB 4: Syzygy Tablebases */}
      {activeTab === "tablebase" && (
        <section
          className="card stack-md"
          role="tabpanel"
          aria-label="Syzygy Tablebases"
        >
          <h2 className="card-title" style={{ margin: 0 }}>
            Local Syzygy Tablebases
          </h2>

          {tbGuidance?.status === "ready" && (
            <div className="inline-banner stack-sm" role="note">
              <div className="inline-row-between" style={{ width: "100%" }}>
                <strong>{tbGuidance.data.summary}</strong>
                <span className="pill pill--ok">
                  Auto-download:{" "}
                  {tbGuidance.data.auto_download_enabled ? "On" : "Off"}
                </span>
              </div>
              <span className="form-hint">
                {tbGuidance.data.manual_download_note}
              </span>
              <div className="table-wrap" style={{ marginTop: 8 }}>
                <table className="data-table">
                  <thead>
                    <tr>
                      <th>Piece set</th>
                      <th>Approximate size</th>
                      <th>Home PC</th>
                      <th>Note</th>
                    </tr>
                  </thead>
                  <tbody>
                    {tbGuidance.data.entries.map((entry) => (
                      <tr key={entry.piece_range}>
                        <td className="mono">{entry.piece_range}</td>
                        <td>{entry.approximate_size}</td>
                        <td>
                          {entry.practical_for_home ? "Yes" : "Impractical"}
                        </td>
                        <td>{entry.note}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          )}

          {tbGuidance?.status === "error" && (
            <ScreenStateView
              kind="error"
              title="Tablebase guidance unavailable"
              message={tbGuidance.error.message}
              error={tbGuidance.error}
            />
          )}

          {tbError && (
            <ScreenStateView
              kind="error"
              title="Tablebase scan failed"
              message={tbError.message}
              error={tbError}
            />
          )}

          {tbNotice && (
            <div className="success-banner" role="status">
              <span>{tbNotice}</span>
            </div>
          )}

          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-tb-path`}>
              Syzygy folder path
            </label>
            <div className="inline-row">
              <input
                id={`${idPrefix}-tb-path`}
                type="text"
                className="input mono"
                style={{ flex: 1 }}
                placeholder="Select folder containing .rtbw and .rtbz files"
                value={tbDirPath}
                onChange={(e) => setTbDirPath(e.target.value)}
              />
              <button
                type="button"
                className="btn"
                onClick={() => void handlePickTablebaseDir()}
              >
                Browse folder
              </button>
              <button
                type="button"
                className="btn btn-primary"
                disabled={tbScanning}
                onClick={() => void handleScanTablebase()}
              >
                {tbScanning ? "Scanning…" : "Scan tablebases"}
              </button>
            </div>
          </div>

          {tbStatus && (
            <div className="stack-md">
              <div className="inline-row">
                <span
                  className={
                    tbStatus.enabled ? "pill pill--ok" : "pill pill--error"
                  }
                >
                  {tbStatus.enabled ? "Enabled" : "Disabled"}
                </span>
                <span className="pill">
                  WDL files: {tbStatus.wdl_file_count}
                </span>
                <span className="pill">
                  DTZ files: {tbStatus.dtz_file_count}
                </span>
                <span className="pill">
                  DTZ status: {tbStatus.dtz_availability}
                </span>
                <span className="pill">Max pieces: {tbStatus.max_pieces}</span>
                {tbStatus.tb_set_id && (
                  <span className="pill mono" title={tbStatus.tb_set_id}>
                    Set ID: {tbStatus.tb_set_id.slice(0, 12)}
                  </span>
                )}
              </div>

              {!tbStatus.enabled && tbStatus.disabled_reason && (
                <div className="error-banner" role="alert">
                  <strong>Disabled:</strong>
                  <span>{tbStatus.disabled_reason}</span>
                </div>
              )}

              {tbStatus.wdl_only && (
                <div className="warning-banner">
                  <strong>WDL only:</strong>
                  <span>
                    DTZ (.rtbz) files are missing; only exact Win/Draw/Loss is
                    available without distance-to-zero conversion counts.
                  </span>
                </div>
              )}

              {tbStatus.piece_sets.length > 0 && (
                <div className="table-wrap">
                  <table className="data-table">
                    <thead>
                      <tr>
                        <th>Pieces</th>
                        <th>WDL files</th>
                        <th>DTZ files</th>
                        <th>Unique materials</th>
                        <th>Missing DTZ</th>
                      </tr>
                    </thead>
                    <tbody>
                      {tbStatus.piece_sets.map((ps) => (
                        <tr key={ps.piece_count}>
                          <td className="mono">{ps.piece_count}</td>
                          <td>{ps.wdl_files}</td>
                          <td>{ps.dtz_files}</td>
                          <td>{ps.unique_materials}</td>
                          <td>{ps.missing_dtz_count}</td>
                        </tr>
                      ))}
                    </tbody>
                  </table>
                </div>
              )}

              {tbStatus.invalid_files.length > 0 && (
                <div className="error-banner">
                  <strong>Invalid tablebase files detected:</strong>
                  <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
                    {tbStatus.invalid_files.map((inv) => (
                      <li key={inv.path} className="mono">
                        {inv.file_name}: {inv.reason}
                      </li>
                    ))}
                  </ul>
                </div>
              )}
            </div>
          )}
        </section>
      )}

      {/* TAB 5: Classification & Time Trouble thresholds */}
      {activeTab === "thresholds" && (
        <section
          className="card stack-md"
          role="tabpanel"
          aria-label="Classification & Time Trouble"
        >
          <h2 className="card-title" style={{ margin: 0 }}>
            Classification &amp; Time Trouble Thresholds
          </h2>
          <p className="card-text">
            Edit versioned classification thresholds and time-trouble cutoffs as
            JSON. Reclassify analysed games afterwards without re-running
            Stockfish.
          </p>

          {thresholdsError && (
            <ScreenStateView
              kind="error"
              title="Threshold could not be saved"
              message={thresholdsError.message}
              error={thresholdsError}
            />
          )}

          {thresholdsNotice && (
            <div className="success-banner" role="status">
              <span>{thresholdsNotice}</span>
            </div>
          )}

          <div className="form-grid">
            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-cls-json`}>
                Classification config JSON
              </label>
              <textarea
                id={`${idPrefix}-cls-json`}
                className="textarea"
                rows={16}
                value={classificationJson}
                onChange={(e) => setClassificationJson(e.target.value)}
              />
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={thresholdsSaving}
                  onClick={() =>
                    void handleSaveThreshold(
                      "classification_config",
                      classificationJson,
                    )
                  }
                >
                  Save classification config
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => {
                    setClassificationJson(
                      JSON.stringify(DEFAULT_CLASSIFICATION_CONFIG, null, 2),
                    );
                    setThresholdsNotice(
                      "Reset classification draft to defaults.",
                    );
                  }}
                >
                  Reset classification defaults
                </button>
              </div>
            </div>

            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-tt-json`}>
                Time trouble config JSON
              </label>
              <textarea
                id={`${idPrefix}-tt-json`}
                className="textarea"
                rows={16}
                value={timeTroubleJson}
                onChange={(e) => setTimeTroubleJson(e.target.value)}
              />
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={thresholdsSaving}
                  onClick={() =>
                    void handleSaveThreshold(
                      "time_trouble_config",
                      timeTroubleJson,
                    )
                  }
                >
                  Save time trouble config
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => {
                    setTimeTroubleJson(
                      JSON.stringify(DEFAULT_TIME_TROUBLE_CONFIG, null, 2),
                    );
                    setThresholdsNotice(
                      "Reset time trouble draft to defaults.",
                    );
                  }}
                >
                  Reset time trouble defaults
                </button>
              </div>
            </div>
          </div>
        </section>
      )}

      {/* TAB 6: Full .clbackup Backup, Verify, Restore & Exports */}
      {activeTab === "clbackup" && (
        <div
          className="stack-md"
          role="tabpanel"
          aria-label="Backup & Export (.clbackup)"
        >
          {clError && (
            <ScreenStateView
              kind="error"
              title="Backup or export failed"
              message={clError.message}
              error={clError}
            />
          )}

          {clNotice && (
            <div className="success-banner" role="status">
              <span>{clNotice}</span>
            </div>
          )}

          <section className="card stack-md">
            <h2 className="card-title" style={{ margin: 0 }}>
              Create Full .clbackup Archive
            </h2>
            <p className="form-hint">
              Creates a checksummed zip containing SQLite database snapshot,
              manifest, and optionally screenshots and repertoire exports. Save
              a copy to another drive regularly.
            </p>
            <div className="inline-row">
              <input
                type="text"
                className="input mono"
                style={{ flex: 1 }}
                aria-label="Output .clbackup path"
                placeholder="Destination path (e.g. chesslab-backup.clbackup)"
                value={clOutputPath}
                onChange={(e) => setClOutputPath(e.target.value)}
              />
              <button
                type="button"
                className="btn"
                onClick={() =>
                  void handlePickSavePath(
                    "chesslab-backup.clbackup",
                    "clbackup",
                    setClOutputPath,
                  )
                }
              >
                Save as…
              </button>
              <button
                type="button"
                className="btn btn-primary"
                disabled={clBusy !== null}
                onClick={() => void handleClbackupCreate()}
              >
                {clBusy === "create" ? "Creating…" : "Create .clbackup"}
              </button>
            </div>
            <div className="inline-row">
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={clIncludeScreenshots}
                  onChange={(e) => setClIncludeScreenshots(e.target.checked)}
                />
                <span>Include screenshots</span>
              </label>
              <label className="checkbox-row">
                <input
                  type="checkbox"
                  checked={clIncludeRepertoires}
                  onChange={(e) => setClIncludeRepertoires(e.target.checked)}
                />
                <span>Include repertoires</span>
              </label>
            </div>
            {clCreated && (
              <dl className="diag-list">
                <dt>Format</dt>
                <dd>
                  {clCreated.format} v{clCreated.archive_version}
                </dd>
                <dt>Schema version</dt>
                <dd>v{clCreated.schema_version}</dd>
                <dt>DB SHA-256</dt>
                <dd>{clCreated.db_sha256.slice(0, 16)}…</dd>
              </dl>
            )}
          </section>

          <section className="card stack-md">
            <h2 className="card-title" style={{ margin: 0 }}>
              Verify &amp; Restore .clbackup Archive
            </h2>
            <div className="inline-row">
              <input
                type="text"
                className="input mono"
                style={{ flex: 1 }}
                aria-label="Archive path to verify or restore"
                placeholder="Select .clbackup archive"
                value={clArchivePath}
                onChange={(e) => {
                  setClArchivePath(e.target.value);
                  setClVerifyResult(null);
                  setClConfirmRestore(false);
                }}
              />
              <button
                type="button"
                className="btn"
                onClick={() => void handlePickOpenArchive()}
              >
                Browse archive…
              </button>
              <button
                type="button"
                className="btn"
                disabled={clBusy !== null}
                onClick={() => void handleClbackupVerify()}
              >
                {clBusy === "verify" ? "Verifying…" : "Verify archive"}
              </button>
            </div>

            {clVerifyResult && (
              <div className="stack-sm">
                <dl className="diag-list">
                  <dt>Entries</dt>
                  <dd>{clVerifyResult.entry_count}</dd>
                  <dt>Schema version</dt>
                  <dd>v{clVerifyResult.schema_version}</dd>
                  <dt>DB size</dt>
                  <dd>{formatBytes(clVerifyResult.db_size_bytes)}</dd>
                  <dt>SHA-256</dt>
                  <dd>{clVerifyResult.db_sha256.slice(0, 16)}…</dd>
                  <dt>Games row count</dt>
                  <dd>{clVerifyResult.row_counts.games ?? 0}</dd>
                </dl>

                {!clConfirmRestore ? (
                  <div>
                    <button
                      type="button"
                      className="btn btn-danger"
                      disabled={clBusy !== null}
                      onClick={() => setClConfirmRestore(true)}
                    >
                      Restore this backup…
                    </button>
                  </div>
                ) : (
                  <div className="warning-banner">
                    <strong>Confirm database restore</strong>
                    <span>
                      CHESSLAB will first take a safety backup of the current
                      database, verify the restored file, swap it atomically,
                      and reopen it live.
                    </span>
                    <div className="btn-group" style={{ marginTop: 6 }}>
                      <button
                        type="button"
                        className="btn btn-danger"
                        disabled={clBusy !== null}
                        onClick={() => void handleClbackupRestore()}
                      >
                        {clBusy === "restore"
                          ? "Restoring…"
                          : "Confirm restore now"}
                      </button>
                      <button
                        type="button"
                        className="btn"
                        onClick={() => setClConfirmRestore(false)}
                      >
                        Cancel
                      </button>
                    </div>
                  </div>
                )}
              </div>
            )}
          </section>

          <section className="card stack-md">
            <div className="inline-row-between">
              <h2 className="card-title" style={{ margin: 0 }}>
                Google Drive Backup (Optional)
              </h2>
              <span className="pill">Not connected</span>
            </div>
            <p className="form-hint" style={{ margin: 0 }}>
              CHESSLAB works completely offline without signing in. When
              configured, this feature uploads only a verified .clbackup archive
              (never your live database), keeps the last 5 backups, uses the
              minimal Google Drive file permission (no billing account needed),
              and stores your sign-in token in Windows Credential Manager.
            </p>
            <div className="btn-group" style={{ flexWrap: "wrap" }}>
              <button type="button" className="btn btn-primary" disabled>
                Connect Google Drive
              </button>
              <button type="button" className="btn" disabled>
                Back up now
              </button>
              <button type="button" className="btn" disabled>
                Restore from Drive
              </button>
              <button type="button" className="btn" disabled>
                Disconnect
              </button>
              <label className="checkbox-row" style={{ marginLeft: 8 }}>
                <input type="checkbox" disabled />
                <span>Weekly automatic backup</span>
              </label>
            </div>
            <p className="form-hint" style={{ margin: 0 }}>
              One-time setup required before connecting: follow the
              plain-English guide in docs/GOOGLE_DRIVE_SETUP.md to create your
              own free Google Desktop OAuth client (never commit secrets to
              GitHub).
            </p>
          </section>

          <section className="card stack-md">
            <h2 className="card-title" style={{ margin: 0 }}>
              PGN &amp; JSON Library Exports
            </h2>
            <div className="form-grid">
              <div className="stack-sm">
                <span className="form-label">Export PGN collection</span>
                <select
                  className="select"
                  aria-label="PGN export mode"
                  value={pgnExportMode}
                  onChange={(e) =>
                    setPgnExportMode(e.target.value as ExportMode)
                  }
                >
                  <option value="original">Original PGNs</option>
                  <option value="annotated">Annotated PGNs</option>
                </select>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={pgnIncludeDeleted}
                    onChange={(e) => setPgnIncludeDeleted(e.target.checked)}
                  />
                  <span>Include recycled games</span>
                </label>
                <div className="inline-row">
                  <input
                    type="text"
                    className="input mono"
                    style={{ flex: 1 }}
                    placeholder="Optional PGN file path"
                    value={pgnExportPath}
                    onChange={(e) => setPgnExportPath(e.target.value)}
                  />
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() =>
                      void handlePickSavePath(
                        "chesslab-export.pgn",
                        "pgn",
                        setPgnExportPath,
                      )
                    }
                  >
                    Save as…
                  </button>
                </div>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={clBusy !== null}
                  onClick={() => void handleExportPgn()}
                >
                  {clBusy === "pgn" ? "Exporting…" : "Export PGN"}
                </button>
                {pgnExportResult && (
                  <span className="form-hint mono">
                    {pgnExportResult.game_count} game(s) exported.
                  </span>
                )}
              </div>

              <div className="stack-sm">
                <span className="form-label">Export JSON snapshot</span>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={jsonIncludeDeleted}
                    onChange={(e) => setJsonIncludeDeleted(e.target.checked)}
                  />
                  <span>Include recycled games</span>
                </label>
                <label className="checkbox-row">
                  <input
                    type="checkbox"
                    checked={jsonIncludeEvals}
                    onChange={(e) => setJsonIncludeEvals(e.target.checked)}
                  />
                  <span>Include cached engine evaluations</span>
                </label>
                <div className="inline-row">
                  <input
                    type="text"
                    className="input mono"
                    style={{ flex: 1 }}
                    placeholder="Optional JSON file path"
                    value={jsonExportPath}
                    onChange={(e) => setJsonExportPath(e.target.value)}
                  />
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() =>
                      void handlePickSavePath(
                        "chesslab-export.json",
                        "json",
                        setJsonExportPath,
                      )
                    }
                  >
                    Save as…
                  </button>
                </div>
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={clBusy !== null}
                  onClick={() => void handleExportJson()}
                >
                  {clBusy === "json" ? "Exporting…" : "Export JSON"}
                </button>
                {jsonExportResult && (
                  <span className="form-hint mono">
                    {formatBytes(jsonExportResult.byte_length)} (schema v
                    {jsonExportResult.export_schema_version}).
                  </span>
                )}
              </div>
            </div>
          </section>
        </div>
      )}
    </div>
  );
}
