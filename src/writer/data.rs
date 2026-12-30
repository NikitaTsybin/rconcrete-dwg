use super::{ascii::Out, cp1251, Bits, Plan, Records, Result};
use crate::metadata::{Tag, Value};
fn layer<'a>(p: &Plan<'a>, name: &str) -> Result<(&'a str, u32)> {
    p.layers
        .get_key_value(name)
        .or_else(|| {
            p.layers
                .iter()
                .find(|(k, _)| crate::metadata::same_name(k, name))
        })
        .map(|(&n, &id)| (n, id))
        .ok_or_else(|| format!("Unknown XDATA layer {name}"))
}
fn pack(tags: &[Tag], x: bool, p: &Plan<'_>) -> Result<Vec<u8>> {
    let mut v = vec![];
    for Tag(c, item) in tags {
        if x {
            v.push((c - 1000) as u8)
        } else {
            v.extend(c.to_le_bytes())
        }
        match item {
            Value::Text(t) if *c == 1002 => v.push(u8::from(t == "}")),
            Value::Text(t) if *c == 1003 => v.extend(u64::from(layer(p, t)?.1).to_le_bytes()),
            Value::Text(t) => {
                let a = cp1251(t)?;
                if a.len() > if x { 255 } else { u16::MAX as usize } {
                    return Err("Metadata string too long".into());
                }
                if x {
                    v.extend([a.len() as u8, 0, 29])
                } else {
                    v.extend((a.len() as u16).to_le_bytes());
                    v.push(29)
                }
                v.extend(a);
            }
            Value::Handle(h) => {
                // In R2000 an arbitrary handle is a length-prefixed hex
                // string with code page, even when it names an existing object.
                let hex = format!("{h:X}");
                v.extend((hex.len() as u16).to_le_bytes());
                v.push(29);
                v.extend(hex.as_bytes());
            }
            Value::Ref(id) => {
                let h = u64::from(p.handle(*id)?);
                v.extend(if x { h.to_be_bytes() } else { h.to_le_bytes() });
            }
            Value::Point(a) => {
                for n in a {
                    v.extend(n.to_le_bytes())
                }
            }
            Value::Binary(a) => {
                v.push(a.len() as u8);
                v.extend(a);
            }
            Value::I16(n) if (280..=289).contains(c) => {
                v.push(u8::try_from(*n).map_err(|_| "XRECORD byte out of range")?)
            }
            Value::I16(n) => v.extend(n.to_le_bytes()),
            Value::I32(n) => v.extend(n.to_le_bytes()),
            Value::I64(n) => v.extend(n.to_le_bytes()),
            Value::Real(n) => v.extend(n.to_le_bytes()),
            Value::Bool(b) => v.push(u8::from(*b)),
        }
    }
    Ok(v)
}
pub(super) fn check(p: &Plan<'_>) -> Result<()> {
    for groups in p.meta.xdata.values() {
        let mut size = 0;
        for g in groups {
            size += pack(&g.tags, true, p)?.len() + g.app.len() + 4;
            if size > 16384 {
                return Err("XDATA exceeds 16 KiB per object".into());
            }
        }
    }
    for r in p.meta.records.values() {
        if pack(&r.tags, false, p)?.len()
            > crate::Limits::default().max_object_bytes.saturating_sub(64)
        {
            return Err("XRECORD size limit".into());
        }
    }
    Ok(())
}
pub(super) fn eed(b: &mut Bits, p: &Plan<'_>, key: u64) -> Result<()> {
    for g in p.meta.xdata.get(&key).into_iter().flatten() {
        let app = p
            .apps
            .iter()
            .find(|(_, s)| *s == g.app)
            .ok_or("No APPID")?
            .0;
        let v = pack(&g.tags, true, p)?;
        b.bs(v.len() as u16);
        b.handle(5, app);
        b.raw(&v);
    }
    Ok(())
}
pub(super) fn objects(p: &Plan<'_>, out: &mut Records) -> Result<()> {
    for (&id, d) in &p.meta.dictionaries {
        if d.owner == 0 {
            continue;
        }
        let h = p.map[&id];
        let mut b = Bits::object(42, h);
        b.bl(d.entries.len());
        b.bs(d.cloning);
        b.byte(u8::from(d.hard));
        for (k, _) in &d.entries {
            b.tv(k)?
        }
        b.owner(p.handle(d.owner)?);
        for (_, v) in &d.entries {
            b.handle(if d.hard { 3 } else { 2 }, p.handle(*v)?)
        }
        out.insert(h, b.record()?);
    }
    for (&id, r) in &p.meta.records {
        let h = p.map[&id];
        let mut b = Bits::object(79, h);
        let v = pack(&r.tags, false, p)?;
        b.bl(v.len());
        b.raw(&v);
        b.bs(r.cloning);
        b.owner(p.handle(r.owner)?);
        out.insert(h, b.record()?);
    }
    Ok(())
}
pub(super) fn emit(d: &mut Out, tags: &[Tag], p: &Plan<'_>) -> Result<()> {
    for &Tag(c, ref v) in tags {
        match v {
            Value::Text(t) if c == 1003 => d.string(c, layer(p, t)?.0)?,
            Value::Text(t) => d.string(c, t)?,
            Value::Point(a) => d.point(c, *a),
            Value::Handle(h) => d.pair(c, format_args!("{h:X}")),
            Value::Ref(id) => d.pair(c, format_args!("{:X}", p.handle(*id)?)),
            Value::Binary(a) => d.pair(c, a.iter().map(|b| format!("{b:02X}")).collect::<String>()),
            Value::I16(n) => d.pair(c, n),
            Value::I32(n) => d.pair(c, n),
            Value::I64(n) => d.pair(c, n),
            Value::Real(n) => d.pair(c, n),
            Value::Bool(b) => d.pair(c, u8::from(*b)),
        }
    }
    Ok(())
}
