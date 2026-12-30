//! Strict conversion of supported model-space objects. Source IDs remain usable in the report.
use super::{Export, Format, Writer};
use crate::{Drawing, EntityInfo, EntitySpace};
use std::collections::{BTreeMap, BTreeSet};
type Ids = BTreeMap<u64, u64>;
type Result<T> = std::result::Result<T, String>;
const Z: [f64; 3] = [0., 0., 1.];
enum Source<'a> {
    Line(&'a crate::Line),
    Point(&'a crate::Point),
    Path(&'a crate::LwPolyline),
    Circle(&'a crate::Circle, Option<[f64; 2]>),
    Hatch(&'a crate::Hatch),
    Insert(&'a crate::Insert),
}
struct Job<'a> {
    id: u64,
    layer: u64,
    color: u16,
    hidden: bool,
    stroke: (u8, f64),
    source: Source<'a>,
}
fn owner(space: EntitySpace) -> Result<u64> {
    match space {
        EntitySpace::Model => Ok(0),
        EntitySpace::OwnedBy(h) => Ok(h),
        EntitySpace::Paper => Err("Paper space entity".into()),
    }
}
fn xy(normal: [f64; 3], thickness: f64) -> Result<()> {
    if normal != Z || thickness != 0. {
        Err("Unsupported extrusion or thickness".into())
    } else {
        Ok(())
    }
}
fn add<'a>(
    jobs: &mut BTreeMap<u64, Vec<Job<'a>>>,
    a: &EntityInfo,
    source: Source<'a>,
) -> Result<()> {
    if a.true_color.is_some()
        || a.transparency.is_some()
        || a.color_book_handle.is_some()
        || a.shadow_flags.is_some_and(|v| v != 0)
    {
        return Err(format!("Unsupported display attributes on {:X}", a.handle));
    }
    jobs.entry(owner(a.space)?).or_default().push(Job {
        id: a.handle,
        layer: a.layer_handle,
        color: a.color_index,
        hidden: a.invisible,
        stroke: (a.lineweight, a.linetype_scale),
        source,
    });
    Ok(())
}
impl Job<'_> {
    fn append(self, d: &Drawing, w: &mut Writer, map: &mut Ids) -> Result<()> {
        let layer = d.layers.get(&self.layer).ok_or("Unknown layer")?;
        let name = layer.name.to_utf8().map_err(|e| e.to_string())?;
        let n = name.as_str();
        let c = u8::try_from(layer.color_index.unsigned_abs()).map_err(|_| "Layer ACI")?;
        if layer.frozen() || layer.locked() || layer.true_color.is_some() {
            return Err(format!("Unsupported layer flags or color on {n}"));
        }
        match self.source {
            Source::Line(a) => {
                xy(a.extrusion, a.thickness)?;
                w.add_line(n, c, a.start, a.end)?;
            }
            Source::Point(a) => {
                xy(a.extrusion, a.thickness)?;
                if a.angle != 0. {
                    return Err("POINT angle".into());
                }
                w.add_point(n, c, a.position)?;
            }
            Source::Path(a) => {
                xy(a.extrusion, a.thickness)?;
                if a.constant_width != 0.
                    || a.vertices
                        .iter()
                        .any(|v| v.start_width != 0. || v.end_width != 0. || v.vertex_id.is_some())
                {
                    return Err("Polyline widths or vertex identifiers".into());
                }
                w.add_polyline(
                    n,
                    c,
                    a.vertices
                        .iter()
                        .map(|v| [v.point[0], v.point[1], v.bulge])
                        .collect(),
                    a.closed(),
                    a.elevation,
                )?;
            }
            Source::Circle(a, angles) => {
                xy(a.extrusion, a.thickness)?;
                if let Some([s, e]) = angles {
                    w.add_arc(n, c, a.center, a.radius, s, e)?
                } else {
                    w.add_circle(n, c, a.center, a.radius)?
                }
            }
            Source::Hatch(h) => w.add_hatch(n, c, h.clone())?,
            Source::Insert(a) => {
                xy(a.extrusion, 0.)?;
                if a.attributes.is_some() || a.rows != 1 || a.columns != 1 {
                    return Err("INSERT attributes or array".into());
                }
                w.add_insert(
                    n,
                    c,
                    *map.get(&a.block_handle).ok_or("Undefined block")?,
                    a.position,
                    a.rotation,
                    a.scale,
                )?;
            }
        }
        if layer.off() {
            w.set_layer_off(n, true)?;
        }
        let id = w.last_id().ok_or("Missing entity ID")?;
        w.set_attributes(id, self.color, self.hidden)?;
        w.set_stroke(id, self.stroke.0, self.stroke.1)?;
        if map.insert(self.id, id).is_some() {
            return Err("Duplicate source ID".into());
        }
        Ok(())
    }
}
impl Drawing {
    /// Blocking diagnostics for conversion. Validation performs a dry run in memory.
    pub fn preflight(&self, format: Format) -> Vec<String> {
        let mut issues = self.unsupported_export();
        if issues.is_empty() {
            if let Err(e) = self.convert(format) {
                issues.push(e)
            }
        }
        issues
    }
    pub fn write_with_map(&self, format: Format) -> Result<Export> {
        let issues = self.unsupported_export();
        if !issues.is_empty() {
            return Err(issues.join(", "));
        }
        self.convert(format)
    }
    fn unsupported_export(&self) -> Vec<String> {
        let mut errors = vec![];
        if let Some(m) = &self.metadata {
            errors.extend(m.diagnostics.iter().cloned());
            if !m.opaque.is_empty() {
                errors.push(format!("Undecoded object metadata ({})", m.opaque.len()));
            }
        } else {
            errors.push("Read with read_document to retain metadata".into());
        }
        if self.header.units.insunits != 4 {
            errors.push(format!(
                "Expected millimetres, INSUNITS={}",
                self.header.units.insunits
            ))
        }
        if self.header.model_insbase != [0.; 3] {
            errors.push("Nonzero INSBASE".into())
        }
        for (kind, n) in [
            ("3DFACE", self.faces.len()),
            ("SOLID", self.solids.len()),
            ("ELLIPSE", self.ellipses.len()),
            ("TEXT", self.texts.len()),
            ("MTEXT", self.mtexts.len()),
            ("POLYLINE", self.legacy_polylines.len()),
        ] {
            if n > 0 {
                errors.push(format!("Cannot re-encode {kind} ({n})"))
            }
        }
        errors.extend(self.skipped_features.keys().map(|k| format!("Skipped {k}")));
        for (&ty, n) in &self.skipped_object_types {
            if matches!(ty,1..=3|6..=41|43..=47|74..=78) {
                errors.push(format!("Unsupported DWG entity type {ty} ({n})"))
            }
        }
        errors
    }
    fn convert(&self, format: Format) -> Result<Export> {
        let mut w = Writer::default();
        let mut map = Ids::new();
        let mut jobs = BTreeMap::<u64, Vec<Job<'_>>>::new();
        for a in &self.lines {
            if a.true_color.is_some()
                || a.transparency.is_some()
                || a.color_book_handle.is_some()
                || a.shadow_flags.is_some_and(|v| v != 0)
            {
                return Err("LINE color, transparency or shadows".into());
            }
            jobs.entry(owner(a.space)?).or_default().push(Job {
                id: a.handle,
                layer: a.layer_handle,
                color: a.color_index,
                hidden: a.invisible,
                stroke: (a.lineweight, a.linetype_scale),
                source: Source::Line(a),
            });
        }
        for a in &self.points {
            add(&mut jobs, &a.info, Source::Point(a))?;
        }
        for a in &self.polylines {
            add(&mut jobs, &a.info, Source::Path(a))?;
        }
        for a in &self.circles {
            add(&mut jobs, &a.info, Source::Circle(a, None))?;
        }
        for a in &self.arcs {
            add(
                &mut jobs,
                &a.circle.info,
                Source::Circle(&a.circle, Some([a.start_angle, a.end_angle])),
            )?;
        }
        for h in &self.hatches {
            add(&mut jobs, &h.info, Source::Hatch(h))?;
        }
        for a in &self.inserts {
            add(&mut jobs, &a.info, Source::Insert(a))?;
        }
        for list in jobs.values_mut() {
            list.sort_by_key(|i| i.id)
        }
        // Only place inserts after their definitions. Cyclic graphs cannot be exported.
        let mut pending = self
            .blocks
            .keys()
            .copied()
            .filter(|h| *h != self.header.modelspace_handle && *h != self.header.paperspace_handle)
            .collect::<BTreeSet<_>>();
        for _ in 0..crate::Limits::default().max_block_depth {
            if pending.is_empty() {
                break;
            }
            let ready=pending.iter().copied().filter(|id|jobs.get(id).is_none_or(|v|v.iter().all(|i|!matches!(i.source,Source::Insert(a) if !map.contains_key(&a.block_handle))))).collect::<Vec<_>>();
            if ready.is_empty() {
                break;
            }
            for h in ready {
                let b = &self.blocks[&h];
                let name = b.name.to_utf8().map_err(|e| e.to_string())?;
                if b.is_xref || b.overlaid || b.anonymous || b.has_attributes {
                    return Err(format!("Unsupported block {name}"));
                }
                map.insert(h, w.begin_block(&name, b.base)?);
                for job in jobs.remove(&h).unwrap_or_default() {
                    job.append(self, &mut w, &mut map)?
                }
                w.end_block()?;
                pending.remove(&h);
            }
        }
        if !pending.is_empty() {
            return Err("Unresolved, cyclic or too deep block graph".into());
        }
        for job in jobs.remove(&0).unwrap_or_default() {
            job.append(self, &mut w, &mut map)?
        }
        if !jobs.is_empty() {
            return Err("Unresolved entity owner".into());
        }
        w.copy_metadata(self.metadata.as_ref().ok_or("Missing metadata")?, &mut map)?;
        let mut export = w.write_with_map(format)?;
        let mut handles = BTreeMap::new();
        for (from, to) in map {
            handles.insert(
                from,
                *export.handles.get(&to).ok_or("Missing output mapping")?,
            );
        }
        export.handles = handles;
        Ok(export)
    }
}
