// SPDX-License-Identifier: GPL-3.0-or-later

import type { Api } from "@lichess-org/chessground/api";
import type { Config } from "@lichess-org/chessground/config";
import {
  act,
  cleanup,
  fireEvent,
  render,
  screen,
} from "@testing-library/react";
import { StrictMode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  CBURNETT_PIECE_URLS,
  ChessBoard,
  EvalBar,
  evalToWhitePercent,
  expectedScoreWhite,
  formatEval,
  PositionSetup,
  PromotionChooser,
  STARTING_FEN,
} from "./index";

const cgTracker = vi.hoisted(() => ({
  instances: 0,
  destroyed: 0,
  lastConfig: null as Config | null,
  setCalls: [] as Config[],
  redrawCalls: 0,
}));

vi.mock("@lichess-org/chessground", async (importOriginal) => {
  const actual =
    await importOriginal<typeof import("@lichess-org/chessground")>();
  return {
    ...actual,
    Chessground(element: HTMLElement, config?: Config): Api {
      cgTracker.instances += 1;
      cgTracker.lastConfig = config ?? null;
      const api = actual.Chessground(element, config);
      const origSet = api.set.bind(api);
      const origDestroy = api.destroy.bind(api);
      const origRedrawAll = api.redrawAll.bind(api);
      api.set = (nextConfig: Config) => {
        cgTracker.lastConfig = nextConfig;
        cgTracker.setCalls.push(nextConfig);
        origSet(nextConfig);
      };
      api.redrawAll = () => {
        cgTracker.redrawCalls += 1;
        origRedrawAll();
      };
      api.destroy = () => {
        cgTracker.destroyed += 1;
        origDestroy();
      };
      return api;
    },
  };
});

class MockResizeObserver {
  static lastInstance: MockResizeObserver | null = null;
  callback: ResizeObserverCallback;
  disconnected = false;

  constructor(callback: ResizeObserverCallback) {
    this.callback = callback;
    MockResizeObserver.lastInstance = this;
  }

  observe() {}
  unobserve() {}
  disconnect() {
    this.disconnected = true;
  }
}

beforeEach(() => {
  cgTracker.instances = 0;
  cgTracker.destroyed = 0;
  cgTracker.lastConfig = null;
  cgTracker.setCalls = [];
  cgTracker.redrawCalls = 0;
  MockResizeObserver.lastInstance = null;
  vi.stubGlobal("ResizeObserver", MockResizeObserver);
});

afterEach(() => {
  cleanup();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

describe("CBURNETT piece assets", () => {
  it("bundles all 12 Wikimedia Commons cburnett SVG URLs", () => {
    const keys = Object.keys(CBURNETT_PIECE_URLS);
    expect(keys.sort()).toEqual([
      "bB",
      "bK",
      "bN",
      "bP",
      "bQ",
      "bR",
      "wB",
      "wK",
      "wN",
      "wP",
      "wQ",
      "wR",
    ]);
    for (const url of Object.values(CBURNETT_PIECE_URLS)) {
      expect(typeof url).toBe("string");
      expect(url.length).toBeGreaterThan(0);
    }
  });
});

describe("ChessBoard", () => {
  it("mounts safely under React 19 StrictMode and cleans up on unmount", () => {
    const { container, unmount } = render(
      <StrictMode>
        <ChessBoard fen={STARTING_FEN} ariaLabel="Main analysis board" />
      </StrictMode>,
    );

    expect(
      screen.getByRole("region", { name: "Main analysis board" }),
    ).toBeTruthy();
    // StrictMode mounts, destroys, and remounts once — leaving exactly 1 active board.
    expect(cgTracker.instances).toBe(2);
    expect(cgTracker.destroyed).toBe(1);
    expect(container.querySelectorAll("cg-board").length).toBe(1);

    // ResizeObserver triggers redrawAll without error.
    MockResizeObserver.lastInstance?.callback([], {} as ResizeObserver);
    expect(cgTracker.redrawCalls).toBe(1);

    unmount();
    expect(cgTracker.destroyed).toBe(2);
    expect(MockResizeObserver.lastInstance?.disconnected).toBe(true);
    expect(container.querySelectorAll("cg-board").length).toBe(0);
  });

  it("supports flip orientation, read-only mode, check/checkmate, and move arrows", () => {
    const mateFen = "6k1/6Q1/6K1/8/8/8/8/8 b - - 0 1";
    const { rerender } = render(
      <ChessBoard
        fen={mateFen}
        orientation="black"
        readOnly
        bestMove="f7g7"
        playedMove="f7f8"
        playedMoveBrush="red"
      />,
    );

    const boardRegion = screen.getByRole("region", { name: "Chess board" });
    expect(boardRegion.getAttribute("data-orientation")).toBe("black");
    expect(boardRegion.getAttribute("data-readonly")).toBe("true");
    expect(boardRegion.getAttribute("data-check")).toBe("true");
    expect(boardRegion.getAttribute("data-checkmate")).toBe("true");
    expect(screen.getByRole("status").textContent).toBe("Checkmate");
    expect(cgTracker.lastConfig?.viewOnly).toBe(true);
    expect(cgTracker.lastConfig?.highlight?.custom?.get("g8")).toBe(
      "checkmate",
    );
    expect(cgTracker.lastConfig?.drawable?.autoShapes).toEqual([
      { orig: "f7", dest: "f8", brush: "red" },
      { orig: "f7", dest: "g7", brush: "green" },
    ]);

    rerender(
      <ChessBoard fen={STARTING_FEN} orientation="white" readOnly={false} />,
    );
    expect(boardRegion.getAttribute("data-orientation")).toBe("white");
    expect(boardRegion.getAttribute("data-readonly")).toBe("false");
    expect(cgTracker.lastConfig?.movable?.dests?.get("e2")?.sort()).toEqual([
      "e3",
      "e4",
    ]);
  });

  it("passes ranksPosition 'left' and renders contrasting coord-dark/coord-light classes in white and black orientations", () => {
    const { container, rerender } = render(
      <ChessBoard fen={STARTING_FEN} orientation="white" />,
    );

    expect(cgTracker.lastConfig?.ranksPosition).toBe("left");

    const getCoordClasses = (selector: string) =>
      new Map(
        Array.from(container.querySelectorAll(selector)).map((el) => [
          el.textContent ?? "",
          el,
        ]),
      );

    const whiteRanks = getCoordClasses("coords.ranks coord");
    const whiteFiles = getCoordClasses("coords.files coord");
    expect(container.querySelector("coords.ranks.left")).toBeTruthy();
    expect(whiteRanks.get("1")?.classList.contains("coord-dark")).toBe(true);
    expect(whiteRanks.get("8")?.classList.contains("coord-light")).toBe(true);
    expect(whiteFiles.get("a")?.classList.contains("coord-dark")).toBe(true);
    expect(whiteFiles.get("h")?.classList.contains("coord-light")).toBe(true);

    rerender(<ChessBoard fen={STARTING_FEN} orientation="black" />);

    expect(cgTracker.lastConfig?.ranksPosition).toBe("left");
    const blackRanks = getCoordClasses("coords.ranks coord");
    const blackFiles = getCoordClasses("coords.files coord");
    expect(container.querySelector("coords.ranks.black.left")).toBeTruthy();
    expect(blackRanks.get("1")?.classList.contains("coord-light")).toBe(true);
    expect(blackFiles.get("a")?.classList.contains("coord-light")).toBe(true);
    expect(blackRanks.get("8")?.classList.contains("coord-dark")).toBe(true);
    expect(blackFiles.get("h")?.classList.contains("coord-dark")).toBe(true);
  });

  it("opens PromotionChooser on promotion moves and emits selected piece", () => {
    const onMove = vi.fn();
    const promoFen = "k7/4P3/8/8/8/8/8/4K3 w - - 0 1";
    render(<ChessBoard fen={promoFen} onMove={onMove} />);

    // Simulate chessground invoking movable.events.after for e7 -> e8.
    const after = cgTracker.lastConfig?.movable?.events?.after;
    expect(after).toBeDefined();
    act(() => {
      after?.("e7", "e8", { premove: false });
    });

    expect(screen.getByTestId("promotion-dialog")).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: "Promote to Knight" }));
    expect(onMove).toHaveBeenCalledTimes(1);
    expect(onMove).toHaveBeenCalledWith(
      expect.objectContaining({
        from: "e7",
        to: "e8",
        promotion: "n",
        uci: "e7e8n",
        san: "e8=N",
      }),
    );
    expect(screen.queryByTestId("promotion-dialog")).toBeNull();
  });

  it("normalizes rook-target castling moves emitted by chessground", () => {
    const onMove = vi.fn();
    const castleFen = "4k3/8/8/8/8/8/8/4K2R w K - 0 1";
    render(<ChessBoard fen={castleFen} onMove={onMove} />);

    act(() => {
      cgTracker.lastConfig?.movable?.events?.after?.("e1", "h1", {
        premove: false,
      });
    });
    expect(onMove).toHaveBeenCalledWith(
      expect.objectContaining({
        from: "e1",
        to: "g1",
        uci: "e1g1",
        san: "O-O",
      }),
    );
  });
});

describe("PromotionChooser", () => {
  it("focuses Queen button, handles hotkeys, and cancels on Escape", () => {
    const onSelect = vi.fn();
    const onCancel = vi.fn();
    render(
      <PromotionChooser
        color="black"
        square="a1"
        onSelect={onSelect}
        onCancel={onCancel}
      />,
    );

    const queenBtn = screen.getByRole("button", { name: "Promote to Queen" });
    expect(document.activeElement).toBe(queenBtn);

    fireEvent.keyDown(window, { key: "r" });
    expect(onSelect).toHaveBeenCalledWith("r");

    fireEvent.keyDown(window, { key: "Escape" });
    expect(onCancel).toHaveBeenCalledTimes(1);
  });
});

describe("EvalBar", () => {
  it("formats centipawns, mate scores, and unanalysed dashes", () => {
    expect(formatEval({ cpWhite: 140 })).toBe("+1.4");
    expect(formatEval({ cpWhite: -320 })).toBe("-3.2");
    expect(formatEval({ cpWhite: 0 })).toBe("0.0");
    expect(formatEval({ mateWhite: 3 })).toBe("M3");
    expect(formatEval({ mateWhite: -2 })).toBe("-M2");
    expect(formatEval({ cpWhite: null, mateWhite: null })).toBe("—");
  });

  it("uses Lichess E(cp) scaling and clamps extreme cp visually", () => {
    expect(expectedScoreWhite({ cpWhite: 0 })).toBeCloseTo(0.5, 6);
    expect(expectedScoreWhite({ cpWhite: 2000 })).toBeCloseTo(
      expectedScoreWhite({ cpWhite: 1000 }) as number,
      6,
    );
    expect(expectedScoreWhite({ mateWhite: 4 })).toBe(1);
    expect(expectedScoreWhite({ mateWhite: -4 })).toBe(0);
    expect(evalToWhitePercent({ cpWhite: 1000 })).toBe(95);
    expect(evalToWhitePercent({ cpWhite: -1000 })).toBe(5);
    expect(evalToWhitePercent({ mateWhite: 1 })).toBe(100);
    expect(evalToWhitePercent({ mateWhite: -1 })).toBe(0);
  });

  it("renders unanalysed state and flips when board orientation flips", () => {
    const { rerender } = render(<EvalBar cpWhite={null} mateWhite={null} />);
    const meter = screen.getByRole("meter", { name: "Evaluation bar" });
    expect(screen.getByTestId("eval-bar-label").textContent).toBe("—");
    expect(meter.getAttribute("aria-valuetext")).toBe("Unanalysed");
    expect(meter.getAttribute("data-orientation")).toBe("white");

    rerender(<EvalBar cpWhite={140} orientation="black" />);
    expect(screen.getByTestId("eval-bar-label").textContent).toBe("+1.4");
    expect(meter.getAttribute("data-orientation")).toBe("black");
    expect(meter.className).toContain("chesslab-eval-bar--flipped");
    expect(screen.getByTestId("eval-bar-label").className).toContain(
      "chesslab-eval-bar__label--top",
    );
  });
});

describe("PositionSetup", () => {
  it("syncs board clicks, controls, clear/startpos, and FEN input", () => {
    const onChange = vi.fn();
    render(<PositionSetup onChange={onChange} />);

    fireEvent.click(screen.getByRole("button", { name: "Clear board" }));
    const fenInput = screen.getByLabelText("FEN string") as HTMLInputElement;
    expect(fenInput.value).toBe("8/8/8/8/8/8/8/8 w - - 0 1");
    expect(screen.getByTestId("setup-legality-hints").textContent).toContain(
      "Expected 1 White king",
    );

    // Place White King on e1, Black King on e8, Pawn on a1 (illegal rank 1).
    fireEvent.click(screen.getByRole("button", { name: "Place White king" }));
    fireEvent.click(screen.getByRole("button", { name: "e1, empty" }));
    fireEvent.click(screen.getByRole("button", { name: "Place Black king" }));
    fireEvent.click(screen.getByRole("button", { name: "e8, empty" }));
    expect(fenInput.value).toBe("4k3/8/8/8/8/8/8/4K3 w - - 0 1");
    expect(screen.getByTestId("setup-legality-hints").textContent).toContain(
      "looks legal",
    );

    // Turn, EP square, counters, castling checkbox.
    fireEvent.change(screen.getByLabelText("Side to move"), {
      target: { value: "black" },
    });
    fireEvent.change(screen.getByLabelText("Halfmove clock"), {
      target: { value: "4" },
    });
    fireEvent.change(screen.getByLabelText("Fullmove number"), {
      target: { value: "12" },
    });
    expect(fenInput.value).toBe("4k3/8/8/8/8/8/8/4K3 b - - 4 12");

    // Erase king -> legality hint updates.
    fireEvent.click(screen.getByRole("button", { name: "Erase" }));
    fireEvent.click(screen.getByRole("button", { name: "e8, black king" }));
    expect(fenInput.value).toBe("8/8/8/8/8/8/8/4K3 b - - 4 12");

    // Invalid FEN input shows alert without crashing.
    fireEvent.change(fenInput, { target: { value: "not-a-fen" } });
    expect(screen.getByRole("alert").textContent).toContain(
      "Invalid FEN syntax",
    );

    // Reset back to startpos.
    fireEvent.click(screen.getByRole("button", { name: "Start position" }));
    expect(fenInput.value).toBe(STARTING_FEN);
  });

  it("displays backend validation error slot cleanly", () => {
    render(
      <PositionSetup serverError="Authoritative check failed: black king is attacked by e4." />,
    );
    expect(screen.getByTestId("setup-server-error").textContent).toContain(
      "black king is attacked by e4",
    );
  });

  it("renders a1 and h8 as dark squares and a8 and h1 as light squares in both orientations", () => {
    const { container } = render(<PositionSetup />);

    const assertSquareColors = () => {
      for (const darkSq of ["a1", "h8"]) {
        const el = container.querySelector(`[data-square="${darkSq}"]`);
        expect(el?.classList.contains("chesslab-setup__square--dark")).toBe(
          true,
        );
      }
      for (const lightSq of ["a8", "h1"]) {
        const el = container.querySelector(`[data-square="${lightSq}"]`);
        expect(el?.classList.contains("chesslab-setup__square--dark")).toBe(
          false,
        );
      }
    };

    assertSquareColors();
    const whiteSquares = container.querySelectorAll("[data-square]");
    expect(whiteSquares[0]?.getAttribute("data-square")).toBe("a8");
    expect(whiteSquares[63]?.getAttribute("data-square")).toBe("h1");

    fireEvent.click(screen.getByRole("button", { name: "Flip board" }));
    assertSquareColors();
    const blackSquares = container.querySelectorAll("[data-square]");
    expect(blackSquares[0]?.getAttribute("data-square")).toBe("h1");
    expect(blackSquares[63]?.getAttribute("data-square")).toBe("a8");
  });
});
