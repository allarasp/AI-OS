//! A small JSON parser. Values keep the byte range they were parsed from so
//! callers can echo a sub-document back verbatim (the Claude API requires
//! assistant content, including thinking blocks, to be returned unchanged).

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Debug)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Node>),
    Obj(Vec<(String, Node)>),
}

#[derive(Clone, Debug)]
pub struct Node {
    pub v: Value,
    pub start: usize,
    pub end: usize,
}

impl Node {
    pub fn get(&self, key: &str) -> Option<&Node> {
        match &self.v {
            Value::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
    pub fn str(&self) -> Option<&str> {
        match &self.v {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn num(&self) -> Option<f64> {
        match self.v {
            Value::Num(n) => Some(n),
            _ => None,
        }
    }
    pub fn arr(&self) -> &[Node] {
        match &self.v {
            Value::Arr(a) => a,
            _ => &[],
        }
    }
    pub fn obj(&self) -> &[(String, Node)] {
        match &self.v {
            Value::Obj(m) => m,
            _ => &[],
        }
    }
    pub fn raw<'a>(&self, src: &'a str) -> &'a str {
        &src[self.start..self.end]
    }
    /// Convenience: `get(a)?.get(b)?...` with a dotted path.
    pub fn path(&self, p: &str) -> Option<&Node> {
        let mut n = self;
        for k in p.split('.') {
            n = n.get(k)?;
        }
        Some(n)
    }
}

pub fn parse(s: &str) -> Result<Node, usize> {
    let mut p = P { b: s.as_bytes(), i: 0, depth: 0 };
    p.ws();
    let n = p.value()?;
    p.ws();
    if p.i != p.b.len() {
        return Err(p.i);
    }
    Ok(n)
}

struct P<'a> {
    b: &'a [u8],
    i: usize,
    depth: u32,
}

impl P<'_> {
    fn ws(&mut self) {
        while self.i < self.b.len() && matches!(self.b[self.i], b' ' | b'\n' | b'\r' | b'\t') {
            self.i += 1;
        }
    }
    fn eat(&mut self, c: u8) -> Result<(), usize> {
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(self.i)
        }
    }
    fn lit(&mut self, w: &[u8]) -> Result<(), usize> {
        if self.b[self.i..].starts_with(w) {
            self.i += w.len();
            Ok(())
        } else {
            Err(self.i)
        }
    }
    fn value(&mut self) -> Result<Node, usize> {
        let start = self.i;
        self.depth += 1;
        if self.depth > 128 {
            return Err(self.i);
        }
        let v = match self.b.get(self.i) {
            Some(b'{') => {
                self.i += 1;
                let mut m = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b'}') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        let k = self.string()?;
                        self.ws();
                        self.eat(b':')?;
                        self.ws();
                        let v = self.value()?;
                        m.push((k, v));
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b'}') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err(self.i),
                        }
                    }
                }
                Value::Obj(m)
            }
            Some(b'[') => {
                self.i += 1;
                let mut a = Vec::new();
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                } else {
                    loop {
                        self.ws();
                        a.push(self.value()?);
                        self.ws();
                        match self.b.get(self.i) {
                            Some(b',') => self.i += 1,
                            Some(b']') => {
                                self.i += 1;
                                break;
                            }
                            _ => return Err(self.i),
                        }
                    }
                }
                Value::Arr(a)
            }
            Some(b'"') => Value::Str(self.string()?),
            Some(b't') => {
                self.lit(b"true")?;
                Value::Bool(true)
            }
            Some(b'f') => {
                self.lit(b"false")?;
                Value::Bool(false)
            }
            Some(b'n') => {
                self.lit(b"null")?;
                Value::Null
            }
            Some(_) => Value::Num(self.number()?),
            None => return Err(self.i),
        };
        self.depth -= 1;
        Ok(Node { v, start, end: self.i })
    }
    fn number(&mut self) -> Result<f64, usize> {
        let s = self.i;
        while self.i < self.b.len() && matches!(self.b[self.i], b'-' | b'+' | b'.' | b'e' | b'E' | b'0'..=b'9') {
            self.i += 1;
        }
        let t = core::str::from_utf8(&self.b[s..self.i]).map_err(|_| s)?;
        t.parse::<f64>().map_err(|_| s)
    }
    fn hex4(&mut self) -> Result<u32, usize> {
        let h = self.b.get(self.i..self.i + 4).ok_or(self.i)?;
        let t = core::str::from_utf8(h).map_err(|_| self.i)?;
        let v = u32::from_str_radix(t, 16).map_err(|_| self.i)?;
        self.i += 4;
        Ok(v)
    }
    fn string(&mut self) -> Result<String, usize> {
        self.eat(b'"')?;
        let mut out = Vec::new();
        loop {
            let c = *self.b.get(self.i).ok_or(self.i)?;
            self.i += 1;
            match c {
                b'"' => break,
                b'\\' => {
                    let e = *self.b.get(self.i).ok_or(self.i)?;
                    self.i += 1;
                    match e {
                        b'"' => out.push(b'"'),
                        b'\\' => out.push(b'\\'),
                        b'/' => out.push(b'/'),
                        b'b' => out.push(8),
                        b'f' => out.push(12),
                        b'n' => out.push(b'\n'),
                        b'r' => out.push(b'\r'),
                        b't' => out.push(b'\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xd800..0xdc00).contains(&cp) && self.b.get(self.i..self.i + 2) == Some(b"\\u") {
                                self.i += 2;
                                let lo = self.hex4()?;
                                cp = 0x10000 + ((cp - 0xd800) << 10) + (lo.wrapping_sub(0xdc00) & 0x3ff);
                            }
                            let ch = char::from_u32(cp).unwrap_or('\u{fffd}');
                            let mut buf = [0u8; 4];
                            out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
                        }
                        _ => return Err(self.i),
                    }
                }
                c => out.push(c),
            }
        }
        String::from_utf8(out).map_err(|_| self.i)
    }
}
