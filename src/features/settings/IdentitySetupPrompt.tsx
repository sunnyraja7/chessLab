// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useState } from "react";
import {
  type AppError,
  type IdentityRematchSummary,
  identitiesAdd,
  identitiesRematch,
} from "../../lib/ipc";

export interface IdentitySetupModalProps {
  onSaved: (
    summary: IdentityRematchSummary | null,
    savedNames: string[],
  ) => void;
  onDismiss: () => void;
}

/**
 * Friendly first-run & empty-identities setup prompt asking for the owner's
 * Chess.com and/or Lichess usernames so CHESSLAB immediately matches games,
 * computes personal statistics, and creates puzzles from stored analysis.
 */
export function IdentitySetupModal({
  onSaved,
  onDismiss,
}: IdentitySetupModalProps) {
  const idPrefix = useId();
  const [chessCom, setChessCom] = useState("");
  const [lichess, setLichess] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<AppError | null>(null);

  const handleSubmit = async (event: React.FormEvent) => {
    event.preventDefault();
    const cc = chessCom.trim();
    const li = lichess.trim();
    if (!cc && !li) {
      setError({
        code: "INVALID_INPUT",
        message: "Enter at least one username (Chess.com or Lichess).",
        detail: null,
        recovery:
          "Type your Chess.com or Lichess username, or click Skip for now.",
      });
      return;
    }

    setSaving(true);
    setError(null);
    const savedNames: string[] = [];

    if (cc) {
      const res = await identitiesAdd("chess.com", cc);
      if (!res.ok) {
        setSaving(false);
        setError(res.error);
        return;
      }
      savedNames.push(`${res.data.username} (Chess.com)`);
    }

    if (li) {
      const res = await identitiesAdd("lichess", li);
      if (!res.ok) {
        setSaving(false);
        setError(res.error);
        return;
      }
      savedNames.push(`${res.data.username} (Lichess)`);
    }

    const rematchRes = await identitiesRematch();
    const summary = rematchRes.ok ? rematchRes.data : null;

    setSaving(false);
    window.dispatchEvent(new CustomEvent("chesslab:identities-changed"));
    onSaved(summary, savedNames);
  };

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby={`${idPrefix}-title`}
      style={{
        position: "fixed",
        inset: 0,
        zIndex: 1000,
        display: "flex",
        alignItems: "center",
        justifyContent: "center",
        backgroundColor: "rgba(0, 0, 0, 0.55)",
        padding: "20px",
      }}
    >
      <form
        className="card"
        onSubmit={(e) => void handleSubmit(e)}
        style={{
          width: "100%",
          maxWidth: "460px",
          display: "flex",
          flexDirection: "column",
          gap: "14px",
        }}
      >
        <div>
          <h2
            id={`${idPrefix}-title`}
            className="card-title"
            style={{ margin: 0 }}
          >
            Welcome to CHESSLAB — set your usernames
          </h2>
          <p className="card-text" style={{ marginTop: "6px" }}>
            Enter your Chess.com and/or Lichess usernames so CHESSLAB knows
            which colour you played. Existing games will be matched
            automatically and any missing puzzles will be created right away.
          </p>
        </div>

        {error && (
          <div
            className="state-panel state-panel--error"
            role="alert"
            style={{ padding: "10px 12px" }}
          >
            <span style={{ fontSize: "13px" }}>{error.message}</span>
          </div>
        )}

        <label
          htmlFor={`${idPrefix}-chesscom`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "13px",
          }}
        >
          <span>Chess.com username</span>
          <input
            id={`${idPrefix}-chesscom`}
            type="text"
            className="input"
            placeholder="e.g. your_chesscom_name"
            value={chessCom}
            onChange={(e) => setChessCom(e.target.value)}
            disabled={saving}
          />
        </label>

        <label
          htmlFor={`${idPrefix}-lichess`}
          style={{
            display: "flex",
            flexDirection: "column",
            gap: "4px",
            fontSize: "13px",
          }}
        >
          <span>Lichess username</span>
          <input
            id={`${idPrefix}-lichess`}
            type="text"
            className="input"
            placeholder="e.g. your_lichess_name"
            value={lichess}
            onChange={(e) => setLichess(e.target.value)}
            disabled={saving}
          />
        </label>

        <div
          className="btn-group"
          style={{ justifyContent: "flex-end", marginTop: "4px" }}
        >
          <button
            type="button"
            className="btn"
            onClick={onDismiss}
            disabled={saving}
          >
            Skip for now
          </button>
          <button type="submit" className="btn btn-primary" disabled={saving}>
            {saving ? "Saving..." : "Save & match games"}
          </button>
        </div>
      </form>
    </div>
  );
}
