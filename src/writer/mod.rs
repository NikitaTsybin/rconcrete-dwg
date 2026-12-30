//! Binary AC1015 writer, ODA 5.4.1 §§20,28.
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
mod data;
mod plan;
use bits::Bits;
pub use plan::Export;
use plan::{Item, Plan};
use std::collections::BTreeMap;

type Result<T> = std::result::Result<T, String>;
type Records = BTreeMap<u32, Vec<u8>>;
const MODEL: u32 = 23;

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

fn symbol(kind: u16, h: u32, name: &str) -> Result<Bits> {
    symbol_body(Bits::object(kind, h), name)
}
fn symbol_body(mut b: Bits, name: &str) -> Result<Bits> {
    let bytes = cp1251(name)?;
    if bytes.is_empty() || bytes.len() > 255 {
        return Err("Invalid DWG symbol length".into());
    }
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
    p: &Plan<'_>,
    id: u32,
    item: Option<&Item<'_>>,
    owner: u32,
    links: [u32; 2],
    name: Option<&str>,
) -> Result<Vec<u8>> {
    let shape = item.map(|i| i.shape);
    let kind = match shape {
        None => {
            if name.is_some() {
                4
            } else {
                5
            }
        }
        Some(Shape::Insert { .. }) => 7,
        Some(Shape::Line(..)) => 19,
        Some(Shape::Round { angles: None, .. }) => 18,
        Some(Shape::Round { .. }) => 17,
        Some(Shape::Point(_)) => 27,
        Some(Shape::Path { .. }) => 77,
        Some(Shape::Label(..)) => 44,
        Some(Shape::Dim(x)) => x.ty,
        Some(Shape::Hatch(_)) => 78,
    };
    let key = item.map_or(0, |i| i.key);
    let mut b = Bits::begin(kind, id);
    data::eed(&mut b, p, key)?;
    if let Some(Shape::Dim(x)) = shape {
        x.eed(&mut b)?;
    }
    b.bs(0); // End of extended data
    b.put(0, 1);
    b.put(if owner == MODEL { 2 } else { 0 }, 2);
    b.bl(0);
    b.put(0, 1); // explicit previous / next references
    let (color, hidden) = item.map_or((256, false), |i| (i.color, i.hidden));
    b.bs(color);
    let (weight, scale) = item.map_or((29, 1.), |i| i.stroke);
    b.bd(scale);
    b.put(0, 4);
    b.bs(u16::from(hidden));
    b.byte(weight);

    match shape {
        None => {
            if let Some(n) = name {
                b.tv(block_name(n))?;
            }
        }
        Some(Shape::Insert {
            position,
            rotation,
            scale,
            ..
        }) => {
            b.point(*position);
            if *scale == [1.; 3] {
                b.put(3, 2);
            } else {
                b.put(0, 2);
                b.raw(&scale[0].to_le_bytes());
                for n in &scale[1..] {
                    b.put(3, 2);
                    b.raw(&n.to_le_bytes());
                }
            }
            b.bd(*rotation);
            b.point([0., 0., 1.]);
            b.put(0, 1);
        }
        Some(Shape::Line(a, e)) => {
            let zero = a[2] == 0. && e[2] == 0.;
            b.put(u8::from(zero), 1);
            for j in 0..if zero { 2 } else { 3 } {
                b.raw(&a[j].to_le_bytes());
                b.put(3, 2);
                b.raw(&e[j].to_le_bytes());
            }
            b.put(3, 2); // default thickness and normal
        }
        Some(Shape::Round {
            center,
            radius,
            angles,
        }) => {
            b.point(*center);
            b.bd(*radius);
            b.put(3, 2);
            if let Some([start, end]) = angles {
                b.bd(*start);
                b.bd(*end);
            }
        }
        Some(Shape::Hatch(h)) => {
            hatch::Sink::Dwg(&mut b).emit(h)?;
        }
        Some(Shape::Dim(x)) => {
            x.dwg(&mut b)?;
        }
        Some(Shape::Label(t, _)) => {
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

        Some(Shape::Point(a)) => {
            b.point(*a);
            b.put(3, 2);
            b.bd(0.);
        }
        Some(Shape::Path {
            vertices,
            closed,
            z,
        }) => encode_vertices(&mut b, vertices, *z, usize::from(*closed))?,
    }
    b.refs();
    if owner != MODEL {
        b.handle(4, owner)
    }
    b.handle(3, p.meta.extensions.get(&key).map_or(0, |d| p.map[d]));
    for h in links {
        b.handle(4, h);
    }
    b.handle(5, item.map_or(39, |i| p.layers[i.layer]));
    match shape {
        Some(Shape::Label(_, s)) => b.handle(5, s.id),
        Some(Shape::Insert { block, .. }) => b.handle(5, p.map[block]),
        Some(Shape::Dim(x)) => {
            b.handle(5, x.binding.as_ref().map_or(43, |v| v.style.id));
            b.handle(
                5,
                *p.pictures
                    .get(x.name.as_str())
                    .ok_or("Missing dimension picture")?,
            );
        }
        _ => {}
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
fn block_header(p: &Plan<'_>, h: u32, def: &plan::Definition<'_>) -> Result<Vec<u8>> {
    let name = def.name;
    let base = def.base;
    let items = &def.items;
    let inserts = &def.inserts;
    let ends = [h + 1, h + 2];
    let mut b = Bits::begin(49, h);
    data::eed(&mut b, p, def.key)?;
    b.bs(0);
    b.bl(0);
    let mut b = symbol_body(b, block_name(name))?;
    b.put(u8::from(name.starts_with("*D")), 1);
    b.put(0, 4);
    b.point(base);
    b.bs(0);
    for _ in inserts {
        b.byte(1);
    }
    b.byte(0);
    b.bs(0);
    b.bl(0);
    b.refs();
    b.handle(4, 9);
    b.handle(3, p.meta.extensions.get(&def.key).map_or(0, |d| p.map[d]));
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

fn encode(w: &DwgWriter, p: &Plan<'_>) -> Result<Vec<u8>> {
    let ext = w.bounds.ok_or("Cannot write an empty drawing")?;
    let mut records = Records::new();
    for (name, color) in w.layers.values() {
        let h = p.layers[name.as_str()];
        let mut b = symbol(51, h, name)?;
        b.bs(992 | 16 | if w.state.off.contains(name) { 2 } else { 0 });
        b.bs(color.parse().map_err(|_| "Layer ACI")?);
        b.owner(1);
        b.handle(5, 0);
        b.handle(5, 19);
        b.handle(5, 38);
        records.insert(h, b.record()?);
    }
    records.insert(
        1,
        control(50, 1, &p.layers.values().copied().collect::<Vec<_>>())?,
    );
    w.catalog.binary(&mut records, &p.apps)?;
    data::objects(p, &mut records)?;
    let blocks = p
        .defs
        .keys()
        .copied()
        .filter(|h| *h != MODEL)
        .collect::<Vec<_>>();
    records.insert(9, control(48, 9, &blocks)?);
    for (&h, def) in &p.defs {
        let items = &def.items;
        if h != MODEL {
            records.insert(h + 1, entity(p, h + 1, None, h, [0, 0], Some(def.name))?);
            records.insert(h + 2, entity(p, h + 2, None, h, [0, 0], None)?);
        }
        records.insert(h, block_header(p, h, def)?);
        for (i, item) in items.iter().enumerate() {
            let links = [
                if i == 0 { 0 } else { items[i - 1].id },
                items.get(i + 1).map_or(0, |t| t.id),
            ];
            records.insert(item.id, entity(p, item.id, Some(item), h, links, None)?);
        }
    }
    container::encode(records, ext, builder::view(ext), &p.root())
}
#[cfg(test)]
mod tests;
