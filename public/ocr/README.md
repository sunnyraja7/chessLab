# Offline Tesseract OCR Worker & WASM Core Assets

These files are copied verbatim from pinned npm dependencies (`tesseract.js@7.0.0` and `tesseract.js-core@7.0.0`, both **`Apache-2.0`**) so CHESSLAB runs OCR completely offline with zero CDN or network requests (SPEC Part 8.4 / Part 12, `ADR-008`, `ADR-018`).

## Staged Files

| File | Source | Bytes | SHA-256 |
|---|---|---|---|
| `worker.min.js` | `node_modules/tesseract.js/dist/worker.min.js` | 111,307 | `576b7df7e3393e137e51849357c9adb53fe7ac1bb69bfa06cf3d61520f182c6d` |
| `worker.min.js.LICENSE.txt` | `node_modules/tesseract.js/dist/worker.min.js.LICENSE.txt` | 466 | `45f54171aeaa1d10c0c1a66f374b7bba1f02472b1487fbe892eec04f840002ac` |
| `tesseract-core-lstm.js` | `node_modules/tesseract.js-core/tesseract-core-lstm.js` | 89,261 | `6510efc4e8b45c5465df30679b9911ffe0071cd2ee982fa064e6f5136ef2de85` |
| `tesseract-core-lstm.wasm` | `node_modules/tesseract.js-core/tesseract-core-lstm.wasm` | 2,855,361 | `66b17df6e20c5329a17ffa9c202a47eaa3e32500b253d4c7f38e7f2bc01457c3` |
| `tesseract-core-simd-lstm.js` | `node_modules/tesseract.js-core/tesseract-core-simd-lstm.js` | 89,271 | `e48e2f02ddae3716c8dd24bf41cd290d4efa96892d689cdc4013c2545d63f469` |
| `tesseract-core-simd-lstm.wasm` | `node_modules/tesseract.js-core/tesseract-core-simd-lstm.wasm` | 2,857,601 | `34e8d50cac216427d86bf397d610fdd9f49492539bbcdfbfccc4eda20c810bea` |
| `tesseract-core-relaxedsimd-lstm.js` | `node_modules/tesseract.js-core/tesseract-core-relaxedsimd-lstm.js` | 89,360 | `a37ac78b707e8d5d3d2e532cc3c4e69b04d127ea44a608f1e7de17640402aa5c` |
| `tesseract-core-relaxedsimd-lstm.wasm` | `node_modules/tesseract.js-core/tesseract-core-relaxedsimd-lstm.wasm` | 2,862,266 | `7985c92d4c64e7267d24cadffe1b2a1da6bf8aa55fdcaf953fe94fe122a24545` |

## Usage Notes for Phase 7.4 (Critical Offline Rules)

1. **Always pass explicit `workerPath` and a `.js` `corePath`** to `createWorker(...)`:
   - `workerPath: "/ocr/worker.min.js"` (set `workerBlobURL: false` so the worker loads directly under `worker-src 'self'`).
   - `corePath: "/ocr/tesseract-core-lstm.js"` (or `tesseract-core-simd-lstm.js` / `tesseract-core-relaxedsimd-lstm.js` after WASM feature detection).
   - **Important:** Do **not** pass a directory path (`"/ocr"`) as `corePath`. In `tesseract.js@7.0.0` `getCore.js`, a directory path triggers `importScripts(.../*.wasm.js)` base64-embedded bundles, which are intentionally omitted here to avoid duplicating ~11.4 MB in git.
2. **Traineddata (`eng.traineddata`) stays outside `public/ocr/` and gitignored:**
   - Stored locally at `src-tauri/resources/ocr/eng.traineddata` (`tessdata_fast`, `Apache-2.0`, 4,113,088 B, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`, gitignored via `.gitignore`).
   - Pass uncompressed data (`gzip: false`) when supplying `langPath` or passing bytes served via a Rust Tauri IPC command so `tesseract.js` never falls back to `cdn.jsdelivr.net`.
   - Note: `tessdata_fast/eng.traineddata` is LSTM-only (`OEM.LSTM_ONLY`), matching the `*-lstm` cores staged above.
3. **CSP (`src-tauri/tauri.conf.json`):**
   - `script-src 'self' 'wasm-unsafe-eval'; worker-src 'self' blob:;` — zero remote origins allowed.
4. **Licence notice:** Full Apache-2.0 text is bundled in `src-tauri/resources/licenses/tesseract-Apache-2.0.txt` and `src-tauri/resources/ocr/LICENSE`.
