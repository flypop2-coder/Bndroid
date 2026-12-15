//! Shader and program object lifecycle, stage interface linking and
//! per-program uniform locations. Shared programs retain a linked copy
//! so later changes to a source shader are not visible until relinking.
use super::{objects::*, shader::*, *};
use std::{
    collections::BTreeMap,
    ffi::{CStr, c_char},
};
const MAX_SOURCE: usize = 32 * 1024;

pub(super) struct Shader {
    kind: u32,
    source: String,
    stage: Option<Stage>,
    log: &'static str,
    retired: bool,
}

#[derive(Default)]
pub(super) struct Program {
    shaders: Vec<u32>,
    requests: BTreeMap<String, usize>,
    pub linked: Option<Linked>,
    log: &'static str,
    retired: bool,
    users: usize,
}

pub(super) struct Linked {
    pub vertex: Stage,
    pub fragment: Stage,
    pub attributes: Vec<(usize, usize)>,
    pub varyings: Vec<(usize, usize)>,
    pub uniforms: Vec<Uniform>,
    pub values: Vec<[f32; 16]>,
}

pub(super) struct Uniform {
    name: String,
    count: usize,
    base: usize,
    kind: Type,
    pub slots: [Option<usize>; 2],
}
impl Uniform {
    pub fn values<'a>(&self, linked: &'a Linked) -> &'a [[f32; 16]] {
        &linked.values[self.base..self.base + self.count]
    }
    pub fn kind(&self) -> Type {
        self.kind
    }
}

impl Linked {
    fn create(
        vs: &Stage,
        fs: &Stage,
        requests: &BTreeMap<String, usize>,
    ) -> std::result::Result<Self, &'static str> {
        let mut attributes = Vec::new();
        let mut varyings = Vec::new();
        let mut uniforms = Vec::<self::Uniform>::new();
        let mut values = Vec::new();
        let mut used = [false; MAX_ATTRS];
        use Storage::*;
        // Requested indices take precedence over automatic allocation.
        for pass in [true, false] {
            for var in vs.vars.iter().filter(|v| v.storage == Attribute) {
                let request = requests.get(&var.name).copied();
                if request.is_some() != pass {
                    continue;
                }
                let at = request
                    .or_else(|| used.iter().position(|x| !*x))
                    .ok_or("too many attributes")?;
                if used[at] {
                    return Err("conflicting attribute bindings");
                }
                used[at] = true;
                attributes.push((var.slot, at));
            }
        }
        for var in fs.vars.iter().filter(|v| v.storage == Varying) {
            let source = vs
                .vars
                .iter()
                .find(|v| v.storage == Varying && v.name == var.name && v.kind == var.kind)
                .ok_or("varying mismatch")?;
            if varyings.len() >= MAX_VARYINGS {
                return Err("varying limit");
            }
            varyings.push((source.slot, var.slot));
        }
        for (index, stage) in [vs, fs].into_iter().enumerate() {
            for var in stage.vars.iter().filter(|v| v.storage == Storage::Uniform) {
                if let Some(u) = uniforms.iter_mut().find(|u| u.name == var.name) {
                    if u.kind != var.kind || u.count != var.count {
                        return Err("uniform type mismatch");
                    }
                    u.slots[index] = Some(var.slot);
                } else {
                    let mut slots = [None; 2];
                    slots[index] = Some(var.slot);
                    let base = values.len();
                    if base + var.count > MAX_UNIFORMS {
                        return Err("uniform limit");
                    }
                    uniforms.push(self::Uniform {
                        name: var.name.clone(),
                        kind: var.kind,
                        count: var.count,
                        base,
                        slots,
                    });
                    values.resize(base + var.count, [0.; 16]);
                }
            }
        }
        Ok(Self {
            vertex: vs.clone(),
            fragment: fs.clone(),
            attributes,
            varyings,
            uniforms,
            values,
        })
    }
    fn location(&self, name: &str) -> Option<usize> {
        let (name, at) = if let Some((prefix, suffix)) = name.split_once('[') {
            (prefix, suffix.strip_suffix(']')?.parse::<usize>().ok()?)
        } else {
            (name, 0)
        };
        self.uniforms
            .iter()
            .find(|u| u.name == name && at < u.count)
            .map(|u| u.base + at)
    }
    fn variable(&self, loc: usize) -> Option<&Uniform> {
        self.uniforms
            .iter()
            .find(|u| loc >= u.base && loc < u.base + u.count)
    }
}

impl Pool {
    fn reap(&mut self) {
        self.programs.retain(|_, p| !p.retired || p.users != 0);
        self.shaders
            .retain(|&id, s| !s.retired || self.programs.values().any(|p| p.shaders.contains(&id)));
    }
    pub fn release_program(&mut self, id: u32) {
        if let Some(p) = self.programs.get_mut(&id) {
            p.users = p.users.saturating_sub(1);
            self.reap();
        }
    }
    fn program(&self, id: u32) -> Result<&Program> {
        self.programs.get(&id).ok_or(INVALID_VALUE)
    }
    fn shader(&self, id: u32) -> Result<&Shader> {
        self.shaders.get(&id).ok_or(INVALID_VALUE)
    }
    fn link(&self, id: u32) -> std::result::Result<Linked, &'static str> {
        let p = &self.programs[&id];
        let stage = |kind| {
            p.shaders
                .iter()
                .filter_map(|i| self.shaders.get(i))
                .find(|s| s.kind == kind)
                .and_then(|s| s.stage.as_ref())
                .ok_or("stage not compiled")
        };
        Linked::create(stage(VERTEX)?, stage(FRAGMENT)?, &p.requests)
    }
}

fn string<'a>(src: *const c_char) -> Result<&'a str> {
    if src.is_null() {
        return Err(INVALID_VALUE);
    }
    // NUL-terminated names and sources are part of the GLES caller ABI.
    unsafe { CStr::from_ptr(src) }
        .to_str()
        .map_err(|_| INVALID_VALUE)
}
pub(super) fn copy_string(src: &str, capacity: i32, n: *mut i32, out: *mut c_char) -> Result {
    if capacity < 0 || capacity > 0 && out.is_null() {
        return Err(INVALID_VALUE);
    }
    let len = src.len().min((capacity as usize).saturating_sub(1));
    unsafe {
        if capacity > 0 {
            ptr::copy_nonoverlapping(src.as_ptr(), out.cast(), len);
            out.add(len).write(0);
        }
        if !n.is_null() {
            n.write_unaligned(len as i32);
        }
    }
    Ok(())
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glCreateShader(kind: u32) -> u32 {
    with(|_, p| {
        if !matches!(kind, VERTEX | FRAGMENT) {
            return Err(INVALID_ENUM);
        }
        if p.shaders.len() >= MAX_NAMES {
            return Err(OUT_OF_MEMORY);
        }
        let id = p.name()?;
        p.shaders.insert(
            id,
            Shader {
                kind,
                source: String::new(),
                stage: None,
                log: "",
                retired: false,
            },
        );
        Ok(id)
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glCreateProgram() -> u32 {
    with(|_, p| {
        if p.programs.len() >= MAX_NAMES {
            return Err(OUT_OF_MEMORY);
        }
        let id = p.name()?;
        p.programs.insert(id, Program::default());
        Ok(id)
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glShaderSource(
    id: u32,
    count: i32,
    strings: *const *const c_char,
    lengths: *const i32,
) {
    with(|_, p| {
        let shader = p.shaders.get_mut(&id).ok_or(INVALID_VALUE)?;
        if !(0..=256).contains(&count) || count > 0 && strings.is_null() {
            return Err(INVALID_VALUE);
        }
        let mut source = String::new();
        for i in 0..count as usize {
            let text = unsafe { strings.add(i).read_unaligned() };
            if text.is_null() {
                return Err(INVALID_VALUE);
            }
            let len = if lengths.is_null() {
                -1
            } else {
                unsafe { lengths.add(i).read_unaligned() }
            };
            let part = if len < 0 {
                string(text)?
            } else {
                if len as usize > MAX_SOURCE {
                    return Err(OUT_OF_MEMORY);
                }
                let raw = unsafe { std::slice::from_raw_parts(text.cast::<u8>(), len as usize) };
                std::str::from_utf8(raw).map_err(|_| INVALID_VALUE)?
            };
            if source.len() + part.len() > MAX_SOURCE {
                return Err(OUT_OF_MEMORY);
            }
            source.push_str(part);
        }
        shader.source = source;
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glCompileShader(id: u32) {
    with(|_, p| {
        let s = p.shaders.get_mut(&id).ok_or(INVALID_VALUE)?;
        match compile(&s.source, s.kind) {
            Ok(stage) => {
                s.stage = Some(stage);
                s.log = "";
            }
            Err(log) => {
                s.stage = None;
                s.log = log;
            }
        }
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glAttachShader(program: u32, shader: u32) {
    with(|_, p| {
        let kind = p.shader(shader)?.kind;
        if p.program(program)?
            .shaders
            .iter()
            .any(|id| p.shaders[id].kind == kind)
        {
            return Err(INVALID_OPERATION);
        }
        p.programs
            .get_mut(&program)
            .ok_or(INVALID_VALUE)?
            .shaders
            .push(shader);
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDetachShader(program: u32, shader: u32) {
    with(|_, p| {
        p.shader(shader)?;
        let attached = &mut p.programs.get_mut(&program).ok_or(INVALID_VALUE)?.shaders;
        let at = attached
            .iter()
            .position(|&id| id == shader)
            .ok_or(INVALID_OPERATION)?;
        attached.remove(at);
        p.reap();
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glLinkProgram(id: u32) {
    with(|_, p| {
        p.program(id)?;
        let result = p.link(id);
        let program = p.programs.get_mut(&id).ok_or(INVALID_VALUE)?;
        match result {
            Ok(linked) => {
                program.linked = Some(linked);
                program.log = "";
            }
            Err(error) => {
                program.linked = None;
                program.log = error;
            }
        }
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glUseProgram(id: u32) {
    with(|s, p| {
        if id != 0 {
            let program = p.programs.get_mut(&id).ok_or(INVALID_VALUE)?;
            if program.linked.is_none() {
                return Err(INVALID_OPERATION);
            }
            program.users += 1;
        }
        p.release_program(s.bind.program);
        s.bind.program = id;
        Ok(())
    })
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glDeleteShader(id: u32) {
    if id == 0 {
        return;
    }
    with(|_, p| {
        p.shaders.get_mut(&id).ok_or(INVALID_VALUE)?.retired = true;
        p.reap();
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glDeleteProgram(id: u32) {
    if id == 0 {
        return;
    }
    with(|_, p| {
        p.programs.get_mut(&id).ok_or(INVALID_VALUE)?.retired = true;
        p.reap();
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glIsShader(id: u32) -> u8 {
    with(|_, p| Ok(u8::from(p.shaders.contains_key(&id))))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glIsProgram(id: u32) -> u8 {
    with(|_, p| Ok(u8::from(p.programs.contains_key(&id))))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetShaderiv(id: u32, what: u32, out: *mut i32) {
    with(|_, p| {
        if out.is_null() {
            return Err(INVALID_VALUE);
        }
        let s = p.shader(id)?;
        let v = match what {
            0x8b4f => s.kind as i32,
            0x8b80 => s.retired.into(),
            0x8b81 => s.stage.is_some().into(),
            0x8b84 => s.log.len() as i32 + 1,
            0x8b88 => s.source.len() as i32 + 1,
            _ => return Err(INVALID_ENUM),
        };
        unsafe { out.write_unaligned(v) };
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetProgramiv(id: u32, what: u32, out: *mut i32) {
    with(|_, p| {
        if out.is_null() {
            return Err(INVALID_VALUE);
        }
        let pr = p.program(id)?;
        let linked = pr.linked.as_ref();
        let v = match what {
            0x8b80 => pr.retired.into(),
            0x8b82 | 0x8b83 => linked.is_some().into(),
            0x8b84 => pr.log.len() as i32 + 1,
            0x8b85 => pr.shaders.len() as i32,
            0x8b86 => linked.map_or(0, |l| l.uniforms.len() as i32),
            0x8b87 => linked
                .and_then(|l| {
                    l.uniforms
                        .iter()
                        .map(|u| u.name.len() as i32 + if u.count > 1 { 4 } else { 1 })
                        .max()
                })
                .unwrap_or(0),
            0x8b89 => linked.map_or(0, |l| l.attributes.len() as i32),
            0x8b8a => linked
                .and_then(|l| {
                    l.vertex
                        .vars
                        .iter()
                        .filter(|v| v.storage == Storage::Attribute)
                        .map(|v| v.name.len() as i32 + 1)
                        .max()
                })
                .unwrap_or(0),
            _ => return Err(INVALID_ENUM),
        };
        unsafe { out.write_unaligned(v) };
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetShaderInfoLog(id: u32, cap: i32, n: *mut i32, out: *mut c_char) {
    with(|_, p| copy_string(p.shader(id)?.log, cap, n, out))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetShaderSource(id: u32, cap: i32, n: *mut i32, out: *mut c_char) {
    with(|_, p| copy_string(&p.shader(id)?.source, cap, n, out))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetProgramInfoLog(id: u32, cap: i32, n: *mut i32, out: *mut c_char) {
    with(|_, p| copy_string(p.program(id)?.log, cap, n, out))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetShaderPrecisionFormat(
    kind: u32,
    prec: u32,
    range: *mut i32,
    bits: *mut i32,
) {
    state(|s| {
        if !matches!(kind, VERTEX | FRAGMENT) || !(0x8df0..=0x8df5).contains(&prec) {
            return s.error(INVALID_ENUM);
        }
        if range.is_null() || bits.is_null() {
            return s.error(INVALID_VALUE);
        }
        let values = if prec < 0x8df3 {
            [126, 127, 23]
        } else {
            [31, 30, 0]
        };
        unsafe {
            range.write_unaligned(values[0]);
            range.add(1).write_unaligned(values[1]);
            bits.write_unaligned(values[2]);
        }
    })
}

#[unsafe(no_mangle)]
pub(super) extern "C" fn glBindAttribLocation(id: u32, index: u32, name: *const c_char) {
    with(|_, p| {
        let name = string(name)?;
        if index as usize >= MAX_ATTRS || name.len() > 127 {
            return Err(INVALID_VALUE);
        }
        if name.starts_with("gl_") {
            return Err(INVALID_OPERATION);
        }
        let map = &mut p.programs.get_mut(&id).ok_or(INVALID_VALUE)?.requests;
        if map.len() >= MAX_NAMES {
            return Err(OUT_OF_MEMORY);
        }
        map.insert(name.into(), index as usize);
        Ok(())
    })
}
fn location(id: u32, name: *const c_char, uniform: bool) -> i32 {
    let result: Option<i32> = with(|_, p| {
        let name = string(name)?;
        let l = p.program(id)?.linked.as_ref().ok_or(INVALID_OPERATION)?;
        let index = if uniform {
            l.location(name)
        } else {
            l.vertex
                .vars
                .iter()
                .find(|v| v.storage == Storage::Attribute && v.name == name)
                .and_then(|v| l.attributes.iter().find(|(slot, _)| *slot == v.slot))
                .map(|(_, at)| *at)
        };
        Ok(index.map(|n| n as i32))
    });
    result.unwrap_or(-1)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetAttribLocation(id: u32, name: *const c_char) -> i32 {
    location(id, name, false)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetUniformLocation(id: u32, name: *const c_char) -> i32 {
    location(id, name, true)
}

fn uniform(loc: i32, n: i32, ty: Type, transpose: u8, data: *const f32) {
    if loc == -1 {
        return;
    }
    with(|s, p| {
        if n < 0 || transpose != 0 || n > 0 && data.is_null() {
            return Err(INVALID_VALUE);
        }
        let l = p
            .programs
            .get_mut(&s.bind.program)
            .and_then(|pr| pr.linked.as_mut())
            .ok_or(INVALID_OPERATION)?;
        let start = loc as usize;
        let u = l.variable(start).ok_or(INVALID_OPERATION)?;
        if u.kind != ty && !(u.kind == Type::Sampler && ty == Type::Int)
            || start + n as usize > u.base + u.count
        {
            return Err(INVALID_OPERATION);
        }
        let width = ty.width();
        for i in 0..n as usize {
            let dst = &mut l.values[start + i];
            for (j, lane) in dst[..width].iter_mut().enumerate() {
                *lane = unsafe { data.add(i * width + j).read_unaligned() };
            }
            if width == 1 {
                dst[1..4].fill(unsafe { data.add(i).read_unaligned() });
            }
        }
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glUniform1i(loc: i32, x: i32) {
    uniform(loc, 1, Type::Int, 0, &(x as f32))
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glUniform1iv(loc: i32, n: i32, data: *const i32) {
    if loc == -1 {
        return;
    }
    if !(0..=MAX_UNIFORMS as i32).contains(&n) || n > 0 && data.is_null() {
        return state(|s| s.error(INVALID_VALUE));
    }
    let mut temp = [0f32; MAX_UNIFORMS];
    for i in 0..n {
        temp[i as usize] = unsafe { data.add(i as usize).read_unaligned() } as f32;
    }
    uniform(loc, n, Type::Int, 0, temp.as_ptr())
}
macro_rules! uniforms {
    ($size:literal,$name:ident,$array:ident,$($arg:ident),+)=>{
        #[unsafe(no_mangle)]
        pub(super) extern "C" fn $name(loc:i32,$($arg:f32),+){uniform(loc,1,Type::Vector($size),0,[$($arg),+].as_ptr())}
        #[unsafe(no_mangle)]
        pub(super) extern "C" fn $array(loc:i32,n:i32,data:*const f32){uniform(loc,n,Type::Vector($size),0,data)}
    }
}
uniforms!(1, glUniform1f, glUniform1fv, x);
uniforms!(2, glUniform2f, glUniform2fv, x, y);
uniforms!(3, glUniform3f, glUniform3fv, x, y, z);
uniforms!(4, glUniform4f, glUniform4fv, x, y, z, w);
macro_rules! matrix {
    ($n:literal,$name:ident) => {
        #[unsafe(no_mangle)]
        pub(super) extern "C" fn $name(loc: i32, count: i32, transpose: u8, data: *const f32) {
            uniform(loc, count, Type::Matrix($n), transpose, data)
        }
    };
}
matrix!(2, glUniformMatrix2fv);
matrix!(3, glUniformMatrix3fv);
matrix!(4, glUniformMatrix4fv);
struct ActiveInfo {
    capacity: i32,
    length: *mut i32,
    size: *mut i32,
    kind: *mut u32,
    name: *mut c_char,
}
impl ActiveInfo {
    fn query(self, id: u32, index: u32, uniform: bool) {
        with(|_, p| {
            let l = p.program(id)?.linked.as_ref().ok_or(INVALID_OPERATION)?;
            if self.size.is_null() || self.kind.is_null() {
                return Err(INVALID_VALUE);
            }
            let (name, ty, n) = if uniform {
                let u = l.uniforms.get(index as usize).ok_or(INVALID_VALUE)?;
                let name = if u.count > 1 {
                    format!("{}[0]", u.name)
                } else {
                    u.name.clone()
                };
                (name, u.kind, u.count)
            } else {
                let var = l
                    .vertex
                    .vars
                    .iter()
                    .filter(|v| v.storage == Storage::Attribute)
                    .nth(index as usize)
                    .ok_or(INVALID_VALUE)?;
                (var.name.clone(), var.kind, var.count)
            };
            copy_string(&name, self.capacity, self.length, self.name)?;
            unsafe {
                self.size.write_unaligned(n as i32);
                self.kind.write_unaligned(ty.gl());
            }
            Ok(())
        });
    }
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetActiveUniform(
    id: u32,
    i: u32,
    capacity: i32,
    length: *mut i32,
    size: *mut i32,
    kind: *mut u32,
    name: *mut c_char,
) {
    ActiveInfo {
        capacity,
        length,
        size,
        kind,
        name,
    }
    .query(id, i, true)
}
#[unsafe(no_mangle)]
pub(super) extern "C" fn glGetActiveAttrib(
    id: u32,
    i: u32,
    capacity: i32,
    length: *mut i32,
    size: *mut i32,
    kind: *mut u32,
    name: *mut c_char,
) {
    ActiveInfo {
        capacity,
        length,
        size,
        kind,
        name,
    }
    .query(id, i, false)
}
