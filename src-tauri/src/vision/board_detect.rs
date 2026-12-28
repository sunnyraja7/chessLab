// SPDX-License-Identifier: GPL-3.0-or-later

//! Automatic 2D chess board detection, manual 4-corner fallback, pure-Rust 3×3
//! projective homography solver, bilinear warping, and 64-square crop extraction.

use image::{Rgb, RgbImage};

use super::error::VisionError;
use super::types::{
    BoardDetection, BoardPoint, BoardQuad, CANONICAL_BOARD_SIZE, CANONICAL_SQUARE_SIZE,
    DetectionMethod,
};

/// Minimum acceptable auto-detection confidence before falling back to manual corners.
pub const DEFAULT_MIN_BOARD_CONFIDENCE: f64 = 0.55;

/// Pure-Rust 3×3 projective homography matrix mapping 2D homogeneous points.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Homography {
    matrix: [[f64; 3]; 3],
}

impl Homography {
    /// Returns the raw row-major 3×3 matrix.
    #[must_use]
    pub const fn matrix(&self) -> [[f64; 3]; 3] {
        self.matrix
    }

    /// Solves the projective homography mapping `src[i] -> dst[i]` for `i in 0..4`.
    ///
    /// Uses normalized direct linear transform with `h_22 = 1` and Gaussian elimination
    /// with partial pivoting.
    pub fn from_correspondences(
        src: [BoardPoint; 4],
        dst: [BoardPoint; 4],
    ) -> Result<Self, VisionError> {
        for p in src.iter().chain(dst.iter()) {
            if !p.x.is_finite() || !p.y.is_finite() {
                return Err(VisionError::InvalidQuad {
                    reason: "quad corner contains non-finite coordinate".to_string(),
                });
            }
        }

        // Solve A * h = b where h = [h00, h01, h02, h10, h11, h12, h20, h21]^T, h22 = 1.
        let mut a = [[0.0f64; 8]; 8];
        let mut b = [0.0f64; 8];

        for i in 0..4 {
            let x = src[i].x;
            let y = src[i].y;
            let u = dst[i].x;
            let v = dst[i].y;

            let r0 = i * 2;
            a[r0] = [x, y, 1.0, 0.0, 0.0, 0.0, -u * x, -u * y];
            b[r0] = u;

            let r1 = r0 + 1;
            a[r1] = [0.0, 0.0, 0.0, x, y, 1.0, -v * x, -v * y];
            b[r1] = v;
        }

        let h = solve_linear_8x8(a, b)?;
        let mat = [[h[0], h[1], h[2]], [h[3], h[4], h[5]], [h[6], h[7], 1.0]];
        if !is_invertible_3x3(&mat) {
            return Err(VisionError::SingularHomography {
                reason: "determinant is near zero".to_string(),
            });
        }
        Ok(Self { matrix: mat })
    }

    /// Computes the inverse warp homography mapping canonical square `[0, size]²` -> `quad`.
    pub fn from_square_to_quad(quad: &BoardQuad, size: f64) -> Result<Self, VisionError> {
        validate_quad(quad)?;
        if !size.is_finite() || size <= 0.0 {
            return Err(VisionError::InvalidQuad {
                reason: format!("invalid target square size {size}"),
            });
        }
        let dst_square = [
            BoardPoint::new(0.0, 0.0),
            BoardPoint::new(size, 0.0),
            BoardPoint::new(size, size),
            BoardPoint::new(0.0, size),
        ];
        Self::from_correspondences(dst_square, quad.corners())
    }

    /// Computes the forward homography mapping `quad` -> canonical square `[0, size]²`.
    pub fn from_quad_to_square(quad: &BoardQuad, size: f64) -> Result<Self, VisionError> {
        validate_quad(quad)?;
        if !size.is_finite() || size <= 0.0 {
            return Err(VisionError::InvalidQuad {
                reason: format!("invalid target square size {size}"),
            });
        }
        let dst_square = [
            BoardPoint::new(0.0, 0.0),
            BoardPoint::new(size, 0.0),
            BoardPoint::new(size, size),
            BoardPoint::new(0.0, size),
        ];
        Self::from_correspondences(quad.corners(), dst_square)
    }

    /// Applies the projective transform to `pt`.
    pub fn apply(&self, pt: BoardPoint) -> Result<BoardPoint, VisionError> {
        let m = &self.matrix;
        let w = m[2][0] * pt.x + m[2][1] * pt.y + m[2][2];
        if !w.is_finite() || w.abs() < 1e-12 {
            return Err(VisionError::SingularHomography {
                reason: "point maps to infinity".to_string(),
            });
        }
        let x = (m[0][0] * pt.x + m[0][1] * pt.y + m[0][2]) / w;
        let y = (m[1][0] * pt.x + m[1][1] * pt.y + m[1][2]) / w;
        Ok(BoardPoint::new(x, y))
    }

    /// Returns the inverse 3×3 homography normalized so `h_22 = 1` when non-zero.
    pub fn invert(&self) -> Result<Self, VisionError> {
        let m = &self.matrix;
        let det = det_3x3(m);
        if !det.is_finite() || det.abs() < 1e-15 {
            return Err(VisionError::SingularHomography {
                reason: "matrix cannot be inverted".to_string(),
            });
        }
        let inv_det = 1.0 / det;
        let mut out = [
            [
                (m[1][1] * m[2][2] - m[1][2] * m[2][1]) * inv_det,
                (m[0][2] * m[2][1] - m[0][1] * m[2][2]) * inv_det,
                (m[0][1] * m[1][2] - m[0][2] * m[1][1]) * inv_det,
            ],
            [
                (m[1][2] * m[2][0] - m[1][0] * m[2][2]) * inv_det,
                (m[0][0] * m[2][2] - m[0][2] * m[2][0]) * inv_det,
                (m[0][2] * m[1][0] - m[0][0] * m[1][2]) * inv_det,
            ],
            [
                (m[1][0] * m[2][1] - m[1][1] * m[2][0]) * inv_det,
                (m[0][1] * m[2][0] - m[0][0] * m[2][1]) * inv_det,
                (m[0][0] * m[1][1] - m[0][1] * m[1][0]) * inv_det,
            ],
        ];
        let scale = out[2][2];
        if scale.abs() > 1e-12 {
            for row in &mut out {
                for v in row.iter_mut() {
                    *v /= scale;
                }
            }
        }
        Ok(Self { matrix: out })
    }
}

/// Validates that `quad` is strictly convex, finite, and covers a non-degenerate area.
pub fn validate_quad(quad: &BoardQuad) -> Result<(), VisionError> {
    let pts = quad.corners();
    for p in &pts {
        if !p.x.is_finite() || !p.y.is_finite() {
            return Err(VisionError::InvalidQuad {
                reason: "corner contains non-finite coordinate".to_string(),
            });
        }
    }

    let mut positive = 0usize;
    let mut negative = 0usize;
    let mut min_edge_sq = f64::INFINITY;
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        let c = pts[(i + 2) % 4];
        let abx = b.x - a.x;
        let aby = b.y - a.y;
        let edge_sq = abx * abx + aby * aby;
        if edge_sq < min_edge_sq {
            min_edge_sq = edge_sq;
        }
        let bcx = c.x - b.x;
        let bcy = c.y - b.y;
        let cross = abx * bcy - aby * bcx;
        if cross > 1e-6 {
            positive += 1;
        } else if cross < -1e-6 {
            negative += 1;
        } else {
            return Err(VisionError::InvalidQuad {
                reason: "corners contain collinear or duplicate points".to_string(),
            });
        }
    }
    if positive > 0 && negative > 0 {
        return Err(VisionError::InvalidQuad {
            reason: "quadrilateral must be strictly convex and non-self-intersecting".to_string(),
        });
    }
    if min_edge_sq < 16.0 {
        return Err(VisionError::InvalidQuad {
            reason: "quadrilateral edges are too small (minimum 4 px)".to_string(),
        });
    }

    let mut twice_area = 0.0;
    for i in 0..4 {
        let a = pts[i];
        let b = pts[(i + 1) % 4];
        twice_area += a.x * b.y - b.x * a.y;
    }
    if twice_area.abs() * 0.5 < 16.0 {
        return Err(VisionError::InvalidQuad {
            reason: "quadrilateral area is too small".to_string(),
        });
    }
    Ok(())
}

/// Wraps a user-supplied 4-corner manual quadrilateral as a [`BoardDetection`].
pub fn manual_board_detection(
    quad: BoardQuad,
    image_width: u32,
    image_height: u32,
) -> Result<BoardDetection, VisionError> {
    validate_quad(&quad)?;
    if image_width == 0 || image_height == 0 {
        return Err(VisionError::InvalidQuad {
            reason: "source image has zero dimensions".to_string(),
        });
    }
    Ok(BoardDetection {
        quad,
        confidence: 1.0,
        method: DetectionMethod::Manual,
        image_width,
        image_height,
        candidates_evaluated: 0,
    })
}

/// Warps the region inside `quad` into a canonical `512×512` RGB board image using bilinear sampling.
pub fn warp_board(image: &RgbImage, quad: &BoardQuad) -> Result<RgbImage, VisionError> {
    warp_board_sized(image, quad, CANONICAL_BOARD_SIZE)
}

/// Warps `quad` into a square RGB image of edge length `output_size` using pixel-center bilinear sampling.
pub fn warp_board_sized(
    image: &RgbImage,
    quad: &BoardQuad,
    output_size: u32,
) -> Result<RgbImage, VisionError> {
    if image.width() == 0 || image.height() == 0 {
        return Err(VisionError::EmptyImage);
    }
    if output_size == 0 {
        return Err(VisionError::InvalidBoardDimensions {
            width: 0,
            height: 0,
            expected: CANONICAL_BOARD_SIZE,
        });
    }
    let inv = Homography::from_square_to_quad(quad, f64::from(output_size))?;
    let max_x = f64::from(image.width().saturating_sub(1));
    let max_y = f64::from(image.height().saturating_sub(1));
    let mut out = RgbImage::new(output_size, output_size);

    for py in 0..output_size {
        let dy = f64::from(py) + 0.5;
        for px in 0..output_size {
            let dx = f64::from(px) + 0.5;
            let src = inv.apply(BoardPoint::new(dx, dy))?;
            // Convert pixel-edge coordinates back to pixel-center indices.
            let sx = (src.x - 0.5).clamp(0.0, max_x);
            let sy = (src.y - 0.5).clamp(0.0, max_y);
            out.put_pixel(px, py, sample_bilinear_u8(image, sx, sy));
        }
    }
    Ok(out)
}

/// Extracts all 64 canonical `64×64` square crops in row-major visual order (`row * 8 + col`),
/// where `row = 0` is the top edge of the warped board and `col = 0` is the left edge.
pub fn extract_square_crops(warped: &RgbImage) -> Result<[RgbImage; 64], VisionError> {
    if warped.width() != CANONICAL_BOARD_SIZE || warped.height() != CANONICAL_BOARD_SIZE {
        return Err(VisionError::InvalidBoardDimensions {
            width: warped.width(),
            height: warped.height(),
            expected: CANONICAL_BOARD_SIZE,
        });
    }
    let mut crops = Vec::with_capacity(64);
    for row in 0..8usize {
        for col in 0..8usize {
            crops.push(extract_square_crop(warped, row, col)?);
        }
    }
    crops
        .try_into()
        .map_err(|_| VisionError::InvalidBoardDimensions {
            width: warped.width(),
            height: warped.height(),
            expected: CANONICAL_BOARD_SIZE,
        })
}

/// Extracts a single `64×64` crop at visual coordinates `(row, col)` in `0..8`.
pub fn extract_square_crop(
    warped: &RgbImage,
    row: usize,
    col: usize,
) -> Result<RgbImage, VisionError> {
    if warped.width() != CANONICAL_BOARD_SIZE || warped.height() != CANONICAL_BOARD_SIZE {
        return Err(VisionError::InvalidBoardDimensions {
            width: warped.width(),
            height: warped.height(),
            expected: CANONICAL_BOARD_SIZE,
        });
    }
    if row >= 8 || col >= 8 {
        return Err(VisionError::SquareOutOfRange { row, col });
    }
    let s = CANONICAL_SQUARE_SIZE;
    let x0 = (col as u32) * s;
    let y0 = (row as u32) * s;
    let mut crop = RgbImage::new(s, s);
    for y in 0..s {
        for x in 0..s {
            crop.put_pixel(x, y, *warped.get_pixel(x0 + x, y0 + y));
        }
    }
    Ok(crop)
}

/// Detects an 8×8 chess board using directional edge projection profiles, regular 8-cell
/// spacing peak finding, and alternating light/dark checkerboard contrast scoring.
pub fn detect_board(image: &RgbImage) -> Result<BoardDetection, VisionError> {
    detect_board_with_min_confidence(image, DEFAULT_MIN_BOARD_CONFIDENCE)
}

/// Detects an 8×8 chess board, failing with [`VisionError::BoardNotFound`] if the best
/// candidate scores below `min_confidence`.
pub fn detect_board_with_min_confidence(
    image: &RgbImage,
    min_confidence: f64,
) -> Result<BoardDetection, VisionError> {
    let w = image.width() as usize;
    let h = image.height() as usize;
    if w < 64 || h < 64 {
        return Err(VisionError::BoardNotFound {
            best_confidence: format!("{:.3}", 0.0),
        });
    }

    let (vert_diff, horiz_diff) = compute_edge_maps(image);
    let vert_profile = project_columns(&vert_diff, w, h);
    let horiz_profile = project_rows(&horiz_diff, w, h);
    let vert_smooth = smooth_profile(&vert_profile);
    let horiz_smooth = smooth_profile(&horiz_profile);

    let min_dim = w.min(h);
    let max_cell = (min_dim / 8).max(8);
    let min_cell = (min_dim / 16).max(8);

    let mut cell_sizes = candidate_cell_sizes(&vert_smooth, &horiz_smooth, min_cell, max_cell);
    // Include evenly spaced fallback cell sizes so unusual borders never get missed.
    let step = ((max_cell.saturating_sub(min_cell)) / 10).max(2);
    let mut s = min_cell;
    while s <= max_cell {
        push_unique_size(&mut cell_sizes, s);
        s += step;
    }
    push_unique_size(&mut cell_sizes, max_cell);

    let mut best_score = 0.0f64;
    let mut best_box: Option<(usize, usize, usize, usize)> = None;
    let mut evaluated = 0usize;

    for &cell in &cell_sizes {
        let board_px = cell * 8;
        if board_px > w || board_px > h {
            continue;
        }
        let xs = top_comb_origins(&vert_smooth, cell, 6);
        let ys = top_comb_origins(&horiz_smooth, cell, 6);
        for &x0 in &xs {
            for &y0 in &ys {
                if x0 + board_px > w || y0 + board_px > h {
                    continue;
                }
                evaluated += 1;
                let score = score_candidate(
                    image,
                    &vert_diff,
                    &horiz_diff,
                    w,
                    h,
                    x0,
                    y0,
                    board_px,
                    board_px,
                );
                if score > best_score {
                    best_score = score;
                    best_box = Some((x0, y0, board_px, board_px));
                }
            }
        }
    }

    let Some((mut bx, mut by, mut bw, mut bh)) = best_box else {
        return Err(VisionError::BoardNotFound {
            best_confidence: format!("{best_score:.3}"),
        });
    };

    // Local coordinate refinement to snap onto exact pixel boundaries.
    let x_start = bx.saturating_sub(3);
    let x_end = (bx + 3).min(w.saturating_sub(bw));
    let y_start = by.saturating_sub(3);
    let y_end = (by + 3).min(h.saturating_sub(bh));
    for cand_w in [
        bw.saturating_sub(8),
        bw.saturating_sub(4),
        bw,
        bw + 4,
        bw + 8,
    ] {
        if cand_w < 64 || cand_w > w || cand_w > h {
            continue;
        }
        for y0 in y_start..=y_end {
            if y0 + cand_w > h {
                continue;
            }
            for x0 in x_start..=x_end {
                if x0 + cand_w > w {
                    continue;
                }
                evaluated += 1;
                let score =
                    score_candidate(image, &vert_diff, &horiz_diff, w, h, x0, y0, cand_w, cand_w);
                if score > best_score {
                    best_score = score;
                    bx = x0;
                    by = y0;
                    bw = cand_w;
                    bh = cand_w;
                }
            }
        }
    }

    // Refine each outer boundary independently within ±2 px to lock onto exact grid lines.
    let (rx0, rx1, ry0, ry1) = refine_edges(
        image,
        &vert_diff,
        &horiz_diff,
        w,
        h,
        bx,
        bx + bw,
        by,
        by + bh,
    );
    let refined_score = score_candidate(
        image,
        &vert_diff,
        &horiz_diff,
        w,
        h,
        rx0,
        ry0,
        rx1 - rx0,
        ry1 - ry0,
    );
    let (fx0, fy0, fw, fh, final_score) = if refined_score >= best_score {
        (rx0, ry0, rx1 - rx0, ry1 - ry0, refined_score)
    } else {
        (bx, by, bw, bh, best_score)
    };

    if final_score < min_confidence {
        return Err(VisionError::BoardNotFound {
            best_confidence: format!("{final_score:.3}"),
        });
    }

    Ok(BoardDetection {
        quad: BoardQuad::from_rect(fx0 as f64, fy0 as f64, fw as f64, fh as f64),
        confidence: final_score.clamp(0.0, 1.0),
        method: DetectionMethod::AutoGrid,
        image_width: image.width(),
        image_height: image.height(),
        candidates_evaluated: evaluated,
    })
}

#[allow(clippy::too_many_arguments)]
fn refine_edges(
    image: &RgbImage,
    vert_diff: &[f32],
    horiz_diff: &[f32],
    w: usize,
    h: usize,
    x0: usize,
    x1: usize,
    y0: usize,
    y1: usize,
) -> (usize, usize, usize, usize) {
    let mut best = (x0, x1, y0, y1);
    let mut best_score =
        score_candidate(image, vert_diff, horiz_diff, w, h, x0, y0, x1 - x0, y1 - y0);

    for dx0 in -2isize..=2 {
        let nx0 = (x0 as isize + dx0).clamp(0, w.saturating_sub(64) as isize) as usize;
        for dx1 in -2isize..=2 {
            let nx1 = (x1 as isize + dx1).clamp((nx0 + 64) as isize, w as isize) as usize;
            let s = score_candidate(
                image,
                vert_diff,
                horiz_diff,
                w,
                h,
                nx0,
                y0,
                nx1 - nx0,
                y1 - y0,
            );
            if s > best_score {
                best_score = s;
                best = (nx0, nx1, y0, y1);
            }
        }
    }
    let (bx0, bx1, _, _) = best;
    for dy0 in -2isize..=2 {
        let ny0 = (y0 as isize + dy0).clamp(0, h.saturating_sub(64) as isize) as usize;
        for dy1 in -2isize..=2 {
            let ny1 = (y1 as isize + dy1).clamp((ny0 + 64) as isize, h as isize) as usize;
            let s = score_candidate(
                image,
                vert_diff,
                horiz_diff,
                w,
                h,
                bx0,
                ny0,
                bx1 - bx0,
                ny1 - ny0,
            );
            if s > best_score {
                best_score = s;
                best = (bx0, bx1, ny0, ny1);
            }
        }
    }
    best
}

fn compute_edge_maps(image: &RgbImage) -> (Vec<f32>, Vec<f32>) {
    let w = image.width() as usize;
    let h = image.height() as usize;
    let raw = image.as_raw();
    let mut vert = vec![0.0f32; w * h];
    let mut horiz = vec![0.0f32; w * h];

    // Backward RGB L2 difference peaks cleanly on exact pixel boundary indices.
    for y in 0..h {
        let row_off = y * w;
        for x in 1..w {
            let i1 = (row_off + x) * 3;
            let i0 = (row_off + x - 1) * 3;
            let dr = f32::from(raw[i1]) - f32::from(raw[i0]);
            let dg = f32::from(raw[i1 + 1]) - f32::from(raw[i0 + 1]);
            let db = f32::from(raw[i1 + 2]) - f32::from(raw[i0 + 2]);
            vert[row_off + x] = (dr * dr + dg * dg + db * db).sqrt();
        }
    }
    for y in 1..h {
        let row_off = y * w;
        let prev_off = (y - 1) * w;
        for x in 0..w {
            let i1 = (row_off + x) * 3;
            let i0 = (prev_off + x) * 3;
            let dr = f32::from(raw[i1]) - f32::from(raw[i0]);
            let dg = f32::from(raw[i1 + 1]) - f32::from(raw[i0 + 1]);
            let db = f32::from(raw[i1 + 2]) - f32::from(raw[i0 + 2]);
            horiz[row_off + x] = (dr * dr + dg * dg + db * db).sqrt();
        }
    }
    (vert, horiz)
}

fn project_columns(vert: &[f32], w: usize, h: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; w];
    let inv_h = 1.0 / (h.max(1) as f64);
    for y in 0..h {
        let row = &vert[y * w..(y + 1) * w];
        for (x, &v) in row.iter().enumerate() {
            // Clamp huge single-pixel spikes (e.g. piece outlines) gently via soft cap.
            out[x] += f64::from(v.min(180.0)) * inv_h;
        }
    }
    out
}

fn project_rows(horiz: &[f32], w: usize, h: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; h];
    let inv_w = 1.0 / (w.max(1) as f64);
    for y in 0..h {
        let row = &horiz[y * w..(y + 1) * w];
        let sum: f64 = row.iter().map(|&v| f64::from(v.min(180.0))).sum();
        out[y] = sum * inv_w;
    }
    out
}

fn smooth_profile(profile: &[f64]) -> Vec<f64> {
    let n = profile.len();
    let mut out = vec![0.0f64; n];
    for i in 0..n {
        let left = if i > 0 { profile[i - 1] } else { 0.0 };
        let right = if i + 1 < n { profile[i + 1] } else { 0.0 };
        out[i] = profile[i] + 0.25 * (left + right);
    }
    out
}

fn extract_peaks(profile: &[f64], max_peaks: usize) -> Vec<usize> {
    let mut peaks: Vec<(usize, f64)> = Vec::new();
    if profile.len() < 3 {
        return Vec::new();
    }
    for i in 1..profile.len() - 1 {
        if profile[i] > profile[i - 1] && profile[i] >= profile[i + 1] && profile[i] > 2.0 {
            peaks.push((i, profile[i]));
        }
    }
    // Check endpoints only when sharply prominent (tightly cropped board edges).
    if profile[0] > 4.0 && profile[0] > profile[1] {
        peaks.push((0, profile[0]));
    }
    let last = profile.len() - 1;
    if profile[last] > 4.0 && profile[last] > profile[last - 1] {
        peaks.push((last, profile[last]));
    }
    peaks.sort_by(|a, b| b.1.total_cmp(&a.1));
    peaks.truncate(max_peaks);
    peaks.into_iter().map(|(i, _)| i).collect()
}

fn candidate_cell_sizes(
    vert: &[f64],
    horiz: &[f64],
    min_cell: usize,
    max_cell: usize,
) -> Vec<usize> {
    let v_peaks = extract_peaks(vert, 24);
    let h_peaks = extract_peaks(horiz, 24);

    let mut votes = vec![0.0f64; max_cell + 2];
    for peaks in [&v_peaks, &h_peaks] {
        for i in 0..peaks.len() {
            for j in (i + 1)..peaks.len() {
                let d = peaks[i].abs_diff(peaks[j]);
                for k in 1..=8usize {
                    let s = (d as f64 / k as f64).round() as usize;
                    if s >= min_cell && s <= max_cell && (d as f64 - (s * k) as f64).abs() <= 2.5 {
                        votes[s] += 1.0 / (k as f64).sqrt();
                    }
                }
            }
        }
    }

    let mut ranked: Vec<(usize, f64)> = (min_cell..=max_cell)
        .filter_map(|s| {
            let v = votes[s];
            if v > 0.0 { Some((s, v)) } else { None }
        })
        .collect();
    ranked.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut chosen = Vec::new();
    for (s, _) in ranked {
        push_unique_size(&mut chosen, s);
        if chosen.len() >= 8 {
            break;
        }
    }
    chosen
}

fn push_unique_size(sizes: &mut Vec<usize>, candidate: usize) {
    if !sizes.iter().any(|&s| s.abs_diff(candidate) <= 1) {
        sizes.push(candidate);
    }
}

fn top_comb_origins(profile: &[f64], cell: usize, limit: usize) -> Vec<usize> {
    let span = cell * 8;
    if span > profile.len() {
        return Vec::new();
    }
    let max_origin = profile.len() - span;
    let mut scores = Vec::with_capacity(max_origin + 1);
    for start in 0..=max_origin {
        let mut sum = 0.0f64;
        for k in 0..=8usize {
            let idx = (start + k * cell).min(profile.len() - 1);
            // Weight the 7 interior lines slightly more than outer edges (tight crops may lack border jump).
            let weight = if k == 0 || k == 8 { 0.85 } else { 1.0 };
            sum += weight * profile[idx];
        }
        scores.push((start, sum));
    }
    scores.sort_by(|a, b| b.1.total_cmp(&a.1));

    let mut chosen = Vec::new();
    for (pos, _) in scores {
        if !chosen.iter().any(|&p: &usize| p.abs_diff(pos) <= 2) {
            chosen.push(pos);
            if chosen.len() >= limit {
                break;
            }
        }
    }
    chosen
}

#[allow(clippy::too_many_arguments)]
fn score_candidate(
    image: &RgbImage,
    vert_diff: &[f32],
    horiz_diff: &[f32],
    w: usize,
    h: usize,
    x0: usize,
    y0: usize,
    bw: usize,
    bh: usize,
) -> f64 {
    if bw < 64 || bh < 64 || x0 + bw > w || y0 + bh > h {
        return 0.0;
    }

    let sw = bw as f64 / 8.0;
    let sh = bh as f64 / 8.0;

    // 1. Directional grid-line alignment strictly inside the candidate box.
    let mut v_grid = 0.0f64;
    let mut v_mid = 0.0f64;
    for k in 0..=8usize {
        let gx = (x0 as f64 + k as f64 * sw).round() as usize;
        if gx < w {
            let mut sum = 0.0f64;
            for y in y0..(y0 + bh) {
                sum += f64::from(vert_diff[y * w + gx].min(180.0));
            }
            v_grid += sum / bh as f64;
        }
        if k < 8 {
            let mx = (x0 as f64 + (k as f64 + 0.5) * sw).round() as usize;
            if mx < w {
                let mut sum = 0.0f64;
                for y in y0..(y0 + bh) {
                    sum += f64::from(vert_diff[y * w + mx].min(180.0));
                }
                v_mid += sum / bh as f64;
            }
        }
    }
    v_grid /= 9.0;
    v_mid /= 8.0;

    let mut h_grid = 0.0f64;
    let mut h_mid = 0.0f64;
    for k in 0..=8usize {
        let gy = (y0 as f64 + k as f64 * sh).round() as usize;
        if gy < h {
            let mut sum = 0.0f64;
            for x in x0..(x0 + bw) {
                sum += f64::from(horiz_diff[gy * w + x].min(180.0));
            }
            h_grid += sum / bw as f64;
        }
        if k < 8 {
            let my = (y0 as f64 + (k as f64 + 0.5) * sh).round() as usize;
            if my < h {
                let mut sum = 0.0f64;
                for x in x0..(x0 + bw) {
                    sum += f64::from(horiz_diff[my * w + x].min(180.0));
                }
                h_mid += sum / bw as f64;
            }
        }
    }
    h_grid /= 9.0;
    h_mid /= 8.0;

    let v_ratio = v_grid / (v_grid + v_mid + 1e-6);
    let h_ratio = h_grid / (h_grid + h_mid + 1e-6);
    let edge_strength = ((v_grid + h_grid) * 0.5 / 18.0).clamp(0.0, 1.0);
    let grid_score = ((v_ratio + h_ratio) * 0.5 * edge_strength).clamp(0.0, 1.0);

    // 2. Alternating checkerboard contrast sampled from the 4 edge-midpoints of each cell.
    let mut even_colors = Vec::with_capacity(32);
    let mut odd_colors = Vec::with_capacity(32);
    for r in 0..8usize {
        for c in 0..8usize {
            let color = sample_cell_bg_rgb(
                image,
                x0 as f64 + c as f64 * sw,
                y0 as f64 + r as f64 * sh,
                sw,
                sh,
            );
            if (r + c) % 2 == 0 {
                even_colors.push(color);
            } else {
                odd_colors.push(color);
            }
        }
    }

    let mu_even = median_rgb(&even_colors);
    let mu_odd = median_rgb(&odd_colors);
    let sep = rgb_dist(mu_even, mu_odd);
    if sep < 14.0 {
        return 0.15 * grid_score;
    }
    let sep_score = ((sep - 10.0) / 50.0).clamp(0.0, 1.0);
    let tol = (sep * 0.55).max(32.0);

    let mut consistent = 0usize;
    for &c in &even_colors {
        let d_own = rgb_dist(c, mu_even);
        let d_opp = rgb_dist(c, mu_odd);
        if d_own < d_opp && d_own <= tol {
            consistent += 1;
        }
    }
    for &c in &odd_colors {
        let d_own = rgb_dist(c, mu_odd);
        let d_opp = rgb_dist(c, mu_even);
        if d_own < d_opp && d_own <= tol {
            consistent += 1;
        }
    }
    let consistency = consistent as f64 / 64.0;

    // 3. Mild preference against shifting onto a sub-grid when valid board cells sit outside.
    let mut exterior_penalty = 0.0f64;
    let margin_x = sw.round() as usize;
    let margin_y = sh.round() as usize;
    let mut outside_matches = 0usize;
    let mut outside_checked = 0usize;
    for r in 0..8usize {
        let cy = y0 as f64 + r as f64 * sh;
        if x0 >= margin_x {
            let color = sample_cell_bg_rgb(image, x0 as f64 - sw, cy, sw, sh);
            let target = if r % 2 == 1 { mu_even } else { mu_odd };
            outside_checked += 1;
            if rgb_dist(color, target) <= tol * 0.65 {
                outside_matches += 1;
            }
        }
        if x0 + bw + margin_x <= w {
            let color = sample_cell_bg_rgb(image, x0 as f64 + bw as f64, cy, sw, sh);
            let target = if r % 2 == 0 { mu_even } else { mu_odd };
            outside_checked += 1;
            if rgb_dist(color, target) <= tol * 0.65 {
                outside_matches += 1;
            }
        }
    }
    for c in 0..8usize {
        let cx = x0 as f64 + c as f64 * sw;
        if y0 >= margin_y {
            let color = sample_cell_bg_rgb(image, cx, y0 as f64 - sh, sw, sh);
            let target = if c % 2 == 1 { mu_even } else { mu_odd };
            outside_checked += 1;
            if rgb_dist(color, target) <= tol * 0.65 {
                outside_matches += 1;
            }
        }
        if y0 + bh + margin_y <= h {
            let color = sample_cell_bg_rgb(image, cx, y0 as f64 + bh as f64, sw, sh);
            let target = if c % 2 == 0 { mu_even } else { mu_odd };
            outside_checked += 1;
            if rgb_dist(color, target) <= tol * 0.65 {
                outside_matches += 1;
            }
        }
    }
    if outside_checked > 0 {
        let outside_frac = outside_matches as f64 / outside_checked as f64;
        if outside_frac > 0.35 {
            exterior_penalty = (outside_frac - 0.35) * 0.45;
        }
    }

    // 4. Outer-boundary jump bonus to distinguish exact board edge from a ±1 px jitter.
    let mut border_sum = 0.0f64;
    let mut border_count = 0usize;
    if x0 > 0 && x0 < w {
        let mut s = 0.0f64;
        for y in y0..(y0 + bh) {
            s += f64::from(vert_diff[y * w + x0].min(180.0));
        }
        border_sum += s / bh as f64;
        border_count += 1;
    }
    let rx = x0 + bw;
    if rx < w {
        let mut s = 0.0f64;
        for y in y0..(y0 + bh) {
            s += f64::from(vert_diff[y * w + rx].min(180.0));
        }
        border_sum += s / bh as f64;
        border_count += 1;
    }
    if y0 > 0 && y0 < h {
        let mut s = 0.0f64;
        for x in x0..(x0 + bw) {
            s += f64::from(horiz_diff[y0 * w + x].min(180.0));
        }
        border_sum += s / bw as f64;
        border_count += 1;
    }
    let by_end = y0 + bh;
    if by_end < h {
        let mut s = 0.0f64;
        for x in x0..(x0 + bw) {
            s += f64::from(horiz_diff[by_end * w + x].min(180.0));
        }
        border_sum += s / bw as f64;
        border_count += 1;
    }
    let border_score = if border_count > 0 {
        ((border_sum / border_count as f64) / 35.0).clamp(0.0, 1.0)
    } else {
        0.5
    };

    let raw = 0.45 * consistency + 0.30 * grid_score + 0.15 * sep_score + 0.10 * border_score;
    (raw - exterior_penalty).clamp(0.0, 1.0)
}

fn sample_cell_bg_rgb(image: &RgbImage, x0: f64, y0: f64, sw: f64, sh: f64) -> [f64; 3] {
    let max_x = image.width().saturating_sub(1);
    let max_y = image.height().saturating_sub(1);
    let mut rs = Vec::with_capacity(12);
    let mut gs = Vec::with_capacity(12);
    let mut bs = Vec::with_capacity(12);

    // Sample near the middle of each cell edge (avoids both pieces and corner coordinates).
    let pts = [
        (0.35, 0.07),
        (0.50, 0.07),
        (0.65, 0.07),
        (0.35, 0.93),
        (0.50, 0.93),
        (0.65, 0.93),
        (0.07, 0.35),
        (0.07, 0.50),
        (0.07, 0.65),
        (0.93, 0.35),
        (0.93, 0.50),
        (0.93, 0.65),
    ];
    for (fx, fy) in pts {
        let px = ((x0 + fx * sw).floor() as u32).min(max_x);
        let py = ((y0 + fy * sh).floor() as u32).min(max_y);
        let p = image.get_pixel(px, py).0;
        rs.push(f64::from(p[0]));
        gs.push(f64::from(p[1]));
        bs.push(f64::from(p[2]));
    }
    [
        median_f64(&mut rs),
        median_f64(&mut gs),
        median_f64(&mut bs),
    ]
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
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f64::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 {
        values[mid]
    } else {
        (values[mid - 1] + values[mid]) * 0.5
    }
}

fn rgb_dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    let dr = a[0] - b[0];
    let dg = a[1] - b[1];
    let db = a[2] - b[2];
    (dr * dr + dg * dg + db * db).sqrt()
}

fn sample_bilinear_u8(image: &RgbImage, x: f64, y: f64) -> Rgb<u8> {
    let max_x = image.width().saturating_sub(1);
    let max_y = image.height().saturating_sub(1);
    let x0 = (x.floor() as u32).min(max_x);
    let y0 = (y.floor() as u32).min(max_y);
    let x1 = (x0 + 1).min(max_x);
    let y1 = (y0 + 1).min(max_y);
    let fx = (x - f64::from(x0)).clamp(0.0, 1.0);
    let fy = (y - f64::from(y0)).clamp(0.0, 1.0);

    let p00 = image.get_pixel(x0, y0).0;
    let p10 = image.get_pixel(x1, y0).0;
    let p01 = image.get_pixel(x0, y1).0;
    let p11 = image.get_pixel(x1, y1).0;

    let mut out = [0u8; 3];
    for c in 0..3 {
        let top = f64::from(p00[c]) * (1.0 - fx) + f64::from(p10[c]) * fx;
        let bot = f64::from(p01[c]) * (1.0 - fx) + f64::from(p11[c]) * fx;
        let v = top * (1.0 - fy) + bot * fy;
        out[c] = v.round().clamp(0.0, 255.0) as u8;
    }
    Rgb(out)
}

fn solve_linear_8x8(mut a: [[f64; 8]; 8], mut b: [f64; 8]) -> Result<[f64; 8], VisionError> {
    for col in 0..8usize {
        let mut pivot_row = col;
        let mut max_abs = a[col][col].abs();
        for (row, a_row) in a.iter().enumerate().skip(col + 1) {
            let v = a_row[col].abs();
            if v > max_abs {
                max_abs = v;
                pivot_row = row;
            }
        }
        if !max_abs.is_finite() || max_abs < 1e-12 {
            return Err(VisionError::SingularHomography {
                reason: format!("near-zero pivot at column {col}"),
            });
        }
        if pivot_row != col {
            a.swap(pivot_row, col);
            b.swap(pivot_row, col);
        }

        let pivot = a[col][col];
        for row in (col + 1)..8 {
            let factor = a[row][col] / pivot;
            a[row][col] = 0.0;
            for c in (col + 1)..8 {
                a[row][c] -= factor * a[col][c];
            }
            b[row] -= factor * b[col];
        }
    }

    let mut x = [0.0f64; 8];
    for row in (0..8usize).rev() {
        let mut sum = b[row];
        for c in (row + 1)..8 {
            sum -= a[row][c] * x[c];
        }
        let diag = a[row][row];
        if !diag.is_finite() || diag.abs() < 1e-12 {
            return Err(VisionError::SingularHomography {
                reason: format!("zero diagonal during back-substitution at row {row}"),
            });
        }
        x[row] = sum / diag;
    }
    Ok(x)
}

fn det_3x3(m: &[[f64; 3]; 3]) -> f64 {
    m[0][0] * (m[1][1] * m[2][2] - m[1][2] * m[2][1])
        - m[0][1] * (m[1][0] * m[2][2] - m[1][2] * m[2][0])
        + m[0][2] * (m[1][0] * m[2][1] - m[1][1] * m[2][0])
}

fn is_invertible_3x3(m: &[[f64; 3]; 3]) -> bool {
    let det = det_3x3(m);
    det.is_finite() && det.abs() > 1e-12
}
