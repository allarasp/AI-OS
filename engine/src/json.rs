//! A small JSON reader and writer (no_std): the exam and training files
//! (`engine/data/os_skills/*.jsonl`) on the host and in the kernel.
use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;


#[derive(Clone, Debug)]
pub enum J {
    Null,
    B(bool),
    N(f64),
    S(String),
    A(Vec<J>),
    O(Vec<(String, J)>),
}

impl J {
    pub fn get(&self, k: &str) -> &J {
        match self {
            J::O(v) => v.iter().find(|(kk, _)| kk == k).map(|(_, v)| v).unwrap_or(&J::Null),
            _ => &J::Null,
        }
    }
    pub fn s(&self) -> Option<&str> {
        if let J::S(s) = self { Some(s) } else { None }
    }
    pub fn arr(&self) -> &[J] {
        if let J::A(v) = self { v } else { &[] }
    }
    pub fn b(&self) -> bool {
        matches!(self, J::B(true))
    }
}

pub fn parse(t: &str) -> Option<J> {
    let c: Vec<char> = t.chars().collect();
    let mut i = 0;
    let v = val(&c, &mut i)?;
    Some(v)
}

fn ws(c: &[char], i: &mut usize) {
    while *i < c.len() && c[*i].is_whitespace() {
        *i += 1;
    }
}

fn val(c: &[char], i: &mut usize) -> Option<J> {
    ws(c, i);
    match *c.get(*i)? {
        '{' => {
            *i += 1;
            let mut o = Vec::new();
            loop {
                ws(c, i);
                if c.get(*i) == Some(&'}') {
                    *i += 1;
                    return Some(J::O(o));
                }
                let J::S(k) = val(c, i)? else { return None };
                ws(c, i);
                if c.get(*i) != Some(&':') {
                    return None;
                }
                *i += 1;
                o.push((k, val(c, i)?));
                ws(c, i);
                if c.get(*i) == Some(&',') {
                    *i += 1;
                }
            }
        }
        '[' => {
            *i += 1;
            let mut a = Vec::new();
            loop {
                ws(c, i);
                if c.get(*i) == Some(&']') {
                    *i += 1;
                    return Some(J::A(a));
                }
                a.push(val(c, i)?);
                ws(c, i);
                if c.get(*i) == Some(&',') {
                    *i += 1;
                }
            }
        }
        '"' => {
            *i += 1;
            let mut s = String::new();
            while *i < c.len() && c[*i] != '"' {
                if c[*i] == '\\' {
                    *i += 1;
                    match c.get(*i)? {
                        'n' => s.push('\n'),
                        't' => s.push('\t'),
                        'u' => {
                            let h: String = c.get(*i + 1..*i + 5)?.iter().collect();
                            s.push(char::from_u32(u32::from_str_radix(&h, 16).ok()?).unwrap_or('?'));
                            *i += 4;
                        }
                        x => s.push(*x),
                    }
                } else {
                    s.push(c[*i]);
                }
                *i += 1;
            }
            *i += 1;
            Some(J::S(s))
        }
        't' => {
            *i += 4;
            Some(J::B(true))
        }
        'f' => {
            *i += 5;
            Some(J::B(false))
        }
        'n' => {
            *i += 4;
            Some(J::Null)
        }
        _ => {
            let st = *i;
            while *i < c.len() && (c[*i].is_ascii_digit() || "+-.eE".contains(c[*i])) {
                *i += 1;
            }
            c[st..*i].iter().collect::<String>().parse().ok().map(J::N)
        }
    }
}

/// JSON text in the model's own style: {"name": "x", "arguments": {"a": 1}}
pub fn dump(v: &J) -> String {
    match v {
        J::Null => "null".into(),
        J::B(b) => b.to_string(),
        J::N(n) => if *n == (*n as i64) as f64 { format!("{}", *n as i64) } else { n.to_string() },
        J::S(s) => {
            let mut o = String::from("\"");
            for c in s.chars() {
                match c {
                    '"' => o.push_str("\\\""),
                    '\\' => o.push_str("\\\\"),
                    '\n' => o.push_str("\\n"),
                    c => o.push(c),
                }
            }
            o.push('"');
            o
        }
        J::A(a) => format!("[{}]", a.iter().map(dump).collect::<Vec<_>>().join(", ")),
        J::O(o) => format!("{{{}}}", o.iter().map(|(k, v)| format!("{}: {}", dump(&J::S(k.clone())), dump(v))).collect::<Vec<_>>().join(", ")),
    }
}
