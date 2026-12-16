//! Bounded object macros and conditional compilation for GLSL ES.
//! All tokens borrow the submitted source or a predefined scalar.
use super::Result;
use std::collections::BTreeMap;

const MAX_TOKENS: usize = 2048;
const MAX_MACROS: usize = 64;
const MAX_DEPTH: usize = 16;

#[derive(Clone, Copy)]
struct Conditional {
    outer: bool,
    taken: bool,
    saw_else: bool,
}

struct Source<'a> {
    macros: BTreeMap<&'a str, Vec<&'a str>>,
    stack: Vec<Conditional>,
    active: bool,
    budget: usize,
    tokens: Vec<&'a str>,
}

pub(super) fn tokens(source: &str) -> Result<Vec<&str>> {
    let mut state = Source {
        macros: BTreeMap::from([
            ("GL_ES", vec!["1"]),
            ("GL_FRAGMENT_PRECISION_HIGH", vec!["1"]),
            ("__VERSION__", vec!["100"]),
        ]),
        stack: Vec::new(),
        active: true,
        budget: 4 * MAX_TOKENS,
        tokens: Vec::new(),
    };
    let mut comment = false;
    for line in source.lines() {
        let mut words = Vec::new();
        let mut rest = line;
        while !rest.is_empty() {
            if comment {
                if let Some((_, tail)) = rest.split_once("*/") {
                    comment = false;
                    rest = tail;
                    continue;
                }
                break;
            }
            rest = rest.trim_start();
            if rest.is_empty() || rest.starts_with("//") {
                break;
            }
            if let Some(tail) = rest.strip_prefix("/*") {
                comment = true;
                rest = tail;
                continue;
            }
            if words.len() == MAX_TOKENS {
                return Err("line token limit");
            }
            let (token, tail) = lex(rest)?;
            words.push(token);
            rest = tail;
        }
        if let Some(directive) = words.strip_prefix(&["#"]) {
            state.directive(directive)?;
        } else if state.active {
            for token in words {
                state.expand(token, 0)?;
            }
        }
    }
    if comment {
        return Err("unterminated comment");
    }
    if !state.stack.is_empty() {
        return Err("unterminated conditional");
    }
    Ok(state.tokens)
}

fn lex(input: &str) -> Result<(&str, &str)> {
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
    } else if !b";.,()[]{}=+-*/#<>!&|:?%".contains(&bytes[0]) {
        return Err("unexpected token");
    }
    Ok(input.split_at(end))
}

impl<'a> Source<'a> {
    fn expand(&mut self, token: &'a str, depth: usize) -> Result<()> {
        self.budget = self.budget.checked_sub(1).ok_or("macro expansion limit")?;
        if depth >= MAX_DEPTH {
            return Err("recursive macro");
        }
        if let Some(body) = self.macros.get(token) {
            for i in 0..body.len() {
                let word = self.macros[token][i];
                self.expand(word, depth + 1)?;
            }
        } else {
            if self.tokens.len() >= MAX_TOKENS {
                return Err("token limit");
            }
            self.tokens.push(token);
        }
        Ok(())
    }

    fn condition(&self, args: &[&str]) -> Result<bool> {
        let (negate, args) = match args.strip_prefix(&["!"]) {
            Some(rest) => (true, rest),
            None => (false, args),
        };
        let value = match args {
            ["defined", name] | ["defined", "(", name, ")"] => self.macros.contains_key(name),
            [word] => match self.macros.get(word).map(Vec::as_slice) {
                Some([item]) => item.parse::<i32>().map_err(|_| "noninteger condition")? != 0,
                None if valid_name(word) => false,
                None => word.parse::<i32>().map_err(|_| "invalid condition")? != 0,
                _ => return Err("unsupported condition"),
            },
            _ => return Err("unsupported condition"),
        };
        Ok(negate ^ value)
    }

    fn directive(&mut self, words: &[&'a str]) -> Result<()> {
        match words {
            [op @ ("ifdef" | "ifndef" | "if"), args @ ..] => {
                if self.stack.len() >= MAX_DEPTH {
                    return Err("conditional depth");
                }
                let yes = if *op == "if" {
                    self.active && self.condition(args)?
                } else {
                    let [name] = args else {
                        return Err("invalid conditional");
                    };
                    self.macros.contains_key(name) ^ (*op == "ifndef")
                };
                self.stack.push(Conditional {
                    outer: self.active,
                    taken: yes,
                    saw_else: false,
                });
                self.active &= yes;
            }
            ["else"] | ["elif", ..] => {
                let current = *self.stack.last().ok_or("unexpected else")?;
                if current.saw_else {
                    return Err("duplicate else");
                }
                let final_branch = words[0] == "else";
                self.active = current.outer
                    && !current.taken
                    && (final_branch || self.condition(&words[1..])?);
                let top = self.stack.last_mut().unwrap();
                top.saw_else = final_branch;
                top.taken |= self.active;
            }
            ["endif"] => {
                self.active = self.stack.pop().ok_or("unexpected endif")?.outer;
            }
            _ if !self.active => {}
            [] | ["version", "100"] | ["version", "100", "es"] => {}
            ["define", name, body @ ..] if writable(name) => {
                if body.len() > 64 || self.macros.len() >= MAX_MACROS {
                    return Err("macro definition limit");
                }
                if body.first().is_some_and(|s| {
                    *s == "(" && s.as_ptr() as usize == name.as_ptr() as usize + name.len()
                }) {
                    return Err("function macros are unsupported");
                }
                if let Some(previous) = self.macros.insert(*name, body.to_vec())
                    && previous != body
                {
                    return Err("macro redefinition");
                }
            }
            ["undef", name] if writable(name) => {
                self.macros.remove(name);
            }
            ["extension", _, ":", "disable" | "warn" | "enable"] => {}
            _ => return Err("unsupported preprocessor directive"),
        }
        Ok(())
    }
}

fn valid_name(name: &str) -> bool {
    matches!(
        name.as_bytes().first(),
        Some(b'a'..=b'z' | b'A'..=b'Z' | b'_')
    )
}
fn writable(name: &str) -> bool {
    valid_name(name) && !name.starts_with("GL_") && !name.contains("__")
}
