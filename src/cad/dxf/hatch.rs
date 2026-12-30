//! Context-sensitive groups, consumed in order. Never return a partial set of loops.
use super::{bad, handle, integer, limit, number, Rec};
use crate::{hatches::*, metadata::unsupported, CadText, EntityInfo, Result};
struct Cursor<'a> {
    fields: &'a [(u16, &'a str)],
    left: usize,
}
impl<'a> Cursor<'a> {
    fn at(&self, c: u16) -> bool {
        self.fields.first().is_some_and(|t| t.0 == c)
    }
    fn take(&mut self, c: u16) -> Result<&'a str> {
        if !self.at(c) {
            return Err(unsupported("unexpected or incomplete boundary groups"));
        }
        let s = self.fields[0].1;
        self.fields = &self.fields[1..];
        Ok(s)
    }
    fn int(&mut self, c: u16) -> Result<u16> {
        integer(self.take(c)?)
    }
    fn flag(&mut self, c: u16) -> Result<bool> {
        match self.int(c)? {
            0 => Ok(false),
            1 => Ok(true),
            _ => Err(bad("invalid HATCH flag")),
        }
    }
    fn count(&mut self, c: u16) -> Result<usize> {
        let n = integer(self.take(c)?)?;
        self.left = self
            .left
            .checked_sub(n)
            .ok_or_else(|| limit("HATCH item budget"))?;
        if n > self.fields.len() {
            return Err(bad("HATCH count"));
        }
        Ok(n)
    }
    fn num(&mut self, c: u16) -> Result<f64> {
        number(self.take(c)?)
    }
    fn pt(&mut self, c: u16) -> Result<[f64; 2]> {
        Ok([self.num(c)?, self.num(c + 10)?])
    }
    fn paths(&mut self) -> Result<Vec<Boundary>> {
        let mut paths = Vec::new();
        for _ in 0..self.count(91)? {
            let flags = integer::<u32>(self.take(92)?)?;
            if flags & !31 != 0 {
                return Err(unsupported("boundary flags"));
            }
            let geometry = if flags & 2 != 0 {
                let bulges_present = self.flag(72)?;
                let closed = self.flag(73)?;
                let mut vertices = vec![];
                for _ in 0..self.count(93)? {
                    let point = self.pt(10)?;
                    let bulge = if self.at(42) { self.num(42)? } else { 0. };
                    if !bulges_present && bulge != 0. {
                        return Err(bad("unexpected HATCH bulge"));
                    }
                    vertices.push(HatchVertex { point, bulge })
                }
                BoundaryGeometry::Polyline {
                    closed,
                    bulges_present,
                    vertices,
                }
            } else {
                let mut edges = vec![];
                for _ in 0..self.count(93)? {
                    edges.push(match self.int(72)? {
                        1 => Edge::Line {
                            start: self.pt(10)?,
                            end: self.pt(11)?,
                        },
                        2 => Edge::Arc {
                            center: self.pt(10)?,
                            radius: self.num(40)?,
                            start: self.num(50)?.to_radians(),
                            end: self.num(51)?.to_radians(),
                            ccw: self.flag(73)?,
                        },
                        3 => Edge::Ellipse {
                            center: self.pt(10)?,
                            major: self.pt(11)?,
                            ratio: self.num(40)?,
                            start: self.num(50)?.to_radians(),
                            end: self.num(51)?.to_radians(),
                            ccw: self.flag(73)?,
                        },
                        4 => return Err(unsupported("spline boundary")),
                        _ => return Err(unsupported("unknown boundary edge")),
                    });
                }
                BoundaryGeometry::Edges(edges)
            };
            let mut object_handles = vec![];
            if self.at(97) {
                for _ in 0..self.count(97)? {
                    object_handles.push(handle(self.take(330)?)?)
                }
            }
            paths.push(Boundary {
                flags,
                geometry,
                object_handles,
            })
        }
        if paths.is_empty() {
            return Err(bad("empty HATCH"));
        }
        Ok(paths)
    }
    fn pattern(&mut self) -> Result<Pattern> {
        let angle = self.num(52)?.to_radians();
        let scale = self.num(41)?;
        let double_hatch = self.flag(77)?;
        let mut lines = vec![];
        for _ in 0..self.count(78)? {
            let angle = self.num(53)?.to_radians();
            let origin = [self.num(43)?, self.num(44)?];
            let offset = [self.num(45)?, self.num(46)?];
            let mut dashes = vec![];
            for _ in 0..self.count(79)? {
                dashes.push(self.num(49)?)
            }
            lines.push(PatternLine {
                angle,
                origin,
                offset,
                dashes,
            })
        }
        Ok(Pattern {
            angle,
            scale,
            double_hatch,
            lines,
        })
    }
}
pub(super) fn parse(r: &Rec<'_>, info: EntityInfo, left: usize) -> Result<(Hatch, usize)> {
    if r.int(450, 0u16)? != 0 {
        return Err(unsupported("gradient fill"));
    }
    let start = r
        .tags
        .iter()
        .position(|t| t.0 == 91)
        .ok_or_else(|| bad("missing HATCH loops"))?;
    let mut c = Cursor {
        fields: &r.tags[start..],
        left,
    };
    let paths = c.paths()?;
    let style = c.int(75)?;
    let pattern_type = c.int(76)?;
    let solid = r.int(70, 0u16)? != 0;
    let pattern = if solid { None } else { Some(c.pattern()?) };
    let pixel_size = if c.at(47) { Some(c.num(47)?) } else { None };
    let mut seeds = vec![];
    if c.at(98) {
        for _ in 0..c.count(98)? {
            seeds.push(c.pt(10)?)
        }
    }
    if !c.fields.is_empty() && !c.at(450) {
        return Err(unsupported("unexpected trailing groups"));
    }
    let h = Hatch {
        info,
        elevation: r.num(30, 0.)?,
        extrusion: r.normal()?,
        name: CadText::from_unicode(r.req(2)?.into()),
        solid,
        associative: r.int(71, 0u16)? != 0,
        gradient: None,
        paths,
        style,
        pattern_type,
        pattern,
        pixel_size,
        seeds,
    };
    Ok((h, left - c.left))
}
