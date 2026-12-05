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
        for _ in 0..nkv {
            let k = r.str()?;
            let t = r.u32()?;
            let v = r.value(t)?;
            kv.push((k, v));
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
        Ok(Gguf { version, kv, tensors, data_start })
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
