// SPDX-License-Identifier: GPL-3.0-or-later

import { Component, type ErrorInfo, type ReactNode } from "react";
import { type AppError, normalizeAppError } from "../lib/ipc";
import { ScreenStateView } from "./ScreenStateView";

interface ErrorBoundaryProps {
  screenName: string;
  children: ReactNode;
}

interface ErrorBoundaryState {
  error: AppError | null;
}

/**
 * Per-screen React Error Boundary (`docs/SPEC.md` Part 16).
 * Normalizes thrown `AppError` or unknown errors into a safe `AppError`
 * without displaying raw JavaScript stack traces.
 */
export class ErrorBoundary extends Component<
  ErrorBoundaryProps,
  ErrorBoundaryState
> {
  override state: ErrorBoundaryState = { error: null };

  static getDerivedStateFromError(thrown: unknown): ErrorBoundaryState {
    return {
      error: normalizeAppError(
        thrown,
        "This screen encountered an unexpected rendering error.",
      ),
    };
  }

  override componentDidCatch(_error: Error, _info: ErrorInfo): void {
    // Error details are intentionally kept local inside the normalized AppError state;
    // no telemetry or remote reporting exists (SPEC Part 15.1).
  }

  private readonly handleRetry = (): void => {
    this.setState({ error: null });
  };

  override render(): ReactNode {
    if (this.state.error) {
      return (
        <div className="screen">
          <header className="screen-header">
            <div>
              <h1 className="screen-title">{this.props.screenName}</h1>
              <p className="screen-subtitle">
                Screen isolated to keep the rest of CHESSLAB usable.
              </p>
            </div>
            <span className="phase-badge">Recovered</span>
          </header>
          <ScreenStateView
            kind="error"
            title={`${this.props.screenName} failed to render`}
            message={this.state.error.message}
            error={this.state.error}
            action={
              <button
                type="button"
                className="btn btn-primary"
                onClick={this.handleRetry}
              >
                Retry screen
              </button>
            }
          />
        </div>
      );
    }

    return this.props.children;
  }
}
