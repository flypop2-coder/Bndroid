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
                CopyMatrix(id) => {
                    matrices[dest] = matrices[id];
                    continue;
                }
                Integer(id) => [(regs[id][0] as i32) as f32; 4],
                Index {
                    base,
                    count,
                    index,
                    matrix,
                } => {
                    let at = regs[index][0];
                    let valid = at >= 0.0 && at < count as f32;
                    if matrix {
                        matrices[dest] = if valid {
                            matrices[base + at as usize]
                        } else {
                            [0.; 16]
                        };
                        continue;
                    }
                    if valid {
                        regs[base + at as usize]
                    } else {
                        [0.; 4]
                    }
                }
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

#[cfg(test)]
mod tests {
    use super::*;

    fn slot(stage: &Stage, name: &str) -> usize {
        stage.vars.iter().find(|v| v.name == name).unwrap().slot
    }

    #[test]
    fn dynamic_rectangles_select_only_the_requested_array() {
        let vs = compile(
            r#"
            #ifdef GL_ES
            #define SLOTS 3
            #else
            #error unsupported environment
            #endif
            attribute vec4 position;
            uniform vec4 box[SLOTS];
            uniform vec4 adjacent;
            void main(void) {
                int idx = int(position.w);
                vec4 r = box[idx];
                vec4 p = vec4(r.xy + r.zw * position.xy, 0.0, 1.0);
                p.xy -= position.zz * p.w;
                gl_Position = p;
            }
        "#,
            VERTEX,
        )
        .unwrap();
        let mut m = Machine::default();
        m.regs[slot(&vs, "box") + 1] = [20., 32., 16., 4.];
        m.regs[slot(&vs, "adjacent")] = [42.; 4];
        let pos = slot(&vs, "position");
        for (id, expected) in [
            (1.5, [26., 31., 0., 1.]),
            (-1., [-2., -2., 0., 1.]),
            (3., [-2., -2., 0., 1.]),
        ] {
            m.regs[pos] = [0.5, 0.25, 2., id];
            assert_eq!(m.run(&vs, &[None; UNITS], &[false; UNITS]), expected);
        }
    }

    #[test]
    fn helpers_are_scoped_and_vector_operations_preserve_other_lanes() {
        let fs = compile(
            r#"
            #if defined(GL_ES)
            #define PREC lowp
            #else
            #define PREC
            #endif
            precision mediump float;
            varying vec4 inputColor;
            vec4 tint(vec4 p) {
                vec4 result = p.bgra;
                result.xy *= 0.5;
                return result;
            }
            void main() {
                PREC float scale = 0.25;
                vec4 result = tint(inputColor);
                result *= scale;
                gl_FragColor = result;
            }
        "#,
            FRAGMENT,
        )
        .unwrap();
        let mut m = Machine::default();
        m.regs[slot(&fs, "inputColor")] = [1., 0.5, 0.25, 1.];
        assert_eq!(
            m.run(&fs, &[None; UNITS], &[false; UNITS]),
            [0.03125, 0.0625, 0.25, 0.25]
        );
        for bad in [
            "#ifdef GL_ES\nvoid main(){gl_FragColor=vec4(1.);}",
            "#define A A A\nvoid main(){gl_FragColor=A;}",
            "vec4 f(){return f();} void main(){gl_FragColor=f();}",
            "void main(){gl_FragColor.xx=vec2(1.);}",
            "void main(){gl_FragColor=vec4(0.);gl_FragColor.rg=vec3(0.);}",
        ] {
            assert!(compile(bad, FRAGMENT).is_err());
        }
    }
}
