use std::{
    collections::HashMap,
    fs::File,
    io::{self, BufReader, Read},
};

pub struct Tensor {
    pub name: String,
    pub dims: Vec<u64>,
    pub offset: u64,
    pub size: u64,
}

pub struct Gguf {
    pub meta: HashMap<String, Meta>,
    pub tensors: Vec<Tensor>,
}

#[derive(Clone)]
pub enum Meta {
    Int(i64),
    Str(String),
    Other,
}

impl Gguf {
    pub fn int(&self, key: &str) -> Option<i64> {
        match self.meta.get(key) {
            Some(Meta::Int(v)) => Some(*v),
            _ => None,
        }
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.meta.get(key) {
            Some(Meta::Str(s)) => Some(s),
            _ => None,
        }
    }

    pub fn arch_int(&self, key: &str) -> Option<i64> {
        self.int(&format!("{}.{key}", self.str("general.architecture")?))
    }
}

struct Reader<R> {
    r: R,
    pos: u64,
}

impl<R: Read> Reader<R> {
    fn bytes(&mut self, n: usize) -> io::Result<Vec<u8>> {
        let mut b = vec![0; n];
        self.r.read_exact(&mut b)?;
        self.pos += n as u64;
        Ok(b)
    }

    fn u32(&mut self) -> io::Result<u32> {
        Ok(u32::from_le_bytes(self.bytes(4)?.try_into().unwrap()))
    }

    fn u64(&mut self) -> io::Result<u64> {
        Ok(u64::from_le_bytes(self.bytes(8)?.try_into().unwrap()))
    }

    fn string(&mut self) -> io::Result<String> {
        let n = self.u64()?;
        if n > 1 << 24 {
            return Err(io::Error::other("string too long"));
        }
        Ok(String::from_utf8_lossy(&self.bytes(n as usize)?).into_owned())
    }

    fn value(&mut self, ty: u32) -> io::Result<Meta> {
        let b = |r: &mut Self, n| r.bytes(n);
        Ok(match ty {
            0 => Meta::Int(b(self, 1)?[0] as i64),
            1 => Meta::Int(b(self, 1)?[0] as i8 as i64),
            2 => Meta::Int(u16::from_le_bytes(b(self, 2)?.try_into().unwrap()) as i64),
            3 => Meta::Int(i16::from_le_bytes(b(self, 2)?.try_into().unwrap()) as i64),
            4 => Meta::Int(self.u32()? as i64),
            5 => Meta::Int(self.u32()? as i32 as i64),
            6 => {
                b(self, 4)?;
                Meta::Other
            }
            7 => Meta::Int(b(self, 1)?[0] as i64),
            8 => Meta::Str(self.string()?),
            9 => {
                let inner = self.u32()?;
                let n = self.u64()?;
                for _ in 0..n {
                    self.value(inner)?;
                }
                Meta::Other
            }
            10 => Meta::Int(self.u64()? as i64),
            11 => Meta::Int(self.u64()? as i64),
            12 => {
                b(self, 8)?;
                Meta::Other
            }
            _ => return Err(io::Error::other("unknown gguf value type")),
        })
    }
}

fn read_file(path: &str) -> io::Result<Gguf> {
    let file = File::open(path)?;
    let len = file.metadata()?.len();
    let mut r = Reader { r: BufReader::new(file), pos: 0 };
    if r.bytes(4)? != b"GGUF" {
        return Err(io::Error::other("not a gguf file"));
    }
    r.u32()?;
    let n_tensors = r.u64()?;
    let n_meta = r.u64()?;
    let mut meta = HashMap::new();
    for _ in 0..n_meta {
        let key = r.string()?;
        let ty = r.u32()?;
        meta.insert(key, r.value(ty)?);
    }
    let mut tensors = Vec::new();
    for _ in 0..n_tensors {
        let name = r.string()?;
        let n_dims = r.u32()?;
        let dims = (0..n_dims).map(|_| r.u64()).collect::<io::Result<Vec<_>>>()?;
        r.u32()?;
        let offset = r.u64()?;
        tensors.push(Tensor { name, dims, offset, size: 0 });
    }
    let align = match meta.get("general.alignment") {
        Some(Meta::Int(a)) if *a > 0 => *a as u64,
        _ => 32,
    };
    let data = r.pos.div_ceil(align) * align;
    let mut order: Vec<usize> = (0..tensors.len()).collect();
    order.sort_by_key(|&i| tensors[i].offset);
    for w in 0..order.len() {
        let end = match order.get(w + 1) {
            Some(&next) => tensors[next].offset,
            None => len.saturating_sub(data),
        };
        let t = &mut tensors[order[w]];
        t.size = end.saturating_sub(t.offset);
    }
    Ok(Gguf { meta, tensors })
}

fn active(g: &Gguf, measure: impl Fn(&Tensor) -> u64, routed: bool) -> u64 {
    let used = g.arch_int("expert_used_count").unwrap_or(0) as u64;
    let count = g.arch_int("expert_count").unwrap_or(0) as u64;
    let blocks = g.arch_int("block_count").unwrap_or(0);
    let nextn = g.arch_int("nextn_predict_layers").unwrap_or(0);
    let tied = !g.tensors.iter().any(|t| t.name == "output.weight");
    g.tensors
        .iter()
        .filter(|t| {
            let block = t.name.strip_prefix("blk.").and_then(|s| s.split('.').next()?.parse::<i64>().ok());
            !block.is_some_and(|b| b >= blocks - nextn) && !t.name.contains("nextn")
        })
        .map(|t| {
            if t.name == "token_embd.weight" && !tied || t.name.ends_with("_token_embd.weight") {
                measure(t) / t.dims.last().copied().unwrap_or(1).max(1)
            } else if routed && t.name.contains("_exps") && count > 0 {
                measure(t) * used / count
            } else {
                measure(t)
            }
        })
        .sum()
}

pub fn active_bytes(g: &Gguf) -> u64 {
    active(g, |t| t.size, true)
}

pub fn active_params(g: &Gguf) -> u64 {
    active(g, |t| t.dims.iter().product(), true)
}

pub fn batch_bytes(g: &Gguf) -> u64 {
    active(g, |t| t.size, false)
}

pub fn read(path: &str) -> io::Result<Gguf> {
    let mut g = read_file(path)?;
    let parts = g.int("split.count").unwrap_or(1);
    for k in 2..=parts {
        let other = path.replacen("-00001-of-", &format!("-{k:05}-of-"), 1);
        if other == path {
            break;
        }
        g.tensors.extend(read_file(&other)?.tensors);
    }
    Ok(g)
}
