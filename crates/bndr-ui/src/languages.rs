//! Localized shell strings and a bounded, allocation-free raster font.
use super::*;

include!(concat!(env!("OUT_DIR"), "/languages.rs"));

fn row(key: &str) -> Option<&'static [&'static str; 4]> {
    STRINGS
        .binary_search_by(|r| r[0].cmp(key))
        .ok()
        .map(|i| &STRINGS[i])
}

pub(super) fn translate(language: UiLanguage, source: &str) -> &str {
    if language == UiLanguage::English {
        return source;
    }
    row(source).map_or(source, |r| r[language as usize])
}

pub(super) fn date(
    time: MobileTimeSnapshot,
    language: UiLanguage,
    short: bool,
) -> MobileTextBuffer<24> {
    if language == UiLanguage::English || !time.available {
        return if short {
            time.short_date_text()
        } else {
            time.long_date_text()
        };
    }
    let mut result = MobileTextBuffer::new();
    result.push_decimal_day(time.month);
    result.push_bytes(translate(language, "Month unit").as_bytes());
    if language == UiLanguage::Korean {
        result.push_byte(b' ');
    }
    result.push_decimal_day(time.day);
    result.push_bytes(translate(language, "Day unit").as_bytes());
    result.push_byte(b' ');
    let weekday = core::str::from_utf8(WEEKDAY_LONG_NAMES[usize::from(time.weekday)]).unwrap();
    result.push_bytes(translate(language, weekday).as_bytes());
    result
}

pub(super) fn target(language: UiLanguage, shade: bool) -> ShellRect {
    ShellRect::new(
        32 + 166 * language as u16,
        if shade { 1336 } else { 1196 },
        158,
        88,
    )
}

pub(super) fn hit(x: u16, y: u16, shade: bool) -> Option<MobilePressedTarget> {
    UiLanguage::ALL
        .into_iter()
        .find(|l| target(*l, shade).contains(x, y))
        .map(MobilePressedTarget::Language)
}

pub(super) fn picker(canvas: &mut Canvas<'_>, model: &MobileModel, shade: bool) {
    let y = i32::from(target(UiLanguage::English, shade).y) / SCALE;
    canvas.text_role(
        24,
        y - 24,
        "Language",
        MobileTextRole::Label,
        model.text_secondary(),
    );
    let names = row("English").expect("language names");
    for language in UiLanguage::ALL {
        let bounds = target(language, shade);
        let x = i32::from(bounds.x) / SCALE;
        let width = i32::from(bounds.width) / SCALE;
        let height = i32::from(bounds.height) / SCALE;
        let selected = model.language == language;
        let pressed =
            model.shade_open == shade && model.is_pressed(MobilePressedTarget::Language(language));
        let background = if pressed {
            pressed_surface_color_ref(model)
        } else if selected {
            model.accent()
        } else {
            model.surface_color(true)
        };
        canvas.rounded_rect(DRect::new(x, y, width, height), 17, background);
        canvas.text_center_fitted(
            x + width / 2,
            y + 14,
            names[language as usize],
            MobileTextRole::Label,
            bounds.width - 12,
            if selected && !pressed {
                model.on_accent()
            } else {
                model.text_primary()
            },
        );
    }
}

// Each sorted record contains a little-endian key and a 2-bit alpha tile.
// The high byte selects an optional regional variant of the common glyph.
const FONT: &[u8] = include_bytes!("../assets/alpine/cjk.bin");
const SIDE: usize = 24;
const RECORD: usize = 4 + SIDE * SIDE / 4;

fn find(key: u32) -> Option<&'static [u8]> {
    let (mut left, mut right) = (0, FONT.len() / RECORD);
    while left < right {
        let mid = (left + right) / 2;
        let data = &FONT[mid * RECORD..(mid + 1) * RECORD];
        let code = u32::from_le_bytes([data[0], data[1], data[2], data[3]]);
        match code.cmp(&key) {
            core::cmp::Ordering::Less => left = mid + 1,
            core::cmp::Ordering::Greater => right = mid,
            core::cmp::Ordering::Equal => return Some(&data[4..]),
        }
    }
    None
}

fn size(role: MobileTextRole) -> u8 {
    match role {
        MobileTextRole::Label | MobileTextRole::Caption => 24,
        MobileTextRole::Body => 28,
        MobileTextRole::Title => 36,
        MobileTextRole::Headline => 48,
        MobileTextRole::Display => 80,
    }
}

pub(super) fn advance(role: MobileTextRole, character: char) -> Option<u8> {
    find(character as u32).map(|_| size(role))
}

pub(super) fn draw(
    canvas: &mut Canvas<'_>,
    x: i32,
    y: i32,
    role: MobileTextRole,
    character: char,
    color: u32,
) -> Option<u8> {
    let code = character as u32;
    let bitmap = match canvas.language {
        UiLanguage::Japanese | UiLanguage::Korean => find(code | ((canvas.language as u32) << 24)),
        _ => None,
    }
    .or_else(|| find(code))?;
    let width = i32::from(size(role));
    let top = y + (i32::from(role.line_height_px()) - width) / 2;
    let first = top.max(canvas.first_row as i32).max(canvas.clip_top_y_px);
    let last = (top + width)
        .min(canvas.last_row() as i32)
        .min(canvas.clip_bottom_y_px);
    for py in first..last {
        let row = ((py - top) * 2 + 1) as usize * SIDE / (2 * width as usize);
        for px in x.max(canvas.clip_left_x_px)..(x + width).min(canvas.clip_right_x_px) {
            let column = ((px - x) * 2 + 1) as usize * SIDE / (2 * width as usize);
            let i = row * SIDE + column;
            let level = (bitmap[i / 4] >> (2 * (i % 4))) & 3;
            canvas.blend_pixel(px, py, color, u32::from(level) * 85);
        }
    }
    Some(size(role))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UiAppearance;

    #[test]
    fn all_shell_strings_have_glyphs_and_language_controls() {
        assert_eq!(FONT.len() % RECORD, 0);
        for l in UiLanguage::ALL {
            assert_eq!(UiLanguage::from_tag(l.tag()), Some(l));
            let a = UiAppearance::new(true, true)
                .with_accessibility(true, true)
                .applying(l.action());
            assert_eq!(a.language(), l);
            assert_eq!(UiAppearance::from_flags(a.flags()), Ok(a));
            assert_eq!(
                a.applying(crate::UiAppearanceAction::ToggleTheme)
                    .language(),
                l
            );
            for r in STRINGS {
                assert_eq!(translate(l, r[0]), r[l as usize]);
                for ch in r[l as usize].chars().filter(|c| !c.is_ascii()) {
                    assert!(find(ch as u32).is_some(), "missing {ch} in {}", r[0]);
                }
            }
            for shade in [true, false] {
                let bounds = target(l, shade);
                assert_eq!(
                    hit(bounds.x + 79, bounds.y + 44, shade),
                    Some(MobilePressedTarget::Language(l))
                );
                assert_eq!(hit(bounds.x + bounds.width, bounds.y, shade), None);
            }
        }
    }

    #[test]
    fn dates_use_the_selected_language() {
        let time = MobileTimeSnapshot::from_unix_seconds(0);
        assert_eq!(
            date(time, UiLanguage::Chinese, false).as_str(),
            "1月1日 星期四"
        );
        assert_eq!(
            date(time, UiLanguage::Japanese, true).as_str(),
            "1月1日 木曜日"
        );
        assert_eq!(
            date(time, UiLanguage::Korean, false).as_str(),
            "1월 1일 목요일"
        );
    }
}
