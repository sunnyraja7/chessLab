// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from "react";
import { type AppError, normalizeAppError } from "../lib/ipc";

export type ScreenStateKind = "empty" | "loading" | "partial" | "error";

interface ScreenStateViewProps {
  kind: ScreenStateKind;
  title: string;
  message: string;
  recovery?: string;
  error?: AppError;
  action?: ReactNode;
}

const STATE_LABELS: Record<ScreenStateKind, string> = {
  empty: "Empty",
  loading: "Loading",
  partial: "Partial",
  error: "Error",
};

/**
 * Reusable honest screen state panel (`docs/SPEC.md` Part 9).
 * Uses both a text badge and visual styling so status is never conveyed by colour alone.
 */
export function ScreenStateView({
  kind,
  title,
  message,
  recovery,
  error,
  action,
}: ScreenStateViewProps) {
  const role = kind === "error" ? "alert" : "status";
  const safeError = error ? normalizeAppError(error, message) : undefined;
  const resolvedMessage = safeError ? safeError.message : message;
  const resolvedRecovery = safeError ? safeError.recovery : recovery;

  return (
    <section
      className={`state-panel state-panel--${kind}`}
      role={role}
      aria-live={kind === "error" ? "assertive" : "polite"}
    >
      <div className="state-header">
        <span className="state-tag">{STATE_LABELS[kind]}</span>
        <h2 className="state-title">{title}</h2>
      </div>
      <p className="state-message">{resolvedMessage}</p>
      {safeError && (
        <p className="state-meta">
          Code: {safeError.code}
          {safeError.detail ? ` — ${safeError.detail}` : ""}
        </p>
      )}
      {resolvedRecovery && (
        <p className="state-recovery">
          <strong>Recovery:</strong> {resolvedRecovery}
        </p>
      )}
      {action && <div className="state-actions">{action}</div>}
    </section>
  );
}
