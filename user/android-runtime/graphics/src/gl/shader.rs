//! A bounded compiler for straight-line GLSL ES 1.00 expressions. No
//! native code is generated. Unsupported syntax fails compilation.
use super::objects::Color;

pub(super) const REGISTERS: usize = 64;
const INSTRUCTIONS: usize = 192;
pub(super) const MAX_VARYINGS: usize = 8;
pub(super) const MAX_UNIFORMS: usize = 64;
pub(super) const VERTEX: u32 = 0x8b31;
pub(super) const FRAGMENT: u32 = 0x8b30;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Type {
    Vector(usize),
    Matrix(usize),
    Sampler,
    Int,
}

impl Type {
    pub fn gl(self) -> u32 {
        match self {
            Self::Vector(1) => 0x1406,
            Self::Vector(n) => 0x8b50 + (n as u32 - 2),
            Self::Matrix(n) => 0x8b5a + (n as u32 - 2),
            Self::Sampler => 0x8b5e,
            Self::Int => 0x1404,
        }
    }
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "int" | "bool" => Self::Int,
            "float" => Self::Vector(1),
            "vec2" => Self::Vector(2),
            "vec3" => Self::Vector(3),
            "vec4" => Self::Vector(4),
            "mat2" => Self::Matrix(2),
            "mat3" => Self::Matrix(3),
            "mat4" => Self::Matrix(4),
            "sampler2D" => Self::Sampler,
            _ => return None,
        })
    }
    pub fn width(self) -> usize {
        match self {
            Self::Vector(n) => n,
            Self::Matrix(n) => n * n,
            _ => 1,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Storage {
    Attribute,
    Uniform,
    Varying,
    Local,
    Output,
}
#[derive(Clone)]
pub(super) struct Variable {
    pub name: String,
    pub kind: Type,
    pub count: usize,
    pub slot: usize,
    pub storage: Storage,
}
#[derive(Clone, Copy)]
struct Value {
    reg: usize,
    kind: Type,
}
#[derive(Clone, Copy)]
pub(super) enum Op {
    Load(Color),
    Copy(usize),
    Swizzle(usize, [usize; 4]),
    Pack([(usize, usize); 4]),
    Add(usize, usize),
    Sub(usize, usize),
    Mul(usize, usize),
    Div(usize, usize),
    MatVec(usize, usize, usize),
    MatMul(usize, usize, usize),
    Dot(usize, usize, usize),
    Sample(usize, usize),
    Mix(usize, usize, usize),
    Clamp(usize, usize, usize),
    Min(usize, usize),
    Max(usize, usize),
    Neg(usize),
    Abs(usize),
}
#[derive(Clone)]
pub(super) struct Stage {
    pub vars: Vec<Variable>,
    pub operations: Vec<(usize, Op)>,
    pub output: usize,
    pub count: usize,
}
struct Compiler<'a> {
    vertex: bool,
    tokens: Vec<&'a str>,
    at: usize,
    stage: Stage,
    depth: usize,
    wrote: bool,
}

fn tokens(source: &str) -> Result<Vec<&str>> {
    let mut result = Vec::new();
    let mut input = source;
    while !input.is_empty() {
        input = input.trim_start();
        if input.is_empty() {
            break;
        }
        if result.len() >= 2048 {
            return Err("token limit");
        }
        if input.starts_with("//") || input.starts_with('#') {
            let (line, rest) = input.split_once('\n').unwrap_or((input, ""));
            if line.starts_with('#') && !matches!(line.trim(), "#version 100" | "#version 100 es") {
                return Err("unsupported preprocessor directive");
            }
            input = rest;
            continue;
        }
        if let Some(comment) = input.strip_prefix("/*") {
            input = comment.split_once("*/").ok_or("unterminated comment")?.1;
            continue;
        }
        let bytes = input.as_bytes();
        let mut end = 1;
        if bytes[0].is_ascii_alphabetic() || bytes[0] == b'_' {
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
        } else if bytes[0].is_ascii_digit()
            || bytes[0] == b'.' && bytes.get(1).is_some_and(u8::is_ascii_digit)
        {
            while end < bytes.len() && (bytes[end].is_ascii_digit() || bytes[end] == b'.') {
                end += 1;
            }
            if matches!(bytes.get(end), Some(b'e' | b'E')) {
                end += 1;
                if matches!(bytes.get(end), Some(b'+' | b'-')) {
                    end += 1;
                }
                while end < bytes.len() && bytes[end].is_ascii_digit() {
                    end += 1;
                }
            }
        } else if !b";.,()[]{}=+-*/".contains(&bytes[0]) {
            return Err("unexpected token");
        }
        let (word, rest) = input.split_at(end);
        result.push(word);
        input = rest;
    }
    Ok(result)
}

pub(super) fn compile(source: &str, kind: u32) -> Result<Stage> {
    Compiler {
        vertex: kind == VERTEX,
        tokens: tokens(source)?,
        at: 0,
        stage: Stage {
            vars: Vec::new(),
            operations: Vec::new(),
            output: 0,
            count: 0,
        },
        depth: 0,
        wrote: false,
    }
    .parse()
}

impl<'a> Compiler<'a> {
    fn peek(&self) -> &'a str {
        self.tokens.get(self.at).copied().unwrap_or("")
    }
    fn next(&mut self) -> Result<&'a str> {
        let token = self.peek();
        if token.is_empty() {
            return Err("unexpected end of source");
        }
        self.at += 1;
        Ok(token)
    }
    fn take(&mut self, s: &str) -> bool {
        if self.peek() == s {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, s: &str) -> Result<()> {
        if self.take(s) {
            Ok(())
        } else {
            Err("missing separator")
        }
    }
    fn precision(&mut self) {
        if matches!(self.peek(), "lowp" | "mediump" | "highp") {
            self.at += 1;
        }
    }

    fn alloc(&mut self, n: usize) -> Result<usize> {
        let base = self.stage.count;
        if n == 0 || n > REGISTERS - base {
            return Err("register limit");
        }
        self.stage.count += n;
        Ok(base)
    }
    fn declare(&mut self, name: &str, kind: Type, storage: Storage, count: usize) -> Result<usize> {
        if name.len() > 127
            || !matches!(
                name.as_bytes().first(),
                Some(b'a'..=b'z' | b'A'..=b'Z' | b'_')
            )
            || self.stage.vars.iter().any(|v| v.name == name)
        {
            return Err("invalid or duplicate variable");
        }
        let slot = self.alloc(count)?;
        self.stage.vars.push(Variable {
            name: name.into(),
            kind,
            storage,
            count,
            slot,
        });
        Ok(slot)
    }
    fn emit_to(&mut self, reg: usize, op: Op) -> Result<()> {
        if self.stage.operations.len() >= INSTRUCTIONS {
            return Err("instruction limit");
        }
        self.stage.operations.push((reg, op));
        Ok(())
    }
    fn emit(&mut self, kind: Type, op: Op) -> Result<Value> {
        let reg = self.alloc(1)?;
        self.emit_to(reg, op)?;
        Ok(Value { reg, kind })
    }
    fn index(&mut self) -> Result<usize> {
        let n = self
            .next()?
            .parse::<usize>()
            .map_err(|_| "constant array index required")?;
        self.expect("]")?;
        Ok(n)
    }
    fn parse(mut self) -> Result<Stage> {
        use Storage::*;
        let output = if self.vertex {
            "gl_Position"
        } else {
            "gl_FragColor"
        };
        self.stage.output = self.declare(output, Type::Vector(4), Output, 1)?;
        while self.peek() != "void" {
            if self.take("precision") {
                self.precision();
                self.next()?;
                self.expect(";")?;
                continue;
            }
            let storage = match self.next()? {
                "attribute" if self.vertex => Attribute,
                "uniform" => Uniform,
                "varying" => Varying,
                "in" if self.vertex => Attribute,
                "in" if !self.vertex => Varying,
                "out" if self.vertex => Varying,
                "const" => return Err("unsupported global constant"),
                "float" | "vec2" | "vec3" | "vec4" => return Err("unsupported global vector"),
                "mat4" => return Err("unsupported global matrix"),
                "lowp" | "mediump" | "highp" => return Err("unsupported global precision"),
                _ => return Err("unsupported global declaration"),
            };
            self.precision();
            let ty = Type::parse(self.next()?).ok_or("unsupported type")?;
            if !matches!(ty, Type::Vector(_)) && storage != Uniform {
                return Err("unsupported interface type");
            }
            loop {
                let name = self.next()?;
                let n = if storage == Uniform && self.take("[") {
                    self.index()?
                } else {
                    1
                };
                self.declare(name, ty, storage, n)?;
                if !self.take(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        self.expect("void")?;
        self.expect("main")?;
        self.expect("(")?;
        self.take("void");
        self.expect(")")?;
        self.expect("{")?;
        let base = self.stage.count;
        while !self.take("}") {
            if self.take(";") {
                continue;
            }
            self.take("const");
            self.precision();
            let ty = Type::parse(self.peek());
            if ty.is_some() {
                self.next()?;
            }
            loop {
                let name = self.next()?;
                let lhs = if let Some(kind) = ty {
                    let reg = self.declare(name, kind, Local, 1)?;
                    Value { reg, kind }
                } else {
                    let v = self
                        .stage
                        .vars
                        .iter()
                        .find(|v| v.name == name)
                        .ok_or("unknown assignment target")?;
                    if !(matches!(v.storage, Local | Output) || self.vertex && v.storage == Varying)
                    {
                        return Err("read-only target");
                    }
                    Value {
                        reg: v.slot,
                        kind: v.kind,
                    }
                };
                let used = self.stage.count;
                if self.take("=") {
                    let rhs = self.expr(0)?;
                    if lhs.kind != rhs.kind {
                        return Err("assignment type mismatch");
                    }
                    self.emit_to(lhs.reg, Op::Copy(rhs.reg))?;
                    if lhs.reg == self.stage.output {
                        self.wrote = true;
                    }
                } else if ty.is_none() {
                    return Err("assignment expected");
                }
                self.stage.count = used.max(base);
                if ty.is_none() || !self.take(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        if !self.wrote || !self.peek().is_empty() {
            return Err("missing shader output or trailing code");
        }
        Ok(self.stage)
    }

    fn expr(&mut self, min: u8) -> Result<Value> {
        if self.depth >= 24 {
            return Err("expression nesting limit");
        }
        self.depth += 1;
        let mut lhs = self.primary()?;
        loop {
            let operator = self.peek();
            let priority = match operator {
                "+" | "-" => 1,
                "*" | "/" => 2,
                _ => break,
            };
            if priority < min {
                break;
            }
            self.next()?;
            let rhs = self.expr(priority + 1)?;
            let (a, b) = (lhs.reg, rhs.reg);
            use Type::{Matrix, Vector};
            lhs = match (lhs.kind, rhs.kind, operator) {
                (Matrix(n), Vector(m), "*") if n == m => {
                    self.emit(Vector(n), Op::MatVec(a, b, n))?
                }
                (Matrix(n), Matrix(m), "*") if n == m => {
                    self.emit(Matrix(n), Op::MatMul(a, b, n))?
                }
                (Vector(n), Vector(m), _) if n == m || n == 1 || m == 1 => {
                    let op = match operator {
                        "+" => Op::Add(a, b),
                        "-" => Op::Sub(a, b),
                        "*" => Op::Mul(a, b),
                        _ => Op::Div(a, b),
                    };
                    self.emit(Vector(n.max(m)), op)?
                }
                _ => return Err("invalid operand types"),
            };
        }
        self.depth -= 1;
        Ok(lhs)
    }
    fn primary(&mut self) -> Result<Value> {
        let word = self.next()?;
        let mut v = if word == "(" {
            let v = self.expr(0)?;
            self.expect(")")?;
            v
        } else if word == "-" || word == "+" {
            let v = self.expr(3)?;
            if word == "-" {
                self.emit(v.kind, Op::Neg(v.reg))?
            } else {
                v
            }
        } else if let Ok(n) = word.parse::<f32>() {
            self.emit(Type::Vector(1), Op::Load([n; 4]))?
        } else if self.take("(") {
            let mut args = Vec::new();
            while !self.take(")") {
                if args.len() == 4 {
                    return Err("too many arguments");
                }
                args.push(self.expr(0)?);
                if self.take(")") {
                    break;
                }
                self.expect(",")?;
            }
            self.call(word, &args)?
        } else {
            let at = if self.take("[") { self.index()? } else { 0 };
            let var = self
                .stage
                .vars
                .iter()
                .find(|v| v.name == word)
                .ok_or("undeclared variable")?;
            if at >= var.count {
                return Err("array index out of bounds");
            }
            Value {
                reg: var.slot + at,
                kind: var.kind,
            }
        };
        while self.take(".") {
            let Type::Vector(n) = v.kind else {
                return Err("swizzle requires a vector");
            };
            let sw = self.next()?.as_bytes();
            if sw.len() > 4 {
                return Err("swizzle too long");
            }
            let mut lanes = [0; 4];
            for (i, &c) in sw.iter().enumerate() {
                let lane = match c {
                    b'x' | b'r' | b's' => 0,
                    b'y' | b'g' | b't' => 1,
                    b'z' | b'b' | b'p' => 2,
                    b'w' | b'a' | b'q' => 3,
                    _ => return Err("invalid swizzle"),
                };
                if lane >= n {
                    return Err("component out of range");
                }
                lanes[i] = lane;
            }
            if sw.len() == 1 {
                lanes = [lanes[0]; 4];
            }
            v = self.emit(Type::Vector(sw.len()), Op::Swizzle(v.reg, lanes))?;
        }
        Ok(v)
    }
    fn call(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        use Type::Vector;
        if let Some(Vector(n)) = Type::parse(name) {
            let mut lanes = [(0, 0); 4];
            let mut i = 0;
            for v in args {
                let Vector(m) = v.kind else {
                    return Err("vector argument expected");
                };
                if i >= n {
                    return Err("too many components");
                }
                for j in 0..m.min(n - i) {
                    lanes[i] = (v.reg, j);
                    i += 1;
                }
            }
            if i == 1 {
                lanes = [lanes[0]; 4];
            } else if i != n {
                return Err("missing vector components");
            }
            return self.emit(Vector(n), Op::Pack(lanes));
        }
        match (name, args) {
            ("texture2D", [a, b]) if a.kind == Type::Sampler && b.kind == Vector(2) => {
                self.emit(Vector(4), Op::Sample(a.reg, b.reg))
            }
            ("abs", [v]) => self.emit(v.kind, Op::Abs(v.reg)),
            ("dot", [a, b]) if a.kind == b.kind && matches!(a.kind, Vector(_)) => {
                self.emit(Vector(1), Op::Dot(a.reg, b.reg, a.kind.width()))
            }
            ("mix", [a, b, c]) => self.emit(a.kind, Op::Mix(a.reg, b.reg, c.reg)),
            ("clamp", [a, b, c]) => self.emit(a.kind, Op::Clamp(a.reg, b.reg, c.reg)),
            ("min", [a, b]) => self.emit(a.kind, Op::Min(a.reg, b.reg)),
            ("max", [a, b]) => self.emit(a.kind, Op::Max(a.reg, b.reg)),
            _ => Err("unsupported function or argument types"),
        }
    }
}
