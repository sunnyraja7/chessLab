// SPDX-License-Identifier: GPL-3.0-or-later

import {
  type ComponentType,
  type LazyExoticComponent,
  Suspense,
  useCallback,
  useEffect,
  useRef,
  useState,
} from "react";
import { ErrorBoundary } from "../components/ErrorBoundary";
import { ScreenStateView } from "../components/ScreenStateView";
import { StatusBar } from "../components/StatusBar";
import { DbRecoveryScreen } from "../features/settings/DbRecoveryScreen";
import { IdentitySetupModal } from "../features/settings/IdentitySetupPrompt";
import {
  type AppHealth,
  type AppInfo,
  type DbStatusDto,
  fetchAppHealth,
  fetchAppInfo,
  fetchDbStatus,
  identitiesList,
  listenSingleInstance,
} from "../lib/ipc";
import { ShortcutProvider, useShortcut } from "../lib/shortcuts";
import { ThemeProvider } from "../lib/theme";
import { APP_ROUTES, type ScreenId } from "./routes";

export type ShellScreenId = ScreenId;

export interface ChesslabNavigateDetail {
  screen?: string;
  gameId?: number | null;
  ply?: number | null;
  fen?: string | null;
  tab?: string | null;
  practiceFen?: string | null;
  practiceGameId?: number | null;
  practicePly?: number | null;
  practiceQueue?: readonly unknown[] | null;
}

interface NavContext {
  gameId: number | null;
  ply: number | null;
  fen: string | null;
  tab: string | null;
  nonce: number;
}

interface ShellRoute {
  id: ShellScreenId;
  label: string;
  glyph: string;
  Component: LazyExoticComponent<ComponentType<Record<string, unknown>>>;
}

const SHELL_ROUTES: readonly ShellRoute[] = APP_ROUTES.map((route) => ({
  id: route.id,
  label: route.label,
  glyph: route.glyph,
  Component: route.Component as LazyExoticComponent<
    ComponentType<Record<string, unknown>>
  >,
}));

function resolveScreenId(raw?: string): ShellScreenId | null {
  if (!raw) {
    return null;
  }
  const normalized = raw.trim().toLowerCase();
  if (normalized === "explorer" || normalized === "position-explorer") {
    return "training";
  }
  if (
    normalized === "progress" ||
    normalized === "weaknesses" ||
    normalized === "insights"
  ) {
    return "my-insights";
  }
  const match = SHELL_ROUTES.find((route) => route.id === normalized);
  return match ? match.id : null;
}

function resolveDefaultTab(
  raw?: string,
  explicitTab?: string | null,
): string | null {
  if (explicitTab) {
    return explicitTab;
  }
  if (!raw) {
    return null;
  }
  const normalized = raw.trim().toLowerCase();
  if (normalized === "explorer" || normalized === "position-explorer") {
    return "free-board";
  }
  if (normalized === "progress") {
    return "progress";
  }
  if (normalized === "weaknesses") {
    return "weaknesses";
  }
  return null;
}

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
  initialScreen?: ShellScreenId;
}

function AppShell({ initialScreen = "dashboard" }: AppShellProps) {
  const [activeId, setActiveId] = useState<ShellScreenId>(initialScreen);
  const [navContext, setNavContext] = useState<NavContext>({
    gameId: null,
    ply: null,
    fen: null,
    tab: null,
    nonce: 0,
  });
  const [appInfo, setAppInfo] = useState<AppInfo | null>(null);
  const [health, setHealth] = useState<AppHealth | null>(null);
  const [dbStatus, setDbStatus] = useState<DbStatusDto | null>(null);
  const [retryingDb, setRetryingDb] = useState(false);
  const [instanceNotice, setInstanceNotice] = useState<string | null>(null);
  const [identitiesEmpty, setIdentitiesEmpty] = useState(false);
  const [identityModalOpen, setIdentityModalOpen] = useState(false);
  const [identitySavedNotice, setIdentitySavedNotice] = useState<string | null>(
    null,
  );
  const mountedRef = useRef(true);
  const statusReqRef = useRef(0);
  const identityPromptShownRef = useRef(false);

  const checkIdentities = useCallback(async (allowAutoModal: boolean) => {
    const res = await identitiesList();
    if (!mountedRef.current || !res.ok) {
      return;
    }
    const empty = res.data.length === 0;
    setIdentitiesEmpty(empty);
    if (empty && allowAutoModal && !identityPromptShownRef.current) {
      let dismissed = false;
      try {
        dismissed =
          window.sessionStorage.getItem("chesslab:identityPromptDismissed") ===
          "1";
      } catch {
        dismissed = false;
      }
      if (!dismissed) {
        identityPromptShownRef.current = true;
        setIdentityModalOpen(true);
      }
    }
  }, []);

  useShortcut(
    "escape",
    () => {
      setInstanceNotice(null);
    },
    instanceNotice !== null,
  );

  const loadStartupStatus = useCallback(
    async (isRetry: boolean) => {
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
        if (dbRes.data.state === "ready") {
          void checkIdentities(true);
        }
      } else if (dbRes.error.code !== "IPC_UNAVAILABLE") {
        setDbStatus(null);
      }
      if (isRetry) {
        setRetryingDb(false);
      }
    },
    [checkIdentities],
  );

  useEffect(() => {
    const onIdentitiesChanged = () => {
      if (mountedRef.current) {
        void checkIdentities(false);
      }
    };
    window.addEventListener("chesslab:identities-changed", onIdentitiesChanged);
    return () => {
      window.removeEventListener(
        "chesslab:identities-changed",
        onIdentitiesChanged,
      );
    };
  }, [checkIdentities]);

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

  useEffect(() => {
    const onNavigate = (event: Event) => {
      const detail = (event as CustomEvent<ChesslabNavigateDetail>).detail;
      if (!detail || typeof detail !== "object") {
        return;
      }
      const nextScreen = resolveScreenId(detail.screen);
      const nextTab = resolveDefaultTab(detail.screen, detail.tab);
      if (nextScreen) {
        setActiveId(nextScreen);
      }
      setNavContext((prev) => ({
        gameId:
          detail.gameId !== undefined
            ? (detail.gameId ?? null)
            : nextScreen === "review"
              ? prev.gameId
              : null,
        ply:
          detail.ply !== undefined
            ? (detail.ply ?? null)
            : nextScreen === "review"
              ? prev.ply
              : null,
        fen:
          detail.fen !== undefined
            ? (detail.fen ?? null)
            : nextScreen === "training"
              ? prev.fen
              : null,
        tab: nextTab,
        nonce: prev.nonce + 1,
      }));
    };

    window.addEventListener("chesslab:navigate", onNavigate);
    return () => {
      window.removeEventListener("chesslab:navigate", onNavigate);
    };
  }, []);

  if (dbStatus && dbStatus.state !== "ready") {
    return (
      <div className="app-shell">
        <DbRecoveryScreen
          status={dbStatus}
          retrying={retryingDb}
          onRetry={() => void loadStartupStatus(true)}
        />
        <StatusBar
          appInfo={appInfo}
          health={health}
          backupReminder={dbStatus.backup_reminder}
        />
      </div>
    );
  }

  const activeRoute: ShellRoute =
    SHELL_ROUTES.find((route) => route.id === activeId) ??
    (SHELL_ROUTES[0] as ShellRoute);
  const ActiveComponent = activeRoute.Component;

  const routeProps: Record<string, unknown> =
    activeRoute.id === "review"
      ? { gameId: navContext.gameId, initialPly: navContext.ply }
      : activeRoute.id === "training"
        ? {
            initialTab:
              navContext.tab === "free-board" ? "free-board" : "practice",
            initialFen: navContext.fen,
          }
        : activeRoute.id === "my-insights" && navContext.tab
          ? { initialTab: navContext.tab }
          : {};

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
            {SHELL_ROUTES.map((route) => {
              const isCurrent = route.id === activeRoute.id;
              return (
                <button
                  key={route.id}
                  type="button"
                  className="nav-item"
                  aria-current={isCurrent ? "page" : undefined}
                  onClick={() => {
                    setActiveId(route.id);
                  }}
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
            <span title="Paste a PGN from anywhere">Ctrl+V: Paste</span>
            <span className="shortcut-pill">Offline</span>
          </div>
        </aside>

        <main className="main-content">
          {identitySavedNotice && (
            <div className="inline-banner" role="status">
              <span>{identitySavedNotice}</span>
              <button
                type="button"
                className="btn btn-compact"
                onClick={() => setIdentitySavedNotice(null)}
              >
                Dismiss
              </button>
            </div>
          )}

          {identitiesEmpty && (
            <section
              className="inline-banner"
              aria-label="Set up your chess usernames"
            >
              <span>
                Add your Chess.com or Lichess username so CHESSLAB knows which
                colour you played and can compute personal stats and puzzles.
              </span>
              <button
                type="button"
                className="btn btn-compact btn-primary"
                onClick={() => setIdentityModalOpen(true)}
              >
                Set up usernames
              </button>
            </section>
          )}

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
              <ActiveComponent {...routeProps} />
            </Suspense>
          </ErrorBoundary>
        </main>
      </div>

      <StatusBar
        appInfo={appInfo}
        health={health}
        backupReminder={dbStatus?.backup_reminder ?? null}
      />

      {identityModalOpen && (
        <IdentitySetupModal
          onSaved={(summary, savedNames) => {
            setIdentityModalOpen(false);
            setIdentitiesEmpty(false);
            const extra = summary
              ? ` Re-matched ${summary.games_updated} game(s) and created ${summary.puzzles_created} puzzle(s).`
              : "";
            setIdentitySavedNotice(
              `Saved ${savedNames.join(" and ")}.${extra}`,
            );
          }}
          onDismiss={() => {
            try {
              window.sessionStorage.setItem(
                "chesslab:identityPromptDismissed",
                "1",
              );
            } catch {
              // Ignore storage errors cleanly.
            }
            setIdentityModalOpen(false);
          }}
        />
      )}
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
