// SPDX-License-Identifier: GPL-3.0-or-later

import {
  type ComponentType,
  type LazyExoticComponent,
  lazy,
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

export type ShellScreenId = ScreenId | "vision";

export interface ChesslabNavigateDetail {
  screen?: string;
  gameId?: number | null;
  ply?: number | null;
  fen?: string | null;
}

interface NavContext {
  gameId: number | null;
  ply: number | null;
  fen: string | null;
  nonce: number;
  pastedImage: File | null;
}

interface ShellRoute {
  id: ShellScreenId;
  label: string;
  glyph: string;
  Component: LazyExoticComponent<ComponentType<Record<string, unknown>>>;
}

const VisionScreenLazy = lazy(async () => ({
  default: (await import("../features/vision/VisionScreen")).VisionScreen,
})) as LazyExoticComponent<ComponentType<Record<string, unknown>>>;

const SHELL_ROUTES: readonly ShellRoute[] = [
  ...APP_ROUTES.map((route) => ({
    id: route.id as ShellScreenId,
    label: route.label,
    glyph: route.glyph,
    Component: route.Component as LazyExoticComponent<
      ComponentType<Record<string, unknown>>
    >,
  })),
  {
    id: "vision",
    label: "Screenshot Import",
    glyph: "13",
    Component: VisionScreenLazy,
  },
];

function resolveScreenId(raw?: string): ShellScreenId | null {
  if (!raw) {
    return null;
  }
  const normalized = raw.trim().toLowerCase();
  if (
    normalized === "vision" ||
    normalized === "screenshot" ||
    normalized === "screenshot-import" ||
    normalized === "screenshots"
  ) {
    return "vision";
  }
  if (normalized === "explorer") {
    return "position-explorer";
  }
  if (normalized === "bookmarks" || normalized === "journal") {
    return "bookmarks-journal";
  }
  const match = SHELL_ROUTES.find((route) => route.id === normalized);
  return match ? match.id : null;
}

function isEditableElement(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName.toLowerCase();
  if (tag === "input" || tag === "textarea" || tag === "select") {
    return true;
  }
  return target.isContentEditable;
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
    nonce: 0,
    pastedImage: null,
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
            : nextScreen === "position-explorer"
              ? prev.fen
              : null,
        nonce: prev.nonce + 1,
        pastedImage: null,
      }));
    };

    window.addEventListener("chesslab:navigate", onNavigate);
    return () => {
      window.removeEventListener("chesslab:navigate", onNavigate);
    };
  }, []);

  useEffect(() => {
    // Forward global Ctrl+V image paste straight to Screenshot Import when
    // the user is outside text inputs and not already on Import/Vision.
    const onGlobalPaste = (event: ClipboardEvent) => {
      if (
        isEditableElement(event.target) ||
        activeId === "vision" ||
        activeId === "import"
      ) {
        return;
      }
      const items = event.clipboardData?.items;
      if (!items) {
        return;
      }
      for (const item of Array.from(items)) {
        if (item.kind === "file" && item.type.startsWith("image/")) {
          const file = item.getAsFile();
          if (file) {
            event.preventDefault();
            setNavContext((prev) => ({
              gameId: null,
              ply: null,
              fen: null,
              nonce: prev.nonce + 1,
              pastedImage: file,
            }));
            setActiveId("vision");
            break;
          }
        }
      }
    };

    window.addEventListener("paste", onGlobalPaste);
    return () => {
      window.removeEventListener("paste", onGlobalPaste);
    };
  }, [activeId]);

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
      : activeRoute.id === "position-explorer"
        ? { initialFen: navContext.fen }
        : activeRoute.id === "vision"
          ? { initialImageFile: navContext.pastedImage }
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
                    if (route.id !== "vision") {
                      setNavContext((prev) => ({
                        ...prev,
                        pastedImage: null,
                      }));
                    }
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
            <span title="Paste a PGN or chess screenshot from anywhere">
              Ctrl+V: Paste
            </span>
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
