// SPDX-License-Identifier: GPL-3.0-or-later

//! Optional ONNX CNN piece classifier wrapper built on `tract-onnx`.
//!
//! Never mocks predictions: when no `.onnx` file is configured or present, loading
//! returns [`VisionError::ModelUnavailable`].

use std::path::{Path, PathBuf};
use std::sync::Arc;

use image::RgbImage;
use serde::{Deserialize, Serialize};
use tract_onnx::prelude::*;

use super::error::VisionError;
use super::types::{CANONICAL_SQUARE_SIZE, DEFAULT_CONFIDENCE_THRESHOLD, PieceClass};

/// Per-square probability distribution emitted by the ONNX classifier.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OnnxSquarePrediction {
    pub class: PieceClass,
    pub confidence: f64,
    pub probabilities: [f32; 13],
    pub needs_review: bool,
}

/// Runtime wrapper around a compiled `tract-onnx` 13-class piece classifier.
pub struct OnnxPieceClassifier {
    model_path: PathBuf,
    input_shape: [usize; 4],
    runnable: Arc<TypedRunnableModel>,
}

impl std::fmt::Debug for OnnxPieceClassifier {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OnnxPieceClassifier")
            .field("model_path", &self.model_path)
            .field("input_shape", &self.input_shape)
            .finish_non_exhaustive()
    }
}

impl OnnxPieceClassifier {
    /// Loads a model from an optional path, returning `ModelUnavailable` when `None`.
    pub fn from_optional_path(path: Option<&Path>) -> Result<Self, VisionError> {
        match path {
            Some(p) => Self::from_path(p),
            None => Err(VisionError::ModelUnavailable {
                path: None,
                reason: "no ONNX piece classifier model path is configured".to_string(),
            }),
        }
    }

    /// Loads a model expecting default NCHW `[1, 3, 64, 64]` input tensors.
    pub fn from_path(path: impl AsRef<Path>) -> Result<Self, VisionError> {
        Self::from_path_with_shape(
            path,
            [
                1,
                3,
                CANONICAL_SQUARE_SIZE as usize,
                CANONICAL_SQUARE_SIZE as usize,
            ],
        )
    }

    /// Loads a model with an explicit `[batch, channels, height, width]` input shape.
    pub fn from_path_with_shape(
        path: impl AsRef<Path>,
        input_shape: [usize; 4],
    ) -> Result<Self, VisionError> {
        let path_ref = path.as_ref();
        let path_str = path_ref.display().to_string();

        if input_shape[0] != 1
            || (input_shape[1] != 1 && input_shape[1] != 3)
            || input_shape[2] == 0
            || input_shape[3] == 0
        {
            return Err(VisionError::InvalidInput {
                reason: format!(
                    "unsupported ONNX input shape {input_shape:?}; expected [1, 1|3, H, W]"
                ),
            });
        }

        if path_str.trim().is_empty() || !path_ref.exists() {
            return Err(VisionError::ModelUnavailable {
                path: Some(path_str),
                reason: "model file does not exist on disk".to_string(),
            });
        }
        if !path_ref.is_file() {
            return Err(VisionError::ModelUnavailable {
                path: Some(path_str),
                reason: "configured model path is not a regular file".to_string(),
            });
        }

        let fact = f32::fact(input_shape);
        let runnable = tract_onnx::onnx()
            .model_for_path(path_ref)
            .map_err(|err| VisionError::ModelLoadFailed {
                path: path_str.clone(),
                reason: err.to_string(),
            })?
            .with_input_fact(0, fact.into())
            .map_err(|err| VisionError::ModelLoadFailed {
                path: path_str.clone(),
                reason: err.to_string(),
            })?
            .into_optimized()
            .map_err(|err| VisionError::ModelLoadFailed {
                path: path_str.clone(),
                reason: err.to_string(),
            })?
            .into_runnable()
            .map_err(|err| VisionError::ModelLoadFailed {
                path: path_str,
                reason: err.to_string(),
            })?;

        Ok(Self {
            model_path: path_ref.to_path_buf(),
            input_shape,
            runnable,
        })
    }

    /// Returns the configured path of the loaded ONNX model.
    #[must_use]
    pub fn model_path(&self) -> &Path {
        &self.model_path
    }

    /// Returns the expected `[1, C, H, W]` input tensor shape.
    #[must_use]
    pub const fn input_shape(&self) -> [usize; 4] {
        self.input_shape
    }

    /// Classifies a single square crop into 13 softmax probabilities.
    pub fn classify_crop(
        &self,
        crop: &RgbImage,
        confidence_threshold: f64,
    ) -> Result<OnnxSquarePrediction, VisionError> {
        let [_n, channels, height, width] = self.input_shape;
        let data = encode_nchw_f32(crop, channels, height, width)?;
        let tensor = Tensor::from_shape(&self.input_shape, &data).map_err(|err| {
            VisionError::InferenceFailed {
                reason: err.to_string(),
            }
        })?;

        let outputs = self
            .runnable
            .run(tvec!(tensor.into_tvalue()))
            .map_err(|err| VisionError::InferenceFailed {
                reason: err.to_string(),
            })?;

        let first = outputs
            .first()
            .ok_or_else(|| VisionError::InferenceFailed {
                reason: "model produced no output tensor".to_string(),
            })?;

        let plain = first
            .try_as_plain_ram()
            .map_err(|err| VisionError::InferenceFailed {
                reason: format!("expected plain RAM output tensor: {err}"),
            })?;
        let logits = plain
            .as_slice::<f32>()
            .map_err(|err| VisionError::InferenceFailed {
                reason: format!("expected f32 output logits: {err}"),
            })?;

        if logits.len() != PieceClass::ALL.len() {
            return Err(VisionError::InferenceFailed {
                reason: format!("expected 13 output logits, got {}", logits.len()),
            });
        }

        let probs = softmax_13(logits)?;
        let mut best_idx = 0usize;
        let mut best_prob = probs[0];
        for (idx, &p) in probs.iter().enumerate().skip(1) {
            if p > best_prob {
                best_prob = p;
                best_idx = idx;
            }
        }
        let class = PieceClass::from_index(best_idx).unwrap_or(PieceClass::Empty);
        let confidence = f64::from(best_prob);
        Ok(OnnxSquarePrediction {
            class,
            confidence,
            probabilities: probs,
            needs_review: confidence < confidence_threshold,
        })
    }

    /// Classifies all 64 canonical square crops using [`DEFAULT_CONFIDENCE_THRESHOLD`] when not overridden.
    pub fn classify_board_crops(
        &self,
        crops: &[RgbImage; 64],
        confidence_threshold: Option<f64>,
    ) -> Result<Vec<OnnxSquarePrediction>, VisionError> {
        let threshold = confidence_threshold.unwrap_or(DEFAULT_CONFIDENCE_THRESHOLD);
        let mut preds = Vec::with_capacity(64);
        for crop in crops {
            preds.push(self.classify_crop(crop, threshold)?);
        }
        Ok(preds)
    }
}

fn encode_nchw_f32(
    crop: &RgbImage,
    channels: usize,
    dst_h: usize,
    dst_w: usize,
) -> Result<Vec<f32>, VisionError> {
    let src_w = crop.width();
    let src_h = crop.height();
    if src_w == 0 || src_h == 0 {
        return Err(VisionError::InferenceFailed {
            reason: "cannot encode empty square crop".to_string(),
        });
    }

    let plane_len = dst_h.saturating_mul(dst_w);
    let mut out = vec![0.0f32; channels.saturating_mul(plane_len)];

    for y in 0..dst_h {
        let sy = ((y as f64 + 0.5) * f64::from(src_h) / dst_h as f64 - 0.5)
            .clamp(0.0, f64::from(src_h.saturating_sub(1)));
        for x in 0..dst_w {
            let sx = ((x as f64 + 0.5) * f64::from(src_w) / dst_w as f64 - 0.5)
                .clamp(0.0, f64::from(src_w.saturating_sub(1)));
            let [r, g, b] = sample_bilinear_rgb(crop, sx, sy);
            let idx = y * dst_w + x;
            if channels == 1 {
                let luma = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                out[idx] = luma as f32;
            } else {
                out[idx] = (r / 255.0) as f32;
                out[plane_len + idx] = (g / 255.0) as f32;
                out[2 * plane_len + idx] = (b / 255.0) as f32;
            }
        }
    }
    Ok(out)
}

fn sample_bilinear_rgb(img: &RgbImage, x: f64, y: f64) -> [f64; 3] {
    let max_x = img.width().saturating_sub(1);
    let max_y = img.height().saturating_sub(1);
    let x0 = (x.floor() as u32).min(max_x);
    let y0 = (y.floor() as u32).min(max_y);
    let x1 = (x0 + 1).min(max_x);
    let y1 = (y0 + 1).min(max_y);
    let fx = (x - f64::from(x0)).clamp(0.0, 1.0);
    let fy = (y - f64::from(y0)).clamp(0.0, 1.0);

    let p00 = img.get_pixel(x0, y0).0;
    let p10 = img.get_pixel(x1, y0).0;
    let p01 = img.get_pixel(x0, y1).0;
    let p11 = img.get_pixel(x1, y1).0;

    let mut out = [0.0f64; 3];
    for c in 0..3 {
        let top = f64::from(p00[c]) * (1.0 - fx) + f64::from(p10[c]) * fx;
        let bot = f64::from(p01[c]) * (1.0 - fx) + f64::from(p11[c]) * fx;
        out[c] = top * (1.0 - fy) + bot * fy;
    }
    out
}

/// Computes numerically stable softmax over 13 finite logits.
pub fn softmax_13(logits: &[f32]) -> Result<[f32; 13], VisionError> {
    if logits.len() != 13 {
        return Err(VisionError::InferenceFailed {
            reason: format!("expected 13 logits for softmax, got {}", logits.len()),
        });
    }
    let mut max_val = f32::NEG_INFINITY;
    for &v in logits {
        if !v.is_finite() {
            return Err(VisionError::InferenceFailed {
                reason: "ONNX model produced non-finite logit".to_string(),
            });
        }
        if v > max_val {
            max_val = v;
        }
    }
    let mut exps = [0.0f32; 13];
    let mut sum = 0.0f32;
    for (i, &v) in logits.iter().enumerate() {
        let e = (v - max_val).exp();
        exps[i] = e;
        sum += e;
    }
    if !sum.is_finite() || sum <= 0.0 {
        return Err(VisionError::InferenceFailed {
            reason: "softmax denominator is not positive/finite".to_string(),
        });
    }
    for e in &mut exps {
        *e /= sum;
    }
    Ok(exps)
}
