//! Straight-line helpers are inlined into the existing register machine.
//! Temporary registers, frame depth and emitted instructions are bounded.
use super::*;

impl<'a> Compiler<'a> {
    fn lookup(&self, name: &str) -> Result<&Variable> {
        self.stage.vars[self.scope..]
            .iter()
            .rev()
            .chain(&self.stage.vars[..self.globals])
            .find(|v| v.name == name)
            .ok_or("undeclared variable")
    }

    pub(super) fn reference(&mut self, name: &str) -> Result<Value> {
        let var = self.lookup(name)?;
        let (kind, base, count) = (var.kind, var.slot, var.count);
        if !self.take("[") {
            return Ok(Value { reg: base, kind });
        }
        if let Ok(offset) = self.peek().parse::<usize>()
            && self.tokens.get(self.at + 1) == Some(&"]")
        {
            self.at += 2;
            if offset >= count {
                return Err("array index out of bounds");
            }
            return Ok(Value {
                reg: base + offset,
                kind,
            });
        }
        let index = self.expr(0)?;
        self.expect("]")?;
        if index.kind != Type::Int || count <= 1 || !self.vertex {
            return Err("unsupported dynamic array index");
        }
        self.emit(
            kind,
            Op::Index {
                base,
                count,
                index: index.reg,
                matrix: matches!(kind, Type::Matrix(_)),
            },
        )
    }

    pub(super) fn function(&mut self, result: Type) -> Result<()> {
        let name = self.next()?;
        if self.functions.len() >= 16
            || name == "main"
            || name.starts_with("gl_")
            || self.functions.iter().any(|f| f.name == name)
        {
            return Err("invalid helper declaration");
        }
        self.expect("(")?;
        let mut params = Vec::new();
        self.take("void");
        if !self.take(")") {
            loop {
                if params.len() >= 4 {
                    return Err("parameter limit");
                }
                self.take("const");
                self.take("in");
                self.precision();
                let kind = Type::parse(self.next()?).ok_or("invalid parameter type")?;
                let param = self.next()?;
                params.push((param, kind));
                if self.take(")") {
                    break;
                }
                self.expect(",")?;
            }
        }
        self.expect("{")?;
        let start = self.at;
        while !self.take("}") {
            if self.next()? == "{" {
                return Err("unsupported control flow");
            }
        }
        self.functions.push(Function {
            name,
            result,
            params,
            start,
            end: self.at,
        });
        Ok(())
    }

    pub(super) fn inline(&mut self, name: &str, args: &[Value]) -> Result<Value> {
        if self.calls >= 8 {
            return Err("helper nesting limit");
        }
        let function = self
            .functions
            .iter()
            .find(|f| f.name == name)
            .ok_or("unsupported function or argument types")?
            .clone();
        if args.len() != function.params.len() {
            return Err("helper arity");
        }
        let result = Value {
            kind: function.result,
            reg: self.alloc(1)?,
        };
        let count = self.stage.count;
        let vars = self.stage.vars.len();
        let (caller, scope) = (self.at, self.scope);
        self.at = function.start;
        self.scope = vars;
        self.calls += 1;
        for (&arg, &(param, kind)) in args.iter().zip(&function.params) {
            let reg = self.declare(param, kind, Storage::Local, 1)?;
            self.copy(Value { reg, kind }, arg)?;
        }
        self.body(Some(result))?;
        if self.at != function.end {
            return Err("invalid helper extent");
        }
        self.calls -= 1;
        self.at = caller;
        self.scope = scope;
        self.stage.vars.truncate(vars);
        self.stage.count = count;
        Ok(result)
    }

    fn copy(&mut self, dst: Value, src: Value) -> Result<()> {
        if dst.kind != src.kind {
            return Err("assignment type mismatch");
        }
        self.emit_to(
            dst.reg,
            if matches!(dst.kind, Type::Matrix(_)) {
                Op::CopyMatrix(src.reg)
            } else {
                Op::Copy(src.reg)
            },
        )
    }

    pub(super) fn body(&mut self, result: Option<Value>) -> Result<()> {
        while !self.take("}") {
            if self.take(";") {
                continue;
            }
            if self.take("return") {
                if let Some(dst) = result {
                    let rhs = self.expr(0)?;
                    self.copy(dst, rhs)?;
                }
                self.expect(";")?;
                return self.expect("}");
            }
            let constant = self.take("const");
            self.precision();
            let ty = Type::parse(self.peek());
            if ty.is_some() {
                self.next()?;
            }
            loop {
                let name = self.next()?;
                let dst = if let Some(kind) = ty {
                    let reg = self.declare(name, kind, Storage::Local, 1)?;
                    Value { reg, kind }
                } else {
                    let v = self.lookup(name)?;
                    if !(matches!(v.storage, Storage::Local | Storage::Output)
                        || self.vertex && v.storage == Storage::Varying)
                        || self.calls != 0 && v.storage != Storage::Local
                    {
                        return Err("read-only target");
                    }
                    Value {
                        reg: v.slot,
                        kind: v.kind,
                    }
                };
                let used = self.stage.count;
                if ty.is_none() || self.peek() == "=" {
                    self.assignment(dst, ty.is_none())?;
                } else if constant {
                    return Err("missing constant initializer");
                }
                self.stage.count = used;
                if ty.is_none() || !self.take(",") {
                    break;
                }
            }
            self.expect(";")?;
        }
        if result.is_some() {
            return Err("missing helper return");
        }
        Ok(())
    }

    fn assignment(&mut self, dst: Value, update: bool) -> Result<()> {
        let parts = if update && self.take(".") {
            let Type::Vector(n) = dst.kind else {
                return Err("invalid assignment target");
            };
            let (lanes, count) = swizzle(self.next()?, n)?;
            if (0..count).any(|i| lanes[..i].contains(&lanes[i])) {
                return Err("duplicate assignment lane");
            }
            Some((lanes, count))
        } else {
            None
        };
        let op = if update && matches!(self.peek(), "+" | "-" | "*" | "/") {
            Some(self.next()?)
        } else {
            None
        };
        self.expect("=")?;
        let mut rhs = self.expr(0)?;
        if let Some(op) = op {
            let lhs = if let Some((lanes, count)) = parts {
                self.emit(Type::Vector(count), Op::Swizzle(dst.reg, lanes))?
            } else {
                dst
            };
            rhs = self.binary(lhs, rhs, op)?;
        }
        if let Some((lanes, count)) = parts {
            if rhs.kind != Type::Vector(count) {
                return Err("assignment width");
            }
            let mut packed = std::array::from_fn(|i| (dst.reg, i));
            for i in 0..count {
                packed[lanes[i]] = (rhs.reg, i);
            }
            self.emit_to(dst.reg, Op::Pack(packed))?;
        } else {
            self.copy(dst, rhs)?;
        }
        if dst.reg == self.stage.output {
            self.wrote = true;
        }
        Ok(())
    }
}

pub(super) fn swizzle(word: &str, n: usize) -> Result<([usize; 4], usize)> {
    if !(1..=4).contains(&word.len()) {
        return Err("invalid swizzle size");
    }
    let mut lanes = [0; 4];
    let alphabet = [b"xyzw", b"rgba", b"stpq"]
        .into_iter()
        .find(|set| set.contains(&word.as_bytes()[0]))
        .ok_or("invalid swizzle")?;
    for (i, c) in word.bytes().enumerate() {
        lanes[i] = alphabet[..n]
            .iter()
            .position(|&a| a == c)
            .ok_or("invalid swizzle lane")?;
    }
    if word.len() == 1 {
        lanes = [lanes[0]; 4];
    }
    Ok((lanes, word.len()))
}
