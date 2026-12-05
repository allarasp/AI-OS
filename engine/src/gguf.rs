//! GGUF (v2/v3) reader: metadata, tensor directory, data offsets.
//! The file is kept in memory as one byte buffer; tensors are views into it.

use alloc::string::{String, ToString};
use alloc::vec::Vec;
use alloc::format;

#[derive(Clone, Debug)]
pub enum Value {
    U(u64),
    I(i64),
    F(f64),
    Bool(bool),
    Str(String),
    Arr(Vec<Value>),
}

impl Value {
    pub fn as_u64(&self) -> Option<u64> {
        match *self {
            Value::U(v) => Some(v),
            Value::I(v) if v >= 0 => Some(v as u64),
            _ => None,
        }
    }
    pub fn as_f64(&self) -> Option<f64> {
        match *self {
            Value::F(v) => Some(v),
            Value::U(v) => Some(v as f64),
            Value::I(v) => Some(v as f64),
            _ => None,
        }
    }
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }
    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(a) => Some(a),
            _ => None,
        }
    }
}

/// ggml tensor element types we know about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GType {
    F32,
    F16,
    BF16,
    Q8_0,
    Q4_0,
    Q4K,
    Q5K,
    Q6K,
    Other(u32),
}

impl GType {
    pub fn from_id(id: u32) -> GType {
        match id {
            0 => GType::F32,
            1 => GType::F16,
            2 => GType::Q4_0,
            8 => GType::Q8_0,
            12 => GType::Q4K,
            13 => GType::Q5K,
            14 => GType::Q6K,
            30 => GType::BF16,
            x => GType::Other(x),
        }
    }
    /// (elements per block, bytes per block)
    pub fn block(&self) -> Option<(usize, usize)> {
        Some(match self {
            GType::F32 => (1, 4),
            GType::F16 | GType::BF16 => (1, 2),
            GType::Q8_0 => (32, 34),
            GType::Q4_0 => (32, 18),
            GType::Q4K => (256, 144),
            GType::Q5K => (256, 176),
            GType::Q6K => (256, 210),
            GType::Other(_) => return None,
        })
    }
    pub fn name(&self) -> String {
        match self {
            GType::Other(x) => format!("type{}", x),
            t => format!("{:?}", t),
        }
    }
}

#[derive(Clone, Debug)]
pub struct TensorInfo {
    pub name: String,
    pub dims: Vec<u64>,
    pub ty: GType,
    /// absolute byte offset in the file
    pub offset: usize,
    pub bytes: usize,
}

impl TensorInfo {
    pub fn elems(&self) -> u64 {
        self.dims.iter().product()
    }
}

pub struct Gguf {
    pub version: u32,
    pub kv: Vec<(String, Value)>,
    /// on-disk value type of each kv (and element type for arrays)
    pub kv_ty: Vec<(u32, u32)>,
    pub tensors: Vec<TensorInfo>,
    pub data_start: usize,
}

struct Rd<'a> {
    b: &'a [u8],
    p: usize,
}

impl<'a> Rd<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], String> {
        if self.p + n > self.b.len() {
            return Err("GGUF: truncated header".into());
        }
        let s = &self.b[self.p..self.p + n];
        self.p += n;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, String> {
        Ok(self.take(1)?[0])
    }
    fn u16(&mut self) -> Result<u16, String> {
        Ok(u16::from_le_bytes(self.take(2)?.try_into().unwrap()))
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(u32::from_le_bytes(self.take(4)?.try_into().unwrap()))
    }
    fn u64(&mut self) -> Result<u64, String> {
        Ok(u64::from_le_bytes(self.take(8)?.try_into().unwrap()))
    }
    fn str(&mut self) -> Result<String, String> {
        let n = self.u64()? as usize;
        let s = self.take(n)?;
        Ok(String::from_utf8_lossy(s).into_owned())
    }
    fn value(&mut self, t: u32) -> Result<Value, String> {
        Ok(match t {
            0 => Value::U(self.u8()? as u64),
            1 => Value::I(self.u8()? as i8 as i64),
            2 => Value::U(self.u16()? as u64),
            3 => Value::I(self.u16()? as i16 as i64),
            4 => Value::U(self.u32()? as u64),
            5 => Value::I(self.u32()? as i32 as i64),
            6 => Value::F(f32::from_bits(self.u32()?) as f64),
            7 => Value::Bool(self.u8()? != 0),
            8 => Value::Str(self.str()?),
            9 => {
                let et = self.u32()?;
                let n = self.u64()? as usize;
                if n > 16 << 20 {
                    return Err("GGUF: array too large".into());
                }
                let mut v = Vec::with_capacity(n);
                for _ in 0..n {
                    v.push(self.value(et)?);
                }
                Value::Arr(v)
            }
            10 => Value::U(self.u64()?),
            11 => Value::I(self.u64()? as i64),
            12 => Value::F(f64::from_bits(self.u64()?)),
            x => return Err(format!("GGUF: unknown value type {}", x)),
        })
    }
}

impl Gguf {
    /// Parse the header of a GGUF file held in `b`. Validates that every
    /// tensor lies inside the buffer.
    pub fn parse(b: &[u8]) -> Result<Gguf, String> {
        let mut r = Rd { b, p: 0 };
        if r.take(4)? != b"GGUF" {
            return Err("not a GGUF file".into());
        }
        let version = r.u32()?;
        if !(2..=3).contains(&version) {
            return Err(format!("GGUF version {} not supported", version));
        }
        let nt = r.u64()? as usize;
        let nkv = r.u64()? as usize;
        let mut kv = Vec::with_capacity(nkv);
        let mut kv_ty = Vec::with_capacity(nkv);
        for _ in 0..nkv {
            let k = r.str()?;
            let t = r.u32()?;
            let et = if t == 9 { u32::from_le_bytes(b.get(r.p..r.p + 4).ok_or("GGUF: truncated header")?.try_into().unwrap()) } else { 0 };
            let v = r.value(t)?;
            kv.push((k, v));
            kv_ty.push((t, et));
        }
        let align = kv
            .iter()
            .find(|(k, _)| k == "general.alignment")
            .and_then(|(_, v)| v.as_u64())
            .unwrap_or(32) as usize;
        let mut tensors = Vec::with_capacity(nt);
        for _ in 0..nt {
            let name = r.str()?;
            let nd = r.u32()? as usize;
            if nd > 4 {
                return Err("GGUF: too many dimensions".into());
            }
            let mut dims = Vec::new();
            for _ in 0..nd {
                dims.push(r.u64()?);
            }
            let ty = GType::from_id(r.u32()?);
            let off = r.u64()? as usize;
            tensors.push(TensorInfo { name, dims, ty, offset: off, bytes: 0 });
        }
        let data_start = r.p.div_ceil(align) * align;
        for t in tensors.iter_mut() {
            t.offset += data_start;
            if let Some((be, bb)) = t.ty.block() {
                let n = t.elems() as usize;
                t.bytes = n / be * bb;
                if t.offset + t.bytes > b.len() {
                    return Err(format!("GGUF: tensor {} lies outside the file (file truncated?)", t.name));
                }
            }
        }
        Ok(Gguf { version, kv, kv_ty, tensors, data_start })
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.kv.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
    pub fn u(&self, key: &str) -> Option<u64> {
        self.get(key).and_then(|v| v.as_u64())
    }
    pub fn f(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(|v| v.as_f64())
    }
    pub fn s(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(|v| v.as_str())
    }
    pub fn tensor(&self, name: &str) -> Option<&TensorInfo> {
        self.tensors.iter().find(|t| t.name == name)
    }
    pub fn arch(&self) -> String {
        self.s("general.architecture").unwrap_or("unknown").to_string()
    }
}

// ------------------------------------------------------------------ writer

/// Builds a GGUF v3 file (used to save adapters, merged and newly trained
/// models in a format llama.cpp can also read).
#[derive(Default)]
pub struct Writer {
    kv: Vec<(String, Value, u32, u32)>,
    tensors: Vec<(String, Vec<u64>, u32, Vec<u8>)>,
}

pub mod ty {
    pub const U32: u32 = 4;
    pub const I32: u32 = 5;
    pub const F32: u32 = 6;
    pub const BOOL: u32 = 7;
    pub const STR: u32 = 8;
    pub const ARR: u32 = 9;
    pub const U64: u32 = 10;
}

impl Writer {
    pub fn new() -> Writer {
        Writer::default()
    }
    /// Add a key with an explicit on-disk type (`et` = element type for arrays).
    pub fn kv(&mut self, k: &str, v: Value, t: u32, et: u32) {
        self.kv.retain(|e| e.0 != k);
        self.kv.push((String::from(k), v, t, et));
    }
    pub fn u32(&mut self, k: &str, v: u32) {
        self.kv(k, Value::U(v as u64), ty::U32, 0)
    }
    pub fn f32(&mut self, k: &str, v: f32) {
        self.kv(k, Value::F(v as f64), ty::F32, 0)
    }
    pub fn str(&mut self, k: &str, v: &str) {
        self.kv(k, Value::Str(String::from(v)), ty::STR, 0)
    }
    /// Copy every key of `g` that passes `keep`.
    pub fn copy_kv(&mut self, g: &Gguf, keep: impl Fn(&str) -> bool) {
        for (i, (k, v)) in g.kv.iter().enumerate() {
            if keep(k) {
                let (t, et) = g.kv_ty[i];
                self.kv(k, v.clone(), t, et);
            }
        }
    }
    /// `dims` in ggml order (ne0 = row length first).
    pub fn tensor(&mut self, name: &str, dims: &[u64], t: GType, data: Vec<u8>) {
        let id = match t {
            GType::F32 => 0,
            GType::F16 => 1,
            GType::Q4_0 => 2,
            GType::Q8_0 => 8,
            GType::Q4K => 12,
            GType::Q5K => 13,
            GType::Q6K => 14,
            GType::BF16 => 30,
            GType::Other(x) => x,
        };
        self.tensors.push((String::from(name), dims.to_vec(), id, data));
    }

    fn put_str(o: &mut Vec<u8>, s: &str) {
        o.extend_from_slice(&(s.len() as u64).to_le_bytes());
        o.extend_from_slice(s.as_bytes());
    }
    fn put_val(o: &mut Vec<u8>, v: &Value, t: u32, et: u32) {
        match t {
            0 | 1 | 7 => o.push(match v {
                Value::Bool(b) => *b as u8,
                Value::I(i) => *i as u8,
                v => v.as_u64().unwrap_or(0) as u8,
            }),
            2 | 3 => o.extend_from_slice(&(match v { Value::I(i) => *i as u16, v => v.as_u64().unwrap_or(0) as u16 }).to_le_bytes()),
            4 | 5 => o.extend_from_slice(&(match v { Value::I(i) => *i as u32, v => v.as_u64().unwrap_or(0) as u32 }).to_le_bytes()),
            6 => o.extend_from_slice(&(v.as_f64().unwrap_or(0.0) as f32).to_bits().to_le_bytes()),
            8 => Self::put_str(o, v.as_str().unwrap_or("")),
            9 => {
                let a = v.as_arr().unwrap_or(&[]);
                o.extend_from_slice(&et.to_le_bytes());
                o.extend_from_slice(&(a.len() as u64).to_le_bytes());
                for e in a {
                    Self::put_val(o, e, et, 0);
                }
            }
            10 | 11 => o.extend_from_slice(&(match v { Value::I(i) => *i as u64, v => v.as_u64().unwrap_or(0) }).to_le_bytes()),
            12 => o.extend_from_slice(&v.as_f64().unwrap_or(0.0).to_bits().to_le_bytes()),
            _ => {}
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        const ALIGN: usize = 32;
        let mut o = Vec::new();
        o.extend_from_slice(b"GGUF");
        o.extend_from_slice(&3u32.to_le_bytes());
        o.extend_from_slice(&(self.tensors.len() as u64).to_le_bytes());
        o.extend_from_slice(&(self.kv.len() as u64).to_le_bytes());
        for (k, v, t, et) in &self.kv {
            Self::put_str(&mut o, k);
            o.extend_from_slice(&t.to_le_bytes());
            Self::put_val(&mut o, v, *t, *et);
        }
        let mut off = 0usize;
        for (name, dims, t, data) in &self.tensors {
            Self::put_str(&mut o, name);
            o.extend_from_slice(&(dims.len() as u32).to_le_bytes());
            for d in dims {
                o.extend_from_slice(&d.to_le_bytes());
            }
            o.extend_from_slice(&t.to_le_bytes());
            o.extend_from_slice(&(off as u64).to_le_bytes());
            off += data.len().div_ceil(ALIGN) * ALIGN;
        }
        o.resize(o.len().div_ceil(ALIGN) * ALIGN, 0);
        for (_, _, _, data) in &self.tensors {
            o.extend_from_slice(data);
            o.resize(o.len().div_ceil(ALIGN) * ALIGN, 0);
        }
        o
    }
}
