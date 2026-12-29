// SPDX-License-Identifier: GPL-3.0-or-later

import { type ComponentType, lazy, type LazyExoticComponent } from "react";

export type ScreenId =
  | "dashboard"
  | "import"
  | "library"
  | "review"
  | "training"
  | "my-insights"
  | "queue"
  | "settings";

export interface AppRoute {
  id: ScreenId;
  label: string;
  glyph: string;
  Component: LazyExoticComponent<ComponentType>;
}

/**
 * Primary sidebar navigation routes.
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
    id: "training",
    label: "Training",
    glyph: "05",
    Component: lazy(async () => ({
      default: (await import("../features/training/TrainingScreen"))
        .TrainingScreen,
    })),
  },
  {
    id: "my-insights",
    label: "My Insights",
    glyph: "06",
    Component: lazy(async () => ({
      default: (await import("../features/insights/MyInsightsScreen"))
        .MyInsightsScreen,
    })),
  },
  {
    id: "queue",
    label: "Queue",
    glyph: "07",
    Component: lazy(async () => ({
      default: (await import("../features/review/QueueScreen")).QueueScreen,
    })),
  },
  {
    id: "settings",
    label: "Settings",
    glyph: "08",
    Component: lazy(async () => ({
      default: (await import("../features/settings/SettingsScreen"))
        .SettingsScreen,
    })),
  },
];
