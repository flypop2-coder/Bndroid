//! Pure camera, audio and GNSS policy shared by the handset APK and
//! host unit tests. Inputs describe capabilities, never OEM model names.

/// Smaller is better. Prefer the requested aspect, then native output
/// close to a bounded target. Never assume a 12 MP/4:3 stream exists.
pub fn stream_score(w: i32, h: i32, aspect_w: i32, aspect_h: i32, pixels: i32) -> i64 {
    if [w, h, aspect_w, aspect_h]
        .iter()
        .any(|dim| !(1..=32_768).contains(dim))
        || !(1..=64_000_000).contains(&pixels)
    {
        return i64::MAX;
    }
    let area = i64::from(w) * i64::from(h);
    let target = i64::from(pixels);
    let a = i64::from(w.max(h)) * i64::from(aspect_h.min(aspect_w));
    let b = i64::from(h.min(w)) * i64::from(aspect_h.max(aspect_w));
    let aspect_cost = 10_000_000 * (a - b).abs() / a.max(b);
    // Keep an oversized RAW/high-resolution JPEG out of ordinary capture.
    // Some small sensors expose only a single (larger) stream.
    let overshoot = if area > target * 5 / 4 { 20_000_000 } else { 0 };
    overshoot + aspect_cost + 1_000_000 * (area - target).abs() / target
}

pub fn rotation(sensor: i32, display: i32, front: bool) -> i32 {
    if ![sensor, display]
        .iter()
        .all(|n| matches!(n, 0 | 90 | 180 | 270))
    {
        return 0;
    }
    (sensor + if front { display } else { -display }).rem_euclid(360)
}

/// Undo horizontal selfie reflection, then the clockwise view rotation.
/// Android metering coordinates use the unrotated, unmirrored active array.
pub fn sensor_point(x: f32, y: f32, rotation: i32, front: bool) -> (f32, f32) {
    if !(x.is_finite() && y.is_finite()) {
        return (0.5, 0.5);
    }
    let x = if front { 1.0 - x } else { x }.clamp(0., 1.);
    let y = y.clamp(0., 1.);
    match rotation {
        0 => (x, y),
        90 => (y, 1. - x),
        180 => (1. - x, 1. - y),
        270 => (1. - y, x),
        _ => (0.5, 0.5),
    }
}

/// Metering square, cropped to the frame's effective aspect and bounded
/// by the active array even at extreme corners.
pub fn meter_center(
    point: f32,
    axis: i32,
    cross: i32,
    view_axis: i32,
    view_cross: i32,
    half: i32,
) -> i32 {
    if [axis, cross, view_axis, view_cross, half]
        .iter()
        .any(|v| !(1..=65_536).contains(v))
        || half * 2 >= axis
        || !point.is_finite()
    {
        return axis.max(0) / 2;
    }
    let span = (cross as f32 * view_axis as f32 / view_cross as f32).min(axis as f32);
    let at = (axis as f32 - span) * 0.5 + point.clamp(0.0, 1.0) * span;
    (at as i32).clamp(half, axis - half)
}

/// Even crop origins avoid half a chroma sample on older YUV pipelines.
pub fn crop_inset(pixels: i32, ratio: f32) -> i32 {
    if !(4..=65_536).contains(&pixels) || !ratio.is_finite() || ratio <= 1.0 {
        return 0;
    }
    let span = (pixels as f32 / ratio.min(12.0)) as i32;
    ((pixels - span.max(2)) / 2) & !1
}

pub fn zoom(low: f32, high: f32, value: f32) -> f32 {
    if !([low, high, value].iter().all(|x| x.is_finite()) && 0.0 < low && low <= 1. && high >= 1.) {
        return 1.;
    }
    value.clamp(low, high.min(12.))
}

/// A single requested fix may include a recent cached reading. Never show
/// an old position as a successful new fix or invent an accuracy.
pub fn valid_fix(lat: f64, lon: f64, meters: f32, age_ms: i64) -> bool {
    (-90.0..=90.0).contains(&lat)
        && (-180.0..=180.0).contains(&lon)
        && meters.is_finite()
        && meters > 0.
        && (0..=30_000).contains(&age_ms)
}

pub const RECORD_LIMIT_MS: i32 = 30 * 60 * 1000;
pub fn record_duration(started: i64, now: i64, paused_at: i64, paused_ms: i64) -> i64 {
    let end = if paused_at > 0 {
        paused_at.min(now)
    } else {
        now
    };
    end.saturating_sub(started)
        .saturating_sub(paused_ms.max(0))
        .max(0)
}
pub const RECORD_BYTES: i64 = 128 * 1024 * 1024;
pub fn valid_audio(duration: i64, bytes: i64) -> bool {
    (200..=i64::from(RECORD_LIMIT_MS) + 2_000).contains(&duration)
        && (256..=RECORD_BYTES + 65536).contains(&bytes)
}

/// An ordinary number only. Do not synthesize USSD, service codes, pause
/// sequences, post-dial digits, URIs or arbitrary commands from an intent.
pub fn digit_allowed(length: i32, key: i32) -> bool {
    (0..=31).contains(&length) && ((48..=57).contains(&key) || (length == 0 && key == 43))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stream_order_is_not_vendor_dependent() {
        for (w, h) in [(1920, 1080), (320, 240), (8000, 6000), (0, 1080), (-5, -4)] {
            assert!(
                stream_score(1440, 1080, 4, 3, 1_555_200) < stream_score(w, h, 4, 3, 1_555_200)
            );
        }
        assert_eq!(stream_score(600, 800, 4, 3, 480_000), 0);
        assert_eq!(stream_score(i32::MAX, i32::MAX, 4, 3, 5), i64::MAX);
        assert_eq!(zoom(0.5, 20., 19.), 12.);
        assert_eq!(zoom(0.75, 3., 0.1), 0.75);
        assert_eq!(zoom(5., 1., f32::NAN), 1.);
    }
    #[test]
    fn autofocus_obeys_rotation_mirroring_and_crop() {
        assert_eq!(rotation(270, 90, true), 0);
        assert_eq!(rotation(90, 270, false), 180);
        assert_eq!(sensor_point(0., 1., 90, false), (1., 1.));
        assert_eq!(sensor_point(0., 1., 90, true), (1., 0.));
        assert_eq!(sensor_point(1., 0., 270, false), (1., 1.));
        assert_eq!(meter_center(0., 4000, 3000, 4, 3, 150), 150);
        assert_eq!(meter_center(1., 4000, 3000, 4, 3, 150), 3850);
        assert_eq!(meter_center(0., 3000, 4000, 9, 16, 150), 375);
        assert_eq!(meter_center(f32::NAN, 4000, 3000, 4, 3, 150), 2000);
    }
    #[test]
    fn validate_hardware_results_before_reporting_success() {
        assert!(valid_fix(0., 0., 1000., 30000));
        assert!(!valid_fix(f64::NAN, 0., 10., 0));
        assert!(!valid_fix(91., 0., 10., 1000));
        assert!(!valid_fix(23., 110., 0., 1000));
        assert!(!valid_fix(23., 110., 8., 30001));
        assert!(!valid_fix(23., 110., 8., -1));
        assert!(valid_audio(5_000, 60_000));
        assert!(!valid_audio(0, 60_000));
        assert!(!valid_audio(5_000, i64::MAX));
        assert!(!valid_audio(5_000, 0));
        assert!(digit_allowed(0, 43));
        assert!(digit_allowed(1, 48));
        assert!(!digit_allowed(32, 49));
        for ch in b"+*#,;/" {
            assert!(!digit_allowed(1, i32::from(*ch)))
        }
    }
}
