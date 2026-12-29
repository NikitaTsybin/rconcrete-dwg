//! AC1015 bit fields, record framing and CRCs. ODA 5.4.1 §§2,20.
use super::Result;
use crate::crc::crc16;

#[derive(Default)]
pub(super) struct Bits {
    pub bytes: Vec<u8>,
    pub len: usize,
}

impl Bits {
    pub fn put(&mut self, value: u8, width: usize) {
        let shift = self.len % 8;
        if shift == 0 {
            self.bytes.push(0);
        }
        let at = self.len / 8;
        let v = (value as u16) << (16 - width - shift);
        self.bytes[at] |= (v >> 8) as u8;
        if width + shift > 8 {
            self.bytes.push(v as u8);
        }
        self.len += width;
    }
    pub fn byte(&mut self, value: u8) {
        self.put(value, 8);
    }
    pub fn raw(&mut self, bytes: &[u8]) {
        if self.len.is_multiple_of(8) {
            self.bytes.extend(bytes);
            self.len += bytes.len() * 8;
        } else {
            for &b in bytes {
                self.byte(b);
            }
        }
    }
    pub fn copy(&mut self, bytes: &[u8], start: usize, end: usize) {
        for bit in start..end {
            self.put((bytes[bit / 8] >> (7 - bit % 8)) & 1, 1);
        }
    }
    pub fn bs(&mut self, v: u16) {
        match v {
            0 => self.put(2, 2),
            1..=255 => {
                self.put(1, 2);
                self.byte(v as u8);
            }
            256 => self.put(3, 2),
            _ => {
                self.put(0, 2);
                self.raw(&v.to_le_bytes());
            }
        }
    }
    pub fn bl(&mut self, v: usize) {
        match v {
            0 => self.put(2, 2),
            1..=255 => {
                self.put(1, 2);
                self.byte(v as u8);
            }
            _ => {
                self.put(0, 2);
                self.raw(&(v as u32).to_le_bytes());
            }
        }
    }
    pub fn bd(&mut self, v: f64) {
        if v == 0. {
            self.put(2, 2);
        } else if v == 1. {
            self.put(1, 2);
        } else {
            self.put(0, 2);
            self.raw(&v.to_le_bytes());
        }
    }
    pub fn point(&mut self, xyz: [f64; 3]) {
        for v in xyz {
            self.bd(v);
        }
    }
    pub fn handle(&mut self, code: u8, v: u32) {
        let skip = (v.leading_zeros() / 8) as usize;
        self.byte(code * 16 + (4 - skip) as u8);
        self.raw(&v.to_be_bytes()[skip..]);
    }
    pub fn tv(&mut self, s: &str) -> Result<()> {
        let v = super::cp1251(s)?;
        self.bs((v.len() + 1) as u16);
        self.raw(&v);
        self.byte(0);
        Ok(())
    }
    pub fn name(&mut self, name: &str) {
        self.bs((name.len() + 1) as u16);
        self.raw(name.as_bytes());
        self.byte(0);
    }
    pub fn begin(kind: u16, handle: u32) -> Self {
        let mut b = Self::default();
        b.bs(kind);
        b.raw(&[0; 4]); // data stream length, patched when handle data begins
        b.handle(0, handle);
        b
    }
    pub fn object(kind: u16, handle: u32) -> Self {
        let mut b = Self::begin(kind, handle);
        b.bs(0); // EED terminator
        b.bl(0); // persistent reactor count
        b
    }
    pub fn refs(&mut self) {
        patch(&mut self.bytes, 10, &(self.len as u32).to_le_bytes());
    }
    pub fn owner(&mut self, owner: u32) {
        self.refs();
        self.handle(4, owner);
        self.handle(3, 0);
    }
    pub fn record(mut self) -> Result<Vec<u8>> {
        while !self.len.is_multiple_of(8) {
            self.put(1, 1);
        }
        record(&self.bytes)
    }
}

pub(super) fn patch(bytes: &mut [u8], at: usize, data: &[u8]) {
    for (i, &v) in data.iter().enumerate() {
        let index = at / 8 + i;
        let shift = at % 8;
        if shift == 0 {
            bytes[index] = v;
        } else {
            let mask = 255u8 >> shift;
            bytes[index] = (bytes[index] & !mask) | (v >> shift);
            bytes[index + 1] = (bytes[index + 1] & mask) | (v << (8 - shift));
        }
    }
}

pub(super) fn record(body: &[u8]) -> Result<Vec<u8>> {
    let n = body.len();
    if n > crate::Limits::default().max_object_bytes {
        return Err("AC1015 object exceeds 16 MiB".into());
    }
    let mut out = Vec::with_capacity(n + 6);
    if n >= 32768 {
        out.extend(((n as u16) | 0x8000).to_le_bytes());
        out.extend(((n >> 15) as u16).to_le_bytes());
    } else {
        out.extend((n as u16).to_le_bytes());
    }
    out.extend(body);
    out.extend(crc16(&out, 0xc0c1).to_le_bytes());
    Ok(out)
}
