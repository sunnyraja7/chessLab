// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from "react";
import type { EngineState } from "../lib/generated/EngineState";
import {
  type AnalysisJob,
  type AnalysisProgress,
  type AppHealth,
  type AppInfo,
  analysisCancel,
  analysisPause,
  analysisQueueList,
  analysisQueueSummary,
  analysisResume,
  type BackupReminderStatus,
  engineStatus,
  isTauriRuntimeAvailable,
  listenAnalysisProgress,
  listenEngineUpdate,
  type QueueSummary,
} from "../lib/ipc";
import { useTheme } from "../lib/theme";

export interface StatusBarProps {
  appInfo: AppInfo | null;
  health: AppHealth | null;
  backupReminder?: BackupReminderStatus | null;
}

function pickPausableJob(jobs: AnalysisJob[]): AnalysisJob | null {
  return (
    jobs.find((j) => j.status === "running") ??
    jobs.find((j) => j.status === "queued") ??
    null
  );
}

function pickResumableJob(jobs: AnalysisJob[]): AnalysisJob | null {
  return jobs.find((j) => j.status === "paused") ?? null;
}

function pickCancellableJob(jobs: AnalysisJob[]): AnalysisJob | null {
  return (
    jobs.find((j) => j.status === "running") ??
    jobs.find((j) => j.status === "paused") ??
    jobs.find((j) => j.status === "queued") ??
    null
  );
}

function formatDurationSeconds(totalSeconds: number): string {
  const safe = Math.max(0, Math.floor(totalSeconds));
  if (safe < 60) {
    return `${safe}s`;
  }
  const hours = Math.floor(safe / 3600);
  const minutes = Math.floor((safe % 3600) / 60);
  const seconds = safe % 60;
  if (hours > 0) {
    return `${hours}h ${minutes}m`;
  }
  return seconds > 0 ? `${minutes}m ${seconds}s` : `${minutes}m`;
}

function formatMeasuredEta(etaSeconds: number | null): string {
  if (etaSeconds === null || !Number.isFinite(etaSeconds) || etaSeconds < 0) {
    return "Calculating…";
  }
  return formatDurationSeconds(etaSeconds);
}

function enginePillClass(state: EngineState | "standby" | "missing"): string {
  switch (state) {
    case "searching":
    case "starting":
    case "configuring":
      return "pill pill--info";
    case "idle":
      return "pill pill--ok";
    case "failed":
    case "missing":
      return "pill pill--error";
    default:
      return "pill";
  }
}

/**
 * Persistent bottom status bar (`docs/SPEC.md` Part 9).
 * Streams live analysis queue progress, engine lifecycle state, backup
 * reminder indicator, offline status, and inline Pause / Resume / Cancel controls.
 */
export function StatusBar({
  appInfo,
  health,
  backupReminder = null,
}: StatusBarProps) {
  const { theme } = useTheme();
  const [summary, setSummary] = useState<QueueSummary | null>(null);
  const [jobs, setJobs] = useState<AnalysisJob[]>([]);
  const [liveProgress, setLiveProgress] = useState<AnalysisProgress | null>(
    null,
  );
  const [engineState, setEngineState] = useState<
    EngineState | "standby" | "missing"
  >("standby");
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const mountedRef = useRef(true);

  const refreshQueue = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    const [summaryRes, listRes] = await Promise.all([
      analysisQueueSummary(),
      analysisQueueList(),
    ]);
    if (!mountedRef.current) {
      return;
    }
    if (summaryRes.ok && summaryRes.data) {
      setSummary(summaryRes.data);
    }
    if (listRes.ok && Array.isArray(listRes.data)) {
      setJobs(listRes.data);
    }
  }, []);

  const refreshEngine = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      setEngineState("standby");
      return;
    }
    const res = await engineStatus();
    if (!mountedRef.current) {
      return;
    }
    if (!res.ok || !res.data) {
      setEngineState("standby");
      return;
    }
    setEngineState(res.data.binary_exists ? res.data.state : "missing");
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void refreshQueue();
    void refreshEngine();

    let unlistenProgress: (() => void) | null = null;
    let unlistenEngine: (() => void) | null = null;

    void listenAnalysisProgress((progress) => {
      if (!mountedRef.current) {
        return;
      }
      setLiveProgress(progress);
      if (
        progress.stage === "completed" ||
        progress.stage === "failed" ||
        progress.stage === "cancelled" ||
        progress.stage === "paused" ||
        progress.stage === "starting"
      ) {
        void refreshQueue();
      }
    })
      .then((fn) => {
        if (!mountedRef.current) {
          fn?.();
        } else {
          unlistenProgress = fn;
        }
      })
      .catch(() => {});

    void listenEngineUpdate((ev) => {
      if (!mountedRef.current) {
        return;
      }
      if (ev.kind === "state_changed" && ev.state) {
        setEngineState(ev.state);
      } else if (ev.kind === "queue_halted") {
        setEngineState("failed");
      }
    })
      .then((fn) => {
        if (!mountedRef.current) {
          fn?.();
        } else {
          unlistenEngine = fn;
        }
      })
      .catch(() => {});

    return () => {
      mountedRef.current = false;
      unlistenProgress?.();
      unlistenEngine?.();
    };
  }, [refreshQueue, refreshEngine]);

  const pausableJob = pickPausableJob(jobs);
  const resumableJob = pickResumableJob(jobs);
  const cancellableJob = pickCancellableJob(jobs);

  const handleQueueAction = useCallback(
    async (action: "pause" | "resume" | "cancel", jobId: number) => {
      setActionBusy(true);
      setActionError(null);
      const res =
        action === "pause"
          ? await analysisPause(jobId)
          : action === "resume"
            ? await analysisResume(jobId)
            : await analysisCancel(jobId);
      if (!mountedRef.current) {
        return;
      }
      setActionBusy(false);
      if (!res.ok) {
        setActionError(`${res.error.code}: ${res.error.message}`);
        return;
      }
      if (action === "cancel" || action === "pause") {
        setLiveProgress(null);
      }
      void refreshQueue();
    },
    [refreshQueue],
  );

  const isActivelyRunning =
    liveProgress !== null &&
    (liveProgress.stage === "starting" || liveProgress.stage === "running");

  const queueDotClass = isActivelyRunning
    ? "status-dot status-dot--ok"
    : (summary?.paused ?? 0) > 0 || (summary?.failed ?? 0) > 0
      ? "status-dot status-dot--warn"
      : "status-dot";

  const healthDotClass =
    health?.status === "ok"
      ? "status-dot status-dot--ok"
      : health?.status === "degraded"
        ? "status-dot status-dot--warn"
        : "status-dot";

  const pct =
    isActivelyRunning && liveProgress.total_plies > 0
      ? Math.min(
          100,
          Math.max(
            0,
            Math.round(
              (liveProgress.done_plies / liveProgress.total_plies) * 100,
            ),
          ),
        )
      : 0;

  let queueLabel = "Queue idle";
  let queueDetail = "";
  if (isActivelyRunning && liveProgress) {
    queueLabel = `Analysing #${liveProgress.game_id}`;
    const parts: string[] = [];
    if (liveProgress.profile_label) {
      parts.push(liveProgress.profile_label);
    }
    parts.push(
      `Position ${liveProgress.position_index} of ${liveProgress.total_plies} (${pct}%)`,
    );
    parts.push(`ETA ${formatMeasuredEta(liveProgress.eta_seconds)}`);
    if (liveProgress.depth > 0) {
      parts.push(`d${liveProgress.depth}`);
    }
    queueDetail = parts.join(" · ");
  } else if (summary) {
    if (summary.running > 0) {
      queueLabel = `Running (${summary.running})`;
      queueDetail =
        summary.queued > 0 ? `${summary.queued} queued` : "Finishing job";
    } else if (summary.paused > 0) {
      queueLabel = `Paused (${summary.paused})`;
      queueDetail =
        summary.queued > 0 ? `${summary.queued} queued` : "Resume when ready";
    } else if (summary.queued > 0) {
      queueLabel = `Queued (${summary.queued})`;
    } else if (summary.failed > 0) {
      queueLabel = "Queue idle";
      queueDetail = `${summary.failed} failed`;
    }
  }

  const backupTitle = backupReminder
    ? backupReminder.days_since_backup !== null
      ? `Last backup ${backupReminder.days_since_backup} day(s) ago (${backupReminder.games_since_backup} game(s) since backup).`
      : `${backupReminder.games_since_backup} game(s) added since last backup.`
    : undefined;

  return (
    <footer className="status-bar">
      <div className="status-group">
        <span className={queueDotClass} aria-hidden="true" />
        <strong>{queueLabel}</strong>
        {isActivelyRunning && (
          <div
            className="status-progress-bar"
            role="progressbar"
            aria-valuenow={pct}
            aria-valuemin={0}
            aria-valuemax={100}
            aria-label="Analysis queue progress"
          >
            <div
              className="status-progress-fill"
              style={{ width: `${pct}%` }}
            />
          </div>
        )}
        {queueDetail && (
          <span className="status-note" title={queueDetail}>
            {queueDetail}
          </span>
        )}
        {actionError && (
          <span className="status-note" role="alert" title={actionError}>
            {actionError}
          </span>
        )}
        <fieldset className="btn-group" aria-label="Queue controls">
          <button
            type="button"
            className="btn btn-compact"
            disabled={actionBusy || !pausableJob}
            title={
              pausableJob
                ? `Pause job #${pausableJob.id}`
                : "No running or queued job to pause"
            }
            aria-label="Pause queue"
            onClick={() => {
              if (pausableJob) {
                void handleQueueAction("pause", pausableJob.id);
              }
            }}
          >
            Pause
          </button>
          <button
            type="button"
            className="btn btn-compact"
            disabled={actionBusy || !resumableJob}
            title={
              resumableJob
                ? `Resume job #${resumableJob.id}`
                : "No paused job to resume"
            }
            aria-label="Resume queue"
            onClick={() => {
              if (resumableJob) {
                void handleQueueAction("resume", resumableJob.id);
              }
            }}
          >
            Resume
          </button>
          <button
            type="button"
            className="btn btn-compact"
            disabled={actionBusy || !cancellableJob}
            title={
              cancellableJob
                ? `Cancel job #${cancellableJob.id}`
                : "No active job to cancel"
            }
            aria-label="Cancel queue"
            onClick={() => {
              if (cancellableJob) {
                void handleQueueAction("cancel", cancellableJob.id);
              }
            }}
          >
            Cancel
          </button>
        </fieldset>
      </div>

      <div className="status-group">
        {backupReminder?.should_remind && (
          <span className="status-backup" title={backupTitle}>
            <span className="status-dot status-dot--warn" aria-hidden="true" />
            <span>Backup due</span>
          </span>
        )}
        <span className={enginePillClass(engineState)}>
          Engine: {engineState === "missing" ? "binary missing" : engineState}
        </span>
        <span className="status-offline">Offline — local only</span>
        <span className={healthDotClass} aria-hidden="true" />
        <span className="mono">
          {health
            ? health.db_status !== "ready"
              ? `DB ${health.db_status}`
              : health.status === "ok"
                ? "DB & logs OK"
                : "Logs degraded"
            : "Backend standby"}
        </span>
        <span className="shortcut-pill">Theme: {theme}</span>
        {appInfo && <span className="mono">v{appInfo.version}</span>}
      </div>
    </footer>
  );
}
