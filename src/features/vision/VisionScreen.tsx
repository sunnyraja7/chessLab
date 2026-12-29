// SPDX-License-Identifier: GPL-3.0-or-later

import type { DrawShape } from "@lichess-org/chessground/draw";
import type * as cg from "@lichess-org/chessground/types";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { Chess } from "chess.js";
import {
  type ChangeEvent,
  type DragEvent,
  type PointerEvent as ReactPointerEvent,
  useCallback,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
} from "react";
import { ScreenStateView } from "../../components/ScreenStateView";
import type { PieceClass } from "../../lib/generated/PieceClass";
import type { Side } from "../../lib/generated/Side";
import type { SquareRecognition } from "../../lib/generated/SquareRecognition";
import {
  type AppError,
  type BoardQuad,
  type CalibrationResultDto,
  isTauriRuntimeAvailable,
  type MergedMoveList,
  type MoveFragment,
  type OcrPlyCandidates,
  type ReconstructionResult,
  type VerificationPayload,
  visionCalibrateStartpos,
  visionConfirmAndSave,
  visionDetectAndRecognize,
  visionLoadTraineddata,
  visionManualWarpRecognize,
  visionMergeFragments,
  visionReconstructMoves,
} from "../../lib/ipc";
import { ChessBoard, PositionSetup, STARTING_FEN } from "../board";
import { runMoveListOcr } from "./ocr";
import type { OcrMoveListResult, OcrProgress, OcrRegion } from "./ocrTypes";

const ACCEPTED_MIME_TYPES = new Set(["image/png", "image/jpeg", "image/webp"]);
const MAX_IMAGE_BYTES = 25 * 1024 * 1024;
const FILES = ["a", "b", "c", "d", "e", "f", "g", "h"] as const;

type CornerKey = keyof BoardQuad;
const CORNER_ORDER: readonly CornerKey[] = [
  "top_left",
  "top_right",
  "bottom_right",
  "bottom_left",
];
const CORNER_LABELS: Readonly<Record<CornerKey, string>> = {
  top_left: "Top-left",
  top_right: "Top-right",
  bottom_right: "Bottom-right",
  bottom_left: "Bottom-left",
};

interface ScreenshotItem {
  id: string;
  label: string;
  imagePath: string | null;
  file: File | null;
  previewUrl: string | null;
  sizeBytes: number | null;
  naturalWidth: number | null;
  naturalHeight: number | null;
  payload: VerificationPayload | null;
  quadDraft: BoardQuad | null;
  ocrResult: OcrMoveListResult | null;
  reconstruction: ReconstructionResult | null;
  fragmentStartMove: number;
  fragmentStartSide: Side;
  fragmentMovesText: string;
}

export interface VisionScreenProps {
  /** Optional image pasted via global Ctrl+V from another screen. */
  initialImageFile?: File | null;
}

function makeItemId(): string {
  return `shot-${Date.now()}-${Math.random().toString(36).slice(2, 8)}`;
}

function decodeBase64ToBytes(base64: string): Uint8Array {
  const binary = atob(base64);
  const bytes = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i += 1) {
    bytes[i] = binary.charCodeAt(i);
  }
  return bytes;
}

function visualToAlgebraic(
  visualRow: number,
  visualCol: number,
  whiteBottom: boolean,
): string {
  const clampedRow = Math.max(0, Math.min(7, visualRow));
  const clampedCol = Math.max(0, Math.min(7, visualCol));
  const fileIdx = whiteBottom ? clampedCol : 7 - clampedCol;
  const rank = whiteBottom ? 8 - clampedRow : clampedRow + 1;
  return `${FILES[fileIdx] ?? "a"}${rank}`;
}

function pieceClassLabel(cls: PieceClass): string {
  return cls.replace(/_/g, " ");
}

function fileNameFromPath(path: string): string {
  const parts = path.split(/[\\/]/);
  return parts[parts.length - 1] || path;
}

function ocrResultToCandidates(ocr: OcrMoveListResult): OcrPlyCandidates[] {
  return ocr.plies.map((ply) => ({
    ply_index: ply.fragmentPlyIndex,
    move_number: ply.moveNumber,
    side: ply.color,
    candidates: ply.candidates.map((cand) => ({
      text: cand.text,
      score: cand.confidence,
      icon_hint: null,
      is_ambiguous:
        ply.needsReview ||
        cand.source !== "exact" ||
        cand.needsPieceResolution === true,
    })),
  }));
}

function parseMoveTokens(raw: string): string[] {
  return raw
    .replace(/\{[^}]*\}/g, " ")
    .replace(/\([^)]*\)/g, " ")
    .split(/\s+/)
    .map((tok) => tok.trim())
    .filter((tok) => tok.length > 0)
    .filter((tok) => !/^\d+\.{1,3}$/.test(tok))
    .filter((tok) => !["1-0", "0-1", "1/2-1/2", "*"].includes(tok));
}

function buildManualFallbackPayload(
  fen: string,
  merged: MergedMoveList | null,
): VerificationPayload {
  const placement = fen.split(/\s+/)[0] ?? null;
  const turnToken = fen.split(/\s+/)[1];
  const side: Side | null =
    turnToken === "w" ? "white" : turnToken === "b" ? "black" : null;
  const castling = fen.split(/\s+/)[2] ?? null;
  return {
    board_detection: null,
    recognition: null,
    proposed_placement: placement,
    proposed_side_to_move: side,
    proposed_castling: castling,
    proposed_fen: fen,
    low_confidence_squares: [],
    needs_orientation_confirmation: true,
    reconstruction: null,
    merged_fragments: merged,
    quality_status: "experimental",
    can_save: false,
    requires_user_confirmation: true,
  };
}

function validateMovesAgainstStartpos(tokens: string[]): {
  ok: boolean;
  error: string | null;
  finalFen: string | null;
} {
  if (tokens.length === 0) {
    return {
      ok: false,
      error: "Enter at least one legal move when claiming a full game (PGN).",
      finalFen: null,
    };
  }
  const chess = new Chess();
  for (let i = 0; i < tokens.length; i += 1) {
    const token = tokens[i] ?? "";
    try {
      const moved = chess.move(token);
      if (!moved) {
        return {
          ok: false,
          error: `Move ${i + 1} ('${token}') is illegal from the starting position.`,
          finalFen: null,
        };
      }
    } catch {
      return {
        ok: false,
        error: `Move ${i + 1} ('${token}') is invalid or illegal from the starting position.`,
        finalFen: null,
      };
    }
  }
  return { ok: true, error: null, finalFen: chess.fen() };
}

function validateFenLegality(rawFen: string): string[] {
  const trimmed = rawFen.trim();
  if (!trimmed) {
    return ["FEN cannot be empty."];
  }
  try {
    // Validates syntax, king counts, back-rank pawns, castling, EP, and side not to move not in check.
    new Chess(trimmed);
    return [];
  } catch (err) {
    return [err instanceof Error ? err.message : "Invalid or illegal FEN."];
  }
}

function fenCoreKey(fen: string): string | null {
  const parts = fen.trim().split(/\s+/);
  if (parts.length < 4) {
    return null;
  }
  return `${parts[0]} ${parts[1]} ${parts[2]} ${parts[3]}`;
}

function navigateToScreen(
  screen: string,
  detail: { gameId?: number | null; ply?: number | null; fen?: string | null },
) {
  window.dispatchEvent(
    new CustomEvent("chesslab:navigate", { detail: { screen, ...detail } }),
  );
}

function defaultQuadForSize(width: number, height: number): BoardQuad {
  const padX = Math.round(width * 0.05);
  const padY = Math.round(height * 0.05);
  return {
    top_left: { x: padX, y: padY },
    top_right: { x: width - padX, y: padY },
    bottom_right: { x: width - padX, y: height - padY },
    bottom_left: { x: padX, y: height - padY },
  };
}

function clampCoord(val: number, max: number): number {
  if (!Number.isFinite(val)) {
    return 0;
  }
  return Math.max(0, Math.min(max, Math.round(val)));
}

function formatSavedMoveList(moves: string[]): string {
  const parts: string[] = [];
  for (let i = 0; i < moves.length; i += 2) {
    const moveNo = Math.floor(i / 2) + 1;
    const white = moves[i] ?? "";
    const black = moves[i + 1];
    parts.push(black ? `${moveNo}. ${white} ${black}` : `${moveNo}. ${white}`);
  }
  return parts.join(" ");
}

function isEditableTarget(target: EventTarget | null): boolean {
  if (!(target instanceof HTMLElement)) {
    return false;
  }
  const tag = target.tagName.toLowerCase();
  return (
    tag === "input" ||
    tag === "textarea" ||
    tag === "select" ||
    target.isContentEditable
  );
}

export function VisionScreen({ initialImageFile = null }: VisionScreenProps) {
  const idPrefix = useId();
  const fileInputRef = useRef<HTMLInputElement | null>(null);
  const previewSvgRef = useRef<SVGSVGElement | null>(null);
  const ocrAbortRef = useRef<AbortController | null>(null);
  const blobUrlsRef = useRef<Set<string>>(new Set());
  const mountedRef = useRef(true);
  const draggingCornerRef = useRef<CornerKey | null>(null);

  const [items, setItems] = useState<ScreenshotItem[]>([]);
  const [activeItemId, setActiveItemId] = useState<string | null>(null);
  const [dragActive, setDragActive] = useState(false);
  const [manualPathDraft, setManualPathDraft] = useState("");
  const [confidenceThreshold, setConfidenceThreshold] = useState(0.75);
  const [invertMode, setInvertMode] = useState<"auto" | "true" | "false">(
    "auto",
  );
  const [cropDraft, setCropDraft] = useState({
    x: "",
    y: "",
    width: "",
    height: "",
  });

  const [busyAction, setBusyAction] = useState<string | null>(null);
  const [actionError, setActionError] = useState<AppError | null>(null);
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [ocrProgress, setOcrProgress] = useState<OcrProgress | null>(null);
  const [calibration, setCalibration] = useState<CalibrationResultDto | null>(
    null,
  );
  const [mergedList, setMergedList] = useState<MergedMoveList | null>(null);

  // Mandatory verification screen state (Part 8.3)
  const [verifiedFen, setVerifiedFen] = useState(STARTING_FEN);
  const [setupResetKey, setSetupResetKey] = useState(0);
  const [showSetupEditor, setShowSetupEditor] = useState(false);
  const [whiteBottom, setWhiteBottom] = useState(true);
  const [orientationConfirmed, setOrientationConfirmed] = useState(false);
  const [unknownSquaresResolved, setUnknownSquaresResolved] = useState(false);
  const [verifiedChecked, setVerifiedChecked] = useState(false);
  const [claimFullPgn, setClaimFullPgn] = useState(false);
  const [movesText, setMovesText] = useState("");
  const [metaWhite, setMetaWhite] = useState("");
  const [metaBlack, setMetaBlack] = useState("");
  const [metaResult, setMetaResult] = useState("*");
  const [metaDate, setMetaDate] = useState("");
  const [metaMyColor, setMetaMyColor] = useState<"" | "white" | "black">("");
  const [saveSuccess, setSaveSuccess] = useState<{
    message: string;
    isPositionOnly: boolean;
    fen: string;
  } | null>(null);

  const activeItem = useMemo(
    () => items.find((item) => item.id === activeItemId) ?? items[0] ?? null,
    [items, activeItemId],
  );

  const registerBlobUrl = useCallback((file: File): string => {
    const url = URL.createObjectURL(file);
    blobUrlsRef.current.add(url);
    return url;
  }, []);

  const revokeBlobUrl = useCallback((url: string | null) => {
    if (url && blobUrlsRef.current.has(url)) {
      URL.revokeObjectURL(url);
      blobUrlsRef.current.delete(url);
    }
  }, []);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
      ocrAbortRef.current?.abort();
      for (const url of blobUrlsRef.current) {
        URL.revokeObjectURL(url);
      }
      blobUrlsRef.current.clear();
    };
  }, []);

  const resetConfirmationFlags = useCallback(() => {
    setVerifiedChecked(false);
    setOrientationConfirmed(false);
    setUnknownSquaresResolved(false);
    setSaveSuccess(null);
  }, []);

  const applyPayloadToVerification = useCallback(
    (payload: VerificationPayload) => {
      if (payload.proposed_fen) {
        setVerifiedFen(payload.proposed_fen);
        setSetupResetKey((k) => k + 1);
      } else if (payload.proposed_placement) {
        const sideChar = payload.proposed_side_to_move === "black" ? "b" : "w";
        const castling = payload.proposed_castling || "-";
        setVerifiedFen(
          `${payload.proposed_placement} ${sideChar} ${castling} - 0 1`,
        );
        setSetupResetKey((k) => k + 1);
      }
      if (payload.recognition?.orientation) {
        setWhiteBottom(payload.recognition.orientation.white_bottom);
      }
      const firstBeam = payload.reconstruction?.beams[0];
      if (firstBeam && firstBeam.moves.length > 0) {
        setMovesText(formatSavedMoveList(firstBeam.moves.map((m) => m.san)));
      }
      resetConfirmationFlags();
    },
    [resetConfirmationFlags],
  );

  const addFiles = useCallback(
    (fileList: File[]) => {
      const added: ScreenshotItem[] = [];
      let rejected = 0;
      for (const file of fileList) {
        if (!ACCEPTED_MIME_TYPES.has(file.type)) {
          rejected += 1;
          continue;
        }
        if (file.size > MAX_IMAGE_BYTES) {
          setActionError({
            code: "IMAGE_UNREADABLE",
            message: `${file.name} exceeds the 25 MB screenshot limit.`,
            detail: `size=${file.size}`,
            recovery:
              "Save a compressed PNG, JPEG, or WebP screenshot and retry.",
          });
          continue;
        }
        const id = makeItemId();
        const previewUrl = registerBlobUrl(file);
        added.push({
          id,
          label: file.name || "pasted-screenshot.png",
          imagePath: null,
          file,
          previewUrl,
          sizeBytes: file.size,
          naturalWidth: null,
          naturalHeight: null,
          payload: null,
          quadDraft: null,
          ocrResult: null,
          reconstruction: null,
          fragmentStartMove: 1,
          fragmentStartSide: "white",
          fragmentMovesText: "",
        });
      }
      if (rejected > 0) {
        setActionError({
          code: "IMAGE_UNREADABLE",
          message: `Skipped ${rejected} unsupported file(s). Only PNG, JPEG, and WebP are accepted.`,
          detail: null,
          recovery: "Select or paste a PNG, JPG, or WebP image.",
        });
      }
      if (added.length > 0) {
        setItems((prev) => [...prev, ...added]);
        const first = added[0];
        if (first) {
          setActiveItemId(first.id);
        }
        setStatusMessage(`Added ${added.length} screenshot(s).`);
        setSaveSuccess(null);
      }
    },
    [registerBlobUrl],
  );

  const addPaths = useCallback((paths: string[]) => {
    const added: ScreenshotItem[] = paths
      .map((p) => p.trim())
      .filter((p) => p.length > 0)
      .map((p) => ({
        id: makeItemId(),
        label: fileNameFromPath(p),
        imagePath: p,
        file: null,
        previewUrl: null,
        sizeBytes: null,
        naturalWidth: null,
        naturalHeight: null,
        payload: null,
        quadDraft: null,
        ocrResult: null,
        reconstruction: null,
        fragmentStartMove: 1,
        fragmentStartSide: "white",
        fragmentMovesText: "",
      }));
    if (added.length > 0) {
      setItems((prev) => [...prev, ...added]);
      const first = added[0];
      if (first) {
        setActiveItemId(first.id);
      }
      setActionError(null);
      setStatusMessage(`Loaded ${added.length} local screenshot path(s).`);
      setSaveSuccess(null);
    }
  }, []);

  useEffect(() => {
    if (initialImageFile) {
      addFiles([initialImageFile]);
    }
  }, [initialImageFile, addFiles]);

  useEffect(() => {
    const onPaste = (event: ClipboardEvent) => {
      if (isEditableTarget(event.target)) {
        return;
      }
      const clipboardItems = event.clipboardData?.items;
      if (!clipboardItems) {
        return;
      }
      const imageFiles: File[] = [];
      for (const item of Array.from(clipboardItems)) {
        if (item.kind === "file" && ACCEPTED_MIME_TYPES.has(item.type)) {
          const f = item.getAsFile();
          if (f) {
            imageFiles.push(f);
          }
        }
      }
      if (imageFiles.length > 0) {
        event.preventDefault();
        addFiles(imageFiles);
      }
    };

    window.addEventListener("paste", onPaste);
    return () => {
      window.removeEventListener("paste", onPaste);
    };
  }, [addFiles]);

  const updateItem = useCallback(
    (id: string, updater: (item: ScreenshotItem) => ScreenshotItem) => {
      setItems((prev) =>
        prev.map((item) => (item.id === id ? updater(item) : item)),
      );
    },
    [],
  );

  const removeItem = useCallback(
    (id: string) => {
      setItems((prev) => {
        const target = prev.find((item) => item.id === id);
        if (target) {
          revokeBlobUrl(target.previewUrl);
        }
        const next = prev.filter((item) => item.id !== id);
        if (activeItemId === id) {
          setActiveItemId(next[0]?.id ?? null);
        }
        return next;
      });
    },
    [activeItemId, revokeBlobUrl],
  );

  const handleNativePick = useCallback(async () => {
    if (!isTauriRuntimeAvailable()) {
      setActionError({
        code: "IPC_UNAVAILABLE",
        message: "Native file picker is only available inside the desktop app.",
        detail: null,
        recovery:
          "Use the browser file picker, drag-and-drop, or paste a local path below.",
      });
      return;
    }
    try {
      const selected = await openDialog({
        multiple: true,
        filters: [
          {
            name: "Chess screenshots",
            extensions: ["png", "jpg", "jpeg", "webp"],
          },
        ],
      });
      if (!selected) {
        return;
      }
      const list = Array.isArray(selected) ? selected : [selected];
      addPaths(
        list.filter((entry): entry is string => typeof entry === "string"),
      );
    } catch (err) {
      setActionError({
        code: "IO",
        message:
          err instanceof Error ? err.message : "Could not open file dialog.",
        detail: null,
        recovery: "Enter the screenshot path manually or drag an image file.",
      });
    }
  }, [addPaths]);

  const handleFileInput = useCallback(
    (event: ChangeEvent<HTMLInputElement>) => {
      const files = event.target.files ? Array.from(event.target.files) : [];
      if (files.length > 0) {
        addFiles(files);
      }
      event.target.value = "";
    },
    [addFiles],
  );

  const handleDrop = useCallback(
    (event: DragEvent<HTMLDivElement>) => {
      event.preventDefault();
      setDragActive(false);
      const files = Array.from(event.dataTransfer.files);
      if (files.length > 0) {
        addFiles(files);
      }
    },
    [addFiles],
  );

  const handleCalibrate = useCallback(async () => {
    if (!activeItem?.imagePath) {
      setActionError({
        code: "PATH_INVALID",
        message: "Calibration needs a local screenshot file path.",
        detail: null,
        recovery:
          "Pick the starting-position screenshot via the native file picker or enter its local path.",
      });
      return;
    }
    setBusyAction("calibrate");
    setActionError(null);
    setStatusMessage(null);
    const res = await visionCalibrateStartpos(
      activeItem.imagePath,
      activeItem.quadDraft,
    );
    if (!mountedRef.current) {
      return;
    }
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setCalibration(res.data);
    updateItem(activeItem.id, (item) => ({
      ...item,
      quadDraft: res.data.board_detection.quad,
    }));
    setStatusMessage(
      `Calibrated theme templates (${res.data.template_source}) with ${(res.data.board_detection.confidence * 100).toFixed(0)}% board confidence.`,
    );
  }, [activeItem, updateItem]);

  const handleDetectAndRecognize = useCallback(async () => {
    if (!activeItem?.imagePath) {
      setActionError({
        code: "PATH_INVALID",
        message: "Board detection requires a local screenshot file path.",
        detail: null,
        recovery:
          "Select the screenshot with the native dialog or set its local path.",
      });
      return;
    }
    setBusyAction("detect");
    setActionError(null);
    setStatusMessage(null);
    const res = await visionDetectAndRecognize(
      activeItem.imagePath,
      confidenceThreshold,
    );
    if (!mountedRef.current) {
      return;
    }
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    updateItem(activeItem.id, (item) => ({
      ...item,
      payload: res.data,
      quadDraft: res.data.board_detection?.quad ?? item.quadDraft,
    }));
    applyPayloadToVerification(res.data);
    setStatusMessage(
      `Detected board (${res.data.board_detection?.method ?? "unknown"}) with ${res.data.low_confidence_squares.length} low-confidence square(s).`,
    );
  }, [activeItem, confidenceThreshold, updateItem, applyPayloadToVerification]);

  const handleManualWarp = useCallback(async () => {
    if (!activeItem?.imagePath || !activeItem.quadDraft) {
      setActionError({
        code: "PATH_INVALID",
        message:
          "Provide both a local image path and all 4 corner coordinates.",
        detail: null,
        recovery:
          "Run auto-detection first or fill all 4 corner X/Y pixel fields.",
      });
      return;
    }
    setBusyAction("warp");
    setActionError(null);
    setStatusMessage(null);
    const res = await visionManualWarpRecognize(
      activeItem.imagePath,
      activeItem.quadDraft,
      confidenceThreshold,
    );
    if (!mountedRef.current) {
      return;
    }
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    updateItem(activeItem.id, (item) => ({
      ...item,
      payload: res.data,
      quadDraft: res.data.board_detection?.quad ?? item.quadDraft,
    }));
    applyPayloadToVerification(res.data);
    setStatusMessage(
      `Manual warp complete — ${res.data.low_confidence_squares.length} low-confidence square(s) flagged for review.`,
    );
  }, [activeItem, confidenceThreshold, updateItem, applyPayloadToVerification]);

  const handleRunOcr = useCallback(async () => {
    if (!activeItem?.file) {
      setActionError({
        code: "OCR_FAILED",
        message:
          "Offline OCR needs image bytes loaded via file picker, drag-and-drop, or Ctrl+V.",
        detail: activeItem?.imagePath
          ? `path-only=${activeItem.imagePath}`
          : null,
        recovery:
          "Drop or paste the screenshot image bytes so the local Tesseract worker can read it without extra filesystem access.",
      });
      return;
    }

    let region: OcrRegion | undefined;
    if (
      cropDraft.x.trim() ||
      cropDraft.y.trim() ||
      cropDraft.width.trim() ||
      cropDraft.height.trim()
    ) {
      const rx = Number(cropDraft.x);
      const ry = Number(cropDraft.y);
      const rw = Number(cropDraft.width);
      const rh = Number(cropDraft.height);
      if (
        !Number.isFinite(rx) ||
        !Number.isFinite(ry) ||
        !Number.isFinite(rw) ||
        !Number.isFinite(rh) ||
        rw <= 0 ||
        rh <= 0
      ) {
        setActionError({
          code: "IMAGE_UNREADABLE",
          message: "OCR crop region values must be valid positive dimensions.",
          detail: null,
          recovery:
            "Leave crop fields blank for the full image or enter X, Y, Width, Height.",
        });
        return;
      }
      region = { x: rx, y: ry, width: rw, height: rh, source: "manual" };
    }

    ocrAbortRef.current?.abort();
    const controller = new AbortController();
    ocrAbortRef.current = controller;

    setBusyAction("ocr");
    setActionError(null);
    setStatusMessage("Loading bundled local eng.traineddata...");
    setOcrProgress({
      stage: "initializing",
      progress: 0,
      status: "Loading local OCR language data.",
    });

    const tdRes = await visionLoadTraineddata();
    if (!mountedRef.current || controller.signal.aborted) {
      setBusyAction(null);
      return;
    }
    if (!tdRes.ok) {
      setBusyAction(null);
      setOcrProgress(null);
      setActionError(tdRes.error);
      return;
    }

    let langBytes: Uint8Array;
    try {
      langBytes = decodeBase64ToBytes(tdRes.data.data_base64);
    } catch {
      setBusyAction(null);
      setOcrProgress(null);
      setActionError({
        code: "OCR_FAILED",
        message: "Bundled OCR traineddata could not be decoded.",
        detail: null,
        recovery: "Reinstall CHESSLAB or enter moves manually.",
      });
      return;
    }

    const ocrRun = await runMoveListOcr(activeItem.file, {
      langData: langBytes,
      region,
      preprocess: {
        invert: invertMode === "auto" ? "auto" : invertMode === "true",
      },
      reviewConfidenceThreshold: confidenceThreshold,
      signal: controller.signal,
      onProgress: (prog) => {
        if (mountedRef.current) {
          setOcrProgress(prog);
        }
      },
    });

    if (!mountedRef.current) {
      return;
    }

    if (!ocrRun.ok) {
      setBusyAction(null);
      setActionError({
        code:
          ocrRun.error.code === "IMAGE_UNREADABLE"
            ? "IMAGE_UNREADABLE"
            : "OCR_FAILED",
        message: ocrRun.error.message,
        detail: ocrRun.error.detail,
        recovery: ocrRun.error.recovery,
      });
      return;
    }

    const ocrData = ocrRun.value;
    const candidates = ocrResultToCandidates(ocrData);
    const firstPly = ocrData.plies[0];
    const startMoveNum = firstPly?.moveNumber ?? 1;
    const startSide: Side = firstPly?.color ?? "white";
    const roughTokens = ocrData.plies.map(
      (p) => p.candidates[0]?.text ?? p.rawText,
    );

    const reconRes =
      candidates.length > 0
        ? await visionReconstructMoves({
            plies: candidates,
            expected_board_key_or_placement:
              activeItem.payload?.proposed_placement ?? null,
            config: null,
          })
        : null;

    if (!mountedRef.current) {
      return;
    }

    setBusyAction(null);

    if (reconRes && !reconRes.ok) {
      setActionError(reconRes.error);
    }

    const reconstruction = reconRes?.ok ? reconRes.data : null;
    const bestMoves = reconstruction?.beams[0]?.moves.map((m) => m.san);

    updateItem(activeItem.id, (item) => ({
      ...item,
      ocrResult: ocrData,
      reconstruction,
      fragmentStartMove: startMoveNum,
      fragmentStartSide: startSide,
      fragmentMovesText: (bestMoves && bestMoves.length > 0
        ? bestMoves
        : roughTokens
      ).join(" "),
    }));

    if (bestMoves && bestMoves.length > 0) {
      setMovesText(formatSavedMoveList(bestMoves));
      setVerifiedChecked(false);
    }
    if (reconstruction?.beams[0]?.final_fen && !activeItem.payload) {
      setVerifiedFen(reconstruction.beams[0].final_fen);
      setSetupResetKey((k) => k + 1);
    }

    setStatusMessage(
      `Offline OCR recognized ${ocrData.plies.length} move token(s)${reconstruction ? ` — reconstruction: ${reconstruction.status.replace(/_/g, " ")}` : ""}.`,
    );
  }, [activeItem, cropDraft, invertMode, confidenceThreshold, updateItem]);

  const handleCancelOcr = useCallback(() => {
    ocrAbortRef.current?.abort();
    setBusyAction(null);
    setOcrProgress(null);
    setStatusMessage("Offline OCR cancelled.");
  }, []);

  const handleMergeFragments = useCallback(async () => {
    const fragments: MoveFragment[] = items
      .map((item) => ({
        source_id: item.label,
        start_move_number: Math.max(1, Math.round(item.fragmentStartMove)),
        start_side: item.fragmentStartSide,
        moves: parseMoveTokens(item.fragmentMovesText),
      }))
      .filter((frag) => frag.moves.length > 0);

    if (fragments.length === 0) {
      setActionError({
        code: "INVALID_INPUT",
        message: "No move fragments available to merge.",
        detail: null,
        recovery:
          "Run offline OCR or enter fragment moves on at least one screenshot.",
      });
      return;
    }

    setBusyAction("merge");
    setActionError(null);
    const res = await visionMergeFragments(fragments);
    if (!mountedRef.current) {
      return;
    }
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setMergedList(res.data);
    setVerifiedChecked(false);
    setStatusMessage(
      `Merged ${res.data.ordered_sources.length} fragment(s): ${res.data.plies.length} plies, ${res.data.gaps.length} gap(s), ${res.data.conflicts.length} conflict(s).`,
    );
  }, [items]);

  const updateCornerField = useCallback(
    (corner: CornerKey, axis: "x" | "y", rawValue: string) => {
      if (!activeItem) {
        return;
      }
      const parsed = Number(rawValue);
      const maxDim =
        axis === "x"
          ? (activeItem.payload?.board_detection?.image_width ??
            activeItem.naturalWidth ??
            4096)
          : (activeItem.payload?.board_detection?.image_height ??
            activeItem.naturalHeight ??
            4096);
      const nextVal = clampCoord(parsed, maxDim);
      updateItem(activeItem.id, (item) => {
        const base =
          item.quadDraft ??
          defaultQuadForSize(
            item.naturalWidth ?? 800,
            item.naturalHeight ?? 800,
          );
        return {
          ...item,
          quadDraft: {
            ...base,
            [corner]: { ...base[corner], [axis]: nextVal },
          },
        };
      });
    },
    [activeItem, updateItem],
  );

  const handleCornerPointerMove = useCallback(
    (event: ReactPointerEvent<SVGSVGElement>) => {
      const corner = draggingCornerRef.current;
      if (!corner || !activeItem || !previewSvgRef.current) {
        return;
      }
      const rect = previewSvgRef.current.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) {
        return;
      }
      const imgW =
        activeItem.payload?.board_detection?.image_width ??
        activeItem.naturalWidth ??
        rect.width;
      const imgH =
        activeItem.payload?.board_detection?.image_height ??
        activeItem.naturalHeight ??
        rect.height;
      const x = clampCoord(
        ((event.clientX - rect.left) / rect.width) * imgW,
        imgW,
      );
      const y = clampCoord(
        ((event.clientY - rect.top) / rect.height) * imgH,
        imgH,
      );
      updateItem(activeItem.id, (item) => {
        const base = item.quadDraft ?? defaultQuadForSize(imgW, imgH);
        return {
          ...item,
          quadDraft: { ...base, [corner]: { x, y } },
        };
      });
    },
    [activeItem, updateItem],
  );

  const effectivePayload: VerificationPayload = useMemo(() => {
    if (activeItem?.payload) {
      return {
        ...activeItem.payload,
        reconstruction:
          activeItem.reconstruction ?? activeItem.payload.reconstruction,
        merged_fragments: mergedList ?? activeItem.payload.merged_fragments,
      };
    }
    return buildManualFallbackPayload(verifiedFen, mergedList);
  }, [activeItem, verifiedFen, mergedList]);

  const lowConfidenceSquares: SquareRecognition[] = useMemo(() => {
    const rec = activeItem?.payload?.recognition;
    if (!rec) {
      return [];
    }
    return rec.squares.filter((sq) => sq.needs_review);
  }, [activeItem]);

  const lowConfidenceCount = effectivePayload.low_confidence_squares.length;

  const boardOverlayShapes: DrawShape[] = useMemo(() => {
    return effectivePayload.low_confidence_squares.map(([r, c]) => ({
      orig: visualToAlgebraic(r, c, whiteBottom) as cg.Key,
      brush: "red",
    }));
  }, [effectivePayload.low_confidence_squares, whiteBottom]);

  const fenLegalityIssues = useMemo(
    () => validateFenLegality(verifiedFen),
    [verifiedFen],
  );

  const moveTokens = useMemo(() => parseMoveTokens(movesText), [movesText]);
  const moveValidation = useMemo(
    () =>
      claimFullPgn
        ? validateMovesAgainstStartpos(moveTokens)
        : { ok: true, error: null, finalFen: null },
    [claimFullPgn, moveTokens],
  );

  const movesEndMatchesFen = useMemo(() => {
    if (!claimFullPgn || !moveValidation.ok || !moveValidation.finalFen) {
      return true;
    }
    const a = fenCoreKey(moveValidation.finalFen);
    const b = fenCoreKey(verifiedFen);
    return a !== null && a === b;
  }, [claimFullPgn, moveValidation, verifiedFen]);

  const hasUnresolvedMerge =
    claimFullPgn &&
    effectivePayload.merged_fragments !== null &&
    (effectivePayload.merged_fragments.gaps.length > 0 ||
      effectivePayload.merged_fragments.conflicts.length > 0);

  const saveBlockReasons = useMemo(() => {
    const reasons: string[] = [];
    if (fenLegalityIssues.length > 0) {
      reasons.push("Fix illegal FEN position.");
    }
    if (claimFullPgn && !moveValidation.ok && moveValidation.error) {
      reasons.push(moveValidation.error);
    }
    if (claimFullPgn && moveValidation.ok && !movesEndMatchesFen) {
      reasons.push(
        "The confirmed moves do not end at the confirmed FEN (click 'Sync FEN to final move position' or edit moves).",
      );
    }
    if (hasUnresolvedMerge) {
      reasons.push(
        "Resolve all merged fragment gaps and conflicts before saving a full PGN.",
      );
    }
    if (
      effectivePayload.needs_orientation_confirmation &&
      !orientationConfirmed
    ) {
      reasons.push("Confirm board orientation (White at bottom / top).");
    }
    if (lowConfidenceCount > 0 && !unknownSquaresResolved) {
      reasons.push(
        `Confirm all ${lowConfidenceCount} low-confidence square(s) have been reviewed.`,
      );
    }
    if (!verifiedChecked) {
      reasons.push('Check "I have verified the position and moves".');
    }
    return reasons;
  }, [
    fenLegalityIssues.length,
    claimFullPgn,
    moveValidation,
    movesEndMatchesFen,
    hasUnresolvedMerge,
    effectivePayload.needs_orientation_confirmation,
    orientationConfirmed,
    lowConfidenceCount,
    unknownSquaresResolved,
    verifiedChecked,
  ]);

  const canSave = busyAction === null && saveBlockReasons.length === 0;

  const handleConfirmAndSave = useCallback(async () => {
    if (!canSave) {
      return;
    }
    setBusyAction("save");
    setActionError(null);
    setSaveSuccess(null);

    const res = await visionConfirmAndSave({
      payload: effectivePayload,
      confirmation: {
        user_confirmed: verifiedChecked,
        orientation_confirmed: orientationConfirmed,
        resolved_unknown_squares:
          lowConfidenceCount === 0 || unknownSquaresResolved,
        confirmed_fen: verifiedFen.trim(),
        claim_full_pgn: claimFullPgn,
        confirmed_moves_san: claimFullPgn ? moveTokens : null,
      },
      white: metaWhite.trim() || null,
      black: metaBlack.trim() || null,
      result: metaResult || "*",
      played_date: metaDate.trim() || null,
      fallback_user_color: metaMyColor || null,
    });

    if (!mountedRef.current) {
      return;
    }
    setBusyAction(null);
    if (!res.ok) {
      setActionError(res.error);
      return;
    }
    setSaveSuccess({
      message: res.data.confirmed.is_position_only
        ? `Saved verified position (${res.data.import_report.imported} imported).`
        : `Saved verified game with ${res.data.confirmed.moves_san.length} plies (${res.data.import_report.imported} imported).`,
      isPositionOnly: res.data.confirmed.is_position_only,
      fen: res.data.confirmed.fen,
    });
    setVerifiedChecked(false);
  }, [
    canSave,
    effectivePayload,
    verifiedChecked,
    orientationConfirmed,
    lowConfidenceCount,
    unknownSquaresResolved,
    verifiedFen,
    claimFullPgn,
    moveTokens,
    metaWhite,
    metaBlack,
    metaResult,
    metaDate,
    metaMyColor,
  ]);

  const activeQuad = activeItem?.quadDraft ?? null;
  const imgW =
    activeItem?.payload?.board_detection?.image_width ??
    activeItem?.naturalWidth ??
    800;
  const imgH =
    activeItem?.payload?.board_detection?.image_height ??
    activeItem?.naturalHeight ??
    800;

  return (
    <div className="screen">
      <header className="screen-header">
        <div>
          <h1 className="screen-title">Screenshot Import</h1>
          <p className="screen-subtitle">
            Local 2D board detection, offline Tesseract OCR move-list reading,
            multi-screenshot fragment merging, and mandatory human verification.
            Screenshots are never auto-saved.
          </p>
        </div>
        <span className="pill pill--warn">
          {effectivePayload.quality_status === "target_met"
            ? "Quality target met"
            : "Experimental (verify every square)"}
        </span>
      </header>

      {actionError && (
        <ScreenStateView
          kind="error"
          title="Screenshot import notice"
          message={actionError.message}
          error={actionError}
        />
      )}

      {statusMessage && (
        <div className="inline-banner" role="status">
          <span>{statusMessage}</span>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setStatusMessage(null)}
          >
            Dismiss
          </button>
        </div>
      )}

      {saveSuccess && (
        <div className="success-banner" role="status">
          <span>{saveSuccess.message}</span>
          <div className="btn-group">
            <button
              type="button"
              className="btn btn-compact"
              onClick={() =>
                navigateToScreen("position-explorer", { fen: saveSuccess.fen })
              }
            >
              Open in Explorer
            </button>
            <button
              type="button"
              className="btn btn-primary btn-compact"
              onClick={() => navigateToScreen("library", {})}
            >
              Open Library
            </button>
          </div>
        </div>
      )}

      {/* Step 1: Upload / Paste / Manage Screenshots */}
      <section
        className="card stack-md"
        aria-labelledby="vision-upload-heading"
      >
        <div className="inline-row-between">
          <h2
            id="vision-upload-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            1. Add Screenshots (PNG / JPG / WebP)
          </h2>
          <div className="btn-group">
            <button
              type="button"
              className="btn btn-primary btn-compact"
              onClick={() => void handleNativePick()}
            >
              Choose files (desktop)
            </button>
            <button
              type="button"
              className="btn btn-compact"
              onClick={() => fileInputRef.current?.click()}
            >
              Load image bytes (OCR)
            </button>
            <input
              ref={fileInputRef}
              type="file"
              accept="image/png,image/jpeg,image/webp"
              multiple
              hidden
              onChange={handleFileInput}
            />
          </div>
        </div>

        <section
          aria-label="Screenshot drop zone"
          className={
            dragActive
              ? "vision-dropzone vision-dropzone--active"
              : "vision-dropzone"
          }
          onDragOver={(e) => {
            e.preventDefault();
            setDragActive(true);
          }}
          onDragLeave={() => setDragActive(false)}
          onDrop={handleDrop}
        >
          <p className="card-text">
            Drag and drop one or more chess screenshots here, or press{" "}
            <kbd className="shortcut-pill">Ctrl+V</kbd> to paste from clipboard.
          </p>
          <p className="form-hint" style={{ marginTop: 6 }}>
            3D piece sets and camera photos of physical boards are out of scope.
            For board detection in Rust, supply a local path via the desktop
            picker or below.
          </p>
        </section>

        <div className="inline-row">
          <input
            type="text"
            className="input"
            style={{ flex: 1 }}
            aria-label="Local screenshot path"
            placeholder="Optional local image path (e.g. C:\Shots\game.png or /path/to/board.png)"
            value={manualPathDraft}
            onChange={(e) => setManualPathDraft(e.target.value)}
          />
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => {
              if (!manualPathDraft.trim()) {
                return;
              }
              if (activeItem && !activeItem.imagePath) {
                updateItem(activeItem.id, (item) => ({
                  ...item,
                  imagePath: manualPathDraft.trim(),
                }));
                setStatusMessage("Attached local path to active screenshot.");
              } else {
                addPaths([manualPathDraft]);
              }
              setManualPathDraft("");
            }}
          >
            {activeItem && !activeItem.imagePath ? "Attach path" : "Add path"}
          </button>
        </div>

        {items.length === 0 ? (
          <ScreenStateView
            kind="empty"
            title="No screenshots added yet"
            message="Upload, drop, or paste a PNG, JPEG, or WebP screenshot to begin detection and OCR. You can also jump straight to the manual verification board below."
          />
        ) : (
          <ul className="vision-item-list" aria-label="Uploaded screenshots">
            {items.map((item) => {
              const isActive = activeItem?.id === item.id;
              return (
                <li
                  key={item.id}
                  className={
                    isActive ? "vision-item vision-item--active" : "vision-item"
                  }
                >
                  <button
                    type="button"
                    className="btn btn-compact"
                    style={{
                      flex: 1,
                      justifyContent: "flex-start",
                      border: "none",
                      background: "transparent",
                    }}
                    aria-pressed={isActive}
                    onClick={() => setActiveItemId(item.id)}
                  >
                    <strong className="mono">{item.label}</strong>
                    {item.imagePath && (
                      <span className="pill pill--info">path</span>
                    )}
                    {item.file && <span className="pill pill--ok">bytes</span>}
                    {item.payload && (
                      <span className="pill">
                        {item.payload.low_confidence_squares.length} low-conf
                      </span>
                    )}
                    {item.ocrResult && (
                      <span className="pill">
                        {item.ocrResult.plies.length} OCR plies
                      </span>
                    )}
                  </button>
                  <button
                    type="button"
                    className="btn btn-compact btn-danger"
                    aria-label={`Remove ${item.label}`}
                    onClick={() => removeItem(item.id)}
                  >
                    Remove
                  </button>
                </li>
              );
            })}
          </ul>
        )}
      </section>

      {/* Step 2: Calibration, Auto Detection & Manual 4-Corner Warp */}
      <section
        className="card stack-md"
        aria-labelledby="vision-detect-heading"
      >
        <div className="inline-row-between">
          <h2
            id="vision-detect-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            2. Board Detection, Calibration &amp; 4-Corner Warp
          </h2>
          <div className="inline-row">
            <label className="form-label" htmlFor={`${idPrefix}-conf`}>
              Review threshold: {confidenceThreshold.toFixed(2)}
            </label>
            <input
              id={`${idPrefix}-conf`}
              type="range"
              min="0.3"
              max="0.98"
              step="0.01"
              value={confidenceThreshold}
              onChange={(e) => setConfidenceThreshold(Number(e.target.value))}
            />
          </div>
        </div>

        <div className="btn-group">
          <button
            type="button"
            className="btn"
            disabled={busyAction !== null || !activeItem?.imagePath}
            onClick={() => void handleCalibrate()}
          >
            {busyAction === "calibrate"
              ? "Calibrating…"
              : "Calibrate from starting position"}
          </button>
          <button
            type="button"
            className="btn btn-primary"
            disabled={busyAction !== null || !activeItem?.imagePath}
            onClick={() => void handleDetectAndRecognize()}
          >
            {busyAction === "detect"
              ? "Detecting…"
              : "Detect & recognize board"}
          </button>
          <button
            type="button"
            className="btn"
            disabled={
              busyAction !== null ||
              !activeItem?.imagePath ||
              !activeItem.quadDraft
            }
            onClick={() => void handleManualWarp()}
          >
            {busyAction === "warp"
              ? "Warping…"
              : "Apply 4-corner warp & recognize"}
          </button>
          {activeItem && !activeItem.quadDraft && (
            <button
              type="button"
              className="btn btn-compact"
              onClick={() =>
                updateItem(activeItem.id, (item) => ({
                  ...item,
                  quadDraft: defaultQuadForSize(
                    item.naturalWidth ?? 800,
                    item.naturalHeight ?? 800,
                  ),
                }))
              }
            >
              Initialize 4-corner handles
            </button>
          )}
        </div>

        {calibration && (
          <div className="inline-banner" role="status">
            <span>
              Theme calibrated ({calibration.template_source}) — detection{" "}
              {calibration.board_detection.method} (
              {(calibration.board_detection.confidence * 100).toFixed(0)}%).
            </span>
          </div>
        )}

        {activeItem && activeQuad && (
          <div className="stack-sm">
            <span className="form-label">
              Manual 4-corner coordinates (image pixels; drag dots on preview or
              edit below)
            </span>
            <div className="vision-corner-grid">
              {CORNER_ORDER.map((corner) => (
                <div key={corner} className="vision-corner-card">
                  <div className="form-label" style={{ marginBottom: 4 }}>
                    {CORNER_LABELS[corner]}
                  </div>
                  <div className="inline-row">
                    <label
                      className="form-hint"
                      htmlFor={`${idPrefix}-${corner}-x`}
                    >
                      X
                    </label>
                    <input
                      id={`${idPrefix}-${corner}-x`}
                      type="number"
                      className="input"
                      style={{ width: 92 }}
                      value={Math.round(activeQuad[corner].x)}
                      onChange={(e) =>
                        updateCornerField(corner, "x", e.target.value)
                      }
                    />
                    <label
                      className="form-hint"
                      htmlFor={`${idPrefix}-${corner}-y`}
                    >
                      Y
                    </label>
                    <input
                      id={`${idPrefix}-${corner}-y`}
                      type="number"
                      className="input"
                      style={{ width: 92 }}
                      value={Math.round(activeQuad[corner].y)}
                      onChange={(e) =>
                        updateCornerField(corner, "y", e.target.value)
                      }
                    />
                  </div>
                </div>
              ))}
            </div>
          </div>
        )}
      </section>

      {/* Step 3: Offline OCR Move List & Multi-Screenshot Merge */}
      <section className="card stack-md" aria-labelledby="vision-ocr-heading">
        <div className="inline-row-between">
          <h2
            id="vision-ocr-heading"
            className="card-title"
            style={{ margin: 0 }}
          >
            3. Offline OCR Move List &amp; Fragment Merge
          </h2>
          <span className="status-offline">Zero CDN requests</span>
        </div>

        <div className="form-grid">
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-invert`}>
              Dark-theme inversion
            </label>
            <select
              id={`${idPrefix}-invert`}
              className="select"
              value={invertMode}
              onChange={(e) =>
                setInvertMode(e.target.value as "auto" | "true" | "false")
              }
            >
              <option value="auto">Auto detect</option>
              <option value="true">Invert (light text on dark)</option>
              <option value="false">Do not invert</option>
            </select>
          </div>
          <div className="form-field">
            <span className="form-label">Optional move-list crop (px)</span>
            <div className="inline-row">
              {(["x", "y", "width", "height"] as const).map((field) => (
                <input
                  key={field}
                  type="number"
                  className="input"
                  style={{ width: 72 }}
                  placeholder={field.toUpperCase()}
                  aria-label={`OCR crop ${field}`}
                  value={cropDraft[field]}
                  onChange={(e) =>
                    setCropDraft((prev) => ({
                      ...prev,
                      [field]: e.target.value,
                    }))
                  }
                />
              ))}
            </div>
          </div>
        </div>

        <div className="btn-group">
          <button
            type="button"
            className="btn btn-primary"
            disabled={busyAction !== null || !activeItem?.file}
            onClick={() => void handleRunOcr()}
          >
            {busyAction === "ocr" ? "Running OCR…" : "Offline OCR Move List"}
          </button>
          {busyAction === "ocr" && (
            <button
              type="button"
              className="btn btn-danger"
              onClick={handleCancelOcr}
            >
              Cancel OCR
            </button>
          )}
          <button
            type="button"
            className="btn"
            disabled={busyAction !== null || items.length === 0}
            onClick={() => void handleMergeFragments()}
          >
            {busyAction === "merge"
              ? "Merging…"
              : "Merge fragments across screenshots"}
          </button>
        </div>

        {ocrProgress && (
          <div className="stack-sm" role="status">
            <div className="inline-row-between">
              <span className="form-hint">
                OCR stage: <strong>{ocrProgress.stage}</strong> —{" "}
                {ocrProgress.status}
              </span>
              <span className="mono">
                {Math.round(ocrProgress.progress * 100)}%
              </span>
            </div>
            <div className="status-progress-bar" style={{ width: "100%" }}>
              <div
                className="status-progress-fill"
                style={{ width: `${Math.round(ocrProgress.progress * 100)}%` }}
              />
            </div>
          </div>
        )}

        {activeItem?.ocrResult && (
          <div className="stack-sm">
            <div className="inline-row">
              <span className="pill pill--ok">
                Offline: {String(activeItem.ocrResult.offline)}
              </span>
              <span className="pill">
                Plies: {activeItem.ocrResult.plies.length}
              </span>
              <span className="pill">
                Mean confidence:{" "}
                {activeItem.ocrResult.meanConfidence !== null
                  ? `${(activeItem.ocrResult.meanConfidence * 100).toFixed(0)}%`
                  : "—"}
              </span>
              {activeItem.ocrResult.hasFigurinePlaceholders && (
                <span className="pill pill--warn">
                  Contains figurine placeholders
                </span>
              )}
            </div>
            {activeItem.ocrResult.unparsedTokens.length > 0 && (
              <p className="form-hint">
                Unparsed tokens:{" "}
                <span className="mono">
                  {activeItem.ocrResult.unparsedTokens.join(", ")}
                </span>
              </p>
            )}
          </div>
        )}

        {activeItem?.reconstruction && (
          <div className="stack-sm">
            <div className="inline-row">
              <span
                className={
                  activeItem.reconstruction.status === "exact_match"
                    ? "pill pill--ok"
                    : "pill pill--warn"
                }
              >
                Reconstruction:{" "}
                {activeItem.reconstruction.status.replace(/_/g, " ")}
              </span>
              {activeItem.reconstruction.failed_at_ply !== null && (
                <span className="pill pill--error">
                  Failed at ply {activeItem.reconstruction.failed_at_ply + 1}
                </span>
              )}
            </div>
            {activeItem.reconstruction.ambiguous_plies.length > 0 && (
              <ul className="backup-list">
                {activeItem.reconstruction.ambiguous_plies.map((amb) => (
                  <li key={amb.ply_index} className="backup-item">
                    <strong>Ply {amb.ply_index + 1}:</strong>{" "}
                    <span className="mono">
                      {amb.candidate_sans.join(" / ")}
                    </span>{" "}
                    — {amb.reason}
                  </li>
                ))}
              </ul>
            )}
            {activeItem.reconstruction.beams.length > 0 && (
              <div className="stack-sm">
                {activeItem.reconstruction.beams
                  .slice(0, 3)
                  .map((beam, idx) => (
                    <div
                      key={`${beam.final_position_key}-${beam.moves.map((m) => m.uci).join(",")}`}
                      className="backup-item"
                    >
                      <div className="inline-row-between">
                        <span className="mono">
                          Beam {idx + 1} ({beam.moves.length} plies, score{" "}
                          {beam.total_score.toFixed(2)})
                        </span>
                        <button
                          type="button"
                          className="btn btn-compact"
                          onClick={() => {
                            setMovesText(
                              formatSavedMoveList(beam.moves.map((m) => m.san)),
                            );
                            setVerifiedFen(beam.final_fen);
                            setSetupResetKey((k) => k + 1);
                            setVerifiedChecked(false);
                          }}
                        >
                          Use beam
                        </button>
                      </div>
                      <p className="state-meta" style={{ marginTop: 4 }}>
                        {formatSavedMoveList(beam.moves.map((m) => m.san))}
                      </p>
                      {beam.board_comparison &&
                        !beam.board_comparison.matched && (
                          <p
                            className="form-hint"
                            style={{ color: "var(--status-warn)" }}
                          >
                            Board mismatch on{" "}
                            {beam.board_comparison.differing_squares
                              .map(
                                (d) =>
                                  `${d.square} (expected ${pieceClassLabel(d.expected)}, saw ${pieceClassLabel(d.actual)})`,
                              )
                              .join("; ")}
                          </p>
                        )}
                    </div>
                  ))}
              </div>
            )}
          </div>
        )}

        {/* Editable per-screenshot fragments */}
        {items.length > 0 && (
          <div className="stack-sm">
            <span className="form-label">Per-screenshot move fragments</span>
            {items.map((item) => (
              <div key={`frag-${item.id}`} className="backup-item stack-sm">
                <div className="inline-row">
                  <strong className="mono">{item.label}</strong>
                  <label
                    className="form-hint"
                    htmlFor={`${idPrefix}-mn-${item.id}`}
                  >
                    Start move #
                  </label>
                  <input
                    id={`${idPrefix}-mn-${item.id}`}
                    type="number"
                    min={1}
                    className="input"
                    style={{ width: 70 }}
                    value={item.fragmentStartMove}
                    onChange={(e) =>
                      updateItem(item.id, (it) => ({
                        ...it,
                        fragmentStartMove: Math.max(
                          1,
                          Number(e.target.value) || 1,
                        ),
                      }))
                    }
                  />
                  <select
                    className="select"
                    style={{ width: 100 }}
                    aria-label={`Start side for ${item.label}`}
                    value={item.fragmentStartSide}
                    onChange={(e) =>
                      updateItem(item.id, (it) => ({
                        ...it,
                        fragmentStartSide: e.target.value as Side,
                      }))
                    }
                  >
                    <option value="white">White</option>
                    <option value="black">Black</option>
                  </select>
                </div>
                <input
                  type="text"
                  className="input mono"
                  aria-label={`Fragment moves for ${item.label}`}
                  placeholder="SAN moves (e.g. e4 e5 Nf3 Nc6)"
                  value={item.fragmentMovesText}
                  onChange={(e) =>
                    updateItem(item.id, (it) => ({
                      ...it,
                      fragmentMovesText: e.target.value,
                    }))
                  }
                />
              </div>
            ))}
          </div>
        )}

        {mergedList && (
          <section className="stack-sm" aria-label="Merged move fragments">
            <div className="inline-row">
              <span
                className={
                  mergedList.is_complete_from_move_one &&
                  mergedList.gaps.length === 0 &&
                  mergedList.conflicts.length === 0
                    ? "pill pill--ok"
                    : "pill pill--warn"
                }
              >
                {mergedList.is_complete_from_move_one
                  ? "Complete from move 1"
                  : "Partial fragment"}
              </span>
              <span className="pill">
                Overlaps:{" "}
                {mergedList.plies.filter((p) => p.sources.length > 1).length}
              </span>
              <span className="pill">Gaps: {mergedList.gaps.length}</span>
              <span className="pill">
                Conflicts: {mergedList.conflicts.length}
              </span>
              {mergedList.plies.length > 0 && (
                <button
                  type="button"
                  className="btn btn-compact"
                  onClick={() => {
                    setMovesText(
                      formatSavedMoveList(mergedList.plies.map((p) => p.san)),
                    );
                    setVerifiedChecked(false);
                  }}
                >
                  Copy merged moves to verifier
                </button>
              )}
            </div>

            <div className="vision-merge-list">
              {mergedList.plies.map((ply) => {
                const isConflict = mergedList.conflicts.some(
                  (c) => c.ply_index === ply.ply_index,
                );
                const isOverlap = ply.sources.length > 1;
                return (
                  <span
                    key={`${ply.ply_index}-${ply.san}`}
                    className={
                      isConflict
                        ? "vision-ply-chip vision-ply-chip--conflict"
                        : isOverlap
                          ? "vision-ply-chip vision-ply-chip--overlap"
                          : "vision-ply-chip"
                    }
                    title={`Sources: ${ply.sources.join(", ")}`}
                  >
                    {ply.move_number}
                    {ply.side === "white" ? "." : "..."} {ply.san}
                    {isOverlap ? ` (${ply.sources.length})` : ""}
                  </span>
                );
              })}
            </div>

            {mergedList.gaps.length > 0 && (
              <div className="warning-banner">
                <strong>Missing move gaps:</strong>
                {mergedList.gaps.map((gap) => (
                  <span key={`${gap.start_ply_index}-${gap.end_ply_index}`}>
                    {gap.is_leading_gap ? "Leading gap: " : "Gap: "}
                    from move {gap.start_move_number} ({gap.start_side}) —{" "}
                    {gap.missing_plies} missing ply/plies.
                  </span>
                ))}
              </div>
            )}

            {mergedList.conflicts.length > 0 && (
              <div className="error-banner">
                <strong>Overlapping conflicts (must resolve):</strong>
                {mergedList.conflicts.map((conflict) => (
                  <span key={conflict.ply_index}>
                    Move {conflict.move_number} ({conflict.side}):{" "}
                    {conflict.entries
                      .map((e) => `${e.source_id}="${e.token}"`)
                      .join(" vs ")}
                  </span>
                ))}
              </div>
            )}
          </section>
        )}
      </section>

      {/* Step 4: MANDATORY VERIFICATION SCREEN (Part 8.3) */}
      <section
        className="card stack-md"
        aria-labelledby="vision-verify-heading"
      >
        <div className="inline-row-between">
          <div>
            <h2
              id="vision-verify-heading"
              className="card-title"
              style={{ margin: 0 }}
            >
              4. Mandatory Verification (Required Before Saving)
            </h2>
            <p className="form-hint" style={{ marginTop: 4 }}>
              Compare source screenshot and reconstructed board side by side. A
              board screenshot alone cannot reveal side to move, castling, or en
              passant — confirm every detail explicitly.
            </p>
          </div>
          <button
            type="button"
            className="btn btn-compact"
            onClick={() => setShowSetupEditor((v) => !v)}
          >
            {showSetupEditor ? "Hide piece editor" : "Edit pieces / flags"}
          </button>
        </div>

        <div className="vision-side-by-side">
          {/* Source image preview with draggable 4-corner quad SVG */}
          <div className="stack-sm">
            <span className="form-label">Source screenshot</span>
            {activeItem?.previewUrl ? (
              <div className="vision-preview-frame">
                <img
                  src={activeItem.previewUrl}
                  alt={`Uploaded screenshot ${activeItem.label}`}
                  className="vision-preview-img"
                  onLoad={(e) => {
                    const img = e.currentTarget;
                    if (
                      img.naturalWidth > 0 &&
                      img.naturalHeight > 0 &&
                      (activeItem.naturalWidth !== img.naturalWidth ||
                        activeItem.naturalHeight !== img.naturalHeight)
                    ) {
                      updateItem(activeItem.id, (it) => ({
                        ...it,
                        naturalWidth: img.naturalWidth,
                        naturalHeight: img.naturalHeight,
                      }));
                    }
                  }}
                />
                {activeQuad && (
                  <svg
                    ref={previewSvgRef}
                    className="vision-quad-overlay"
                    viewBox={`0 0 ${imgW} ${imgH}`}
                    preserveAspectRatio="xMidYMid meet"
                    aria-label="Board corner handles overlay"
                    onPointerMove={handleCornerPointerMove}
                    onPointerUp={() => {
                      draggingCornerRef.current = null;
                    }}
                    onPointerCancel={() => {
                      draggingCornerRef.current = null;
                    }}
                  >
                    <polygon
                      points={CORNER_ORDER.map(
                        (k) => `${activeQuad[k].x},${activeQuad[k].y}`,
                      ).join(" ")}
                      fill="rgba(56, 189, 142, 0.14)"
                      stroke="var(--accent)"
                      strokeWidth={Math.max(2, imgW / 280)}
                    />
                    {CORNER_ORDER.map((k) => (
                      <circle
                        key={k}
                        className="vision-corner-handle"
                        cx={activeQuad[k].x}
                        cy={activeQuad[k].y}
                        r={Math.max(6, imgW / 90)}
                        onPointerDown={(e) => {
                          draggingCornerRef.current = k;
                          e.currentTarget.setPointerCapture?.(e.pointerId);
                        }}
                      />
                    ))}
                  </svg>
                )}
              </div>
            ) : (
              <div className="state-panel">
                <span className="form-hint">
                  {activeItem?.imagePath
                    ? `Local file path ready for detection: ${activeItem.imagePath}. (Load image bytes via browser picker or Ctrl+V to preview pixels inline.)`
                    : "No image preview loaded."}
                </span>
              </div>
            )}

            {lowConfidenceCount > 0 && (
              <div className="warning-banner" role="alert">
                <strong>
                  {lowConfidenceCount} low-confidence square(s) outlined in red
                  on board:
                </strong>
                {lowConfidenceSquares.length > 0 ? (
                  <ul style={{ margin: "4px 0 0", paddingLeft: 18 }}>
                    {lowConfidenceSquares.map((sq) => {
                      const alg = visualToAlgebraic(
                        sq.visual_row,
                        sq.visual_col,
                        whiteBottom,
                      );
                      return (
                        <li
                          key={`${sq.visual_row}-${sq.visual_col}`}
                          className="mono"
                        >
                          {alg}: {pieceClassLabel(sq.class)} (
                          {(sq.confidence * 100).toFixed(0)}%, alt:{" "}
                          {pieceClassLabel(sq.second_best_class)})
                        </li>
                      );
                    })}
                  </ul>
                ) : (
                  <span className="mono">
                    {effectivePayload.low_confidence_squares
                      .map(([r, c]) => visualToAlgebraic(r, c, whiteBottom))
                      .join(", ")}
                  </span>
                )}
                <label className="checkbox-row" style={{ marginTop: 6 }}>
                  <input
                    type="checkbox"
                    checked={unknownSquaresResolved}
                    onChange={(e) => {
                      setUnknownSquaresResolved(e.target.checked);
                      if (!e.target.checked) {
                        setVerifiedChecked(false);
                      }
                    }}
                  />
                  <span>
                    I have reviewed and resolved all low-confidence squares
                  </span>
                </label>
              </div>
            )}
          </div>

          {/* Reconstructed board & orientation confirmation */}
          <div className="stack-sm">
            <div className="inline-row-between">
              <span className="form-label">Reconstructed board</span>
              <fieldset className="btn-group" aria-label="Board orientation">
                <button
                  type="button"
                  className={
                    whiteBottom
                      ? "btn btn-primary btn-compact"
                      : "btn btn-compact"
                  }
                  aria-pressed={whiteBottom}
                  onClick={() => {
                    setWhiteBottom(true);
                    setOrientationConfirmed(false);
                    setVerifiedChecked(false);
                  }}
                >
                  White at bottom
                </button>
                <button
                  type="button"
                  className={
                    !whiteBottom
                      ? "btn btn-primary btn-compact"
                      : "btn btn-compact"
                  }
                  aria-pressed={!whiteBottom}
                  onClick={() => {
                    setWhiteBottom(false);
                    setOrientationConfirmed(false);
                    setVerifiedChecked(false);
                  }}
                >
                  White at top
                </button>
              </fieldset>
            </div>

            <div className="vision-board-wrap">
              <ChessBoard
                fen={verifiedFen}
                orientation={whiteBottom ? "white" : "black"}
                readOnly
                autoShapes={boardOverlayShapes}
                ariaLabel="Reconstructed board preview"
              />
            </div>

            <label className="checkbox-row">
              <input
                type="checkbox"
                checked={orientationConfirmed}
                onChange={(e) => {
                  setOrientationConfirmed(e.target.checked);
                  if (!e.target.checked) {
                    setVerifiedChecked(false);
                  }
                }}
              />
              <span>
                Orientation confirmed:{" "}
                <strong>
                  {whiteBottom ? "White at bottom" : "White at top"}
                </strong>
              </span>
            </label>
          </div>
        </div>

        {/* Editable FEN / side-to-move / castling / EP */}
        <div className="form-grid">
          <div className="form-field form-field--full">
            <label className="form-label" htmlFor={`${idPrefix}-fen`}>
              Confirmed FEN (position, side to move, castling, en passant,
              clocks)
            </label>
            <div className="inline-row">
              <input
                id={`${idPrefix}-fen`}
                type="text"
                className="input mono"
                style={{ flex: 1 }}
                value={verifiedFen}
                onChange={(e) => {
                  setVerifiedFen(e.target.value);
                  setSetupResetKey((k) => k + 1);
                  setVerifiedChecked(false);
                }}
              />
              {claimFullPgn &&
                moveValidation.ok &&
                moveValidation.finalFen &&
                !movesEndMatchesFen && (
                  <button
                    type="button"
                    className="btn btn-compact"
                    onClick={() => {
                      if (moveValidation.finalFen) {
                        setVerifiedFen(moveValidation.finalFen);
                        setSetupResetKey((k) => k + 1);
                      }
                    }}
                  >
                    Sync FEN to final move position
                  </button>
                )}
            </div>
            {fenLegalityIssues.length > 0 && (
              <div className="error-banner" role="alert">
                <strong>Illegal position:</strong>
                {fenLegalityIssues.map((issue) => (
                  <span key={issue}>{issue}</span>
                ))}
              </div>
            )}
          </div>
        </div>

        {showSetupEditor && (
          <div
            className="card"
            style={{ backgroundColor: "var(--bg-surface-elevated)" }}
          >
            <PositionSetup
              key={setupResetKey}
              initialFen={verifiedFen}
              onChange={(nextFen) => {
                setVerifiedFen(nextFen);
                setVerifiedChecked(false);
              }}
              onApply={(nextFen) => {
                setVerifiedFen(nextFen);
                setShowSetupEditor(false);
                setVerifiedChecked(false);
              }}
            />
          </div>
        )}

        {/* Import mode & editable moves */}
        <div className="stack-sm">
          <fieldset className="btn-group" aria-label="Import mode">
            <label className="checkbox-row">
              <input
                type="radio"
                name={`${idPrefix}-mode`}
                checked={!claimFullPgn}
                onChange={() => {
                  setClaimFullPgn(false);
                  setVerifiedChecked(false);
                }}
              />
              <span>Position only (FEN) — do not invent move history</span>
            </label>
            <label className="checkbox-row">
              <input
                type="radio"
                name={`${idPrefix}-mode`}
                checked={claimFullPgn}
                onChange={() => {
                  setClaimFullPgn(true);
                  setVerifiedChecked(false);
                }}
              />
              <span>Full game from move 1 (PGN)</span>
            </label>
          </fieldset>

          {claimFullPgn && (
            <div className="form-field">
              <label className="form-label" htmlFor={`${idPrefix}-moves`}>
                Confirmed SAN move list (from move 1)
              </label>
              <textarea
                id={`${idPrefix}-moves`}
                className="textarea"
                placeholder="1. e4 e5 2. Nf3 Nc6"
                value={movesText}
                onChange={(e) => {
                  setMovesText(e.target.value);
                  setVerifiedChecked(false);
                }}
              />
              {!moveValidation.ok && moveValidation.error && (
                <div className="error-banner" role="alert">
                  <span>{moveValidation.error}</span>
                </div>
              )}
            </div>
          )}
        </div>

        {/* Optional metadata */}
        <div className="form-grid">
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-white`}>
              White player
            </label>
            <input
              id={`${idPrefix}-white`}
              type="text"
              className="input"
              placeholder="White"
              value={metaWhite}
              onChange={(e) => setMetaWhite(e.target.value)}
            />
          </div>
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-black`}>
              Black player
            </label>
            <input
              id={`${idPrefix}-black`}
              type="text"
              className="input"
              placeholder="Black"
              value={metaBlack}
              onChange={(e) => setMetaBlack(e.target.value)}
            />
          </div>
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-result`}>
              Result
            </label>
            <select
              id={`${idPrefix}-result`}
              className="select"
              value={metaResult}
              onChange={(e) => setMetaResult(e.target.value)}
            >
              <option value="*">* (unknown / ongoing)</option>
              <option value="1-0">1-0 (White won)</option>
              <option value="0-1">0-1 (Black won)</option>
              <option value="1/2-1/2">1/2-1/2 (Draw)</option>
            </select>
          </div>
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-date`}>
              Played date (optional)
            </label>
            <input
              id={`${idPrefix}-date`}
              type="text"
              className="input"
              placeholder="YYYY.MM.DD"
              value={metaDate}
              onChange={(e) => setMetaDate(e.target.value)}
            />
          </div>
          <div className="form-field">
            <label className="form-label" htmlFor={`${idPrefix}-mycolor`}>
              My color (if unmatched)
            </label>
            <select
              id={`${idPrefix}-mycolor`}
              className="select"
              value={metaMyColor}
              onChange={(e) =>
                setMetaMyColor(e.target.value as "" | "white" | "black")
              }
            >
              <option value="">Detect from identities</option>
              <option value="white">White</option>
              <option value="black">Black</option>
            </select>
          </div>
        </div>

        {/* Mandatory explicit confirmation checkbox + gated Save */}
        <div
          className="card stack-sm"
          style={{ backgroundColor: "var(--bg-surface-elevated)" }}
        >
          <label className="checkbox-row">
            <input
              type="checkbox"
              checked={verifiedChecked}
              onChange={(e) => setVerifiedChecked(e.target.checked)}
            />
            <strong>I have verified the position and moves</strong>
          </label>

          {saveBlockReasons.length > 0 && (
            <ul className="form-hint" style={{ margin: 0, paddingLeft: 18 }}>
              {saveBlockReasons.map((reason) => (
                <li key={reason}>{reason}</li>
              ))}
            </ul>
          )}

          <div className="inline-row">
            <button
              type="button"
              className="btn btn-primary"
              disabled={!canSave}
              onClick={() => void handleConfirmAndSave()}
            >
              {busyAction === "save" ? "Saving…" : "Save verified import"}
            </button>
          </div>
        </div>
      </section>
    </div>
  );
}
