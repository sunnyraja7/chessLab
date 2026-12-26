// SPDX-License-Identifier: GPL-3.0-or-later

import { Suspense, useCallback, useEffect, useRef, useState } from "react";
import { ErrorBoundary } from "../components/ErrorBoundary";
import { ScreenStateView } from "../components/ScreenStateView";
import { StatusBar } from "../components/StatusBar";
import { DbRecoveryScreen } from "../features/settings/DbRecoveryScreen";
import {
  type AppHealth,
  type AppInfo,
  type DbStatusDto,
  fetchAppHealth,
  fetchAppInfo,
  fetchDbStatus,
  listenSingleInstance,
} from "../lib/ipc";
import { ShortcutProvider, useShortcut } from "../lib/shortcuts";
import { ThemeProvider } from "../lib/theme";
import { APP_ROUTES, type AppRoute, type ScreenId } from "./routes";

function ChessLabMark() {
  return (
    <svg
      className="brand-mark"
      viewBox="0 0 32 32"
      aria-hidden="true"
      focusable="false"
    >
      <rect
        x="2"
        y="2"
        width="28"
        height="28"
        rx="7"
        fill="var(--accent-soft)"
        stroke="var(--accent)"
        strokeWidth="1.75"
      />
      <rect x="8" y="8" width="6" height="6" rx="1" fill="var(--accent)" />
      <rect
        x="18"
        y="8"
        width="6"
        height="6"
        rx="1"
        fill="var(--text-primary)"
        opacity="0.7"
      />
      <rect
        x="8"
        y="18"
        width="6"
        height="6"
        rx="1"
        fill="var(--text-primary)"
        opacity="0.7"
      />
      <rect x="18" y="18" width="6" height="6" rx="1" fill="var(--accent)" />
    </svg>
  );
}

interface AppShellProps {
  initialScreen?: ScreenId;
}

function AppShell({ initialScreen = "dashboard" }: AppShellProps) {
  const [activeId, setActiveId] = useState<ScreenId>(initialScreen);
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [health, setHealth] = useState<AppHealth | null>(null);
  const [dbStatus, setDbStatus] = useState<DbStatusDto | null>(null);
  const [retryingDb, setRetryingDb] = useState(false);
  const [instanceNotice, setInstanceNotice] = useState<string | null>(null);
  const mountedRef = useRef(true);
  const statusReqRef = useRef(0);

  useShortcut(
    "escape",
    () => {
      setInstanceNotice(null);
    },
    instanceNotice !== null,
  );

  const loadStartupStatus = useCallback(async (isRetry: boolean) => {
    const reqId = ++statusReqRef.current;
    if (isRetry) {
      setRetryingDb(true);
    }
    const [infoRes, healthRes, dbRes] = await Promise.all([
      fetchAppInfo(),
      fetchAppHealth(),
      fetchDbStatus(),
    ]);
    if (!mountedRef.current || reqId !== statusReqRef.current) {
      return;
    }
    if (infoRes.ok) {
      setAppInfo(infoRes.data);
    }
    if (healthRes.ok) {
      setHealth(healthRes.data);
    }
    if (dbRes.ok) {
      setDbStatus(dbRes.data);
    } else if (dbRes.error.code !== "IPC_UNAVAILABLE") {
      setDbStatus(null);
    }
    if (isRetry) {
      setRetryingDb(false);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    void loadStartupStatus(false);

    let unlisten: (() => void) | null = null;
    void listenSingleInstance(() => {
      if (mountedRef.current) {
        setInstanceNotice(
          "Another CHESSLAB launch request was received and focused on this window.",
        );
      }
    })
      .then((fn) => {
        if (!mountedRef.current) {
          fn?.();
        } else {
          unlisten = fn;
        }
      })
      .catch(() => {
        // Listener registration failure leaves window usable without throwing.
      });

    return () => {
      mountedRef.current = false;
      unlisten?.();
    };
  }, [loadStartupStatus]);

  if (dbStatus && dbStatus.state !== "ready") {
    return (
      <div className="app-shell">
        <DbRecoveryScreen
          status={dbStatus}
          retrying={retryingDb}
          onRetry={() => void loadStartupStatus(true)}
        />
        <StatusBar appInfo={appInfo} health={health} />
      </div>
    );
  }

  const activeRoute: AppRoute =
    APP_ROUTES.find((route) => route.id === activeId) ??
    (APP_ROUTES[0] as AppRoute);
  const ActiveComponent = activeRoute.Component;

  return (
    <div className="app-shell">
      <div className="app-body">
        <aside className="sidebar">
          <div className="brand">
            <ChessLabMark />
            <div className="brand-text">
              <span className="brand-name">CHESSLAB</span>
              <span className="brand-sub">Offline Chess Coach</span>
            </div>
          </div>

          <nav aria-label="Main navigation" className="nav-list">
            {APP_ROUTES.map((route) => {
              const isCurrent = route.id === activeRoute.id;
              return (
                <button
                  key={route.id}
                  type="button"
                  className="nav-item"
                  aria-current={isCurrent ? "page" : undefined}
                  onClick={() => setActiveId(route.id)}
                >
                  <span className="nav-glyph" aria-hidden="true">
                    {route.glyph}
                  </span>
                  <span>{route.label}</span>
                </button>
              );
            })}
          </nav>

          <div className="sidebar-footer">
            <span>Local-only</span>
            <span className="shortcut-pill">Offline</span>
          </div>
        </aside>

        <main className="main-content">
          {instanceNotice && (
            <div className="inline-banner" role="status">
              <span>{instanceNotice}</span>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => setInstanceNotice(null)}
              >
                Dismiss
              </button>
            </div>
          )}

          <ErrorBoundary key={activeRoute.id} screenName={activeRoute.label}>
            <Suspense
              fallback={
                <ScreenStateView
                  kind="loading"
                  title={`Loading ${activeRoute.label}`}
                  message="Preparing screen module locally."
                />
              }
            >
              <ActiveComponent />
            </Suspense>
          </ErrorBoundary>
        </main>
      </div>

      <StatusBar appInfo={appInfo} health={health} />
    </div>
  );
}

export function App({ initialScreen }: AppShellProps = {}) {
  return (
    <ThemeProvider defaultTheme="dark">
      <ShortcutProvider>
        <AppShell initialScreen={initialScreen} />
      </ShortcutProvider>
    </ThemeProvider>
  );
}
