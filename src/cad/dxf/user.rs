use super::{handle, integer, limit, number, Rec};
use crate::{metadata::*, Limits, Result};

fn tags(mut fields: &[(u16, &str)], x: bool) -> Result<Vec<Tag>> {
    let mut tags = vec![];
    while let Some((&(c, s), rest)) = fields.split_first() {
        fields = rest;
        let value = match kind(c, x)? {
            Kind::Text => Value::Text(s.into()),
            Kind::Binary => {
                let b = s.trim();
                if !b.is_ascii() || b.len() > 254 || !b.len().is_multiple_of(2) {
                    return Err(bad("binary tag length"));
                }
                Value::Binary(
                    (0..b.len())
                        .step_by(2)
                        .map(|i| {
                            u8::from_str_radix(&b[i..i + 2], 16).map_err(|_| bad("binary tag"))
                        })
                        .collect::<Result<_>>()?,
                )
            }
            Kind::I16 => Value::I16(integer(s)?),
            Kind::I32 => Value::I32(integer(s)?),
            Kind::I64 => Value::I64(integer(s)?),
            Kind::Bool => Value::Bool(integer::<u8>(s)? != 0),
            Kind::Real => Value::Real(number(s)?),
            Kind::Point => {
                let [(y, b), (z, d), other @ ..] = fields else {
                    return Err(bad("incomplete metadata point"));
                };
                if *y != c + 10 || *z != c + 20 {
                    return Err(bad("metadata coordinates"));
                }
                fields = other;
                Value::Point([number(s)?, number(b)?, number(d)?])
            }
            Kind::Handle => Value::Handle(handle(s)?),
            Kind::Ref => Value::Ref(handle(s)?),
        };
        tags.push(Tag(c, value))
    }
    validate(&tags, x)?;
    Ok(tags)
}
pub(super) fn owner(r: &Rec<'_>) -> Result<u64> {
    let mut in_group = false;
    for &(c, s) in &r.tags {
        if c == 102 {
            in_group = s != "}";
        }
        if !in_group && c == 330 {
            return handle(s);
        }
        if c == 100 && s.eq_ignore_ascii_case("AcDbXrecord") {
            break;
        }
    }
    Ok(0)
}
pub(super) fn read(m: &mut Metadata, section: &str, r: &Rec<'_>, limits: &Limits) -> Result<()> {
    // XDATA is a suffix on both entities and non-graphical objects.
    let index = r
        .tags
        .iter()
        .position(|t| t.0 == 1001)
        .unwrap_or(r.tags.len());
    // An explicit ACAD_XDICTIONARY link must agree with the reverse
    // owner handle. Do not interpret group 102 inside an XRECORD payload.
    let header_end = r.tags[..index]
        .iter()
        .position(|t| t.0 == 100)
        .unwrap_or(index);
    for (pos, &(code, s)) in r.tags[..header_end].iter().enumerate() {
        if code == 102 && s.eq_ignore_ascii_case("{ACAD_XDICTIONARY") {
            let [(360, target), (102, "}"), ..] = &r.tags[pos + 1..header_end] else {
                return Err(bad("malformed extension dictionary link"));
            };
            let owner = handle(r.req(if r.kind == "DIMSTYLE" { 105 } else { 5 })?)?;
            if m.extensions.insert(owner, handle(target)?).is_some() {
                return Err(bad("duplicate extension dictionary link"));
            }
        }
    }
    if section == "TABLES" && r.kind == "APPID" {
        let id = handle(r.req(5)?)?;
        if m.applications.insert(id, r.req(2)?.into()).is_some() {
            return Err(bad("duplicate APPID handle"));
        }
    }
    if section == "OBJECTS" && matches!(r.kind, "DICTIONARY" | "XRECORD") {
        let h = handle(r.req(5)?)?;
        if m.dictionaries.contains_key(&h) || m.records.contains_key(&h) {
            return Err(bad("duplicate metadata handle"));
        }
        let owner = owner(r)?;
        if r.kind == "DICTIONARY" {
            let cloning = r.int(281, 1u16)?;
            let mut entries = vec![];
            let mut key = None;
            for &(c, s) in &r.tags[..index] {
                match c {
                    3 => {
                        if key.replace(s).is_some() {
                            return Err(bad("missing dictionary target"));
                        }
                    }
                    350 | 360 if key.is_some() => {
                        entries.push((key.take().unwrap_or_default().into(), handle(s)?))
                    }
                    _ => {}
                }
            }
            if key.is_some() {
                return Err(bad("incomplete dictionary entry"));
            }
            if m.dictionaries
                .insert(
                    h,
                    Dictionary {
                        owner,
                        hard: r.int(280, 0u16)? != 0,
                        cloning,
                        entries,
                    },
                )
                .is_some()
            {
                return Err(bad("duplicate dictionary"));
            }
        } else {
            let start = r
                .tags
                .iter()
                .position(|&(c, s)| c == 100 && s.eq_ignore_ascii_case("AcDbXrecord"))
                .map(|i| i + 1)
                .unwrap_or_else(|| {
                    r.tags
                        .iter()
                        .position(|&(c, _)| c == 330)
                        .map_or(0, |i| i + 1)
                });
            let tail = r
                .tags
                .get(start..index)
                .ok_or_else(|| bad("invalid XRECORD header"))?;
            let (cloning, tail) = match tail.split_first() {
                Some((&(280, s), rest)) => (integer(s)?, rest),
                _ => (1u16, tail),
            };
            match tags(tail, false) {
                Ok(tags) => {
                    if m.records
                        .insert(
                            h,
                            XRecord {
                                owner,
                                cloning,
                                tags,
                            },
                        )
                        .is_some()
                    {
                        return Err(bad("duplicate XRECORD"));
                    }
                }
                Err(e) => m.diagnostics.push(format!("XRECORD {h:X}: {e}")),
            }
        }
    }
    if !matches!(section, "ENTITIES" | "BLOCKS" | "TABLES" | "OBJECTS") || index == r.tags.len() {
        return Ok(());
    }
    let code = if section == "TABLES" && r.kind == "DIMSTYLE" {
        105
    } else {
        5
    };
    let h = handle(
        r.get(code)
            .ok_or_else(|| bad("XDATA without source handle"))?,
    )?;
    let mut rest = &r.tags[index..];
    if rest.iter().map(|(_, s)| s.len() + 2).sum::<usize>() > limits.max_extended_data_bytes {
        return Err(limit("XDATA size"));
    }
    while let Some((&(_, app), tail)) = rest.split_first() {
        let n = tail.iter().position(|t| t.0 == 1001).unwrap_or(tail.len());
        match tags(&tail[..n], true) {
            Ok(tags) => m.xdata.entry(h).or_default().push(XData {
                app: app.into(),
                tags,
            }),
            Err(e) => m.diagnostics.push(format!("XDATA {h:X} {app}: {e}")),
        }
        rest = &tail[n..]
    }
    Ok(())
}
