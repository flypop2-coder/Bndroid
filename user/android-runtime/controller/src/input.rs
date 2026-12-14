//! Input decoding is independent of device IO and Binder. A motion sample
//! is committed on SYN_REPORT. Releases without a press are not delivered.
pub use bndr_abi::android::display::{Event, HEIGHT, WIDTH};
#[derive(Default)]
pub struct Pointer {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pressed: bool,
    reported: bool,
    dirty: bool,
    pub touches: u32,
}
impl Pointer {
    pub fn update(&mut self, e: Event) -> Option<(i32, i32, i32)> {
        match (e.kind, e.code, e.value) {
            (3, axis @ 0..=1, v @ 0..=32767) => {
                if axis == 0 {
                    self.x = Some(v * (WIDTH - 1) / 32767)
                } else {
                    self.y = Some(v * (HEIGHT - 1) / 32767)
                }
                self.dirty = true;
            }
            (1, 272 | 330, v @ 0..=1) => {
                self.pressed = v == 1;
                self.dirty = true
            }
            (0, 0, 0) if std::mem::take(&mut self.dirty) => {
                let (x, y) = (self.x?, self.y?);
                let action = match (self.reported, self.pressed) {
                    (false, false) => return None,
                    (false, true) => 0,
                    (true, false) => {
                        self.touches += 1;
                        1
                    }
                    (true, true) => 2,
                };
                self.reported = self.pressed;
                return Some((action, x, y));
            }
            _ => (),
        }
        None
    }
}
#[derive(Debug, PartialEq, Eq)]
pub enum Key {
    Close,
    Press(i32, i32, i32),
}
#[derive(Default)]
pub struct Keyboard {
    shifts: [bool; 2],
    controls: [bool; 2],
    caps: bool,
    pub count: u32,
}
impl Keyboard {
    pub fn clear_held(&mut self) {
        self.shifts = [false; 2];
        self.controls = [false; 2]
    }
    pub fn update(&mut self, Event { kind, code, value }: Event) -> Option<Key> {
        if kind != 1 || !(0..=2).contains(&value) {
            return None;
        }
        match code {
            88 => return (value == 1).then_some(Key::Close),
            42 | 54 => self.shifts[usize::from(code == 54)] = value != 0,
            29 | 97 => self.controls[usize::from(code == 97)] = value != 0,
            58 => {
                if value == 1 {
                    self.caps = !self.caps
                }
            }
            1..=127 if value != 0 => {
                let meta = i32::from(self.shifts.contains(&true))
                    | (i32::from(self.controls.contains(&true)) << 1)
                    | (i32::from(self.caps) << 2);
                self.count += 1;
                return Some(Key::Press(code.into(), meta, value));
            }
            _ => (),
        }
        None
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn e(kind: u16, code: u16, value: i32) -> Event {
        Event { kind, code, value }
    }
    #[test]
    fn touch_commits_only_complete_samples() {
        let mut p = Pointer::default();
        let sync = Event::default();
        for event in [
            e(1, 330, 1),
            sync,
            e(3, 0, 32767),
            e(3, 1, 32768),
            sync,
            e(3, 1, 0),
        ] {
            assert_eq!(p.update(event), None)
        }
        assert_eq!(p.update(sync), Some((0, 719, 0)));
        p.update(e(3, 1, 32767));
        assert_eq!(p.update(sync), Some((2, 719, 1599)));
        p.update(e(1, 330, 0));
        assert_eq!(p.update(sync), Some((1, 719, 1599)));
        assert_eq!(p.update(sync), None);
        assert_eq!(p.touches, 1);
    }
    #[test]
    fn modifiers_do_not_leak_between_tasks() {
        let mut k = Keyboard::default();
        for event in [e(1, 42, 1), e(1, 97, 1), e(1, 58, 1), e(1, 58, 2)] {
            assert_eq!(k.update(event), None)
        }
        assert_eq!(k.update(e(1, 30, 1)), Some(Key::Press(30, 7, 1)));
        k.clear_held();
        assert_eq!(k.update(e(1, 30, 2)), Some(Key::Press(30, 4, 2)));
        assert_eq!(k.update(e(1, 88, 1)), Some(Key::Close));
        assert_eq!(k.count, 2);
    }
}
