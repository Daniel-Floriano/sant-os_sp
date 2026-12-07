//! Just enough of the ZIP format to read an EPUB: the central directory, stored and deflated entries.

pub struct Entry {
    pub name: String,
    method: u16,
    csize: usize,
    usize_: usize,
    offset: usize,
}

pub struct Zip {
    data: Vec<u8>,
    pub entries: Vec<Entry>,
}

fn u16le(b: &[u8], i: usize) -> Option<usize> {
    Some(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?) as usize)
}
fn u32le(b: &[u8], i: usize) -> Option<usize> {
    Some(u32::from_le_bytes(b.get(i..i + 4)?.try_into().ok()?) as usize)
}

impl Zip {
    pub fn open(data: Vec<u8>) -> Option<Zip> {
        let min = data.len().saturating_sub(65557);
        let eocd = (min..data.len().saturating_sub(21)).rev().find(|&i| data[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])?;
        let count = u16le(&data, eocd + 10)?;
        let mut p = u32le(&data, eocd + 16)?;
        let mut entries = Vec::with_capacity(count);
        for _ in 0..count {
            if u32le(&data, p)? != 0x02014b50 { break; }
            let method = u16le(&data, p + 10)? as u16;
            let csize = u32le(&data, p + 20)?;
            let usize_ = u32le(&data, p + 24)?;
            let nlen = u16le(&data, p + 28)?;
            let elen = u16le(&data, p + 30)?;
            let clen = u16le(&data, p + 32)?;
            let offset = u32le(&data, p + 42)?;
            let name = String::from_utf8_lossy(data.get(p + 46..p + 46 + nlen)?).into_owned();
            entries.push(Entry { name, method, csize, usize_, offset });
            p += 46 + nlen + elen + clen;
        }
        Some(Zip { data, entries })
    }

    pub fn read(&self, name: &str) -> Option<Vec<u8>> {
        let e = self.entries.iter().find(|e| e.name == name)
            .or_else(|| self.entries.iter().find(|e| e.name.eq_ignore_ascii_case(name)))?;
        let d = &self.data;
        if u32le(d, e.offset)? != 0x04034b50 { return None; }
        let start = e.offset + 30 + u16le(d, e.offset + 26)? + u16le(d, e.offset + 28)?;
        let raw = d.get(start..start + e.csize)?;
        match e.method {
            0 => Some(raw.to_vec()),
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(raw, e.usize_.max(1) * 2 + 1024).ok(),
            _ => None,
        }
    }

    pub fn read_str(&self, name: &str) -> Option<String> {
        self.read(name).map(|b| String::from_utf8_lossy(&b).into_owned())
    }
}
