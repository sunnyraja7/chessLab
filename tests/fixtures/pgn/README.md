# PGN Test Fixtures (`tests/fixtures/pgn/`)

All valid standard-chess games and variations in this directory were verified move-by-move against full legal chess rules (castling, en passant, pins, promotions, check/checkmate SAN suffixes, and `SetUp`/`FEN` legality) using a pure-Python validator. Unsupported-variant games and intentionally malformed games in `mixed_with_broken.pgn` are explicitly documented below.

## Inventory

| File | Encoding | Games | Purpose & Contents |
|---|---|---:|---|
| `chesscom_sample.pgn` | UTF-8 | 7 | Realistic Chess.com export: rapid `600+0` (G1, Fried Liver mate `14. Bb5#` with `[%clk]`, `[%eval]`, comments, NAGs `$1`/`$2`/`$4`/`$6`, nested RAVs), blitz `180+2` (G2, increments, castling, endgame), daily `1/86400` (G3, **with** `[%clk]` tags so F7 daily exclusion must key on time control), 12-level nested legal RAV stress game (G4), `SetUp`/`FEN` back-rank mate (G5), unsupported `[Variant "Crazyhouse"]` with drop move `P@e5` (G6), and French Defense `0-1` (G7). |
| `lichess_sample.pgn` | UTF-8 | 5 | Realistic Lichess export: `[Site "https://lichess.org/..."]`, `[UTCDate]`, `[UTCTime]`, `[WhiteRatingDiff]`/`[BlackRatingDiff]`, `[%eval]`, `[%clk]`, NAGs, RAVs (G1 Berlin), en passant `3. exf6` (G2), `SetUp`/`FEN` under-promotion knight fork `1. f8=N+` with sibling `=Q` and `=R` RAVs (G3), opposite-side castling `O-O` vs `O-O-O` draw (G4), and unfinished `*` game (G5). |
| `utf8_bom.pgn` | UTF-8 with BOM (`EF BB BF`) | 3 | Leading UTF-8 BOM + non-ASCII player names, sites, and comments (`Carlsen, Magnus`, `Nepomniachtchi, Ian`, `Duda, Jan-Krzysztof`, `Liren, Ding`, `André Moreau`, `München`, `Łódź`, `Zürich`, `Reykjavík`, `Müller, Jürgen`). |
| `windows_1252.pgn` | Windows-1252 (`cp1252`) | 2 | Genuine non-UTF-8 Windows-1252 bytes (`0xE9` `é`, `0xFC` `ü`, `0xE4` `ä`, `0xF6` `ö`, `0xDF` `ß`, `0x97` `—`, `0x93`/`0x94` `“”`, `0x80` `€`) to test UTF-8→Windows-1252 decoding fallback. Fails strict UTF-8 decoding with `UnicodeDecodeError`; decodes cleanly as `cp1252`. |
| `mixed_with_broken.pgn` | UTF-8 | 11 | Batch resilience test: G1/G3/G5/G7/G9/G11 valid standard games; G2 illegal move (`3... Qxe4`); G4 invalid FEN (White pawn on rank 8 `e8`); G6 unclosed brace comment (`{...`); G8 missing move token (`3. 3... Bc5`); G10 legal 25-level nested variation stress game. **Parser note:** streaming recovery from G6 (unclosed `{`) depends on whether the parser resyncs at blank-line/`[Event` boundaries or fails to EOF. |
| `duplicates_and_variants.pgn` | UTF-8 | 6 | Part 3.3 duplicate & variant matrix (base Legal's Trap miniature): G1 base; G2 exact duplicate (same `moves_hash`, `identity_hash`, `content_hash`); G3 same `identity_hash`, modified clocks/comments/RAV (different `content_hash`); G4 same `moves_hash` only (different players/date/UTC time/site); G5 `[Variant "Crazyhouse"]` (`N@d4`); G6 `[Variant "Chess960"]` (custom FEN with non-standard king/rook castling rights). |
| `batch_1000.pgn` | UTF-8 | 1,000 | Deterministic streaming-import performance fixture (608,531 bytes; 30,538 plies; 1,000 unique `moves_hash` values; 5 checkmates). Generated from 40 standard opening trunks extended via seeded PRNG (`random.Random(20261226)`) picking weighted legal moves (preferring castling, captures, development, central play, promotions), mixed time controls (`600+0`, `300+3`, `180+2`, `900+10`, `1/86400`), Chess.com/Lichess headers, `[%clk]` tags on non-daily games where `idx % 3 == 0`, and `*` results on `idx % 50 == 0`. Every game was validated strictly with canonical SAN (`+`/`#`). |
| `deep_nesting_dos.pgn` | UTF-8 | 2 | Part 15.1 stack-overflow safety fixture: G1 has **150 levels** of legal nested recursive variations (`(` ... `)`); G2 is a normal legal Scholar's Mate recovery game. Parsers must enforce a maximum nesting depth and fail/cap safely without overflowing the stack. |
| `repertoire_sample.pgn` | UTF-8 | 2 | Part 3.8 (F1) repertoire fixture with `$1` preferred moves, notes, variations, and verified transpositions: White `1.e4` transposes into `r1bqkb1r/pppp1ppp/2n2n2/4p3/2B1P3/2N2N2/PPPP1PPP/R1BQK2R b KQkq -`; Black vs `1.d4` transposes (after move 4 clears the en passant square) into `rnbqkb1r/ppp2ppp/4pn2/3p4/2PP4/2N2N2/PP2PPPP/R1BQKB1R b KQkq -`. |

## Duplicate Hashes (`duplicates_and_variants.pgn`)

Formula per `docs/SPEC.md` Part 3.3 (`moves_hash = SHA-256(start_fen + "\n" + space-joined UCI mainline)`, `identity_hash = SHA-256(moves_hash, lower-cased white, lower-cased black, Date, UTCTime, Result, Site)`):

- **G1 / G2 / G3** `moves_hash`: `2a7fd43bc382a0ee2478c975a544df5a892660b861df77c4a8d149bd4a54a15e`
- **G1 / G2 / G3** `identity_hash`: `f961d613cc87d71c4c61e9a158b820c79a7ed890e06dc06437eb6e917491a0a1`
- **G4** `moves_hash`: `2a7fd43bc382a0ee2478c975a544df5a892660b861df77c4a8d149bd4a54a15e` (matches G1–G3)
- **G4** `identity_hash`: `9f0e0e2efbf5d1d2794b0758f024755b9ad0a1ebc1404b2a41ce1ed74a2815a6` (distinct from G1–G3)

*(Note: exact separator format for `identity_hash`/`moves_hash` in Rust tests may differ slightly — tests should compare equality/inequality across G1–G4 rather than hardcoding the literal hex strings unless matching this exact delimiter.)*

## Regeneration & Verification Note

Generated and strictly validated in Python 3.12 with a zero-dependency legal chess + SAN/PGN validator (`perft` verified on startpos depth 3 = 8,902, Kiwipete depth 2 = 2,039, Position 3 depth 3 = 2,812, and pinned en passant rejection on `8/8/8/8/k2Pp2Q/8/8/3K4 b - d3 0 1`). No external binaries or Python packages are required to consume these fixtures.
