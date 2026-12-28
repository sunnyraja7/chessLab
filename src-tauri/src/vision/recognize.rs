// SPDX-License-Identifier: GPL-3.0-or-later

//! Thirteen-class piece template matcher, start-position theme calibration,
//! orientation inference, and uncertainty flagging.

use image::RgbImage;
use serde::{Deserialize, Serialize};
use shakmaty::{Board, Color, File, Rank, Square};
use ts_rs::TS;

use super::board_detect::extract_square_crops;
use super::error::VisionError;
use super::types::{DEFAULT_CONFIDENCE_THRESHOLD, PieceClass};

/// Feature grid width/height sampled inside each `64×64` square crop (2× downsampled inner `[4..60]²`).
const FEAT_DIM: usize = 28;
const FEAT_LEN: usize = FEAT_DIM * FEAT_DIM;
const INNER_MARGIN: usize = 4;

/// Origin of the active template bank.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "snake_case")]
pub enum TemplateSource {
    CalibratedStartpos,
    DefaultHeuristic,
}

/// Extracted background-normalized cell feature descriptor.
#[derive(Debug, Clone)]
struct CellDescriptor {
    bg_rgb: [f64; 3],
    gx: Vec<f32>,
    gy: Vec<f32>,
    dark: Vec<f32>,
    fg_dist: Vec<f32>,
    edge_energy: f64,
    dark_energy: f64,
}

/// Per-square prediction returned by the template matcher.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct SquareRecognition {
    /// Visual row index `0..8` (0 = top of screenshot).
    pub visual_row: usize,
    /// Visual column index `0..8` (0 = left of screenshot).
    pub visual_col: usize,
    pub class: PieceClass,
    pub confidence: f64,
    pub second_best_class: PieceClass,
    pub second_best_score: f64,
    pub needs_review: bool,
}

/// Inferred board orientation. Per `docs/SPEC.md` Parts 8.2/8.3, user confirmation is mandatory.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, TS)]
pub struct OrientationEstimate {
    pub white_bottom: bool,
    pub confidence: f64,
    pub needs_orientation_confirmation: bool,
}

/// Full recognition output for one warped chess board image.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, TS)]
pub struct BoardRecognition {
    pub template_source: TemplateSource,
    pub squares: Vec<SquareRecognition>,
    pub orientation: OrientationEstimate,
    /// 8-rank piece placement string (no side-to-move/castling claims invented).
    pub placement: String,
    /// Visual square indices `(row, col)` whose confidence fell below the review threshold.
    pub low_confidence_squares: Vec<(usize, usize)>,
    pub confidence_threshold: f64,
}

/// Thirteen-class template bank supporting start-position theme calibration and default fallback.
#[derive(Debug, Clone)]
pub struct TemplateBank {
    source: TemplateSource,
    light_empty_rgb: [f64; 3],
    dark_empty_rgb: [f64; 3],
    empty_edge_baseline: f64,
    empty_dark_baseline: f64,
    /// Indexed by `PieceClass::index()` (`1..13` are pieces; slot `0` unused).
    piece_templates: [Option<CellDescriptor>; 13],
}

impl TemplateBank {
    /// Calibrates exact 13-class templates (light/dark empty + 12 pieces) from a warped
    /// `512×512` screenshot of the standard starting position in the user's own theme.
    ///
    /// Handles both White-at-bottom and Black-at-bottom orientations automatically and picks
    /// unhighlighted duplicates whenever repeated pieces (pawns, rooks, knights, bishops)
    /// carry a highlight or selection tint.
    pub fn calibrate_from_startpos(warped_board: &RgbImage) -> Result<Self, VisionError> {
        let crops = extract_square_crops(warped_board)?;
        let descriptors: Vec<CellDescriptor> = crops.iter().map(extract_cell_features).collect();

        // Infer orientation directly from startpos back-ranks (black pieces carry far more dark fill).
        let white_bottom = infer_startpos_white_bottom(&descriptors)?;

        // Learn unhighlighted light & dark empty square RGBs from ranks 3..=6 (visual rows 2..=5).
        let mut light_rgbs = Vec::with_capacity(16);
        let mut dark_rgbs = Vec::with_capacity(16);
        let mut empty_edges = Vec::with_capacity(32);
        let mut empty_darks = Vec::with_capacity(32);

        for row in 2..=5usize {
            for col in 0..8usize {
                let d = &descriptors[row * 8 + col];
                if (row + col) % 2 == 0 {
                    light_rgbs.push(d.bg_rgb);
                } else {
                    dark_rgbs.push(d.bg_rgb);
                }
                empty_edges.push(d.edge_energy);
                empty_darks.push(d.dark_energy);
            }
        }

        let light_empty_rgb = median_rgb(&light_rgbs);
        let dark_empty_rgb = median_rgb(&dark_rgbs);
        let empty_edge_baseline = percentile_f64(&mut empty_edges, 0.75).max(0.01);
        let empty_dark_baseline = percentile_f64(&mut empty_darks, 0.75).max(0.005);

        // Startpos coordinates mapped into visual (row, col).
        let mut candidates: [Vec<usize>; 13] = std::array::from_fn(|_| Vec::new());
        let standard_back_rank = [
            (PieceClass::WhiteRook, PieceClass::BlackRook),
            (PieceClass::WhiteKnight, PieceClass::BlackKnight),
            (PieceClass::WhiteBishop, PieceClass::BlackBishop),
            (PieceClass::WhiteQueen, PieceClass::BlackQueen),
            (PieceClass::WhiteKing, PieceClass::BlackKing),
            (PieceClass::WhiteBishop, PieceClass::BlackBishop),
            (PieceClass::WhiteKnight, PieceClass::BlackKnight),
            (PieceClass::WhiteRook, PieceClass::BlackRook),
        ];

        for (file_idx, (white_piece, black_piece)) in standard_back_rank.iter().enumerate() {
            let (wr1, wr2, br8, br7, col) = if white_bottom {
                (7usize, 6usize, 0usize, 1usize, file_idx)
            } else {
                (0usize, 1usize, 7usize, 6usize, 7 - file_idx)
            };
            candidates[white_piece.index()].push(wr1 * 8 + col);
            candidates[black_piece.index()].push(br8 * 8 + col);
            candidates[PieceClass::WhitePawn.index()].push(wr2 * 8 + col);
            candidates[PieceClass::BlackPawn.index()].push(br7 * 8 + col);
        }

        let mut piece_templates: [Option<CellDescriptor>; 13] = std::array::from_fn(|_| None);
        for class in PieceClass::ALL.iter().copied().skip(1) {
            let indices = &candidates[class.index()];
            if indices.is_empty() {
                return Err(VisionError::CalibrationFailed {
                    reason: format!("no startpos square mapped for {}", class.code()),
                });
            }
            // Prefer squares whose border matches the unhighlighted light/dark theme color
            // AND avoid coordinate-labeled edges (`col == 0` or `row == 7`) when duplicates exist.
            let mut scored: Vec<(usize, f64)> = indices
                .iter()
                .map(|&idx| {
                    let row = idx / 8;
                    let col = idx % 8;
                    let expected_bg = if (row + col) % 2 == 0 {
                        light_empty_rgb
                    } else {
                        dark_empty_rgb
                    };
                    let bg_err = rgb_dist(descriptors[idx].bg_rgb, expected_bg);
                    let coord_penalty = if col == 0 || row == 7 { 12.0 } else { 0.0 };
                    (idx, bg_err + coord_penalty)
                })
                .collect();
            scored.sort_by(|a, b| a.1.total_cmp(&b.1));

            // Keep clean unhighlighted copies (within 25 RGB units of expected square color,
            // falling back to the single best copy when all duplicates are highlighted).
            let best_idx = scored[0].0;
            let best_bg_err = rgb_dist(
                descriptors[best_idx].bg_rgb,
                if ((best_idx / 8) + (best_idx % 8)).is_multiple_of(2) {
                    light_empty_rgb
                } else {
                    dark_empty_rgb
                },
            );
            let clean: Vec<&CellDescriptor> = scored
                .iter()
                .filter_map(|&(idx, _)| {
                    let expected = if ((idx / 8) + (idx % 8)).is_multiple_of(2) {
                        light_empty_rgb
                    } else {
                        dark_empty_rgb
                    };
                    let err = rgb_dist(descriptors[idx].bg_rgb, expected);
                    if err <= (best_bg_err + 18.0).max(25.0) {
                        Some(&descriptors[idx])
                    } else {
                        None
                    }
                })
                .collect();

            let template = if clean.len() >= 2 {
                // Elementwise median of unhighlighted copies suppresses JPEG noise & stray arrows.
                median_descriptor(&clean)
            } else {
                descriptors[best_idx].clone()
            };
            piece_templates[class.index()] = Some(template);
        }

        Ok(Self {
            source: TemplateSource::CalibratedStartpos,
            light_empty_rgb,
            dark_empty_rgb,
            empty_edge_baseline,
            empty_dark_baseline,
            piece_templates,
        })
    }

    /// Builds a zero-dependency heuristic fallback bank using canonical monochrome silhouettes
    /// when no user start-position calibration screenshot was supplied.
    ///
    /// Reports [`TemplateSource::DefaultHeuristic`] and scales confidence conservatively so
    /// uncertain squares reliably trigger `needs_review`.
    #[must_use]
    pub fn from_default_cburnett() -> Self {
        let mut piece_templates: [Option<CellDescriptor>; 13] = std::array::from_fn(|_| None);
        for class in PieceClass::ALL.iter().copied().skip(1) {
            let desc = build_heuristic_piece_template(class);
            piece_templates[class.index()] = Some(desc);
        }
        Self {
            source: TemplateSource::DefaultHeuristic,
            light_empty_rgb: [232.0, 232.0, 214.0],
            dark_empty_rgb: [130.0, 150.0, 120.0],
            empty_edge_baseline: 0.03,
            empty_dark_baseline: 0.015,
            piece_templates,
        }
    }

    /// Returns the source metadata of this template bank.
    #[must_use]
    pub const fn source(&self) -> TemplateSource {
        self.source
    }

    /// Learned unhighlighted light-square RGB color.
    #[must_use]
    pub const fn light_empty_rgb(&self) -> [f64; 3] {
        self.light_empty_rgb
    }

    /// Learned unhighlighted dark-square RGB color.
    #[must_use]
    pub const fn dark_empty_rgb(&self) -> [f64; 3] {
        self.dark_empty_rgb
    }

    /// Recognizes a single `64×64` square crop into one of the 13 classes.
    #[must_use]
    pub fn recognize_square(
        &self,
        crop: &RgbImage,
        visual_row: usize,
        visual_col: usize,
        confidence_threshold: f64,
    ) -> SquareRecognition {
        let desc = extract_cell_features(crop);

        let mut scores = [0.0f64; 13];
        let mut best_piece_sim = 0.0f64;
        let mut best_piece_dark_sim = 0.0f64;
        let mut best_piece_edge_ratio = 0.0f64;
        let mut best_piece_dark_ratio = 0.0f64;

        for class in PieceClass::ALL.iter().copied().skip(1) {
            let Some(tmpl) = &self.piece_templates[class.index()] else {
                continue;
            };
            let (sim, dark_sim, edge_ratio, dark_ratio) = compare_descriptors(&desc, tmpl);
            scores[class.index()] = sim;
            if sim > best_piece_sim {
                best_piece_sim = sim;
                best_piece_dark_sim = dark_sim;
                best_piece_edge_ratio = edge_ratio;
                best_piece_dark_ratio = dark_ratio;
            }
        }

        // Score Empty explicitly so straight arrows or JPEG noise don't masquerade as pieces.
        let empty_score = self.score_empty(
            &desc,
            best_piece_sim,
            best_piece_dark_sim,
            best_piece_edge_ratio,
            best_piece_dark_ratio,
        );
        scores[PieceClass::Empty.index()] = empty_score;

        let mut best_idx = 0usize;
        let mut second_idx = 1usize;
        if scores[1] > scores[0] {
            best_idx = 1;
            second_idx = 0;
        }
        for (idx, &s) in scores.iter().enumerate().skip(2) {
            if s > scores[best_idx] {
                second_idx = best_idx;
                best_idx = idx;
            } else if s > scores[second_idx] {
                second_idx = idx;
            }
        }

        let best_raw = scores[best_idx].clamp(0.0, 1.0);
        let second_raw = scores[second_idx].clamp(0.0, 1.0);
        let margin = (best_raw - second_raw).max(0.0);

        // Combine absolute similarity and separation margin into a calibrated confidence value.
        let mut confidence = if best_idx == PieceClass::Empty.index() {
            best_raw
        } else {
            (0.68 * best_raw + 0.32 * (margin / 0.25).clamp(0.0, 1.0)).clamp(0.0, 1.0)
        };
        if self.source == TemplateSource::DefaultHeuristic {
            // Default procedural silhouettes are less exact than user-calibrated templates.
            confidence *= 0.82;
        }

        SquareRecognition {
            visual_row,
            visual_col,
            class: PieceClass::from_index(best_idx).unwrap_or(PieceClass::Empty),
            confidence,
            second_best_class: PieceClass::from_index(second_idx).unwrap_or(PieceClass::Empty),
            second_best_score: second_raw,
            needs_review: confidence < confidence_threshold,
        }
    }

    /// Recognizes all 64 squares of a canonical `512×512` warped board image.
    pub fn recognize_board(
        &self,
        warped_board: &RgbImage,
        confidence_threshold: Option<f64>,
    ) -> Result<BoardRecognition, VisionError> {
        let threshold = confidence_threshold.unwrap_or(DEFAULT_CONFIDENCE_THRESHOLD);
        let crops = extract_square_crops(warped_board)?;
        let mut squares = Vec::with_capacity(64);
        let mut low_confidence_squares = Vec::new();

        for row in 0..8usize {
            for col in 0..8usize {
                let pred = self.recognize_square(&crops[row * 8 + col], row, col, threshold);
                if pred.needs_review {
                    low_confidence_squares.push((row, col));
                }
                squares.push(pred);
            }
        }

        let orientation = infer_orientation(&squares);
        let placement = squares_to_placement(&squares, orientation.white_bottom);

        Ok(BoardRecognition {
            template_source: self.source,
            squares,
            orientation,
            placement,
            low_confidence_squares,
            confidence_threshold: threshold,
        })
    }

    fn score_empty(
        &self,
        desc: &CellDescriptor,
        best_piece_sim: f64,
        best_piece_dark_sim: f64,
        best_piece_edge_ratio: f64,
        best_piece_dark_ratio: f64,
    ) -> f64 {
        let edge_quiet = desc.edge_energy <= (self.empty_edge_baseline * 3.0).max(0.03);
        let dark_quiet = desc.dark_energy <= (self.empty_dark_baseline * 3.0).max(0.015);
        if edge_quiet && dark_quiet {
            return 0.99;
        }
        // Heavily occluded or unreadable high-contrast noise does not match any piece,
        // so it must never be reported as confidently Empty (SPEC Part 8.1).
        if desc.dark_energy > 0.22 || desc.edge_energy > 1.25 {
            return (0.48 * (1.0 - best_piece_sim).clamp(0.0, 1.0)).clamp(0.0, 0.48);
        }
        // An arrow crossing an empty square raises edge energy locally, but fails to match any
        // piece's dark interior/outline silhouette and ratio.
        let non_piece_score = (1.0 - best_piece_sim).clamp(0.0, 1.0);
        if best_piece_sim < 0.56 || best_piece_dark_sim < 0.32 {
            let quiet_bonus = if dark_quiet { 0.32 } else { 0.14 };
            return (0.58 + 0.35 * non_piece_score + quiet_bonus).clamp(0.0, 0.97);
        }
        // Guard against very sparse dark energy matching a noisy corner.
        if best_piece_edge_ratio < 0.25 && best_piece_dark_ratio < 0.25 {
            return 0.90;
        }
        (0.92 * non_piece_score).clamp(0.0, 1.0)
    }
}

/// Infers board orientation from king and pawn placement while ALWAYS requiring user confirmation.
#[must_use]
pub fn infer_orientation(squares: &[SquareRecognition]) -> OrientationEstimate {
    let mut white_row_sum = 0.0f64;
    let mut white_weight = 0.0f64;
    let mut black_row_sum = 0.0f64;
    let mut black_weight = 0.0f64;

    for sq in squares {
        let w = match sq.class {
            PieceClass::WhiteKing | PieceClass::BlackKing => 2.5,
            PieceClass::WhitePawn | PieceClass::BlackPawn => 1.5,
            PieceClass::Empty => continue,
            _ => 0.75,
        };
        let r = sq.visual_row as f64;
        match sq.class.color() {
            Some(Color::White) => {
                white_row_sum += r * w;
                white_weight += w;
            }
            Some(Color::Black) => {
                black_row_sum += r * w;
                black_weight += w;
            }
            None => {}
        }
    }

    if white_weight == 0.0 || black_weight == 0.0 {
        return OrientationEstimate {
            white_bottom: true,
            confidence: 0.0,
            needs_orientation_confirmation: true,
        };
    }

    let white_mean = white_row_sum / white_weight;
    let black_mean = black_row_sum / black_weight;
    let delta = white_mean - black_mean;
    let white_bottom = delta >= 0.0;
    let confidence = (delta.abs() / 4.5).clamp(0.0, 1.0);

    OrientationEstimate {
        white_bottom,
        confidence,
        // Per docs/SPEC.md Parts 8.2/8.3, always ask the user to confirm orientation.
        needs_orientation_confirmation: true,
    }
}

/// Converts 64 visual-order square recognitions into an 8-rank FEN placement string.
#[must_use]
pub fn squares_to_placement(squares: &[SquareRecognition], white_bottom: bool) -> String {
    let mut grid = [[PieceClass::Empty; 8]; 8];
    for sq in squares {
        if sq.visual_row < 8 && sq.visual_col < 8 {
            grid[sq.visual_row][sq.visual_col] = sq.class;
        }
    }

    let mut ranks = Vec::with_capacity(8);
    for fen_rank in 0..8usize {
        let visual_row = if white_bottom { fen_rank } else { 7 - fen_rank };
        let mut s = String::new();
        let mut empty_run = 0u8;
        for fen_file in 0..8usize {
            let visual_col = if white_bottom { fen_file } else { 7 - fen_file };
            let class = grid[visual_row][visual_col];
            if let Some(ch) = class.fen_char() {
                if empty_run > 0 {
                    s.push((b'0' + empty_run) as char);
                    empty_run = 0;
                }
                s.push(ch);
            } else {
                empty_run += 1;
            }
        }
        if empty_run > 0 {
            s.push((b'0' + empty_run) as char);
        }
        ranks.push(s);
    }
    ranks.join("/")
}

/// Converts a visual-order recognition result into a `shakmaty::Board` for comparison/validation.
pub fn squares_to_board(squares: &[SquareRecognition], white_bottom: bool) -> Board {
    let mut board = Board::empty();
    for sq in squares {
        if let Some(piece) = sq.class.to_piece()
            && sq.visual_row < 8
            && sq.visual_col < 8
        {
            let fen_rank = if white_bottom {
                7 - sq.visual_row
            } else {
                sq.visual_row
            };
            let fen_file = if white_bottom {
                sq.visual_col
            } else {
                7 - sq.visual_col
            };
            if let (Ok(rank), Ok(file)) = (
                Rank::try_from(fen_rank as i8),
                File::try_from(fen_file as i8),
            ) {
                board.set_piece_at(Square::from_coords(file, rank), piece);
            }
        }
    }
    board
}

fn infer_startpos_white_bottom(descriptors: &[CellDescriptor]) -> Result<bool, VisionError> {
    if descriptors.len() != 64 {
        return Err(VisionError::CalibrationFailed {
            reason: "expected 64 square descriptors".to_string(),
        });
    }
    let mut top_dark = 0.0f64;
    let mut bottom_dark = 0.0f64;
    for row in 0..2usize {
        for col in 0..8usize {
            top_dark += descriptors[row * 8 + col].dark_energy;
        }
    }
    for row in 6..8usize {
        for col in 0..8usize {
            bottom_dark += descriptors[row * 8 + col].dark_energy;
        }
    }
    if (top_dark - bottom_dark).abs() < 0.01 {
        return Err(VisionError::CalibrationFailed {
            reason: "unable to distinguish White and Black back ranks on calibration image"
                .to_string(),
        });
    }
    // Black pieces have far higher solid dark fill than hollow white-outlined pieces.
    Ok(top_dark > bottom_dark)
}

fn extract_cell_features(crop: &RgbImage) -> CellDescriptor {
    let w = crop.width() as usize;
    let h = crop.height() as usize;
    let bg_rgb = estimate_local_bg_rgb(crop);
    let bg_luma = rgb_luma(bg_rgb);

    // Downsample inner [INNER_MARGIN..w-INNER_MARGIN]² (56×56) by 2×2 average into 28×28.
    let mut luma = vec![0.0f32; FEAT_LEN];
    let mut fg_dist = vec![0.0f32; FEAT_LEN];
    let mut dark = vec![0.0f32; FEAT_LEN];

    let inner_w = w.saturating_sub(INNER_MARGIN * 2).max(1);
    let inner_h = h.saturating_sub(INNER_MARGIN * 2).max(1);
    let denom_bg = bg_luma.max(40.0);

    for fy in 0..FEAT_DIM {
        for fx in 0..FEAT_DIM {
            let sx0 = INNER_MARGIN + (fx * inner_w) / FEAT_DIM;
            let sy0 = INNER_MARGIN + (fy * inner_h) / FEAT_DIM;
            let sx1 = (INNER_MARGIN + ((fx + 1) * inner_w) / FEAT_DIM)
                .max(sx0 + 1)
                .min(w);
            let sy1 = (INNER_MARGIN + ((fy + 1) * inner_h) / FEAT_DIM)
                .max(sy0 + 1)
                .min(h);

            let mut r_sum = 0.0f64;
            let mut g_sum = 0.0f64;
            let mut b_sum = 0.0f64;
            let mut count = 0.0f64;
            for py in sy0..sy1 {
                for px in sx0..sx1 {
                    let p = crop.get_pixel(px as u32, py as u32).0;
                    r_sum += f64::from(p[0]);
                    g_sum += f64::from(p[1]);
                    b_sum += f64::from(p[2]);
                    count += 1.0;
                }
            }
            let avg = [r_sum / count, g_sum / count, b_sum / count];
            let l = rgb_luma(avg);
            let idx = fy * FEAT_DIM + fx;
            luma[idx] = (l / 255.0) as f32;

            let dist = rgb_dist(avg, bg_rgb) / 255.0;
            fg_dist[idx] = ((dist - 0.07) / 0.30).clamp(0.0, 1.0) as f32;

            // Background-relative dark fill separates hollow white pieces from solid black pieces
            // uniformly across light squares, dark squares, highlights, and selected squares.
            let rel_dark = ((bg_luma - l) / denom_bg - 0.34) / 0.56;
            dark[idx] = rel_dark.clamp(0.0, 1.0) as f32;
        }
    }

    let mut gx = vec![0.0f32; FEAT_LEN];
    let mut gy = vec![0.0f32; FEAT_LEN];
    let mut edge_sum = 0.0f64;
    let mut dark_sum = 0.0f64;

    for y in 0..FEAT_DIM {
        for x in 0..FEAT_DIM {
            let idx = y * FEAT_DIM + x;
            let weight = spatial_weight(x, y);
            dark_sum += f64::from(dark[idx]) * weight;
            if x > 0 && x + 1 < FEAT_DIM && y > 0 && y + 1 < FEAT_DIM {
                let tl = luma[(y - 1) * FEAT_DIM + (x - 1)];
                let tc = luma[(y - 1) * FEAT_DIM + x];
                let tr = luma[(y - 1) * FEAT_DIM + (x + 1)];
                let ml = luma[y * FEAT_DIM + (x - 1)];
                let mr = luma[y * FEAT_DIM + (x + 1)];
                let bl = luma[(y + 1) * FEAT_DIM + (x - 1)];
                let bc = luma[(y + 1) * FEAT_DIM + x];
                let br = luma[(y + 1) * FEAT_DIM + (x + 1)];
                let sx = (tr + 2.0 * mr + br) - (tl + 2.0 * ml + bl);
                let sy = (bl + 2.0 * bc + br) - (tl + 2.0 * tc + tr);
                gx[idx] = sx;
                gy[idx] = sy;
                edge_sum += f64::from((sx * sx + sy * sy).sqrt()) * weight;
            }
        }
    }

    CellDescriptor {
        bg_rgb,
        gx,
        gy,
        dark,
        fg_dist,
        edge_energy: edge_sum / FEAT_LEN as f64,
        dark_energy: dark_sum / FEAT_LEN as f64,
    }
}

/// Slightly downweights extreme corners so small rank/file coordinate glyphs do not distort scores.
fn spatial_weight(x: usize, y: usize) -> f64 {
    let in_top_left = x < 4 && y < 6;
    let in_bottom_right = x >= FEAT_DIM - 5 && y >= FEAT_DIM - 5;
    if in_top_left || in_bottom_right {
        0.25
    } else {
        1.0
    }
}

fn compare_descriptors(a: &CellDescriptor, b: &CellDescriptor) -> (f64, f64, f64, f64) {
    let mut dot_g = 0.0f64;
    let mut norm_ga = 0.0f64;
    let mut norm_gb = 0.0f64;

    let mut dot_d = 0.0f64;
    let mut norm_da = 0.0f64;
    let mut norm_db = 0.0f64;

    let mut dot_f = 0.0f64;
    let mut norm_fa = 0.0f64;
    let mut norm_fb = 0.0f64;

    for y in 0..FEAT_DIM {
        for x in 0..FEAT_DIM {
            let idx = y * FEAT_DIM + x;
            let w = spatial_weight(x, y);

            let agx = f64::from(a.gx[idx]);
            let agy = f64::from(a.gy[idx]);
            let bgx = f64::from(b.gx[idx]);
            let bgy = f64::from(b.gy[idx]);
            dot_g += w * (agx * bgx + agy * bgy);
            norm_ga += w * (agx * agx + agy * agy);
            norm_gb += w * (bgx * bgx + bgy * bgy);

            let ad = f64::from(a.dark[idx]);
            let bd = f64::from(b.dark[idx]);
            dot_d += w * ad * bd;
            norm_da += w * ad * ad;
            norm_db += w * bd * bd;

            let af = f64::from(a.fg_dist[idx]);
            let bf = f64::from(b.fg_dist[idx]);
            dot_f += w * af * bf;
            norm_fa += w * af * af;
            norm_fb += w * bf * bf;
        }
    }

    let grad_sim = if norm_ga > 1e-8 && norm_gb > 1e-8 {
        (dot_g / (norm_ga.sqrt() * norm_gb.sqrt())).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let dark_sim = if norm_da > 1e-8 && norm_db > 1e-8 {
        (dot_d / (norm_da.sqrt() * norm_db.sqrt())).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let fg_sim = if norm_fa > 1e-8 && norm_fb > 1e-8 {
        (dot_f / (norm_fa.sqrt() * norm_fb.sqrt())).clamp(0.0, 1.0)
    } else {
        0.0
    };

    let edge_ratio = a.edge_energy / b.edge_energy.max(1e-6);
    let dark_ratio = a.dark_energy / b.dark_energy.max(1e-6);

    // Penalize large mismatch in dark fill mass (crucial for separating Q/K/B/N/P and w/b).
    let dark_mass_match = (dark_ratio.min(1.0 / dark_ratio.max(1e-4))).clamp(0.0, 1.0);
    let edge_mass_match = (edge_ratio.min(1.0 / edge_ratio.max(1e-4))).clamp(0.0, 1.0);

    let combined = 0.44 * grad_sim
        + 0.30 * dark_sim
        + 0.12 * fg_sim
        + 0.08 * dark_mass_match
        + 0.06 * edge_mass_match;
    (combined.clamp(0.0, 1.0), dark_sim, edge_ratio, dark_ratio)
}

fn median_descriptor(descs: &[&CellDescriptor]) -> CellDescriptor {
    let mut gx = vec![0.0f32; FEAT_LEN];
    let mut gy = vec![0.0f32; FEAT_LEN];
    let mut dark = vec![0.0f32; FEAT_LEN];
    let mut fg_dist = vec![0.0f32; FEAT_LEN];
    let mut scratch = Vec::with_capacity(descs.len());

    for i in 0..FEAT_LEN {
        scratch.clear();
        scratch.extend(descs.iter().map(|d| f64::from(d.gx[i])));
        gx[i] = median_f64(&mut scratch) as f32;

        scratch.clear();
        scratch.extend(descs.iter().map(|d| f64::from(d.gy[i])));
        gy[i] = median_f64(&mut scratch) as f32;

        scratch.clear();
        scratch.extend(descs.iter().map(|d| f64::from(d.dark[i])));
        dark[i] = median_f64(&mut scratch) as f32;

        scratch.clear();
        scratch.extend(descs.iter().map(|d| f64::from(d.fg_dist[i])));
        fg_dist[i] = median_f64(&mut scratch) as f32;
    }

    let mut edge_sum = 0.0f64;
    let mut dark_sum = 0.0f64;
    for y in 0..FEAT_DIM {
        for x in 0..FEAT_DIM {
            let idx = y * FEAT_DIM + x;
            let w = spatial_weight(x, y);
            edge_sum += f64::from((gx[idx] * gx[idx] + gy[idx] * gy[idx]).sqrt()) * w;
            dark_sum += f64::from(dark[idx]) * w;
        }
    }

    let mut rs: Vec<f64> = descs.iter().map(|d| d.bg_rgb[0]).collect();
    let mut gs: Vec<f64> = descs.iter().map(|d| d.bg_rgb[1]).collect();
    let mut bs: Vec<f64> = descs.iter().map(|d| d.bg_rgb[2]).collect();
    let bg_rgb = [
        median_f64(&mut rs),
        median_f64(&mut gs),
        median_f64(&mut bs),
    ];

    CellDescriptor {
        bg_rgb,
        gx,
        gy,
        dark,
        fg_dist,
        edge_energy: edge_sum / FEAT_LEN as f64,
        dark_energy: dark_sum / FEAT_LEN as f64,
    }
}

fn estimate_local_bg_rgb(crop: &RgbImage) -> [f64; 3] {
    let w = crop.width();
    let h = crop.height();
    let mut rs = Vec::with_capacity(280);
    let mut gs = Vec::with_capacity(280);
    let mut bs = Vec::with_capacity(280);

    // Middle bands along all 4 outer borders exclude pieces and corner coordinate labels.
    let x_lo = w / 5;
    let x_hi = (w * 4) / 5;
    let y_lo = h / 4;
    let y_hi = (h * 3) / 4;
    let band = (w.min(h) / 16).max(2);

    for y in 0..band.min(h) {
        for x in x_lo..x_hi {
            let p = crop.get_pixel(x, y).0;
            rs.push(f64::from(p[0]));
            gs.push(f64::from(p[1]));
            bs.push(f64::from(p[2]));
        }
    }
    for y in h.saturating_sub(band)..h {
        for x in x_lo..x_hi {
            let p = crop.get_pixel(x, y).0;
            rs.push(f64::from(p[0]));
            gs.push(f64::from(p[1]));
            bs.push(f64::from(p[2]));
        }
    }
    for y in y_lo..y_hi {
        for x in 0..band.min(w) {
            let p = crop.get_pixel(x, y).0;
            rs.push(f64::from(p[0]));
            gs.push(f64::from(p[1]));
            bs.push(f64::from(p[2]));
        }
        for x in w.saturating_sub(band)..w {
            let p = crop.get_pixel(x, y).0;
            rs.push(f64::from(p[0]));
            gs.push(f64::from(p[1]));
            bs.push(f64::from(p[2]));
        }
    }
    [
        median_f64(&mut rs),
        median_f64(&mut gs),
        median_f64(&mut bs),
    ]
}

fn rgb_luma(rgb: [f64; 3]) -> f64 {
    0.299 * rgb[0] + 0.587 * rgb[1] + 0.114 * rgb[2]
}

fn rgb_dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    (dr * dr + dg * dg + db * db).sqrt()
}

fn median_rgb(colors: &[[f64; 3]]) -> [f64; 3] {
    let mut rs: Vec<f64> = colors.iter().map(|c| c[0]).collect();
    let mut gs: Vec<f64> = colors.iter().map(|c| c[1]).collect();
    let mut bs: Vec<f64> = colors.iter().map(|c| c[2]).collect();
    [
        median_f64(&mut rs),
        median_f64(&mut gs),
        median_f64(&mut bs),
    ]
}

fn median_f64(values: &mut [f64]) -> f64 {
    percentile_f64(values, 0.5)
}

fn percentile_f64(values: &mut [f64], p: f64) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let idx = ((values.len() - 1) as f64 * p.clamp(0.0, 1.0)).round() as usize;
    values[idx.min(values.len() - 1)]
}

/// Renders simple procedural monochrome silhouettes matching classic 2D Staunton piece proportions
/// for use only when no user startpos calibration image has been provided.
fn build_heuristic_piece_template(class: PieceClass) -> CellDescriptor {
    use image::Rgb;
    let mut img = RgbImage::from_pixel(64, 64, Rgb([210, 210, 210]));
    let is_white = class.color() == Some(Color::White);
    let fill = if is_white {
        Rgb([255, 255, 255])
    } else {
        Rgb([10, 10, 10])
    };
    let stroke = Rgb([10, 10, 10]);

    let draw_disk = |img: &mut RgbImage, cx: f64, cy: f64, r: f64, col: Rgb<u8>| {
        for y in 0..64u32 {
            for x in 0..64u32 {
                let d = ((f64::from(x) - cx).powi(2) + (f64::from(y) - cy).powi(2)).sqrt();
                if d <= r {
                    img.put_pixel(x, y, col);
                }
            }
        }
    };
    let draw_rect = |img: &mut RgbImage, x0: u32, y0: u32, x1: u32, y1: u32, col: Rgb<u8>| {
        for y in y0.min(64)..y1.min(64) {
            for x in x0.min(64)..x1.min(64) {
                img.put_pixel(x, y, col);
            }
        }
    };

    let Some(piece) = class.to_piece() else {
        return extract_cell_features(&img);
    };

    match piece.role {
        shakmaty::Role::Pawn => {
            draw_disk(&mut img, 32.0, 21.0, 8.0, stroke);
            draw_disk(&mut img, 32.0, 34.0, 10.5, stroke);
            draw_rect(&mut img, 18, 44, 46, 56, stroke);
            if is_white {
                draw_disk(&mut img, 32.0, 21.0, 5.5, fill);
                draw_disk(&mut img, 32.0, 34.0, 8.0, fill);
                draw_rect(&mut img, 21, 46, 43, 53, fill);
            }
        }
        shakmaty::Role::Rook => {
            draw_rect(&mut img, 16, 12, 23, 21, stroke);
            draw_rect(&mut img, 28, 12, 36, 21, stroke);
            draw_rect(&mut img, 41, 12, 48, 21, stroke);
            draw_rect(&mut img, 16, 18, 48, 26, stroke);
            draw_rect(&mut img, 21, 25, 43, 47, stroke);
            draw_rect(&mut img, 14, 47, 50, 56, stroke);
            if is_white {
                draw_rect(&mut img, 19, 20, 45, 24, fill);
                draw_rect(&mut img, 24, 26, 40, 46, fill);
                draw_rect(&mut img, 17, 49, 47, 53, fill);
            }
        }
        shakmaty::Role::Knight => {
            draw_disk(&mut img, 30.0, 22.0, 12.0, stroke);
            draw_rect(&mut img, 24, 22, 46, 48, stroke);
            draw_rect(&mut img, 16, 48, 49, 56, stroke);
            if is_white {
                draw_disk(&mut img, 30.0, 22.0, 9.0, fill);
                draw_rect(&mut img, 27, 25, 43, 46, fill);
                draw_rect(&mut img, 19, 50, 46, 53, fill);
            }
        }
        shakmaty::Role::Bishop => {
            draw_disk(&mut img, 32.0, 13.0, 4.0, stroke);
            draw_disk(&mut img, 32.0, 29.0, 12.5, stroke);
            draw_rect(&mut img, 17, 47, 47, 55, stroke);
            if is_white {
                draw_disk(&mut img, 32.0, 29.0, 9.5, fill);
                draw_rect(&mut img, 20, 49, 44, 52, fill);
            }
        }
        shakmaty::Role::Queen => {
            for cx in [14.0, 24.0, 32.0, 40.0, 50.0] {
                draw_disk(&mut img, cx, 17.0, 4.0, stroke);
            }
            draw_rect(&mut img, 17, 22, 47, 47, stroke);
            draw_rect(&mut img, 15, 47, 49, 56, stroke);
            if is_white {
                draw_rect(&mut img, 20, 25, 44, 45, fill);
                draw_rect(&mut img, 18, 49, 46, 53, fill);
            }
        }
        shakmaty::Role::King => {
            draw_rect(&mut img, 30, 8, 34, 20, stroke);
            draw_rect(&mut img, 26, 12, 38, 16, stroke);
            draw_disk(&mut img, 24.0, 30.0, 10.5, stroke);
            draw_disk(&mut img, 40.0, 30.0, 10.5, stroke);
            draw_rect(&mut img, 18, 34, 46, 48, stroke);
            draw_rect(&mut img, 16, 48, 48, 56, stroke);
            if is_white {
                draw_disk(&mut img, 24.0, 30.0, 8.0, fill);
                draw_disk(&mut img, 40.0, 30.0, 8.0, fill);
                draw_rect(&mut img, 21, 35, 43, 46, fill);
                draw_rect(&mut img, 19, 50, 45, 53, fill);
            }
        }
    }

    extract_cell_features(&img)
}
