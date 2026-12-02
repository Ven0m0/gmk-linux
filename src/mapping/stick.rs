//! Stick normalization, rotation, deadzone, and response curves.
//!
//! The mapper is deliberately small and allocation-free: it runs for every
//! input report, so the trigonometric rotation is precomputed once when the
//! mapper is built. It performs no smoothing, filtering, or rescaling.

use serde::Deserialize;

/// Selectable response curve.
#[derive(Debug, Clone, Copy, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ResponseCurve {
    /// Pass the normalized value through unchanged.
    #[default]
    Linear,
    /// Legacy cubic response, `1.8 * x^3`, clamped to `[-1.0, 1.0]`.
    Cubic,
}

/// Validated stick settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StickSettings {
    /// Clockwise rotation in degrees on screen (Y grows downward).
    pub rotation_deg: f64,
    /// Radial deadzone in normalized units, `0.0..=1.0`.
    pub deadzone: f64,
    pub response: ResponseCurve,
    pub invert_x: bool,
    pub invert_y: bool,
}

impl Default for StickSettings {
    fn default() -> Self {
        Self {
            rotation_deg: 0.0,
            deadzone: 0.10,
            response: ResponseCurve::Linear,
            invert_x: false,
            invert_y: false,
        }
    }
}

/// Mapped stick position in `[-1.0, 1.0]`, using Linux axis orientation
/// (negative X is left, negative Y is up).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct StickOutput {
    pub x: f32,
    pub y: f32,
}

impl StickOutput {
    pub const ZERO: Self = Self { x: 0.0, y: 0.0 };

    /// Converts a normalized axis to the signed 16-bit output range used by
    /// `ABS_X`/`ABS_Y`. `-1.0` maps to `-32768` and `1.0` maps to `32767`.
    pub fn to_i16(self) -> (i16, i16) {
        (axis_to_i16(self.x), axis_to_i16(self.y))
    }

    /// True when both axes are exactly neutral.
    pub const fn is_neutral(self) -> bool {
        self.x == 0.0 && self.y == 0.0
    }
}

/// Normalizes one signed axis to `[-1.0, 1.0]`.
///
/// The denominators are asymmetric on purpose: `i16::MIN` has one more value
/// than `i16::MAX`, so negative values divide by 32768 and non-negative values
/// divide by 32767. This maps both endpoints exactly and keeps zero at zero.
pub fn normalize_axis(value: i16) -> f32 {
    if value < 0 {
        f32::from(value) / 32768.0
    } else {
        f32::from(value) / 32767.0
    }
}

/// Converts a normalized axis back to the signed 16-bit output range.
pub fn axis_to_i16(value: f32) -> i16 {
    let scaled = if value < 0.0 { value * 32768.0 } else { value * 32767.0 };
    scaled.round().clamp(f32::from(i16::MIN), f32::from(i16::MAX)) as i16
}

/// Applies a configured response curve to one normalized axis.
fn apply_curve(value: f32, curve: ResponseCurve) -> f32 {
    match curve {
        ResponseCurve::Linear => value,
        // The legacy curve is intentionally kept literal: it reduces small
        // inputs and saturates above |x| ~ 0.82.
        ResponseCurve::Cubic => (1.8 * value * value * value).clamp(-1.0, 1.0),
    }
}

/// Maps raw `i16` axes through inversion, rotation, deadzone, and response.
#[derive(Debug, Clone, Copy)]
pub struct StickMapper {
    settings: StickSettings,
    cos: f32,
    sin: f32,
}

impl StickMapper {
    pub fn new(settings: StickSettings) -> Self {
        let radians = settings.rotation_deg.to_radians() as f32;
        Self {
            settings,
            cos: radians.cos(),
            sin: radians.sin(),
        }
    }

    pub const fn settings(&self) -> StickSettings {
        self.settings
    }

    /// Maps one raw stick sample.
    ///
    /// Order: normalize, invert, rotate, radial deadzone, response, clamp.
    /// The deadzone is applied to the vector magnitude; at or below it the
    /// output is exactly neutral. Above it the magnitude is preserved, with no
    /// rescaling to fill the remaining range.
    pub fn map(&self, x: i16, y: i16) -> StickOutput {
        let mut x = normalize_axis(x);
        let mut y = normalize_axis(y);

        if self.settings.invert_x {
            x = -x;
        }
        if self.settings.invert_y {
            y = -y;
        }

        if self.settings.rotation_deg != 0.0 {
            let rotated_x = x * self.cos - y * self.sin;
            let rotated_y = x * self.sin + y * self.cos;
            x = rotated_x;
            y = rotated_y;
        }

        let magnitude = (x * x + y * y).sqrt();
        if magnitude <= self.settings.deadzone as f32 {
            return StickOutput::ZERO;
        }

        StickOutput {
            x: apply_curve(x, self.settings.response).clamp(-1.0, 1.0),
            y: apply_curve(y, self.settings.response).clamp(-1.0, 1.0),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mapper(settings: StickSettings) -> StickMapper {
        StickMapper::new(settings)
    }

    fn assert_close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-4, "expected {expected}, got {actual}");
    }

    #[test]
    fn normalization_hits_both_endpoints_exactly() {
        assert_eq!(normalize_axis(i16::MIN), -1.0);
        assert_eq!(normalize_axis(i16::MAX), 1.0);
        assert_eq!(normalize_axis(0), 0.0);
        assert_eq!(normalize_axis(-1), -1.0 / 32768.0);
        assert_eq!(normalize_axis(1), 1.0 / 32767.0);
    }

    #[test]
    fn default_mapping_keeps_linux_orientation() {
        let mapper = mapper(StickSettings::default());

        let right = mapper.map(32767, 0);
        assert_close(right.x, 1.0);
        assert_close(right.y, 0.0);

        let left = mapper.map(i16::MIN, 0);
        assert_close(left.x, -1.0);

        let down = mapper.map(0, 32767);
        assert_close(down.y, 1.0);

        let up = mapper.map(0, i16::MIN);
        assert_close(up.y, -1.0);
    }

    #[test]
    fn inversion_flips_only_the_selected_axis() {
        let inverted_x = mapper(StickSettings {
            invert_x: true,
            ..StickSettings::default()
        });
        let output = inverted_x.map(32767, 32767);
        assert_close(output.x, -1.0);
        assert_close(output.y, 1.0);

        let inverted_y = mapper(StickSettings {
            invert_y: true,
            ..StickSettings::default()
        });
        let output = inverted_y.map(32767, 32767);
        assert_close(output.x, 1.0);
        assert_close(output.y, -1.0);
    }

    #[test]
    fn rotation_uses_precomputed_clockwise_angles() {
        let base = StickSettings {
            deadzone: 0.0,
            ..StickSettings::default()
        };

        let output = mapper(StickSettings {
            rotation_deg: 0.0,
            ..base
        })
        .map(32767, 0);
        assert_close(output.x, 1.0);
        assert_close(output.y, 0.0);

        let output = mapper(StickSettings {
            rotation_deg: 90.0,
            ..base
        })
        .map(32767, 0);
        assert_close(output.x, 0.0);
        assert_close(output.y, 1.0);

        let output = mapper(StickSettings {
            rotation_deg: 180.0,
            ..base
        })
        .map(32767, 0);
        assert_close(output.x, -1.0);
        assert_close(output.y, 0.0);

        let output = mapper(StickSettings {
            rotation_deg: 360.0,
            ..base
        })
        .map(32767, 0);
        assert_close(output.x, 1.0);
        assert_close(output.y, 0.0);
    }

    #[test]
    fn rotation_preserves_magnitude_for_diagonals() {
        let settings = StickSettings {
            rotation_deg: 45.0,
            deadzone: 0.0,
            ..StickSettings::default()
        };
        let output = mapper(settings).map(16384, 16384);
        let magnitude = (output.x * output.x + output.y * output.y).sqrt();
        let expected = (normalize_axis(16384).powi(2) * 2.0).sqrt();
        assert_close(magnitude, expected);
    }

    #[test]
    fn deadzone_is_inclusive_and_does_not_rescale() {
        let settings = StickSettings {
            deadzone: 0.5,
            ..StickSettings::default()
        };
        let mapper = mapper(settings);

        // Negative values divide by 32768, so -16384 is exactly -0.5 and sits
        // on the inclusive deadzone boundary.
        assert!(mapper.map(-16384, 0).is_neutral());
        assert!(mapper.map(-16383, 0).is_neutral());

        // Positive values divide by 32767, so 16384 is just outside 0.5.
        let just_outside = mapper.map(16384, 0);
        assert!(!just_outside.is_neutral());
        assert_close(just_outside.x, 16384.0 / 32767.0);

        let just_outside = mapper.map(-16385, 0);
        assert!(!just_outside.is_neutral());
        assert_close(just_outside.x, -16385.0 / 32768.0);
    }

    #[test]
    fn zero_deadzone_only_neutralizes_exact_center() {
        let mapper = mapper(StickSettings {
            deadzone: 0.0,
            ..StickSettings::default()
        });
        assert!(mapper.map(0, 0).is_neutral());
        assert!(!mapper.map(1, 0).is_neutral());
    }

    #[test]
    fn deadzone_of_one_neutralizes_axis_extremes() {
        let mapper = mapper(StickSettings {
            deadzone: 1.0,
            ..StickSettings::default()
        });
        assert!(mapper.map(32767, 0).is_neutral());
        assert!(mapper.map(0, i16::MIN).is_neutral());
        // The deadzone is radial: a corner has magnitude sqrt(2), above 1.0.
        assert!(!mapper.map(i16::MIN, i16::MIN).is_neutral());
    }

    #[test]
    fn linear_response_passes_values_through() {
        let mapper = mapper(StickSettings {
            deadzone: 0.0,
            response: ResponseCurve::Linear,
            ..StickSettings::default()
        });
        assert_close(mapper.map(16384, 0).x, 0.5);
        assert_close(mapper.map(-16384, 0).x, -0.5);
    }

    #[test]
    fn cubic_response_matches_the_legacy_formula_and_clamps() {
        let mapper = mapper(StickSettings {
            deadzone: 0.0,
            response: ResponseCurve::Cubic,
            ..StickSettings::default()
        });

        assert_close(mapper.map(16384, 0).x, 0.225);
        assert_close(mapper.map(-16384, 0).x, -0.225);
        assert_close(mapper.map(i16::MAX, 0).x, 1.0);
        assert_close(mapper.map(i16::MIN, 0).x, -1.0);
    }

    #[test]
    fn output_is_clamped_to_the_normalized_range() {
        let mapper = mapper(StickSettings {
            deadzone: 0.0,
            ..StickSettings::default()
        });
        let output = mapper.map(i16::MAX, i16::MAX);
        assert!(output.x <= 1.0 && output.y <= 1.0);

        let output = mapper.map(i16::MIN, i16::MIN);
        assert!(output.x >= -1.0 && output.y >= -1.0);
    }

    #[test]
    fn axis_to_i16_matches_the_output_range() {
        assert_eq!(axis_to_i16(-1.0), i16::MIN);
        assert_eq!(axis_to_i16(1.0), i16::MAX);
        assert_eq!(axis_to_i16(0.0), 0);
        assert_eq!(axis_to_i16(-0.5), -16384);
        assert_eq!(axis_to_i16(0.5), 16384);
        assert_eq!(axis_to_i16(2.0), i16::MAX);
        assert_eq!(axis_to_i16(-2.0), i16::MIN);
    }
}
