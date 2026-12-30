use super::{builder::extend, cp1251, DwgWriter, Result, Shape, MODEL};
use crate::{
    cad::Format,
    metadata::{self, name_key, same_name, Dictionary, Metadata, Tag, XData, XRecord},
};
use std::collections::BTreeMap;
const FIRST: u64 = 1 << 32;
const BLOCK: u64 = 2 << 32;
const ROOT: u64 = 3 << 32;
#[derive(Default)]
pub(super) struct State {
    pub active: Option<(u64, Option<[f64; 6]>)>,
    pub members: BTreeMap<usize, u64>,
    pub blocks: BTreeMap<u64, Block>,
    pub meta: Metadata,
    pub attributes: BTreeMap<u64, (u16, bool)>,
    pub strokes: BTreeMap<u64, (u8, f64)>,
    pub off: std::collections::BTreeSet<String>,
}
pub(super) struct Block {
    pub name: String,
    pub base: [f64; 3],
    bounds: Option<[f64; 6]>,
}
#[derive(Debug)]
pub struct Export {
    pub bytes: Vec<u8>,
    pub handles: BTreeMap<u64, u32>,
}
pub(super) struct Item<'a> {
    pub id: u32,
    pub key: u64,
    pub layer: &'a str,
    pub shape: &'a Shape,
    pub color: u16,
    pub hidden: bool,
    pub stroke: (u8, f64),
}
pub(super) struct Definition<'a> {
    pub key: u64,
    pub name: &'a str,
    pub base: [f64; 3],
    pub items: Vec<Item<'a>>,
    pub inserts: Vec<u32>,
}
pub(super) struct Plan<'a> {
    pub map: BTreeMap<u64, u32>,
    pub apps: Vec<(u32, &'a str)>,
    pub defs: BTreeMap<u32, Definition<'a>>,
    pub next: u32,
    pub meta: &'a Metadata,
    pub pictures: BTreeMap<&'a str, u32>,
    pub layers: BTreeMap<&'a str, u32>,
}
fn valid(s: &str) -> Result<()> {
    if s.trim() != s
        || s.is_empty()
        || s.chars()
            .any(|c| c.is_control() || "<>/\\\":;?*|=,".contains(c))
        || cp1251(s)?.len() > 255
    {
        return Err("Invalid symbol or dictionary key".into());
    }
    Ok(())
}
fn dict(owner: u64, hard: bool) -> Dictionary {
    Dictionary {
        owner,
        hard,
        cloning: 1,
        entries: vec![],
    }
}
fn fresh(m: &Metadata) -> u64 {
    ROOT + 1 + (m.applications.len() + m.dictionaries.len() + m.records.len()) as u64
}
fn check_key(m: &Metadata, d: u64, key: &str) -> Result<()> {
    valid(key)?;
    if !m.dictionaries.contains_key(&d) || m.entry(d, key).is_some() || d == ROOT && service(key) {
        return Err("Missing dictionary, duplicate or reserved key".into());
    }
    Ok(())
}
fn export_record(tags: &[Tag]) -> Result<()> {
    // Limit XRECORD payloads to the public Autodesk DXF contract.
    // General group-code tables also contain fields for other object types.
    if let Some(Tag(code, _)) = tags.iter().find(|t| !matches!(t.0,1..=4|6..=104|106..=369)) {
        return Err(format!("Unsupported XRECORD group {code} for export"));
    }
    metadata::validate(tags, false).map_err(|e| e.to_string())
}
impl DwgWriter {
    pub fn last_id(&self) -> Option<u64> {
        self.items.len().checked_sub(1).map(|i| FIRST + i as u64)
    }
    fn check_entity(&self, id: u64) -> Result<()> {
        if !(FIRST..FIRST + self.items.len() as u64).contains(&id) {
            return Err("Unknown entity identifier".into());
        }
        Ok(())
    }
    fn check_owner(&self, id: u64) -> Result<()> {
        if self.state.blocks.contains_key(&id) {
            return Ok(());
        }
        self.check_entity(id)
    }
    pub fn set_attributes(&mut self, id: u64, aci: u16, hidden: bool) -> Result<()> {
        self.check_entity(id)?;
        if aci > 256 {
            return Err("Invalid entity color".into());
        }
        self.state.attributes.insert(id, (aci, hidden));
        Ok(())
    }
    pub(crate) fn set_stroke(&mut self, id: u64, weight: u8, scale: f64) -> Result<()> {
        self.check_entity(id)?;
        if crate::strokes::dxf_weight(weight).is_none() {
            return Err(format!("Unsupported lineweight (370) index {weight}"));
        }
        if !scale.is_finite() || scale <= 0. {
            return Err("Invalid linetype scale (48)".into());
        }
        if (weight, scale) != (29, 1.) {
            self.state.strokes.insert(id, (weight, scale));
        }
        Ok(())
    }
    pub fn set_layer_off(&mut self, name: &str, off: bool) -> Result<()> {
        let (name, _) = self
            .layers
            .get(&name_key(name))
            .ok_or("Expected a defined custom layer")?;
        if off {
            self.state.off.insert(name.clone());
        } else {
            self.state.off.remove(name);
        }
        Ok(())
    }
    pub fn begin_block(&mut self, name: &str, base: [f64; 3]) -> Result<u64> {
        valid(name)?;
        if self.state.active.is_some()
            || !base.iter().all(|n| n.is_finite())
            || self.state.blocks.values().any(|b| same_name(&b.name, name))
            || self
                .catalog
                .arrow_shapes()
                .any(|(_, n, _)| same_name(n, name))
        {
            return Err("Nested, invalid or duplicate BLOCK definition".into());
        }
        let id = BLOCK + self.state.blocks.len() as u64;
        self.state.blocks.insert(
            id,
            Block {
                name: name.into(),
                base,
                bounds: None,
            },
        );
        self.state.active = Some((id, self.bounds.take()));
        Ok(id)
    }
    pub fn end_block(&mut self) -> Result<()> {
        let (id, outer) = self.state.active.ok_or("No open BLOCK")?;
        let b = self.bounds.ok_or("Empty block definition")?;
        self.state
            .blocks
            .get_mut(&id)
            .ok_or("Unknown block")?
            .bounds = Some(b);
        self.bounds = outer;
        self.state.active = None;
        Ok(())
    }
    pub fn add_point(&mut self, layer: &str, color: u8, p: [f64; 3]) -> Result<u64> {
        if !p.iter().all(|x| x.is_finite()) {
            return Err("Invalid point".into());
        }
        let [x, y, z] = p;
        let mut b = self.bounds.unwrap_or([x, y, z, x, y, z]);
        extend(&mut b, x, y, z);
        self.push(layer, color, b, Shape::Point(p))?;
        Ok(FIRST + self.items.len() as u64 - 1)
    }
    /// Rotation in radians, scale along each local axis.
    pub fn add_insert(
        &mut self,
        layer: &str,
        color: u8,
        block: u64,
        position: [f64; 3],
        rotation: f64,
        scale: [f64; 3],
    ) -> Result<u64> {
        let def = self
            .state
            .blocks
            .get(&block)
            .ok_or("Unknown INSERT definition")?;
        let b = def.bounds.ok_or("Recursive or unfinished block")?;
        if !rotation.is_finite()
            || !position.iter().all(|v| v.is_finite())
            || scale.iter().any(|v| !v.is_finite() || *v == 0.)
        {
            return Err("Invalid INSERT transform".into());
        }
        let (s, c) = rotation.sin_cos();
        let mut bounds = self.bounds;
        for i in 0..8 {
            let [x, y, z] =
                std::array::from_fn(|j| (b[j + 3 * ((i >> j) & 1)] - def.base[j]) * scale[j]);
            let [x, y, z] = [
                position[0] + x * c - y * s,
                position[1] + x * s + y * c,
                position[2] + z,
            ];
            if ![x, y, z].iter().all(|n| n.is_finite()) {
                return Err("INSERT bounds overflow".into());
            }
            extend(bounds.get_or_insert([x, y, z, x, y, z]), x, y, z);
        }
        self.push(
            layer,
            color,
            bounds.ok_or("No bounds")?,
            Shape::Insert {
                block,
                position,
                rotation,
                scale,
            },
        )?;
        Ok(FIRST + self.items.len() as u64 - 1)
    }
    pub fn register_app(&mut self, name: &str) -> Result<u64> {
        valid(name)?;
        if cp1251(name)?.len() > 31 || reserved(name) {
            return Err("Reserved or oversized APPID".into());
        }
        let m = &mut self.state.meta;
        if let Some((&id, _)) = m.applications.iter().find(|(_, s)| same_name(s, name)) {
            return Ok(id);
        }
        let id = fresh(m);
        m.applications.insert(id, name.into());
        Ok(id)
    }
    pub fn set_xdata(&mut self, id: u64, app: &str, tags: Vec<Tag>) -> Result<()> {
        self.check_owner(id)?;
        metadata::validate(&tags, true).map_err(|e| e.to_string())?;
        if tags.is_empty() {
            return Err("Expected nonempty XDATA".into());
        }
        let m = &mut self.state.meta;
        let app = m
            .applications
            .values()
            .find(|n| same_name(n, app))
            .ok_or("Register APPID first")?;
        let groups = m.xdata.entry(id).or_default();
        if let Some(g) = groups.iter_mut().find(|g| same_name(&g.app, app)) {
            g.tags = tags;
        } else {
            groups.push(XData {
                app: app.clone(),
                tags,
            });
        }
        Ok(())
    }
    /// None starts at the named object dictionary, Some(entity) at its extension dictionary.
    pub fn ensure_dictionary(&mut self, object: Option<u64>, path: &[&str]) -> Result<u64> {
        if let Some(id) = object {
            self.check_owner(id)?
        }
        if path.len() > crate::Limits::default().max_block_depth.saturating_sub(2) {
            return Err("Dictionary depth".into());
        }
        for key in path {
            valid(key)?;
        }
        let m = &mut self.state.meta;
        let mut d = if let Some(id) = object {
            if let Some(&v) = m.extensions.get(&id) {
                v
            } else {
                let v = fresh(m);
                m.extensions.insert(id, v);
                m.dictionaries.insert(v, dict(id, true));
                v
            }
        } else {
            m.root = Some(ROOT);
            m.dictionaries.entry(ROOT).or_insert_with(|| dict(0, false));
            ROOT
        };
        for &key in path {
            if let Some(v) = m.entry(d, key) {
                if !m.dictionaries.contains_key(&v) {
                    return Err("Key points to a record".into());
                }
                d = v;
                continue;
            }
            check_key(m, d, key)?;
            let v = fresh(m);
            m.dictionaries.insert(v, dict(d, false));
            m.dictionaries
                .get_mut(&d)
                .ok_or("No dictionary")?
                .entries
                .push((key.into(), v));
            d = v;
        }
        Ok(d)
    }
    pub fn put_xrecord(&mut self, d: u64, key: &str, tags: Vec<Tag>) -> Result<u64> {
        let m = &mut self.state.meta;
        check_key(m, d, key)?;
        export_record(&tags)?;
        let id = fresh(m);
        m.records.insert(
            id,
            XRecord {
                owner: d,
                cloning: 1,
                tags,
            },
        );
        m.dictionaries
            .get_mut(&d)
            .ok_or("No dictionary")?
            .entries
            .push((key.into(), id));
        Ok(id)
    }
    pub fn write_with_map(&self, format: Format) -> Result<Export> {
        let p = Plan::new(self)?;
        let bytes = match format {
            Format::Dwg => super::encode(self, &p)?,
            Format::Dxf => super::ascii::encode(self, &p)?,
        };
        Ok(Export {
            bytes,
            handles: p.map,
        })
    }
    pub fn preflight(&self, format: Format) -> Result<()> {
        self.write_with_map(format).map(|_| ())
    }
}
impl<'a> Plan<'a> {
    pub fn handle(&self, id: u64) -> Result<u32> {
        if id == 0 {
            return Ok(0);
        }
        self.map
            .get(&id)
            .copied()
            .ok_or_else(|| format!("Unresolved object ID {id}"))
    }
    pub fn root(&self) -> Vec<(&str, u32)> {
        self.meta
            .dictionaries
            .get(&ROOT)
            .into_iter()
            .flat_map(|d| d.entries.iter().map(|(k, id)| (k.as_str(), self.map[id])))
            .collect()
    }
    fn new(w: &'a DwgWriter) -> Result<Self> {
        let state = &w.state;
        if state.active.is_some() {
            return Err("Unclosed block definition".into());
        }
        let mut map = BTreeMap::new();
        let mut layers = BTreeMap::from([("0", 39)]);
        for (i, (name, _)) in w.layers.values().enumerate() {
            layers.insert(name.as_str(), (w.catalog.first_layer() + i) as u32);
        }
        let (pictures, next) = w.pictures();
        let mut next = next as u32;
        let picture_map = pictures
            .iter()
            .map(|(h, d)| (d.name.as_str(), *h as u32))
            .collect();
        if pictures.len() + state.blocks.len() + w.catalog.arrows.len() > 32765
            || state.meta.applications.len() > 32760
        {
            return Err("R2000 table size limit".into());
        }
        let mut defs = BTreeMap::from([(
            MODEL,
            Definition {
                key: 0,
                name: "*Model_Space",
                base: [0.; 3],
                items: vec![],
                inserts: vec![],
            },
        )]);
        for (i, name, shapes) in pictures
            .iter()
            .map(|(i, d)| (*i, d.name.as_str(), d.picture.as_slice()))
            .chain(w.catalog.arrow_shapes())
        {
            let id = i as u32;
            let items = shapes
                .iter()
                .enumerate()
                .map(|(i, shape)| Item {
                    id: id + 3 + i as u32,
                    key: 0,
                    layer: "0",
                    shape,
                    color: 0,
                    hidden: false,
                    stroke: (29, 1.),
                })
                .collect();
            defs.insert(
                id,
                Definition {
                    key: 0,
                    name,
                    base: [0.; 3],
                    items,
                    inserts: vec![],
                },
            );
        }
        for (&key, b) in &state.blocks {
            if w.catalog
                .arrow_shapes()
                .any(|(_, n, _)| same_name(n, &b.name))
            {
                return Err("Block name conflicts with arrow".into());
            }
            map.insert(key, next);
            defs.insert(
                next,
                Definition {
                    key,
                    name: &b.name,
                    base: b.base,
                    items: vec![],
                    inserts: vec![],
                },
            );
            next += 3;
        }
        for (i, (layer, shape)) in w.items.iter().enumerate() {
            let key = FIRST + i as u64;
            let id = (w.catalog.first_layer() + w.layers.len() + i) as u32;
            map.insert(key, id);
            let owner = state.members.get(&i).map_or(MODEL, |k| map[k]);
            if let Shape::Insert { block, .. } = shape {
                defs.get_mut(&map[block])
                    .ok_or("Missing block")?
                    .inserts
                    .push(id);
            }
            let (color, hidden) = state.attributes.get(&key).copied().unwrap_or((256, false));
            defs.get_mut(&owner)
                .ok_or("Missing owner")?
                .items
                .push(Item {
                    id,
                    key,
                    layer,
                    shape,
                    color,
                    hidden,
                    stroke: state.strokes.get(&key).copied().unwrap_or((29, 1.)),
                });
        }
        let meta = &state.meta;
        for &key in meta
            .applications
            .keys()
            .chain(meta.records.keys())
            .chain(meta.dictionaries.keys())
        {
            if key == ROOT {
                map.insert(key, 10);
            } else {
                map.insert(key, next);
                next += 1;
            }
        }
        if next as usize > crate::Limits::default().max_objects + 0x2000 {
            return Err("Object count limit".into());
        }
        let apps = meta
            .applications
            .iter()
            .map(|(id, name)| (map[id], name.as_str()))
            .collect();
        let p = Self {
            map,
            apps,
            defs,
            next,
            meta,
            layers,
            pictures: picture_map,
        };
        super::data::check(&p)?;
        Ok(p)
    }
}

// Application data is copied in two passes: allocate all destinations, then fix references.
fn translated(tags: &[Tag], ids: &BTreeMap<u64, u64>) -> Result<Vec<Tag>> {
    let mut tags = tags.to_vec();
    for Tag(_, value) in &mut tags {
        if let metadata::Value::Ref(id) = value {
            if *id != 0 {
                *id = *ids
                    .get(id)
                    .ok_or_else(|| format!("Reference to unsupported object {id:X}"))?
            }
        }
    }
    Ok(tags)
}
// Compare with actual regenerated objects. A reserved prefix alone never
// authorizes dropping a dictionary, a record or application data.
fn native() -> Result<&'static Metadata> {
    static DATA: std::sync::OnceLock<Option<Metadata>> = std::sync::OnceLock::new();
    DATA.get_or_init(|| {
        crate::cad::read_document(super::container::EMPTY, &crate::Limits::default())
            .ok()?
            .metadata
    })
    .as_ref()
    .ok_or_else(|| "Cannot verify native drawing metadata".into())
}
fn service(name: &str) -> bool {
    let s = name.to_ascii_uppercase();
    s.starts_with("ACAD_")
        || s.starts_with("ACDB_")
        || matches!(s.as_str(), "ACDBVARIABLEDICTIONARY" | "DWGPROPS")
}
fn reserved(name: &str) -> bool {
    let s = name.to_ascii_uppercase();
    s.starts_with("ACAD_")
        || matches!(
            s.as_str(),
            "ACAD" | "ACADANNOTATIVE" | "HATCHBACKGROUNDCOLOR"
        )
}
impl DwgWriter {
    pub(crate) fn copy_metadata(
        &mut self,
        m: &Metadata,
        ids: &mut BTreeMap<u64, u64>,
    ) -> Result<()> {
        for (&id, name) in &m.applications {
            if !reserved(name) {
                if ids.insert(id, self.register_app(name)?).is_some() {
                    return Err(format!("Conflicting APPID handle {id:X}"));
                }
            } else if !native()?.applications.values().any(|a| same_name(a, name)) {
                return Err(format!("Unsupported reserved APPID {name}"));
            }
        }
        let mut stack = vec![];
        if let Some(h) = m.root {
            stack.push((
                h,
                self.ensure_dictionary(None, &[])?,
                None,
                Vec::<String>::new(),
            ));
        }
        for (&owner, &h) in &m.extensions {
            if let Some(&v) = ids.get(&owner) {
                stack.push((h, self.ensure_dictionary(Some(v), &[])?, Some(v), vec![]));
            } else if native()?.extensions.get(&owner) != Some(&h) {
                return Err(format!(
                    "Unsupported extension owner {owner:X} (DICTIONARY {h:X})"
                ));
            }
        }
        let mut records = vec![];
        while let Some((id, d, owner, path)) = stack.pop() {
            if ids.insert(id, d).is_some() {
                return Err("Duplicate dictionary or cycle".into());
            }
            let old = m.dictionaries.get(&id).ok_or("Missing source dictionary")?;
            let dest = self
                .state
                .meta
                .dictionaries
                .get_mut(&d)
                .ok_or("Missing target dictionary")?;
            dest.cloning = old.cloning;
            dest.hard = old.hard;
            for (key, child) in &old.entries {
                if Some(id) == m.root && service(key) {
                    let seed = native()?;
                    if seed.root.and_then(|root| seed.entry(root, key)) != Some(*child) {
                        return Err(format!(
                            "Unsupported reserved dictionary entry {key} ({child:X})"
                        ));
                    }
                    continue;
                }
                if m.dictionaries.contains_key(child) {
                    let mut sub = path.clone();
                    sub.push(key.clone());
                    let new = self.ensure_dictionary(
                        owner,
                        &sub.iter().map(String::as_str).collect::<Vec<_>>(),
                    )?;
                    stack.push((*child, new, owner, sub));
                } else if let Some(r) = m.records.get(child) {
                    let new = self.put_xrecord(d, key, vec![])?;
                    if ids.insert(*child, new).is_some() {
                        return Err("Duplicate XRECORD".into());
                    }
                    records.push((new, r));
                } else {
                    return Err(format!("Unsupported dictionary entry {key} ({child:X})"));
                }
            }
        }
        // Every user record and every dictionary must have a destination.
        // The only exceptions are unchanged service objects regenerated from the seed.
        for (&id, r) in &m.records {
            if !ids.contains_key(&id) && native()?.records.get(&id) != Some(r) {
                return Err(format!("Unmapped XRECORD {id:X} (owner {:X})", r.owner));
            }
        }
        for (&id, d) in &m.dictionaries {
            if !ids.contains_key(&id) && native()?.dictionaries.get(&id) != Some(d) {
                return Err(format!("Unmapped DICTIONARY {id:X} (owner {:X})", d.owner));
            }
        }
        for (id, r) in records {
            let out = self
                .state
                .meta
                .records
                .get_mut(&id)
                .ok_or("Missing destination record")?;
            out.tags = translated(&r.tags, ids)?;
            export_record(&out.tags)?;
            out.cloning = r.cloning;
        }
        for (&id, groups) in &m.xdata {
            for g in groups {
                if reserved(&g.app) {
                    if ids.contains_key(&id) || native()?.xdata.get(&id) != Some(groups) {
                        return Err(format!(
                            "Unsupported system XDATA {} on object {id:X}",
                            g.app
                        ));
                    }
                    continue;
                }
                if m.dictionaries.contains_key(&id)
                    || m.records.contains_key(&id)
                    || m.applications.contains_key(&id)
                {
                    return Err(format!(
                        "Cannot export XDATA {} on non-graphical object {id:X}",
                        g.app
                    ));
                }
                let h = *ids
                    .get(&id)
                    .ok_or_else(|| format!("Unsupported XDATA owner {id:X}"))?;
                if self.state.meta.xdata(h, &g.app).is_some() {
                    return Err("Repeated APPID on one object".into());
                }
                self.set_xdata(h, &g.app, translated(&g.tags, ids)?)?;
            }
        }
        Ok(())
    }
}
