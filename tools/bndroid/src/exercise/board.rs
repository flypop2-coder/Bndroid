//! Detect the rendered 9×9 grid rather than guessing generation time.
//! No OCR, solution data, test hooks or app process access is involved.
use super::{Action, App, Pixels, Plan, Step};
use anyhow::{Context, Result, ensure};
use std::path::Path;

#[derive(Clone, Debug, Eq, PartialEq)]
struct Board {
    x: [usize; 10],
    y: [usize; 10],
    ink: [u32; 81],
}
fn runs(iter: impl Iterator<Item = usize>) -> Vec<usize> {
    let mut end = None;
    let mut start = 0;
    let mut out = Vec::new();
    for pos in iter {
        if end != pos.checked_sub(1) || end.is_none() {
            if let Some(last) = end
                && last - start <= 7
            {
                out.push((last + start) / 2)
            }
            start = pos;
        }
        end = Some(pos);
    }
    if let Some(last) = end
        && last - start <= 7
    {
        out.push((last + start) / 2)
    }
    out
}

fn axis(lines: &[usize]) -> Option<[usize; 10]> {
    let mut found = None;
    for slice in lines.windows(10) {
        let width = slice[9] - slice[0];
        if !(600..=696).contains(&width) {
            continue;
        }
        if slice
            .iter()
            .enumerate()
            .all(|(i, &v)| ((v - slice[0]) * 9).abs_diff(width * i) <= 20)
        {
            if found.is_some() {
                return None;
            }
            found = Some(slice.try_into().ok()?);
        }
    }
    found
}

fn contrast(a: [u8; 3], b: [u8; 3]) -> u8 {
    a.iter().zip(b).map(|(l, r)| l.abs_diff(r)).max().unwrap()
}

impl Board {
    fn read(frame: &Pixels) -> Option<Self> {
        if (frame.width, frame.height) != (720, 1600) {
            return None;
        }
        let line = |x: usize, y: usize| {
            let [r, g, b] = frame.color(x, y);
            (u32::from(r) * 3 + u32::from(g) * 6 + u32::from(b)) < 2160
        };
        let row_counts = runs(
            (95..1120).filter(|&y| (12..708).step_by(3).filter(|&x| line(x, y)).count() > 178),
        );
        let y = axis(&row_counts)?;
        let columns = runs(
            (2..718).filter(|&x| (y[0]..y[9]).step_by(3).filter(|&row| line(x, row)).count() > 178),
        );
        let x = axis(&columns)?;
        if (x[9] - x[0]).abs_diff(y[9] - y[0]) > 6 {
            return None;
        }
        let mut board = Self { x, y, ink: [0; 81] };
        for index in 0..81 {
            let (x, y) = board.center(index);
            let background = frame.color(x - 25, y - 25);
            let mut ink = 0;
            for j in y - 22..y + 22 {
                for i in x - 19..x + 19 {
                    if contrast(frame.color(i, j), background) > 67 {
                        ink += 1;
                    }
                }
            }
            board.ink[index] = ink;
        }
        let filled = board.ink.iter().filter(|&&n| n >= 82).count();
        ((16..=62).contains(&filled)).then_some(board)
    }
    fn center(&self, index: usize) -> (usize, usize) {
        let col = index % 9;
        let row = index / 9;
        (
            (self.x[col] + self.x[col + 1]) / 2,
            (self.y[row] + self.y[row + 1]) / 2,
        )
    }
    fn blank(&self) -> Option<usize> {
        (0..81).find(|&i| self.ink[i] < 8)
    }
    fn changed_ink(&self, frame: &Pixels, index: usize) -> usize {
        let (x, y) = self.center(index);
        let base = frame.color(x - 25, y - 25);
        (y - 22..y + 22)
            .map(|j| {
                (x - 19..x + 19)
                    .filter(|&i| contrast(frame.color(i, j), base) > 55)
                    .count()
            })
            .sum()
    }
}

impl Plan {
    pub fn board_shot(&self) -> Option<&'static str> {
        match self.app {
            App::Puzzles => Some("easy-board"),
            App::Sudoku => Some("easy"),
            _ => None,
        }
    }
    /// The host adapters wait for this to succeed and bind every later tap
    /// to the same identified grid. Failures leave the last loading frame.
    pub fn grid_actions(&mut self, path: &Path) -> Result<bool> {
        ensure!(
            self.board_shot().is_some() && path.metadata()?.len() <= 8 * 1024 * 1024,
            "无效的棋盘截图。"
        );
        let Some(grid) = Board::read(&Pixels::load(path)?) else {
            return Ok(false);
        };
        let index = grid.blank().context("未找到空格。")?;
        let (x, y) = grid.center(index);
        let (one, undo) = if self.app == App::Puzzles {
            ((54, grid.y[9] + 240), (93, grid.y[9] + 90))
        } else {
            (
                (174, grid.y[9] + 100),
                (79, if self.sdk { 1475 } else { 1523 }),
            )
        };
        self.steps.truncate(
            self.steps
                .iter()
                .position(|s| s.name == "selected")
                .unwrap_or(self.steps.len()),
        );
        for (name, (x, y)) in [("selected", (x, y)), ("filled", one), ("undone", undo)] {
            ensure!(
                (20..700).contains(&x) && (60..1548).contains(&y),
                "数独控件越界。"
            );
            self.steps.push(Step {
                name,
                action: Action::Tap(x as u32, y as u32),
                settle_ms: 1100,
            });
        }
        Ok(true)
    }

    pub(super) fn verify_grid(&self, dir: &Path) -> Result<()> {
        let Some(name) = self.board_shot() else {
            return Ok(());
        };
        let load = |key: &str| -> Result<Pixels> {
            let file = dir.join(format!("{key}.png"));
            ensure!(
                file.metadata()?.len() <= 8 * 1024 * 1024,
                "截图超出大小限制。"
            );
            let p = Pixels::load(&file)?;
            ensure!(p.width == 720, "需要竖屏棋盘。");
            Ok(p)
        };
        let original = load(name)?;
        let board = Board::read(&original).context("未能确认 9 × 9 棋盘。")?;
        let blank = board.blank().context("没有可填写的空格。")?;
        let selected = load("selected")?;
        let filled = load("filled")?;
        let undone = load("undone")?;
        let before = board.changed_ink(&selected, blank);
        let entered = board.changed_ink(&filled, blank);
        let after = board.changed_ink(&undone, blank);
        ensure!(
            before <= 22 && entered > 85 && after <= 22,
            "填数或撤销不符，单元格笔画面积 {before} / {entered} / {after}。"
        );
        for i in 0..81 {
            if i == blank {
                continue;
            }
            let given = board.ink[i] >= 82;
            for frame in [&filled, &undone] {
                let count = board.changed_ink(frame, i);
                ensure!(given == (count >= 74), "第 {} 格的状态意外变化。", i + 1);
            }
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn loading_screens_cannot_pass_and_regular_grid_is_required() {
        let mut p = Pixels {
            width: 720,
            height: 1600,
            rgb: vec![245; 720 * 1600 * 3],
        };
        assert!(Board::read(&p).is_none());
        let draw = |p: &mut Pixels, x: usize, y: usize| {
            let i: usize = 3 * (y * 720 + x);
            p.rgb[i..i + 3].fill(30);
        };
        for line in 0..10 {
            for i in 0..649 {
                draw(&mut p, 36 + line * 72, 216 + i);
                draw(&mut p, 36 + i, 216 + line * 72);
            }
        }
        assert!(Board::read(&p).is_none());
        for i in (1..81).step_by(2) {
            for x in 0..7 {
                for y in 0..25 {
                    draw(&mut p, 69 + (i % 9) * 72 + x, 240 + (i / 9) * 72 + y);
                }
            }
        }
        let grid = Board::read(&p).unwrap();
        assert_eq!(grid.blank(), Some(0));
        assert_eq!(grid.center(0), (72, 252));
        assert_eq!(grid.center(80), (648, 828));
        assert!(axis(&[13, 89, 165, 241, 317, 395, 491, 545, 621, 697]).is_none());
    }
}
