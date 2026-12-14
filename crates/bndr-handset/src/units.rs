//! Offline conversion. All supported pairs are affine transformations.
//! The inverse always uses the same constants as the forward transform.
pub const PAIRS: usize = 10;
const TABLE: [(f64, f64); PAIRS] = [
    (1.0 / 1.609344, 0.0),                    // kilometres → international miles
    (1.0 / 0.3048, 0.0),                      // metres → feet
    (1.0 / 2.54, 0.0),                        // centimetres → inches
    (1.0 / 0.45359237, 0.0),                  // kilograms → pounds
    (9.0 / 5.0, 32.0),                        // degrees Celsius → Fahrenheit
    (1.0 / 3.785411784, 0.0),                 // litres → US liquid gallons
    (1.0 / 3.6, 0.0),                         // kilometres per hour → metres per second
    (1.0 / 0.09290304, 0.0),                  // square metres → square feet
    (60.0, 0.0),                              // hours → minutes
    (1_000_000_000.0 / 1_073_741_824.0, 0.0), // GB → GiB
];
pub fn convert(pair: i32, reverse: bool, input: f64) -> Option<f64> {
    let &(scale, offset) = TABLE.get(usize::try_from(pair).ok()?)?;
    let value = if reverse {
        (input - offset) / scale
    } else {
        input * scale + offset
    };
    value.is_finite().then_some(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_values_and_round_trips() {
        assert_eq!(convert(4, false, 0.0), Some(32.0));
        assert_eq!(convert(4, true, 212.0), Some(100.0));
        assert_eq!(convert(4, false, -40.0), Some(-40.0));
        assert_eq!(convert(6, false, 36.0), Some(10.0));
        for pair in 0..PAIRS as i32 {
            for n in [-100.0, 0.0, 1.0, 36.7, 999_999.9] {
                let result = convert(pair, false, n).unwrap();
                assert!((convert(pair, true, result).unwrap() - n).abs() < 1.0e-8);
            }
        }
        for invalid in [f64::NAN, f64::INFINITY, f64::MAX] {
            assert!(convert(3, false, invalid).is_none())
        }
        assert!(convert(-1, false, 1.0).is_none());
        assert!(convert(PAIRS as i32, false, 1.0).is_none());
    }
}
