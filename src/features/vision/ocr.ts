// SPDX-License-Identifier: GPL-3.0-or-later

import { createWorker, OEM, PSM } from "tesseract.js";
import type {
  CreateWorkerFn,
  OcrColor,
  OcrCoreVariant,
  OcrCreateWorkerOptions,
  OcrError,
  OcrErrorCode,
  OcrImageInput,
  OcrInitConfig,
  OcrLoggerMessage,
  OcrMoveListResult,
  OcrOfflineConfig,
  OcrOptions,
  OcrPlyLine,
  OcrPreprocessOptions,
  OcrPreprocessResult,
  OcrProgress,
  OcrProgressStage,
  OcrRecognizeOptions,
  OcrRecognizePage,
  OcrRegion,
  OcrResultToken,
  OcrRunResult,
  OcrTokenCandidate,
  OcrTokenSource,
  OcrWorkerLike,
  ParseOcrMoveListOptions,
  PixelImageData,
} from "./ocrTypes";

/** Explicit app-local Tesseract worker script bundled in `public/ocr/`. */
export const DEFAULT_OCR_WORKER_PATH = "/ocr/worker.min.js";

/**
 * Explicit app-local `.js` core loader bundled in `public/ocr/`.
 *
 * Must point at a `.js` file rather than a directory because
 * `tesseract.js@7.0.0` `getCore.js` looks for omitted base64 `*.wasm.js`
 * bundles whenever `corePath` does not end in `js`.
 */
export const DEFAULT_OCR_CORE_PATH = "/ocr/tesseract-core-lstm.js";

/** All staged offline LSTM core loader paths under `public/ocr/`. */
export const OCR_CORE_PATHS: Readonly<Record<OcrCoreVariant, string>> = {
  lstm: "/ocr/tesseract-core-lstm.js",
  "simd-lstm": "/ocr/tesseract-core-simd-lstm.js",
  "relaxedsimd-lstm": "/ocr/tesseract-core-relaxedsimd-lstm.js",
};

/** Exact character whitelist for chess SAN move-list OCR. */
export const CHESS_OCR_WHITELIST = "KQRBNPOx+#=1234567890abcdefgh.-!?/ ";

/** Default confidence threshold below which OCR plies require manual review. */
export const DEFAULT_REVIEW_CONFIDENCE_THRESHOLD = 0.75;

/** IndexedDB cache namespace used when staging local `langData` bytes. */
export const LOCAL_LANG_CACHE_PATH = "chesslab-ocr";

const DEFAULT_LANG_CODE = "eng";
const DEFAULT_MIN_HEIGHT = 240;
const DEFAULT_MAX_OUTPUT_PIXELS = 16_000_000;
const MAX_UPSCALE_FACTOR = 4;
const MAX_CANDIDATES_PER_PLY = 12;
const DEFAULT_TEXT_CONFIDENCE = 0.85;
const IDB_DB_NAME = "keyval-store";
const IDB_STORE_NAME = "keyval";

const URI_SCHEME_RE = /^[a-z][a-z0-9+.-]*:/i;
const LANG_CODE_RE = /^[a-z]{2,8}(?:_[a-z0-9]{1,8})?$/i;
const MOVE_NUMBER_ONLY_RE = /^(\d{1,3})(\.{1,3})$/;
const BARE_MOVE_NUMBER_RE = /^\d{1,3}$/;
const JOINED_MOVE_NUMBER_RE = /^(\d{1,3})(\.{1,3})(.+)$/;
const CASTLING_DASH_RE =
  /^([0OoQ])([-–—])([0OoQ])(?:([-–—])([0OoQ]))?([+#])?([!?]{1,2})?$/;
const CASTLING_COMPACT_RE = /^([0Oo]{2,3})([+#])?([!?]{1,2})?$/;
const RESULT_TOKENS = new Set<string>(["1-0", "0-1", "1/2-1/2", "*"]);
const CLEAN_SAN_RE =
  /^(?:[KQRBN][a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?|[a-h](?:x[a-h][1-8]|[1-8])(?:=[QRBN])?|O-O(?:-O)?)[+#]?$/;
const NORMALIZED_SAN_CANDIDATE_RE =
  /^(?:[KQRBN][a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?|[a-h](?:x[a-h][1-8]|[1-8])(?:=[QRBN])?|[KQRBN][a-h]?[1-8]?[a-h][1-8]|O-O(?:-O)?)[+#]?$/;
const PIECE_SUFFIX_RE = /^[a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?[+#]?$/;
const PAWN_SUFFIX_RE = /^(?:[a-h][1-8]|[a-h]x[a-h][1-8])(?:=[QRBN])?[+#]?$/;
const PLACEHOLDER_GLYPHS_RE = /[?\u25A0-\u25FF\u2B1A\uFFFD]/g;
const TRAILING_NAGS_RE = /([!?]{1,2})$/;
const MOVE_LIKE_CHARS_RE = /^[KQRBNPOkqrbnpo0-9a-hxX+#=.\-–—!?|/\\lISsm]+$/;

const UNICODE_FIGURINES: Readonly<Record<string, string>> = {
  "\u2654": "K",
  "\u2655": "Q",
  "\u2656": "R",
  "\u2657": "B",
  "\u2658": "N",
  "\u2659": "",
  "\u265A": "K",
  "\u265B": "Q",
  "\u265C": "R",
  "\u265D": "B",
  "\u265E": "N",
  "\u265F": "",
};

const FIGURINE_PIECE_LETTERS: readonly string[] = ["N", "B", "R", "Q", "K"];

const DISABLE_DICTIONARY_CONFIG: OcrInitConfig = {
  load_system_dawg: "0",
  load_freq_dawg: "0",
  load_unambig_dawg: "0",
  load_punc_dawg: "0",
  load_number_dawg: "0",
  load_bigram_dawg: "0",
};

class OcrValidationError extends Error {
  readonly code: OcrErrorCode;
  readonly recovery: string;

  constructor(code: OcrErrorCode, message: string, recovery: string) {
    super(message);
    this.name = "OcrValidationError";
    this.code = code;
    this.recovery = recovery;
  }
}

function makeError(
  code: OcrErrorCode,
  message: string,
  detail: string | null,
  recovery: string,
): OcrError {
  return { code, message, detail, recovery };
}

function clamp01(value: number): number {
  if (!Number.isFinite(value)) {
    return 0;
  }
  if (value < 0) {
    return 0;
  }
  if (value > 1) {
    return 1;
  }
  return value;
}

function roundConfidence(value: number): number {
  return Math.round(clamp01(value) * 1000) / 1000;
}

function hasGzipMagic(bytes: Uint8Array): boolean {
  return bytes.length >= 2 && bytes[0] === 0x1f && bytes[1] === 0x8b;
}

function toUint8Array(data: Uint8Array | ArrayBuffer): Uint8Array {
  if (data instanceof Uint8Array) {
    return data;
  }
  return new Uint8Array(data);
}

/**
 * Validates that an OCR asset path is strictly app-local and cannot trigger
 * any remote fetch, protocol-relative lookup, or path traversal.
 */
export function assertOfflinePath(
  rawPath: string,
  options: { label: string; requireJsExtension?: boolean },
): string {
  const { label, requireJsExtension = false } = options;
  if (typeof rawPath !== "string") {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} must be a local path string.`,
      "Use the bundled local paths under /ocr/.",
    );
  }

  const trimmed = rawPath.trim();
  if (trimmed.length === 0) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} cannot be empty in offline OCR mode.`,
      "Supply a bundled local path under /ocr/.",
    );
  }

  if (
    trimmed.includes("\0") ||
    trimmed.includes("\\") ||
    trimmed.includes("?") ||
    trimmed.includes("#")
  ) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} contains disallowed path characters.`,
      "Provide a clean root-relative local asset path without query or fragment syntax.",
    );
  }

  if (URI_SCHEME_RE.test(trimmed) || trimmed.startsWith("//")) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} must not use a remote URL or external URI scheme in offline OCR mode.`,
      "Use bundled local assets under /ocr/ and local traineddata bytes from Rust IPC.",
    );
  }

  if (!trimmed.startsWith("/")) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} must be a root-relative local asset path starting with '/'.`,
      "Use a path such as /ocr/worker.min.js or /ocr/tesseract-core-lstm.js.",
    );
  }

  const segments = trimmed.split("/");
  if (segments.some((seg) => seg === "." || seg === "..")) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} must not contain relative path traversal segments.`,
      "Use a normalized root-relative path under /ocr/.",
    );
  }

  if (requireJsExtension && !trimmed.endsWith(".js")) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `${label} must point to an explicit .js loader file, not a directory.`,
      "Pass /ocr/tesseract-core-lstm.js (or another staged *-lstm.js file).",
    );
  }

  return trimmed.length > 1 ? trimmed.replace(/\/+$/, "") : trimmed;
}

/**
 * Validates and builds the strictly offline Tesseract worker configuration.
 *
 * Throws `OcrValidationError` if any remote URL, directory `corePath`,
 * `workerBlobURL: true`, `gzip: true`, or missing local language source is passed.
 */
export function buildOfflineWorkerConfig(
  options: OcrOptions = {},
): OcrOfflineConfig {
  const runtimeOptions: { workerBlobURL?: boolean; gzip?: boolean } = options;

  if (runtimeOptions.workerBlobURL === true) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      "workerBlobURL must be false for offline CSP compliance.",
      "Remove workerBlobURL: true so the worker loads directly from /ocr/worker.min.js.",
    );
  }

  if (runtimeOptions.gzip === true) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      "gzip must be false because bundled traineddata is uncompressed.",
      "Pass uncompressed eng.traineddata bytes or a local directory with gzip: false.",
    );
  }

  const langCode = (options.langCode ?? DEFAULT_LANG_CODE).trim();
  if (!LANG_CODE_RE.test(langCode)) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      `Invalid OCR language code: ${langCode}.`,
      "Use a simple language code such as 'eng'.",
    );
  }

  const workerPath = assertOfflinePath(
    options.workerPath ?? DEFAULT_OCR_WORKER_PATH,
    { label: "workerPath", requireJsExtension: true },
  );

  const selectedCorePath =
    options.corePath ??
    (options.coreVariant
      ? OCR_CORE_PATHS[options.coreVariant]
      : DEFAULT_OCR_CORE_PATH);
  const corePath = assertOfflinePath(selectedCorePath, {
    label: "corePath",
    requireJsExtension: true,
  });

  const validatedLangPath =
    options.langPath !== undefined
      ? assertOfflinePath(options.langPath, { label: "langPath" })
      : undefined;

  const hasLangData = options.langData !== undefined;
  if (hasLangData) {
    const bytes = toUint8Array(options.langData as Uint8Array | ArrayBuffer);
    if (bytes.byteLength === 0) {
      throw new OcrValidationError(
        "OCR_INVALID_CONFIG",
        "Supplied local traineddata buffer is empty.",
        "Ensure src-tauri/resources/ocr/eng.traineddata is readable before running OCR.",
      );
    }
    if (hasGzipMagic(bytes)) {
      throw new OcrValidationError(
        "OCR_INVALID_CONFIG",
        "Supplied traineddata buffer appears gzip-compressed, but gzip is disabled.",
        "Supply the uncompressed tessdata_fast eng.traineddata file.",
      );
    }
    return {
      workerPath,
      corePath,
      workerBlobURL: false,
      gzip: false,
      cacheMethod: "readOnly",
      cachePath: LOCAL_LANG_CACHE_PATH,
      // Safe app-local path only; never fetched once IndexedDB cache hits.
      langPath: validatedLangPath ?? "/ocr",
      langCode,
    };
  }

  if (validatedLangPath === undefined) {
    throw new OcrValidationError(
      "OCR_INVALID_CONFIG",
      "No local language data supplied for offline OCR.",
      "Provide langData (bytes read via Rust IPC) or a local root-relative langPath.",
    );
  }

  return {
    workerPath,
    corePath,
    workerBlobURL: false,
    gzip: false,
    cacheMethod: "none",
    langPath: validatedLangPath,
    langCode,
  };
}

function validateRegion(
  region: OcrRegion,
  imageWidth?: number,
  imageHeight?: number,
): OcrRegion {
  if (
    !Number.isFinite(region.x) ||
    !Number.isFinite(region.y) ||
    !Number.isFinite(region.width) ||
    !Number.isFinite(region.height)
  ) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "OCR crop region coordinates must be finite numbers.",
      "Redraw the move-list crop region and try again.",
    );
  }

  const x = Math.floor(region.x);
  const y = Math.floor(region.y);
  const width = Math.floor(region.width);
  const height = Math.floor(region.height);

  if (x < 0 || y < 0 || width <= 0 || height <= 0) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "OCR crop region must have non-negative origin and positive dimensions.",
      "Select a valid move-list rectangle inside the screenshot.",
    );
  }

  if (
    (imageWidth !== undefined && x + width > imageWidth) ||
    (imageHeight !== undefined && y + height > imageHeight)
  ) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "OCR crop region extends outside the source image bounds.",
      "Adjust the move-list selection so it fits inside the screenshot.",
    );
  }

  return {
    x,
    y,
    width,
    height,
    ...(region.source !== undefined ? { source: region.source } : {}),
  };
}

function validatePixelImageData(imageData: PixelImageData): void {
  if (
    !Number.isInteger(imageData.width) ||
    !Number.isInteger(imageData.height) ||
    imageData.width <= 0 ||
    imageData.height <= 0
  ) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "Image dimensions must be positive integers.",
      "Try loading a valid PNG, JPEG, or WebP screenshot.",
    );
  }
  const expectedLength = imageData.width * imageData.height * 4;
  if (imageData.data.length !== expectedLength) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      `Invalid RGBA buffer length (${imageData.data.length}, expected ${expectedLength}).`,
      "Reload the screenshot and try again.",
    );
  }
}

/**
 * Crops an RGBA pixel buffer to the specified rectangle without mutating input.
 */
export function cropImageData(
  imageData: PixelImageData,
  region: OcrRegion,
): PixelImageData {
  validatePixelImageData(imageData);
  const valid = validateRegion(region, imageData.width, imageData.height);
  const out = new Uint8ClampedArray(valid.width * valid.height * 4);
  for (let row = 0; row < valid.height; row += 1) {
    const srcStart = ((valid.y + row) * imageData.width + valid.x) * 4;
    const srcEnd = srcStart + valid.width * 4;
    const dstStart = row * valid.width * 4;
    out.set(imageData.data.subarray(srcStart, srcEnd), dstStart);
  }
  return { data: out, width: valid.width, height: valid.height };
}

/**
 * Bilinearly upscales an RGBA pixel buffer by an integer factor >= 1.
 */
export function upscaleImageData(
  imageData: PixelImageData,
  scale: number,
): PixelImageData {
  validatePixelImageData(imageData);
  const clampedScale = Math.max(
    1,
    Math.min(MAX_UPSCALE_FACTOR, Math.round(scale)),
  );
  if (clampedScale === 1) {
    return {
      data: new Uint8ClampedArray(imageData.data),
      width: imageData.width,
      height: imageData.height,
    };
  }

  const srcW = imageData.width;
  const srcH = imageData.height;
  const dstW = srcW * clampedScale;
  const dstH = srcH * clampedScale;
  const src = imageData.data;
  const dst = new Uint8ClampedArray(dstW * dstH * 4);

  for (let y = 0; y < dstH; y += 1) {
    const srcY = (y + 0.5) / clampedScale - 0.5;
    const y0 = Math.max(0, Math.min(srcH - 1, Math.floor(srcY)));
    const y1 = Math.max(0, Math.min(srcH - 1, y0 + 1));
    const fy = Math.max(0, Math.min(1, srcY - y0));

    for (let x = 0; x < dstW; x += 1) {
      const srcX = (x + 0.5) / clampedScale - 0.5;
      const x0 = Math.max(0, Math.min(srcW - 1, Math.floor(srcX)));
      const x1 = Math.max(0, Math.min(srcW - 1, x0 + 1));
      const fx = Math.max(0, Math.min(1, srcX - x0));

      const i00 = (y0 * srcW + x0) * 4;
      const i10 = (y0 * srcW + x1) * 4;
      const i01 = (y1 * srcW + x0) * 4;
      const i11 = (y1 * srcW + x1) * 4;
      const outIdx = (y * dstW + x) * 4;

      const w00 = (1 - fx) * (1 - fy);
      const w10 = fx * (1 - fy);
      const w01 = (1 - fx) * fy;
      const w11 = fx * fy;

      for (let c = 0; c < 4; c += 1) {
        const v00 = src[i00 + c] ?? 0;
        const v10 = src[i10 + c] ?? 0;
        const v01 = src[i01 + c] ?? 0;
        const v11 = src[i11 + c] ?? 0;
        dst[outIdx + c] = Math.round(
          v00 * w00 + v10 * w10 + v01 * w01 + v11 * w11,
        );
      }
    }
  }

  return { data: dst, width: dstW, height: dstH };
}

/**
 * Converts RGBA pixels to Rec. 601 grayscale, compositing transparency onto white.
 */
export function toGrayscale(imageData: PixelImageData): Uint8Array {
  validatePixelImageData(imageData);
  const pixelCount = imageData.width * imageData.height;
  const gray = new Uint8Array(pixelCount);
  const src = imageData.data;

  for (let i = 0; i < pixelCount; i += 1) {
    const base = i * 4;
    const r = src[base] ?? 0;
    const g = src[base + 1] ?? 0;
    const b = src[base + 2] ?? 0;
    const a = (src[base + 3] ?? 255) / 255;

    const compR = r * a + 255 * (1 - a);
    const compG = g * a + 255 * (1 - a);
    const compB = b * a + 255 * (1 - a);
    gray[i] = Math.max(
      0,
      Math.min(255, Math.round(0.299 * compR + 0.587 * compG + 0.114 * compB)),
    );
  }

  return gray;
}

/**
 * Computes Otsu's optimal global binarization threshold in [0, 255].
 *
 * Returns `128` for completely flat images where between-class variance is zero.
 */
export function computeOtsuThreshold(grayscale: Uint8Array): number {
  const total = grayscale.length;
  if (total === 0) {
    return 128;
  }

  const histogram = new Uint32Array(256);
  for (let i = 0; i < total; i += 1) {
    const value = grayscale[i] ?? 0;
    histogram[value] = (histogram[value] ?? 0) + 1;
  }

  let totalSum = 0;
  for (let bin = 0; bin < 256; bin += 1) {
    totalSum += bin * (histogram[bin] ?? 0);
  }

  let bgWeight = 0;
  let bgSum = 0;
  let maxVariance = 0;
  let bestThreshold = 128;

  for (let t = 0; t < 256; t += 1) {
    const count = histogram[t] ?? 0;
    if (count === 0) {
      continue;
    }
    bgWeight += count;
    if (bgWeight === total) {
      break;
    }

    const fgWeight = total - bgWeight;
    bgSum += t * count;
    const bgMean = bgSum / bgWeight;
    const fgMean = (totalSum - bgSum) / fgWeight;
    const diff = bgMean - fgMean;
    const betweenVariance = bgWeight * fgWeight * diff * diff;

    if (betweenVariance > maxVariance) {
      maxVariance = betweenVariance;
      bestThreshold = t;
    }
  }

  if (maxVariance === 0) {
    return 128;
  }

  return bestThreshold;
}

/**
 * Preprocesses a move-list crop for Tesseract OCR: optional crop, upscaling,
 * Rec. 601 grayscale conversion, optional dark-theme inversion, and Otsu
 * threshold binarization.
 */
export function preprocessMoveListImageData(
  imageData: PixelImageData,
  options: OcrPreprocessOptions & { region?: OcrRegion } = {},
): OcrPreprocessResult {
  validatePixelImageData(imageData);

  const originalWidth = imageData.width;
  const originalHeight = imageData.height;
  const working = options.region
    ? cropImageData(imageData, options.region)
    : imageData;

  const targetMinHeight = options.targetMinHeight ?? DEFAULT_MIN_HEIGHT;
  const maxOutputPixels = options.maxOutputPixels ?? DEFAULT_MAX_OUTPUT_PIXELS;

  const basePixels = working.width * working.height;
  if (basePixels > maxOutputPixels) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      `Move-list crop exceeds maximum allowed pixel budget (${basePixels} > ${maxOutputPixels}).`,
      "Crop tightly around the move list and try again.",
    );
  }

  let scale =
    options.scale !== undefined
      ? Math.max(1, Math.min(MAX_UPSCALE_FACTOR, Math.round(options.scale)))
      : working.height < targetMinHeight
        ? Math.min(
            MAX_UPSCALE_FACTOR,
            Math.max(1, Math.ceil(targetMinHeight / working.height)),
          )
        : 1;

  while (
    scale > 1 &&
    working.width * scale * working.height * scale > maxOutputPixels
  ) {
    scale -= 1;
  }

  const upscaled = upscaleImageData(working, scale);
  const grayscale = toGrayscale(upscaled);

  let luminanceSum = 0;
  for (let i = 0; i < grayscale.length; i += 1) {
    luminanceSum += grayscale[i] ?? 0;
  }
  const meanLuminance =
    grayscale.length > 0 ? luminanceSum / grayscale.length : 255;

  const invertMode = options.invert ?? "auto";
  const shouldInvert =
    invertMode === true || (invertMode === "auto" && meanLuminance < 128);

  if (shouldInvert) {
    for (let i = 0; i < grayscale.length; i += 1) {
      grayscale[i] = 255 - (grayscale[i] ?? 0);
    }
  }

  const threshold =
    options.manualThreshold !== undefined
      ? Math.max(0, Math.min(255, Math.round(options.manualThreshold)))
      : computeOtsuThreshold(grayscale);

  const output = new Uint8ClampedArray(grayscale.length * 4);
  for (let i = 0; i < grayscale.length; i += 1) {
    const bit = (grayscale[i] ?? 255) <= threshold ? 0 : 255;
    const base = i * 4;
    output[base] = bit;
    output[base + 1] = bit;
    output[base + 2] = bit;
    output[base + 3] = 255;
  }

  return {
    imageData: {
      data: output,
      width: upscaled.width,
      height: upscaled.height,
    },
    threshold,
    scale,
    inverted: shouldInvert,
    width: upscaled.width,
    height: upscaled.height,
    originalWidth,
    originalHeight,
  };
}

function addCandidate(
  map: Map<string, OcrTokenCandidate>,
  candidate: OcrTokenCandidate,
): void {
  const normalizedText = candidate.text.trim();
  if (normalizedText.length === 0) {
    return;
  }
  const next: OcrTokenCandidate = {
    ...candidate,
    text: normalizedText,
    confidence: roundConfidence(candidate.confidence),
  };
  const existing = map.get(normalizedText);
  if (!existing || next.confidence > existing.confidence) {
    map.set(normalizedText, next);
  }
}

function finalizeCandidates(
  map: Map<string, OcrTokenCandidate>,
): OcrTokenCandidate[] {
  return Array.from(map.values())
    .sort((a, b) => b.confidence - a.confidence)
    .slice(0, MAX_CANDIDATES_PER_PLY);
}

function mapUnicodeFigurines(raw: string): {
  text: string;
  mappedCount: number;
} {
  let mappedCount = 0;
  let result = "";
  for (const ch of raw) {
    const mapped = UNICODE_FIGURINES[ch];
    if (mapped !== undefined) {
      mappedCount += 1;
      result += mapped;
    } else {
      result += ch;
    }
  }
  return { text: result, mappedCount };
}

function stripTrailingNags(token: string): {
  core: string;
  nag: string;
} {
  if (token === "?" || token === "??" || token === "!" || token === "!?") {
    return { core: token, nag: "" };
  }
  const match = TRAILING_NAGS_RE.exec(token);
  if (!match || match.index <= 0) {
    return { core: token, nag: "" };
  }
  return {
    core: token.slice(0, match.index),
    nag: match[1] ?? "",
  };
}

function buildTokenSlot(
  rawToken: string,
  moveNumber: number | null,
  color: OcrColor | null,
  fragmentPlyIndex: number,
  baseConfidence: number,
  reviewThreshold: number,
): OcrPlyLine | null {
  const notes: string[] = [];
  const candidateMap = new Map<string, OcrTokenCandidate>();
  let needsReview = false;
  let hasFigurinePlaceholder = false;

  const { core: strippedToken, nag } = stripTrailingNags(rawToken);
  if (nag.length > 0) {
    notes.push(`Stripped trailing annotation '${nag}'.`);
  }

  const { text: figurineMapped, mappedCount } =
    mapUnicodeFigurines(strippedToken);
  if (mappedCount > 0) {
    needsReview = true;
    notes.push("Unicode chess figurine mapped to ASCII piece letter.");
  }

  const token = figurineMapped.replace(/^[.,;:()[\]{}]+|[.,;:()[\]{}]+$/g, "");
  if (token.length === 0) {
    return null;
  }

  // Standalone unreadable / figurine placeholder token (never invent a move).
  if (/^[?\u25A0-\u25FF\u2B1A\uFFFD]+$/.test(token)) {
    hasFigurinePlaceholder = true;
    needsReview = true;
    notes.push("Unrecognized figurine or symbol; manual entry required.");
    addCandidate(candidateMap, {
      text: "?",
      confidence: Math.min(0.05, baseConfidence),
      source: "figurine",
      reason: "Unrecognized figurine/move placeholder.",
      needsPieceResolution: true,
    });
    const candidates = finalizeCandidates(candidateMap);
    return {
      moveNumber,
      color,
      fragmentPlyIndex,
      rawText: rawToken,
      candidates,
      confidence: candidates[0]?.confidence ?? 0,
      needsReview,
      hasFigurinePlaceholder,
      notes,
    };
  }

  // Leading figurine placeholder before a move suffix (e.g. "?f3", "?xe5").
  const leadingPlaceholderMatch = /^[?\u25A0-\u25FF\u2B1A\uFFFD]+(.+)$/.exec(
    token,
  );
  if (leadingPlaceholderMatch) {
    const suffix = leadingPlaceholderMatch[1] ?? "";
    const normalizedSuffix = suffix
      .replace(/X/g, "x")
      .replace(/([a-h])[lI|](?=[=+#]|$)/g, "$11")
      .replace(/([a-h])[Ss](?=[=+#]|$)/g, "$15")
      .replace(/([a-h])B(?=[+#]|$)/g, "$18");

    if (
      CASTLING_DASH_RE.test(normalizedSuffix) ||
      CASTLING_COMPACT_RE.test(normalizedSuffix)
    ) {
      const castlingSlot = buildTokenSlot(
        normalizedSuffix,
        moveNumber,
        color,
        fragmentPlyIndex,
        Math.min(baseConfidence, 0.55),
        reviewThreshold,
      );
      if (castlingSlot) {
        return {
          ...castlingSlot,
          rawText: rawToken,
          hasFigurinePlaceholder: true,
          needsReview: true,
          notes: [
            "Leading figurine placeholder before castling token.",
            ...castlingSlot.notes,
          ],
        };
      }
    }

    if (PIECE_SUFFIX_RE.test(normalizedSuffix)) {
      hasFigurinePlaceholder = true;
      needsReview = true;
      notes.push(
        "Missing piece figurine placeholder; resolve via icon template or legality.",
      );
      const figurineConf = Math.min(0.45, baseConfidence * 0.55);
      for (const piece of FIGURINE_PIECE_LETTERS) {
        addCandidate(candidateMap, {
          text: `${piece}${normalizedSuffix}`,
          confidence: figurineConf,
          source: "figurine",
          reason: `Placeholder '?' expanded to piece candidate '${piece}'.`,
          needsPieceResolution: true,
        });
      }
      if (PAWN_SUFFIX_RE.test(normalizedSuffix)) {
        addCandidate(candidateMap, {
          text: normalizedSuffix,
          confidence: Math.min(0.35, figurineConf * 0.8),
          source: "figurine",
          reason: "Placeholder '?' may represent a pawn move.",
          needsPieceResolution: true,
        });
      }
      const candidates = finalizeCandidates(candidateMap);
      return {
        moveNumber,
        color,
        fragmentPlyIndex,
        rawText: rawToken,
        candidates,
        confidence: candidates[0]?.confidence ?? 0,
        needsReview,
        hasFigurinePlaceholder,
        notes,
      };
    }

    // Embedded placeholder we cannot map cleanly to a destination square.
    return null;
  }

  // Embedded/trailing placeholder glyphs inside a token cannot safely be guessed.
  if (PLACEHOLDER_GLYPHS_RE.test(token)) {
    hasFigurinePlaceholder = true;
    needsReview = true;
    notes.push("Token contains an unreadable placeholder glyph.");
    addCandidate(candidateMap, {
      text: token,
      confidence: Math.min(0.15, baseConfidence * 0.3),
      source: "figurine",
      reason: "Unresolved placeholder glyph inside token.",
      needsPieceResolution: true,
    });
    const candidates = finalizeCandidates(candidateMap);
    return {
      moveNumber,
      color,
      fragmentPlyIndex,
      rawText: rawToken,
      candidates,
      confidence: candidates[0]?.confidence ?? 0,
      needsReview,
      hasFigurinePlaceholder,
      notes,
    };
  }

  // Castling patterns (exact and 0/O/o/Q/dash OCR confusions).
  const castlingDash = CASTLING_DASH_RE.exec(token);
  if (castlingDash) {
    const isLong = castlingDash[5] !== undefined;
    const checkSuffix = castlingDash[6] ?? "";
    const canonical = `${isLong ? "O-O-O" : "O-O"}${checkSuffix}`;
    const isExact =
      token === canonical && mappedCount === 0 && nag.length === 0;
    const source: OcrTokenSource = isExact ? "exact" : "castling";
    const conf = isExact ? baseConfidence : Math.min(baseConfidence, 0.72);
    if (!isExact) {
      needsReview = true;
      notes.push(`Castling OCR token '${token}' normalized to '${canonical}'.`);
    }
    addCandidate(candidateMap, {
      text: canonical,
      confidence: conf,
      source,
      ...(isExact
        ? {}
        : {
            reason:
              "Normalized 0/O/o/Q or dash characters in castling notation.",
          }),
    });
    const candidates = finalizeCandidates(candidateMap);
    return {
      moveNumber,
      color,
      fragmentPlyIndex,
      rawText: rawToken,
      candidates,
      confidence: candidates[0]?.confidence ?? 0,
      needsReview:
        needsReview || (candidates[0]?.confidence ?? 0) < reviewThreshold,
      hasFigurinePlaceholder,
      notes,
    };
  }

  const castlingCompact = CASTLING_COMPACT_RE.exec(token);
  if (castlingCompact) {
    const chars = castlingCompact[1] ?? "";
    const checkSuffix = castlingCompact[2] ?? "";
    const canonical = `${chars.length === 3 ? "O-O-O" : "O-O"}${checkSuffix}`;
    needsReview = true;
    notes.push(`Castling token '${token}' appears to be missing hyphen(s).`);
    addCandidate(candidateMap, {
      text: canonical,
      confidence: Math.min(baseConfidence, 0.6),
      source: "castling",
      reason: "Inserted missing hyphen(s) and normalized 0/O for castling.",
    });
    const candidates = finalizeCandidates(candidateMap);
    return {
      moveNumber,
      color,
      fragmentPlyIndex,
      rawText: rawToken,
      candidates,
      confidence: candidates[0]?.confidence ?? 0,
      needsReview,
      hasFigurinePlaceholder,
      notes,
    };
  }

  if (!MOVE_LIKE_CHARS_RE.test(token)) {
    return null;
  }

  const isExactCleanSan = CLEAN_SAN_RE.test(token) && mappedCount === 0;
  if (isExactCleanSan) {
    addCandidate(candidateMap, {
      text: token,
      confidence: baseConfidence,
      source: "exact",
    });
  } else {
    const normalizedToken = token.replace(/X/g, "x");
    const isNormalizedClean = CLEAN_SAN_RE.test(normalizedToken);
    addCandidate(candidateMap, {
      text: normalizedToken,
      confidence: isNormalizedClean
        ? Math.min(baseConfidence, 0.72)
        : Math.min(baseConfidence * 0.6, 0.48),
      source: mappedCount > 0 ? "figurine" : "normalized",
      reason:
        normalizedToken !== token
          ? "Normalized uppercase capture 'X' to 'x'."
          : undefined,
    });
    if (!isNormalizedClean || normalizedToken !== token) {
      needsReview = true;
    }
  }

  // Generate bounded, deterministic OCR confusion alternatives without inventing squares.
  const confusionVariants: Array<{
    text: string;
    factor: number;
    cap: number;
    reason: string;
    forceReview: boolean;
  }> = [];

  const pushVariant = (
    text: string,
    factor: number,
    cap: number,
    reason: string,
    forceReview = true,
  ) => {
    if (text !== token && text.length > 0) {
      confusionVariants.push({ text, factor, cap, reason, forceReview });
    }
  };

  // Capture X -> x.
  if (token.includes("X")) {
    pushVariant(
      token.replace(/X/g, "x"),
      0.88,
      0.72,
      "Capture glyph 'X' normalized to 'x'.",
    );
  }

  // 1 / l / I / | confusion.
  if (/[lI|]/.test(token)) {
    pushVariant(
      token.replace(/[lI|]/g, "1"),
      0.82,
      0.68,
      "Ambiguous glyph 'l'/'I'/'|' replaced with rank digit '1'.",
      true,
    );
  }
  if (token.includes("1")) {
    pushVariant(
      token.replace(/1/g, "l"),
      0.45,
      0.4,
      "Digit '1' may be OCR-confused with 'l'.",
      false,
    );
  }

  // 5 / S / s confusion.
  if (/[Ss]/.test(token)) {
    pushVariant(
      token.replace(/[Ss]/g, "5"),
      0.82,
      0.68,
      "Ambiguous glyph 'S'/'s' replaced with rank digit '5'.",
      true,
    );
  }
  if (token.includes("5")) {
    pushVariant(
      token.replace(/5/g, "S"),
      0.42,
      0.38,
      "Digit '5' may be OCR-confused with 'S'.",
      false,
    );
  }

  // rn <-> m ligature confusion.
  if (token.includes("rn")) {
    pushVariant(
      token.replace(/rn/g, "m"),
      0.55,
      0.45,
      "OCR sequence 'rn' may correspond to 'm'.",
    );
  }
  if (token.includes("m")) {
    pushVariant(
      token.replace(/m/g, "rn"),
      0.55,
      0.45,
      "OCR glyph 'm' may correspond to 'rn'.",
    );
  }

  // B / 8 confusion (leading '8' -> 'B', rank-position 'B' -> '8', preserving '=B' promotions).
  if (token.startsWith("8")) {
    pushVariant(
      `B${token.slice(1)}`,
      0.82,
      0.68,
      "Leading digit '8' replaced with Bishop 'B'.",
    );
  }
  const rankBReplaced = token.replace(/([a-h])B(?=[+#]|$)/g, "$18");
  if (rankBReplaced !== token) {
    pushVariant(
      rankBReplaced,
      0.8,
      0.66,
      "Rank-position 'B' replaced with digit '8'.",
    );
  }

  // K / R leading piece confusion (secondary fallback only; keeps clean K/R review state honest).
  if (token.startsWith("K")) {
    pushVariant(
      `R${token.slice(1)}`,
      0.6,
      0.52,
      "Leading 'K' may be OCR-confused with 'R'.",
      false,
    );
  } else if (token.startsWith("R")) {
    pushVariant(
      `K${token.slice(1)}`,
      0.6,
      0.52,
      "Leading 'R' may be OCR-confused with 'K'.",
      false,
    );
  }

  // Lowercase piece letter before destination square (e.g. "nf3" -> "Nf3", "bc4" -> "Bc4").
  const lowerPieceMatch = /^([kqrbn])([a-h][1-8]|x[a-h][1-8])/.exec(token);
  if (lowerPieceMatch) {
    const pieceLetter = lowerPieceMatch[1] ?? "";
    const rest = token.slice(1);
    const isPawnCapture = pieceLetter === "b" && rest.startsWith("x");
    if (!isPawnCapture) {
      pushVariant(
        `${pieceLetter.toUpperCase()}${rest}`,
        0.78,
        0.65,
        `Lowercase '${pieceLetter}' may be piece '${pieceLetter.toUpperCase()}'.`,
      );
    }
  }

  // Also apply combined single-pass repair for tokens with multiple simultaneous confusions (e.g. "8fl" -> "Bf1", "NS" -> "N5").
  const combinedRepair = token
    .replace(/X/g, "x")
    .replace(/^8(?=[a-hx])/, "B")
    .replace(/^([kqrbn])(?=[a-h][1-8]|(?<!b)x[a-h][1-8])/, (_, p: string) =>
      p.toUpperCase(),
    )
    .replace(/([a-h])[lI|](?=[=+#]|$)/g, "$11")
    .replace(/([a-h])[Ss](?=[=+#]|$)/g, "$15")
    .replace(/([a-h])B(?=[+#]|$)/g, "$18");
  if (combinedRepair !== token) {
    pushVariant(
      combinedRepair,
      0.79,
      0.66,
      "Combined chess-SAN OCR confusion normalization.",
    );
  }

  let hasPlausibleMoveShape =
    isExactCleanSan ||
    NORMALIZED_SAN_CANDIDATE_RE.test(token.replace(/X/g, "x"));

  for (const variant of confusionVariants) {
    const looksClean = CLEAN_SAN_RE.test(variant.text);
    const looksMoveLike =
      looksClean || NORMALIZED_SAN_CANDIDATE_RE.test(variant.text);
    if (looksMoveLike) {
      hasPlausibleMoveShape = true;
    }
    addCandidate(candidateMap, {
      text: variant.text,
      confidence: Math.min(baseConfidence * variant.factor, variant.cap),
      source: "confusion",
      reason: variant.reason,
    });
    if (variant.forceReview) {
      needsReview = true;
      notes.push(variant.reason);
    }
  }

  // Reject random junk tokens that neither resemble SAN nor trigger a real ligature/confusion rule.
  const hasExplicitConfusionRule = token.includes("rn") || token.includes("m");
  if (!hasPlausibleMoveShape && !hasExplicitConfusionRule) {
    return null;
  }

  const candidates = finalizeCandidates(candidateMap);
  const topConfidence = candidates[0]?.confidence ?? 0;
  if (topConfidence < reviewThreshold) {
    needsReview = true;
  }

  return {
    moveNumber,
    color,
    fragmentPlyIndex,
    rawText: rawToken,
    candidates,
    confidence: topConfidence,
    needsReview,
    hasFigurinePlaceholder,
    notes: Array.from(new Set(notes)),
  };
}

/**
 * Extracts normalized word-level confidences (in [0, 1]) from a Tesseract page.
 */
export function extractWordConfidences(page: OcrRecognizePage): number[] {
  const confidences: number[] = [];
  if (!page.blocks) {
    return confidences;
  }
  for (const block of page.blocks) {
    for (const paragraph of block.paragraphs) {
      for (const line of paragraph.lines) {
        for (const word of line.words) {
          if (word.text.trim().length > 0) {
            confidences.push(clamp01(word.confidence / 100));
          }
        }
      }
    }
  }
  return confidences;
}

/**
 * Parses raw OCR move-list text into ordered `OcrPlyLine[]` candidates suitable
 * for Rust legal-move beam search.
 *
 * Never invents missing moves: unreadable symbols become placeholder slots or
 * `unparsedTokens`, and any repaired, ambiguous, or low-confidence token sets
 * `needsReview: true`.
 */
export function parseOcrMoveListText(
  rawText: string,
  options: ParseOcrMoveListOptions = {},
): OcrMoveListResult {
  const reviewThreshold = clamp01(
    options.reviewConfidenceThreshold ?? DEFAULT_REVIEW_CONFIDENCE_THRESHOLD,
  );
  const meanConfidence =
    options.meanConfidence !== undefined && options.meanConfidence !== null
      ? roundConfidence(options.meanConfidence)
      : null;

  const rawTokens = rawText
    .split(/\s+/)
    .map((tok) => tok.trim())
    .filter((tok) => tok.length > 0);

  const plies: OcrPlyLine[] = [];
  const unparsedTokens: string[] = [];
  let resultToken: OcrResultToken | null = null;

  let currentMoveNumber: number | null = null;
  let nextColor: OcrColor | null = null;

  for (let i = 0; i < rawTokens.length; i += 1) {
    const rawTok = rawTokens[i] ?? "";
    const tokenConfRaw = options.tokenConfidences?.[i];
    const baseConfidence =
      tokenConfRaw !== undefined && tokenConfRaw !== null
        ? clamp01(tokenConfRaw)
        : (meanConfidence ?? DEFAULT_TEXT_CONFIDENCE);

    if (RESULT_TOKENS.has(rawTok)) {
      resultToken = rawTok as OcrResultToken;
      continue;
    }

    const moveNumOnly = MOVE_NUMBER_ONLY_RE.exec(rawTok);
    if (moveNumOnly) {
      const parsedNum = Number.parseInt(moveNumOnly[1] ?? "", 10);
      const dots = moveNumOnly[2] ?? ".";
      if (parsedNum >= 1 && parsedNum <= 500) {
        currentMoveNumber = parsedNum;
        nextColor = dots.length >= 2 ? "black" : "white";
        continue;
      }
    }

    if (BARE_MOVE_NUMBER_RE.test(rawTok)) {
      const parsedNum = Number.parseInt(rawTok, 10);
      if (parsedNum >= 1 && parsedNum <= 500) {
        currentMoveNumber = parsedNum;
        nextColor = "white";
        continue;
      }
    }

    let moveToken = rawTok;
    let joinedNote: string | null = null;
    const joined = JOINED_MOVE_NUMBER_RE.exec(rawTok);
    if (joined) {
      const parsedNum = Number.parseInt(joined[1] ?? "", 10);
      const dots = joined[2] ?? ".";
      const remainder = joined[3] ?? "";
      if (parsedNum >= 1 && parsedNum <= 500 && remainder.length > 0) {
        currentMoveNumber = parsedNum;
        nextColor = dots.length >= 2 ? "black" : "white";
        moveToken = remainder;
        if (dots.length === 2) {
          joinedNote = "Irregular double-dot move separator.";
        }
      }
    }

    const ply = buildTokenSlot(
      moveToken,
      currentMoveNumber,
      nextColor,
      plies.length,
      baseConfidence,
      reviewThreshold,
    );

    if (!ply) {
      unparsedTokens.push(rawTok);
      continue;
    }

    if (joinedNote) {
      ply.notes.push(joinedNote);
      ply.needsReview = true;
    }

    plies.push(ply);

    if (nextColor === "white") {
      nextColor = "black";
    } else if (nextColor === "black") {
      nextColor = "white";
      if (currentMoveNumber !== null) {
        currentMoveNumber += 1;
      }
    }
  }

  const hasFigurinePlaceholders = plies.some((p) => p.hasFigurinePlaceholder);
  const needsReview =
    unparsedTokens.length > 0 ||
    plies.some((p) => p.needsReview) ||
    (meanConfidence !== null && meanConfidence < reviewThreshold);

  return {
    rawText,
    meanConfidence,
    plies,
    resultToken,
    region: options.region ?? null,
    needsReview,
    hasFigurinePlaceholders,
    unparsedTokens,
    offline: options.offline ?? false,
    durationMs: options.durationMs ?? null,
  };
}

function mapTesseractStage(status: string): OcrProgressStage {
  const lower = status.toLowerCase();
  if (lower.includes("core")) {
    return "loading-core";
  }
  if (lower.includes("language") || lower.includes("traineddata")) {
    return "loading-language";
  }
  if (lower.includes("recognizing")) {
    return "recognizing";
  }
  return "initializing";
}

function emitProgress(
  onProgress: OcrOptions["onProgress"],
  progress: OcrProgress,
): void {
  if (onProgress) {
    onProgress({
      ...progress,
      progress: roundConfidence(progress.progress),
    });
  }
}

/**
 * Stages uncompressed traineddata bytes in the IndexedDB store read by
 * `tesseract.js@7.0.0`'s browser cache adapter (`keyval-store` / `keyval`).
 *
 * This works around an upstream bug in `tesseract.js@7.0.0`
 * (`worker-script/index.js:238` / `worker.min.js`) where `initialize()` maps
 * `Lang` objects via `l.data` instead of `l.code`, preventing direct
 * `{ code, data }` initialization.
 */
async function stageTrainedDataInIndexedDb(
  cacheKey: string,
  data: Uint8Array,
): Promise<void> {
  if (typeof globalThis.indexedDB === "undefined") {
    throw new OcrValidationError(
      "OCR_FAILED",
      "IndexedDB is unavailable to stage local traineddata bytes.",
      "Use a local root-relative langPath or run inside the CHESSLAB desktop webview.",
    );
  }

  await new Promise<void>((resolve, reject) => {
    const openReq = globalThis.indexedDB.open(IDB_DB_NAME);
    openReq.onupgradeneeded = () => {
      const db = openReq.result;
      if (!db.objectStoreNames.contains(IDB_STORE_NAME)) {
        db.createObjectStore(IDB_STORE_NAME);
      }
    };
    openReq.onerror = () => {
      reject(openReq.error ?? new Error("Failed to open IndexedDB cache."));
    };
    openReq.onsuccess = () => {
      const db = openReq.result;
      try {
        const tx = db.transaction(IDB_STORE_NAME, "readwrite");
        tx.objectStore(IDB_STORE_NAME).put(data, cacheKey);
        tx.oncomplete = () => {
          db.close();
          resolve();
        };
        tx.onerror = () => {
          db.close();
          reject(
            tx.error ?? new Error("Failed to write local traineddata cache."),
          );
        };
        tx.onabort = () => {
          db.close();
          reject(tx.error ?? new Error("IndexedDB write aborted."));
        };
      } catch (err) {
        db.close();
        reject(err);
      }
    };
  });
}

function imageDataToCanvas(imageData: PixelImageData): HTMLCanvasElement {
  if (typeof document === "undefined") {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "Canvas encoding is unavailable in this environment.",
      "Pass a Blob, File, Uint8Array, or ArrayBuffer, or run in the desktop webview.",
    );
  }

  const canvas = document.createElement("canvas");
  canvas.width = imageData.width;
  canvas.height = imageData.height;
  const ctx = canvas.getContext("2d");
  if (!ctx) {
    throw new OcrValidationError(
      "IMAGE_UNREADABLE",
      "2D canvas context is unavailable to encode preprocessed OCR pixels.",
      "Pass a PNG/JPEG Blob or retry in the desktop webview.",
    );
  }

  const target = ctx.createImageData(imageData.width, imageData.height);
  target.data.set(imageData.data);
  ctx.putImageData(target, 0, 0);
  return canvas;
}

function isPixelImageData(input: OcrImageInput): input is PixelImageData {
  return (
    typeof input === "object" &&
    input !== null &&
    "data" in input &&
    input.data instanceof Uint8ClampedArray &&
    "width" in input &&
    typeof input.width === "number" &&
    "height" in input &&
    typeof input.height === "number"
  );
}

function prepareOcrImage(
  input: OcrImageInput,
  options: OcrOptions,
): {
  recognizeTarget: unknown;
  rectangle?: OcrRecognizeOptions["rectangle"];
  validatedRegion: OcrRegion | null;
} {
  if (isPixelImageData(input)) {
    const validatedRegion = options.region
      ? validateRegion(options.region, input.width, input.height)
      : null;
    const processed = preprocessMoveListImageData(input, {
      ...options.preprocess,
      ...(validatedRegion ? { region: validatedRegion } : {}),
    });
    const canvas = imageDataToCanvas(processed.imageData);
    return {
      recognizeTarget: canvas,
      validatedRegion,
    };
  }

  const validatedRegion = options.region
    ? validateRegion(options.region)
    : null;
  const rectangle = validatedRegion
    ? {
        left: validatedRegion.x,
        top: validatedRegion.y,
        width: validatedRegion.width,
        height: validatedRegion.height,
      }
    : undefined;

  if (
    typeof HTMLCanvasElement !== "undefined" &&
    input instanceof HTMLCanvasElement
  ) {
    const ctx = input.getContext("2d");
    if (ctx) {
      const rx = validatedRegion?.x ?? 0;
      const ry = validatedRegion?.y ?? 0;
      const rw = validatedRegion?.width ?? input.width;
      const rh = validatedRegion?.height ?? input.height;
      const checked = validateRegion(
        { x: rx, y: ry, width: rw, height: rh },
        input.width,
        input.height,
      );
      const raw = ctx.getImageData(
        checked.x,
        checked.y,
        checked.width,
        checked.height,
      );
      const processed = preprocessMoveListImageData(
        { data: raw.data, width: raw.width, height: raw.height },
        options.preprocess,
      );
      return {
        recognizeTarget: imageDataToCanvas(processed.imageData),
        validatedRegion,
      };
    }
  }

  if (input instanceof ArrayBuffer) {
    return {
      recognizeTarget: new Uint8Array(input),
      rectangle,
      validatedRegion,
    };
  }

  return {
    recognizeTarget: input,
    rectangle,
    validatedRegion,
  };
}

function makeCancelledResult(
  onProgress: OcrOptions["onProgress"],
): OcrRunResult {
  emitProgress(onProgress, {
    stage: "cancelled",
    progress: 0,
    status: "OCR cancelled.",
  });
  return {
    ok: false,
    error: makeError(
      "OCR_CANCELLED",
      "Move-list OCR was cancelled.",
      null,
      "Restart OCR or enter the moves manually.",
    ),
  };
}

function normalizeRuntimeError(err: unknown): OcrError {
  if (err instanceof OcrValidationError) {
    return makeError(err.code, err.message, null, err.recovery);
  }
  const detail = err instanceof Error ? err.message : String(err);
  return makeError(
    "OCR_FAILED",
    "Offline move-list OCR failed.",
    detail.length > 0 ? detail : null,
    "Check that local OCR assets exist under /ocr/ and try manual correction if needed.",
  );
}

/**
 * Runs strictly offline Tesseract OCR over a move-list image and returns
 * structured candidate plies for Rust legal-move beam search.
 *
 * Guarantees:
 * - Zero remote/CDN URLs (`workerPath`, `corePath`, `langPath` validated).
 * - Explicit `.js` `corePath`, `workerBlobURL: false`, `gzip: false`.
 * - Dictionary DAWGs disabled so SAN tokens are not autocorrected into prose.
 * - Clean cancellation via `AbortSignal` terminating the worker immediately.
 */
export async function runMoveListOcr(
  input: OcrImageInput,
  options: OcrOptions = {},
): Promise<OcrRunResult> {
  const startTime = Date.now();
  const { signal, onProgress } = options;

  if (signal?.aborted) {
    return makeCancelledResult(onProgress);
  }

  let config: OcrOfflineConfig;
  try {
    config = buildOfflineWorkerConfig(options);
  } catch (err) {
    const ocrError = normalizeRuntimeError(err);
    emitProgress(onProgress, {
      stage: "error",
      progress: 0,
      status: ocrError.message,
    });
    return { ok: false, error: ocrError };
  }

  emitProgress(onProgress, {
    stage: "preprocessing",
    progress: 0.05,
    status: "Preparing move-list image for offline OCR.",
  });

  let prepared: ReturnType<typeof prepareOcrImage>;
  try {
    prepared = prepareOcrImage(input, options);
  } catch (err) {
    const ocrError = normalizeRuntimeError(err);
    emitProgress(onProgress, {
      stage: "error",
      progress: 0,
      status: ocrError.message,
    });
    return { ok: false, error: ocrError };
  }

  if (options.langData !== undefined) {
    const bytes = toUint8Array(options.langData);
    const cacheKey = `${config.cachePath ?? LOCAL_LANG_CACHE_PATH}/${config.langCode}.traineddata`;
    const stageFn = options.stageLangDataImpl ?? stageTrainedDataInIndexedDb;
    try {
      await stageFn(cacheKey, bytes);
    } catch (err) {
      const ocrError = normalizeRuntimeError(err);
      emitProgress(onProgress, {
        stage: "error",
        progress: 0,
        status: ocrError.message,
      });
      return { ok: false, error: ocrError };
    }
  }

  if (signal?.aborted) {
    return makeCancelledResult(onProgress);
  }

  const createWorkerFn: CreateWorkerFn =
    options.createWorkerImpl ??
    ((langs, oem, workerOpts, initConfig) =>
      createWorker(
        langs,
        oem as OEM,
        workerOpts,
        initConfig,
      ) as unknown as Promise<OcrWorkerLike>);

  let worker: OcrWorkerLike | null = null;
  let workerTerminated = false;
  let workerFailure: unknown = null;
  let cancelled = false;
  let rejectAbort: ((reason: Error) => void) | null = null;

  const terminateSafely = async (): Promise<void> => {
    if (worker && !workerTerminated) {
      workerTerminated = true;
      try {
        await worker.terminate();
      } catch {
        // Best-effort cleanup during termination.
      }
    }
  };

  const abortPromise = new Promise<never>((_, reject) => {
    rejectAbort = reject;
  });
  // Avoid unhandled rejection if OCR completes normally.
  abortPromise.catch(() => {});

  const handleAbort = () => {
    cancelled = true;
    void terminateSafely();
    if (rejectAbort) {
      rejectAbort(new Error("OCR_CANCELLED"));
    }
  };

  signal?.addEventListener("abort", handleAbort, { once: true });

  const workerOptions: OcrCreateWorkerOptions = {
    workerPath: config.workerPath,
    corePath: config.corePath,
    workerBlobURL: false,
    gzip: false,
    cacheMethod: config.cacheMethod,
    ...(config.cachePath !== undefined ? { cachePath: config.cachePath } : {}),
    ...(config.langPath !== undefined ? { langPath: config.langPath } : {}),
    logger: (message: OcrLoggerMessage) => {
      if (!cancelled) {
        emitProgress(onProgress, {
          stage: mapTesseractStage(message.status),
          progress: 0.1 + clamp01(message.progress) * 0.8,
          status: message.status,
        });
      }
    },
    errorHandler: (error: unknown) => {
      workerFailure = error;
    },
  };

  try {
    emitProgress(onProgress, {
      stage: "initializing",
      progress: 0.1,
      status: "Starting offline Tesseract worker.",
    });

    const workerPromise = createWorkerFn(
      config.langCode,
      OEM.LSTM_ONLY,
      workerOptions,
      DISABLE_DICTIONARY_CONFIG,
    ).then((lateWorker) => {
      if (cancelled || signal?.aborted) {
        void lateWorker.terminate().catch(() => {});
      }
      return lateWorker;
    });

    const createdWorker = await Promise.race([workerPromise, abortPromise]);
    worker = createdWorker;

    if (cancelled || signal?.aborted) {
      await terminateSafely();
      return makeCancelledResult(onProgress);
    }

    await Promise.race([
      worker.setParameters({
        tessedit_pageseg_mode: PSM.SINGLE_BLOCK,
        tessedit_char_whitelist: options.whitelist ?? CHESS_OCR_WHITELIST,
        preserve_interword_spaces: "1",
      }),
      abortPromise,
    ]);

    if (cancelled || signal?.aborted) {
      await terminateSafely();
      return makeCancelledResult(onProgress);
    }

    const recognizeResult = await Promise.race([
      worker.recognize(
        prepared.recognizeTarget,
        prepared.rectangle ? { rectangle: prepared.rectangle } : undefined,
        { text: true, blocks: true },
      ),
      abortPromise,
    ]);

    if (cancelled || signal?.aborted) {
      await terminateSafely();
      return makeCancelledResult(onProgress);
    }

    emitProgress(onProgress, {
      stage: "parsing",
      progress: 0.94,
      status: "Parsing OCR move-list candidates.",
    });

    const page = recognizeResult.data;
    const meanConfidence =
      Number.isFinite(page.confidence) && page.confidence >= 0
        ? clamp01(page.confidence / 100)
        : null;
    const wordConfidences = extractWordConfidences(page);
    const rawTokens = page.text
      .split(/\s+/)
      .map((tok) => tok.trim())
      .filter((tok) => tok.length > 0);
    const alignedTokenConfidences =
      wordConfidences.length === rawTokens.length ? wordConfidences : undefined;

    const parsed = parseOcrMoveListText(page.text, {
      meanConfidence,
      tokenConfidences: alignedTokenConfidences,
      reviewConfidenceThreshold: options.reviewConfidenceThreshold,
      region: prepared.validatedRegion,
      offline: true,
      durationMs: Math.max(0, Date.now() - startTime),
    });

    emitProgress(onProgress, {
      stage: "done",
      progress: 1,
      status: `Recognized ${parsed.plies.length} move token(s).`,
    });

    return { ok: true, value: parsed };
  } catch (err) {
    if (cancelled || signal?.aborted) {
      await terminateSafely();
      return makeCancelledResult(onProgress);
    }
    const ocrError = normalizeRuntimeError(workerFailure ?? err);
    emitProgress(onProgress, {
      stage: "error",
      progress: 0,
      status: ocrError.message,
    });
    return { ok: false, error: ocrError };
  } finally {
    signal?.removeEventListener("abort", handleAbort);
    await terminateSafely();
  }
}
