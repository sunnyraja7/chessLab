// SPDX-License-Identifier: GPL-3.0-or-later

import { type ComponentType, lazy, type LazyExoticComponent } from "react";

export type ScreenId =
  | "dashboard"
  | "import"
  | "library"
  | "review"
  | "position-explorer"
  | "training"
  | "repertoire"
  | "progress"
  | "weaknesses"
  | "bookmarks-journal"
  | "queue"
  | "settings";

export interface AppRoute {
  id: ScreenId;
  label: string;
  glyph: string;
  Component: LazyExoticComponent<ComponentType>;
}

/**
 * Canonical 12-screen navigation matching `docs/SPEC.md` Part 9 verbatim.
 * Every screen is lazily imported so unused views stay out of the startup chunk.
 */
export const APP_ROUTES: readonly AppRoute[] = [
  {
    id: "dashboard",
    label: "Dashboard",
    glyph: "01",
    Component: lazy(async () => ({
      default: (await import("../features/dashboard/DashboardScreen"))
        .DashboardScreen,
    })),
  },
  {
    id: "import",
    label: "Import",
    glyph: "02",
    Component: lazy(async () => ({
      default: (await import("../features/import/ImportScreen")).ImportScreen,
    })),
  },
  {
    id: "library",
    label: "Library",
    glyph: "03",
    Component: lazy(async () => ({
      default: (await import("../features/library/LibraryScreen"))
        .LibraryScreen,
    })),
  },
  {
    id: "review",
    label: "Review",
    glyph: "04",
    Component: lazy(async () => ({
      default: (await import("../features/review/ReviewScreen")).ReviewScreen,
    })),
  },
  {
    id: "position-explorer",
    label: "Position Explorer",
    glyph: "05",
    Component: lazy(async () => ({
      default: (await import("../features/board/PositionExplorerScreen"))
        .PositionExplorerScreen,
    })),
  },
  {
    id: "training",
    label: "Training",
    glyph: "06",
    Component: lazy(async () => ({
      default: (await import("../features/training/TrainingScreen"))
        .TrainingScreen,
    })),
  },
  {
    id: "repertoire",
    label: "Repertoire",
    glyph: "07",
    Component: lazy(async () => ({
      default: (await import("../features/repertoire/RepertoireScreen"))
        .RepertoireScreen,
    })),
  },
  {
    id: "progress",
    label: "Progress",
    glyph: "08",
    Component: lazy(async () => ({
      default: (await import("../features/progress/ProgressScreen"))
        .ProgressScreen,
    })),
  },
  {
    id: "weaknesses",
    label: "Weaknesses",
    glyph: "09",
    Component: lazy(async () => ({
      default: (await import("../features/patterns/WeaknessesScreen"))
        .WeaknessesScreen,
    })),
  },
  {
    id: "bookmarks-journal",
    label: "Bookmarks & Journal",
    glyph: "10",
    Component: lazy(async () => ({
      default: (await import("../features/library/BookmarksJournalScreen"))
        .BookmarksJournalScreen,
    })),
  },
  {
    id: "queue",
    label: "Queue",
    glyph: "11",
    Component: lazy(async () => ({
      default: (await import("../features/review/QueueScreen")).QueueScreen,
    })),
  },
  {
    id: "settings",
    label: "Settings",
    glyph: "12",
    Component: lazy(async () => ({
      default: (await import("../features/settings/SettingsScreen"))
        .SettingsScreen,
    })),
  },
];
