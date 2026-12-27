// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MaterialChart, type MaterialPoint } from "./MaterialChart";
import {
  countUnanalysedPlies,
  formatPlyLabel,
  SwingGraph,
  type SwingPoint,
} from "./SwingGraph";

class MockResizeObserver {
  callback: ResizeObserverCallback;
  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
  }
  observe() {}
  unobserve() {}
  disconnect() {}
}

beforeEach(() => {
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
  vi.spyOn(HTMLElement.prototype, "clientWidth", "get").mockReturnValue(640);
  vi.spyOn(HTMLElement.prototype, "clientHeight", "get").mockReturnValue(220);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
    width: 640,
    height: 220,
    top: 0,
    left: 0,
    bottom: 220,
    right: 640,
    x: 0,
    y: 0,
    toJSON: () => ({}),
  });
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("SwingGraph", () => {
  it("renders an honest empty state when points are empty or unanalysed", () => {
    const { rerender } = render(<SwingGraph points={[]} />);
    expect(screen.getByTestId("swing-graph-empty")).toBeTruthy();
    expect(screen.getByText(/No analysis data yet/i)).toBeTruthy();

    rerender(
      <SwingGraph
        points={[
          { ply: 0, whiteWinChance: null },
          { ply: 1, san: "e4", whiteWinChance: null },
        ]}
      />,
    );
    expect(screen.getByTestId("swing-graph-empty")).toBeTruthy();
  });

  it("preserves unanalysed gaps without interpolating (connectNulls=false) and shows markers", () => {
    const points: SwingPoint[] = [
      { ply: 0, whiteWinChance: 50, cpWhite: 0 },
      {
        ply: 1,
        san: "e4",
        whiteWinChance: 54,
        cpWhite: 40,
        classification: "book",
      },
      { ply: 2, san: "e5", whiteWinChance: null },
      {
        ply: 3,
        san: "Qh5",
        whiteWinChance: 42,
        cpWhite: -80,
        classification: "mistake",
      },
      {
        ply: 4,
        san: "g6",
        whiteWinChance: 86,
        cpWhite: 480,
        classification: "blunder",
        isCritical: true,
      },
      {
        ply: 5,
        san: "Qxe5+",
        whiteWinChance: 96,
        mateWhite: 3,
        classification: "best",
      },
    ];

    expect(countUnanalysedPlies(points)).toBe(1);
    expect(formatPlyLabel(0)).toBe("Start");
    expect(formatPlyLabel(1, "e4")).toBe("1. e4");
    expect(formatPlyLabel(2, "e5")).toBe("1... e5");

    const { container } = render(
      <SwingGraph points={points} currentPly={4} onSelectPly={vi.fn()} />,
    );

    const section = screen.getByTestId("swing-graph");
    expect(section.getAttribute("data-gap-count")).toBe("1");
    expect(
      screen.getByTestId("swing-graph-partial-badge").textContent,
    ).toContain("Partial (1 unanalysed gap)");

    // Verify Recharts split the SVG path into two disconnected subpaths at the null gap.
    const curve = container.querySelector("path.recharts-area-curve");
    expect(curve).toBeTruthy();
    const dAttr = curve?.getAttribute("d") ?? "";
    const moveCommands = dAttr.match(/M/g) ?? [];
    expect(moveCommands.length).toBeGreaterThanOrEqual(2);

    // Verify mistake + blunder markers were rendered.
    const dots = container.querySelectorAll(".recharts-reference-dot");
    expect(dots.length).toBe(2);
  });
});

describe("MaterialChart", () => {
  it("renders an honest empty state when points are empty or all null", () => {
    const { rerender } = render(<MaterialChart points={[]} />);
    expect(screen.getByTestId("material-chart-empty")).toBeTruthy();

    rerender(
      <MaterialChart
        points={[
          { ply: 0, balance: null },
          { ply: 1, san: "e4", balance: null },
        ]}
      />,
    );
    expect(screen.getByTestId("material-chart-empty")).toBeTruthy();
  });

  it("renders material balance with gap preservation and perspective label", () => {
    const points: MaterialPoint[] = [
      { ply: 0, balance: 0, whiteMaterial: 39, blackMaterial: 39 },
      { ply: 1, san: "e4", balance: 0, whiteMaterial: 39, blackMaterial: 39 },
      { ply: 2, san: "d5", balance: null },
      { ply: 3, san: "exd5", balance: 1, whiteMaterial: 39, blackMaterial: 38 },
      { ply: 4, san: "Qxd5", balance: 0, whiteMaterial: 38, blackMaterial: 38 },
    ];

    const { container } = render(
      <MaterialChart
        points={points}
        perspective="owner"
        currentPly={3}
        onSelectPly={vi.fn()}
      />,
    );

    const section = screen.getByTestId("material-chart");
    expect(section.getAttribute("data-gap-count")).toBe("1");
    expect(screen.getByText(/own − opponent/i)).toBeTruthy();

    const curve = container.querySelector("path.recharts-area-curve");
    expect(curve).toBeTruthy();
    const dAttr = curve?.getAttribute("d") ?? "";
    const moveCommands = dAttr.match(/M/g) ?? [];
    expect(moveCommands.length).toBeGreaterThanOrEqual(2);
  });
});
