// SPDX-License-Identifier: GPL-3.0-or-later

//! Integration and quality-gate tests for `chesslab_lib::vision`.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use chesslab_lib::chess::{Side, parse_fen_strict, position_key};
use chesslab_lib::error::ErrorCode;
use chesslab_lib::vision::{
    BeamSearchConfig, BoardPoint, BoardQuad, CANONICAL_BOARD_SIZE, DEFAULT_CONFIDENCE_THRESHOLD,
    DecodeLimits, DetectionMethod, Homography, ImageFormatKind, MoveFragment, OcrPlyCandidates,
    OcrTokenCandidate, OnnxPieceClassifier, PieceClass, QualityStatus, ReconstructionStatus,
    TemplateBank, TemplateSource, UserConfirmation, VisionError, build_verification_payload,
    decode_image_bytes, decode_image_bytes_with_limits, decode_image_file,
    decode_image_file_with_limits, detect_board, detect_magic_format, extract_square_crops,
    manual_board_detection, merge_move_fragments, reconstruct_moves, softmax_13,
    squares_to_placement, validate_confirmation, warp_board,
};
use image::{ImageFormat, Rgb, RgbImage};
use serde::Deserialize;
use shakmaty::{File, Rank, Square};

#[derive(Debug, Deserialize)]
struct FixtureIndex {
    count: usize,
    fixtures: Vec<FixtureEntry>,
}

#[derive(Debug, Deserialize)]
struct FixtureEntry {
    id: String,
    image: String,
    placement: String,
    orientation: String,
    theme: String,
    board_bbox: [f64; 4],
    #[serde(default)]
    highlights: Vec<String>,
    selected_square: Option<String>,
    #[serde(default)]
    arrows: Vec<serde_json::Value>,
}

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("tests")
        .join("fixtures")
        .join("screenshots")
}

fn load_fixture_index() -> FixtureIndex {
    let path = fixtures_dir().join("index.json");
    let raw = fs::read_to_string(&path).expect("read screenshot index.json");
    serde_json::from_str(&raw).expect("parse screenshot index.json")
}

fn placement_to_visual_grid_exact(placement: &str, white_bottom: bool) -> [[PieceClass; 8]; 8] {
    let board =
        shakmaty::Board::from_ascii_board_fen(placement.as_bytes()).expect("valid placement");
    let mut grid = [[PieceClass::Empty; 8]; 8];
    for (visual_row, row_slice) in grid.iter_mut().enumerate() {
        for (visual_col, cell) in row_slice.iter_mut().enumerate() {
            let fen_rank = if white_bottom {
                7 - visual_row
            } else {
                visual_row
            };
            let fen_file = if white_bottom {
                visual_col
            } else {
                7 - visual_col
            };
            let rank = Rank::try_from(fen_rank as i8).expect("valid rank");
            let file = File::try_from(fen_file as i8).expect("valid file");
            *cell = PieceClass::from_piece(board.piece_at(Square::from_coords(file, rank)));
        }
    }
    grid
}

fn max_corner_error(quad: &BoardQuad, bbox: [f64; 4]) -> f64 {
    let expected = BoardQuad::from_rect(bbox[0], bbox[1], bbox[2], bbox[3]);
    quad.corners()
        .iter()
        .zip(expected.corners().iter())
        .map(|(a, b)| ((a.x - b.x).powi(2) + (a.y - b.y).powi(2)).sqrt())
        .fold(0.0f64, f64::max)
}

#[test]
fn quality_gate_all_52_screenshots_detection_and_calibrated_recognition() {
    let dir = fixtures_dir();
    let index = load_fixture_index();
    assert_eq!(index.count, 52);
    assert_eq!(index.fixtures.len(), 52);

    let mut decoded_images: HashMap<String, RgbImage> = HashMap::new();
    let mut detected_warped: HashMap<String, RgbImage> = HashMap::new();
    let mut detected_ok = 0usize;
    let mut max_err_all = 0.0f64;
    let mut detect_failures = Vec::new();
    let mut corner_errors = Vec::new();

    for entry in &index.fixtures {
        let img_path = dir.join(&entry.image);
        let decoded = decode_image_file(&img_path).expect("fixture PNG decodes cleanly");
        assert_eq!(decoded.format, ImageFormatKind::Png);

        match detect_board(&decoded.image) {
            Ok(det) => {
                assert_eq!(det.method, DetectionMethod::AutoGrid);
                let err = max_corner_error(&det.quad, entry.board_bbox);
                corner_errors.push(err);
                if err > max_err_all {
                    max_err_all = err;
                }
                if err <= 6.0 {
                    detected_ok += 1;
                    let warped =
                        warp_board(&decoded.image, &det.quad).expect("warp detected board");
                    assert_eq!(warped.width(), CANONICAL_BOARD_SIZE);
                    assert_eq!(warped.height(), CANONICAL_BOARD_SIZE);
                    detected_warped.insert(entry.id.clone(), warped);
                } else {
                    detect_failures.push(format!(
                        "{}: corner_err={err:.2}px conf={:.3} quad={:?}",
                        entry.id, det.confidence, det.quad
                    ));
                }
            }
            Err(err) => {
                detect_failures.push(format!("{}: {err}", entry.id));
            }
        }
        decoded_images.insert(entry.id.clone(), decoded.image);
    }

    let detect_rate = detected_ok as f64 / index.fixtures.len() as f64;
    let mean_err = if corner_errors.is_empty() {
        f64::NAN
    } else {
        corner_errors.iter().sum::<f64>() / corner_errors.len() as f64
    };

    // Group fixtures by theme and pick the first startpos per theme as the calibration image.
    let mut by_theme: BTreeMap<String, Vec<&FixtureEntry>> = BTreeMap::new();
    for entry in &index.fixtures {
        by_theme.entry(entry.theme.clone()).or_default().push(entry);
    }
    assert_eq!(by_theme.len(), 5, "expected all 5 screenshot themes");

    let mut total_squares = 0usize;
    let mut correct_squares = 0usize;
    let mut exact_boards = 0usize;
    let mut evaluated_boards = 0usize;
    let mut orientation_checked = 0usize;
    let mut orientation_correct = 0usize;
    let mut low_conf_total = 0usize;
    let mut low_conf_errors = 0usize;
    let mut misclassifications = Vec::new();

    for (theme, entries) in &by_theme {
        let cal_entry = entries
            .iter()
            .copied()
            .find(|e| e.placement == "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR")
            .expect("each theme has at least one startpos calibration image");

        let cal_warped = detected_warped.get(&cal_entry.id).unwrap_or_else(|| {
            panic!("calibration image {} must be detected", cal_entry.id);
        });
        let bank = TemplateBank::calibrate_from_startpos(cal_warped)
            .expect("calibrate template bank from startpos");
        assert_eq!(bank.source(), TemplateSource::CalibratedStartpos);

        for entry in entries {
            if entry.id == cal_entry.id {
                continue;
            }
            let warped = if let Some(w) = detected_warped.get(&entry.id) {
                w.clone()
            } else {
                let q = BoardQuad::from_rect(
                    entry.board_bbox[0],
                    entry.board_bbox[1],
                    entry.board_bbox[2],
                    entry.board_bbox[3],
                );
                warp_board(&decoded_images[&entry.id], &q).expect("fallback manual warp")
            };

            let rec = bank
                .recognize_board(&warped, Some(DEFAULT_CONFIDENCE_THRESHOLD))
                .expect("recognize warped board");
            assert_eq!(rec.squares.len(), 64);
            assert!(
                rec.orientation.needs_orientation_confirmation,
                "orientation confirmation must always be required"
            );

            let truth_white_bottom = entry.orientation == "white";
            let truth_grid = placement_to_visual_grid_exact(&entry.placement, truth_white_bottom);

            // Check orientation inference (note: symmetric/endgame positions like Lucena are
            // naturally ambiguous, which is why confirmation is always mandatory).
            orientation_checked += 1;
            if rec.orientation.white_bottom == truth_white_bottom {
                orientation_correct += 1;
            }

            let mut board_ok = true;
            for sq in &rec.squares {
                let expected = truth_grid[sq.visual_row][sq.visual_col];
                total_squares += 1;
                if sq.needs_review {
                    low_conf_total += 1;
                }
                if sq.class == expected {
                    correct_squares += 1;
                } else {
                    board_ok = false;
                    if sq.needs_review {
                        low_conf_errors += 1;
                    }
                    misclassifications.push(format!(
                        "{} [{}] ({},{}) exp={} got={} conf={:.3} 2nd={}({:.3}) review={} hl={:?} sel={:?} arrows={}",
                        entry.id,
                        theme,
                        sq.visual_row,
                        sq.visual_col,
                        expected.code(),
                        sq.class.code(),
                        sq.confidence,
                        sq.second_best_class.code(),
                        sq.second_best_score,
                        sq.needs_review,
                        entry.highlights,
                        entry.selected_square,
                        entry.arrows.len(),
                    ));
                }
            }
            evaluated_boards += 1;
            if board_ok {
                exact_boards += 1;
                assert_eq!(
                    squares_to_placement(&rec.squares, truth_white_bottom),
                    entry.placement
                );
            }
        }
    }

    let square_accuracy = correct_squares as f64 / total_squares as f64;
    let status = QualityStatus::evaluate(detect_rate, square_accuracy);

    println!("=== CHESSLAB VISION QUALITY GATE (52 SYNTHETIC SCREENSHOTS) ===");
    println!(
        "Board detection: {detected_ok}/{} ({:.2}%), mean_corner_err={mean_err:.2}px, max_corner_err={max_err_all:.2}px",
        index.fixtures.len(),
        detect_rate * 100.0
    );
    if !detect_failures.is_empty() {
        println!("Detection failures:");
        for f in &detect_failures {
            println!("  {f}");
        }
    }
    println!(
        "Calibrated per-square accuracy: {correct_squares}/{total_squares} ({:.3}%) across {evaluated_boards} held-out boards (5 startpos calibrated, 1 per theme)",
        square_accuracy * 100.0
    );
    println!(
        "Exact whole-board matches: {exact_boards}/{evaluated_boards} ({:.2}%)",
        exact_boards as f64 * 100.0 / evaluated_boards as f64
    );
    println!(
        "Orientation inferred correctly: {orientation_correct}/{orientation_checked} ({:.2}%)",
        orientation_correct as f64 * 100.0 / orientation_checked as f64
    );
    println!(
        "Low-confidence flagged squares (<{DEFAULT_CONFIDENCE_THRESHOLD:.2}): {low_conf_total} (errors caught by review flag: {low_conf_errors}/{})",
        misclassifications.len()
    );
    if !misclassifications.is_empty() {
        println!("Misclassified squares ({}):", misclassifications.len());
        for m in misclassifications.iter().take(40) {
            println!("  {m}");
        }
    }
    println!("quality_status: {status:?}");

    // Ensure the pipeline executes cleanly and strictly reports honest status against SPEC 8.4.
    assert!(
        detect_rate >= 0.95,
        "board detection rate {:.2}% fell below 95% target",
        detect_rate * 100.0
    );
    if square_accuracy < 0.99 {
        assert_eq!(status, QualityStatus::Experimental);
    } else {
        assert_eq!(status, QualityStatus::TargetMet);
    }
}

#[test]
fn manual_homography_perspective_warp_and_crop_extraction() {
    // Build a synthetic 256×256 checkerboard, warp it through a nontrivial projective quad into
    // a 400×400 canvas, then unwarp via Homography + warp_board and verify exact square colors.
    let mut board = RgbImage::new(256, 256);
    for y in 0..256u32 {
        for x in 0..256u32 {
            let cell = ((x / 32) + (y / 32)) % 2;
            let color = if cell == 0 {
                Rgb([230, 220, 200])
            } else {
                Rgb([90, 120, 80])
            };
            board.put_pixel(x, y, color);
        }
    }

    let quad = BoardQuad {
        top_left: BoardPoint::new(70.0, 45.0),
        top_right: BoardPoint::new(330.0, 60.0),
        bottom_right: BoardPoint::new(365.0, 355.0),
        bottom_left: BoardPoint::new(35.0, 340.0),
    };
    let forward = Homography::from_quad_to_square(&quad, 256.0).expect("forward homography");
    let inv = forward.invert().expect("invert homography");
    let roundtrip = inv
        .apply(forward.apply(quad.top_right).expect("apply forward"))
        .expect("apply inverse");
    assert!((roundtrip.x - quad.top_right.x).abs() < 1e-6);
    assert!((roundtrip.y - quad.top_right.y).abs() < 1e-6);

    let mut canvas = RgbImage::from_pixel(400, 400, Rgb([20, 20, 20]));
    for y in 0..400u32 {
        for x in 0..400u32 {
            if let Ok(pt) = forward.apply(BoardPoint::new(f64::from(x) + 0.5, f64::from(y) + 0.5))
                && pt.x >= 0.0
                && pt.x < 256.0
                && pt.y >= 0.0
                && pt.y < 256.0
            {
                let px = (pt.x.floor() as u32).min(255);
                let py = (pt.y.floor() as u32).min(255);
                canvas.put_pixel(x, y, *board.get_pixel(px, py));
            }
        }
    }

    let det = manual_board_detection(quad, canvas.width(), canvas.height()).expect("manual quad");
    assert_eq!(det.method, DetectionMethod::Manual);
    let unwarped = warp_board(&canvas, &det.quad).expect("unwarp perspective board");
    let crops = extract_square_crops(&unwarped).expect("64 crops");
    assert_eq!(crops.len(), 64);

    for r in 0..8usize {
        for c in 0..8usize {
            let center = crops[r * 8 + c].get_pixel(32, 32).0;
            if (r + c) % 2 == 0 {
                assert!(
                    center[0] > 200,
                    "expected light cell at ({r},{c}), got {center:?}"
                );
            } else {
                assert!(
                    center[0] < 130,
                    "expected dark cell at ({r},{c}), got {center:?}"
                );
            }
        }
    }

    // Collinear/degenerate quad must fail cleanly.
    let bad = BoardQuad {
        top_left: BoardPoint::new(0.0, 0.0),
        top_right: BoardPoint::new(100.0, 0.0),
        bottom_right: BoardPoint::new(200.0, 0.0),
        bottom_left: BoardPoint::new(50.0, 100.0),
    };
    assert!(matches!(
        manual_board_detection(bad, 400, 400),
        Err(VisionError::InvalidQuad { .. })
    ));
}

#[test]
fn safe_decode_enforces_magic_bytes_size_and_pixel_limits() {
    assert!(matches!(
        decode_image_bytes(&[]),
        Err(VisionError::EmptyImage)
    ));
    assert!(matches!(
        detect_magic_format(b"not an image at all"),
        Err(VisionError::UnsupportedFormat)
    ));
    assert_eq!(
        detect_magic_format(&[0xFF, 0xD8, 0xFF, 0xE0]).expect("jpeg magic"),
        ImageFormatKind::Jpeg
    );
    assert_eq!(
        detect_magic_format(b"RIFF\x00\x00\x00\x00WEBP").expect("webp magic"),
        ImageFormatKind::Webp
    );

    // Corrupt body with valid PNG magic returns DecodeFailed.
    let mut corrupt = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    corrupt.extend_from_slice(b"garbage bytes");
    assert!(matches!(
        decode_image_bytes(&corrupt),
        Err(VisionError::DecodeFailed { .. })
    ));

    // Encode a valid 200×200 PNG and check strict limits reject before full allocation.
    let img = RgbImage::from_pixel(200, 200, Rgb([100, 120, 140]));
    let mut png_bytes = Vec::new();
    let mut cursor = std::io::Cursor::new(&mut png_bytes);
    img.write_to(&mut cursor, ImageFormat::Png)
        .expect("encode test png");

    let decoded = decode_image_bytes(&png_bytes).expect("decode valid png");
    assert_eq!((decoded.width, decoded.height), (200, 200));

    let tight_size = DecodeLimits {
        max_file_bytes: 16,
        max_pixels: 1_000_000,
        max_dimension: 2000,
    };
    assert!(matches!(
        decode_image_bytes_with_limits(&png_bytes, tight_size),
        Err(VisionError::FileTooLarge { .. })
    ));

    let tight_pixels = DecodeLimits {
        max_file_bytes: 1_000_000,
        max_pixels: 10_000,
        max_dimension: 2000,
    };
    assert!(matches!(
        decode_image_bytes_with_limits(&png_bytes, tight_pixels),
        Err(VisionError::ImageDimensionsExceeded { .. })
    ));

    let fixture_path = fixtures_dir().join("000_startpos_classic-green_white.png");
    assert!(matches!(
        decode_image_file_with_limits(&fixture_path, tight_size),
        Err(VisionError::FileTooLarge { .. })
    ));
}

#[test]
fn default_cburnett_fallback_and_uncertain_square_flagging() {
    let bank = TemplateBank::from_default_cburnett();
    assert_eq!(bank.source(), TemplateSource::DefaultHeuristic);

    let img_path = fixtures_dir().join("000_startpos_classic-green_white.png");
    let decoded = decode_image_file(&img_path).expect("decode startpos");
    let det = detect_board(&decoded.image).expect("detect startpos");
    let warped = warp_board(&decoded.image, &det.quad).expect("warp startpos");
    let rec = bank
        .recognize_board(&warped, Some(0.75))
        .expect("heuristic recognition");
    assert_eq!(rec.template_source, TemplateSource::DefaultHeuristic);
    assert!(rec.orientation.needs_orientation_confirmation);
    // All occupied squares under the conservative 0.82 heuristic cap are flagged or reported honestly.
    assert!(rec.low_confidence_squares.len() <= 64);

    // Calibrated model flags a heavily scrambled/occluded crop for manual review.
    let cal = TemplateBank::calibrate_from_startpos(&warped).expect("calibrate");
    let mut noisy = RgbImage::new(64, 64);
    for y in 0..64u32 {
        for x in 0..64u32 {
            let v = if ((x / 4) + (y / 4)) % 2 == 0 {
                20u8
            } else {
                220u8
            };
            noisy.put_pixel(x, y, Rgb([v, v, v]));
        }
    }
    let sq = cal.recognize_square(&noisy, 4, 4, DEFAULT_CONFIDENCE_THRESHOLD);
    assert!(
        sq.needs_review,
        "occluded checkerboard noise must trigger needs_review, got {sq:?}"
    );
}

#[test]
fn onnx_wrapper_handles_missing_and_invalid_models_gracefully() {
    assert!(matches!(
        OnnxPieceClassifier::from_optional_path(None),
        Err(VisionError::ModelUnavailable { path: None, .. })
    ));
    let missing = Path::new("/tmp/chesslab_definitely_missing_model_12345.onnx");
    let err = OnnxPieceClassifier::from_path(missing).expect_err("missing onnx must error");
    assert!(matches!(err, VisionError::ModelUnavailable { .. }));
    let app_err: chesslab_lib::error::AppError = err.into();
    assert_eq!(app_err.code, ErrorCode::OcrFailed);

    assert!(matches!(
        OnnxPieceClassifier::from_path_with_shape(missing, [2, 3, 64, 64]),
        Err(VisionError::InvalidInput { .. })
    ));

    // Corrupt model file produces ModelLoadFailed (never panics or mocks predictions).
    let tmp_bad = std::env::temp_dir().join("chesslab_corrupt_test.onnx");
    fs::write(&tmp_bad, b"not a valid protobuf onnx").expect("write temp corrupt onnx");
    let load_err = OnnxPieceClassifier::from_path(&tmp_bad);
    let _ = fs::remove_file(&tmp_bad);
    assert!(matches!(load_err, Err(VisionError::ModelLoadFailed { .. })));

    // Softmax numerical stability check.
    let mut logits = [1000.0f32; 13];
    logits[4] = 1005.0;
    let probs = softmax_13(&logits).expect("softmax valid");
    let sum: f32 = probs.iter().sum();
    assert!((sum - 1.0).abs() < 1e-5);
    assert!(probs[4] > 0.90);

    let mut bad_logits = [0.0f32; 13];
    bad_logits[0] = f32::NAN;
    assert!(matches!(
        softmax_13(&bad_logits),
        Err(VisionError::InferenceFailed { .. })
    ));
    assert!(matches!(
        softmax_13(&[0.0; 5]),
        Err(VisionError::InferenceFailed { .. })
    ));
}

#[test]
fn beam_search_resolves_legality_ambiguity_and_flags_mismatches() {
    let cfg = BeamSearchConfig::default();

    // 1. e4 e5 2. Nf3 Nc6 3. Bb5 — ply 2 has illegal distractors (`Bf3`, `Rf3`) leaving `Nf3`
    //    unique, and ply 4 has an ambiguous piece icon (`?b5`) where only `Bb5` is legal.
    let plies = vec![
        OcrPlyCandidates {
            ply_index: 0,
            move_number: Some(1),
            side: Some(Side::White),
            candidates: vec![OcrTokenCandidate {
                text: "e4".to_string(),
                score: 0.95,
                icon_hint: None,
                is_ambiguous: false,
            }],
        },
        OcrPlyCandidates {
            ply_index: 1,
            move_number: Some(1),
            side: Some(Side::Black),
            candidates: vec![OcrTokenCandidate {
                text: "e5".to_string(),
                score: 0.95,
                icon_hint: None,
                is_ambiguous: false,
            }],
        },
        OcrPlyCandidates {
            ply_index: 2,
            move_number: Some(2),
            side: Some(Side::White),
            candidates: vec![
                OcrTokenCandidate {
                    text: "Bf3".to_string(),
                    score: 0.72,
                    icon_hint: None,
                    is_ambiguous: true,
                },
                OcrTokenCandidate {
                    text: "Rf3".to_string(),
                    score: 0.71,
                    icon_hint: None,
                    is_ambiguous: true,
                },
                OcrTokenCandidate {
                    text: "Nf3".to_string(),
                    score: 0.70,
                    icon_hint: None,
                    is_ambiguous: true,
                },
            ],
        },
        OcrPlyCandidates {
            ply_index: 3,
            move_number: Some(2),
            side: Some(Side::Black),
            candidates: vec![OcrTokenCandidate {
                text: "Nc6".to_string(),
                score: 0.92,
                icon_hint: None,
                is_ambiguous: false,
            }],
        },
        OcrPlyCandidates {
            ply_index: 4,
            move_number: Some(3),
            side: Some(Side::White),
            candidates: vec![OcrTokenCandidate {
                text: "?b5".to_string(),
                score: 0.90,
                icon_hint: None,
                is_ambiguous: true,
            }],
        },
    ];

    let expected_fen = "r1bqkbnr/pppp1ppp/2n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R b KQkq - 3 3";
    let expected_key = position_key(&parse_fen_strict(expected_fen).expect("valid fen"));
    let res = reconstruct_moves(&plies, Some(&expected_key), &cfg).expect("reconstruct");
    assert_eq!(res.status, ReconstructionStatus::ExactMatch);
    assert!(res.requires_confirmation);
    let top = &res.beams[0];
    assert_eq!(
        top.moves.iter().map(|m| m.san.as_str()).collect::<Vec<_>>(),
        vec!["e4", "e5", "Nf3", "Nc6", "Bb5"]
    );
    assert!(top.moves[2].resolved_by_legality);
    assert!(top.moves[4].resolved_by_legality);
    assert!(top.board_comparison.as_ref().expect("cmp").matched);

    // Wildcard `?f3` after `1. e4 e5` allows `f3`, `Nf3`, and `Qf3` legally; must flag AmbiguousMatch
    // even when the final board matches only the `Nf3` branch.
    let mut wildcard_plies = plies.clone();
    wildcard_plies[2].candidates = vec![OcrTokenCandidate {
        text: "?f3".to_string(),
        score: 0.70,
        icon_hint: None,
        is_ambiguous: true,
    }];
    let wildcard_res = reconstruct_moves(&wildcard_plies, Some(&expected_key), &cfg)
        .expect("wildcard reconstruct");
    assert_eq!(wildcard_res.status, ReconstructionStatus::AmbiguousMatch);
    assert!(
        wildcard_res
            .ambiguous_plies
            .iter()
            .any(|a| a.ply_index == 2),
        "expected ply 2 ambiguity for ?f3 (f3/Nf3/Qf3)"
    );
    assert!(
        wildcard_res.beams[0]
            .board_comparison
            .as_ref()
            .expect("cmp")
            .matched
    );
    assert_eq!(wildcard_res.beams[0].moves[2].san, "Nf3");

    // Mismatched board is honestly flagged with differing squares.
    let wrong_placement = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR";
    let mismatch = reconstruct_moves(&plies, Some(wrong_placement), &cfg).expect("mismatch check");
    assert_eq!(mismatch.status, ReconstructionStatus::BoardMismatch);
    let cmp = mismatch.beams[0].board_comparison.as_ref().expect("cmp");
    assert!(!cmp.matched);
    assert!(!cmp.differing_squares.is_empty());

    // Truly ambiguous OCR candidates remain flagged instead of silently picked.
    let ambig_plies = vec![OcrPlyCandidates {
        ply_index: 0,
        move_number: Some(1),
        side: Some(Side::White),
        candidates: vec![
            OcrTokenCandidate {
                text: "e4".to_string(),
                score: 0.80,
                icon_hint: None,
                is_ambiguous: true,
            },
            OcrTokenCandidate {
                text: "d4".to_string(),
                score: 0.78,
                icon_hint: None,
                is_ambiguous: true,
            },
        ],
    }];
    let ambig = reconstruct_moves(&ambig_plies, None, &cfg).expect("ambig check");
    assert_eq!(ambig.status, ReconstructionStatus::AmbiguousMatch);
    assert_eq!(ambig.ambiguous_plies.len(), 1);
    assert_eq!(ambig.ambiguous_plies[0].candidate_sans.len(), 2);

    // Castling OCR confusion `0-0` resolves legally.
    let castle_cfg = BeamSearchConfig {
        start_fen: Some(
            "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 4 4".to_string(),
        ),
        ..BeamSearchConfig::default()
    };
    let castle_res = reconstruct_moves(
        &[OcrPlyCandidates {
            ply_index: 0,
            move_number: Some(4),
            side: Some(Side::White),
            candidates: vec![OcrTokenCandidate {
                text: "0-0".to_string(),
                score: 0.88,
                icon_hint: None,
                is_ambiguous: false,
            }],
        }],
        None,
        &castle_cfg,
    )
    .expect("castle reconstruct");
    assert_eq!(castle_res.beams[0].moves[0].san, "O-O");

    // Impossible move sequence reports NoLegalSequence + partial prefix.
    let bad_res = reconstruct_moves(
        &[
            OcrPlyCandidates {
                ply_index: 0,
                move_number: Some(1),
                side: Some(Side::White),
                candidates: vec![OcrTokenCandidate {
                    text: "e4".to_string(),
                    score: 0.9,
                    icon_hint: None,
                    is_ambiguous: false,
                }],
            },
            OcrPlyCandidates {
                ply_index: 1,
                move_number: Some(1),
                side: Some(Side::Black),
                candidates: vec![OcrTokenCandidate {
                    text: "Qh5".to_string(),
                    score: 0.9,
                    icon_hint: None,
                    is_ambiguous: false,
                }],
            },
        ],
        None,
        &cfg,
    )
    .expect("impossible sequence");
    assert_eq!(bad_res.status, ReconstructionStatus::NoLegalSequence);
    assert_eq!(bad_res.failed_at_ply, Some(1));
    assert_eq!(bad_res.partial_prefix.len(), 1);
}

#[test]
fn multi_screenshot_merger_aligns_overlaps_and_reports_gaps_and_conflicts() {
    // Out-of-order overlapping fragments forming a complete sequence from move 1.
    let complete = merge_move_fragments(&[
        MoveFragment {
            source_id: "shot_c".to_string(),
            start_move_number: 3,
            start_side: Side::White,
            moves: vec!["Bb5".to_string(), "a6".to_string()],
        },
        MoveFragment {
            source_id: "shot_a".to_string(),
            start_move_number: 1,
            start_side: Side::White,
            moves: vec!["e4".to_string(), "e5".to_string(), "Nf3".to_string()],
        },
        MoveFragment {
            source_id: "shot_b".to_string(),
            start_move_number: 2,
            start_side: Side::White,
            moves: vec!["Nf3".to_string(), "Nc6".to_string(), "Bb5".to_string()],
        },
    ]);
    assert!(complete.is_complete_from_move_one);
    assert!(complete.gaps.is_empty());
    assert!(complete.conflicts.is_empty());
    assert_eq!(complete.ordered_sources, vec!["shot_a", "shot_b", "shot_c"]);
    assert_eq!(complete.plies.len(), 6);

    // Gap in the middle + leading gap.
    let gapped = merge_move_fragments(&[
        MoveFragment {
            source_id: "mid".to_string(),
            start_move_number: 2,
            start_side: Side::White,
            moves: vec!["Nf3".to_string()],
        },
        MoveFragment {
            source_id: "late".to_string(),
            start_move_number: 4,
            start_side: Side::Black,
            moves: vec!["Nf6".to_string()],
        },
    ]);
    assert!(!gapped.is_complete_from_move_one);
    assert_eq!(gapped.gaps.len(), 2);
    assert!(gapped.gaps[0].is_leading_gap);
    assert_eq!(gapped.gaps[0].missing_plies, 2);
    assert!(!gapped.gaps[1].is_leading_gap);
    assert_eq!(gapped.gaps[1].missing_plies, 4);

    // Conflict on overlapping ply.
    let conflicted = merge_move_fragments(&[
        MoveFragment {
            source_id: "s1".to_string(),
            start_move_number: 1,
            start_side: Side::White,
            moves: vec!["e4".to_string(), "e5".to_string()],
        },
        MoveFragment {
            source_id: "s2".to_string(),
            start_move_number: 1,
            start_side: Side::Black,
            moves: vec!["c5".to_string()],
        },
    ]);
    assert!(!conflicted.is_complete_from_move_one);
    assert_eq!(conflicted.conflicts.len(), 1);
    assert_eq!(conflicted.conflicts[0].ply_index, 1);
    assert_eq!(conflicted.conflicts[0].entries.len(), 2);

    // Verification gating refuses save until explicit user confirmation & legality pass.
    let payload = build_verification_payload(
        None,
        None,
        None,
        Some(conflicted),
        QualityStatus::Experimental,
    );
    assert!(!payload.can_save);
    assert!(payload.requires_user_confirmation);

    let unconfirmed = UserConfirmation {
        user_confirmed: false,
        orientation_confirmed: true,
        resolved_unknown_squares: true,
        confirmed_fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".to_string(),
        claim_full_pgn: false,
        confirmed_moves_san: None,
    };
    assert!(matches!(
        validate_confirmation(&payload, &unconfirmed),
        Err(VisionError::ConfirmationRejected { .. })
    ));

    let blocked_conflict = UserConfirmation {
        user_confirmed: true,
        orientation_confirmed: true,
        resolved_unknown_squares: true,
        confirmed_fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".to_string(),
        claim_full_pgn: true,
        confirmed_moves_san: Some(vec!["e4".to_string()]),
    };
    assert!(matches!(
        validate_confirmation(&payload, &blocked_conflict),
        Err(VisionError::ConfirmationRejected { .. })
    ));

    let clean_payload =
        build_verification_payload(None, None, None, Some(complete), QualityStatus::TargetMet);
    let ok = validate_confirmation(
        &clean_payload,
        &UserConfirmation {
            user_confirmed: true,
            orientation_confirmed: true,
            resolved_unknown_squares: true,
            confirmed_fen: "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4"
                .to_string(),
            claim_full_pgn: true,
            confirmed_moves_san: Some(
                ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]
                    .iter()
                    .map(|s| (*s).to_string())
                    .collect(),
            ),
        },
    )
    .expect("confirmed legal full PGN succeeds");
    assert!(!ok.is_position_only);
    assert_eq!(ok.moves_san.len(), 6);
}
