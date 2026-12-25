// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { type AppError, REDACTED_DETAIL } from "../lib/ipc";
import { ErrorBoundary } from "./ErrorBoundary";
import { ScreenStateView } from "./ScreenStateView";

beforeEach(() => {
  vi.spyOn(console, "error").mockImplementation(() => {});
});

afterEach(() => {
  cleanup();
  vi.restoreAllMocks();
});

function CrashWith({ value }: { value: unknown }): never {
  throw value;
}

function FlakyScreen({ shouldThrow }: { shouldThrow: boolean }) {
  if (shouldThrow) {
    throw new Error("Crash happened\n    at FlakyScreen (src/Flaky.tsx:9:3)");
  }
  return <p>Recovered content</p>;
}

describe("ErrorBoundary", () => {
  it("renders structured AppError fields cleanly", () => {
    const appErr: AppError = {
      code: "DATABASE_CORRUPT",
      message: "Database integrity check failed.",
      detail: "page 42 mismatch",
      recovery: "Restore a verified backup from Settings.",
    };

    render(
      <ErrorBoundary screenName="Library">
        <CrashWith value={appErr} />
      </ErrorBoundary>,
    );

    expect(screen.getByRole("alert")).toBeTruthy();
    expect(screen.getByText("Database integrity check failed.")).toBeTruthy();
    expect(screen.getByText(/DATABASE_CORRUPT/)).toBeTruthy();
    expect(screen.getByText(/page 42 mismatch/)).toBeTruthy();
    expect(
      screen.getByText(/Restore a verified backup from Settings\./),
    ).toBeTruthy();
  });

  it("strips raw stack traces from unknown Errors and recovers on Retry screen", () => {
    const { rerender } = render(
      <ErrorBoundary screenName="Review">
        <FlakyScreen shouldThrow />
      </ErrorBoundary>,
    );

    const alertText = screen.getByRole("alert").textContent ?? "";
    expect(alertText).toContain("INTERNAL");
    expect(alertText).not.toContain("Flaky.tsx");
    expect(alertText).not.toContain("at FlakyScreen");

    rerender(
      <ErrorBoundary screenName="Review">
        <FlakyScreen shouldThrow={false} />
      </ErrorBoundary>,
    );
    fireEvent.click(screen.getByRole("button", { name: "Retry screen" }));
    expect(screen.getByText("Recovered content")).toBeTruthy();
  });

  it("redacts raw stack traces from AppError.detail in ErrorBoundary and direct ScreenStateView props", () => {
    const traceDetail =
      "thread 'main' panicked at src/lib.rs:99:1\nstack backtrace:\n   0: foo::bar";
    const leakyErr: AppError = {
      code: "INTERNAL",
      message: "Safe message.",
      detail: traceDetail,
      recovery: "Retry.",
    };

    const { unmount } = render(
      <ScreenStateView
        kind="error"
        title="Backend fault"
        message="Fallback message."
        error={leakyErr}
      />,
    );

    const directAlert = screen.getByRole("alert").textContent ?? "";
    expect(directAlert).toContain(REDACTED_DETAIL);
    expect(directAlert).not.toContain("panicked at");
    expect(directAlert).not.toContain("stack backtrace:");
    expect(directAlert).not.toContain("foo::bar");
    unmount();

    render(
      <ErrorBoundary screenName="Settings">
        <CrashWith value={leakyErr} />
      </ErrorBoundary>,
    );
    const boundaryAlert = screen.getByRole("alert").textContent ?? "";
    expect(boundaryAlert).toContain(REDACTED_DETAIL);
    expect(boundaryAlert).not.toContain("panicked at");
    expect(boundaryAlert).not.toContain("foo::bar");
  });
});
