// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { VisionScreen } from "./VisionScreen";

const invokeMock = vi.fn();
const runMoveListOcrMock = vi.fn();

vi.mock("@tauri-apps/api/core", () => ({
  invoke: (...args: unknown[]) => invokeMock(...args),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
}));

vi.mock("./ocr", () => ({
  runMoveListOcr: (...args: unknown[]) => runMoveListOcrMock(...args),
}));

// Keep jsdom fast and deterministic by stubbing Chessground wrapper.
vi.mock("../board", async () => {
  const actual = await vi.importActual<typeof import("../board")>("../board");
  return {
    ...actual,
    ChessBoard: ({
      fen,
      orientation,
      autoShapes,
    }: {
      fen?: string;
      orientation?: string;
      autoShapes?: Array<{ orig: string }>;
    }) => (
      <div
        data-testid="mock-chessboard"
        data-fen={fen}
        data-orientation={orientation}
        data-shapes={(autoShapes ?? []).map((s) => s.orig).join(",")}
      />
    ),
  };
});

beforeEach(() => {
  invokeMock.mockReset();
  runMoveListOcrMock.mockReset();
  (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__ = {};
  if (!URL.createObjectURL) {
    URL.createObjectURL = vi.fn(() => "blob:mock-preview");
  } else {
    vi.spyOn(URL, "createObjectURL").mockReturnValue("blob:mock-preview");
  }
  if (!URL.revokeObjectURL) {
    URL.revokeObjectURL = vi.fn();
  } else {
    vi.spyOn(URL, "revokeObjectURL").mockImplementation(() => {});
  }
});

afterEach(() => {
  cleanup();
  delete (window as unknown as Record<string, unknown>).__TAURI_INTERNALS__;
  vi.restoreAllMocks();
});

const AFTER_E4_FEN =
  "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

function mockDetectionPayload(
  lowConfSquares: Array<[number, number]> = [[6, 4]],
) {
  return {
    board_detection: {
      quad: {
        top_left: { x: 10, y: 10 },
        top_right: { x: 410, y: 10 },
        bottom_right: { x: 410, y: 410 },
        bottom_left: { x: 10, y: 410 },
      },
      confidence: 0.96,
      method: "edge_grid",
      image_width: 420,
      image_height: 420,
      candidates_evaluated: 5,
    },
    recognition: {
      template_source: "default_heuristic",
      squares: lowConfSquares.map(([r, c]) => ({
        visual_row: r,
        visual_col: c,
        class: "white_pawn",
        confidence: 0.42,
        second_best_class: "empty",
        second_best_score: 0.39,
        needs_review: true,
      })),
      orientation: {
        white_bottom: true,
        confidence: 0.9,
        needs_orientation_confirmation: true,
      },
      placement: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR",
      low_confidence_squares: lowConfSquares,
      confidence_threshold: 0.75,
    },
    proposed_placement: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR",
    proposed_side_to_move: "black",
    proposed_castling: "KQkq",
    proposed_fen: AFTER_E4_FEN,
    low_confidence_squares: lowConfSquares,
    needs_orientation_confirmation: true,
    reconstruction: null,
    merged_fragments: null,
    quality_status: "experimental",
    can_save: false,
    requires_user_confirmation: true,
  };
}

describe("VisionScreen", () => {
  it("renders honest empty state, experimental badge, and keeps Save strictly disabled until all gates are confirmed", async () => {
    render(<VisionScreen />);

    expect(
      screen.getByRole("heading", { name: "Screenshot Import" }),
    ).toBeTruthy();
    expect(screen.getByText(/Experimental/i)).toBeTruthy();
    expect(screen.getByText("No screenshots added yet")).toBeTruthy();

    const saveBtn = screen.getByRole("button", {
      name: "Save verified import",
    }) as HTMLButtonElement;
    expect(saveBtn.disabled).toBe(true);

    // Checking only the main verification box is insufficient without orientation confirmation.
    fireEvent.click(
      screen.getByLabelText("I have verified the position and moves"),
    );
    expect(saveBtn.disabled).toBe(true);
    expect(screen.getByText(/Confirm board orientation/)).toBeTruthy();
  });

  it("runs calibrate, detect, manual 4-corner warp, and gates save behind low-confidence review + confirmation", async () => {
    const detected = mockDetectionPayload([[6, 4]]);
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "vision_calibrate_startpos":
          return {
            template_source: "calibrated_startpos",
            board_detection: detected.board_detection,
            recognition: detected.recognition,
          };
        case "vision_detect_and_recognize":
          return detected;
        case "vision_manual_warp_recognize":
          return mockDetectionPayload([]);
        case "vision_confirm_and_save":
          return {
            confirmed: {
              fen: AFTER_E4_FEN,
              position_key: AFTER_E4_FEN,
              moves_san: [],
              is_position_only: true,
            },
            import_report: {
              batch_id: 1,
              found: 1,
              imported: 1,
              exact_duplicates: 0,
              possible_duplicates: 0,
              variant_conflicts: 0,
              unsupported_variants: 0,
              failed: 0,
              failures: [],
              conflicts: [],
            },
          };
        default:
          throw new Error(`Unexpected command ${cmd}`);
      }
    });

    render(<VisionScreen />);

    fireEvent.change(screen.getByLabelText("Local screenshot path"), {
      target: { value: "/tmp/shot1.png" },
    });
    fireEvent.click(screen.getByRole("button", { name: "Add path" }));

    fireEvent.click(
      screen.getByRole("button", { name: "Calibrate from starting position" }),
    );
    expect(
      await screen.findByText(/Theme calibrated \(calibrated_startpos\)/),
    ).toBeTruthy();

    fireEvent.click(
      screen.getByRole("button", { name: "Detect & recognize board" }),
    );
    expect(
      await screen.findByText(/1 low-confidence square\(s\) outlined in red/),
    ).toBeTruthy();

    // e2 should be highlighted on the board overlay when white is at bottom.
    expect(
      screen.getByTestId("mock-chessboard").getAttribute("data-shapes"),
    ).toBe("e2");

    const saveBtn = screen.getByRole("button", {
      name: "Save verified import",
    }) as HTMLButtonElement;
    fireEvent.click(screen.getByLabelText(/Orientation confirmed:/));
    fireEvent.click(
      screen.getByLabelText("I have verified the position and moves"),
    );
    // Still blocked until low-confidence squares checkbox is checked!
    expect(saveBtn.disabled).toBe(true);

    fireEvent.click(
      screen.getByLabelText(
        "I have reviewed and resolved all low-confidence squares",
      ),
    );
    expect(saveBtn.disabled).toBe(false);

    fireEvent.click(saveBtn);
    expect(
      await screen.findByText("Saved verified position (1 imported)."),
    ).toBeTruthy();
    expect(invokeMock).toHaveBeenCalledWith(
      "vision_confirm_and_save",
      expect.objectContaining({
        request: expect.objectContaining({
          confirmation: expect.objectContaining({
            user_confirmed: true,
            orientation_confirmed: true,
            resolved_unknown_squares: true,
            claim_full_pgn: false,
          }),
        }),
      }),
    );

    // Trigger manual warp after adjusting Top-left X.
    fireEvent.change(screen.getAllByLabelText("X")[0] as HTMLElement, {
      target: { value: "22" },
    });
    fireEvent.click(
      screen.getByRole("button", { name: "Apply 4-corner warp & recognize" }),
    );
    expect(await screen.findByText(/Manual warp complete/)).toBeTruthy();
  });

  it("loads local traineddata, runs offline OCR without CDN, reconstructs moves, and merges fragments with conflicts", async () => {
    invokeMock.mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case "vision_load_traineddata":
          return {
            file_name: "eng.traineddata",
            size_bytes: 4,
            sha256: "abc123",
            data_base64: btoa("TEST"),
          };
        case "vision_reconstruct_moves":
          return {
            status: "exact_match",
            beams: [
              {
                moves: [
                  {
                    ply_index: 0,
                    san: "e4",
                    uci: "e2e4",
                    source_token: "e4",
                    score: 0.95,
                    position_key_after: "k1",
                    resolved_by_legality: false,
                  },
                ],
                total_score: 0.95,
                final_fen: AFTER_E4_FEN,
                final_position_key: "k1",
                final_placement:
                  "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR",
                board_comparison: null,
              },
            ],
            ambiguous_plies: [],
            failed_at_ply: null,
            partial_prefix: [],
            requires_confirmation: true,
          };
        case "vision_merge_fragments":
          return {
            ordered_sources: ["shot-a.png", "shot-b.png"],
            plies: [
              {
                ply_index: 0,
                move_number: 1,
                side: "white",
                san: "e4",
                sources: ["shot-a.png", "shot-b.png"],
              },
            ],
            gaps: [
              {
                start_ply_index: 1,
                end_ply_index: 1,
                start_move_number: 1,
                start_side: "black",
                missing_plies: 1,
                is_leading_gap: false,
              },
            ],
            conflicts: [
              {
                ply_index: 0,
                move_number: 1,
                side: "white",
                entries: [
                  { source_id: "shot-a.png", token: "e4" },
                  { source_id: "shot-b.png", token: "d4" },
                ],
              },
            ],
            is_complete_from_move_one: false,
            requires_confirmation: true,
          };
        default:
          throw new Error(`Unexpected command ${cmd}`);
      }
    });

    runMoveListOcrMock.mockResolvedValue({
      ok: true,
      value: {
        rawText: "1. e4",
        meanConfidence: 0.95,
        plies: [
          {
            moveNumber: 1,
            color: "white",
            fragmentPlyIndex: 0,
            rawText: "e4",
            candidates: [{ text: "e4", confidence: 0.95, source: "exact" }],
            confidence: 0.95,
            needsReview: false,
            hasFigurinePlaceholder: false,
            notes: [],
          },
        ],
        resultToken: null,
        region: null,
        needsReview: false,
        hasFigurinePlaceholders: false,
        unparsedTokens: [],
        offline: true,
        durationMs: 12,
      },
    });

    const fileA = new File([new Uint8Array([1, 2, 3])], "shot-a.png", {
      type: "image/png",
    });
    const fileB = new File([new Uint8Array([4, 5, 6])], "shot-b.png", {
      type: "image/png",
    });
    render(<VisionScreen initialImageFile={fileA} />);

    fireEvent.click(
      screen.getByRole("button", { name: "Offline OCR Move List" }),
    );
    expect(
      await screen.findByText(/Offline OCR recognized 1 move token/),
    ).toBeTruthy();

    // Verify decoded Uint8Array traineddata passed to local runMoveListOcr.
    expect(runMoveListOcrMock).toHaveBeenCalledTimes(1);
    const passedOpts = runMoveListOcrMock.mock.calls[0]?.[1] as {
      langData?: Uint8Array;
    };
    expect(passedOpts.langData).toBeInstanceOf(Uint8Array);
    expect(Array.from(passedOpts.langData ?? [])).toEqual([84, 69, 83, 84]); // "TEST"

    // Add second screenshot via hidden file input and merge fragments.
    const hiddenInput = document.querySelector(
      'input[type="file"]',
    ) as HTMLInputElement;
    fireEvent.change(hiddenInput, { target: { files: [fileB] } });
    fireEvent.change(screen.getByLabelText("Fragment moves for shot-b.png"), {
      target: { value: "d4" },
    });
    fireEvent.click(
      screen.getByRole("button", {
        name: "Merge fragments across screenshots",
      }),
    );

    expect(await screen.findByText("Missing move gaps:")).toBeTruthy();
    expect(
      screen.getByText("Overlapping conflicts (must resolve):"),
    ).toBeTruthy();

    // Full PGN save must remain disabled while gaps/conflicts exist.
    fireEvent.click(screen.getByLabelText("Full game from move 1 (PGN)"));
    fireEvent.click(screen.getByLabelText(/Orientation confirmed:/));
    fireEvent.click(
      screen.getByLabelText("I have verified the position and moves"),
    );
    const saveBtn = screen.getByRole("button", {
      name: "Save verified import",
    }) as HTMLButtonElement;
    expect(saveBtn.disabled).toBe(true);
    expect(
      screen.getByText(/Resolve all merged fragment gaps and conflicts/),
    ).toBeTruthy();
  });
});
