//! Optional, bounded external-editor metadata. Ordinary underlay reads skip this path.
use crate::{
    bits::BitReader,
    common::{resolved, CommonEntity, Streams},
    object_streams::{split, unicode},
    *,
};
const APP: &str = "RCONCRETE_FEM";
#[derive(Debug)]
pub struct ExchangePoint {
    pub info: EntityInfo,
    pub position: [f64; 3],
    pub extrusion: [f64; 3],
}
#[derive(Debug)]
pub struct FemExchange {
    pub drawing: Drawing,
    pub points: Vec<ExchangePoint>,
    pub manifest: String,
    /// Entity handle to the original FEM tag (JSON), independent of display layer.
    pub tags: BTreeMap<u64, String>,
}
#[derive(Default)]
pub(crate) struct Collector {
    app: Option<u64>,
    root: Option<(u64, u64)>,
    points: Vec<ExchangePoint>,
    records: BTreeMap<u64, (u64, Vec<u8>)>,
    tags: Vec<(u64, u64, Vec<u8>)>,
    size: usize,
}
fn invalid(msg: &'static str) -> Error {
    Error::new(ErrorKind::InvalidStructure, 0, msg)
}

pub fn read_fem_exchange(bytes: &[u8], limits: &Limits) -> Result<FemExchange> {
    if bytes.len() > limits.max_file_bytes {
        return Err(Error::new(ErrorKind::LimitExceeded, 0, "input file size"));
    }
    let version = detect_version(bytes)?;
    let mut c = Collector::default();
    let drawing = if version == Version::R2000 {
        read_classic(bytes, limits, Some(&mut c), None)?
    } else {
        modern_objects::read_modern(bytes, limits, true, Some(&mut c), None)?.into_drawing()?
    };
    let (owner, id) = c
        .root
        .ok_or_else(|| invalid("missing FEM dictionary entry"))?;
    let (actual, raw) = c
        .records
        .remove(&id)
        .ok_or_else(|| invalid("missing FEM XRECORD"))?;
    if actual != owner {
        return Err(invalid("FEM XRECORD owner"));
    }
    let manifest = strings(&raw, true, version)?;
    let mut tags = BTreeMap::new();
    for (h, app, data) in c.tags {
        if Some(app) == c.app && tags.insert(h, strings(&data, false, version)?).is_some() {
            return Err(invalid("duplicate FEM XDATA"));
        }
    }
    if c.app.is_none() {
        return Err(invalid("missing FEM APPID"));
    }
    Ok(FemExchange {
        drawing,
        points: c.points,
        manifest,
        tags,
    })
}
fn strings(raw: &[u8], record: bool, version: Version) -> Result<String> {
    let mut r = BitReader::new(raw)?;
    let mut text = String::new();
    while r.remaining() > 0 {
        if if record {
            r.u16_le()? != 1
        } else {
            r.byte()? != 0
        } {
            return Err(invalid("unexpected FEM text group"));
        }
        if version == Version::R2000 {
            let count = if record {
                r.u16_le()? as usize
            } else {
                r.byte()? as usize
            };
            let page = if record {
                r.byte()? as u16
            } else {
                r.u16_le()?.swap_bytes()
            };
            let bytes = (0..count).map(|_| r.byte()).collect::<Result<Vec<_>>>()?;
            text.push_str(
                &CadText {
                    bytes,
                    code_page: page,
                }
                .to_utf8()?,
            );
        } else {
            let count = r.u16_le()? as usize;
            if count > r.remaining() / 16 {
                return Err(invalid("FEM string length"));
            }
            let units = (0..count).map(|_| r.u16_le()).collect::<Result<Vec<_>>>()?;
            text.push_str(&String::from_utf16(&units).map_err(|_| invalid("FEM UTF-16"))?);
        }
    }
    if text.is_empty() {
        return Err(invalid("empty FEM text"));
    }
    Ok(text)
}
impl Collector {
    fn bytes(&mut self, r: &mut BitReader<'_>, n: usize, limits: &Limits) -> Result<Vec<u8>> {
        if n > r.remaining() / 8
            || n > limits.max_object_bytes
            || n > limits.max_file_bytes.saturating_sub(self.size)
        {
            return Err(r.error(ErrorKind::LimitExceeded, "exchange metadata"));
        }
        self.size += n;
        (0..n).map(|_| r.byte()).collect()
    }
    pub(super) fn collect(
        &mut self,
        kind: u16,
        h: u64,
        mut data: BitReader<'_>,
        end: usize,
        version: Version,
        limits: &Limits,
    ) -> Result<()> {
        let modern = version != Version::R2000;
        if kind == 27 {
            let mut entity = if modern {
                CommonEntity::begin_modern(data.clone(), end, h, version, limits)?
            } else {
                let mut r = data.clone();
                r.seek(data.position() - 32)?;
                CommonEntity::begin(r, h, limits)?
            };
            let r = &mut entity.streams.data;
            let position = [r.bit_double()?, r.bit_double()?, r.bit_double()?];
            r.thickness()?;
            let extrusion = r.extrusion()?;
            r.bit_double()?;
            self.points.push(ExchangePoint {
                position,
                extrusion,
                info: entity.finish()?,
            });
        }
        if !matches!(kind, 42 | 67 | 79) {
            data.restrict(end)?;
            let id = data.handle()?;
            if id.code != 0 || id.value != h {
                return Err(invalid("invalid DWG handle"));
            }
            let mut total = 0;
            loop {
                let n = data.bit_short()? as usize;
                if n == 0 {
                    break;
                }
                total += n;
                if total > limits.max_extended_data_bytes || self.tags.len() >= limits.max_objects {
                    return Err(data.error(ErrorKind::LimitExceeded, "entity metadata"));
                }
                let app = resolved(&mut data, h)?;
                let bytes = self.bytes(&mut data, n, limits)?;
                self.tags.push((h, app, bytes));
            }
            return Ok(());
        }
        let (stop, mut strings) = if modern {
            let (stop, s) = split(&data, end)?;
            (stop, Some(s))
        } else {
            (end, None)
        };
        let mut streams = Streams::with_bounds(data, stop, end, h, limits)?;
        let r = &mut streams.data;
        let reactors = r.bit_long()? as usize;
        if reactors > limits.max_reactors {
            return Err(r.error(ErrorKind::LimitExceeded, "exchange reactors"));
        }
        let no_dictionary = modern && r.bit()?;
        if matches!(version, Version::R2013 | Version::R2018) && r.bit()? {
            return Err(invalid("unsupported object data store"));
        }
        let handles = &mut streams.handles;
        let owner = resolved(handles, h)?;
        let mut name = |r: &mut BitReader<'_>| -> Result<bool> {
            if let Some(s) = &mut strings {
                Ok(unicode(s)? == APP)
            } else {
                Ok(text::read(r, 29)?.as_ascii() == Some(APP))
            }
        };
        match kind {
            67 => {
                if name(r)? && self.app.replace(h).is_some() {
                    return Err(invalid("duplicate FEM APPID"));
                }
            }
            79 => {
                let count = r.bit_long()? as usize;
                let raw = self.bytes(r, count, limits)?;
                self.records.insert(h, (owner, raw));
            }
            42 if owner == 0 => {
                for _ in 0..reactors {
                    resolved(handles, h)?;
                }
                if !no_dictionary {
                    resolved(handles, h)?;
                }
                let count = r.bit_long()? as usize;
                if count > limits.max_objects {
                    return Err(invalid("dictionary entry limit"));
                }
                r.bit_short()?;
                r.byte()?;
                for _ in 0..count {
                    let id = resolved(handles, h)?;
                    if name(r)? && self.root.replace((h, id)).is_some() {
                        return Err(invalid("duplicate FEM dictionary entry"));
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
