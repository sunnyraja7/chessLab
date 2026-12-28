// SPDX-License-Identifier: GPL-3.0-or-later

import { OEM, PSM } from "tesseract.js";
import { describe, expect, it, vi } from "vitest";
import {
  assertOfflinePath,
  buildOfflineWorkerConfig,
  CHESS_OCR_WHITELIST,
  computeOtsuThreshold,
  cropImageData,
  DEFAULT_OCR_CORE_PATH,
  DEFAULT_OCR_WORKER_PATH,
  extractWordConfidences,
  LOCAL_LANG_CACHE_PATH,
  OCR_CORE_PATHS,
  parseOcrMoveListText,
  preprocessMoveListImageData,
  runMoveListOcr,
  toGrayscale,
  upscaleImageData,
} from "./ocr";
import type {
  CreateWorkerFn,
  OcrCreateWorkerOptions,
  OcrInitConfig,
  OcrProgress,
  OcrRecognizeResult,
  OcrWorkerLike,
  OcrWorkerParams,
  PixelImageData,
} from "./ocrTypes";

function makeSolidImage(
  width: number,
  height: number,
  r: number,
  g: number,
  b: number,
  a = 255,
): PixelImageData {
  const data = new Uint8ClampedArray(width * height * 4);
  for (let i = 0; i < width * height; i += 1) {
    const base = i * 4;
    data[base] = r;
    data[base + 1] = g;
    data[base + 2] = b;
    data[base + 3] = a;
  }
  return { data, width, height };
}

function makeBimodalImage(
  width: number,
  height: number,
  bg: number,
  fg: number,
): PixelImageData {
  const img = makeSolidImage(width, height, bg, bg, bg);
  for (
    let y = Math.floor(height * 0.25);
    y < Math.floor(height * 0.75);
    y += 1
  ) {
    for (
      let x = Math.floor(width * 0.25);
      x < Math.floor(width * 0.75);
      x += 1
    ) {
      const base = (y * width + x) * 4;
      img.data[base] = fg;
      img.data[base + 1] = fg;
      img.data[base + 2] = fg;
      img.data[base + 3] = 255;
    }
  }
  return img;
}

function makeMockWorker(overrides: Partial<OcrWorkerLike> = {}): OcrWorkerLike {
  return {
    setParameters: vi.fn(async () => ({})),
    recognize: vi.fn(async () => ({
      data: {
        text: "1. e4 e5 2. Nf3 Nc6",
        confidence: 92,
        blocks: null,
      },
    })),
    terminate: vi.fn(async () => ({})),
    ...overrides,
  };
}

describe("offline OCR configuration guards", () => {
  it("uses exact bundled offline paths with workerBlobURL: false and gzip: false", () => {
    const cfg = buildOfflineWorkerConfig({ langPath: "/ocr-lang/" });
    expect(cfg).toEqual({
      workerPath: "/ocr/worker.min.js",
      corePath: "/ocr/tesseract-core-lstm.js",
      workerBlobURL: false,
      gzip: false,
      cacheMethod: "none",
      langPath: "/ocr-lang",
      langCode: "eng",
    });
    expect(DEFAULT_OCR_WORKER_PATH).toBe("/ocr/worker.min.js");
    expect(DEFAULT_OCR_CORE_PATH).toBe("/ocr/tesseract-core-lstm.js");
  });

  it("supports staged LSTM core variants as explicit .js loader paths", () => {
    expect(OCR_CORE_PATHS["simd-lstm"]).toBe(
      "/ocr/tesseract-core-simd-lstm.js",
    );
    expect(OCR_CORE_PATHS["relaxedsimd-lstm"]).toBe(
      "/ocr/tesseract-core-relaxedsimd-lstm.js",
    );

    const cfg = buildOfflineWorkerConfig({
      langData: new Uint8Array([1, 2, 3, 4]),
      coreVariant: "simd-lstm",
    });
    expect(cfg.corePath).toBe("/ocr/tesseract-core-simd-lstm.js");
    expect(cfg.workerBlobURL).toBe(false);
    expect(cfg.gzip).toBe(false);
    expect(cfg.cacheMethod).toBe("readOnly");
    expect(cfg.cachePath).toBe(LOCAL_LANG_CACHE_PATH);
    expect(cfg.langPath).toBe("/ocr");
  });

  it("rejects remote URLs, external schemes, and protocol-relative paths", () => {
    const forbidden = [
      "https://cdn.jsdelivr.net/npm/tesseract.js/dist/worker.min.js",
      "http://example.com/tesseract-core-lstm.js",
      "//cdn.example.com/ocr/worker.min.js",
      "ftp://files.example.com/eng.traineddata",
      "file:///etc/passwd",
      "data:application/javascript,alert(1)",
      "https:example.com/worker.js",
    ];

    for (const candidate of forbidden) {
      expect(() =>
        assertOfflinePath(candidate, { label: "workerPath" }),
      ).toThrow(/offline/i);
      expect(() =>
        buildOfflineWorkerConfig({
          langPath: "/ocr-lang",
          workerPath: candidate,
        }),
      ).toThrow();
      expect(() =>
        buildOfflineWorkerConfig({
          langPath: "/ocr-lang",
          corePath: candidate,
        }),
      ).toThrow();
      expect(() => buildOfflineWorkerConfig({ langPath: candidate })).toThrow();
    }
  });

  it("rejects directory corePath, traversal, query strings, and backslashes", () => {
    expect(() =>
      buildOfflineWorkerConfig({ langPath: "/ocr-lang", corePath: "/ocr" }),
    ).toThrow(/\.js/);
    expect(() =>
      buildOfflineWorkerConfig({ langPath: "/ocr-lang", corePath: "/ocr/" }),
    ).toThrow(/\.js/);
    expect(() =>
      buildOfflineWorkerConfig({
        langPath: "/ocr-lang",
        workerPath: "/ocr/../other/worker.min.js",
      }),
    ).toThrow(/traversal/i);
    expect(() =>
      buildOfflineWorkerConfig({
        langPath: "/ocr-lang",
        corePath: "/ocr/tesseract-core-lstm.js?v=1",
      }),
    ).toThrow(/disallowed/i);
    expect(() =>
      buildOfflineWorkerConfig({
        langPath: "/ocr\\lang",
      }),
    ).toThrow(/disallowed/i);
  });

  it("rejects workerBlobURL: true, gzip: true, missing language source, empty or gzipped langData", () => {
    expect(() =>
      buildOfflineWorkerConfig({
        langPath: "/ocr-lang",
        workerBlobURL: true as unknown as false,
      }),
    ).toThrow(/workerBlobURL/i);

    expect(() =>
      buildOfflineWorkerConfig({
        langPath: "/ocr-lang",
        gzip: true as unknown as false,
      }),
    ).toThrow(/gzip/i);

    expect(() => buildOfflineWorkerConfig({})).toThrow(/language data/i);

    expect(() =>
      buildOfflineWorkerConfig({ langData: new Uint8Array(0) }),
    ).toThrow(/empty/i);

    expect(() =>
      buildOfflineWorkerConfig({
        langData: new Uint8Array([0x1f, 0x8b, 0x08]),
      }),
    ).toThrow(/gzip/i);
  });
});

describe("move-list image preprocessing", () => {
  it("converts RGBA to Rec. 601 grayscale and composites transparency over white", () => {
    const img: PixelImageData = {
      width: 2,
      height: 1,
      data: new Uint8ClampedArray([
        0,
        0,
        0,
        0, // fully transparent -> white (255)
        100,
        150,
        200,
        255, // 0.299*100 + 0.587*150 + 0.114*200 = 140.75 -> 141
      ]),
    };
    const gray = toGrayscale(img);
    expect(gray[0]).toBe(255);
    expect(gray[1]).toBe(141);
  });

  it("computes Otsu threshold cleanly for bimodal and flat histograms", () => {
    const flat = new Uint8Array(64).fill(210);
    expect(computeOtsuThreshold(flat)).toBe(128);

    const bimodal = new Uint8Array(100);
    bimodal.fill(30, 0, 40);
    bimodal.fill(220, 40, 100);
    const threshold = computeOtsuThreshold(bimodal);
    expect(threshold).toBeGreaterThanOrEqual(30);
    expect(threshold).toBeLessThan(220);
  });

  it("crops and upscales pixel buffers without mutating the source", () => {
    const src = makeSolidImage(4, 4, 240, 240, 240);
    src.data[(2 * 4 + 1) * 4] = 10;
    src.data[(2 * 4 + 1) * 4 + 1] = 10;
    src.data[(2 * 4 + 1) * 4 + 2] = 10;

    const cropped = cropImageData(src, { x: 1, y: 2, width: 2, height: 2 });
    expect(cropped.width).toBe(2);
    expect(cropped.height).toBe(2);
    expect(cropped.data[0]).toBe(10);

    const upscaled = upscaleImageData(cropped, 2);
    expect(upscaled.width).toBe(4);
    expect(upscaled.height).toBe(4);

    // Source remains intact.
    expect(src.data[0]).toBe(240);
    expect(() =>
      cropImageData(src, { x: 3, y: 0, width: 2, height: 2 }),
    ).toThrow(/outside/i);
  });

  it("binarizes light-theme images and auto-inverts dark-theme move lists", () => {
    const light = makeBimodalImage(40, 40, 240, 20);
    const lightResult = preprocessMoveListImageData(light, {
      targetMinHeight: 80,
    });
    expect(lightResult.inverted).toBe(false);
    expect(lightResult.scale).toBe(2);
    expect(lightResult.width).toBe(80);
    expect(lightResult.height).toBe(80);
    // Corner background -> white (255), center ink -> black (0).
    expect(lightResult.imageData.data[0]).toBe(255);
    const centerIdx = (40 * 80 + 40) * 4;
    expect(lightResult.imageData.data[centerIdx]).toBe(0);

    // Dark theme: dark background (25), bright text (235) in smaller foreground patch.
    const dark = makeBimodalImage(40, 40, 25, 235);
    const darkResult = preprocessMoveListImageData(dark, {
      scale: 1,
      invert: "auto",
    });
    expect(darkResult.inverted).toBe(true);
    expect(darkResult.imageData.data[0]).toBe(255);
    const darkCenterIdx = (20 * 40 + 20) * 4;
    expect(darkResult.imageData.data[darkCenterIdx]).toBe(0);
  });

  it("respects manualThreshold and rejects images exceeding maxOutputPixels", () => {
    const img = makeSolidImage(10, 10, 150, 150, 150);
    const below = preprocessMoveListImageData(img, {
      scale: 1,
      invert: false,
      manualThreshold: 200,
    });
    expect(below.threshold).toBe(200);
    expect(below.imageData.data[0]).toBe(0);

    expect(() =>
      preprocessMoveListImageData(img, {
        scale: 1,
        maxOutputPixels: 50,
      }),
    ).toThrow(/pixel budget/i);
  });
});

describe("parseOcrMoveListText", () => {
  it("handles empty input cleanly without inventing moves", () => {
    const result = parseOcrMoveListText("   \n\t  ");
    expect(result.plies).toEqual([]);
    expect(result.resultToken).toBeNull();
    expect(result.needsReview).toBe(false);
    expect(result.hasFigurinePlaceholders).toBe(false);
    expect(result.unparsedTokens).toEqual([]);
  });

  it("parses clean SAN, joined move numbers, NAGs, and trailing result without false review flags", () => {
    const result = parseOcrMoveListText(
      "1.e4 e5 2. Nf3 Nc6 3. Bb5!? a6 4. Bxc6 dxc6 12...Nbd2 1-0",
      { meanConfidence: 0.94 },
    );
    expect(result.resultToken).toBe("1-0");
    expect(result.needsReview).toBe(false);
    expect(result.unparsedTokens).toEqual([]);
    expect(result.plies.map((p) => p.candidates[0]?.text)).toEqual([
      "e4",
      "e5",
      "Nf3",
      "Nc6",
      "Bb5",
      "a6",
      "Bxc6",
      "dxc6",
      "Nbd2",
    ]);
    expect(result.plies[0]?.moveNumber).toBe(1);
    expect(result.plies[0]?.color).toBe("white");
    expect(result.plies[1]?.color).toBe("black");
    expect(result.plies[8]?.moveNumber).toBe(12);
    expect(result.plies[8]?.color).toBe("black");
    expect(result.plies[4]?.notes.some((n) => n.includes("!?"))).toBe(true);
  });

  it("normalizes castling OCR confusions (0/O, dashes, missing hyphens) and marks review", () => {
    const result = parseOcrMoveListText("5. 0-0 0-0-0 6. o–o+ OO 7. 000");
    const tops = result.plies.map((p) => p.candidates[0]?.text);
    expect(tops).toEqual(["O-O", "O-O-O", "O-O+", "O-O", "O-O-O"]);
    for (const ply of result.plies) {
      expect(ply.needsReview).toBe(true);
      expect(ply.candidates[0]?.source).toBe("castling");
      expect(ply.confidence).toBeLessThan(0.75);
    }
    expect(result.plies[0]?.rawText).toBe("0-0");
    expect(result.plies[1]?.rawText).toBe("0-0-0");
  });

  it("generates confusion candidates for 1/l/I, rn/m, 5/S, B/8, K/R, X/x, and lowercase pieces", () => {
    const result = parseOcrMoveListText(
      "1. el ReI 2. eS NfS 3. rnf3 4. 8c4 eB 5. e8=B+ 6. Kf1 Rf1 7. QXh7+ nf3 bc4 bxc5",
    );
    const byRaw = new Map(result.plies.map((p) => [p.rawText, p]));

    // 1 / l / I
    expect(byRaw.get("el")?.candidates[0]?.text).toBe("e1");
    expect(byRaw.get("el")?.needsReview).toBe(true);
    expect(byRaw.get("ReI")?.candidates[0]?.text).toBe("Re1");
    expect(byRaw.get("ReI")?.needsReview).toBe(true);

    // 5 / S
    expect(byRaw.get("eS")?.candidates[0]?.text).toBe("e5");
    expect(byRaw.get("eS")?.needsReview).toBe(true);
    expect(byRaw.get("NfS")?.candidates[0]?.text).toBe("Nf5");
    expect(byRaw.get("NfS")?.needsReview).toBe(true);

    // rn -> m
    expect(byRaw.get("rnf3")?.candidates.map((c) => c.text)).toContain("mf3");
    expect(byRaw.get("rnf3")?.needsReview).toBe(true);

    // B / 8 (without corrupting =B promotion)
    expect(byRaw.get("8c4")?.candidates[0]?.text).toBe("Bc4");
    expect(byRaw.get("8c4")?.needsReview).toBe(true);
    expect(byRaw.get("eB")?.candidates[0]?.text).toBe("e8");
    expect(byRaw.get("eB")?.needsReview).toBe(true);
    expect(byRaw.get("e8=B+")?.candidates[0]?.text).toBe("e8=B+");
    expect(byRaw.get("e8=B+")?.needsReview).toBe(false);

    // K / R secondary fallback keeps clean Kf1/Rf1 usable without false review spam
    expect(byRaw.get("Kf1")?.candidates.map((c) => c.text)).toContain("Rf1");
    expect(byRaw.get("Kf1")?.needsReview).toBe(false);
    expect(
      byRaw.get("Kf1")?.candidates.find((c) => c.text === "Rf1")?.confidence,
    ).toBeLessThan(0.6);
    expect(byRaw.get("Rf1")?.candidates.map((c) => c.text)).toContain("Kf1");
    expect(byRaw.get("Rf1")?.needsReview).toBe(false);

    // X -> x capture normalization
    expect(byRaw.get("QXh7+")?.candidates[0]?.text).toBe("Qxh7+");
    expect(byRaw.get("QXh7+")?.needsReview).toBe(true);

    // Lowercase piece prefixes vs valid pawn capture bxc5
    expect(byRaw.get("nf3")?.candidates[0]?.text).toBe("Nf3");
    expect(byRaw.get("bc4")?.candidates[0]?.text).toBe("Bc4");
    expect(byRaw.get("bxc5")?.candidates[0]?.text).toBe("bxc5");
    expect(byRaw.get("bxc5")?.needsReview).toBe(false);
  });

  it("preserves figurine placeholders without inventing moves and maps Unicode figurines", () => {
    const result = parseOcrMoveListText("1. ?f3 ?xe5 2. ? ♘c3");
    expect(result.hasFigurinePlaceholders).toBe(true);
    expect(result.needsReview).toBe(true);

    const p0 = result.plies[0];
    expect(p0?.hasFigurinePlaceholder).toBe(true);
    expect(p0?.needsReview).toBe(true);
    expect(p0?.candidates.map((c) => c.text)).toEqual(
      expect.arrayContaining(["Nf3", "Bf3", "Rf3", "Qf3", "Kf3", "f3"]),
    );
    expect(p0?.candidates.every((c) => c.needsPieceResolution)).toBe(true);
    expect(p0?.confidence).toBeLessThan(0.5);

    // ?xe5 cannot be a pawn capture without a source file.
    const p1 = result.plies[1];
    expect(p1?.candidates.map((c) => c.text)).not.toContain("xe5");
    expect(p1?.candidates.map((c) => c.text)).toContain("Nxe5");

    // Standalone '?' never invents a chess move.
    const p2 = result.plies[2];
    expect(p2?.candidates).toHaveLength(1);
    expect(p2?.candidates[0]?.text).toBe("?");
    expect(p2?.confidence).toBeLessThanOrEqual(0.05);

    // Unicode figurine mapped to ASCII and flagged for review.
    const p3 = result.plies[3];
    expect(p3?.candidates[0]?.text).toBe("Nc3");
    expect(p3?.needsReview).toBe(true);
  });

  it("collects unparsed garbage tokens and marks low mean confidence for review", () => {
    const result = parseOcrMoveListText("1. e4 hello @@@ 1... e5", {
      meanConfidence: 0.42,
    });
    expect(result.unparsedTokens).toEqual(["hello", "@@@"]);
    expect(result.needsReview).toBe(true);
    expect(result.plies.every((p) => p.needsReview)).toBe(true);
    expect(result.plies.map((p) => p.candidates[0]?.text)).toEqual([
      "e4",
      "e5",
    ]);
  });

  it("extracts normalized word confidences from Tesseract blocks", () => {
    const confs = extractWordConfidences({
      text: "1. e4",
      confidence: 80,
      blocks: [
        {
          paragraphs: [
            {
              lines: [
                {
                  text: "1. e4",
                  confidence: 80,
                  words: [
                    { text: "1.", confidence: 95 },
                    { text: "   ", confidence: 0 },
                    { text: "e4", confidence: 62 },
                  ],
                },
              ],
            },
          ],
        },
      ],
    });
    expect(confs).toEqual([0.95, 0.62]);
  });
});

describe("runMoveListOcr lifecycle and cancellation", () => {
  it("passes strictly offline options, whitelist, LSTM_ONLY, and disabled DAWGs to worker", async () => {
    let capturedLangs = "";
    let capturedOem = -1;
    let capturedOptions: OcrCreateWorkerOptions | undefined;
    let capturedInitConfig: OcrInitConfig | undefined;
    let capturedParams: OcrWorkerParams | undefined;
    const staged: Array<{ key: string; bytes: Uint8Array }> = [];
    const progressEvents: OcrProgress[] = [];

    const mockWorker = makeMockWorker({
      setParameters: vi.fn(async (params: OcrWorkerParams) => {
        capturedParams = params;
        return {};
      }),
    });

    const createWorkerImpl: CreateWorkerFn = vi.fn(
      async (langs, oem, opts, initConfig) => {
        capturedLangs = langs;
        capturedOem = oem;
        capturedOptions = opts;
        capturedInitConfig = initConfig;
        opts.logger?.({ status: "recognizing text", progress: 0.5 });
        return mockWorker;
      },
    );

    const langBytes = new Uint8Array([10, 20, 30, 40]);
    const result = await runMoveListOcr(new Blob(["fake-png"]), {
      langData: langBytes,
      region: { x: 10, y: 20, width: 200, height: 400, source: "manual" },
      createWorkerImpl,
      stageLangDataImpl: async (key, data) => {
        staged.push({ key, bytes: data });
      },
      onProgress: (p) => progressEvents.push(p),
    });

    expect(result.ok).toBe(true);
    if (!result.ok) return;

    expect(result.value.offline).toBe(true);
    expect(result.value.region).toEqual({
      x: 10,
      y: 20,
      width: 200,
      height: 400,
      source: "manual",
    });
    expect(result.value.plies.map((p) => p.candidates[0]?.text)).toEqual([
      "e4",
      "e5",
      "Nf3",
      "Nc6",
    ]);

    expect(staged).toHaveLength(1);
    expect(staged[0]?.key).toBe(`${LOCAL_LANG_CACHE_PATH}/eng.traineddata`);
    expect(capturedLangs).toBe("eng");
    expect(capturedOem).toBe(OEM.LSTM_ONLY);
    expect(capturedOptions?.workerPath).toBe("/ocr/worker.min.js");
    expect(capturedOptions?.corePath).toBe("/ocr/tesseract-core-lstm.js");
    expect(capturedOptions?.workerBlobURL).toBe(false);
    expect(capturedOptions?.gzip).toBe(false);
    expect(capturedOptions?.cacheMethod).toBe("readOnly");
    expect(capturedOptions?.cachePath).toBe(LOCAL_LANG_CACHE_PATH);
    expect(capturedOptions?.langPath).toBe("/ocr");
    expect(capturedOptions?.langPath).not.toMatch(/^(?:https?:)?\/\//i);
    expect(capturedInitConfig).toEqual({
      load_system_dawg: "0",
      load_freq_dawg: "0",
      load_unambig_dawg: "0",
      load_punc_dawg: "0",
      load_number_dawg: "0",
      load_bigram_dawg: "0",
    });
    expect(capturedParams?.tessedit_pageseg_mode).toBe(PSM.SINGLE_BLOCK);
    expect(capturedParams?.tessedit_char_whitelist).toBe(CHESS_OCR_WHITELIST);
    expect(mockWorker.recognize).toHaveBeenCalledTimes(1);
    expect(mockWorker.terminate).toHaveBeenCalledTimes(1);
    expect(progressEvents.some((p) => p.stage === "recognizing")).toBe(true);
    expect(progressEvents.at(-1)?.stage).toBe("done");
  });

  it("returns OCR_CANCELLED immediately if AbortSignal is already aborted", async () => {
    const controller = new AbortController();
    controller.abort();
    const createWorkerImpl = vi.fn();

    const result = await runMoveListOcr(new Blob(["img"]), {
      langPath: "/ocr-lang",
      signal: controller.signal,
      createWorkerImpl,
    });

    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("OCR_CANCELLED");
    expect(createWorkerImpl).not.toHaveBeenCalled();
  });

  it("terminates worker cleanly when aborted during recognition", async () => {
    const controller = new AbortController();
    const terminate = vi.fn(async () => ({}));
    const mockWorker = makeMockWorker({
      recognize: vi.fn(
        () =>
          new Promise<OcrRecognizeResult>(() => {
            // Intentionally never resolves to prove abort unblocks via terminate().
            controller.abort();
          }),
      ),
      terminate,
    });

    const result = await runMoveListOcr(new Blob(["img"]), {
      langPath: "/ocr-lang",
      signal: controller.signal,
      createWorkerImpl: async () => mockWorker,
    });

    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("OCR_CANCELLED");
    expect(terminate).toHaveBeenCalledTimes(1);
  });

  it("terminates a late-resolving worker when aborted during createWorker", async () => {
    const controller = new AbortController();
    const terminate = vi.fn(async () => ({}));
    const mockWorker = makeMockWorker({ terminate });

    let resolveCreate!: (w: OcrWorkerLike) => void;
    const createWorkerImpl: CreateWorkerFn = () =>
      new Promise<OcrWorkerLike>((resolve) => {
        resolveCreate = resolve;
        controller.abort();
      });

    const result = await runMoveListOcr(new Blob(["img"]), {
      langPath: "/ocr-lang",
      signal: controller.signal,
      createWorkerImpl,
    });

    expect(result.ok).toBe(false);
    if (result.ok) return;
    expect(result.error.code).toBe("OCR_CANCELLED");

    resolveCreate(mockWorker);
    await Promise.resolve();
    await Promise.resolve();
    expect(terminate).toHaveBeenCalledTimes(1);
  });

  it("returns typed OCR_INVALID_CONFIG and OCR_FAILED errors without throwing or leaking workers", async () => {
    const badConfig = await runMoveListOcr(new Blob(["img"]), {
      langPath: "https://cdn.example.com/tessdata",
    });
    expect(badConfig.ok).toBe(false);
    if (!badConfig.ok) {
      expect(badConfig.error.code).toBe("OCR_INVALID_CONFIG");
    }

    const terminate = vi.fn(async () => ({}));
    const failingWorker = makeMockWorker({
      recognize: vi.fn(async () => {
        throw new Error("wasm crashed");
      }),
      terminate,
    });
    const failed = await runMoveListOcr(new Blob(["img"]), {
      langPath: "/ocr-lang",
      createWorkerImpl: async () => failingWorker,
    });
    expect(failed.ok).toBe(false);
    if (!failed.ok) {
      expect(failed.error.code).toBe("OCR_FAILED");
      expect(failed.error.detail).toContain("wasm crashed");
    }
    expect(terminate).toHaveBeenCalledTimes(1);
  });
});
