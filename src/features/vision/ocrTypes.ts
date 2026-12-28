// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Typed contracts for CHESSLAB's strictly offline Tesseract OCR pipeline.
 *
 * Structures are designed to feed the Rust beam-search move reconstruction
 * module (`src-tauri/src/vision/reconstruct.rs`) without inventing moves or
 * hiding recognition uncertainty.
 */

export type OcrColor = "white" | "black";

export type OcrCoreVariant = "lstm" | "simd-lstm" | "relaxedsimd-lstm";

export type OcrErrorCode =
  "OCR_FAILED" | "OCR_CANCELLED" | "OCR_INVALID_CONFIG" | "IMAGE_UNREADABLE";

export interface OcrError {
  code: OcrErrorCode;
  message: string;
  detail: string | null;
  recovery: string;
}

export type OcrResultToken = "1-0" | "0-1" | "1/2-1/2" | "*";

/**
 * Rectangular crop region in source image pixels.
 */
export interface OcrRegion {
  /** Left edge in source image pixels (integer >= 0). */
  x: number;
  /** Top edge in source image pixels (integer >= 0). */
  y: number;
  /** Region width in pixels (integer > 0). */
  width: number;
  /** Region height in pixels (integer > 0). */
  height: number;
  /** Whether the region came from auto-detection or manual user selection. */
  source?: "auto" | "manual";
}

export type OcrTokenSource =
  "exact" | "normalized" | "confusion" | "castling" | "figurine";

/**
 * One candidate SAN-like token derived from raw OCR output for beam search.
 */
export interface OcrTokenCandidate {
  /** Candidate token text fed to the legal-move beam search. */
  text: string;
  /** Normalized confidence score in [0, 1]. */
  confidence: number;
  /** How this candidate was derived from the raw OCR token. */
  source: OcrTokenSource;
  /** Human-readable explanation when normalization or substitution occurred. */
  reason?: string;
  /** True when the leading piece symbol is missing/placeholder and needs legality or icon resolution. */
  needsPieceResolution?: boolean;
}

/**
 * One ordered half-move slot parsed from OCR move-list text.
 */
export interface OcrPlyLine {
  /** Chess full-move number (1-based), or null if absent/unreadable in a fragment. */
  moveNumber: number | null;
  /** Side to move when inferable from move-number markers, else null. */
  color: OcrColor | null;
  /** Zero-based index inside this OCR fragment (not necessarily game ply if partial). */
  fragmentPlyIndex: number;
  /** Unmodified OCR token text prior to normalization. */
  rawText: string;
  /** Ordered candidate alternatives (highest confidence first). */
  candidates: OcrTokenCandidate[];
  /** Best confidence score for this slot in [0, 1]. */
  confidence: number;
  /** True when low confidence, ambiguity, repair, or placeholder requires user/beam-search review. */
  needsReview: boolean;
  /** True when an unrecognized figurine/piece-icon placeholder was encountered. */
  hasFigurinePlaceholder: boolean;
  /** Diagnostic notes explaining uncertainty or applied confusion rules. */
  notes: string[];
}

/**
 * Complete parsed move-list output from offline OCR.
 */
export interface OcrMoveListResult {
  /** Raw text returned by Tesseract before any normalization. */
  rawText: string;
  /** Overall page confidence normalized to [0, 1], or null if unavailable. */
  meanConfidence: number | null;
  /** Ordered ply slots with candidate alternatives. */
  plies: OcrPlyLine[];
  /** Explicit trailing game result token if observed, else null. */
  resultToken: OcrResultToken | null;
  /** Optional crop region used during OCR. */
  region: OcrRegion | null;
  /** True when any ply or unparsed token needs review or confidence is low. */
  needsReview: boolean;
  /** True when at least one ply contains a figurine/piece-icon placeholder. */
  hasFigurinePlaceholders: boolean;
  /** Tokens that could not be classified as move numbers, results, or moves. */
  unparsedTokens: string[];
  /** True when produced through the validated offline OCR runner. */
  offline: boolean;
  /** Elapsed wall time in milliseconds, or null for pure text parsing. */
  durationMs: number | null;
}

export type OcrProgressStage =
  | "initializing"
  | "preprocessing"
  | "loading-core"
  | "loading-language"
  | "recognizing"
  | "parsing"
  | "done"
  | "cancelled"
  | "error";

export interface OcrProgress {
  stage: OcrProgressStage;
  /** Normalized progress in [0, 1]. */
  progress: number;
  status: string;
}

/**
 * Minimal RGBA pixel buffer shape so preprocessing stays pure and testable
 * without requiring a browser `ImageData` constructor.
 */
export interface PixelImageData {
  readonly data: Uint8ClampedArray;
  readonly width: number;
  readonly height: number;
}

export interface OcrPreprocessOptions {
  /** Explicit upscale factor clamped to [1, 4]. */
  scale?: number;
  /** Minimum height target for automatic upscaling (default: 240 px). */
  targetMinHeight?: number;
  /** Output pixel budget guard (default: 16_000_000). */
  maxOutputPixels?: number;
  /** Optional explicit grayscale threshold in [0, 255] overriding Otsu. */
  manualThreshold?: number;
  /** Invert light-on-dark images before binarizing (default: "auto"). */
  invert?: "auto" | boolean;
}

export interface OcrPreprocessResult {
  imageData: PixelImageData;
  /** Threshold in [0, 255] applied during binarization. */
  threshold: number;
  /** Effective upscale factor applied. */
  scale: number;
  /** Whether luminance inversion was applied. */
  inverted: boolean;
  width: number;
  height: number;
  originalWidth: number;
  originalHeight: number;
}

/**
 * Validated offline-only Tesseract worker configuration.
 */
export interface OcrOfflineConfig {
  workerPath: string;
  corePath: string;
  workerBlobURL: false;
  gzip: false;
  cacheMethod: "none" | "readOnly";
  cachePath?: string;
  langPath?: string;
  langCode: string;
}

export interface OcrLoggerMessage {
  jobId?: string;
  progress: number;
  status: string;
  userJobId?: string;
  workerId?: string;
}

export interface OcrWorkerParams {
  tessedit_pageseg_mode?: string;
  tessedit_char_whitelist?: string;
  preserve_interword_spaces?: string;
  [propName: string]: unknown;
}

export interface OcrWorkerSymbol {
  text: string;
  confidence: number;
}

export interface OcrWorkerWord {
  text: string;
  confidence: number;
  symbols?: OcrWorkerSymbol[];
}

export interface OcrWorkerLine {
  words: OcrWorkerWord[];
  text: string;
  confidence: number;
}

export interface OcrWorkerParagraph {
  lines: OcrWorkerLine[];
}

export interface OcrWorkerBlock {
  paragraphs: OcrWorkerParagraph[];
}

export interface OcrRecognizePage {
  text: string;
  confidence: number;
  blocks?: OcrWorkerBlock[] | null;
}

export interface OcrRecognizeResult {
  data: OcrRecognizePage;
}

export interface OcrRecognizeOptions {
  rectangle?: {
    left: number;
    top: number;
    width: number;
    height: number;
  };
}

export interface OcrWorkerLike {
  setParameters(params: OcrWorkerParams): Promise<unknown>;
  recognize(
    image: unknown,
    options?: OcrRecognizeOptions,
    output?: { text?: boolean; blocks?: boolean },
  ): Promise<OcrRecognizeResult>;
  terminate(): Promise<unknown>;
}

export interface OcrCreateWorkerOptions {
  workerPath: string;
  corePath: string;
  workerBlobURL: false;
  gzip: false;
  cacheMethod: "none" | "readOnly";
  cachePath?: string;
  langPath?: string;
  logger?: (message: OcrLoggerMessage) => void;
  errorHandler?: (error: unknown) => void;
}

export interface OcrInitConfig {
  load_system_dawg: "0";
  load_freq_dawg: "0";
  load_unambig_dawg: "0";
  load_punc_dawg: "0";
  load_number_dawg: "0";
  load_bigram_dawg: "0";
}

export type CreateWorkerFn = (
  langs: string,
  oem: number,
  options: OcrCreateWorkerOptions,
  config: OcrInitConfig,
) => Promise<OcrWorkerLike>;

export type OcrImageInput =
  | PixelImageData
  | HTMLCanvasElement
  | OffscreenCanvas
  | Blob
  | File
  | Uint8Array
  | ArrayBuffer;

export interface OcrOptions {
  /** Uncompressed `<langCode>.traineddata` bytes supplied locally (e.g. from Rust IPC). */
  langData?: Uint8Array | ArrayBuffer;
  /** Local root-relative directory holding uncompressed `<langCode>.traineddata`. */
  langPath?: string;
  /** Language code matching supplied traineddata (default: "eng"). */
  langCode?: string;
  /** Explicit local worker script path (default: "/ocr/worker.min.js"). */
  workerPath?: string;
  /** Explicit local `.js` WASM loader path (default: "/ocr/tesseract-core-lstm.js"). */
  corePath?: string;
  /** Convenience selector for a staged offline LSTM core when `corePath` is omitted. */
  coreVariant?: OcrCoreVariant;
  /** Literal `false` enforced in offline mode; passing `true` at runtime fails validation. */
  workerBlobURL?: false;
  /** Literal `false` enforced in offline mode; passing `true` at runtime fails validation. */
  gzip?: false;
  /** Optional crop region in source image pixels. */
  region?: OcrRegion;
  /** Preprocessing options for pixel buffers / canvases. */
  preprocess?: OcrPreprocessOptions;
  /** Character whitelist passed to Tesseract (defaults to `CHESS_OCR_WHITELIST`). */
  whitelist?: string;
  /** Confidence threshold in [0, 1] below which plies are marked `needsReview` (default: 0.75). */
  reviewConfidenceThreshold?: number;
  /** Cancellation signal; aborting terminates the active worker. */
  signal?: AbortSignal;
  /** Optional progress listener. */
  onProgress?: (progress: OcrProgress) => void;
  /** Dependency-injection hook for unit tests only. */
  createWorkerImpl?: CreateWorkerFn;
  /** Dependency-injection hook for staging `langData` into local cache storage in tests. */
  stageLangDataImpl?: (cacheKey: string, data: Uint8Array) => Promise<void>;
}

export type OcrRunResult =
  { ok: true; value: OcrMoveListResult } | { ok: false; error: OcrError };

export interface ParseOcrMoveListOptions {
  /** Page-level confidence normalized to [0, 1]. */
  meanConfidence?: number | null;
  /** Optional per-token confidences aligned with whitespace-delimited tokens. */
  tokenConfidences?: readonly (number | null)[];
  /** Threshold in [0, 1] below which a ply is marked `needsReview` (default: 0.75). */
  reviewConfidenceThreshold?: number;
  /** Optional crop region metadata attached to the result. */
  region?: OcrRegion | null;
  /** Whether the text came from the validated offline OCR runner. */
  offline?: boolean;
  /** Elapsed OCR time in milliseconds, or null for pure parsing. */
  durationMs?: number | null;
}
