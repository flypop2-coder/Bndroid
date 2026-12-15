//! Compare content away from the system bars, cursor, keyboard and buttons.
//! A round trip must change AND restore the content, not just switch focus.
use super::{App, Pixels};
use std::ops::RangeInclusive;

type Region = [usize; 4];
type Check = (&'static str, &'static str, Region, RangeInclusive<usize>);

pub(super) fn count(a: &Pixels, b: &Pixels, [x, y, w, h]: Region) -> usize {
    (y..y + h)
        .map(|row| {
            let i = 3 * (row * 720 + x);
            let j = i + 3 * w;
            a.rgb[i..j]
                .chunks_exact(3)
                .zip(b.rgb[i..j].chunks_exact(3))
                .filter(|(p, q)| p.iter().zip(*q).any(|(x, y)| x.abs_diff(*y) > 28))
                .count()
        })
        .sum()
}

pub(super) fn checks(app: App, sdk: bool) -> Vec<Check> {
    let offset = if sdk { 48 } else { 0 };
    let body = [20, 176, 680, 1080];
    let changed = |a, b, r, min| (a, b, r, min..=usize::MAX);
    let stable = |a, b, r, max| (a, b, r, 0..=max);
    match app {
        App::Calculator => {
            let display = [30, 162 + offset, 660, 530 - 2 * offset];
            vec![
                changed("activity", "six", display, 180),
                changed("six", "multiply", display, 160),
                changed("multiply", "expression", display, 200),
                changed("expression", "product", display, 240),
                changed("product", "erased-unit", display, 150),
                changed("erased-unit", "cleared", display, 150),
                changed("cleared", "four", display, 150),
                changed("four", "literal", display, 180),
                changed("literal", "answer", display, 100),
                // Compare only the large result. The history above it
                // should differ between the product and the literal.
                stable("product", "answer", [30, 580 - offset, 660, 117], 16),
                changed(
                    "product",
                    "answer",
                    [30, 190 + offset, 660, 320 - 2 * offset],
                    200,
                ),
            ]
        }
        App::Calendar => {
            let head = [125, 139 + offset, 470, 86];
            let grid = [20, 275 + offset, 680, 985];
            vec![
                changed("activity", "next-month", head, 100),
                changed("activity", "next-month", grid, 900),
                stable("activity", "this-month", grid, 25),
                changed("this-month", "last-month", head, 100),
                changed("this-month", "last-month", grid, 900),
                changed("next-month", "last-month", head, 100),
                stable("activity", "restored-month", head, 20),
                stable("activity", "restored-month", grid, 25),
            ]
        }
        App::Stopwatch => {
            let watch = [40, 136, 640, 820];
            vec![
                changed("activity", "stopwatch", body, 2000),
                changed("stopwatch", "running", watch, 100),
                changed("running", "elapsed", watch, 100),
                changed("elapsed", "paused", [30, 1120, 660, 300], 250),
                stable("paused", "still", watch, 10),
                changed("still", "clock", body, 2000),
                // The current time and date may change during the journey.
                stable("activity", "clock", [25, 535, 670, 570], 36),
                stable("activity", "clock", [25, 1225, 670, 302], 46),
            ]
        }
        App::Notebook => {
            let line = [16, 136 + offset, 670, 118];
            vec![
                changed("activity", "note", line, 440),
                changed("note", "edited", line, 260),
                // Compare only the upper stems. The Android spellchecker
                // may underline a word after the following space.
                stable("note", "edited", [33, 159 + offset, 90, 29], 12),
                changed("activity", "note", [33, 159 + offset, 90, 29], 180),
            ]
        }
        App::Puzzles => vec![
            changed("activity", "sudoku", body, 9000),
            changed("sudoku", "easy-board", body, 8500),
        ],
        App::Sudoku => vec![
            changed("activity", "dismissed", body, 90000),
            changed("dismissed", "new-game", [326, 478, 384, 995], 2900),
            changed("new-game", "easy", body, 7000),
        ],
        App::MapDownload => vec![stable("activity", "download-ready", body, 30)],
        App::Markor => vec![
            changed("activity", "view", body, 3200),
            changed("view", "intro-3", body, 3200),
            changed("intro-3", "intro-4", body, 3200),
            changed("intro-4", "final-slide", body, 3200),
        ],
    }
}

/// The no-data state has a large blue download icon, a dark two-line
/// description and a full-width blue action. A splash, error dialog or
/// permission request cannot pass just by remaining unchanged.
pub(super) fn map_download(image: &Pixels) -> anyhow::Result<()> {
    let blue = |[r, g, b]: [u8; 3]| r < 80 && (120..=188).contains(&g) && b > 210;
    let count = |[x, y, w, h]: Region, test: fn([u8; 3]) -> bool| {
        (y..y + h)
            .map(|row| {
                (x..x + w)
                    .filter(|&col| test(image.color(col, row)))
                    .count()
            })
            .sum::<usize>()
    };
    anyhow::ensure!(
        count([260, 375, 200, 332], blue) >= 2500
            && count([40, 695, 640, 300], |p| p.iter().all(|&c| c < 160)) >= 1500
            && count([44, 1320, 632, 264], blue) >= 26000,
        "地图没有显示可下载的概览和按钮。"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn excludes_bars_and_counts_one_difference_per_pixel() {
        let image = || Pixels {
            width: 720,
            height: 1600,
            rgb: vec![0; 720 * 1600 * 3],
        };
        let a = image();
        let mut b = image();
        b.rgb[0] = 255;
        let i = (300 * 720 + 120) * 3;
        b.rgb[i..i + 6].copy_from_slice(&[150, 150, 150, 20, 20, 20]);
        let r = [120, 300, 50, 50];
        assert_eq!(count(&a, &b, r), 1);
        assert_eq!(count(&a, &b, [121, 300, 50, 50]), 0);
        assert_eq!(count(&a, &a, r), 0);
    }
}
