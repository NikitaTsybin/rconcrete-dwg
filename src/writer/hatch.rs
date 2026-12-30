//! R2000 non-associative hatch. One field traversal for the two wire encodings.
use super::{ascii::Out, cp1251, Bits, Result};
use crate::{
    hatch_topology::{classify, BoundaryLimits, TopologyLimits},
    hatches::*,
    CadText, EntityInfo, EntitySpace, Limits,
};

impl Hatch {
    /// New independent solid in the XY plane. IDs are assigned by the writer.
    pub fn solid(paths: Vec<Boundary>) -> Self {
        Self {
            info: EntityInfo {
                handle: 0,
                space: EntitySpace::Model,
                layer_handle: 0,
                color_index: 256,
                true_color: None,
                transparency: None,
                color_book_handle: None,
                shadow_flags: None,
                shadow_handle: None,
                invisible: false,
                linetype_scale: 1.,
                lineweight: 29,
                previous_entity: None,
                next_entity: None,
            },
            elevation: 0.,
            extrusion: [0., 0., 1.],
            name: CadText::from_unicode("SOLID".into()),
            solid: true,
            associative: false,
            gradient: None,
            paths,
            style: 0,
            pattern_type: 1,
            pattern: None,
            pixel_size: None,
            seeds: vec![],
        }
    }
    /// Pattern lines must already be in OCS including the scale and rotation.
    pub fn patterned(paths: Vec<Boundary>, name: impl Into<String>, pattern: Pattern) -> Self {
        Self {
            name: CadText::from_unicode(name.into()),
            solid: false,
            pattern: Some(pattern),
            pattern_type: 2,
            ..Self::solid(paths)
        }
    }
    /// Make a standalone copy without foreign associative object handles.
    pub fn detached(mut self) -> Self {
        self.associative = false;
        for path in &mut self.paths {
            path.object_handles.clear();
        }
        self
    }
}
pub(super) fn validate(h: &Hatch, remaining: usize) -> Result<([f64; 6], usize)> {
    let name = h.name.to_utf8().map_err(|e| e.to_string())?;
    if h.extrusion != [0., 0., 1.]
        || !h.elevation.is_finite()
        || h.associative
        || h.gradient.as_ref().is_some_and(|g| g.enabled != 0)
        || name.trim().is_empty()
        || name.chars().any(char::is_control)
        || cp1251(&name)?.len() > 255
        || h.solid != name.eq_ignore_ascii_case("SOLID")
        || h.solid == h.pattern.is_some()
        || h.style > 2
        || h.pattern_type > 2
        || h.paths.is_empty()
        || h.paths.iter().any(|p| p.flags & 4 != 0) != h.pixel_size.is_some()
        || h.pixel_size.is_some_and(|v| !v.is_finite() || v <= 0.)
        || !h.seeds.iter().flatten().all(|n| n.is_finite())
    {
        return Err("Invalid or unsupported R2000 HATCH properties".into());
    }
    let mut count = h.seeds.len() + h.paths.len();
    for path in &h.paths {
        if !path.object_handles.is_empty() || path.flags & !31 != 0 {
            return Err("HATCH requires detached boundary paths".into());
        }
        match &path.geometry {
            BoundaryGeometry::Polyline {
                bulges_present,
                vertices,
                ..
            } => {
                if path.flags & 2 == 0
                    || vertices
                        .iter()
                        .any(|v| !v.bulge.is_finite() || (!bulges_present && v.bulge != 0.))
                {
                    return Err("Invalid HATCH polyline flags".into());
                }
                count += vertices.len();
            }
            BoundaryGeometry::Edges(edges) => {
                if path.flags & 2 != 0 {
                    return Err("Invalid HATCH edge flags".into());
                }
                count += edges.len();
                for e in edges {
                    match e {
                        Edge::Line { start, end } if start != end => (),
                        Edge::Arc { radius, .. } if *radius > 0. => (),
                        _ => return Err("Expected straight or circular HATCH edge".into()),
                    }
                }
            }
        }
    }
    if let Some(p) = &h.pattern {
        if !p.angle.to_degrees().is_finite()
            || !p.scale.is_finite()
            || p.scale <= 0.
            || p.lines.is_empty()
            || p.lines.len() > 32767
        {
            return Err("Invalid HATCH pattern".into());
        }
        count += p.lines.len();
        for l in &p.lines {
            if !l.angle.to_degrees().is_finite()
                || l.dashes.len() > 32767
                || !l
                    .origin
                    .iter()
                    .chain(&l.offset)
                    .chain(&l.dashes)
                    .all(|n| n.is_finite())
                || l.offset == [0., 0.]
            {
                return Err("Invalid HATCH pattern line".into());
            }
            count += l.dashes.len()
        }
    }
    if count > remaining.min(Limits::default().max_hatch_items) {
        return Err("HATCH item limit".into());
    }
    let limits = BoundaryLimits::default();
    let rings = h.boundary_rings_ocs(&limits).map_err(|e| e.to_string())?;
    // A display split cannot be serialized as the original pinched path:
    // some CAD operations cannot measure it. Keep export conservative.
    if rings.len() != h.paths.len() {
        return Err("Pinched HATCH requires separate boundary paths for export".into());
    }
    classify(&rings, h.style, &TopologyLimits::default()).map_err(|e| e.to_string())?;
    let z = h.elevation;
    let mut bounds = [
        f64::INFINITY,
        f64::INFINITY,
        z,
        f64::NEG_INFINITY,
        f64::NEG_INFINITY,
        z,
    ];
    for (r, path) in rings.iter().zip(&h.paths) {
        // Cover the chord error of the validation mesh; write the original arcs.
        let curved = match &path.geometry {
            BoundaryGeometry::Edges(es) => es.iter().any(|e| matches!(e, Edge::Arc { .. })),
            BoundaryGeometry::Polyline { vertices, .. } => vertices.iter().any(|v| v.bulge != 0.),
        };
        let pad = if curved { limits.tolerance_mm } else { 0. };
        for p in r {
            for i in 0..2 {
                bounds[i] = bounds[i].min(p[i] - pad);
                bounds[i + 3] = bounds[i + 3].max(p[i] + pad);
            }
        }
    }
    Ok((bounds, count))
}
pub(super) enum Sink<'a> {
    Dwg(&'a mut Bits),
    Dxf(&'a mut Out),
}
impl Sink<'_> {
    fn count(&mut self, c: u16, v: usize) {
        match self {
            Self::Dwg(b) => b.bl(v),
            Self::Dxf(d) => d.pair(c, v),
        }
    }
    fn short(&mut self, c: u16, v: u16) {
        match self {
            Self::Dwg(b) => b.bs(v),
            Self::Dxf(d) => d.pair(c, v),
        }
    }
    fn bit(&mut self, c: u16, v: bool) {
        match self {
            Self::Dwg(b) => b.put(v as u8, 1),
            Self::Dxf(d) => d.pair(c, v as u8),
        }
    }
    fn dbl(&mut self, c: u16, v: f64) {
        match self {
            Self::Dwg(b) => b.bd(v),
            Self::Dxf(d) => d.pair(c, v),
        }
    }
    fn angle(&mut self, c: u16, v: f64) {
        match self {
            Self::Dwg(b) => b.bd(v),
            Self::Dxf(d) => d.pair(c, v.to_degrees()),
        }
    }
    fn point(&mut self, c: u16, p: [f64; 2]) {
        match self {
            Self::Dwg(b) => {
                for v in p {
                    b.raw(&v.to_le_bytes())
                }
            }
            Self::Dxf(d) => {
                d.pair(c, p[0]);
                d.pair(c + 10, p[1])
            }
        }
    }
    pub(super) fn emit(mut self, h: &Hatch) -> Result<()> {
        let name = h.name.to_utf8().map_err(|e| e.to_string())?;
        match &mut self {
            Self::Dwg(b) => {
                b.bd(h.elevation);
                b.point(h.extrusion);
                b.tv(&name)?;
            }
            Self::Dxf(d) => {
                d.pair(100, "AcDbHatch");
                d.point(10, [0., 0., h.elevation]);
                d.point(210, h.extrusion);
                d.string(2, &name)?;
            }
        }
        self.bit(70, h.solid);
        self.bit(71, false);
        self.count(91, h.paths.len());
        for path in &h.paths {
            self.count(92, path.flags as usize);
            match &path.geometry {
                BoundaryGeometry::Polyline {
                    vertices,
                    closed,
                    bulges_present,
                } => {
                    self.bit(72, *bulges_present);
                    self.bit(73, *closed);
                    self.count(93, vertices.len());
                    for v in vertices {
                        self.point(10, v.point);
                        if *bulges_present {
                            self.dbl(42, v.bulge)
                        }
                    }
                }
                BoundaryGeometry::Edges(es) => {
                    self.count(93, es.len());
                    for e in es {
                        let t = if matches!(e, Edge::Line { .. }) {
                            1u8
                        } else {
                            2
                        };
                        match &mut self {
                            Self::Dwg(b) => b.byte(t),
                            Self::Dxf(d) => d.pair(72, t),
                        }
                        match *e {
                            Edge::Line { start, end } => {
                                self.point(10, start);
                                self.point(11, end);
                            }
                            Edge::Arc {
                                center,
                                radius,
                                start,
                                end,
                                ccw,
                            } => {
                                self.point(10, center);
                                self.dbl(40, radius);
                                self.angle(50, start);
                                self.angle(51, end);
                                self.bit(73, ccw);
                            }
                            _ => return Err("Unsupported HATCH edge".into()),
                        }
                    }
                }
            }
            self.count(97, 0);
        }
        self.short(75, h.style);
        self.short(76, h.pattern_type);
        if let Some(p) = &h.pattern {
            self.angle(52, p.angle);
            self.dbl(41, p.scale);
            self.bit(77, p.double_hatch);
            self.short(78, p.lines.len() as u16);
            for l in &p.lines {
                self.angle(53, l.angle);
                self.dbl(43, l.origin[0]);
                self.dbl(44, l.origin[1]);
                self.dbl(45, l.offset[0]);
                self.dbl(46, l.offset[1]);
                self.short(79, l.dashes.len() as u16);
                for v in &l.dashes {
                    self.dbl(49, *v)
                }
            }
        }
        if let Some(px) = h.pixel_size {
            self.dbl(47, px)
        }
        self.count(98, h.seeds.len());
        for p in &h.seeds {
            self.point(10, *p)
        }
        Ok(())
    }
}
