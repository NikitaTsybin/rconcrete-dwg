//! AcDb:Classes, ODA 5.4.1 §§5.8, 10. Type numbers are local to this file.
use crate::{
    bits::BitReader, crc::crc16, object_streams, r2000::slice, Error, ErrorKind, Limits, Result,
    Version,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Class {
    pub number: u16,
    pub proxy_flags: u16,
    pub application: String,
    pub cpp_name: String,
    pub dxf_name: String,
    pub was_zombie: bool,
    pub is_entity: bool,
    pub declared_instances: Option<u32>,
    pub file_version: Option<(u16, u16)>,
}

const START: [u8; 16] = [
    0x8d, 0xa1, 0xc4, 0xb8, 0xc4, 0xa9, 0xf8, 0xc5, 0xc0, 0xdc, 0xf4, 0x5f, 0xe7, 0xcf, 0xb6, 0x8a,
];

pub(crate) fn read(
    bytes: &[u8],
    version: Version,
    maintenance: u8,
    cp: u16,
    limits: &Limits,
    used: &mut usize,
) -> Result<BTreeMap<u16, Class>> {
    if slice(bytes, 0, 16)? != START {
        return Err(Error::new(
            ErrorKind::InvalidStructure,
            0,
            "class section sentinel",
        ));
    }
    let modern = version != Version::R2000;
    let mut prefix = BitReader::new(bytes)?;
    prefix.skip_bytes(16)?;
    let size = prefix.u32_le()? as usize;
    if (version == Version::R2018
        || (matches!(version, Version::R2010 | Version::R2013) && maintenance > 3))
        && prefix.u32_le()? != 0
    {
        return Err(prefix.error(ErrorKind::LimitExceeded, "class section high size"));
    }
    let at = prefix.position() / 8;
    let data = slice(bytes, at, size)?;
    let crc_at = at + size;
    if slice(bytes, crc_at, 2)? != crc16(&bytes[16..crc_at], 0xc0c1).to_le_bytes() {
        return Err(Error::new(
            ErrorKind::InvalidChecksum,
            crc_at,
            "class section CRC",
        ));
    }
    if slice(bytes, crc_at + 2, 16)? != START.map(|x| !x) {
        return Err(Error::new(
            ErrorKind::InvalidStructure,
            crc_at + 2,
            "class end sentinel",
        ));
    }
    let mut r = BitReader::with_origin(data, at)?;
    let mut out = BTreeMap::new();
    if size == 0 {
        return Ok(out);
    }
    let mut strings = None;
    let mut expected = None;
    if modern {
        let end = r.u32_le()? as usize;
        if end > data.len() * 8 || data.len() * 8 - end > 7 {
            return Err(r.error(ErrorKind::InvalidStructure, "class end bit"));
        }
        let (stop, s) = object_streams::split(&r, end)?;
        r.restrict(stop)?;
        strings = Some(s);
        let max = r.bit_short()?;
        if max < 499 || r.u16_le()? != 0 || !r.bit()? {
            return Err(r.error(ErrorKind::InvalidStructure, "class table prefix"));
        }
        expected = Some(usize::from(max - 499));
    }
    while r.remaining() > if modern { 0 } else { 7 } {
        if out.len() >= limits.max_objects {
            return Err(r.error(ErrorKind::LimitExceeded, "class definitions"));
        }
        let number = r.bit_short()?;
        if number < 500 || out.contains_key(&number) {
            return Err(r.error(ErrorKind::InvalidStructure, "class number"));
        }
        let proxy_flags = r.bit_short()?;
        let mut read_name = || {
            let text = match strings.as_mut() {
                Some(s) => object_streams::unicode(s)?,
                None => crate::text::read(&mut r, cp)?.to_utf8()?,
            };
            crate::charge_text(used, text.len(), limits, r.offset())?;
            Ok::<_, Error>(text)
        };
        let application = read_name()?;
        let cpp_name = read_name()?;
        let dxf_name = read_name()?;
        let was_zombie = r.bit()?;
        let is_entity = match r.bit_short()? {
            0x1f2 => true,
            0x1f3 => false,
            _ => return Err(r.error(ErrorKind::InvalidStructure, "class item id")),
        };
        let (declared_instances, file_version) = if modern {
            let count = r.bit_long()?;
            let v = r.bit_short()?;
            let m = r.bit_short()?;
            r.bit_long()?;
            r.bit_long()?;
            (Some(count), Some((v, m)))
        } else {
            (None, None)
        };
        out.insert(
            number,
            Class {
                number,
                proxy_flags,
                application,
                cpp_name,
                dxf_name,
                was_zombie,
                is_entity,
                declared_instances,
                file_version,
            },
        );
    }
    if expected.is_some_and(|n| out.len() != n) || strings.is_some_and(|s| s.remaining() != 0) {
        return Err(r.error(ErrorKind::InvalidStructure, "class count or trailing names"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn empty_table_crc_and_invalid_lengths() {
        let mut buf = START.to_vec();
        buf.extend([0; 4]);
        buf.extend(crc16(&buf[16..], 0xc0c1).to_le_bytes());
        buf.extend(START.map(|x| !x));
        let decode = |slice: &[u8]| read(slice, Version::R2000, 0, 30, &Limits::default(), &mut 0);
        assert!(decode(&buf).unwrap().is_empty());
        for n in 0..buf.len() {
            assert!(decode(&buf[..n]).is_err());
        }
        buf[20] ^= 1;
        assert_eq!(decode(&buf).unwrap_err().kind, ErrorKind::InvalidChecksum);
        buf[16] = 255;
        assert!(decode(&buf).is_err());
    }
}
