// SPDX-License-Identifier: GPL-3.0-or-later

import {
  type CSSProperties,
  type FormEvent,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import {
  type AnalysisCacheStatsDto,
  type AnalysisJob,
  type AnalysisProfile,
  type AnalysisProgress,
  type AppError,
  analysisCacheClear,
  analysisCacheStats,
  analysisCancel,
  analysisClearJobs,
  analysisEnqueueBatch,
  type ClearQueueJobsMode,
  analysisPause,
  analysisQueueList,
  analysisQueueSummary,
  analysisResume,
  analysisRetryJob,
  analysisRunNext,
  analysisUpdatePriority,
  type EngineStatusDto,
  engineStart,
  engineStatus,
  engineStop,
  type GamePage,
  libraryQueryGames,
  listenAnalysisProgress,
  listenEngineUpdate,
  type QueueSummary,
} from "../../lib/ipc";

type ProfileChoice = "quick" | "deep" | "maximum" | "custom";
type CustomLimitType = "nodes" | "depth" | "movetime_ms";
type ClearCacheMode = null | "unreferenced" | "all";

const ROW_STYLE: CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  alignItems: "center",
  gap: 8,
};

const TOOLBAR_STYLE: CSSProperties = {
  display: "flex",
  flexWrap: "wrap",
  alignItems: "center",
  justifyContent: "space-between",
  gap: 10,
};

const INPUT_STYLE: CSSProperties = {
  backgroundColor: "var(--bg-code)",
  border: "1px solid var(--border-strong)",
  borderRadius: "var(--radius-sm)",
  padding: "6px 10px",
  fontSize: 13,
  color: "var(--text-primary)",
  minWidth: 0,
};

const LABEL_STYLE: CSSProperties = {
  fontSize: 12,
  fontWeight: 600,
  color: "var(--text-secondary)",
};

const SUMMARY_GRID_STYLE: CSSProperties = {
  display: "grid",
  gridTemplateColumns: "repeat(auto-fit, minmax(110px, 1fr))",
  gap: 10,
};

const STAT_LABEL_STYLE: CSSProperties = {
  margin: 0,
  fontSize: 11,
  fontWeight: 600,
  color: "var(--text-muted)",
  textTransform: "uppercase",
  letterSpacing: "0.04em",
};

const STAT_VALUE_STYLE: CSSProperties = {
  margin: "4px 0 0",
  fontSize: 20,
  fontWeight: 700,
  fontFamily: "var(--font-mono)",
  color: "var(--text-primary)",
};

const TABLE_CELL_STYLE: CSSProperties = {
  padding: "9px 10px",
  borderBottom: "1px solid var(--border-subtle)",
  verticalAlign: "top",
  fontSize: 13,
};

const TABLE_HEAD_STYLE: CSSProperties = {
  textAlign: "left",
  padding: "8px 10px",
  borderBottom: "1px solid var(--border-strong)",
  fontSize: 11,
  fontWeight: 700,
  letterSpacing: "0.04em",
  textTransform: "uppercase",
  color: "var(--text-muted)",
  whiteSpace: "nowrap",
};

function navigateToReview(gameId: number) {
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", {
      detail: { screen: "review", gameId },
    }),
  );
}

function parseProfileJson(raw: string): AnalysisProfile | null {
  try {
    const parsed = JSON.parse(raw) as AnalysisProfile;
    if (
      parsed &&
      typeof parsed === "object" &&
      "profile" in parsed &&
      (parsed.profile === "quick" ||
        parsed.profile === "deep" ||
        parsed.profile === "maximum" ||
        parsed.profile === "custom")
    ) {
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

function formatProfileLabel(raw: string): string {
  const parsed = parseProfileJson(raw);
  if (!parsed) {
    return "Unknown profile";
  }
  switch (parsed.profile) {
    case "quick":
      return "Quick (300k nodes, 2 PV)";
    case "deep":
      return "Deep (2M nodes, 3 PV)";
    case "maximum":
      return "Maximum (12M nodes, 4 PV)";
    case "custom": {
      const lim =
        parsed.limit.type === "infinite"
          ? "infinite"
          : `${parsed.limit.value.toLocaleString()} ${parsed.limit.type}`;
      return `Custom (${lim}, ${parsed.multipv} PV)`;
    }
  }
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

function splitErrorAndHint(raw: string): {
  reason: string;
  hint: string | null;
} {
  const idx = raw.search(/\bNext step:\s*/i);
  if (idx === -1) {
    return { reason: raw.trim(), hint: null };
  }
  const reason = raw
    .slice(0, idx)
    .trim()
    .replace(/[.;,\s]+$/, "");
  const hint = raw
    .slice(idx)
    .replace(/^Next step:\s*/i, "")
    .trim();
  return {
    reason: reason || raw.trim(),
    hint: hint || null,
  };
}

function formatJobStatus(status: AnalysisJob["status"]): string {
  return status.charAt(0).toUpperCase() + status.slice(1);
}

function statusPillStyle(status: string): CSSProperties {
  const base: CSSProperties = {
    display: "inline-flex",
    alignItems: "center",
    fontFamily: "var(--font-mono)",
    fontSize: 11,
    fontWeight: 700,
    padding: "2px 8px",
    borderRadius: 4,
    textTransform: "uppercase",
    letterSpacing: "0.03em",
    border: "1px solid var(--border-strong)",
    backgroundColor: "var(--bg-surface-elevated)",
    color: "var(--text-secondary)",
    whiteSpace: "nowrap",
  };
  if (status === "running" || status === "searching") {
    return {
      ...base,
      borderColor: "var(--status-info-border)",
      backgroundColor: "var(--status-info-soft)",
      color: "var(--status-info)",
    };
  }
  if (
    status === "paused" ||
    status === "configuring" ||
    status === "starting"
  ) {
    return {
      ...base,
      borderColor: "var(--status-warn-border)",
      backgroundColor: "var(--status-warn-soft)",
      color: "var(--status-warn)",
    };
  }
  if (status === "done" || status === "idle") {
    return {
      ...base,
      borderColor: "var(--accent-border)",
      backgroundColor: "var(--accent-soft)",
      color: "var(--accent)",
    };
  }
  if (status === "failed") {
    return {
      ...base,
      borderColor: "var(--status-error-border)",
      backgroundColor: "var(--status-error-soft)",
      color: "var(--status-error)",
    };
  }
  return base;
}

function formatTimestamp(iso: string): string {
  const dt = new Date(iso);
  if (Number.isNaN(dt.getTime())) {
    return iso;
  }
  return dt.toLocaleString(undefined, {
    month: "short",
    day: "numeric",
    hour: "2-digit",
    minute: "2-digit",
  });
}

function buildSelectedProfile(
  choice: ProfileChoice,
  limitType: CustomLimitType,
  limitValue: number,
  multipv: number,
): AnalysisProfile {
  if (choice === "quick") return { profile: "quick" };
  if (choice === "deep") return { profile: "deep" };
  if (choice === "maximum") return { profile: "maximum" };
  const clampedPv = Math.max(1, Math.min(8, Math.round(multipv)));
  const safeValue = Math.max(1, Math.round(limitValue));
  if (limitType === "depth") {
    return {
      profile: "custom",
      limit: { type: "depth", value: safeValue },
      multipv: clampedPv,
    };
  }
  if (limitType === "movetime_ms") {
    return {
      profile: "custom",
      limit: { type: "movetime_ms", value: safeValue },
      multipv: clampedPv,
    };
  }
  return {
    profile: "custom",
    limit: { type: "nodes", value: safeValue },
    multipv: clampedPv,
  };
}

function deriveQueueBanner(
  summary: QueueSummary | null,
  runInFlight: boolean,
  haltedError: AppError | null,
): { label: string; tone: "idle" | "running" | "paused" | "error" } {
  if (haltedError) {
    return { label: "Error", tone: "error" };
  }
  if (runInFlight || (summary && summary.running > 0)) {
    return { label: "Running", tone: "running" };
  }
  if (summary && summary.paused > 0) {
    return { label: "Paused", tone: "paused" };
  }
  if (summary && summary.failed > 0 && summary.queued === 0) {
    return { label: "Error", tone: "error" };
  }
  return { label: "Idle", tone: "idle" };
}

function unanalysedQuery() {
  return {
    filter: {
      search: null,
      date_from: null,
      date_to: null,
      opening: null,
      eco: null,
      result: null,
      color: null,
      platform: null,
      time_control: null,
      has_blunders: null,
      analysis_status: "none",
      tag: null,
      include_deleted: false,
      deleted_only: false,
      primary_only: true,
    },
    sort_by: "played_date" as const,
    sort_dir: "desc" as const,
    page: 1,
    page_size: 50,
  };
}

export function QueueScreen() {
  const [summary, setSummary] = useState<QueueSummary | null>(null);
  const [jobs, setJobs] = useState<AnalysisJob[]>([]);
  const [engine, setEngine] = useState<EngineStatusDto | null>(null);
  const [cacheStats, setCacheStats] = useState<AnalysisCacheStatsDto | null>(
    null,
  );
  const [unanalysed, setUnanalysed] = useState<GamePage | null>(null);
  const [loading, setLoading] = useState(true);
  const [loadError, setLoadError] = useState<AppError | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [haltedError, setHaltedError] = useState<AppError | null>(null);
  const [engineWarning, setEngineWarning] = useState<string | null>(null);
  const [notice, setNotice] = useState<string | null>(null);
  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [runInFlight, setRunInFlight] = useState(false);
  const [liveProgress, setLiveProgress] = useState<AnalysisProgress | null>(
    null,
  );
  const [liveSearch, setLiveSearch] = useState<{
    depth: number;
    nodes: number;
    nps: number;
  } | null>(null);

  // Batch enqueue controls
  const [selectedGameIds, setSelectedGameIds] = useState<Set<number>>(
    () => new Set(),
  );
  const [profileChoice, setProfileChoice] = useState<ProfileChoice>("deep");
  const [customLimitType, setCustomLimitType] =
    useState<CustomLimitType>("nodes");
  const [customLimitValue, setCustomLimitValue] = useState("1000000");
  const [customMultipv, setCustomMultipv] = useState("3");
  const [batchPriority, setBatchPriority] = useState("0");

  // Confirmation dialogs
  const [clearCacheConfirm, setClearCacheConfirm] =
    useState<ClearCacheMode>(null);
  const [clearJobsConfirm, setClearJobsConfirm] = useState<
    null | "done" | "all"
  >(null);
  const stopAutoRunRef = useRef(false);
  const [cancelAllConfirm, setCancelAllConfirm] = useState(false);

  const mountedRef = useRef(true);

  const refreshAll = useCallback(async (isInitial: boolean) => {
    if (isInitial) {
      setLoading(true);
    }
    const [sumRes, listRes, engRes, cacheRes, gamesRes] = await Promise.all([
      analysisQueueSummary(),
      analysisQueueList(),
      engineStatus(),
      analysisCacheStats(),
      libraryQueryGames(unanalysedQuery()),
    ]);
    if (!mountedRef.current) return;

    if (!sumRes.ok && !listRes.ok) {
      setLoadError(sumRes.error);
      setLoading(false);
      return;
    }

    setLoadError(null);
    if (sumRes.ok) setSummary(sumRes.data);
    if (listRes.ok) setJobs(listRes.data);
    if (engRes.ok) setEngine(engRes.data);
    if (cacheRes.ok) setCacheStats(cacheRes.data);
    if (gamesRes.ok) {
      setUnanalysed(gamesRes.data);
      setSelectedGameIds((prev) => {
        const available = new Set(gamesRes.data.items.map((g) => g.id));
        const next = new Set<number>();
        for (const id of prev) {
          if (available.has(id)) next.add(id);
        }
        return next;
      });
    }
    setLoading(false);
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void refreshAll(true);

    let unlistenProgress: (() => void) | null = null;
    let unlistenEngine: (() => void) | null = null;

    void listenAnalysisProgress((payload) => {
      if (!mountedRef.current) return;
      setLiveProgress(payload);
      if (payload.stage !== "running") {
        setLiveSearch(null);
      }
      if (
        payload.stage === "completed" ||
        payload.stage === "failed" ||
        payload.stage === "cancelled" ||
        payload.stage === "paused"
      ) {
        void refreshAll(false);
      }
    })
      .then((fn) => {
        if (!mountedRef.current) {
          fn?.();
        } else {
          unlistenProgress = fn;
        }
      })
      .catch(() => {
        // Event listeners degrade gracefully outside the desktop host.
      });

    void listenEngineUpdate((payload) => {
      if (!mountedRef.current) return;
      if (payload.kind === "state_changed") {
        setEngine((prev) =>
          prev
            ? { ...prev, state: payload.state }
            : {
                state: payload.state,
                binary_path: null,
                binary_exists: false,
                info: null,
              },
        );
        if (payload.reason) {
          setEngineWarning(payload.reason);
        }
      } else if (payload.kind === "search_progress") {
        setLiveSearch({
          depth: payload.depth,
          nodes: payload.nodes,
          nps: payload.nps,
        });
      } else if (
        payload.kind === "search_completed" ||
        payload.kind === "search_cancelled"
      ) {
        setLiveSearch(null);
      } else if (payload.kind === "warning") {
        setEngineWarning(payload.message);
      } else if (payload.kind === "queue_halted") {
        setLiveSearch(null);
        setHaltedError(payload.error);
      }
    })
      .then((fn) => {
        if (!mountedRef.current) {
          fn?.();
        } else {
          unlistenEngine = fn;
        }
      })
      .catch(() => {
        // Event listeners degrade gracefully outside the desktop host.
      });

    return () => {
      mountedRef.current = false;
      unlistenProgress?.();
      unlistenEngine?.();
    };
  }, [refreshAll]);

  const queueBanner = useMemo(
    () => deriveQueueBanner(summary, runInFlight, haltedError),
    [summary, runInFlight, haltedError],
  );

  const runningJob = useMemo(
    () => jobs.find((job) => job.status === "running") ?? null,
    [jobs],
  );
  const queuedJobs = useMemo(
    () => jobs.filter((job) => job.status === "queued"),
    [jobs],
  );
  const pausedJobs = useMemo(
    () => jobs.filter((job) => job.status === "paused"),
    [jobs],
  );
  const failedJobs = useMemo(
    () => jobs.filter((job) => job.status === "failed"),
    [jobs],
  );
  const activeJobs = useMemo(
    () =>
      jobs.filter(
        (job) =>
          job.status === "running" ||
          job.status === "queued" ||
          job.status === "paused",
      ),
    [jobs],
  );
  const doneCount = useMemo(
    () => jobs.filter((job) => job.status === "done").length,
    [jobs],
  );
  const cancelledCount = useMemo(
    () => jobs.filter((job) => job.status === "cancelled").length,
    [jobs],
  );
  const finishedOrCancelledCount = doneCount + cancelledCount;

  const handleClearJobs = async (
    mode: ClearQueueJobsMode,
    deleteAnalysis: boolean,
  ) => {
    setBusyAction(`clear-${mode}`);
    setClearJobsConfirm(null);
    setActionError(null);
    setNotice(null);
    const res = await analysisClearJobs(mode, deleteAnalysis);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    const what =
      mode === "cancelled"
        ? "cancelled"
        : mode === "done"
          ? "done"
          : "done and cancelled";
    setNotice(
      res.data === 0
        ? `No ${what} jobs to clear.`
        : deleteAnalysis
          ? `Cleared ${res.data} ${what} queue job(s) and deleted the saved analysis for the done games. Your chess games stay safe in Library.`
          : `Cleared ${res.data} ${what} queue job(s). Your games and saved analysis were kept safe.`,
    );
    await refreshAll(false);
  };

  const handleRunQueue = async () => {
    stopAutoRunRef.current = false;
    setBusyAction("run-next");
    setRunInFlight(true);
    setActionError(null);
    setNotice(null);

    let completedCount = 0;
    let lastSummaryMsg: string | null = null;

    while (!stopAutoRunRef.current && mountedRef.current) {
      const res = await analysisRunNext();
      if (!mountedRef.current) {
        break;
      }
      if (!res.ok) {
        setActionError(res.error);
        break;
      }
      if (!res.data.ran_job || !res.data.summary) {
        if (completedCount === 0) {
          setNotice("No queued jobs were available to run.");
        } else {
          setNotice(
            `Finished queue: ${completedCount} job(s) processed.${lastSummaryMsg ? ` Last: ${lastSummaryMsg}` : ""}`,
          );
        }
        break;
      }
      const s = res.data.summary;
      completedCount += 1;
      lastSummaryMsg = `Job #${s.job_id} (Game #${s.game_id}) ${s.outcome}: ${s.processed_plies}/${s.total_plies} plies (${s.cache_hits} cache hits, ${s.engine_searches} searches).`;
      setNotice(lastSummaryMsg);
      await refreshAll(false);
      // Stop draining automatically if the job did not complete (e.g. paused, cancelled, failed, requeued).
      if (s.outcome !== "completed") {
        break;
      }
    }

    if (mountedRef.current) {
      setRunInFlight(false);
      setBusyAction(null);
    }
  };

  const handlePauseJob = async (jobId: number) => {
    stopAutoRunRef.current = true;
    setBusyAction(`pause-${jobId}`);
    setActionError(null);
    setNotice(null);
    const res = await analysisPause(jobId);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(`Paused job #${jobId} at ply ${res.data.next_ply}.`);
    await refreshAll(false);
  };

  const handleResumeJob = async (jobId: number) => {
    setBusyAction(`resume-${jobId}`);
    setActionError(null);
    setNotice(null);
    const res = await analysisResume(jobId);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(`Resumed job #${jobId} back to the queue.`);
    await refreshAll(false);
  };

  const handleCancelJob = async (jobId: number) => {
    stopAutoRunRef.current = true;
    setBusyAction(`cancel-${jobId}`);
    setActionError(null);
    setNotice(null);
    const res = await analysisCancel(jobId);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(`Cancelled job #${jobId}.`);
    await refreshAll(false);
  };

  const handleCancelAllActive = async () => {
    stopAutoRunRef.current = true;
    setBusyAction("cancel-all");
    setActionError(null);
    setNotice(null);
    let cancelled = 0;
    for (const job of activeJobs) {
      const res = await analysisCancel(job.id);
      if (res.ok) {
        cancelled += 1;
      } else {
        setActionError(res.error);
      }
    }
    setCancelAllConfirm(false);
    setBusyAction(null);
    setNotice(`Cancelled ${cancelled} active job(s).`);
    await refreshAll(false);
  };

  const handlePriorityChange = async (job: AnalysisJob, delta: number) => {
    setBusyAction(`prio-${job.id}`);
    setActionError(null);
    const res = await analysisUpdatePriority(job.id, job.priority + delta);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    await refreshAll(false);
  };

  const handleRetryJob = async (job: AnalysisJob) => {
    setBusyAction(`retry-${job.id}`);
    setActionError(null);
    setNotice(null);
    const res = await analysisRetryJob(job.id);
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(
      `Re-queued job #${res.data.id} (Game #${job.game_id}) at ply ${res.data.next_ply}.`,
    );
    await refreshAll(false);
  };

  const handleRetryAllFailed = async () => {
    setBusyAction("retry-failed");
    setActionError(null);
    setNotice(null);
    let retried = 0;
    for (const job of failedJobs) {
      const res = await analysisRetryJob(job.id);
      if (res.ok) {
        retried += 1;
      } else {
        setActionError(res.error);
      }
    }
    setBusyAction(null);
    setNotice(`Re-queued ${retried} failed job(s).`);
    await refreshAll(false);
  };

  const handleEngineStart = async () => {
    setBusyAction("engine-start");
    setActionError(null);
    setEngineWarning(null);
    setNotice(null);
    const res = await engineStart();
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice(`Engine started: ${res.data.id_name}.`);
    await refreshAll(false);
  };

  const handleEngineStop = async () => {
    setBusyAction("engine-stop");
    setActionError(null);
    setNotice(null);
    const res = await engineStop();
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setNotice("Engine stopped.");
    await refreshAll(false);
  };

  const handleEngineRestart = async () => {
    setBusyAction("engine-restart");
    setActionError(null);
    setEngineWarning(null);
    setNotice(null);
    const stopRes = await engineStop();
    if (!stopRes.ok) {
      setBusyAction(null);
      setActionError(stopRes.error);
      return;
    }
    const startRes = await engineStart();
    setBusyAction(null);
    if (!startRes.ok) {
      setActionError(startRes.error);
      return;
    }
    setNotice(`Engine restarted: ${startRes.data.id_name}.`);
    await refreshAll(false);
  };

  const handleConfirmClearCache = async () => {
    if (!clearCacheConfirm) return;
    const clearAll = clearCacheConfirm === "all";
    setBusyAction("cache-clear");
    setActionError(null);
    setNotice(null);
    const res = await analysisCacheClear(clearAll);
    setBusyAction(null);
    setClearCacheConfirm(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setCacheStats({ cached_eval_count: res.data.remaining_count });
    setNotice(
      `Removed ${res.data.removed_count} ${res.data.cleared_all ? "cached" : "unreferenced cached"} engine evaluation(s). ${res.data.remaining_count} remaining. Analysed move snapshots are preserved.`,
    );
  };

  const enqueueSelectedGames = async (autoStart: boolean) => {
    const ids = Array.from(selectedGameIds);
    if (ids.length === 0) {
      return;
    }
    const limitVal = Number.parseInt(customLimitValue, 10);
    const pvVal = Number.parseInt(customMultipv, 10);
    const prioVal = Number.parseInt(batchPriority, 10);
    const profile = buildSelectedProfile(
      profileChoice,
      customLimitType,
      Number.isFinite(limitVal) && limitVal > 0 ? limitVal : 1_000_000,
      Number.isFinite(pvVal) ? pvVal : 3,
    );
    setBusyAction("batch-enqueue");
    setActionError(null);
    setNotice(null);
    const res = await analysisEnqueueBatch(
      ids,
      profile,
      Number.isFinite(prioVal) ? prioVal : 0,
    );
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setSelectedGameIds(new Set());
    setNotice(
      `Batch enqueue: ${res.data.enqueued.length} enqueued, ${res.data.skipped_active.length} skipped (already active), ${res.data.failed.length} failed.`,
    );
    await refreshAll(false);
    if (autoStart && res.data.enqueued.length > 0) {
      await handleRunQueue();
    }
  };

  const handleBatchEnqueue = async (event: FormEvent) => {
    event.preventDefault();
    await enqueueSelectedGames(false);
  };

  const toggleGameSelection = (gameId: number) => {
    setSelectedGameIds((prev) => {
      const next = new Set(prev);
      if (next.has(gameId)) {
        next.delete(gameId);
      } else {
        next.add(gameId);
      }
      return next;
    });
  };

  const progressRatio =
    liveProgress && liveProgress.total_plies > 0
      ? Math.min(
          100,
          Math.max(
            0,
            (liveProgress.done_plies / liveProgress.total_plies) * 100,
          ),
        )
      : 0;
  const activeDepth =
    liveProgress?.stage === "running" && liveSearch
      ? liveSearch.depth
      : (liveProgress?.depth ?? 0);
  const activeNodes =
    liveProgress?.stage === "running" && liveSearch
      ? liveSearch.nodes
      : (liveProgress?.nodes ?? 0);
  const activeNps =
    liveProgress?.stage === "running" && liveSearch
      ? liveSearch.nps
      : (liveProgress?.nps ?? 0);
  const showLiveEta =
    liveProgress !== null &&
    (liveProgress.stage === "starting" || liveProgress.stage === "running");

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Queue</h1>
          <p className="screen-subtitle">
            Background Stockfish 19 analysis queue with pause, resume, priority,
            batch enqueue, and engine cache management.
          </p>
        </div>
        <div style={ROW_STYLE}>
          <span
            style={statusPillStyle(
              queueBanner.tone === "error"
                ? "failed"
                : queueBanner.tone === "running"
                  ? "running"
                  : queueBanner.tone === "paused"
                    ? "paused"
                    : "stopped",
            )}
          >
            Queue: {queueBanner.label}
          </span>
        </div>
      </header>

      {haltedError && (
        <ScreenStateView
          kind="error"
          title="Analysis queue halted"
          message={haltedError.message}
          error={haltedError}
          action={
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setHaltedError(null)}
            >
              Dismiss alert
            </button>
          }
        />
      )}

      {engineWarning && (
        <div className="state-panel state-panel--partial" role="status">
          <div style={TOOLBAR_STYLE}>
            <div className="state-header">
              <span className="state-tag">Engine</span>
              <span className="state-message">{engineWarning}</span>
            </div>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setEngineWarning(null)}
            >
              Dismiss
            </button>
          </div>
        </div>
      )}

      {actionError && (
        <ScreenStateView
          kind="error"
          title="Queue action failed"
          message={actionError.message}
          error={actionError}
          action={
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => setActionError(null)}
            >
              Dismiss
            </button>
          }
        />
      )}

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
          title="Loading analysis queue"
          message="Reading persistent queue jobs, engine status, and cache statistics."
        />
      )}

      {!loading && loadError && (
        <ScreenStateView
          kind="error"
          title="Unable to load analysis queue"
          message={loadError.message}
          error={loadError}
          action={
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => void refreshAll(true)}
            >
              Retry
            </button>
          }
        />
      )}

      {!loading && !loadError && (
        <>
          <section className="card" aria-label="Queue status and controls">
            <div style={{ ...TOOLBAR_STYLE, marginBottom: 14 }}>
              <h2 className="card-title" style={{ marginBottom: 0 }}>
                Queue overview
              </h2>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={
                    runInFlight ||
                    busyAction !== null ||
                    (summary?.running ?? 0) > 0 ||
                    (summary?.queued ?? 0) === 0
                  }
                  onClick={() => void handleRunQueue()}
                >
                  {runInFlight
                    ? "Running queue…"
                    : queuedJobs.length > 0
                      ? `Run queue (${queuedJobs.length})`
                      : "Run queue"}
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={
                    busyAction !== null ||
                    (!runningJob && queuedJobs.length === 0)
                  }
                  onClick={() => {
                    const target = runningJob ?? queuedJobs[0];
                    if (target) void handlePauseJob(target.id);
                  }}
                >
                  Pause
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null || pausedJobs.length === 0}
                  onClick={() => {
                    const target = pausedJobs[0];
                    if (target) void handleResumeJob(target.id);
                  }}
                >
                  Resume
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null || activeJobs.length === 0}
                  onClick={() => setCancelAllConfirm(true)}
                >
                  Cancel all
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null || failedJobs.length === 0}
                  onClick={() => void handleRetryAllFailed()}
                >
                  Retry failed
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null}
                  onClick={() => void refreshAll(false)}
                >
                  Refresh
                </button>
              </div>
            </div>

            {cancelAllConfirm && (
              <div
                className="state-panel state-panel--error"
                role="alertdialog"
                aria-label="Confirm cancel all active jobs"
                style={{ marginBottom: 14, padding: 14 }}
              >
                <p className="state-message">
                  Cancel all {activeJobs.length} active job(s)? Any in-flight
                  analysis run will be marked partial and completed positions
                  stay saved.
                </p>
                <div className="btn-group">
                  <button
                    type="button"
                    className="btn btn-compact"
                    disabled={busyAction === "cancel-all"}
                    style={{
                      borderColor: "var(--status-error-border)",
                      backgroundColor: "var(--status-error-soft)",
                      color: "var(--status-error)",
                    }}
                    onClick={() => void handleCancelAllActive()}
                  >
                    {busyAction === "cancel-all"
                      ? "Cancelling…"
                      : "Confirm cancel all"}
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => setCancelAllConfirm(false)}
                  >
                    Keep jobs
                  </button>
                </div>
              </div>
            )}

            <div style={SUMMARY_GRID_STYLE}>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Queued</p>
                <p style={STAT_VALUE_STYLE}>{summary?.queued ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Running</p>
                <p style={STAT_VALUE_STYLE}>{summary?.running ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Paused</p>
                <p style={STAT_VALUE_STYLE}>{summary?.paused ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Done</p>
                <p style={STAT_VALUE_STYLE}>{summary?.done ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Failed</p>
                <p style={STAT_VALUE_STYLE}>{summary?.failed ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Cancelled</p>
                <p style={STAT_VALUE_STYLE}>{summary?.cancelled ?? "—"}</p>
              </div>
              <div
                style={{
                  padding: 12,
                  borderRadius: "var(--radius-sm)",
                  backgroundColor: "var(--bg-surface-elevated)",
                  border: "1px solid var(--border-subtle)",
                }}
              >
                <p style={STAT_LABEL_STYLE}>Total</p>
                <p style={STAT_VALUE_STYLE}>{summary?.total ?? "—"}</p>
              </div>
            </div>

            {liveProgress && (
              <section
                style={{
                  marginTop: 14,
                  paddingTop: 12,
                  borderTop: "1px solid var(--border-subtle)",
                  display: "flex",
                  flexDirection: "column",
                  gap: 6,
                }}
                aria-label="Live analysis progress"
              >
                <div style={TOOLBAR_STYLE}>
                  <div style={ROW_STYLE}>
                    <span style={statusPillStyle(liveProgress.stage)}>
                      {liveProgress.stage}
                    </span>
                    {liveProgress.profile_label && (
                      <span style={statusPillStyle("stopped")}>
                        {liveProgress.profile_label}
                      </span>
                    )}
                    <span className="mono" style={{ fontSize: 12 }}>
                      Job #{liveProgress.job_id} · Game #{liveProgress.game_id}
                    </span>
                    <span
                      className="mono"
                      style={{ fontSize: 12, color: "var(--text-secondary)" }}
                    >
                      Position {liveProgress.position_index} of{" "}
                      {liveProgress.total_plies}
                      {liveProgress.current_ply !== null
                        ? ` (ply ${liveProgress.current_ply})`
                        : ""}
                    </span>
                    <span
                      className="mono"
                      style={{ fontSize: 12, color: "var(--text-secondary)" }}
                    >
                      Elapsed{" "}
                      {formatDurationSeconds(liveProgress.elapsed_ms / 1000)}
                      {showLiveEta
                        ? ` · ETA ${formatMeasuredEta(liveProgress.eta_seconds)}`
                        : ""}
                    </span>
                  </div>
                  <span
                    className="mono"
                    style={{ fontSize: 12, color: "var(--text-muted)" }}
                  >
                    Depth {activeDepth} · {activeNodes.toLocaleString()} nodes ·{" "}
                    {activeNps.toLocaleString()} nps
                    {liveProgress.cache_hit ? " · Cache hit" : ""}
                  </span>
                </div>
                <div
                  role="progressbar"
                  aria-label="Analysis job progress"
                  aria-valuemin={0}
                  aria-valuemax={Math.max(1, liveProgress.total_plies)}
                  aria-valuenow={liveProgress.done_plies}
                  style={{
                    height: 8,
                    borderRadius: 999,
                    backgroundColor: "var(--bg-code)",
                    border: "1px solid var(--border-subtle)",
                    overflow: "hidden",
                  }}
                >
                  <div
                    style={{
                      width: `${progressRatio.toFixed(1)}%`,
                      height: "100%",
                      backgroundColor: "var(--accent)",
                    }}
                  />
                </div>
                {liveProgress.message && (
                  <p
                    style={{
                      margin: 0,
                      fontSize: 12,
                      color: "var(--text-secondary)",
                    }}
                  >
                    {liveProgress.message}
                  </p>
                )}
              </section>
            )}
          </section>

          <div className="settings-grid">
            <section className="card" aria-label="Engine controls">
              <div style={{ ...TOOLBAR_STYLE, marginBottom: 10 }}>
                <h2 className="card-title" style={{ marginBottom: 0 }}>
                  Engine
                </h2>
                <span style={statusPillStyle(engine?.state ?? "stopped")}>
                  {engine ? engine.state : "unknown"}
                </span>
              </div>
              <dl className="diag-list" style={{ marginBottom: 14 }}>
                <dt>Binary</dt>
                <dd>{engine?.binary_path ?? "—"}</dd>
                <dt>Available</dt>
                <dd>
                  {engine
                    ? engine.binary_exists
                      ? "Yes (local binary found)"
                      : "No (missing executable)"
                    : "—"}
                </dd>
                <dt>Identity</dt>
                <dd>{engine?.info?.id_name ?? "Not started"}</dd>
                <dt>Version</dt>
                <dd>{engine?.info?.engine_version ?? "—"}</dd>
              </dl>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-primary btn-compact"
                  disabled={busyAction !== null}
                  onClick={() => void handleEngineStart()}
                >
                  Start Engine
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={
                    busyAction !== null || !engine || engine.state === "stopped"
                  }
                  onClick={() => void handleEngineStop()}
                >
                  Stop Engine
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null}
                  onClick={() => void handleEngineRestart()}
                >
                  Restart Engine
                </button>
              </div>
            </section>

            <section className="card" aria-label="Engine cache controls">
              <h2 className="card-title">Engine cache</h2>
              <p className="card-text" style={{ marginBottom: 10 }}>
                Cached evaluations:{" "}
                <strong className="mono">
                  {cacheStats !== null
                    ? cacheStats.cached_eval_count.toLocaleString()
                    : "—"}
                </strong>
                . Clearing the cache removes reusable engine evaluations only;
                your games and analysed move snapshots are preserved.
              </p>
              <div className="btn-group">
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null}
                  onClick={() => setClearCacheConfirm("unreferenced")}
                >
                  Clear unreferenced engine cache
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null}
                  style={{
                    borderColor: "var(--status-error-border)",
                    color: "var(--status-error)",
                  }}
                  onClick={() => setClearCacheConfirm("all")}
                >
                  Clear all engine cache
                </button>
              </div>

              {clearCacheConfirm !== null && (
                <div
                  className="state-panel state-panel--partial"
                  role="alertdialog"
                  aria-label="Confirm engine cache clear"
                  style={{ marginTop: 12, padding: 14 }}
                >
                  <p className="state-message">
                    {clearCacheConfirm === "all"
                      ? "Clear ALL cached engine evaluations? Future re-analyses will recompute positions from scratch. Analysed move snapshots and games are preserved."
                      : "Clear unreferenced cached engine evaluations? Evaluations not tied to any analysis run will be removed. Analysed move snapshots and games are preserved."}
                  </p>
                  <div className="btn-group">
                    <button
                      type="button"
                      className="btn btn-primary btn-compact"
                      disabled={busyAction === "cache-clear"}
                      onClick={() => void handleConfirmClearCache()}
                    >
                      {busyAction === "cache-clear"
                        ? "Clearing…"
                        : clearCacheConfirm === "all"
                          ? "Confirm clear all"
                          : "Confirm clear unreferenced"}
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() => setClearCacheConfirm(null)}
                    >
                      Cancel
                    </button>
                  </div>
                </div>
              )}
            </section>
          </div>

          <section className="card" aria-label="Analysis jobs">
            <div style={{ ...TOOLBAR_STYLE, marginBottom: 12 }}>
              <h2 className="card-title" style={{ marginBottom: 0 }}>
                Jobs ({jobs.length})
              </h2>
              <div className="btn-group" style={{ flexWrap: "wrap" }}>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null || cancelledCount === 0}
                  title="Removes only cancelled rows from this queue list. Never deletes your games or analysis."
                  onClick={() => void handleClearJobs("cancelled", false)}
                >
                  Clear cancelled ({cancelledCount})
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={busyAction !== null || doneCount === 0}
                  title="Removes done rows from this queue list. You can choose whether to keep or delete their saved analysis."
                  onClick={() => setClearJobsConfirm("done")}
                >
                  Clear done ({doneCount})
                </button>
                <button
                  type="button"
                  className="btn btn-compact"
                  disabled={
                    busyAction !== null || finishedOrCancelledCount === 0
                  }
                  title="Removes all done and cancelled rows. If done jobs exist, asks whether to keep or delete their saved analysis."
                  onClick={() => {
                    if (doneCount > 0) {
                      setClearJobsConfirm("all");
                    } else {
                      void handleClearJobs("all", false);
                    }
                  }}
                >
                  Clear all ({finishedOrCancelledCount})
                </button>
              </div>
            </div>

            {clearJobsConfirm && (
              <div
                className="warning-banner"
                role="alertdialog"
                aria-label="Clear finished queue jobs"
                style={{ marginBottom: 12 }}
              >
                <strong>
                  Do you also want to delete the saved analysis for the{" "}
                  {doneCount} done {doneCount === 1 ? "game" : "games"}?
                </strong>
                <span>
                  Your chess games always stay safe in Library. Choosing{" "}
                  <strong>Yes, delete analysis &amp; clear</strong> resets those
                  games to unanalysed so you can re-analyse them fresh.
                </span>
                <div className="btn-group" style={{ marginTop: 8 }}>
                  <button
                    type="button"
                    className="btn btn-primary btn-compact"
                    onClick={() =>
                      void handleClearJobs(clearJobsConfirm, false)
                    }
                  >
                    No, just clear list
                  </button>
                  <button
                    type="button"
                    className="btn btn-danger btn-compact"
                    onClick={() => void handleClearJobs(clearJobsConfirm, true)}
                  >
                    Yes, delete analysis &amp; clear
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => setClearJobsConfirm(null)}
                  >
                    Cancel
                  </button>
                </div>
              </div>
            )}
            {jobs.length === 0 ? (
              <ScreenStateView
                kind="empty"
                title="Analysis queue is empty"
                message="No analysis jobs exist yet. Select unanalysed games in the Batch Enqueue panel below or queue games from the Library screen."
              />
            ) : (
              <div style={{ overflowX: "auto" }}>
                <table
                  style={{
                    width: "100%",
                    borderCollapse: "collapse",
                    minWidth: 760,
                  }}
                >
                  <thead>
                    <tr>
                      <th style={TABLE_HEAD_STYLE}>Job / Game</th>
                      <th style={TABLE_HEAD_STYLE}>Status</th>
                      <th style={TABLE_HEAD_STYLE}>Profile</th>
                      <th style={TABLE_HEAD_STYLE}>Next ply</th>
                      <th style={TABLE_HEAD_STYLE}>Priority</th>
                      <th style={TABLE_HEAD_STYLE}>Attempts</th>
                      <th style={TABLE_HEAD_STYLE}>Updated</th>
                      <th style={TABLE_HEAD_STYLE}>Actions</th>
                    </tr>
                  </thead>
                  <tbody>
                    {jobs.map((job) => {
                      const canPause =
                        job.status === "queued" || job.status === "running";
                      const canResume = job.status === "paused";
                      const canCancel =
                        job.status === "queued" ||
                        job.status === "running" ||
                        job.status === "paused";
                      const canRetry = job.status === "failed";
                      const isLiveJob = liveProgress?.job_id === job.id;
                      return (
                        <tr key={job.id}>
                          <td style={TABLE_CELL_STYLE}>
                            <div
                              style={{
                                display: "flex",
                                flexDirection: "column",
                                gap: 2,
                              }}
                            >
                              <span
                                className="mono"
                                style={{ fontWeight: 600 }}
                              >
                                Job #{job.id}
                              </span>
                              <button
                                type="button"
                                className="btn btn-compact"
                                style={{ width: "fit-content" }}
                                onClick={() => navigateToReview(job.game_id)}
                              >
                                Game #{job.game_id}
                              </button>
                            </div>
                          </td>
                          <td style={TABLE_CELL_STYLE}>
                            <span style={statusPillStyle(job.status)}>
                              {formatJobStatus(job.status)}
                            </span>
                            {job.last_error &&
                              (() => {
                                const { reason, hint } = splitErrorAndHint(
                                  job.last_error,
                                );
                                return (
                                  <div
                                    style={{
                                      margin: "6px 0 0",
                                      fontSize: 12,
                                      maxWidth: 320,
                                      wordBreak: "break-word",
                                      display: "flex",
                                      flexDirection: "column",
                                      gap: 2,
                                    }}
                                  >
                                    <p
                                      style={{
                                        margin: 0,
                                        color: "var(--status-error)",
                                      }}
                                    >
                                      {reason}
                                    </p>
                                    {hint && (
                                      <p
                                        style={{
                                          margin: 0,
                                          color: "var(--text-secondary)",
                                        }}
                                      >
                                        <strong>Next step:</strong> {hint}
                                      </p>
                                    )}
                                  </div>
                                );
                              })()}
                          </td>
                          <td style={TABLE_CELL_STYLE}>
                            {formatProfileLabel(job.profile_json)}
                          </td>
                          <td style={{ ...TABLE_CELL_STYLE }} className="mono">
                            {isLiveJob && liveProgress
                              ? `Position ${liveProgress.position_index} of ${liveProgress.total_plies}`
                              : `Ply ${job.next_ply}`}
                          </td>
                          <td style={TABLE_CELL_STYLE}>
                            <div style={ROW_STYLE}>
                              <span
                                className="mono"
                                style={{ minWidth: 24, textAlign: "right" }}
                              >
                                {job.priority}
                              </span>
                              <button
                                type="button"
                                className="btn btn-compact"
                                aria-label={`Increase priority for job ${job.id}`}
                                disabled={busyAction !== null}
                                onClick={() =>
                                  void handlePriorityChange(job, 1)
                                }
                              >
                                ↑
                              </button>
                              <button
                                type="button"
                                className="btn btn-compact"
                                aria-label={`Decrease priority for job ${job.id}`}
                                disabled={busyAction !== null}
                                onClick={() =>
                                  void handlePriorityChange(job, -1)
                                }
                              >
                                ↓
                              </button>
                            </div>
                          </td>
                          <td style={TABLE_CELL_STYLE} className="mono">
                            {job.attempts}
                          </td>
                          <td
                            style={{
                              ...TABLE_CELL_STYLE,
                              fontSize: 12,
                              color: "var(--text-muted)",
                              whiteSpace: "nowrap",
                            }}
                          >
                            {formatTimestamp(job.updated_at)}
                          </td>
                          <td style={TABLE_CELL_STYLE}>
                            <div className="btn-group">
                              {canPause && (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  aria-label={`Pause job ${job.id}`}
                                  disabled={busyAction !== null}
                                  onClick={() => void handlePauseJob(job.id)}
                                >
                                  Pause
                                </button>
                              )}
                              {canResume && (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  aria-label={`Resume job ${job.id}`}
                                  disabled={busyAction !== null}
                                  onClick={() => void handleResumeJob(job.id)}
                                >
                                  Resume
                                </button>
                              )}
                              {canCancel && (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  aria-label={`Cancel job ${job.id}`}
                                  disabled={busyAction !== null}
                                  onClick={() => void handleCancelJob(job.id)}
                                >
                                  Cancel
                                </button>
                              )}
                              {canRetry && (
                                <button
                                  type="button"
                                  className="btn btn-compact"
                                  aria-label={`Retry job ${job.id}`}
                                  title={`Resume job #${job.id} from ply ${job.next_ply}`}
                                  disabled={busyAction !== null}
                                  onClick={() => void handleRetryJob(job)}
                                >
                                  Retry
                                </button>
                              )}
                            </div>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
          </section>

          <section className="card" aria-label="Batch enqueue panel">
            <form
              onSubmit={(e) => void handleBatchEnqueue(e)}
              style={{ display: "flex", flexDirection: "column", gap: 14 }}
            >
              <div style={TOOLBAR_STYLE}>
                <div>
                  <h2 className="card-title" style={{ marginBottom: 4 }}>
                    Batch enqueue unanalysed games
                  </h2>
                  <p className="card-text">
                    {unanalysed
                      ? `Showing ${unanalysed.items.length} of ${unanalysed.total} unanalysed game(s).`
                      : "Unanalysed game list unavailable."}
                  </p>
                </div>

                <div style={ROW_STYLE}>
                  <label htmlFor="queue-profile-select" style={LABEL_STYLE}>
                    Profile
                  </label>
                  <select
                    id="queue-profile-select"
                    style={INPUT_STYLE}
                    value={profileChoice}
                    onChange={(e) =>
                      setProfileChoice(e.target.value as ProfileChoice)
                    }
                  >
                    <option value="quick">Quick (300k nodes, 2 PV)</option>
                    <option value="deep">Deep (2M nodes, 3 PV)</option>
                    <option value="maximum">Maximum (12M nodes, 4 PV)</option>
                    <option value="custom">Custom</option>
                  </select>

                  <label htmlFor="queue-batch-priority" style={LABEL_STYLE}>
                    Priority
                  </label>
                  <input
                    id="queue-batch-priority"
                    type="number"
                    style={{ ...INPUT_STYLE, width: 76 }}
                    value={batchPriority}
                    onChange={(e) => setBatchPriority(e.target.value)}
                  />
                </div>
              </div>

              {profileChoice === "custom" && (
                <div
                  style={{
                    ...ROW_STYLE,
                    padding: 12,
                    borderRadius: "var(--radius-sm)",
                    backgroundColor: "var(--bg-surface-elevated)",
                    border: "1px solid var(--border-subtle)",
                  }}
                >
                  <label htmlFor="custom-limit-type" style={LABEL_STYLE}>
                    Limit type
                  </label>
                  <select
                    id="custom-limit-type"
                    style={INPUT_STYLE}
                    value={customLimitType}
                    onChange={(e) =>
                      setCustomLimitType(e.target.value as CustomLimitType)
                    }
                  >
                    <option value="nodes">Nodes</option>
                    <option value="depth">Depth</option>
                    <option value="movetime_ms">Move time (ms)</option>
                  </select>
                  <label htmlFor="custom-limit-value" style={LABEL_STYLE}>
                    Value
                  </label>
                  <input
                    id="custom-limit-value"
                    type="number"
                    min={1}
                    style={{ ...INPUT_STYLE, width: 120 }}
                    value={customLimitValue}
                    onChange={(e) => setCustomLimitValue(e.target.value)}
                  />
                  <label htmlFor="custom-multipv" style={LABEL_STYLE}>
                    MultiPV (1–8)
                  </label>
                  <input
                    id="custom-multipv"
                    type="number"
                    min={1}
                    max={8}
                    style={{ ...INPUT_STYLE, width: 72 }}
                    value={customMultipv}
                    onChange={(e) => setCustomMultipv(e.target.value)}
                  />
                </div>
              )}

              {!unanalysed || unanalysed.items.length === 0 ? (
                <ScreenStateView
                  kind="empty"
                  title="No unanalysed games available"
                  message="All primary games in your library are already queued, partial, or analysed — or import PGN games first."
                />
              ) : (
                <>
                  <div className="btn-group">
                    <button
                      type="button"
                      className="btn btn-compact"
                      onClick={() =>
                        setSelectedGameIds(
                          new Set(unanalysed.items.map((g) => g.id)),
                        )
                      }
                    >
                      Select all
                    </button>
                    <button
                      type="button"
                      className="btn btn-compact"
                      disabled={selectedGameIds.size === 0}
                      onClick={() => setSelectedGameIds(new Set())}
                    >
                      Clear selection
                    </button>
                    <button
                      type="submit"
                      className="btn btn-compact"
                      disabled={
                        selectedGameIds.size === 0 || busyAction !== null
                      }
                    >
                      Enqueue selected ({selectedGameIds.size})
                    </button>
                    <button
                      type="button"
                      className="btn btn-primary btn-compact"
                      disabled={
                        selectedGameIds.size === 0 ||
                        busyAction !== null ||
                        runInFlight
                      }
                      onClick={() => void enqueueSelectedGames(true)}
                    >
                      Enqueue &amp; start ({selectedGameIds.size})
                    </button>
                  </div>

                  <ul
                    className="backup-list"
                    aria-label="Unanalysed games list"
                  >
                    {unanalysed.items.map((game) => {
                      const checked = selectedGameIds.has(game.id);
                      const label = `${game.white ?? "White"} vs ${game.black ?? "Black"}`;
                      return (
                        <li
                          key={game.id}
                          className="backup-item"
                          style={{ padding: "8px 12px" }}
                        >
                          <label
                            style={{
                              display: "flex",
                              alignItems: "center",
                              justifyContent: "space-between",
                              gap: 12,
                              cursor: "pointer",
                              flexWrap: "wrap",
                            }}
                          >
                            <span style={ROW_STYLE}>
                              <input
                                type="checkbox"
                                checked={checked}
                                onChange={() => toggleGameSelection(game.id)}
                              />
                              <span style={{ fontWeight: 600 }}>{label}</span>
                              <span className="shortcut-pill">
                                {game.result}
                              </span>
                            </span>
                            <span
                              className="mono"
                              style={{
                                fontSize: 12,
                                color: "var(--text-muted)",
                              }}
                            >
                              Game #{game.id}
                              {game.played_date ? ` · ${game.played_date}` : ""}
                              {game.eco ? ` · ${game.eco}` : ""} ·{" "}
                              {game.ply_count} plies
                            </span>
                          </label>
                        </li>
                      );
                    })}
                  </ul>
                </>
              )}
            </form>
          </section>
        </>
      )}
    </div>
  );
}
