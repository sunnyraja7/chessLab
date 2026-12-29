// SPDX-License-Identifier: GPL-3.0-or-later

import {
  createContext,
  type ReactNode,
  useCallback,
  useContext,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import {
  type AppError,
  fetchSetting,
  isTauriRuntimeAvailable,
  updateSetting,
} from "./ipc";

export type ThemeMode = "dark" | "light";
export type BoardThemeId = "sage" | "wood" | "slate";

export interface BoardThemeOption {
  id: BoardThemeId;
  label: string;
  lightHex: string;
  darkHex: string;
}

export const BOARD_THEMES: readonly BoardThemeOption[] = [
  {
    id: "sage",
    label: "Sage & Stone",
    lightHex: "#d9d6cc",
    darkHex: "#6f8679",
  },
  {
    id: "wood",
    label: "Classic Wood",
    lightHex: "#e8cfa6",
    darkHex: "#9b6b43",
  },
  { id: "slate", label: "Slate Blue", lightHex: "#dce3ea", darkHex: "#5f748c" },
];

export const BOARD_THEME_STORAGE_KEY = "chesslab:boardTheme";

function readInitialBoardTheme(): BoardThemeId {
  try {
    const raw = window.localStorage.getItem(BOARD_THEME_STORAGE_KEY);
    if (raw === "sage" || raw === "wood" || raw === "slate") {
      return raw;
    }
  } catch {
    // Ignore storage access errors.
  }
  return "sage";
}

interface ThemeContextValue {
  theme: ThemeMode;
  setTheme: (theme: ThemeMode) => void;
  toggleTheme: () => void;
  themePersistError: AppError | null;
  boardTheme: BoardThemeId;
  setBoardTheme: (theme: BoardThemeId) => void;
}

const ThemeContext = createContext<ThemeContextValue | null>(null);

interface ThemeProviderProps {
  defaultTheme?: ThemeMode;
  children: ReactNode;
}

function parseThemeSetting(rawJson: string): ThemeMode | null {
  try {
    const parsed: unknown = JSON.parse(rawJson);
    if (parsed === "dark" || parsed === "light") {
      return parsed;
    }
    return null;
  } catch {
    return null;
  }
}

/**
 * Manages the active UI theme (`dark` default per SPEC Part 9), hydrating from
 * and persisting into local SQLite settings when the Tauri backend is available.
 */
export function ThemeProvider({
  defaultTheme = "dark",
  children,
}: ThemeProviderProps) {
  const [theme, setThemeState] = useState<ThemeMode>(defaultTheme);
  const [boardTheme, setBoardThemeState] = useState<BoardThemeId>(() =>
    readInitialBoardTheme(),
  );
  const [themePersistError, setThemePersistError] = useState<AppError | null>(
    null,
  );
  const userChangedRef = useRef(false);
  const mountedRef = useRef(true);
  const persistSeqRef = useRef(0);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  useEffect(() => {
    document.documentElement.dataset.theme = theme;
  }, [theme]);

  useEffect(() => {
    document.documentElement.dataset.boardTheme = boardTheme;
  }, [boardTheme]);

  const setBoardTheme = useCallback((next: BoardThemeId) => {
    setBoardThemeState(next);
    try {
      window.localStorage.setItem(BOARD_THEME_STORAGE_KEY, next);
    } catch {
      // Ignore storage access errors.
    }
  }, []);

  useEffect(() => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    let active = true;
    void fetchSetting("theme").then((res) => {
      if (!active || userChangedRef.current || !res.ok) {
        return;
      }
      const hydrated = parseThemeSetting(res.data.value_json);
      if (hydrated) {
        setThemeState(hydrated);
      }
    });
    return () => {
      active = false;
    };
  }, []);

  const persistTheme = useCallback((next: ThemeMode) => {
    if (!isTauriRuntimeAvailable()) {
      return;
    }
    const seq = ++persistSeqRef.current;
    void updateSetting("theme", JSON.stringify(next)).then((res) => {
      if (!mountedRef.current || seq !== persistSeqRef.current) {
        return;
      }
      setThemePersistError(res.ok ? null : res.error);
    });
  }, []);

  const setTheme = useCallback(
    (next: ThemeMode) => {
      userChangedRef.current = true;
      setThemeState(next);
      persistTheme(next);
    },
    [persistTheme],
  );

  const toggleTheme = useCallback(() => {
    userChangedRef.current = true;
    setThemeState((current) => {
      const next = current === "dark" ? "light" : "dark";
      persistTheme(next);
      return next;
    });
  }, [persistTheme]);

  const value = useMemo(
    () => ({
      theme,
      setTheme,
      toggleTheme,
      themePersistError,
      boardTheme,
      setBoardTheme,
    }),
    [
      theme,
      setTheme,
      toggleTheme,
      themePersistError,
      boardTheme,
      setBoardTheme,
    ],
  );

  return (
    <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>
  );
}

export function useTheme(): ThemeContextValue {
  const ctx = useContext(ThemeContext);
  if (!ctx) {
    throw new Error("useTheme must be used within a ThemeProvider");
  }
  return ctx;
}
