//! CPU triangle pipeline. Transform through the active program, interpolate
//! perspective-correct varyings, then shade and blend at pixel centers.
use super::{execution::*, objects::*, program::Linked, shader::MAX_VARYINGS, *};
const TRIANGLES: u32 = 4;
const STRIP: u32 = 5;
const FAN: u32 = 6;
const MAX_INDICES: usize = 65_536;

#[derive(Clone, Copy, Default)]
struct Vertex {
    pos: Color,
    vary: [Color; MAX_VARYINGS],
}

impl Vertex {
    fn interpolate(self, other: Self, t: f32, n: usize) -> Self {
        let lerp = |a: Color, b: Color| std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t);
        let mut v = Self {
            pos: lerp(self.pos, other.pos),
            ..Self::default()
        };
        for i in 0..n {
            v.vary[i] = lerp(self.vary[i], other.vary[i]);
        }
        v
    }
    fn screen(&mut self, view: [i32; 4]) {
        let inv = 1. / self.pos[3];
        for i in 0..2 {
            self.pos[i] = view[i] as f32 + (self.pos[i] * inv + 1.) * (view[i + 2] as f32 * 0.5);
        }
        self.pos[2] *= inv;
        self.pos[3] = inv;
    }
}

fn edge(a: &Color, b: &Color, x: f32, y: f32) -> f32 {
    (b[0] - a[0]) * (y - a[1]) - (b[1] - a[1]) * (x - a[0])
}

fn factor(key: u32, i: usize, src: &Color, dst: &Color, constant: Color) -> f32 {
    match key {
        0 => 0.,
        1 => 1.,
        0x300 => src[i],
        0x301 => 1. - src[i],
        0x302 => src[3],
        0x303 => 1. - src[3],
        0x304 => dst[3],
        0x305 => 1. - dst[3],
        0x306 => dst[i],
        0x307 => 1. - dst[i],
        0x308 => {
            if i == 3 {
                1.
            } else {
                src[3].min(1. - dst[3])
            }
        }
        0x8001 => constant[i],
        0x8002 => 1. - constant[i],
        0x8003 => constant[3],
        0x8004 => 1. - constant[3],
        _ => 0.,
    }
}
fn blend(bind: &Bindings, src: Color, dst: [u8; 4]) -> Color {
    if !bind.blend {
        return src;
    }
    let dst = dst.map(|x| x as f32 / 255.);
    std::array::from_fn(|i| {
        let at = if i == 3 { 2 } else { 0 };
        let f = |k| factor(bind.blend_factors[k], i, &src, &dst, bind.blend_color);
        src[i] * f(at) + dst[i] * f(at + 1)
    })
}

struct Draw<'a> {
    state: &'a State,
    shader: &'a Linked,
    surface: &'a mut Surface,
    textures: Samplers<'a>,
    fs: Machine,
    left: usize,
}
impl Draw<'_> {
    fn clip(&mut self, tri: [Vertex; 3]) -> Result {
        if tri.iter().any(|v| !v.pos.iter().all(|p| p.is_finite())) {
            return Ok(());
        }
        let inside = tri
            .iter()
            .all(|v| v.pos[3] > 0. && v.pos[..3].iter().all(|f| f.abs() <= v.pos[3]));
        if inside {
            return self.triangle(tri);
        }
        // A clipped triangle is convex. Six planes add at most six vertices.
        let mut polygon = Vec::from(tri);
        for k in 0..6 {
            let distance = |v: &Vertex| {
                v.pos[3]
                    + if k % 2 == 0 {
                        v.pos[k / 2]
                    } else {
                        -v.pos[k / 2]
                    }
            };
            let mut next = Vec::with_capacity(10);
            let mut previous = *polygon.last().ok_or(INVALID_OPERATION)?;
            let mut before = distance(&previous);
            for v in polygon {
                let after = distance(&v);
                if (after >= 0.) != (before >= 0.) {
                    next.push(previous.interpolate(
                        v,
                        before / (before - after),
                        self.shader.varyings.len(),
                    ));
                }
                if after >= 0. {
                    next.push(v);
                }
                previous = v;
                before = after;
            }
            if next.len() < 3 {
                return Ok(());
            }
            polygon = next;
        }
        for i in 2..polygon.len() {
            self.triangle([polygon[0], polygon[i - 1], polygon[i]])?;
        }
        Ok(())
    }
    fn triangle(&mut self, mut tri: [Vertex; 3]) -> Result {
        let s = self.state;
        for v in &mut tri {
            if v.pos[3] <= 0. {
                return Ok(());
            }
            v.screen(s.viewport);
            v.pos[2] = s.depth.window(v.pos[2]);
        }
        let area = edge(&tri[0].pos, &tri[1].pos, tri[2].pos[0], tri[2].pos[1]);
        if area == 0. || !area.is_finite() {
            return Ok(());
        }
        let front = (area > 0.) == s.bind.front_ccw;
        if s.bind.cull && (s.bind.cull_mode == 0x408 || front == (s.bind.cull_mode == 0x404)) {
            return Ok(());
        }
        if area < 0. {
            tri.swap(1, 2);
        }
        let [a, b, c] = &tri;
        let rect = if s.scissor_enabled {
            s.scissor
        } else {
            [0, 0, self.surface.width, self.surface.height]
        };
        let bounds = |i: usize, limit: i32| {
            let lo = rect[i]
                .max(0)
                .max(a.pos[i].min(b.pos[i]).min(c.pos[i]).floor() as i32);
            let hi = rect[i]
                .saturating_add(rect[i + 2])
                .min(limit)
                .min(a.pos[i].max(b.pos[i]).max(c.pos[i]).ceil() as i32);
            lo..hi
        };
        let xr = bounds(0, self.surface.width);
        let yr = bounds(1, self.surface.height);
        if xr.is_empty() || yr.is_empty() {
            return Ok(());
        }
        // Prevent unbounded overdraw on a single API call.
        self.left = self
            .left
            .checked_sub(xr.len() * yr.len())
            .ok_or(OUT_OF_MEMORY)?;
        let sides = [(&b.pos, &c.pos), (&c.pos, &a.pos), (&a.pos, &b.pos)];
        let inclusive = sides.map(|(p, q)| p[1] > q[1] || p[1] == q[1] && p[0] < q[0]);
        let fixed = a.pos[3] == b.pos[3] && a.pos[3] == c.pos[3];
        let inv = 1. / area.abs();
        let shrink = std::array::from_fn(|k| {
            self.textures[k].is_some_and(|t| {
                let x = (a.vary[0][0] - b.vary[0][0])
                    .abs()
                    .max((a.vary[0][0] - c.vary[0][0]).abs());
                let y = (a.vary[0][1] - b.vary[0][1])
                    .abs()
                    .max((a.vary[0][1] - c.vary[0][1]).abs());
                x * t.width as f32 > xr.len() as f32 || y * t.height as f32 > yr.len() as f32
            })
        });
        for y in yr {
            for x in xr.clone() {
                let e = sides.map(|(p, q)| edge(p, q, x as f32 + 0.5, y as f32 + 0.5));
                if (0..3).any(|i| e[i] < 0. || e[i] == 0. && !inclusive[i]) {
                    continue;
                }
                let at = (y * self.surface.width + x) as usize;
                if s.bind.depth {
                    // Window depth is affine in screen coordinates, unlike
                    // perspective-correct vertex shader varyings.
                    let z = (e[0] * a.pos[2] + e[1] * b.pos[2] + e[2] * c.pos[2]) * inv;
                    if !s.depth.test(&mut self.surface.depth[at], z) {
                        continue;
                    }
                }
                let weights = if fixed {
                    e.map(|v| v * inv)
                } else {
                    let w = [e[0] * a.pos[3], e[1] * b.pos[3], e[2] * c.pos[3]];
                    let total = w[0] + w[1] + w[2];
                    w.map(|v| v / total)
                };
                for (j, &(_, slot)) in self.shader.varyings.iter().enumerate() {
                    self.fs.regs[slot] = std::array::from_fn(|i| {
                        a.vary[j][i] * weights[0]
                            + b.vary[j][i] * weights[1]
                            + c.vary[j][i] * weights[2]
                    });
                }
                let src = self.fs.run(&self.shader.fragment, &self.textures, &shrink);
                let dst = &mut self.surface.pixels[at];
                let rgba = blend(&s.bind, src.map(|f| f.clamp(0., 1.)), *dst);
                for i in 0..4 {
                    if s.mask[i] && (i != 3 || !s.opaque) {
                        dst[i] = (rgba[i] * 255.).round() as u8;
                    }
                }
            }
        }
        Ok(())
    }
}

fn draw(mode: u32, start: i32, n: i32, indexed: Option<(u32, usize)>) {
    current(false, |s, surface| {
        let result = (|| {
            if !matches!(mode, TRIANGLES | STRIP | FAN) {
                return Err(INVALID_ENUM);
            }
            if n < 0 || start < 0 {
                return Err(INVALID_VALUE);
            }
            let count = n as usize;
            if count > MAX_INDICES {
                return Err(OUT_OF_MEMORY);
            }
            let p = s.pool.lock().unwrap_or_else(|e| e.into_inner());
            let linked = p
                .programs
                .get(&s.bind.program)
                .and_then(|pr| pr.linked.as_ref())
                .ok_or(INVALID_OPERATION)?;
            if count < 3 {
                return Ok(());
            }
            let ids = if let Some((kind, data)) = indexed {
                vertex::indices(&p, s.bind.buffers[1], kind, data, count)?
            } else {
                (start as usize..start as usize + count).collect()
            };
            let textures = s.bind.textures.map(|id| p.textures.get(&id));
            let mut vs = Machine::default();
            vs.uniforms(linked, 0);
            let mut vertices = Vec::new();
            vertices
                .try_reserve_exact(count)
                .map_err(|_| OUT_OF_MEMORY)?;
            for i in ids {
                for &(reg, at) in &linked.attributes {
                    let attr = &s.bind.attributes[at];
                    vs.regs[reg] = if attr.enabled {
                        attr.read(&p, i)?
                    } else {
                        s.bind.constants[at]
                    };
                }
                let pos = vs.run(&linked.vertex, &textures, &[false; UNITS]);
                let mut v = Vertex {
                    pos,
                    ..Vertex::default()
                };
                for (j, &(slot, _)) in linked.varyings.iter().enumerate() {
                    v.vary[j] = vs.regs[slot];
                }
                vertices.push(v);
            }
            let mut renderer = Draw {
                state: s,
                shader: linked,
                surface,
                textures,
                fs: Machine::default(),
                left: 32 << 20,
            };
            renderer.fs.uniforms(linked, 1);
            for i in 2..count {
                let next = match mode {
                    TRIANGLES if i % 3 != 2 => continue,
                    FAN => [0, i - 1, i],
                    STRIP if i % 2 == 1 => [i - 1, i - 2, i],
                    _ => [i - 2, i - 1, i],
                };
                renderer.clip(next.map(|j| vertices[j]))?;
            }
            Ok(())
        })();
        if let Err(e) = result {
            s.error(e);
        }
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDrawElements(mode: u32, n: i32, kind: u32, indices: *const c_void) {
    draw(mode, 0, n, Some((kind, indices as usize)))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDrawArrays(mode: u32, start: i32, n: i32) {
    draw(mode, start, n, None)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBlendFuncSeparate(src: u32, dst: u32, src_a: u32, dst_a: u32) {
    state(|s| {
        let factors = [src, dst, src_a, dst_a];
        if !factors
            .iter()
            .all(|f| matches!(f,0|1|0x300..=0x308|0x8001..=0x8004))
        {
            return s.error(INVALID_ENUM);
        }
        s.bind.blend_factors = factors;
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBlendFunc(src: u32, dst: u32) {
    glBlendFuncSeparate(src, dst, src, dst)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glBlendColor(r: f32, g: f32, b: f32, a: f32) {
    state(|s| s.bind.blend_color = [r, g, b, a].map(|v| v.clamp(0., 1.)))
}
