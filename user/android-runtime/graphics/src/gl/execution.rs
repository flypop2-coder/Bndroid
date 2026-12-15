//! Bounded SIMD-style vector interpreter for the compiled GLES subset.
//! Matrices use GLSL column-major order. The vertex stage is evaluated
//! once per referenced vertex, the fragment stage at covered pixel centers.
use super::{objects::*, program::Linked, shader::*, texture::Texture};

pub(super) struct Machine {
    pub regs: [Color; REGISTERS],
    matrices: [[f32; 16]; REGISTERS],
}
impl Default for Machine {
    fn default() -> Self {
        Self {
            regs: [[0.; 4]; REGISTERS],
            matrices: [[0.; 16]; REGISTERS],
        }
    }
}
pub(super) type Samplers<'a> = [Option<&'a Texture>; UNITS];
impl Machine {
    pub fn uniforms(&mut self, linked: &Linked, stage: usize) {
        for uniform in &linked.uniforms {
            let Some(reg) = uniform.slots[stage] else {
                continue;
            };
            for (i, value) in uniform.values(linked).iter().enumerate() {
                if matches!(uniform.kind(), Type::Matrix(_)) {
                    self.matrices[reg + i] = *value;
                } else {
                    self.regs[reg + i].copy_from_slice(&value[..4]);
                }
            }
        }
    }
    pub fn run(
        &mut self,
        stage: &Stage,
        textures: &Samplers<'_>,
        shrinking: &[bool; UNITS],
    ) -> Color {
        let regs = &mut self.regs;
        let matrices = &mut self.matrices;
        for &(dest, op) in &stage.operations {
            use Op::*;
            let value = match op {
                Load(v) => v,
                Copy(id) => regs[id],
                Neg(id) => regs[id].map(|v| -v),
                Abs(id) => regs[id].map(f32::abs),
                Swizzle(src, sw) => sw.map(|i| regs[src][i]),
                Pack(lanes) => lanes.map(|(i, j)| regs[i][j]),
                Add(a, b) => std::array::from_fn(|i| regs[a][i] + regs[b][i]),
                Sub(a, b) => std::array::from_fn(|i| regs[a][i] - regs[b][i]),
                Mul(a, b) => std::array::from_fn(|i| regs[a][i] * regs[b][i]),
                Div(a, b) => std::array::from_fn(|i| regs[a][i] / regs[b][i]),
                Min(a, b) => std::array::from_fn(|i| regs[a][i].min(regs[b][i])),
                Max(a, b) => std::array::from_fn(|i| regs[a][i].max(regs[b][i])),
                Dot(a, b, n) => [(0..n).map(|i| regs[a][i] * regs[b][i]).sum(); 4],
                Mix(a, b, c) => {
                    std::array::from_fn(|i| regs[a][i] + (regs[b][i] - regs[a][i]) * regs[c][i])
                }
                Clamp(a, b, c) => {
                    std::array::from_fn(|i| regs[a][i].max(regs[b][i]).min(regs[c][i]))
                }
                MatMul(a, b, n) => {
                    let mut product = [0.; 16];
                    for col in 0..n {
                        for row in 0..n {
                            product[col * n + row] = (0..n)
                                .map(|k| matrices[a][k * n + row] * matrices[b][col * n + k])
                                .sum();
                        }
                    }
                    matrices[dest] = product;
                    continue;
                }
                MatVec(a, b, n) => {
                    let mut vector = [0.; 4];
                    for (row, lane) in vector.iter_mut().enumerate().take(n) {
                        *lane = (0..n).map(|k| matrices[a][k * n + row] * regs[b][k]).sum();
                    }
                    vector
                }
                Sample(s, uv) => {
                    let unit = regs[s][0] as usize;
                    if let Some(Some(texture)) = textures.get(unit) {
                        texture.sample(regs[uv][0], regs[uv][1], shrinking[unit])
                    } else {
                        [0., 0., 0., 1.]
                    }
                }
            };
            regs[dest] = value;
        }
        regs[stage.output]
    }
}
