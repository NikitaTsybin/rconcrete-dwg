//! Text diagnostic example. The optional --preview stream is an XY sketch, not CAD output.
use rconcrete_dwg::{diagnostics::*, dimensions::DimensionKind::*, plain_text, *};
use std::collections::BTreeSet;
use std::io::{BufWriter, Read, Write};
type R = std::result::Result<(), Box<dyn std::error::Error>>;
fn clean(s: &str) -> String {
    s.replace(['\r', '\n', '\t'], " ")
}
fn main() -> R {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    let preview = args.iter().skip(1).any(|s| s == "--preview");
    let records = args.iter().skip(1).any(|s| s == "--records");
    let l = Limits::default();
    let mut data = vec![];
    std::fs::File::open(
        args.first()
            .ok_or("Pass FILE.dwg [--preview] [--records]")?,
    )?
    .take(l.max_file_bytes as u64 + 1)
    .read_to_end(&mut data)?;
    let a = read_annotated(&data, &l)?;
    let mut out = BufWriter::new(std::io::stdout().lock());
    writeln!(
        out,
        "FILE\t{:?}\t{}\t{}\t{}\t{}\t{}",
        a.drawing.version,
        a.drawing.object_count,
        a.dimensions.len(),
        a.attributes.values.len(),
        a.attributes.definitions.len(),
        a.drawing.header.units.insunits
    )?;
    if let Some(unit) = a.drawing.header.units.millimeters_per_unit() {
        for (h, e) in hatch_issues(&a.drawing, unit)? {
            writeln!(out, "HATCH\t{h:X}\t{}", e.context)?;
        }
    }
    writeln!(
        out,
        "HEADER_DIMLFAC\t{}",
        a.metadata.header_dimlfac.unwrap_or_default()
    )?;
    for c in a.metadata.classes.values() {
        writeln!(
            out,
            "CLASS\t{:X}\t{}\t{}\t{}\t{}\t{}",
            c.number,
            clean(&c.dxf_name),
            clean(&c.cpp_name),
            clean(&c.application),
            c.is_entity,
            c.declared_instances
                .map(|v| v.to_string())
                .unwrap_or_default()
        )?;
    }
    for style in a.metadata.styles.values() {
        writeln!(
            out,
            "STYLE\t{:X}\t{}\t{}\t{}\t{}",
            style.handle,
            clean(&style.name),
            style.real(40).unwrap_or_default(),
            style.real(45).unwrap_or_default(),
            style.dimlfac().unwrap_or_default()
        )?;
    }
    let mut handles = BTreeSet::new();
    for d in &a.dimensions {
        handles.insert(d.info.handle);
        let apps = d
            .extension
            .applications
            .iter()
            .map(|h| {
                a.metadata
                    .applications
                    .get(h)
                    .map(String::as_str)
                    .unwrap_or("?")
            })
            .collect::<Vec<_>>()
            .join(",");
        let codes = d
            .extension
            .acad(&a.metadata)
            .map(|v| {
                v.keys()
                    .map(|k| k.to_string())
                    .collect::<Vec<_>>()
                    .join(",")
            })
            .unwrap_or_else(|| "?".to_string());
        writeln!(
            out,
            "META\t{:X}\t{}\t{}\t{}\t{:X}",
            d.info.handle,
            clean(&apps),
            codes,
            d.dimlfac(&a.metadata)
                .map(|f| f.to_string())
                .unwrap_or_default(),
            d.object_type
        )?;
        let name = match d.kind {
            ArcLength { .. } => "ArcLength",
            Linear { .. } => "Linear",
            Aligned { .. } => "Aligned",
            Angular2 { .. } => "Angular2",
            Angular3 { .. } => "Angular3",
            Ordinate { .. } => "Ordinate",
            Radius { .. } => "Radius",
            Diameter { .. } => "Diameter",
        };
        let projected = d
            .projected_length()?
            .map(|n| n.to_string())
            .unwrap_or_default();
        let layer = a
            .drawing
            .layers
            .get(&d.info.layer_handle)
            .map(|l| l.name.to_utf8())
            .transpose()?
            .unwrap_or_default();
        writeln!(
            out,
            "DIM\t{:X}\t{name}\t{:X}\t{:X}\t{}\t{projected}\t{}\t{}\t{}\t{}",
            d.info.handle,
            d.style_handle,
            d.block_handle,
            d.measurement,
            clean(&d.user_text.to_utf8()?),
            clean(&layer),
            d.text_midpoint_ocs[0],
            d.text_midpoint_ocs[1]
        )?;
    }
    for v in &a.attributes.values {
        writeln!(
            out,
            "ATTRIB\t{:X}\t{:?}\t{}\t{}",
            v.text.info.handle,
            v.text.info.space,
            clean(&v.tag.to_utf8()?),
            clean(&v.text.text.to_utf8()?)
        )?;
    }
    for d in &a.attributes.definitions {
        writeln!(
            out,
            "ATTDEF\t{:X}\t{}\t{}",
            d.attribute.text.info.handle,
            clean(&d.attribute.tag.to_utf8()?),
            clean(&d.prompt.to_utf8()?)
        )?;
    }
    let s = a.into_display(&l)?;
    let r = &s.report;
    writeln!(
        out,
        "PLACED\t{}\t{}\t{}\t{}\t{}",
        s.instances.len(),
        r.dimension_graphics.len(),
        r.dimension_graphics.values().sum::<usize>(),
        r.dimension_texts.values().sum::<usize>(),
        r.attribute_texts.values().sum::<usize>()
    )?;
    for h in &r.missing_blocks {
        writeln!(out, "MISSING_BLOCK\t{h:X}")?;
    }
    for h in &r.dimensions_without_placement {
        writeln!(out, "NOT_PLACED\t{h:X}")?;
    }
    for h in &r.unlinked_attributes {
        writeln!(out, "UNLINKED\t{h:X}")?;
    }
    for (k, v) in &r.skipped {
        writeln!(out, "SKIP\t{k:?}\t{v}")?;
    }
    for (&k, v) in &r.by_type {
        writeln!(
            out,
            "TYPE\t{k:X}\t{}\t{:?}\t{v}",
            s.metadata.type_name(k),
            s.metadata.category(k)
        )?;
    }
    for (k, v) in &r.reasons {
        writeln!(out, "REASON\t{k}\t{v}")?;
    }
    for h in &r.hidden_attributes {
        writeln!(out, "HIDDEN_ATTRIBUTE\t{h:X}")?;
    }
    for h in &r.unsupported_attributes {
        writeln!(out, "UNSUPPORTED_ATTRIBUTE\t{h:X}")?;
    }
    if records {
        for rec in &r.records {
            writeln!(
                out,
                "OMITTED\t{:X}\t{:X}\t{}\t{:?}\t{}",
                rec.handle,
                rec.kind,
                s.metadata.type_name(rec.kind),
                s.metadata.category(rec.kind),
                rec.reason.unwrap_or("")
            )?;
        }
    }
    if preview {
        let d = &s.drawing;
        for p in &s.instances {
            let id = p
                .insert_path
                .iter()
                .rev()
                .find(|h| handles.contains(h))
                .copied()
                .unwrap_or_default();
            let t = p.transform;
            let mut path = vec![];
            let mut sample = |c: &rconcrete_dwg::Circle, start: f64, sweep: f64| -> R {
                let n = (sweep.abs() * 18.).ceil().max(3.) as usize;
                for i in 0..=n {
                    path.push(t.point(c.world_point(start + sweep * i as f64 / n as f64)?)?);
                }
                Ok(())
            };
            use PrimitiveRef as P;
            match p.source {
                P::Line(_) => path.extend(d.placed_line(p)?),
                P::Arc(i) => {
                    let a = &d.arcs[i];
                    sample(&a.circle, a.start_angle, a.sweep())?;
                }
                P::Circle(i) => sample(&d.circles[i], 0., std::f64::consts::TAU)?,
                P::LwPolyline(i) => {
                    let a = &d.polylines[i];
                    for j in 0..a.segment_count() {
                        match a.segment(j)? {
                            PolylineSegment::Line { start, end } => {
                                path.push(t.point(start)?);
                                path.push(t.point(end)?);
                            }
                            PolylineSegment::Arc {
                                center,
                                radius,
                                ocs,
                                start_angle,
                                sweep,
                            } => {
                                for k in 0..=32 {
                                    let (sn, cs) = (start_angle + sweep * k as f64 / 32.).sin_cos();
                                    path.push(t.point(std::array::from_fn(|j| {
                                        center[j] + radius * (ocs.x[j] * cs + ocs.y[j] * sn)
                                    }))?);
                                }
                            }
                        }
                    }
                }
                P::MText(i) => {
                    let m = &d.mtexts[i];
                    let [x, y, _] = t.point(m.insertion)?;
                    let [vx, vy, _] = t.vector(m.x_axis)?;
                    let txt = plain_text::normalize(&m.text.to_utf8()?, &Default::default())?.text;
                    writeln!(
                        out,
                        "T\t{id:X}\t{x}\t{y}\t{}\t{}\t{}\t{}",
                        m.height * vx.hypot(vy),
                        vy.atan2(vx),
                        m.attachment,
                        clean(&txt)
                    )?;
                }
                P::Text(i) => {
                    let a = &d.texts[i];
                    let [x, y, _] = t.point(a.world_insertion()?)?;
                    let (sn, cs) = a.rotation.sin_cos();
                    let [vx, vy, _] =
                        t.vector(geometry::Ocs::new(a.extrusion)?.to_world([cs, sn, 0.])?)?;
                    writeln!(
                        out,
                        "T\t{id:X}\t{x}\t{y}\t{}\t{}\t7\t{}",
                        a.height * vx.hypot(vy),
                        vy.atan2(vx),
                        clean(&a.text.to_utf8()?)
                    )?;
                }
                _ => {}
            }
            if !path.is_empty() {
                write!(out, "P\t{id:X}")?;
                for [x, y, _] in path {
                    write!(out, "\t{x:.4}\t{y:.4}")?;
                }
                writeln!(out)?;
            }
        }
    }
    out.flush()?;
    Ok(())
}
