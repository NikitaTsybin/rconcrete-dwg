//! Drawing line styles for the optional sheet reader.
//! ODA 5.4.1 §§9, 20.4.1–2, 20.4.54, 20.4.58.
use crate::{
    bits::BitReader,
    common::{resolved, CommonEntity, Streams},
    object_streams::{split, unicode},
    ErrorKind, Limits, Result, Version,
};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineSource {
    Layer,
    Block,
    Continuous,
    Explicit(u64),
}

#[derive(Clone, Copy, Debug)]
pub struct EntityStroke {
    pub layer: u64,
    pub source: LineSource,
    /// Unmodified DWG lineweight index, including nonstandard codes.
    pub weight_code: u8,
    pub scale: f64,
}

#[derive(Debug)]
pub struct LineType {
    pub handle: u64,
    pub name: String,
    pub description: String,
    pub length: f64,
    pub dashes: Vec<f64>,
    pub complex: bool,
}
#[derive(Default, Debug)]
pub struct Strokes {
    pub ltscale: f64,
    pub psltscale: bool,
    pub types: BTreeMap<u64, LineType>,
    pub entities: BTreeMap<u64, EntityStroke>,
}

pub(crate) fn capture(
    c: &CommonEntity<'_>,
    extra: Option<&mut crate::detailed::Extra>,
) -> Result<()> {
    if let Some(s) = extra.and_then(|e| e.sheets.as_mut()) {
        s.strokes.entities.insert(c.streams.handle, c.stroke()?);
    }
    Ok(())
}

pub(crate) fn read(
    data: BitReader<'_>,
    end: usize,
    handle: u64,
    v: Version,
    limits: &Limits,
    used: &mut usize,
) -> Result<LineType> {
    let (stop, mut strings) = split(&data, end)?;
    let mut streams = Streams::with_bounds(data, stop, end, handle, limits)?;
    let r = &mut streams.data;
    let reactors = r.bit_long()? as usize;
    if reactors > limits.max_reactors {
        return Err(r.error(ErrorKind::LimitExceeded, "LTYPE reactors"));
    }
    let missing = r.bit()?;
    if matches!(v, Version::R2013 | Version::R2018) {
        r.bit()?;
    }
    let name = unicode(&mut strings)?;
    r.bit_short()?; // modern xref flags
    let description = unicode(&mut strings)?;
    crate::charge_text(used, name.len() + description.len(), limits, r.offset())?;
    if strings.remaining() != 0 {
        return Err(strings.error(ErrorKind::InvalidStructure, "trailing LTYPE strings"));
    }
    let length = r.bit_double()?;
    if r.byte()? != b'A' {
        return Err(r.error(ErrorKind::UnsupportedFeature, "LTYPE alignment"));
    }
    let n = r.byte()? as usize;
    let mut dashes = Vec::with_capacity(n);
    let mut complex = false;
    for _ in 0..n {
        dashes.push(r.bit_double()?);
        r.bit_short()?;
        r.raw_double()?;
        r.raw_double()?;
        r.bit_double()?;
        r.bit_double()?;
        complex |= r.bit_short()? != 0;
    }
    if complex && r.remaining() == 4096 {
        r.skip_bytes(512)?;
    }
    if length < 0. || !dashes.iter().map(|d| d.abs()).sum::<f64>().is_finite() {
        return Err(r.error(ErrorKind::InvalidEncoding, "LTYPE length"));
    }
    streams.data_finished()?;
    let h = &mut streams.handles;
    for _ in 0..(2 + reactors + usize::from(!missing)) {
        resolved(h, handle)?;
    }
    for _ in 0..n {
        resolved(h, handle)?;
    }
    streams.handles_finished()?;
    Ok(LineType {
        handle,
        name,
        description,
        length,
        dashes,
        complex,
    })
}

const WEIGHTS: [u8; 24] = [
    0, 5, 9, 13, 15, 18, 20, 25, 30, 35, 40, 50, 53, 60, 70, 80, 90, 100, 106, 120, 140, 158, 200,
    211,
];
pub(crate) fn from_dxf_weight(n: i16) -> Option<u8> {
    match n {
        -1 => Some(29),
        -2 => Some(30),
        -3 => Some(31),
        _ => WEIGHTS
            .iter()
            .position(|&w| i16::from(w) == n)
            .map(|i| i as u8),
    }
}
pub(crate) fn dxf_weight(code: u8) -> Option<i16> {
    match code {
        29 => Some(-1),
        30 => Some(-2),
        31 => Some(-3),
        _ => WEIGHTS.get(usize::from(code)).copied().map(i16::from),
    }
}
/// DWG lineweight indices. Explicit values use hundredths of a millimetre.
/// Codes 29, 30 and 31 mean ByLayer, ByBlock and the display default.
pub fn weight_mm(code: u8) -> Option<f64> {
    WEIGHTS.get(usize::from(code)).map(|&v| f64::from(v) / 100.)
}

#[derive(Debug)]
pub struct ResolvedStroke<'a> {
    /// None means continuous, with no LTYPE reference needed.
    pub linetype: Option<&'a LineType>,
    /// None leaves the user's default lineweight to the viewer.
    pub weight_mm: Option<f64>,
    pub pattern_scale: f64,
}
impl ResolvedStroke<'_> {
    /// Positive segments draw, negative segments move, zero is a dot.
    pub fn paper_pattern(&self) -> Result<Vec<f64>> {
        let Some(t) = self.linetype else {
            return Ok(vec![]);
        };
        if t.complex {
            return Err(crate::Error::new(
                ErrorKind::UnsupportedFeature,
                0,
                "complex LTYPE symbols",
            ));
        }
        t.dashes
            .iter()
            .map(|d| {
                let x = d * self.pattern_scale;
                if !x.is_finite() {
                    return Err(invalid("nonfinite LTYPE segment"));
                }
                Ok(x)
            })
            .collect()
    }
}
fn invalid(name: &'static str) -> crate::Error {
    crate::Error::new(ErrorKind::InvalidStructure, 0, name)
}
impl Strokes {
    fn factor(&self, local: f64, model_to_paper: f64) -> Result<f64> {
        let scale = self.ltscale * local * if self.psltscale { 1. } else { model_to_paper };
        if !scale.is_finite()
            || scale <= 0.
            || local <= 0.
            || !model_to_paper.is_finite()
            || model_to_paper <= 0.
        {
            return Err(invalid("invalid linetype scale"));
        }
        Ok(scale)
    }
}
impl crate::sheets::Sheets {
    /// Resolve ByBlock and layer 0 from outermost INSERT to primitive.
    /// The caller passes paper units per model unit, or 1 for paper geometry.
    pub fn stroke(
        &self,
        p: &crate::PlacedPrimitive,
        model_to_paper: f64,
    ) -> Result<ResolvedStroke<'_>> {
        let st = &self.records.strokes;
        let layers = &self.scene.drawing.layers;
        let mut layer = None;
        let mut line = None;
        let mut weight = 31;
        let mut local = 1.;
        for id in p
            .insert_path
            .iter()
            .chain(std::iter::once(&p.source_handle))
        {
            let attr = st
                .entities
                .get(id)
                .ok_or_else(|| invalid("missing entity stroke"))?;
            let own = layers
                .get(&attr.layer)
                .ok_or_else(|| invalid("missing stroke layer"))?;
            let effective = if own.name.bytes == b"0" {
                layer.unwrap_or(own)
            } else {
                own
            };
            layer = Some(effective);
            line = match attr.source {
                LineSource::Block => line,
                LineSource::Continuous => None,
                LineSource::Layer => Some(effective.linetype_handle),
                LineSource::Explicit(h) => Some(h),
            };
            weight = match attr.weight_code {
                // Dynblocks-2018 uses reserved 28 on 29 objects; the paired DXF
                // omits 370 on all of them. Preserve the byte, display ByLayer.
                28 | 29 => ((effective.flags >> 5) & 31) as u8,
                30 => weight,
                code => code,
            };
            local = attr.scale;
        }
        let linetype = line
            .map(|h| st.types.get(&h).ok_or_else(|| invalid("unresolved LTYPE")))
            .transpose()?;
        let weight_mm = if weight == 31 {
            None
        } else {
            Some(weight_mm(weight).ok_or_else(|| invalid("invalid lineweight code"))?)
        };
        Ok(ResolvedStroke {
            linetype,
            weight_mm,
            pattern_scale: st.factor(local, model_to_paper)?,
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewport_pattern_scale_and_dot_are_independent_of_weight() {
        let mut table = Strokes {
            ltscale: 2.,
            ..Default::default()
        };
        let t = LineType {
            handle: 1,
            name: String::new(),
            description: String::new(),
            length: 150.,
            dashes: vec![100., -25., 0., -25.],
            complex: false,
        };
        for (ps, expected) in [(false, 1.), (true, 50.)] {
            table.psltscale = ps;
            let resolved = ResolvedStroke {
                linetype: Some(&t),
                weight_mm: weight_mm(2),
                pattern_scale: table.factor(0.25, 1. / 50.).unwrap(),
            };
            assert_eq!(
                resolved.paper_pattern().unwrap(),
                [expected, -expected / 4., 0., -expected / 4.]
            );
            assert_eq!(resolved.weight_mm, Some(0.09));
        }
        assert!(table.factor(f64::NAN, 1.).is_err());
        assert_eq!(weight_mm(0), Some(0.));
        assert_eq!(weight_mm(23), Some(2.11));
        assert_eq!(weight_mm(31), None);
    }
}
