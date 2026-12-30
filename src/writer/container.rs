//! AC1015 sections and handle map (ODA 5.4.1 §§3,9,23). All bit positions
//! below refer to this pinned, empty template only, never to untrusted DWG.
use super::{
    bits::{patch, record, Bits},
    Records, Result,
};
use crate::{crc::crc16, r2000, Limits};

pub(super) const EMPTY: &[u8; 98_172] = include_bytes!("empty_ac1015.bin");
const HEADER_END: usize = 938;
const OBJECTS: usize = 1836;
const SECOND: usize = 98020;

fn modular(out: &mut Vec<u8>, mut value: u32, signed: bool) {
    while value >= (if signed { 64 } else { 128 }) {
        out.push((value as u8) | 128);
        value >>= 7;
    }
    out.push(value as u8);
}

fn page(out: &mut Vec<u8>, page: &mut Vec<u8>) {
    let len = page.len() as u16;
    page[..2].copy_from_slice(&len.to_be_bytes());
    out.extend(&*page);
    out.extend(crc16(page, 0xc0c1).to_be_bytes());
    page.truncate(2);
}

fn directory(out: &mut [u8], index: usize, at: usize, size: usize) {
    let pos = 0x19 + 9 * index + 1;
    out[pos..pos + 4].copy_from_slice(&(at as u32).to_le_bytes());
    out[pos + 4..pos + 8].copy_from_slice(&(size as u32).to_le_bytes());
}

pub(super) fn encode(
    mut records: Records,
    ext: [f64; 6],
    view: [f64; 4],
    entries: &[(&str, u32)],
) -> Result<Vec<u8>> {
    let limits = Limits::default();
    let header = r2000::header(EMPTY).map_err(|e| e.to_string())?;
    let objects =
        r2000::object_map(EMPTY, &header.sections[2], &limits).map_err(|e| e.to_string())?;
    for object in objects {
        let h = object.handle as u32;
        let pos = object.offset;
        let n = u16::from_le_bytes([EMPTY[pos], EMPTY[pos + 1]]) as usize;
        let body = &EMPTY[pos + 2..pos + 2 + n];
        match h {
            10 if !entries.is_empty() => {
                // Append user entries to the named object dictionary. Its 18
                // existing names and 18 owner references remain unchanged.
                let mut b = Bits::object(42, 10);
                b.bl(18 + entries.len());
                b.bs(1);
                b.byte(0);
                b.copy(body, 90, 2798);
                for &(key, _) in entries {
                    b.tv(key)?;
                }
                b.refs();
                b.copy(body, 2798, 3110);
                for &(_, id) in entries {
                    b.handle(2, id);
                }
                records.insert(h, b.record()?);
            }
            47 => {
                let mut v = body.to_vec();
                // VIEWSIZE, view width (BD) and VIEWCTR (2RD).
                for (pos, val) in [192, 258, 322, 386].into_iter().zip(view) {
                    patch(&mut v, pos, &val.to_le_bytes());
                }
                records.insert(h, record(&v)?);
            }
            _ => {
                records
                    .entry(h)
                    .or_insert_with(|| EMPTY[pos..pos + 4 + n].to_vec());
            }
        }
    }
    let handseed = records.keys().next_back().copied().unwrap() + 1;
    // The template uses a two-byte HANDSEED. Allow up to four bytes and
    // adjust section sizes/addresses in both headers if it grows.
    let extra = 2 - (handseed.leading_zeros() / 8) as usize;
    let mut out = EMPTY[..366].to_vec();
    let data = &EMPTY[366..920];
    let mut b = Bits::default();
    b.copy(data, 0, 940);
    b.handle(0, handseed);
    b.copy(data, 964, data.len() * 8);
    for (i, val) in ext.into_iter().enumerate() {
        patch(&mut b.bytes, 1794 + 66 * i + 8 * extra, &val.to_le_bytes());
    }
    patch(&mut out, 176 * 8, &handseed.to_le_bytes());
    patch(&mut out, 362 * 8, &(b.bytes.len() as u32).to_le_bytes());
    out.extend(b.bytes);
    out.extend(crc16(&out[362..], 0xc0c1).to_le_bytes());
    out.extend(&EMPTY[922..OBJECTS]);
    directory(&mut out, 0, 346, 592 + extra);
    directory(&mut out, 1, HEADER_END + extra, 894);

    // Sorted records make both deltas positive. A fresh page starts at (0,0).
    let mut map = vec![];
    let mut buf = vec![0; 2];
    let (mut last, mut offset) = (0, 0);
    for (h, record) in records {
        if buf.len() > 2022 {
            page(&mut map, &mut buf);
            (last, offset) = (0, 0);
        }
        modular(&mut buf, h - last, false);
        modular(&mut buf, (out.len() - offset) as u32, true);
        (last, offset) = (h, out.len());
        out.extend(record);
    }
    page(&mut map, &mut buf);
    page(&mut map, &mut buf); // Empty page terminates the map.
    let address = out.len();
    directory(&mut out, 2, address, map.len());
    out.extend(&map);
    let second = out.len();
    let mut s = EMPTY[SECOND..SECOND + 122].to_vec();
    for (bit, value) in [
        (128, 116 + extra),
        (162, second),
        (386, 592 + extra),
        (428, HEADER_END + extra),
        (504, address),
        (538, map.len()),
    ] {
        patch(&mut s, bit, &(value as u32).to_le_bytes());
    }
    s.splice(
        79..83,
        [(2 + extra) as u8, 0]
            .into_iter()
            .chain(handseed.to_be_bytes().into_iter().skip(2 - extra)),
    );
    out.extend(&s);
    out.extend(crc16(&s[16..], 0xc0c1).to_le_bytes());
    out.extend(&EMPTY[SECOND + 124..]);
    let end = out.len() - 4;
    directory(&mut out, 4, end, 4);
    let crc = crc16(&out[..79], 0) ^ 0x8461;
    out[79..81].copy_from_slice(&crc.to_le_bytes());
    if out.len() > limits.max_file_bytes {
        return Err("DWG exceeds 64 MiB".into());
    }
    Ok(out)
}
