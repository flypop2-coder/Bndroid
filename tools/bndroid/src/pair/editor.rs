//! First and second lines of the Notes fixture. Android font metrics change
//! the vertical origin and advance of both lines when the locale changes.
//! Detect the runs from ink, retaining each row's absolute position.
use super::capture::Frame;
use anyhow::{Result, ensure};

const X: usize = 74;
const Y: usize = 305;
const W: usize = 206;
const H: usize = 165;
const CARET: [u8; 3] = [0, 133, 119];

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Line {
    top: usize,
    pixels: Vec<u8>,
}
impl Line {
    // A paste may add digits at the end but must preserve the entire prefix.
    pub fn extends(&self, original: &Self, end: usize) -> bool {
        let edge = (end - X) * 3;
        self.top == original.top
            && self.pixels.len() == original.pixels.len()
            && self.pixels != original.pixels
            && self
                .pixels
                .chunks_exact(W * 3)
                .zip(original.pixels.chunks_exact(W * 3))
                .all(|(new, old)| {
                    new[..edge] == old[..edge] && old[edge..].iter().all(|&p| p == 255)
                })
    }
}

pub(super) fn lines(frame: &Frame, caret_x: usize, count: usize) -> Result<Vec<Line>> {
    inspect(frame.crop(X, Y, W, H), caret_x, count)
}

fn inspect(mut body: Vec<u8>, caret_x: usize, count: usize) -> Result<Vec<Line>> {
    // A caret is either off, or a solid four-pixel bar. Never discard a
    // whole column of text or treat any other colour as a cursor.
    let mut first = None;
    let mut last = 0;
    let mut height = 0;
    let mut spans: Vec<(usize, usize)> = Vec::new();
    for (i, row) in body.chunks_exact_mut(W * 3).enumerate() {
        let edge = (caret_x - X) * 3;
        let cursor = &mut row[edge..edge + 12];
        if cursor.chunks_exact(3).all(|px| px == CARET) {
            cursor.fill(255);
            first.get_or_insert(i);
            last = i;
            height += 1;
        }
        ensure!(
            !row.chunks_exact(3).any(|px| px == CARET),
            "unexpected cursor"
        );
        if row.iter().any(|&p| p != 255) {
            match spans.last_mut() {
                Some((_, end)) if *end == i => *end += 1,
                _ => spans.push((i, i + 1)),
            }
        }
    }
    ensure!(
        spans.len() == count
            && spans
                .iter()
                .all(|(begin, end)| (24..=48).contains(&(end - begin))),
        "unexpected draft line count or height"
    );
    if let Some(top) = first {
        let &(begin, end) = spans.last().unwrap();
        ensure!(
            (44..=68).contains(&height)
                && top + height == last + 1
                && top <= begin
                && last + 1 >= end,
            "misplaced or incomplete cursor"
        );
    }
    Ok(spans
        .into_iter()
        .map(|(start, end)| Line {
            top: Y + start,
            pixels: body[start * W * 3..end * W * 3].to_vec(),
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn fill(p: &mut [u8], x: usize, y: usize, w: usize, h: usize, color: [u8; 3]) {
        for row in y..y + h {
            for col in x..x + w {
                let i = 3 * ((row - Y) * W + col - X);
                p[i..i + 3].copy_from_slice(&color)
            }
        }
    }
    #[test]
    fn compare_every_glyph_when_fonts_change_line_advance() {
        for (first, second, h) in [(326, 382, 48), (342, 409, 58)] {
            let mut body = vec![255; W * H * 3];
            fill(&mut body, 82, first, 148, 39, [28, 28, 30]);
            let [original]: [_; 1] = inspect(body.clone(), 230, 1).unwrap().try_into().unwrap();
            fill(&mut body, 81, second, 41, 30, [28, 28, 30]);
            let mut caret = body.clone();
            fill(&mut caret, 123, second - 8, 4, h, CARET);
            let before = inspect(body.clone(), 123, 2).unwrap();
            assert_eq!(before, inspect(caret.clone(), 123, 2).unwrap());
            assert_eq!(before[0], original);
            fill(&mut body, 125, second, 42, 30, [28, 28, 30]);
            let after = inspect(body.clone(), 167, 2).unwrap();
            assert!(after[1].extends(&before[1], 123));
            for (x, y) in [
                (147, first),
                (90, second),
                (125, second),
                (166, second + 29),
            ] {
                let mut damaged = body.clone();
                fill(&mut damaged, x, y, 1, 1, [255; 3]);
                assert_ne!(inspect(damaged, 167, 2).unwrap(), after);
            }
            fill(&mut caret, 123, second, 1, 1, [255; 3]);
            assert!(inspect(caret, 123, 2).is_err());
            fill(&mut body, 140, second - 8, 4, h, CARET);
            assert!(inspect(body, 167, 2).is_err());
        }
    }
}
