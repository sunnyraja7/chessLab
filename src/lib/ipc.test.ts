// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from "vitest";
import { isAppError, normalizeAppError, REDACTED_DETAIL } from "./ipc";

const TRACE_SAMPLES = [
  "Err\n\tat foo (bar.js:1:2)",
  "Err\n\t at foo (bar.js:1:2)",
  "Err\n  at foo (bar.js:1:2)",
  "Err\n  0: rust_begin_unwind",
  "Error!\nstack backtrace:\n   0: std::panicking::foo",
  "panicked at src/main.rs:10:5: boom",
  'Traceback (most recent call last): File "a.py", line 1',
  'Failure\n  File "app.py", line 12, in run',
];

describe("ipc error normalization", () => {
  it("validates ErrorCode allowlist in isAppError", () => {
    expect(
      isAppError({
        code: "DATABASE_CORRUPT",
        message: "Corrupt",
        detail: "page 42",
        recovery: "Restore backup.",
      }),
    ).toBe(true);

    expect(
      isAppError({
        code: "TOTALLY_FAKE_CODE",
        message: "m",
        detail: null,
        recovery: "r",
      }),
    ).toBe(false);

    expect(
      isAppError({
        code: "toString",
        message: "m",
        detail: null,
        recovery: "r",
      }),
    ).toBe(false);
  });

  it("redacts all common stack-trace formats from message, recovery, and detail", () => {
    for (const sample of TRACE_SAMPLES) {
      const normalized = normalizeAppError(
        {
          code: "INTERNAL",
          message: sample,
          detail: sample,
          recovery: sample,
        },
        "Safe fallback.",
      );
      expect(normalized.message).toBe("Safe fallback.");
      expect(normalized.detail).toBe(REDACTED_DETAIL);
      expect(normalized.recovery).toBe("Retry the action or restart CHESSLAB.");
    }

    const safe = normalizeAppError({
      code: "ENGINE_MISSING",
      message: "Stockfish missing.",
      detail: "expected at /opt/engine/stockfish",
      recovery: "Check Settings.",
    });
    expect(safe.detail).toBe("expected at /opt/engine/stockfish");
  });

  it("truncates long messages on Unicode code-point boundaries without splitting surrogate pairs", () => {
    const raw = `${"a".repeat(238)}\u{1F600}${"b".repeat(10)}`;
    const normalized = normalizeAppError(raw);
    const codePoints = Array.from(normalized.message);
    expect(codePoints).toHaveLength(240);
    expect(codePoints[238]).toBe("\u{1F600}");
    expect(codePoints[239]).toBe("…");
    expect(normalized.message.endsWith("…")).toBe(true);
    // No lone high surrogate anywhere in the UTF-16 string.
    for (let i = 0; i < normalized.message.length; i++) {
      const code = normalized.message.charCodeAt(i);
      if (code >= 0xd800 && code <= 0xdbff) {
        const next = normalized.message.charCodeAt(i + 1);
        expect(next).toBeGreaterThanOrEqual(0xdc00);
        expect(next).toBeLessThanOrEqual(0xdfff);
      }
    }
  });

  it("returns IPC_UNAVAILABLE for new domain wrappers outside Tauri runtime", async () => {
    const mod = await import("./ipc");
    expect(mod.ENGINE_UPDATE_EVENT).toBe("chesslab://engine-update");
    expect(mod.ANALYSIS_PROGRESS_EVENT).toBe("chesslab://analysis-progress");
    const fenRes = await mod.explorerValidateFen("8/8/8/8/8/8/8/8 w - - 0 1");
    expect(fenRes.ok).toBe(false);
    if (!fenRes.ok) {
      expect(fenRes.error.code).toBe("IPC_UNAVAILABLE");
    }
    const tbRes = await mod.tablebaseGuidance();
    expect(tbRes.ok).toBe(false);
    const unlistenEngine = await mod.listenEngineUpdate(() => {});
    const unlistenProgress = await mod.listenAnalysisProgress(() => {});
    expect(unlistenEngine).toBeNull();
    expect(unlistenProgress).toBeNull();
  });
});
