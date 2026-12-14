//! Encode three wallpapers while preserving every legacy 12-bit code for
//! wallpaper 0 or 1. Unused dimming values carry the third scene.
const LEVELS: i32 = 157;
const SPARE: i32 = 256 - LEVELS;

pub fn pack(dim: i32, locale: i32, scene: i32, light: bool) -> Option<i32> {
    if !(0..LEVELS).contains(&dim) || !(0..4).contains(&locale) || !(0..3).contains(&scene) {
        return None;
    }
    let labels = locale | (i32::from(light) << 2);
    Some(if scene != 2 {
        dim | (labels << 8) | (scene << 11)
    } else {
        let code = labels * LEVELS + dim;
        ((code / SPARE) << 8) | (LEVELS + code % SPARE)
    })
}
/// Decoded fields in a wider word for the two Android draw adapters.
pub fn decode(code: i32) -> Option<i32> {
    if !(0..4096).contains(&code) {
        return None;
    }
    let dim = code & 255;
    if dim < LEVELS {
        return Some(code);
    }
    let value = (code >> 8) * SPARE + dim - LEVELS;
    (value < 8 * LEVELS).then_some((value % LEVELS) | ((value / LEVELS) << 8) | (2 << 11))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn round_trip_every_pair_of_device_settings() {
        let mut used = [false; 4096];
        for scene in 0..=2 {
            for dim in 0..LEVELS {
                for locale in 0..4 {
                    for light in [false, true] {
                        let encoded = pack(dim, locale, scene, light).unwrap();
                        assert!(!used[encoded as usize]);
                        used[encoded as usize] = true;
                        let bits = dim | (locale << 8) | (i32::from(light) << 10) | (scene << 11);
                        if scene < 2 {
                            assert_eq!(encoded, bits)
                        }
                        assert_eq!(decode(encoded), Some(bits));
                    }
                }
            }
        }
        for (code, valid) in used.into_iter().enumerate() {
            assert_eq!(decode(code as i32).is_some(), valid)
        }
        assert_eq!(decode(-1), None);
        assert_eq!(decode(4096), None);
    }
}
