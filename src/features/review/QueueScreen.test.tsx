// SPDX-License-Identifier: GPL-3.0-or-later

import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
  AnalysisJob,
  AnalysisProgress,
  EngineStatusDto,
  EngineUpdateEvent,
  GamePage,
  QueueSummary,
} from "../../lib/ipc";
import { QueueScreen } from "./QueueScreen";

let progressHandler: ((event: AnalysisProgress) => void) | null = null;
let engineHandler: ((event: EngineUpdateEvent) => void) | null = null;

const ipcMock = vi.hoisted(() => ({
  analysisQueueSummary: vi.fn(),
  analysisQueueList: vi.fn(),
  engineStatus: vi.fn(),
  analysisCacheStats: vi.fn(),
  libraryQueryGames: vi.fn(),
  analysisRunNext: vi.fn(),
  analysisPause: vi.fn(),
  analysisResume: vi.fn(),
  analysisCancel: vi.fn(),
  analysisClearJobs: vi.fn(),
  analysisRetryJob: vi.fn(),
  analysisEnqueue: vi.fn(),
  analysisEnqueueBatch: vi.fn(),
  analysisUpdatePriority: vi.fn(),
  analysisCacheClear: vi.fn(),
  engineStart: vi.fn(),
  engineStop: vi.fn(),
  listenAnalysisProgress: vi.fn(),
  listenEngineUpdate: vi.fn(),
}));

vi.mock("../../lib/ipc", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../../lib/ipc")>();
  return {
    ...actual,
    analysisQueueSummary: (...args: unknown[]) =>
      ipcMock.analysisQueueSummary(...args),
    analysisQueueList: (...args: unknown[]) =>
      ipcMock.analysisQueueList(...args),
    engineStatus: (...args: unknown[]) => ipcMock.engineStatus(...args),
    analysisCacheStats: (...args: unknown[]) =>
      ipcMock.analysisCacheStats(...args),
    libraryQueryGames: (...args: unknown[]) =>
      ipcMock.libraryQueryGames(...args),
    analysisRunNext: (...args: unknown[]) => ipcMock.analysisRunNext(...args),
    analysisPause: (...args: unknown[]) => ipcMock.analysisPause(...args),
    analysisResume: (...args: unknown[]) => ipcMock.analysisResume(...args),
    analysisCancel: (...args: unknown[]) => ipcMock.analysisCancel(...args),
    analysisClearJobs: (...args: unknown[]) =>
      ipcMock.analysisClearJobs(...args),
    analysisRetryJob: (...args: unknown[]) => ipcMock.analysisRetryJob(...args),
    analysisEnqueue: (...args: unknown[]) => ipcMock.analysisEnqueue(...args),
    analysisEnqueueBatch: (...args: unknown[]) =>
      ipcMock.analysisEnqueueBatch(...args),
    analysisUpdatePriority: (...args: unknown[]) =>
      ipcMock.analysisUpdatePriority(...args),
    analysisCacheClear: (...args: unknown[]) =>
      ipcMock.analysisCacheClear(...args),
    engineStart: (...args: unknown[]) => ipcMock.engineStart(...args),
    engineStop: (...args: unknown[]) => ipcMock.engineStop(...args),
    listenAnalysisProgress: (...args: unknown[]) =>
      ipcMock.listenAnalysisProgress(...args),
    listenEngineUpdate: (...args: unknown[]) =>
      ipcMock.listenEngineUpdate(...args),
  };
});

const EMPTY_SUMMARY: QueueSummary = {
  queued: 0,
  running: 0,
  paused: 0,
  done: 0,
  failed: 0,
  cancelled: 0,
  total: 0,
};

const ACTIVE_SUMMARY: QueueSummary = {
  queued: 1,
  running: 1,
  paused: 1,
  done: 0,
  failed: 1,
  cancelled: 0,
  total: 4,
};

const SAMPLE_ENGINE: EngineStatusDto = {
  state: "idle",
  binary_path: "/opt/stockfish/stockfish",
  binary_exists: true,
  info: {
    id_name: "Stockfish 19",
    engine_version: "19",
    id_author: "Stockfish developers",
    binary_sha256: "abc123",
    options: [],
    has_threads: true,
    has_hash: true,
    has_multipv: true,
    has_syzygy_path: true,
    has_show_wdl: true,
  },
};

const JOBS: AnalysisJob[] = [
  {
    id: 1,
    game_id: 101,
    profile_json: JSON.stringify({ profile: "deep" }),
    priority: 5,
    status: "running",
    next_ply: 12,
    attempts: 1,
    last_error: null,
    created_at: "2026-12-28T10:00:00Z",
    updated_at: "2026-12-28T10:02:00Z",
  },
  {
    id: 2,
    game_id: 102,
    profile_json: JSON.stringify({ profile: "quick" }),
    priority: 2,
    status: "queued",
    next_ply: 0,
    attempts: 0,
    last_error: null,
    created_at: "2026-12-28T10:01:00Z",
    updated_at: "2026-12-28T10:01:00Z",
  },
  {
    id: 3,
    game_id: 103,
    profile_json: JSON.stringify({ profile: "maximum" }),
    priority: 1,
    status: "paused",
    next_ply: 20,
    attempts: 1,
    last_error: null,
    created_at: "2026-12-28T09:00:00Z",
    updated_at: "2026-12-28T09:30:00Z",
  },
  {
    id: 4,
    game_id: 104,
    profile_json: JSON.stringify({ profile: "deep" }),
    priority: 0,
    status: "failed",
    next_ply: 4,
    attempts: 2,
    last_error:
      "Engine exited unexpectedly. Next step: Click Retry to resume from ply 4.",
    created_at: "2026-12-28T08:00:00Z",
    updated_at: "2026-12-28T08:15:00Z",
  },
];

const UNANALYSED_PAGE: GamePage = {
  items: [
    {
      id: 201,
      uuid: "u-201",
      white: "Alice",
      black: "Bob",
      white_elo: 1500,
      black_elo: 1490,
      played_date: "2026-12-27",
      utc_time: null,
      result: "1-0",
      user_color: "white",
      platform: "lichess",
      time_control: "600+0",
      base_seconds: 600,
      increment_seconds: 0,
      eco: "C50",
      opening_name: "Italian Game",
      ply_count: 48,
      analysis_status: "none",
      current_run_id: null,
      owner_accuracy: null,
      owner_acpl: null,
      white_accuracy: null,
      black_accuracy: null,
      blunder_count: 0,
      note_count: 0,
      has_bookmarks: false,
      version_group_id: null,
      is_primary: true,
      created_at: "2026-12-27T12:00:00Z",
      updated_at: "2026-12-27T12:00:00Z",
      deleted_at: null,
    },
  ],
  total: 1,
  page: 1,
  page_size: 50,
};

function setupDefaultMocks() {
  ipcMock.analysisQueueSummary.mockResolvedValue({
    ok: true,
    data: ACTIVE_SUMMARY,
  });
  ipcMock.analysisQueueList.mockResolvedValue({ ok: true, data: JOBS });
  ipcMock.engineStatus.mockResolvedValue({ ok: true, data: SAMPLE_ENGINE });
  ipcMock.analysisCacheStats.mockResolvedValue({
    ok: true,
    data: { cached_eval_count: 412 },
  });
  ipcMock.libraryQueryGames.mockResolvedValue({
    ok: true,
    data: UNANALYSED_PAGE,
  });
  ipcMock.listenAnalysisProgress.mockImplementation(
    async (cb: (event: AnalysisProgress) => void) => {
      progressHandler = cb;
      return () => {
        progressHandler = null;
      };
    },
  );
  ipcMock.listenEngineUpdate.mockImplementation(
    async (cb: (event: EngineUpdateEvent) => void) => {
      engineHandler = cb;
      return () => {
        engineHandler = null;
      };
    },
  );
}

beforeEach(() => {
  vi.clearAllMocks();
  progressHandler = null;
  engineHandler = null;
});

afterEach(() => {
  cleanup();
});

describe("QueueScreen", () => {
  it("renders honest empty states when queue and unanalysed library are empty", async () => {
    setupDefaultMocks();
    ipcMock.analysisQueueSummary.mockResolvedValue({
      ok: true,
      data: EMPTY_SUMMARY,
    });
    ipcMock.analysisQueueList.mockResolvedValue({ ok: true, data: [] });
    ipcMock.libraryQueryGames.mockResolvedValue({
      ok: true,
      data: { items: [], total: 0, page: 1, page_size: 50 },
    });

    render(<QueueScreen />);

    expect(await screen.findByText("Analysis queue is empty")).toBeTruthy();
    expect(screen.getByText("No unanalysed games available")).toBeTruthy();
    expect(screen.getByText("Queue: Idle")).toBeTruthy();
  });

  it("renders error state and retries when backend is unavailable", async () => {
    setupDefaultMocks();
    ipcMock.analysisQueueSummary.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "IPC_UNAVAILABLE",
        message: "Backend unavailable.",
        detail: null,
        recovery: "Open desktop app.",
      },
    });
    ipcMock.analysisQueueList.mockResolvedValueOnce({
      ok: false,
      error: {
        code: "IPC_UNAVAILABLE",
        message: "Backend unavailable.",
        detail: null,
        recovery: "Open desktop app.",
      },
    });

    render(<QueueScreen />);

    expect(
      await screen.findByText("Unable to load analysis queue"),
    ).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Retry" }));
    expect(await screen.findByText("Jobs (4)")).toBeTruthy();
  });

  it("handles pause, resume, cancel, retry failed, and priority up/down", async () => {
    setupDefaultMocks();
    ipcMock.analysisPause.mockResolvedValue({
      ok: true,
      data: { ...JOBS[0], status: "paused" },
    });
    ipcMock.analysisResume.mockResolvedValue({
      ok: true,
      data: { ...JOBS[2], status: "queued" },
    });
    ipcMock.analysisCancel.mockResolvedValue({
      ok: true,
      data: { ...JOBS[1], status: "cancelled" },
    });
    ipcMock.analysisRetryJob.mockResolvedValue({
      ok: true,
      data: { ...JOBS[3], status: "queued", last_error: null },
    });
    ipcMock.analysisUpdatePriority.mockResolvedValue({
      ok: true,
      data: { ...JOBS[1], priority: 3 },
    });

    render(<QueueScreen />);
    expect(await screen.findByText("Jobs (4)")).toBeTruthy();
    expect(screen.getByText("Queue: Running")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Pause job 1" }));
    await waitFor(() => {
      expect(ipcMock.analysisPause).toHaveBeenCalledWith(1);
    });

    fireEvent.click(screen.getByRole("button", { name: "Resume job 3" }));
    await waitFor(() => {
      expect(ipcMock.analysisResume).toHaveBeenCalledWith(3);
    });

    fireEvent.click(screen.getByRole("button", { name: "Cancel job 2" }));
    await waitFor(() => {
      expect(ipcMock.analysisCancel).toHaveBeenCalledWith(2);
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Increase priority for job 2" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisUpdatePriority).toHaveBeenCalledWith(2, 3);
    });

    fireEvent.click(
      screen.getByRole("button", { name: "Decrease priority for job 2" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisUpdatePriority).toHaveBeenCalledWith(2, 1);
    });

    fireEvent.click(screen.getByRole("button", { name: "Retry failed" }));
    await waitFor(() => {
      expect(ipcMock.analysisRetryJob).toHaveBeenCalledWith(4);
    });
  });

  it("requires confirmation for cache clear and preserves snapshot messaging", async () => {
    setupDefaultMocks();
    ipcMock.analysisCacheClear
      .mockResolvedValueOnce({
        ok: true,
        data: { removed_count: 100, remaining_count: 312, cleared_all: false },
      })
      .mockResolvedValueOnce({
        ok: true,
        data: { removed_count: 312, remaining_count: 0, cleared_all: true },
      });

    render(<QueueScreen />);
    expect(await screen.findByText("412")).toBeTruthy();

    // Unreferenced cache clear
    fireEvent.click(
      screen.getByRole("button", { name: "Clear unreferenced engine cache" }),
    );
    const unrefDialog = screen.getByRole("alertdialog", {
      name: "Confirm engine cache clear",
    });
    expect(unrefDialog.textContent).toContain(
      "Analysed move snapshots and games are preserved.",
    );
    fireEvent.click(
      within(unrefDialog).getByRole("button", { name: "Cancel" }),
    );
    expect(ipcMock.analysisCacheClear).not.toHaveBeenCalled();

    fireEvent.click(
      screen.getByRole("button", { name: "Clear unreferenced engine cache" }),
    );
    fireEvent.click(
      screen.getByRole("button", { name: "Confirm clear unreferenced" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisCacheClear).toHaveBeenCalledWith(false);
    });
    expect(await screen.findByText(/312 remaining/)).toBeTruthy();

    // Clear all cache
    fireEvent.click(
      screen.getByRole("button", { name: "Clear all engine cache" }),
    );
    const allDialog = screen.getByRole("alertdialog", {
      name: "Confirm engine cache clear",
    });
    expect(allDialog.textContent).toContain(
      "Analysed move snapshots and games are preserved.",
    );
    fireEvent.click(screen.getByRole("button", { name: "Confirm clear all" }));
    await waitFor(() => {
      expect(ipcMock.analysisCacheClear).toHaveBeenCalledWith(true);
    });
    expect(await screen.findByText(/0 remaining/)).toBeTruthy();
  });

  it("handles live progress and engine halt events plus batch enqueue with custom profile", async () => {
    setupDefaultMocks();
    ipcMock.analysisEnqueueBatch.mockResolvedValue({
      ok: true,
      data: { enqueued: [], skipped_active: [], failed: [] },
    });
    ipcMock.engineStart.mockResolvedValue({
      ok: true,
      data: SAMPLE_ENGINE.info,
    });
    ipcMock.engineStop.mockResolvedValue({ ok: true, data: undefined });

    render(<QueueScreen />);
    expect(await screen.findByText("Alice vs Bob")).toBeTruthy();

    expect(ipcMock.libraryQueryGames).toHaveBeenCalledWith(
      expect.objectContaining({
        filter: expect.objectContaining({ analysis_status: "none" }),
      }),
    );

    act(() => {
      progressHandler?.({
        job_id: 1,
        run_id: 9,
        game_id: 101,
        stage: "running",
        profile_label: "Deep",
        done_plies: 15,
        total_plies: 30,
        position_index: 16,
        current_ply: 16,
        depth: 18,
        nodes: 500000,
        nps: 250000,
        elapsed_ms: 45000,
        eta_seconds: null,
        cache_hit: false,
        message: "Evaluating middlegame",
      });
    });

    const bar = await screen.findByRole("progressbar", {
      name: "Analysis job progress",
    });
    expect(bar.getAttribute("aria-valuenow")).toBe("15");
    expect(bar.getAttribute("aria-valuemax")).toBe("30");

    const liveSection = screen.getByRole("region", {
      name: "Live analysis progress",
    });
    expect(liveSection.textContent).toContain("Deep");
    expect(liveSection.textContent).toContain("Position 16 of 30");
    expect(liveSection.textContent).toContain("ETA Calculating…");
    expect(liveSection.textContent).toContain("Elapsed 45s");

    // Live mid-ply search_progress updates depth/nodes/nps without freezing
    act(() => {
      engineHandler?.({
        kind: "search_progress",
        generation: 1,
        position_key: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
        depth: 22,
        seldepth: 30,
        nodes: 4200000,
        nps: 520000,
        time_ms: 8000,
        lines: [],
      });
    });
    expect(liveSection.textContent).toContain("Depth 22");
    expect(liveSection.textContent).toContain(
      `${(4200000).toLocaleString()} nodes`,
    );
    expect(liveSection.textContent).toContain(
      `${(520000).toLocaleString()} nps`,
    );

    // Measured ETA displays formatted time and clears mid-ply override on search_completed
    act(() => {
      engineHandler?.({
        kind: "search_completed",
        generation: 1,
        position_key: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -",
        result: {} as never,
      });
      progressHandler?.({
        job_id: 1,
        run_id: 9,
        game_id: 101,
        stage: "running",
        profile_label: "Maximum",
        done_plies: 16,
        total_plies: 30,
        position_index: 17,
        current_ply: 17,
        depth: 20,
        nodes: 1200000,
        nps: 300000,
        elapsed_ms: 125000,
        eta_seconds: 135,
        cache_hit: false,
        message: null,
      });
    });
    expect(liveSection.textContent).toContain("Maximum");
    expect(liveSection.textContent).toContain("Position 17 of 30");
    expect(liveSection.textContent).toContain("ETA 2m 15s");
    expect(liveSection.textContent).toContain("Depth 20");

    // Failed job shows error reason and Next step recovery hint separately
    expect(screen.getByText("Engine exited unexpectedly")).toBeTruthy();
    expect(screen.getByText(/Click Retry to resume from ply 4\./)).toBeTruthy();

    act(() => {
      engineHandler?.({
        kind: "queue_halted",
        error: {
          code: "ENGINE_CRASH",
          message: "Engine crashed three times in five minutes.",
          detail: null,
          recovery: "Restart engine.",
        },
      });
    });

    expect(await screen.findByText("Analysis queue halted")).toBeTruthy();

    // Restart engine
    fireEvent.click(screen.getByRole("button", { name: "Restart Engine" }));
    await waitFor(() => {
      expect(ipcMock.engineStop).toHaveBeenCalledTimes(1);
      expect(ipcMock.engineStart).toHaveBeenCalledTimes(1);
    });

    // Batch enqueue with Custom profile
    fireEvent.change(screen.getByLabelText("Profile"), {
      target: { value: "custom" },
    });
    fireEvent.change(screen.getByLabelText("Limit type"), {
      target: { value: "depth" },
    });
    fireEvent.change(screen.getByLabelText("Value"), {
      target: { value: "16" },
    });
    fireEvent.change(screen.getByLabelText("MultiPV (1–8)"), {
      target: { value: "4" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Select all" }));
    fireEvent.click(
      screen.getByRole("button", { name: "Enqueue selected (1)" }),
    );

    await waitFor(() => {
      expect(ipcMock.analysisEnqueueBatch).toHaveBeenCalledWith(
        [201],
        {
          profile: "custom",
          limit: { type: "depth", value: 16 },
          multipv: 4,
        },
        0,
      );
    });
  });

  it("supports Run Next button and paused queue status banner", async () => {
    setupDefaultMocks();
    ipcMock.analysisQueueSummary.mockResolvedValue({
      ok: true,
      data: {
        queued: 1,
        running: 0,
        paused: 1,
        done: 0,
        failed: 0,
        cancelled: 0,
        total: 2,
      },
    });
    ipcMock.analysisQueueList.mockResolvedValue({
      ok: true,
      data: [JOBS[1], JOBS[2]],
    });
    ipcMock.analysisRunNext
      .mockResolvedValueOnce({
        ok: true,
        data: {
          ran_job: true,
          summary: {
            job_id: 2,
            run_id: 1,
            game_id: 102,
            outcome: "completed",
            processed_plies: 40,
            total_plies: 40,
            cache_hits: 5,
            engine_searches: 35,
            brilliant_verifications: 0,
            puzzles_created: 2,
            repertoire_compared: true,
            white_accuracy: 85.2,
            black_accuracy: 80.1,
            white_acpl: 25,
            black_acpl: 32,
          },
        },
      })
      .mockResolvedValueOnce({
        ok: true,
        data: { ran_job: false, summary: null },
      });

    render(<QueueScreen />);
    expect(await screen.findByText("Queue: Paused")).toBeTruthy();

    fireEvent.click(screen.getByRole("button", { name: "Run queue (1)" }));
    await waitFor(() => {
      expect(ipcMock.analysisRunNext).toHaveBeenCalledTimes(2);
    });
    expect(
      await screen.findByText(/Job #2 \(Game #102\) completed/),
    ).toBeTruthy();
  });

  it("supports Clear cancelled, Clear done with delete-analysis prompt, and Clear all", async () => {
    setupDefaultMocks();
    const doneJob: AnalysisJob = {
      id: 10,
      game_id: 201,
      profile_json: JSON.stringify({ profile: "quick" }),
      priority: 0,
      status: "done",
      next_ply: 40,
      attempts: 1,
      last_error: null,
      created_at: "2026-12-30T00:00:00Z",
      updated_at: "2026-12-30T00:01:00Z",
    };
    const cancelledJob: AnalysisJob = {
      id: 11,
      game_id: 202,
      profile_json: JSON.stringify({ profile: "deep" }),
      priority: 0,
      status: "cancelled",
      next_ply: 0,
      attempts: 0,
      last_error: null,
      created_at: "2026-12-30T00:00:00Z",
      updated_at: "2026-12-30T00:02:00Z",
    };
    ipcMock.analysisQueueList.mockResolvedValue({
      ok: true,
      data: [doneJob, cancelledJob],
    });
    ipcMock.analysisQueueSummary.mockResolvedValue({
      ok: true,
      data: {
        queued: 0,
        running: 0,
        paused: 0,
        done: 1,
        failed: 0,
        cancelled: 1,
        total: 2,
      },
    });
    ipcMock.analysisClearJobs.mockResolvedValue({ ok: true, data: 1 });

    render(<QueueScreen />);

    // Clear cancelled runs immediately without deleting games or analysis
    fireEvent.click(
      await screen.findByRole("button", { name: "Clear cancelled (1)" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisClearJobs).toHaveBeenCalledWith(
        "cancelled",
        false,
      );
    });

    // Clear done opens confirmation dialog asking about saved analysis
    fireEvent.click(screen.getByRole("button", { name: "Clear done (1)" }));
    expect(
      await screen.findByText(
        /Do you also want to delete the saved analysis for the 1 done game\?/,
      ),
    ).toBeTruthy();
    fireEvent.click(
      screen.getByRole("button", { name: "Yes, delete analysis & clear" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisClearJobs).toHaveBeenCalledWith("done", true);
    });

    // Clear all opens same dialog when done jobs exist
    fireEvent.click(screen.getByRole("button", { name: "Clear all (2)" }));
    fireEvent.click(
      await screen.findByRole("button", { name: "No, just clear list" }),
    );
    await waitFor(() => {
      expect(ipcMock.analysisClearJobs).toHaveBeenCalledWith("all", false);
    });
  });
});
