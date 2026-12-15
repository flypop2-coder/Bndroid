//! Per-channel gain, complementary crossover bands, dynamics and limiter.
//! Coefficients are recalculated only when a client writes a parameter.
use super::{BANDS, GAIN, LIMITER, MBC, POST, PRE, Params};
use bndr_abi::android::audio::RATE;
fn numeric(v: i32) -> f32 {
    f32::from_bits(v as u32)
}
fn linear(db: f32) -> f32 {
    10f32.powf(db.clamp(-100., 36.) / 20.)
}
fn time(ms: f32) -> f32 {
    1.0 - (-1000.0 / (ms.clamp(0.02, 5000.) * RATE as f32)).exp()
}
#[derive(Default, Clone, Copy)]
struct Dynamics {
    attack: f32,
    release: f32,
    ratio: f32,
    threshold: f32,
    post: f32,
    envelope: f32,
    gate: f32,
    expand: f32,
    knee: f32,
}
impl Dynamics {
    fn configure(&mut self, v: &[i32]) {
        self.attack = time(numeric(v[0]));
        self.release = time(numeric(v[1]));
        self.ratio = 1. / numeric(v[2]).clamp(1., 100.) - 1.;
        self.threshold = linear(numeric(v[3])) * 32768.;
        self.post = linear(numeric(v[v.len() - 1]));
        if v.len() == 9 {
            self.knee = numeric(v[4]).clamp(0., 30.);
            self.gate = linear(numeric(v[5])) * 32768.;
            self.expand = numeric(v[6]).clamp(1., 32.) - 1.;
        }
    }
    fn process(&mut self, x: f32) -> f32 {
        let level = x.abs();
        let coeff = if level > self.envelope {
            self.attack
        } else {
            self.release
        };
        self.envelope += (level - self.envelope) * coeff;
        let mut gain = self.post;
        if self.expand > 0. && self.envelope < self.gate {
            gain *= (self.envelope / self.gate).powf(self.expand);
        }
        if self.ratio != 0. {
            if self.knee > 0. {
                let db = 20. * (self.envelope.max(1e-8) / self.threshold).log10();
                let excess = if db > self.knee * 0.5 {
                    db
                } else {
                    (db + self.knee * 0.5).max(0.).powi(2) / (2. * self.knee)
                };
                gain *= linear(self.ratio * excess);
            } else if self.envelope > self.threshold {
                gain *= (self.envelope / self.threshold).powf(self.ratio);
            }
        }
        x * gain
    }
}

#[derive(Default, Clone, Copy)]
struct Band {
    filter: f32,
    low: f32,
    pre: f32,
    dynamics: Option<Dynamics>,
}
#[derive(Default)]
struct Stage {
    bands: [Band; BANDS as usize],
    count: usize,
}
impl Stage {
    fn configure(&mut self, p: &Params, id: i32, ch: i32) {
        self.count = 0;
        let Some(head) = p.get(&[id, ch][..]) else {
            return;
        };
        if head[0] != 1 || head[1] != 1 {
            return;
        }
        let count = head[2].clamp(0, BANDS) as usize;
        for (i, b) in self.bands.iter_mut().take(count).enumerate() {
            let Some(v) = p.get(&[id + 5, ch, i as i32][..]) else {
                return;
            };
            let cutoff = numeric(v[1]).clamp(10., 23900.);
            b.filter = 1. - (-std::f32::consts::TAU * cutoff / RATE as f32).exp();
            b.pre = 1.;
            b.dynamics = None;
            if v[0] != 1 {
                continue;
            }
            if id == MBC {
                b.pre = linear(numeric(v[9]));
                let mut d = Dynamics::default();
                d.configure(&v[2..]);
                b.dynamics = Some(d);
            } else {
                b.pre = linear(numeric(v[2]));
            }
        }
        self.count = count;
    }
    fn process(&mut self, input: f32) -> f32 {
        if self.count == 0 {
            return input;
        }
        let mut prev = 0.;
        let mut sum = 0.;
        for (i, b) in self.bands[..self.count].iter_mut().enumerate() {
            b.low += b.filter * (input - b.low);
            let low = if i + 1 == self.count { input } else { b.low };
            let band = (low - prev) * b.pre;
            sum += if let Some(d) = &mut b.dynamics {
                d.process(band)
            } else {
                band
            };
            prev = low;
        }
        sum
    }
}
#[derive(Default)]
struct Channel {
    input: f32,
    stages: [Stage; 3],
    limiter: Option<Dynamics>,
}
#[derive(Default)]
pub(super) struct Processor {
    channels: [Channel; 2],
    configured: bool,
}
impl Processor {
    pub fn configure(&mut self, p: &Params) {
        for (ch, c) in self.channels.iter_mut().enumerate() {
            let ch = ch as i32;
            c.input = p.get(&[GAIN, ch][..]).map_or(1., |v| linear(numeric(v[0])));
            for (id, stage) in [PRE, MBC, POST].into_iter().zip(&mut c.stages) {
                stage.configure(p, id, ch);
            }
            c.limiter = p
                .get(&[LIMITER, ch][..])
                .filter(|v| v[0] == 1 && v[1] == 1)
                .map(|v| {
                    let mut d = Dynamics::default();
                    d.configure(&v[3..]);
                    d
                });
        }
        self.configured = true;
    }
    pub fn apply(&mut self, samples: &mut [f32], channels: usize) {
        if !self.configured {
            return;
        }
        for stereo in samples.chunks_exact_mut(2) {
            for (s, c) in stereo.iter_mut().zip(&mut self.channels[..channels]) {
                let mut x = *s * c.input;
                for step in &mut c.stages {
                    x = step.process(x);
                }
                if let Some(l) = &mut c.limiter {
                    x = l.process(x);
                }
                *s = x.clamp(-32768., 32767.);
            }
            if channels == 1 {
                stereo[1] = stereo[0];
            }
        }
    }
}
