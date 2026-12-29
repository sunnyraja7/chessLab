# Third-Party Notices (Generated Report)

CHESSLAB is licensed under the **GNU General Public License v3.0 or later (`GPL-3.0-or-later`)**.

Generator: `tools/generate-notices.py` (offline lockfile + manifest scan; review manually before any release build).
Cargo cache directories inspected: `1`

## 1. Bundled Resources & Non-Package Assets

- **Stockfish sf_19** (`Stockfish 19`) — `GPL-3.0-or-later`
  - Source archive: `https://github.com/official-stockfish/Stockfish/archive/refs/tags/sf_19.zip` (`373314` B, SHA-256 `024a509d7af387218bd59c559473a71a1d6b411885010543891495119a671119`, `includes_nnue=False`)
  - Embedded NNUE: `nn-1a298aa575a0.nnue` (URL: `UNVERIFIED`, SHA-256: `UNVERIFIED`)
  - Binary `linux_x86_64_universal` (`stockfish-linux-x86-64-universal`): binary SHA-256 `0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19`, archive SHA-256 `9defc0d4e55d49c65a6d042f3e571a39fcea499ade6dbe741b53b8c65e03611f`
  - Binary `windows_x86_64_universal` (`stockfish-windows-x86-64-universal.exe`): binary SHA-256 `UNVERIFIED`, archive SHA-256 `3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7`
- **`lichess-org/chess-openings`** — `CC0-1.0` (commit `48a8c0e733facfdc9a3723fe882e51ec28014074`, `3865` entries / `3870` lines)
  - Source: https://github.com/lichess-org/chess-openings
- **`tesseract-ocr/tessdata_fast`** — `Apache-2.0` (commit `87416418657359cb625c412a48b6e1d6d41c29bd`)
  - `LICENSE` (`11358` B, SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`, `gitignored=False`)
  - `eng.traineddata` (`4113088` B, SHA-256 `7d4322bd2a7749724879683fc3912cb542f19906c83bcc1a52132556427170b2`, `gitignored=True`)
- **Offline Tesseract OCR Runtime (`public/ocr/`, 9 files)** — `tesseract.js@7.0.0` (`Apache-2.0`); `tesseract.js-core@7.0.0` (`Apache-2.0`)
  - Full Apache-2.0 text: `src-tauri/resources/licenses/tesseract-Apache-2.0.txt` (SHA-256 `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30`)
  - Worker embedded notices: `public/ocr/worker.min.js.LICENSE.txt` (SHA-256 `45f54171aeaa1d10c0c1a66f374b7bba1f02472b1487fbe892eec04f840002ac`; `src-tauri/resources/licenses/tesseract-worker.min.js.LICENSE.txt` matches)
    - The buffer module from node.js, for the browser. @author   Feross Aboukhadijeh <https://feross.org> @license  MIT
    - ieee754. BSD-3-Clause License. Feross Aboukhadijeh <https://feross.org/opensource>
    - regenerator-runtime -- Copyright (c) 2014-present, Facebook, Inc. -- license (MIT): https://github.com/facebook/regenerator/blob/main/LICENSE
    - @license zlib.js 2012 - imaya [ https://github.com/imaya/zlib.js ] The MIT License
  - `README.md` (`3367` B, SHA-256 `275e02884b0fad3493ce3fc02fee1003031ebf104631db9a3099b463df502576`)
  - `tesseract-core-lstm.js` (`89261` B, SHA-256 `6510efc4e8b45c5465df30679b9911ffe0071cd2ee982fa064e6f5136ef2de85`)
  - `tesseract-core-lstm.wasm` (`2855361` B, SHA-256 `66b17df6e20c5329a17ffa9c202a47eaa3e32500b253d4c7f38e7f2bc01457c3`)
  - `tesseract-core-relaxedsimd-lstm.js` (`89360` B, SHA-256 `a37ac78b707e8d5d3d2e532cc3c4e69b04d127ea44a608f1e7de17640402aa5c`)
  - `tesseract-core-relaxedsimd-lstm.wasm` (`2862266` B, SHA-256 `7985c92d4c64e7267d24cadffe1b2a1da6bf8aa55fdcaf953fe94fe122a24545`)
  - `tesseract-core-simd-lstm.js` (`89271` B, SHA-256 `e48e2f02ddae3716c8dd24bf41cd290d4efa96892d689cdc4013c2545d63f469`)
  - `tesseract-core-simd-lstm.wasm` (`2857601` B, SHA-256 `34e8d50cac216427d86bf397d610fdd9f49492539bbcdfbfccc4eda20c810bea`)
  - `worker.min.js` (`111307` B, SHA-256 `576b7df7e3393e137e51849357c9adb53fe7ac1bb69bfa06cf3d61520f182c6d`)
  - `worker.min.js.LICENSE.txt` (`466` B, SHA-256 `45f54171aeaa1d10c0c1a66f374b7bba1f02472b1487fbe892eec04f840002ac`)
- **`cburnett` Chess Piece SVGs (12/12)** — Colin M.L. Burnett (`Cburnett`), Wikimedia Commons (`{{self|GFDL|migration=relicense|BSD|GPL}}`; API `CC BY-SA 3.0`). CHESSLAB elects GPL/BSD with attribution.
  - Attribution file: `src/assets/cburnett/ATTRIBUTION.md` (SHA-256 `826a86eef19c8c1043a2b991fe21ca85c4c8db02ef6a9b8575fbfdb3aaea5010`)

### Bundled Licence Files (`src-tauri/resources/licenses/`)

| File | Bytes | SHA-256 |
|---|---:|---|
| `GPL-3.0.txt` | 35149 | `3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986` |
| `cburnett-ATTRIBUTION.md` | 9405 | `826a86eef19c8c1043a2b991fe21ca85c4c8db02ef6a9b8575fbfdb3aaea5010` |
| `chess-openings-CC0.txt` | 7048 | `a2010f343487d3f7618affe54f789f5487602331c0a8d03f49e9a7c547cf0499` |
| `inter-OFL-1.1.txt` | 4377 | `5b9321a4298cfeb6b34354164a1c3afc3db114569984c502b9b35d988fd58c57` |
| `jetbrains-mono-OFL-1.1.txt` | 4399 | `b2fe5e8987594e9ffd1d2ca52a2f5d73eb8335243893c5d6254b5ad69269591d` |
| `roboto-OFL-1.1.txt` | 4394 | `061402327a96aadb0bfb694a960ed289ecd38d383e396243831ab81feb109c41` |
| `stockfish-AUTHORS` | 6922 | `59c7a457f0665f26453ad90f474db7cd328f0983a7e8031cded5d6f25e1a1eb6` |
| `stockfish-Copying.txt` | 35149 | `3972dc9744f6499f0f9b2dbf76696f2ae7ad8af9b23dde66d6af86c9dfb36986` |
| `tesseract-Apache-2.0.txt` | 11358 | `cfc7749b96f63bd31c3c42b5c471bf756814053e847c10f3eb003417bc523d30` |
| `tesseract-worker.min.js.LICENSE.txt` | 466 | `45f54171aeaa1d10c0c1a66f374b7bba1f02472b1487fbe892eec04f840002ac` |

## 2. Inventory Summary & Licence Review Flags

| Category | Total | Scope Breakdown | `UNKNOWN` | Flagged |
|---|---:|---|---:|---:|
| Rust crates (`src-tauri/Cargo.lock`) | 520 | 24 direct, 496 transitive | 7 | 7 |
| npm packages (`package-lock.json`) | 233 | 11 direct-prod, 11 direct-dev, 64 transitive-prod, 147 transitive-dev | 0 | 0 |
| Staged OCR runtime (`public/ocr/`) | 9 | files excl. `.gitkeep` (`tesseract.js` / `tesseract.js-core`) | 0 | 0 |

Flagged entries for manual review: **7** Rust crate(s), **0** npm package(s).

- [Rust] `crunchy 0.2.4` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `nix 0.32.0` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `objc2-uniform-type-identifiers 0.3.2` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `portable-atomic 1.15.0` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `portable-atomic-util 0.2.8` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `rsqlite-vfs 0.2.0` (transitive): `UNKNOWN (not in local cargo cache)`
- [Rust] `sqlite-wasm-rs 0.6.3` (transitive): `UNKNOWN (not in local cargo cache)`

## 3. Rust Crates (`src-tauri/Cargo.lock`, 520 crates)

### Licence Summary (Rust)

| Licence Expression | Count |
|---|---:|
| `MIT OR Apache-2.0` | 225 |
| `MIT` | 117 |
| `Apache-2.0 OR MIT` | 52 |
| `MIT/Apache-2.0` | 23 |
| `Unicode-3.0` | 18 |
| `Zlib OR Apache-2.0 OR MIT` | 16 |
| `Apache-2.0` | 7 |
| `UNKNOWN (not in local cargo cache)` | 7 |
| `Unlicense OR MIT` | 7 |
| `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | 5 |
| `MPL-2.0` | 5 |
| `MIT OR Apache-2.0 OR Zlib` | 4 |
| `Apache-2.0/MIT` | 3 |
| `GPL-3.0-or-later` | 3 |
| `BSD-2-Clause OR Apache-2.0 OR MIT` | 2 |
| `BSD-3-Clause` | 2 |
| `BSD-3-Clause OR Apache-2.0` | 2 |
| `BSD-3-Clause OR MIT OR Apache-2.0` | 2 |
| `CC0-1.0 OR MIT-0 OR Apache-2.0` | 2 |
| `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | 2 |
| `MIT OR Zlib OR Apache-2.0` | 2 |
| `Unlicense/MIT` | 2 |
| `Zlib` | 2 |
| `(Apache-2.0 OR MIT) AND BSD-3-Clause` | 1 |
| `(MIT OR Apache-2.0) AND Unicode-3.0` | 1 |
| `0BSD OR MIT OR Apache-2.0` | 1 |
| `Apache-2.0 / MIT` | 1 |
| `Apache-2.0 AND MIT` | 1 |
| `Apache-2.0 WITH LLVM-exception` | 1 |
| `BSD-3-Clause AND MIT` | 1 |
| `BSD-3-Clause/MIT` | 1 |
| `BlueOak-1.0.0 OR MIT OR Apache-2.0` | 1 |
| `ISC` | 1 |

### Full Rust Crate Inventory

| Crate | Version | Scope | Licence |
|---|---|---|---|
| `adler2` | `2.0.1` | transitive | `0BSD OR MIT OR Apache-2.0` |
| `aho-corasick` | `1.1.5` | transitive | `Unlicense OR MIT` |
| `alloc-no-stdlib` | `3.0.0` | transitive | `BSD-3-Clause` |
| `alloc-stdlib` | `0.3.0` | transitive | `BSD-3-Clause` |
| `anyhow` | `1.0.105` | direct | `MIT OR Apache-2.0` |
| `anymap3` | `1.1.0` | transitive | `BlueOak-1.0.0 OR MIT OR Apache-2.0` |
| `arrayvec` | `0.7.9` | transitive | `MIT OR Apache-2.0` |
| `async-broadcast` | `0.7.2` | transitive | `MIT OR Apache-2.0` |
| `async-channel` | `2.5.0` | transitive | `Apache-2.0 OR MIT` |
| `async-executor` | `1.14.1` | transitive | `Apache-2.0 OR MIT` |
| `async-io` | `2.7.0` | transitive | `Apache-2.0 OR MIT` |
| `async-lock` | `3.5.0` | transitive | `Apache-2.0 OR MIT` |
| `async-process` | `2.6.0` | transitive | `Apache-2.0 OR MIT` |
| `async-recursion` | `1.2.0` | transitive | `MIT OR Apache-2.0` |
| `async-signal` | `0.2.15` | transitive | `Apache-2.0 OR MIT` |
| `async-task` | `4.8.0` | transitive | `Apache-2.0 OR MIT` |
| `async-trait` | `0.1.92` | transitive | `MIT OR Apache-2.0` |
| `atk` | `0.19.0` | transitive | `MIT` |
| `atk-sys` | `0.19.0` | transitive | `MIT` |
| `atomic-waker` | `1.1.2` | transitive | `Apache-2.0 OR MIT` |
| `autocfg` | `1.5.2` | transitive | `Apache-2.0 OR MIT` |
| `base64` | `0.21.7` | transitive | `MIT OR Apache-2.0` |
| `base64` | `0.23.1` | transitive | `MIT OR Apache-2.0` |
| `bit-set` | `0.11.1` | transitive | `Apache-2.0 OR MIT` |
| `bit-vec` | `0.10.2` | transitive | `Apache-2.0 OR MIT` |
| `bitflags` | `2.13.2` | transitive | `MIT OR Apache-2.0` |
| `block-buffer` | `0.12.3` | transitive | `MIT OR Apache-2.0` |
| `block2` | `0.6.2` | transitive | `MIT` |
| `blocking` | `1.7.0` | transitive | `Apache-2.0 OR MIT` |
| `borsh` | `1.9.0` | transitive | `MIT OR Apache-2.0` |
| `borsh-derive` | `1.9.0` | transitive | `Apache-2.0` |
| `brotli` | `9.1.6` | transitive | `BSD-3-Clause AND MIT` |
| `brotli-decompressor` | `6.4.2` | transitive | `BSD-3-Clause/MIT` |
| `btoi` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `bumpalo` | `3.20.4` | transitive | `MIT OR Apache-2.0` |
| `bytemuck` | `1.25.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `byteorder` | `1.5.1` | transitive | `Unlicense OR MIT` |
| `byteorder-lite` | `0.1.0` | transitive | `Unlicense OR MIT` |
| `bytes` | `1.12.2` | transitive | `MIT` |
| `cairo-rs` | `0.22.11` | transitive | `MIT` |
| `cairo-sys-rs` | `0.22.9` | transitive | `MIT` |
| `camino` | `1.2.6` | transitive | `MIT OR Apache-2.0` |
| `cargo-platform` | `0.3.5` | transitive | `MIT OR Apache-2.0` |
| `cargo_metadata` | `0.23.1` | transitive | `MIT` |
| `cargo_toml` | `1.0.1` | transitive | `Apache-2.0 OR MIT` |
| `cc` | `1.16.0` | transitive | `MIT OR Apache-2.0` |
| `cesu8` | `1.1.0` | transitive | `Apache-2.0/MIT` |
| `cfb` | `0.14.0` | transitive | `MIT` |
| `cfg-expr` | `0.20.11` | transitive | `MIT OR Apache-2.0` |
| `cfg-if` | `1.0.5` | transitive | `MIT OR Apache-2.0` |
| `cfg_aliases` | `0.2.2` | transitive | `MIT` |
| `chacha20` | `0.10.2` | transitive | `MIT OR Apache-2.0` |
| `combine` | `4.6.10` | transitive | `MIT` |
| `concurrent-queue` | `2.5.0` | transitive | `Apache-2.0 OR MIT` |
| `const-oid` | `0.10.3` | transitive | `Apache-2.0 OR MIT` |
| `constant_time_eq` | `0.6.2` | transitive | `CC0-1.0 OR MIT-0 OR Apache-2.0` |
| `cookie` | `0.18.4` | transitive | `MIT OR Apache-2.0` |
| `core-foundation` | `0.10.1` | transitive | `MIT OR Apache-2.0` |
| `core-foundation-sys` | `0.8.7` | transitive | `MIT OR Apache-2.0` |
| `core-graphics` | `0.25.0` | transitive | `MIT OR Apache-2.0` |
| `core-graphics-types` | `0.2.0` | transitive | `MIT OR Apache-2.0` |
| `core_detect` | `1.0.0` | transitive | `MIT/Apache-2.0` |
| `cpufeatures` | `0.3.2` | transitive | `MIT OR Apache-2.0` |
| `crc32fast` | `1.5.6` | transitive | `MIT OR Apache-2.0` |
| `crossbeam-channel` | `0.5.17` | transitive | `MIT OR Apache-2.0` |
| `crossbeam-utils` | `0.8.23` | transitive | `MIT OR Apache-2.0` |
| `crunchy` | `0.2.4` | transitive | `UNKNOWN (not in local cargo cache)` |
| `crypto-common` | `0.2.2` | transitive | `MIT OR Apache-2.0` |
| `cssparser` | `0.38.0` | transitive | `MPL-2.0` |
| `cssparser-macros` | `0.7.1` | transitive | `MPL-2.0` |
| `ctor` | `1.0.15` | transitive | `Apache-2.0 OR MIT` |
| `darling` | `0.24.1` | transitive | `MIT` |
| `darling_core` | `0.24.1` | transitive | `MIT` |
| `darling_macro` | `0.24.1` | transitive | `MIT` |
| `dbus` | `0.9.12` | transitive | `Apache-2.0/MIT` |
| `deranged` | `0.5.9` | transitive | `MIT OR Apache-2.0` |
| `derive-new` | `0.7.0` | transitive | `MIT` |
| `derive_more` | `2.1.1` | transitive | `MIT` |
| `derive_more-impl` | `2.1.1` | transitive | `MIT` |
| `digest` | `0.11.3` | transitive | `MIT OR Apache-2.0` |
| `dirs` | `7.0.0` | transitive | `MIT OR Apache-2.0` |
| `dirs-sys` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `dispatch2` | `0.3.1` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `displaydoc` | `0.2.7` | transitive | `MIT OR Apache-2.0` |
| `dlopen2` | `0.8.2` | transitive | `MIT` |
| `dlopen2_derive` | `0.4.3` | transitive | `MIT` |
| `dom_query` | `0.30.1` | transitive | `MIT` |
| `downcast-rs` | `2.0.2` | transitive | `MIT OR Apache-2.0` |
| `dpi` | `0.1.2` | transitive | `Apache-2.0 AND MIT` |
| `dtoa` | `1.0.11` | transitive | `MIT OR Apache-2.0` |
| `dtoa-short` | `0.3.5` | transitive | `MPL-2.0` |
| `dunce` | `1.0.5` | transitive | `CC0-1.0 OR MIT-0 OR Apache-2.0` |
| `dyn-clone` | `1.0.20` | transitive | `MIT OR Apache-2.0` |
| `dyn-hash` | `1.0.0` | transitive | `MIT OR Apache-2.0` |
| `either` | `1.19.0` | transitive | `MIT OR Apache-2.0` |
| `embed-resource` | `3.0.12` | transitive | `MIT` |
| `embed_plist` | `1.2.2` | transitive | `MIT OR Apache-2.0` |
| `encoding_rs` | `0.8.44` | direct | `(Apache-2.0 OR MIT) AND BSD-3-Clause` |
| `endi` | `1.1.1` | transitive | `MIT` |
| `enumflags2` | `0.7.12` | transitive | `MIT OR Apache-2.0` |
| `enumflags2_derive` | `0.7.12` | transitive | `MIT OR Apache-2.0` |
| `equivalent` | `1.0.3` | transitive | `Apache-2.0 OR MIT` |
| `erased-serde` | `0.4.12` | transitive | `MIT OR Apache-2.0` |
| `errno` | `0.3.15` | transitive | `MIT OR Apache-2.0` |
| `event-listener` | `5.4.2` | transitive | `Apache-2.0 OR MIT` |
| `event-listener-strategy` | `0.5.4` | transitive | `Apache-2.0 OR MIT` |
| `fallible-iterator` | `0.3.0` | transitive | `MIT/Apache-2.0` |
| `fallible-streaming-iterator` | `0.1.9` | transitive | `MIT/Apache-2.0` |
| `fastrand` | `2.5.0` | transitive | `Apache-2.0 OR MIT` |
| `fdeflate` | `0.3.7` | transitive | `MIT OR Apache-2.0` |
| `field-offset` | `0.3.7` | transitive | `MIT OR Apache-2.0` |
| `filetime` | `0.2.30` | transitive | `MIT/Apache-2.0` |
| `find-msvc-tools` | `0.1.18` | transitive | `MIT OR Apache-2.0` |
| `flate2` | `1.1.11` | transitive | `MIT OR Apache-2.0` |
| `fnv` | `1.0.7` | transitive | `Apache-2.0 / MIT` |
| `foldhash` | `0.2.0` | transitive | `Zlib` |
| `foreign-types` | `0.5.0` | transitive | `MIT/Apache-2.0` |
| `foreign-types-macros` | `0.2.4` | transitive | `MIT/Apache-2.0` |
| `foreign-types-shared` | `0.3.1` | transitive | `MIT/Apache-2.0` |
| `form_urlencoded` | `1.2.3` | transitive | `MIT OR Apache-2.0` |
| `futures-channel` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-core` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-executor` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-io` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-lite` | `2.7.0` | transitive | `Apache-2.0 OR MIT` |
| `futures-macro` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-sink` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-task` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `futures-util` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `gdk` | `0.19.0` | transitive | `MIT` |
| `gdk-pixbuf` | `0.22.11` | transitive | `MIT` |
| `gdk-pixbuf-sys` | `0.22.9` | transitive | `MIT` |
| `gdk-sys` | `0.19.0` | transitive | `MIT` |
| `gdkwayland-sys` | `0.19.0` | transitive | `MIT` |
| `gdkx11` | `0.19.0` | transitive | `MIT` |
| `gdkx11-sys` | `0.19.0` | transitive | `MIT` |
| `getrandom` | `0.3.4` | transitive | `MIT OR Apache-2.0` |
| `getrandom` | `0.4.4` | transitive | `MIT OR Apache-2.0` |
| `gio` | `0.22.11` | transitive | `MIT` |
| `gio-sys` | `0.22.11` | transitive | `MIT` |
| `glib` | `0.22.11` | transitive | `MIT` |
| `glib-macros` | `0.22.11` | transitive | `MIT` |
| `glib-sys` | `0.22.11` | transitive | `MIT` |
| `glob` | `0.3.4` | transitive | `MIT OR Apache-2.0` |
| `gobject-sys` | `0.22.9` | transitive | `MIT` |
| `gtk` | `0.19.0` | transitive | `MIT` |
| `gtk-sys` | `0.19.0` | transitive | `MIT` |
| `gtk3-macros` | `0.19.0` | transitive | `MIT` |
| `half` | `2.7.1` | transitive | `MIT OR Apache-2.0` |
| `hashbrown` | `0.12.3` | transitive | `MIT OR Apache-2.0` |
| `hashbrown` | `0.16.1` | transitive | `MIT OR Apache-2.0` |
| `hashbrown` | `0.17.2` | transitive | `MIT OR Apache-2.0` |
| `hashlink` | `0.12.3` | transitive | `MIT OR Apache-2.0` |
| `heck` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `hermit-abi` | `0.5.3` | transitive | `MIT OR Apache-2.0` |
| `hex` | `0.4.3` | transitive | `MIT OR Apache-2.0` |
| `html5ever` | `0.40.1` | transitive | `MIT OR Apache-2.0` |
| `http` | `1.6.0` | transitive | `MIT OR Apache-2.0` |
| `http-body` | `1.1.0` | transitive | `MIT` |
| `http-body-util` | `0.1.5` | transitive | `MIT` |
| `httparse` | `1.10.1` | transitive | `MIT OR Apache-2.0` |
| `hybrid-array` | `0.4.16` | transitive | `MIT OR Apache-2.0` |
| `hyper` | `1.13.1` | transitive | `MIT` |
| `hyper-util` | `0.1.22` | transitive | `MIT` |
| `ico` | `0.6.0` | transitive | `MIT` |
| `icu_collections` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_locale_core` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_normalizer` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_normalizer_data` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_properties` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_properties_data` | `2.4.0` | transitive | `Unicode-3.0` |
| `icu_provider` | `2.4.0` | transitive | `Unicode-3.0` |
| `ident_case` | `1.0.1` | transitive | `MIT/Apache-2.0` |
| `idna` | `1.1.0` | transitive | `MIT OR Apache-2.0` |
| `idna_adapter` | `1.2.2` | transitive | `Apache-2.0 OR MIT` |
| `image` | `0.25.10` | direct | `MIT OR Apache-2.0` |
| `image-webp` | `0.2.5` | transitive | `MIT OR Apache-2.0` |
| `indexmap` | `1.9.3` | transitive | `Apache-2.0 OR MIT` |
| `indexmap` | `2.15.0` | transitive | `Apache-2.0 OR MIT` |
| `infer` | `0.22.0` | transitive | `MIT` |
| `inventory` | `0.3.29` | transitive | `MIT OR Apache-2.0` |
| `ipnet` | `2.12.3` | transitive | `MIT OR Apache-2.0` |
| `itertools` | `0.15.0` | transitive | `MIT OR Apache-2.0` |
| `itoa` | `1.0.19` | transitive | `MIT OR Apache-2.0` |
| `javascriptcore-rs` | `2.1.0` | transitive | `MIT` |
| `javascriptcore-rs-sys` | `2.1.0` | transitive | `MIT` |
| `jni` | `0.21.1` | transitive | `MIT/Apache-2.0` |
| `jni-sys` | `0.3.1` | transitive | `MIT OR Apache-2.0` |
| `jni-sys` | `0.4.1` | transitive | `MIT OR Apache-2.0` |
| `jni-sys-macros` | `0.4.1` | transitive | `MIT OR Apache-2.0` |
| `js-sys` | `0.3.108` | transitive | `MIT OR Apache-2.0` |
| `json-patch` | `5.0.0` | transitive | `MIT/Apache-2.0` |
| `jsonptr` | `0.8.2` | transitive | `MIT OR Apache-2.0` |
| `keyboard-types` | `0.8.3` | transitive | `MIT OR Apache-2.0` |
| `lazy_static` | `1.5.1` | transitive | `MIT OR Apache-2.0` |
| `libappindicator` | `0.10.0` | transitive | `Apache-2.0 OR MIT` |
| `libappindicator-sys` | `0.10.0` | transitive | `Apache-2.0 OR MIT` |
| `libc` | `0.2.192` | direct | `MIT OR Apache-2.0` |
| `libdbus-sys` | `0.2.7` | transitive | `Apache-2.0/MIT` |
| `libloading` | `0.9.1` | transitive | `ISC` |
| `libm` | `0.2.16` | transitive | `MIT` |
| `libredox` | `0.1.25` | transitive | `MIT` |
| `libsqlite3-sys` | `0.40.0` | transitive | `MIT` |
| `link-section` | `0.19.5` | transitive | `Apache-2.0 OR MIT` |
| `linux-raw-sys` | `0.12.1` | transitive | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `litemap` | `0.8.3` | transitive | `Unicode-3.0` |
| `lock_api` | `0.4.14` | transitive | `MIT OR Apache-2.0` |
| `log` | `0.4.35` | transitive | `MIT OR Apache-2.0` |
| `maplit` | `1.0.2` | transitive | `MIT/Apache-2.0` |
| `markup5ever` | `0.40.0` | transitive | `MIT OR Apache-2.0` |
| `matrixmultiply` | `0.3.11` | transitive | `MIT/Apache-2.0` |
| `memchr` | `2.8.4` | transitive | `Unlicense OR MIT` |
| `memmap2` | `0.9.12` | transitive | `MIT OR Apache-2.0` |
| `memoffset` | `0.9.1` | transitive | `MIT` |
| `metrics` | `0.24.6` | transitive | `MIT` |
| `mime` | `0.3.18` | transitive | `MIT OR Apache-2.0` |
| `minijinja` | `3.1.0` | transitive | `Apache-2.0` |
| `miniz_oxide` | `0.8.9` | transitive | `MIT OR Zlib OR Apache-2.0` |
| `miniz_oxide` | `0.9.1` | transitive | `MIT OR Zlib OR Apache-2.0` |
| `mio` | `1.2.6` | transitive | `MIT` |
| `moxcms` | `0.8.2` | transitive | `BSD-3-Clause OR Apache-2.0` |
| `muda` | `0.22.3` | transitive | `Apache-2.0 OR MIT` |
| `multiversion_no_op` | `1.0.0` | transitive | `Apache-2.0 OR MIT` |
| `ndarray` | `0.17.2` | transitive | `MIT OR Apache-2.0` |
| `ndk` | `0.9.0` | transitive | `MIT OR Apache-2.0` |
| `ndk-context` | `0.1.1` | transitive | `MIT OR Apache-2.0` |
| `ndk-sys` | `0.6.0+11769913` | transitive | `MIT OR Apache-2.0` |
| `new_debug_unreachable` | `1.0.6` | transitive | `MIT` |
| `nix` | `0.32.0` | transitive | `UNKNOWN (not in local cargo cache)` |
| `nohash-hasher` | `0.2.0` | transitive | `Apache-2.0 OR MIT` |
| `nom` | `8.0.0` | transitive | `MIT` |
| `nom-language` | `0.1.0` | transitive | `MIT` |
| `num-bigint` | `0.4.8` | transitive | `MIT OR Apache-2.0` |
| `num-complex` | `0.4.6` | transitive | `MIT OR Apache-2.0` |
| `num-conv` | `0.2.2` | transitive | `MIT OR Apache-2.0` |
| `num-integer` | `0.1.47` | transitive | `MIT OR Apache-2.0` |
| `num-rational` | `0.4.2` | transitive | `MIT OR Apache-2.0` |
| `num-traits` | `0.2.19` | transitive | `MIT OR Apache-2.0` |
| `num_enum` | `0.7.6` | transitive | `BSD-3-Clause OR MIT OR Apache-2.0` |
| `num_enum_derive` | `0.7.6` | transitive | `BSD-3-Clause OR MIT OR Apache-2.0` |
| `objc2` | `0.6.5` | transitive | `MIT` |
| `objc2-app-kit` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-cloud-kit` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-data` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-foundation` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-graphics` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-image` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-location` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-core-text` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-encode` | `4.1.0` | transitive | `MIT` |
| `objc2-exception-helper` | `0.1.1` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-foundation` | `0.3.2` | transitive | `MIT` |
| `objc2-io-surface` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-quartz-core` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-ui-kit` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-uniform-type-identifiers` | `0.3.2` | transitive | `UNKNOWN (not in local cargo cache)` |
| `objc2-user-notifications` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `objc2-web-kit` | `0.3.2` | transitive | `Zlib OR Apache-2.0 OR MIT` |
| `once_cell` | `1.21.4` | transitive | `MIT OR Apache-2.0` |
| `option-ext` | `0.2.0` | transitive | `MPL-2.0` |
| `ordered-stream` | `0.2.1` | transitive | `MIT OR Apache-2.0` |
| `pango` | `0.22.9` | transitive | `MIT` |
| `pango-sys` | `0.22.11` | transitive | `MIT` |
| `parking` | `2.2.1` | transitive | `Apache-2.0 OR MIT` |
| `parking_lot` | `0.12.5` | transitive | `MIT OR Apache-2.0` |
| `parking_lot_core` | `0.9.12` | transitive | `MIT OR Apache-2.0` |
| `pastey` | `0.2.4` | transitive | `MIT OR Apache-2.0` |
| `percent-encoding` | `2.3.2` | transitive | `MIT OR Apache-2.0` |
| `pgn-reader` | `0.29.2` | direct | `GPL-3.0-or-later` |
| `phf` | `0.14.0` | transitive | `MIT` |
| `phf_codegen` | `0.14.0` | transitive | `MIT` |
| `phf_generator` | `0.14.0` | transitive | `MIT` |
| `phf_macros` | `0.14.0` | transitive | `MIT` |
| `phf_shared` | `0.14.0` | transitive | `MIT` |
| `pin-project-lite` | `0.2.19` | transitive | `Apache-2.0 OR MIT` |
| `piper` | `0.2.5` | transitive | `MIT OR Apache-2.0` |
| `pkg-config` | `0.3.34` | transitive | `MIT OR Apache-2.0` |
| `plist` | `1.11.0` | transitive | `MIT` |
| `png` | `0.18.1` | transitive | `MIT OR Apache-2.0` |
| `polling` | `3.12.0` | transitive | `Apache-2.0 OR MIT` |
| `portable-atomic` | `1.15.0` | transitive | `UNKNOWN (not in local cargo cache)` |
| `portable-atomic-util` | `0.2.8` | transitive | `UNKNOWN (not in local cargo cache)` |
| `potential_utf` | `0.1.6` | transitive | `Unicode-3.0` |
| `powerfmt` | `0.2.1` | transitive | `MIT OR Apache-2.0` |
| `precomputed-hash` | `0.1.1` | transitive | `MIT` |
| `primal-check` | `0.3.4` | transitive | `MIT OR Apache-2.0` |
| `proc-macro-crate` | `3.5.0` | transitive | `MIT OR Apache-2.0` |
| `proc-macro2` | `1.0.107` | transitive | `MIT OR Apache-2.0` |
| `proptest` | `1.12.0` | direct | `MIT OR Apache-2.0` |
| `prost` | `0.14.6` | transitive | `Apache-2.0` |
| `prost-derive` | `0.14.6` | transitive | `Apache-2.0` |
| `pxfm` | `0.2.4` | transitive | `BSD-3-Clause OR Apache-2.0` |
| `quick-error` | `1.2.3` | transitive | `MIT/Apache-2.0` |
| `quick-error` | `2.0.1` | transitive | `MIT/Apache-2.0` |
| `quick-xml` | `0.42.0` | transitive | `MIT` |
| `quote` | `1.0.47` | transitive | `MIT OR Apache-2.0` |
| `r-efi` | `5.3.0` | transitive | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` |
| `r-efi` | `7.2.0` | transitive | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` |
| `rand` | `0.10.5` | transitive | `MIT OR Apache-2.0` |
| `rand_core` | `0.10.1` | transitive | `MIT OR Apache-2.0` |
| `rand_distr` | `0.6.0` | transitive | `MIT OR Apache-2.0` |
| `rand_xorshift` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `rapidhash` | `4.5.1` | transitive | `MIT OR Apache-2.0` |
| `raw-window-handle` | `0.6.2` | transitive | `MIT OR Apache-2.0 OR Zlib` |
| `rawpointer` | `0.2.1` | transitive | `MIT/Apache-2.0` |
| `redox_syscall` | `0.5.18` | transitive | `MIT` |
| `redox_users` | `0.5.3` | transitive | `MIT` |
| `regex` | `1.13.2` | transitive | `MIT OR Apache-2.0` |
| `regex-automata` | `0.4.19` | transitive | `MIT OR Apache-2.0` |
| `regex-syntax` | `0.8.12` | transitive | `MIT OR Apache-2.0` |
| `reqwest` | `0.13.5` | transitive | `MIT OR Apache-2.0` |
| `rfd` | `0.18.0` | transitive | `MIT` |
| `rsqlite-vfs` | `0.2.0` | transitive | `UNKNOWN (not in local cargo cache)` |
| `rusqlite` | `0.43.0` | direct | `MIT` |
| `rusqlite_migration` | `2.9.0` | direct | `Apache-2.0` |
| `rustc-hash` | `2.1.5` | transitive | `Apache-2.0 OR MIT` |
| `rustc_version` | `0.4.1` | transitive | `MIT OR Apache-2.0` |
| `rustfft` | `6.4.1` | transitive | `MIT OR Apache-2.0` |
| `rustix` | `1.1.7` | transitive | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `rustversion` | `1.0.23` | transitive | `MIT OR Apache-2.0` |
| `rusty-fork` | `0.3.1` | transitive | `MIT/Apache-2.0` |
| `same-file` | `1.0.6` | transitive | `Unlicense/MIT` |
| `schemars` | `0.8.22` | transitive | `MIT` |
| `schemars_derive` | `0.8.22` | transitive | `MIT` |
| `scopeguard` | `1.2.0` | transitive | `MIT OR Apache-2.0` |
| `selectors` | `0.41.0` | transitive | `MPL-2.0` |
| `semver` | `1.0.28` | transitive | `MIT OR Apache-2.0` |
| `serde` | `1.0.230` | direct | `MIT OR Apache-2.0` |
| `serde-untagged` | `0.1.9` | transitive | `MIT OR Apache-2.0` |
| `serde_core` | `1.0.230` | transitive | `MIT OR Apache-2.0` |
| `serde_derive` | `1.0.230` | transitive | `MIT OR Apache-2.0` |
| `serde_derive_internals` | `0.29.1` | transitive | `MIT OR Apache-2.0` |
| `serde_json` | `1.0.157` | direct | `MIT OR Apache-2.0` |
| `serde_repr` | `0.1.21` | transitive | `MIT OR Apache-2.0` |
| `serde_spanned` | `1.1.3` | transitive | `MIT OR Apache-2.0` |
| `serde_with` | `3.25.0` | transitive | `MIT OR Apache-2.0` |
| `serde_with_macros` | `3.25.0` | transitive | `MIT OR Apache-2.0` |
| `serialize-to-javascript` | `0.1.2` | transitive | `MIT OR Apache-2.0` |
| `serialize-to-javascript-impl` | `0.1.2` | transitive | `MIT OR Apache-2.0` |
| `servo_arc` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `sha2` | `0.11.3` | direct | `MIT OR Apache-2.0` |
| `shakmaty` | `0.30.3` | direct | `GPL-3.0-or-later` |
| `shakmaty-syzygy` | `0.28.1` | direct | `GPL-3.0-or-later` |
| `shlex` | `2.0.1` | transitive | `MIT OR Apache-2.0` |
| `signal-hook-registry` | `1.4.9` | transitive | `MIT OR Apache-2.0` |
| `simd-adler32` | `0.3.10` | transitive | `MIT` |
| `simdutf8` | `0.1.5` | transitive | `MIT OR Apache-2.0` |
| `siphasher` | `1.0.6` | transitive | `MIT OR Apache-2.0` |
| `slab` | `0.4.12` | transitive | `MIT` |
| `smallvec` | `1.16.7` | transitive | `MIT OR Apache-2.0` |
| `socket2` | `0.6.7` | transitive | `MIT OR Apache-2.0` |
| `soup3` | `0.9.0` | transitive | `MIT` |
| `soup3-sys` | `0.9.0` | transitive | `MIT` |
| `sqlite-wasm-rs` | `0.6.3` | transitive | `UNKNOWN (not in local cargo cache)` |
| `stable_deref_trait` | `1.2.1` | transitive | `MIT OR Apache-2.0` |
| `static_vcruntime` | `3.0.0` | transitive | `MIT OR Apache-2.0 OR Zlib` |
| `strength_reduce` | `0.2.4` | transitive | `MIT OR Apache-2.0` |
| `string-interner` | `0.20.0` | transitive | `MIT/Apache-2.0` |
| `string_cache` | `0.11.0` | transitive | `MIT OR Apache-2.0` |
| `string_cache_codegen` | `0.11.2` | transitive | `MIT OR Apache-2.0` |
| `strsim` | `0.11.1` | transitive | `MIT` |
| `swift-rs` | `1.0.9` | transitive | `MIT OR Apache-2.0` |
| `syn` | `2.0.119` | transitive | `MIT OR Apache-2.0` |
| `syn` | `3.0.10` | transitive | `MIT OR Apache-2.0` |
| `sync_wrapper` | `1.0.3` | transitive | `Apache-2.0` |
| `synstructure` | `0.14.0` | transitive | `MIT` |
| `system-deps` | `7.0.8` | transitive | `MIT OR Apache-2.0` |
| `system-deps` | `9.0.1` | transitive | `MIT OR Apache-2.0` |
| `tao` | `0.38.0` | transitive | `Apache-2.0` |
| `tao-macros` | `0.1.4` | transitive | `MIT OR Apache-2.0` |
| `tar` | `0.4.47` | transitive | `MIT OR Apache-2.0` |
| `target-lexicon` | `0.13.5` | transitive | `Apache-2.0 WITH LLVM-exception` |
| `tauri` | `2.13.1` | direct | `Apache-2.0 OR MIT` |
| `tauri-build` | `2.8.1` | direct | `Apache-2.0 OR MIT` |
| `tauri-codegen` | `2.8.1` | transitive | `Apache-2.0 OR MIT` |
| `tauri-macros` | `2.8.1` | transitive | `Apache-2.0 OR MIT` |
| `tauri-plugin` | `2.8.1` | transitive | `Apache-2.0 OR MIT` |
| `tauri-plugin-dialog` | `2.9.0` | direct | `Apache-2.0 OR MIT` |
| `tauri-plugin-fs` | `2.8.0` | transitive | `Apache-2.0 OR MIT` |
| `tauri-plugin-single-instance` | `2.5.5` | direct | `Apache-2.0 OR MIT` |
| `tauri-runtime` | `2.13.1` | transitive | `Apache-2.0 OR MIT` |
| `tauri-runtime-wry` | `2.14.0` | transitive | `Apache-2.0 OR MIT` |
| `tauri-utils` | `2.11.1` | transitive | `Apache-2.0 OR MIT` |
| `tauri-winres` | `0.3.7` | transitive | `MIT` |
| `tempfile` | `3.27.0` | transitive | `MIT OR Apache-2.0` |
| `tendril` | `0.5.1` | transitive | `MIT OR Apache-2.0` |
| `termcolor` | `1.4.1` | transitive | `Unlicense OR MIT` |
| `thiserror` | `1.0.69` | transitive | `MIT OR Apache-2.0` |
| `thiserror` | `2.0.24` | direct | `MIT OR Apache-2.0` |
| `thiserror-impl` | `1.0.69` | transitive | `MIT OR Apache-2.0` |
| `thiserror-impl` | `2.0.24` | transitive | `MIT OR Apache-2.0` |
| `time` | `0.3.55` | transitive | `MIT OR Apache-2.0` |
| `time-core` | `0.1.9` | transitive | `MIT OR Apache-2.0` |
| `time-macros` | `0.2.32` | transitive | `MIT OR Apache-2.0` |
| `tinystr` | `0.8.5` | transitive | `Unicode-3.0` |
| `tokio` | `1.55.0` | direct | `MIT` |
| `tokio-macros` | `2.7.2` | transitive | `MIT` |
| `tokio-util` | `0.7.20` | transitive | `MIT` |
| `toml` | `1.2.3+spec-1.1.0` | transitive | `MIT OR Apache-2.0` |
| `toml_datetime` | `1.1.3+spec-1.1.0` | transitive | `MIT OR Apache-2.0` |
| `toml_edit` | `0.25.22+spec-1.1.0` | transitive | `MIT OR Apache-2.0` |
| `toml_parser` | `1.1.7+spec-1.1.0` | transitive | `MIT OR Apache-2.0` |
| `toml_writer` | `1.2.0+spec-1.1.0` | transitive | `MIT OR Apache-2.0` |
| `tower` | `0.5.3` | transitive | `MIT` |
| `tower-http` | `0.6.11` | transitive | `MIT` |
| `tower-layer` | `0.3.3` | transitive | `MIT` |
| `tower-service` | `0.3.3` | transitive | `MIT` |
| `tracing` | `0.1.45` | transitive | `MIT` |
| `tracing-attributes` | `0.1.32` | transitive | `MIT` |
| `tracing-core` | `0.1.37` | transitive | `MIT` |
| `tract-core` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-data` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-extra` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-hir` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-linalg` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-nnef` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `tract-onnx` | `0.23.12` | direct | `MIT OR Apache-2.0` |
| `tract-onnx-opl` | `0.23.12` | transitive | `MIT OR Apache-2.0` |
| `transpose` | `0.2.3` | transitive | `MIT OR Apache-2.0` |
| `tray-icon` | `0.27.0` | transitive | `MIT OR Apache-2.0` |
| `try-lock` | `0.2.5` | transitive | `MIT` |
| `ts-rs` | `12.0.1` | direct | `MIT` |
| `ts-rs-macros` | `12.0.1` | transitive | `MIT` |
| `typed-path` | `0.13.0` | transitive | `MIT OR Apache-2.0` |
| `typeid` | `1.0.3` | transitive | `MIT OR Apache-2.0` |
| `typenum` | `1.20.1` | transitive | `MIT OR Apache-2.0` |
| `uds_windows` | `1.2.1` | transitive | `MIT` |
| `unarray` | `0.1.4` | transitive | `MIT OR Apache-2.0` |
| `unicode-ident` | `1.0.27` | transitive | `(MIT OR Apache-2.0) AND Unicode-3.0` |
| `unicode-segmentation` | `1.14.0` | transitive | `MIT OR Apache-2.0` |
| `url` | `2.5.9` | transitive | `MIT OR Apache-2.0` |
| `urlpattern` | `0.6.0` | transitive | `MIT` |
| `utf8_iter` | `1.1.0` | transitive | `Apache-2.0 OR MIT` |
| `utf_types` | `1.0.0` | transitive | `Apache-2.0 OR MIT` |
| `uuid` | `1.30.0` | direct | `Apache-2.0 OR MIT` |
| `vcpkg` | `0.2.15` | transitive | `MIT/Apache-2.0` |
| `version-compare` | `0.2.2` | transitive | `MIT` |
| `version_check` | `0.9.5` | transitive | `MIT/Apache-2.0` |
| `vswhom` | `0.1.0` | transitive | `MIT` |
| `vswhom-sys` | `0.1.3` | transitive | `MIT` |
| `wait-timeout` | `0.2.1` | transitive | `MIT/Apache-2.0` |
| `walkdir` | `2.5.1` | transitive | `Unlicense/MIT` |
| `walkdir` | `3.1.1` | transitive | `Unlicense OR MIT` |
| `want` | `0.3.2` | transitive | `MIT` |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | transitive | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `wasip2` | `1.0.4+wasi-0.2.12` | transitive | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `wasm-bindgen` | `0.2.131` | transitive | `MIT OR Apache-2.0` |
| `wasm-bindgen-futures` | `0.4.81` | transitive | `MIT OR Apache-2.0` |
| `wasm-bindgen-macro` | `0.2.131` | transitive | `MIT OR Apache-2.0` |
| `wasm-bindgen-macro-support` | `0.2.131` | transitive | `MIT OR Apache-2.0` |
| `wasm-bindgen-shared` | `0.2.131` | transitive | `MIT OR Apache-2.0` |
| `wasm-streams` | `0.5.0` | transitive | `MIT OR Apache-2.0` |
| `web-sys` | `0.3.108` | transitive | `MIT OR Apache-2.0` |
| `web-time` | `1.1.0` | transitive | `MIT OR Apache-2.0` |
| `web_atoms` | `0.3.0` | transitive | `MIT OR Apache-2.0` |
| `webkit2gtk` | `3.1.0` | transitive | `MIT` |
| `webkit2gtk-sys` | `3.1.0` | transitive | `MIT` |
| `webview2-com` | `0.39.1` | transitive | `MIT` |
| `webview2-com-macros` | `0.8.1` | transitive | `MIT` |
| `webview2-com-sys` | `0.39.1` | transitive | `MIT` |
| `winapi` | `0.3.9` | transitive | `MIT/Apache-2.0` |
| `winapi-i686-pc-windows-gnu` | `0.4.0` | transitive | `MIT/Apache-2.0` |
| `winapi-util` | `0.1.11` | transitive | `Unlicense OR MIT` |
| `winapi-x86_64-pc-windows-gnu` | `0.4.0` | transitive | `MIT/Apache-2.0` |
| `window-vibrancy` | `0.8.1` | transitive | `Apache-2.0 OR MIT` |
| `windows` | `0.62.2` | transitive | `MIT OR Apache-2.0` |
| `windows-collections` | `0.3.2` | transitive | `MIT OR Apache-2.0` |
| `windows-core` | `0.62.2` | transitive | `MIT OR Apache-2.0` |
| `windows-future` | `0.3.2` | transitive | `MIT OR Apache-2.0` |
| `windows-implement` | `0.60.2` | transitive | `MIT OR Apache-2.0` |
| `windows-interface` | `0.59.3` | transitive | `MIT OR Apache-2.0` |
| `windows-link` | `0.101.0` | transitive | `MIT OR Apache-2.0` |
| `windows-link` | `0.2.1` | transitive | `MIT OR Apache-2.0` |
| `windows-numerics` | `0.3.1` | transitive | `MIT OR Apache-2.0` |
| `windows-result` | `0.4.1` | transitive | `MIT OR Apache-2.0` |
| `windows-strings` | `0.5.1` | transitive | `MIT OR Apache-2.0` |
| `windows-sys` | `0.101.0` | direct | `MIT OR Apache-2.0` |
| `windows-sys` | `0.45.0` | transitive | `MIT OR Apache-2.0` |
| `windows-sys` | `0.61.2` | transitive | `MIT OR Apache-2.0` |
| `windows-targets` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows-threading` | `0.2.1` | transitive | `MIT OR Apache-2.0` |
| `windows-version` | `0.1.7` | transitive | `MIT OR Apache-2.0` |
| `windows_aarch64_gnullvm` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_aarch64_msvc` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_i686_gnu` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_i686_msvc` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_x86_64_gnu` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_x86_64_gnullvm` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `windows_x86_64_msvc` | `0.42.2` | transitive | `MIT OR Apache-2.0` |
| `winnow` | `1.0.5` | transitive | `MIT` |
| `winreg` | `0.56.0` | transitive | `MIT` |
| `wit-bindgen` | `0.57.1` | transitive | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` |
| `writeable` | `0.6.4` | transitive | `Unicode-3.0` |
| `wry` | `0.58.2` | transitive | `Apache-2.0 OR MIT` |
| `x11` | `2.21.0` | transitive | `MIT` |
| `x11-dl` | `2.21.0` | transitive | `MIT` |
| `xattr` | `1.7.0` | transitive | `MIT OR Apache-2.0` |
| `yoke` | `0.8.4` | transitive | `Unicode-3.0` |
| `yoke-derive` | `0.8.4` | transitive | `Unicode-3.0` |
| `zbus` | `5.19.1` | transitive | `MIT` |
| `zbus_macros` | `5.19.1` | transitive | `MIT` |
| `zbus_names` | `4.3.5` | transitive | `MIT` |
| `zcheapstr` | `1.4.0` | transitive | `MIT` |
| `zerocopy` | `0.8.66` | transitive | `BSD-2-Clause OR Apache-2.0 OR MIT` |
| `zerocopy-derive` | `0.8.66` | transitive | `BSD-2-Clause OR Apache-2.0 OR MIT` |
| `zerofrom` | `0.1.8` | transitive | `Unicode-3.0` |
| `zerofrom-derive` | `0.1.8` | transitive | `Unicode-3.0` |
| `zeroize` | `1.9.2` | transitive | `Apache-2.0 OR MIT` |
| `zeroize_derive` | `1.5.0` | transitive | `Apache-2.0 OR MIT` |
| `zerotrie` | `0.2.5` | transitive | `Unicode-3.0` |
| `zerovec` | `0.11.9` | transitive | `Unicode-3.0` |
| `zerovec-derive` | `0.11.7` | transitive | `Unicode-3.0` |
| `zip` | `9.10.1` | direct | `MIT` |
| `zlib-rs` | `0.6.10` | transitive | `Zlib` |
| `zmij` | `1.0.23` | transitive | `MIT` |
| `zune-core` | `0.5.6` | transitive | `MIT OR Apache-2.0 OR Zlib` |
| `zune-jpeg` | `0.5.19` | transitive | `MIT OR Apache-2.0 OR Zlib` |
| `zvariant` | `5.15.1` | transitive | `MIT` |
| `zvariant_derive` | `5.15.1` | transitive | `MIT` |
| `zvariant_utils` | `4.2.0` | transitive | `MIT` |

## 4. npm Packages (`package-lock.json`, 233 packages)

### Licence Summary (npm)

| Licence Expression | Count |
|---|---:|
| `MIT` | 142 |
| `Apache-2.0` | 30 |
| `Apache-2.0 OR MIT` | 13 |
| `ISC` | 13 |
| `MIT OR Apache-2.0` | 12 |
| `MPL-2.0` | 12 |
| `BSD-2-Clause` | 4 |
| `BSD-3-Clause` | 3 |
| `BlueOak-1.0.0` | 2 |
| `GPL-3.0-or-later` | 1 |
| `MIT AND ISC AND BSD-3-Clause` | 1 |

### Full npm Package Inventory

| Package | Version | Scope | Licence |
|---|---|---|---|
| `@babel/code-frame` | `7.29.20` | transitive-dev | `MIT` |
| `@babel/helper-validator-identifier` | `7.29.20` | transitive-dev | `MIT` |
| `@babel/runtime` | `7.29.20` | transitive-dev | `MIT` |
| `@biomejs/biome` | `2.6.12` | direct-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-android-arm64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-android-x64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-darwin-arm64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-darwin-x64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-linux-arm64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-linux-arm64-musl` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-linux-x64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-linux-x64-musl` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-win32-arm64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@biomejs/cli-win32-x64` | `2.6.12` | transitive-dev | `MIT OR Apache-2.0` |
| `@exodus/bytes` | `1.16.0` | transitive-dev | `MIT` |
| `@jridgewell/resolve-uri` | `3.1.3` | transitive-dev | `MIT` |
| `@jridgewell/sourcemap-codec` | `1.6.0` | transitive-dev | `MIT` |
| `@jridgewell/trace-mapping` | `0.3.31` | transitive-dev | `MIT` |
| `@lichess-org/chessground` | `10.5.0` | direct-prod | `GPL-3.0-or-later` |
| `@noble/ciphers` | `2.5.0` | transitive-prod | `MIT` |
| `@noble/hashes` | `2.5.1` | transitive-prod | `MIT` |
| `@oxc-project/types` | `0.164.0` | transitive-dev | `MIT` |
| `@pdfmake/svg-to-pdfkit` | `0.2.0` | transitive-prod | `MIT` |
| `@reduxjs/toolkit` | `2.17.0` | transitive-prod | `MIT` |
| `@rolldown/binding-android-arm-eabi` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-android-arm64` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-darwin-arm64` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-darwin-x64` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-freebsd-x64` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-arm-gnueabihf` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-arm64-gnu` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-arm64-musl` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-ppc64-gnu` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-s390x-gnu` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-x64-gnu` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-linux-x64-musl` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-openharmony-arm64` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-wasm32-wasi` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-win32-arm64-msvc` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/binding-win32-x64-msvc` | `1.6.0` | transitive-dev | `MIT` |
| `@rolldown/pluginutils` | `1.1.2` | transitive-dev | `MIT` |
| `@standard-schema/spec` | `1.1.0` | transitive-prod | `MIT` |
| `@standard-schema/utils` | `0.3.0` | transitive-prod | `MIT` |
| `@tauri-apps/api` | `2.13.0` | direct-prod | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli` | `2.13.1` | direct-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-darwin-arm64` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-darwin-x64` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-arm-gnueabihf` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-arm64-gnu` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-arm64-musl` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-riscv64-gnu` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-x64-gnu` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-linux-x64-musl` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-win32-arm64-msvc` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-win32-ia32-msvc` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/cli-win32-x64-msvc` | `2.13.1` | transitive-dev | `Apache-2.0 OR MIT` |
| `@tauri-apps/plugin-dialog` | `2.9.0` | direct-prod | `MIT OR Apache-2.0` |
| `@testing-library/dom` | `10.4.2` | transitive-dev | `MIT` |
| `@testing-library/react` | `16.3.3` | direct-dev | `MIT` |
| `@types/aria-query` | `5.0.4` | transitive-dev | `MIT` |
| `@types/chai` | `5.2.3` | transitive-dev | `MIT` |
| `@types/d3-array` | `3.2.2` | transitive-prod | `MIT` |
| `@types/d3-color` | `3.1.3` | transitive-prod | `MIT` |
| `@types/d3-ease` | `3.0.2` | transitive-prod | `MIT` |
| `@types/d3-interpolate` | `3.0.4` | transitive-prod | `MIT` |
| `@types/d3-path` | `3.1.1` | transitive-prod | `MIT` |
| `@types/d3-scale` | `4.0.9` | transitive-prod | `MIT` |
| `@types/d3-shape` | `3.2.0` | transitive-prod | `MIT` |
| `@types/d3-time` | `3.0.4` | transitive-prod | `MIT` |
| `@types/d3-timer` | `3.0.2` | transitive-prod | `MIT` |
| `@types/deep-eql` | `4.0.2` | transitive-dev | `MIT` |
| `@types/estree` | `1.0.11` | transitive-dev | `MIT` |
| `@types/node` | `26.6.12` | transitive-dev | `MIT` |
| `@types/pdfkit` | `0.17.7` | transitive-dev | `MIT` |
| `@types/pdfmake` | `0.3.6` | direct-dev | `MIT` |
| `@types/react` | `19.3.4` | direct-dev | `MIT` |
| `@types/react-dom` | `19.3.0` | direct-dev | `MIT` |
| `@typescript/typescript-aix-ppc64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-android-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-darwin-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-darwin-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-freebsd-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-freebsd-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-arm` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-loong64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-mips64el` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-ppc64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-riscv64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-s390x` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-linux-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-netbsd-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-netbsd-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-openbsd-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-openbsd-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-sunos-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-win32-arm64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@typescript/typescript-win32-x64` | `7.1.2` | transitive-dev | `Apache-2.0` |
| `@vitejs/plugin-react` | `6.4.0` | direct-dev | `MIT` |
| `@vitest/mocker` | `5.1.2` | transitive-dev | `MIT` |
| `@vitest/spy` | `5.1.2` | transitive-dev | `MIT` |
| `ansi-regex` | `5.0.1` | transitive-dev | `MIT` |
| `ansi-styles` | `5.2.0` | transitive-dev | `MIT` |
| `aria-query` | `5.3.0` | transitive-dev | `Apache-2.0` |
| `assertion-error` | `2.0.1` | transitive-dev | `MIT` |
| `bcp-47` | `3.0.1` | transitive-dev | `MIT` |
| `bcp-47-match` | `3.0.0` | transitive-dev | `MIT` |
| `bmp-js` | `0.1.0` | transitive-prod | `MIT` |
| `brotli` | `2.2.0` | transitive-prod | `MIT` |
| `chai` | `6.3.0` | transitive-dev | `MIT` |
| `character-entities` | `2.0.2` | transitive-dev | `MIT` |
| `chess.js` | `1.4.0` | direct-prod | `BSD-2-Clause` |
| `csstype` | `3.2.4` | transitive-prod | `MIT` |
| `d3-array` | `3.2.5` | transitive-prod | `ISC` |
| `d3-color` | `3.1.1` | transitive-prod | `ISC` |
| `d3-ease` | `3.0.2` | transitive-prod | `BSD-3-Clause` |
| `d3-format` | `3.1.3` | transitive-prod | `ISC` |
| `d3-interpolate` | `3.0.2` | transitive-prod | `ISC` |
| `d3-path` | `3.1.1` | transitive-prod | `ISC` |
| `d3-scale` | `4.0.3` | transitive-prod | `ISC` |
| `d3-shape` | `3.2.1` | transitive-prod | `ISC` |
| `d3-time` | `3.1.1` | transitive-prod | `ISC` |
| `d3-time-format` | `4.1.1` | transitive-prod | `ISC` |
| `d3-timer` | `3.0.2` | transitive-prod | `ISC` |
| `data-urls` | `8.0.0` | transitive-dev | `MIT` |
| `decimal.js` | `10.6.0` | transitive-dev | `MIT` |
| `decimal.js-light` | `2.5.1` | transitive-prod | `MIT` |
| `dequal` | `2.0.3` | transitive-dev | `MIT` |
| `detect-libc` | `2.1.2` | transitive-dev | `Apache-2.0` |
| `dfa` | `2.0.0` | transitive-prod | `MIT` |
| `dom-accessibility-api` | `0.5.16` | transitive-dev | `MIT` |
| `entities` | `9.0.0` | transitive-dev | `BSD-2-Clause` |
| `es-module-lexer` | `2.3.2` | transitive-dev | `MIT` |
| `es-toolkit` | `1.54.0` | transitive-prod | `MIT` |
| `estree-walker` | `3.0.3` | transitive-dev | `MIT` |
| `eventemitter3` | `5.0.4` | transitive-prod | `MIT` |
| `expect-type` | `1.4.0` | transitive-dev | `Apache-2.0` |
| `fdir` | `6.5.0` | transitive-dev | `MIT` |
| `fflate` | `0.8.4` | transitive-prod | `MIT` |
| `fontkit` | `3.1.1` | transitive-prod | `MIT` |
| `fsevents` | `2.3.3` | transitive-dev | `MIT` |
| `html-encoding-sniffer` | `7.0.0` | transitive-dev | `MIT` |
| `idb-keyval` | `6.3.0` | transitive-prod | `Apache-2.0` |
| `immer` | `11.2.26` | transitive-prod | `MIT` |
| `internmap` | `2.0.3` | transitive-prod | `ISC` |
| `is-alphabetical` | `2.0.1` | transitive-dev | `MIT` |
| `is-alphanumerical` | `2.0.1` | transitive-dev | `MIT` |
| `is-decimal` | `2.0.1` | transitive-dev | `MIT` |
| `is-potential-custom-element-name` | `1.0.1` | transitive-dev | `MIT` |
| `is-url` | `1.2.4` | transitive-prod | `MIT` |
| `js-tokens` | `4.0.0` | transitive-dev | `MIT` |
| `jsdom` | `31.3.0` | direct-dev | `MIT` |
| `lightningcss` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-android-arm64` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-darwin-arm64` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-darwin-x64` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-freebsd-x64` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-linux-arm-gnueabihf` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-linux-arm64-gnu` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-linux-arm64-musl` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-linux-x64-gnu` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-linux-x64-musl` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-win32-arm64-msvc` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `lightningcss-win32-x64-msvc` | `1.33.0` | transitive-dev | `MPL-2.0` |
| `linebreak` | `2.2.0` | transitive-prod | `MIT` |
| `lru-cache` | `11.6.6` | transitive-dev | `BlueOak-1.0.0` |
| `lz-string` | `1.5.0` | transitive-dev | `MIT` |
| `magic-string` | `1.5.3` | transitive-dev | `MIT` |
| `nanoid` | `3.3.20` | transitive-dev | `MIT` |
| `napi-windows-process-start-time` | `0.1.0` | transitive-dev | `MIT` |
| `node-fetch` | `2.7.0` | transitive-prod | `MIT` |
| `obug` | `3.0.0` | transitive-dev | `MIT` |
| `opencollective-postinstall` | `2.0.3` | transitive-prod | `MIT` |
| `parse5` | `8.1.1` | transitive-dev | `MIT` |
| `parse5-parser-stream` | `8.1.1` | transitive-dev | `MIT` |
| `pdfkit` | `0.21.0` | transitive-prod | `MIT` |
| `pdfmake` | `0.3.16` | direct-prod | `MIT` |
| `picocolors` | `1.1.1` | transitive-dev | `ISC` |
| `picomatch` | `4.0.7` | transitive-dev | `MIT` |
| `png-js` | `3.2.0` | transitive-prod | `MIT` |
| `postcss` | `8.5.35` | transitive-dev | `MIT` |
| `pretty-format` | `27.5.1` | transitive-dev | `MIT` |
| `punycode` | `2.3.1` | transitive-dev | `MIT` |
| `react` | `19.3.1` | direct-prod | `MIT` |
| `react-dom` | `19.3.1` | direct-prod | `MIT` |
| `react-is` | `17.0.2` | transitive-dev | `MIT` |
| `react-is` | `19.3.1` | direct-prod | `MIT` |
| `react-redux` | `9.3.3` | transitive-prod | `MIT` |
| `recharts` | `3.11.3` | direct-prod | `MIT` |
| `redux` | `5.0.1` | transitive-prod | `MIT` |
| `redux-thunk` | `3.1.0` | transitive-prod | `MIT` |
| `regenerator-runtime` | `0.13.11` | transitive-prod | `MIT` |
| `reselect` | `5.2.0` | transitive-prod | `MIT` |
| `reselect` | `5.4.0` | transitive-prod | `MIT` |
| `restructure` | `3.0.2` | transitive-prod | `MIT` |
| `rolldown` | `1.6.0` | transitive-dev | `MIT` |
| `sax` | `1.8.1` | transitive-prod | `BlueOak-1.0.0` |
| `saxes` | `6.0.0` | transitive-dev | `ISC` |
| `scheduler` | `0.28.0` | transitive-prod | `MIT` |
| `source-map-js` | `1.3.0` | transitive-dev | `BSD-3-Clause` |
| `std-env` | `4.3.0` | transitive-dev | `MIT` |
| `tesseract.js` | `7.0.0` | direct-prod | `Apache-2.0` |
| `tesseract.js-core` | `7.0.0` | direct-prod | `Apache-2.0` |
| `tiny-invariant` | `1.3.3` | transitive-prod | `MIT` |
| `tinybench` | `6.2.6` | transitive-dev | `MIT` |
| `tinyexec` | `1.6.0` | transitive-dev | `MIT` |
| `tinyglobby` | `0.2.17` | transitive-dev | `MIT` |
| `tldts` | `7.6.10` | transitive-dev | `MIT` |
| `tldts-core` | `7.6.10` | transitive-dev | `MIT` |
| `tough-cookie` | `6.1.1` | transitive-dev | `BSD-3-Clause` |
| `tr46` | `0.0.3` | transitive-prod | `MIT` |
| `tr46` | `7.0.0` | transitive-dev | `MIT` |
| `typescript` | `7.1.2` | direct-dev | `Apache-2.0` |
| `undici` | `8.14.1` | transitive-dev | `MIT` |
| `undici-types` | `8.9.0` | transitive-dev | `MIT` |
| `unicode-properties` | `2.0.2` | transitive-prod | `MIT` |
| `unicode-trie` | `3.0.0` | transitive-prod | `MIT` |
| `use-sync-external-store` | `1.7.0` | transitive-prod | `MIT` |
| `victory-vendor` | `38.2.1` | transitive-prod | `MIT AND ISC AND BSD-3-Clause` |
| `vite` | `8.4.6` | direct-dev | `MIT` |
| `vitest` | `5.1.2` | direct-dev | `MIT` |
| `w3c-xmlserializer` | `6.0.0` | transitive-dev | `MIT` |
| `wasm-feature-detect` | `1.10.1` | transitive-prod | `Apache-2.0` |
| `webidl-conversions` | `3.0.1` | transitive-prod | `BSD-2-Clause` |
| `webidl-conversions` | `8.0.1` | transitive-dev | `BSD-2-Clause` |
| `whatwg-mimetype` | `5.0.0` | transitive-dev | `MIT` |
| `whatwg-url` | `17.3.2` | transitive-dev | `MIT` |
| `whatwg-url` | `5.0.0` | transitive-prod | `MIT` |
| `why-is-node-running` | `3.2.1` | transitive-dev | `MIT` |
| `xml-name-validator` | `5.0.0` | transitive-dev | `Apache-2.0` |
| `xmlchars` | `2.2.0` | transitive-dev | `MIT` |
| `xmldoc` | `2.0.3` | transitive-prod | `MIT` |
| `zlibjs` | `0.3.1` | transitive-prod | `MIT` |
