//! Only ACAD/DSTYLE is interpreted. Other application payloads remain opaque.
//! The application table may follow the dimension, so resolve handles after the pass.
use crate::{
    bits::BitReader,
    common::resolved,
    styles::{Metadata, Value},
    ErrorKind, Limits, Result, Version,
};
use std::collections::BTreeMap;
pub type Variables = BTreeMap<u16, Value>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Extension {
    pub applications: Vec<u64>,
    // None means unsupported or ambiguous. Never substitute a base factor then.
    candidates: BTreeMap<u64, Option<Variables>>,
}

fn string(r: &mut BitReader<'_>, modern: bool, cp: u16) -> Result<String> {
    if modern {
        let n = usize::from(r.u16_le()?);
        if n > r.remaining() / 16 {
            return Err(r.error(ErrorKind::UnexpectedEof, "DSTYLE Unicode field"));
        }
        let units = (0..n).map(|_| r.u16_le()).collect::<Result<Vec<_>>>()?;
        String::from_utf16(&units)
            .map_err(|_| r.error(ErrorKind::InvalidEncoding, "DSTYLE Unicode"))
    } else {
        let n = r.byte()?;
        r.u16_le()?; // legacy DXF code page, stored separately from drawing index
        let bytes = (0..n).map(|_| r.byte()).collect::<Result<Vec<_>>>()?;
        crate::CadText {
            code_page: cp,
            bytes,
        }
        .to_utf8()
    }
}
fn parse(mut r: BitReader<'_>, modern: bool, cp: u16) -> Result<Variables> {
    let mut vars = Variables::new();
    if r.byte()? != 0
        || string(&mut r, modern, cp)?.trim_end_matches('\0') != "DSTYLE"
        || r.byte()? != 2
        || r.byte()? != 0
    {
        return Err(r.error(
            ErrorKind::UnsupportedFeature,
            "extended data outside DSTYLE",
        ));
    }
    loop {
        match r.byte()? {
            2 if r.byte()? == 1 && r.remaining() == 0 => return Ok(vars),
            70 => {}
            _ => return Err(r.error(ErrorKind::UnsupportedFeature, "DSTYLE variable")),
        }
        let code = r.u16_le()?;
        let value = match r.byte()? {
            0 => Value::Text(string(&mut r, modern, cp)?),
            5 => Value::Handle(r.bits(64)?),
            40..=42 => Value::Real(r.raw_double()?),
            70 => Value::Short(r.u16_le()? as i16),
            71 => Value::Long(r.u32_le()? as i32),
            _ => return Err(r.error(ErrorKind::UnsupportedFeature, "DSTYLE value")),
        };
        if vars.insert(code, value).is_some() {
            return Err(r.error(ErrorKind::InvalidStructure, "duplicate override"));
        }
    }
}

pub(crate) fn read(
    e: Option<BitReader<'_>>,
    v: Version,
    cp: u16,
    h: u64,
    used: &mut usize,
    limits: &Limits,
) -> Result<Extension> {
    let mut x = Extension::default();
    let Some(mut r) = e else { return Ok(x) };
    loop {
        let n = usize::from(r.bit_short()?);
        if n == 0 {
            break;
        }
        let app = resolved(&mut r, h)?;
        if x.applications.len() >= limits.max_objects {
            return Err(r.error(ErrorKind::LimitExceeded, "dimension applications"));
        }
        x.applications.push(app);
        let mut payload = r.clone();
        r.skip_bytes(n)?;
        payload.restrict(r.position())?;
        let vars = parse(payload, v != Version::R2000, cp).ok();
        if let Some(map) = &vars {
            for val in map.values() {
                if let Value::Text(s) = val {
                    crate::charge_text(used, s.len(), limits, r.offset())?;
                }
            }
        }
        x.candidates
            .entry(app)
            .and_modify(|a| *a = None)
            .or_insert(vars);
    }
    Ok(x)
}

impl Extension {
    /// Empty map for no overrides, None if ACAD XData could not be resolved completely.
    pub fn acad<'a>(&'a self, meta: &Metadata) -> Option<&'a Variables> {
        static EMPTY: Variables = Variables::new();
        let mut found = None;
        for (&h, vars) in &self.candidates {
            if meta.applications.get(&h)?.eq_ignore_ascii_case("ACAD") {
                if found.is_some() {
                    return None;
                }
                found = Some(vars.as_ref()?);
            }
        }
        Some(found.unwrap_or(&EMPTY))
    }
}
impl crate::dimensions::Dimension {
    /// Effective raw style variable. DIMLFAC only applies to linear measurements.
    /// No automatic conversion, no interpretation of paper space or negative factors.
    pub fn variable<'a>(&'a self, meta: &'a Metadata, code: u16) -> Option<&'a Value> {
        self.extension
            .acad(meta)?
            .get(&code)
            .or_else(|| meta.styles.get(&self.style_handle)?.variables.get(&code))
    }
    pub fn dimlfac(&self, meta: &Metadata) -> Option<f64> {
        match self.variable(meta, 144) {
            Some(Value::Real(v)) => Some(*v),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn payload() -> Vec<u8> {
        let mut b = vec![0, 6, 0];
        for u in "DSTYLE".encode_utf16() {
            b.extend(u.to_le_bytes());
        }
        b.extend([2, 0, 70, 144, 0, 40]);
        b.extend(2.5_f64.to_le_bytes());
        b.extend([2, 1]);
        b
    }
    #[test]
    fn override_is_scoped_to_acad_and_truncated_data_is_not_applied() {
        let b = payload();
        let vars = parse(BitReader::new(&b).unwrap(), true, 65001).unwrap();
        assert_eq!(vars[&144], Value::Real(2.5));
        for n in 0..b.len() {
            assert!(parse(BitReader::new(&b[..n]).unwrap(), true, 65001).is_err());
        }
        let mut ext = Extension::default();
        ext.candidates.insert(10, Some(vars));
        let mut m = Metadata::default();
        assert!(ext.acad(&m).is_none());
        m.applications.insert(10, "REVIT".into());
        assert!(ext.acad(&m).unwrap().is_empty());
        m.applications.insert(10, "ACAD".into());
        assert_eq!(ext.acad(&m).unwrap()[&144], Value::Real(2.5));
        ext.candidates.insert(10, None);
        assert!(ext.acad(&m).is_none());
    }
}
