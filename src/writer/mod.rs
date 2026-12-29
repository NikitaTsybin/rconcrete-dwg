//! AC1015 writer for the external editor exchange profile, ODA 5.4.1 §§20,28.
mod bits;
mod dimension;
mod hatch;
pub use dimension::{DimensionPictures, DimensionSpec};
mod builder;
mod catalog;
pub use builder::DwgWriter;
pub use builder::Label;
use builder::Shape;
mod ascii;
mod container;
mod dxf;
use bits::Bits;
use dxf::{number, Plan, Record};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, String>;
type Records = BTreeMap<u32, Vec<u8>>;
const APP: &str = "RCONCRETE_FEM";
const MODEL: u32 = 23;
const MANIFEST: u32 = 0x1001;

fn cp1251(s: &str) -> Result<Vec<u8>> {
    s.chars()
        .map(|c| {
            if c == '\0' {
                return Err("NUL in DXF string".into());
            }
            if c.is_ascii() {
                return Ok(c as u8);
            }
            crate::codepages::CP1251
                .iter()
                .position(|&v| v == c as u32)
                .map(|v| 128 + v as u8)
                .ok_or_else(|| format!("Cannot encode {c:?} in Windows-1251"))
        })
        .collect()
}

fn text_chunks(r: &Record<'_>, code: i16) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    for value in r.all(code) {
        if value.len() > 255 {
            return Err("Oversized DXF text chunk".into());
        }
        let raw = cp1251(value)?;
        if code == 1 {
            // XRECORD: RS group, RS length, RC code page
            data.extend([1, 0, raw.len() as u8, 0, 29]);
        } else {
            // XDATA: RC group, RC length, big-endian code page
            data.extend([0, raw.len() as u8, 0, 29]);
        }
        data.extend(raw);
    }
    Ok(data)
}

fn manifest(r: &Record<'_>) -> Result<Vec<u8>> {
    let data = text_chunks(r, 1)?;
    if data.is_empty() || data.len() > crate::Limits::default().max_object_bytes - 64 {
        return Err("Empty or oversized FEM manifest (16 MiB limit)".into());
    }
    let mut b = Bits::object(79, MANIFEST);
    b.bl(data.len());
    b.raw(&data);
    b.bs(1);
    b.owner(10);
    b.record()
}

fn symbol(kind: u16, h: u32, name: &str) -> Result<Bits> {
    let bytes = cp1251(name)?;
    if bytes.is_empty() || bytes.len() > 255 {
        return Err("Invalid DWG symbol length".into());
    }
    let mut b = Bits::object(kind, h);
    b.bs((bytes.len() + 1) as u16);
    b.raw(&bytes);
    b.byte(0);
    b.put(1, 1);
    b.bs(0);
    b.put(0, 1);
    Ok(b)
}

fn control(kind: u16, h: u32, entries: &[u32]) -> Result<Vec<u8>> {
    let mut b = Bits::object(kind, h);
    b.bl(entries.len());
    b.owner(0);
    for &id in entries {
        b.handle(2, id);
    }
    if kind == 48 {
        b.handle(3, MODEL);
        b.handle(3, 27);
    }
    b.record()
}

fn tables<'a>(p: &'a Plan<'a>, out: &mut Records) -> Result<BTreeMap<&'a str, u32>> {
    let mut layers = BTreeMap::from([("0", 39)]);
    for r in &p.layers {
        let name = r.get(2)?;
        let mut b = symbol(51, r.id, name)?;
        if layers.insert(name, r.id).is_some() {
            return Err("Duplicate layer".into());
        }
        let color = r.int(62)?;
        if !(1..=255).contains(&color) {
            return Err("Invalid layer color".into());
        }
        b.bs(992 + if r.n(290, 1.)? != 0. { 16 } else { 0 });
        b.bs(color as u16);
        b.owner(1);
        b.handle(5, 0);
        b.handle(5, 19);
        b.handle(5, 38);
        out.insert(r.id, b.record()?);
    }
    out.insert(
        1,
        control(50, 1, &layers.values().copied().collect::<Vec<_>>())?,
    );
    if !p.blocks.is_empty() || p.manifest.is_some() {
        out.insert(
            9,
            control(48, 9, &p.blocks.values().copied().collect::<Vec<_>>())?,
        );
    }
    if p.manifest.is_none() {
        return Ok(layers);
    }
    let mut app = symbol(67, p.app, APP)?;
    app.byte(0);
    app.owner(3);
    app.handle(5, 0);
    out.insert(p.app, app.record()?);
    out.insert(3, control(66, 3, &[42, 48, 49, 102, 221, 222, p.app])?);

    Ok(layers)
}

fn polyline(b: &mut Bits, r: &Record<'_>) -> Result<()> {
    if let Some(Shape::Path {
        vertices,
        z,
        closed,
    }) = r.shape
    {
        return encode_vertices(b, vertices, *z, usize::from(*closed));
    }
    let mut vertices = Vec::<[f64; 3]>::new();
    let mut previous = 0;
    for &(code, value) in &r.tags {
        match code {
            10 if previous != 10 => vertices.push([number(value)?, 0., 0.]),
            20 if previous == 10 => vertices.last_mut().unwrap()[1] = number(value)?,
            42 if previous == 20 => vertices.last_mut().unwrap()[2] = number(value)?,
            10 | 20 | 42 => return Err("Malformed DXF polyline vertex".into()),
            40 | 41 | 43 | 39 if number(value)? != 0. => {
                return Err("Widths or thickness outside the FEM profile".into())
            }
            _ => continue,
        }
        previous = code;
    }
    let n = vertices.len();
    if n < 2 || previous == 10 || n != r.int(90)? || n > crate::Limits::default().max_vertices {
        return Err("Invalid polyline vertex count".into());
    }
    let z = r.n(38, 0.)?;
    let flags = r.int(70)?;
    if flags & !129 != 0 {
        return Err("Unsupported DXF polyline flags".into());
    }
    encode_vertices(b, &vertices, z, flags)
}

fn encode_vertices(b: &mut Bits, vertices: &[[f64; 3]], z: f64, flags: usize) -> Result<()> {
    let n = vertices.len();
    let bulges = vertices.iter().any(|v| v[2] != 0.);
    b.bs(((flags & 1) * 512
        + (flags & 128) * 2
        + usize::from(bulges) * 16
        + usize::from(z != 0.) * 8) as u16);
    if z != 0. {
        b.bd(z);
    }
    b.bl(n);
    if bulges {
        b.bl(n);
    }
    for (i, v) in vertices.iter().enumerate() {
        for axis in 0..2 {
            if i > 0 {
                if v[axis] == vertices[i - 1][axis] {
                    b.put(0, 2);
                    continue;
                }
                b.put(3, 2);
            }
            b.raw(&v[axis].to_le_bytes());
        }
    }
    if bulges {
        for v in vertices {
            b.bd(v[2]);
        }
    }
    Ok(())
}

fn entity(
    r: &Record<'_>,
    owner: u32,
    layer: u32,
    links: [u32; 2],
    app: u32,
    block: Option<u32>,
) -> Result<Vec<u8>> {
    let kind = match r.kind {
        "BLOCK" => 4,
        "ENDBLK" => 5,
        "INSERT" => 7,
        "LINE" => 19,
        "ARC" => 17,
        "CIRCLE" => 18,
        "MTEXT" => 44,
        "HATCH" => 78,
        "DIMENSION" => match r.shape {
            Some(Shape::Dim(x)) => x.ty,
            _ => return Err("DIMENSION geometry".into()),
        },
        "POINT" => 27,
        "LWPOLYLINE" => 77,
        name => return Err(format!("Unsupported FEM entity: {name}")),
    };
    if r.n(210, 0.)? != 0. || r.n(220, 0.)? != 0. || r.n(230, 1.)? != 1. {
        return Err("Expected XY drawing".into());
    }
    let mut b = Bits::begin(kind, r.id);
    let data = text_chunks(r, 1000)?;
    if !data.is_empty() {
        if data.len() > 16384 {
            return Err("FEM XDATA exceeds 16 KiB".into());
        }
        b.bs(data.len() as u16);
        b.handle(5, app);
        b.raw(&data);
    }
    if let Some(Shape::Dim(x)) = r.shape {
        x.eed(&mut b)?;
    }
    b.bs(0); // End of extended data
    b.put(0, 1);
    b.put(if owner == MODEL { 2 } else { 0 }, 2);
    b.bl(0);
    b.put(0, 1); // explicit previous / next references
    b.bs(if owner != MODEL && app == 0 && r.shape.is_some() {
        0
    } else {
        256
    });
    b.bd(1.);
    b.put(0, 4);
    b.bs(0);
    b.byte(29);
    match kind {
        4 => b.name(block_name(r.get(2)?)),
        5 => {}
        7 => {
            if [41, 42, 43].into_iter().any(|code| r.n(code, 1.) != Ok(1.)) {
                return Err("Scaled INSERT outside the FEM profile".into());
            }
            b.point(r.point()?);
            b.put(3, 2);
            b.bd(r.n(50, 0.)?.to_radians());
            b.point([0., 0., 1.]);
            b.put(0, 1);
        }
        19 => {
            let Some(Shape::Line(a, e)) = r.shape else {
                return Err("LINE geometry".into());
            };
            let zero = a[2] == 0. && e[2] == 0.;
            b.put(u8::from(zero), 1);
            for j in 0..if zero { 2 } else { 3 } {
                b.raw(&a[j].to_le_bytes());
                b.put(3, 2);
                b.raw(&e[j].to_le_bytes());
            }
            b.put(3, 2); // default thickness and normal
        }
        17 | 18 => {
            let Some(Shape::Round {
                center,
                radius,
                angles,
            }) = r.shape
            else {
                return Err("Curve geometry".into());
            };
            b.point(*center);
            b.bd(*radius);
            b.put(3, 2);
            if let Some([start, end]) = angles {
                b.bd(*start);
                b.bd(*end);
            }
        }
        78 => {
            let Some(Shape::Hatch(h)) = r.shape else {
                return Err("HATCH geometry".into());
            };
            hatch::Sink::Dwg(&mut b).emit(h)?;
        }
        21 | 22 | 23 | 25 => {
            let Some(Shape::Dim(x)) = r.shape else {
                return Err("DIMENSION geometry".into());
            };
            x.dwg(&mut b)?;
        }
        44 => {
            let Some(Shape::Label(t, _)) = r.shape else {
                return Err("MTEXT geometry".into());
            };
            b.point(t.insertion);
            b.point([0., 0., 1.]);
            b.point(t.axis());
            b.bd(t.width);
            b.bd(t.height);
            b.bs(t.attachment);
            b.bs(1);
            b.bd(0.);
            b.bd(0.);
            let val = cp1251(&t.text)?;
            b.bs((val.len() + 1) as u16);
            b.raw(&val);
            b.byte(0);
            b.bs(if t.exact_spacing { 2 } else { 1 });
            b.bd(t.line_spacing_factor);
            b.put(0, 1);
        }
        27 => {
            b.point(r.point()?);
            b.put(3, 2);
            b.bd(0.);
        }
        _ => polyline(&mut b, r)?,
    }
    b.refs();
    if owner != MODEL {
        b.handle(4, owner);
    }
    b.handle(3, 0);
    for h in links {
        b.handle(4, h);
    }
    b.handle(5, layer);
    if let Some(Shape::Label(_, style)) = r.shape {
        b.handle(5, style.id);
    }
    if let Some(Shape::Dim(x)) = r.shape {
        b.handle(5, x.binding.as_ref().map_or(43, |v| v.style.id));
    }
    if let Some(h) = block {
        b.handle(5, h);
    }
    b.record()
}

// AutoCAD allocates the numeric suffix of an anonymous DWG name on
// opening. In DXF the complete name links the dimension to the picture.
fn block_name(name: &str) -> &str {
    if name.starts_with("*D") {
        "*D"
    } else {
        name
    }
}
fn block_header(
    name: &str,
    h: u32,
    ends: [u32; 2],
    items: &[Record<'_>],
    inserts: &[u32],
) -> Result<Vec<u8>> {
    let mut b = symbol(49, h, block_name(name))?;
    b.put(u8::from(name.starts_with("*D")), 1);
    b.put(0, 4);
    b.point([0.; 3]);
    b.bs(0);
    for _ in inserts {
        b.byte(1);
    }
    b.byte(0);
    b.bs(0);
    b.bl(0);
    b.owner(9);
    b.handle(5, 0);
    b.handle(3, ends[0]);
    b.handle(4, items.first().map_or(0, |r| r.id));
    b.handle(4, items.last().map_or(0, |r| r.id));
    b.handle(3, ends[1]);
    for &id in inserts {
        b.handle(4, id);
    }
    b.handle(5, if h == MODEL { 26 } else { 0 });
    b.record()
}

/// Encode a UTF-8 **FEM external-editor export** as binary DWG R2000 (AC1015).
/// Expects the FEM template, generated handles, millimetres, RCONCRETE_FEM
/// XDATA and XRECORD. This is not a general-purpose DXF converter.
pub fn write_dwg_from_dxf(dxf: &[u8]) -> Result<Vec<u8>> {
    encode_plan(dxf::parse(dxf)?, None)
}

fn encode_plan(p: Plan<'_>, catalog: Option<&catalog::Catalog>) -> Result<Vec<u8>> {
    let mut records = Records::new();
    let layers = tables(&p, &mut records)?;
    if let Some(cat) = catalog {
        cat.binary(&mut records)?;
    }
    if let Some(record) = &p.manifest {
        records.insert(MANIFEST, manifest(record)?);
    }
    let mut inserts = BTreeMap::<u32, Vec<u32>>::new();
    for r in p
        .owned
        .get(&MODEL)
        .into_iter()
        .flatten()
        .filter(|r| r.kind == "INSERT")
    {
        let h = *p.blocks.get(r.get(2)?).ok_or("Missing INSERT block")?;
        inserts.entry(h).or_default().push(r.id);
    }
    if p.owned.len() != p.blocks.len() + usize::from(p.owned.contains_key(&MODEL)) {
        return Err("Unexpected block content".into());
    }
    for (name, h) in
        std::iter::once(("*Model_Space", MODEL)).chain(p.blocks.iter().map(|(&name, &h)| (name, h)))
    {
        let all = p.owned.get(&h).map_or(&[][..], |v| v.as_slice());
        let (ends, items) = if h == MODEL {
            ([24, 25], all)
        } else {
            let [begin, items @ .., end] = all else {
                return Err("Incomplete block".into());
            };
            if begin.kind != "BLOCK"
                || end.kind != "ENDBLK"
                || begin.get(2)? != name
                || !name.is_ascii()
                || begin.point()? != [0.; 3]
            {
                return Err("Invalid FEM block".into());
            }
            for r in [begin, end] {
                records.insert(r.id, entity(r, h, 39, [0, 0], p.app, None)?);
            }
            ([begin.id, end.id], items)
        };
        let refs = inserts.get(&h).map_or(&[][..], |v| v.as_slice());
        records.insert(h, block_header(name, h, ends, items, refs)?);
        for (i, r) in items.iter().enumerate() {
            let layer = *layers.get(r.get(8)?).ok_or("Unknown FEM layer")?;
            let target = match r.kind {
                "INSERT" if h == MODEL => Some(*p.blocks.get(r.get(2)?).ok_or("Missing block")?),
                "POINT" | "LWPOLYLINE" => None,
                "DIMENSION" if h == MODEL => match r.shape {
                    Some(Shape::Dim(x)) => Some(
                        *p.blocks
                            .get(x.name.as_str())
                            .ok_or("Missing dimension block")?,
                    ),
                    _ => return Err("Missing dimension".into()),
                },
                "LINE" | "ARC" | "CIRCLE" | "MTEXT" | "HATCH" if r.shape.is_some() => None,
                _ => return Err(format!("Unsupported FEM entity: {}", r.kind)),
            };
            let links = [
                if i == 0 { 0 } else { items[i - 1].id },
                items.get(i + 1).map_or(0, |r| r.id),
            ];
            records.insert(r.id, entity(r, h, layer, links, p.app, target)?);
        }
    }
    container::encode(records, p.ext, p.view)
}

#[cfg(test)]
mod tests;
