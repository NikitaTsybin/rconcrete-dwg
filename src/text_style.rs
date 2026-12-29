//! Modern STYLE records (ODA 5.4.1 §§20.4.56, 28). No external font loading.
use crate::{
    bits::BitReader,
    common::{resolved, Streams},
    object_streams::{split, unicode},
    ErrorKind, Limits, Result, Version,
};
#[derive(Clone, Debug, PartialEq)]
pub struct TrueType {
    pub family: String,
    pub flags: u32,
    pub application: u64,
}
impl TrueType {
    pub fn bold(&self) -> bool {
        self.flags & 0x0200_0000 != 0
    }
    pub fn italic(&self) -> bool {
        self.flags & 0x0100_0000 != 0
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct TextStyle {
    pub handle: u64,
    pub name: String,
    pub font_file: String,
    pub big_font: String,
    pub truetype: Option<TrueType>,
    pub shape: bool,
    pub vertical: bool,
    pub fixed_height: f64,
    pub width_factor: f64,
    /// Radians, as stored in DWG.
    pub oblique: f64,
    pub generation: u8,
    pub last_height: f64,
}
fn font(mut p: BitReader<'_>, application: u64) -> Result<Option<TrueType>> {
    if p.byte()? != 0 {
        return Ok(None);
    }
    let n = usize::from(p.u16_le()?);
    if n == 0 || n > p.remaining() / 16 {
        return Ok(None);
    }
    let units = (0..n).map(|_| p.u16_le()).collect::<Result<Vec<_>>>()?;
    let brace = p.remaining() == 72;
    if brace && (p.byte()? != 2 || p.byte()? != 0) {
        return Ok(None);
    }
    if p.byte()? != 71 {
        return Ok(None);
    }
    let flags = p.u32_le()?;
    if brace && (p.byte()? != 2 || p.byte()? != 1) {
        return Ok(None);
    }
    if p.remaining() != 0 {
        return Ok(None);
    }
    let Ok(family) = String::from_utf16(&units) else {
        return Ok(None);
    };
    Ok(Some(TrueType {
        application,
        family,
        flags,
    }))
}
pub(crate) fn read(
    data: BitReader<'_>,
    end: usize,
    handle: u64,
    v: Version,
    l: &Limits,
    used: &mut usize,
) -> Result<(TextStyle, Option<u64>)> {
    let (stop, mut strings) = split(&data, end)?;
    let mut streams = Streams::with_bounds(data, stop, end, handle, l)?;
    let r = &mut streams.data;
    let reactors = r.bit_long()? as usize;
    if reactors > l.max_reactors {
        return Err(r.error(ErrorKind::LimitExceeded, "STYLE reactors"));
    }
    let missing = r.bit()?;
    if matches!(v, Version::R2013 | Version::R2018) {
        r.bit()?;
    }
    let name = unicode(&mut strings)?;
    r.bit_short()?;
    let shape = r.bit()?;
    let vertical = r.bit()?;
    let fixed_height = r.bit_double()?;
    let width_factor = r.bit_double()?;
    let oblique = r.bit_double()?;
    let generation = r.byte()?;
    let last_height = r.bit_double()?;
    let font_file = unicode(&mut strings)?;
    let big_font = unicode(&mut strings)?;
    if strings.remaining() != 0 {
        return Err(strings.error(ErrorKind::InvalidStructure, "trailing STYLE strings"));
    }
    crate::charge_text(
        used,
        name.len() + font_file.len() + big_font.len(),
        l,
        r.offset(),
    )?;
    streams.data_finished()?;
    let h = &mut streams.handles;
    for _ in 0..(2 + reactors + usize::from(!missing)) {
        resolved(h, handle)?;
    }
    streams.handles_finished()?;
    let app = crate::styles::annotative_app(streams.eed.clone(), handle)?;
    let mut truetype = None;
    if let Some(mut e) = streams.eed {
        loop {
            let n = e.bit_short()? as usize;
            if n == 0 {
                break;
            }
            let app = resolved(&mut e, handle)?;
            let mut payload = e.clone();
            e.skip_bytes(n)?;
            payload.restrict(e.position())?;
            if let Ok(Some(f)) = font(payload, app) {
                crate::charge_text(used, f.family.len(), l, e.offset())?;
                truetype = Some(f);
                break;
            }
        }
    }
    Ok((
        TextStyle {
            handle,
            name,
            font_file,
            big_font,
            truetype,
            shape,
            vertical,
            fixed_height,
            width_factor,
            oblique,
            generation,
            last_height,
        },
        app,
    ))
}
