use super::*;
use crate::{
    bits::BitReader,
    common::{resolved, Streams},
    object_streams::{split, unicode},
    CadText, Version,
};
#[derive(Default)]
pub(crate) struct Collector {
    meta: Metadata,
    pending: Vec<(u64, u64, Vec<u8>)>,
    size: usize,
}
fn array<const N: usize>(r: &mut BitReader<'_>) -> Result<[u8; N]> {
    let mut a = [0; N];
    for n in &mut a {
        *n = r.byte()?;
    }
    Ok(a)
}
fn tags(
    raw: &[u8],
    x: bool,
    version: Version,
    layers: Option<&BTreeMap<u64, crate::Layer>>,
) -> Result<Vec<Tag>> {
    let mut r = BitReader::new(raw)?;
    let mut out = Vec::new();
    while r.remaining() > 0 {
        let c = if x {
            1000 + u16::from(r.byte()?)
        } else {
            r.u16_le()?
        };
        let ty = kind(c, x)?;
        let v = match ty {
            Kind::Text if c == 1003 => {
                let id = u64::from_le_bytes(array(&mut r)?);
                Value::Text(
                    layers
                        .and_then(|m| m.get(&id))
                        .ok_or_else(|| bad("XDATA layer handle"))?
                        .name
                        .to_utf8()?,
                )
            }
            Kind::Text if c == 1002 => Value::Text(
                match r.byte()? {
                    0 => "{",
                    1 => "}",
                    _ => return Err(bad("XDATA brace")),
                }
                .into(),
            ),
            Kind::Text | Kind::Handle if version == Version::R2000 => {
                let n = if x {
                    usize::from(r.byte()?)
                } else {
                    usize::from(r.u16_le()?)
                };
                let page = if x {
                    r.u16_le()?.swap_bytes()
                } else {
                    u16::from(r.byte()?)
                };
                if n > r.remaining() / 8 {
                    return Err(bad("metadata text length"));
                }
                let bytes = (0..n).map(|_| r.byte()).collect::<Result<_>>()?;
                Value::Text(
                    CadText {
                        bytes,
                        code_page: page,
                    }
                    .to_utf8()?,
                )
            }
            Kind::Text | Kind::Handle => {
                let n = r.u16_le()? as usize;
                if n > r.remaining() / 16 {
                    return Err(bad("metadata UTF-16 length"));
                }
                let units = (0..n).map(|_| r.u16_le()).collect::<Result<Vec<_>>>()?;
                Value::Text(String::from_utf16(&units).map_err(|_| bad("metadata UTF-16"))?)
            }
            Kind::Ref => Value::Ref(if x {
                u64::from_be_bytes(array(&mut r)?)
            } else {
                u64::from_le_bytes(array(&mut r)?)
            }),
            Kind::Point => Value::Point([r.raw_double()?, r.raw_double()?, r.raw_double()?]),
            Kind::Real => Value::Real(r.raw_double()?),
            // Groups 280–289 occupy a single byte in a binary XRECORD.
            Kind::I16 if (280..=289).contains(&c) => Value::I16(i16::from(r.byte()?)),
            Kind::I16 => Value::I16(r.u16_le()? as i16),
            Kind::I32 => Value::I32(r.u32_le()? as i32),
            Kind::I64 => Value::I64(i64::from_le_bytes(array(&mut r)?)),
            Kind::Bool => Value::Bool(r.byte()? != 0),
            Kind::Binary => {
                let n = r.byte()?;
                Value::Binary((0..n).map(|_| r.byte()).collect::<Result<_>>()?)
            }
        };
        // AutoCAD stores arbitrary handles as hex text, including in binary
        // XRECORDs. Only object IDs use the fixed-width integer representation.
        let v = match (ty, v) {
            (Kind::Handle, Value::Text(s)) => Value::Handle(
                u64::from_str_radix(&s, 16).map_err(|_| bad("XRECORD literal handle"))?,
            ),
            (_, v) => v,
        };
        out.push(Tag(c, v))
    }
    validate(&out, x)?;
    Ok(out)
}
impl Collector {
    pub(crate) fn finish(
        mut self,
        version: Version,
        limits: &Limits,
        layers: &BTreeMap<u64, crate::Layer>,
    ) -> Result<Metadata> {
        let m = &mut self.meta;
        for (id, app, raw) in self.pending {
            let Some(name) = m.applications.get(&app) else {
                m.diagnostics
                    .push(format!("XDATA {id:X}: unknown APPID {app:X}"));
                m.opaque.push((id, format!("#{app:X}"), raw));
                continue;
            };
            match tags(&raw, true, version, Some(layers)) {
                Ok(tags) => m.xdata.entry(id).or_default().push(XData {
                    app: name.clone(),
                    tags,
                }),
                Err(e) => {
                    m.diagnostics.push(format!("XDATA {id:X} {name}: {e}"));
                    m.opaque.push((id, name.clone(), raw));
                }
            }
        }
        m.validate_graph(limits)?;
        Ok(self.meta)
    }
    fn bytes(&mut self, r: &mut BitReader<'_>, n: usize, limits: &Limits) -> Result<Vec<u8>> {
        if n > r.remaining() / 8
            || n > limits.max_object_bytes
            || n > limits.max_file_bytes.saturating_sub(self.size)
        {
            return Err(r.error(ErrorKind::LimitExceeded, "metadata size"));
        }
        self.size += n;
        (0..n).map(|_| r.byte()).collect()
    }
    fn collect_eed(&mut self, mut data: BitReader<'_>, h: u64, limits: &Limits) -> Result<()> {
        let mut total = 0;
        loop {
            let n = data.bit_short()? as usize;
            if n == 0 {
                break;
            }
            total += n;
            if total > limits.max_extended_data_bytes || self.pending.len() >= limits.max_objects {
                return Err(data.error(ErrorKind::LimitExceeded, "XDATA size"));
            }
            let app = resolved(&mut data, h)?;
            let bytes = self.bytes(&mut data, n, limits)?;
            self.pending.push((h, app, bytes));
        }
        Ok(())
    }
    pub(crate) fn collect(
        &mut self,
        kind: u16,
        h: u64,
        mut data: BitReader<'_>,
        end: usize,
        (version, code_page): (Version, u16),
        limits: &Limits,
    ) -> Result<()> {
        let modern = version != Version::R2000;
        if !matches!(kind, 42 | 67 | 79) {
            data.restrict(end)?;
            let id = data.handle()?;
            if id.code != 0 || id.value != h {
                return Err(bad("invalid DWG handle"));
            }
            return self.collect_eed(data, h, limits);
        }
        let (stop, mut strings) = if modern {
            let (stop, s) = split(&data, end)?;
            (stop, Some(s))
        } else {
            (end, None)
        };
        let mut streams = Streams::with_bounds(data, stop, end, h, limits)?;
        if let Some(eed) = streams.eed.take() {
            self.collect_eed(eed, h, limits)?;
        }
        let r = &mut streams.data;
        let reactors = r.bit_long()? as usize;
        if reactors > limits.max_reactors {
            return Err(bad("reactor count"));
        }
        let no_dictionary = modern && r.bit()?;
        if matches!(version, Version::R2013 | Version::R2018) && r.bit()? {
            return Err(unsupported("object data store"));
        }
        let handles = &mut streams.handles;
        let owner = resolved(handles, h)?;
        let mut name = |r: &mut BitReader<'_>| -> Result<String> {
            if let Some(s) = &mut strings {
                unicode(s)
            } else {
                crate::text::read(r, code_page)?.to_utf8()
            }
        };
        match kind {
            67 => {
                self.meta.applications.insert(h, name(r)?);
            }
            79 => {
                let count = r.bit_long()? as usize;
                let raw = self.bytes(r, count, limits)?;
                let cloning = r.bit_short()?;
                match tags(&raw, false, version, None) {
                    Ok(tags) => {
                        self.meta.records.insert(
                            h,
                            XRecord {
                                owner,
                                cloning,
                                tags,
                            },
                        );
                    }
                    Err(e) => {
                        self.meta.opaque.push((h, "XRECORD".into(), raw));
                        self.meta.diagnostics.push(format!("XRECORD {h:X}: {e}"))
                    }
                }
            }
            42 => {
                for _ in 0..reactors {
                    resolved(handles, h)?;
                }
                if !no_dictionary {
                    resolved(handles, h)?;
                }
                let n = r.bit_long()? as usize;
                if n > limits.max_objects {
                    return Err(bad("dictionary entries"));
                }
                let cloning = r.bit_short()?;
                let hard = r.byte()? != 0;
                // ODA §20.4.44: consume one name AND one handle per slot.
                // Some files have vacant slots, even between live entries.
                // Only an empty name paired with the explicit null soft owner
                // (one byte 0x20) qualifies. Never infer keys from a paired DXF.
                let mut entries = Vec::new();
                let mut vacant = 0;
                for _ in 0..n {
                    let key = name(r)?;
                    let start = handles.position();
                    let reference = handles.handle()?;
                    if key.is_empty() && reference.code == 2 && handles.position() - start == 8 {
                        vacant += 1;
                        continue;
                    }
                    let target = reference.resolve(h).map_err(|mut e| {
                        e.offset = handles.offset();
                        e
                    })?;
                    if key.is_empty() || target == 0 {
                        return Err(handles
                            .error(ErrorKind::InvalidStructure, "incomplete dictionary entry"));
                    }
                    entries.push((key, target));
                }
                if vacant > 0 {
                    self.meta.diagnostics.push(format!(
                        "DICTIONARY {h:X}: {vacant} of {n} slots have an empty name and null owner reference (0x20); cannot re-encode"
                    ));
                }
                self.meta.dictionaries.insert(
                    h,
                    Dictionary {
                        owner,
                        hard,
                        cloning,
                        entries,
                    },
                );
            }
            _ => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // The sample writer emits CP1251. Switch only the file header to CP1252,
    // keeping the TV bytes (й and é are both E9) and the tag-local pages intact.
    fn change_file_page(data: &mut [u8], page: u16) {
        assert_eq!(&data[0x15..0x19], &6u32.to_le_bytes());
        data[0x13..0x15].copy_from_slice(&page.to_le_bytes());
        let crc = crate::crc::crc16(&data[..79], 0) ^ 0x8461;
        data[79..81].copy_from_slice(&crc.to_le_bytes());
    }

    #[test]
    fn header_page_for_table_and_dictionary_names_and_local_pages_for_payloads() {
        use crate::cad::{self, Format, Writer};
        let limits = Limits::default();
        for mask in [1, 2, 4, 8, 16, 31] {
            let names = |suffix: &str| {
                let bases = ["App", "Root", "Sub", "Key", "Layer"];
                std::array::from_fn::<_, 5, _>(|i| {
                    let end = if mask & (1 << i) == 0 { "" } else { suffix };
                    format!("{}{end}", bases[i])
                })
            };
            let source = names("й");
            let mut w = Writer::default();
            let point = w.add_point(&source[4], 1, [0.; 3]).unwrap();
            let app = w.register_app(&source[0]).unwrap();
            let dir = w
                .ensure_dictionary(None, &[&source[1], &source[2]])
                .unwrap();
            let payload = Value::Text("Текст".into());
            w.put_xrecord(dir, &source[3], vec![Tag(1, payload.clone())])
                .unwrap();
            w.set_xdata(point, &source[0], vec![Tag(1000, payload.clone())])
                .unwrap();
            let out = w.write_with_map(Format::Dwg).unwrap();
            let mut data = out.bytes;
            for (page, suffix) in [(29, "й"), (30, "é")] {
                change_file_page(&mut data, page);
                let doc = cad::read_document(&data, &limits).unwrap();
                let m = doc.metadata.as_ref().unwrap();
                let n = names(suffix);
                assert_eq!(doc.code_page, page);
                assert_eq!(m.applications[&u64::from(out.handles[&app])], n[0]);
                let p = &doc.points[0].info;
                assert_eq!(doc.layers[&p.layer_handle].name.to_utf8().unwrap(), n[4]);
                assert_eq!(
                    m.xdata(p.handle, &n[0]).unwrap(),
                    [Tag(1000, payload.clone())]
                );
                let rec = m.record(m.root.unwrap(), &[&n[1], &n[2], &n[3]]).unwrap();
                assert_eq!(rec.tags, [Tag(1, payload.clone())]);
                for format in [Format::Dwg, Format::Dxf] {
                    let check = doc.preflight(format);
                    if page == 30 {
                        assert!(check.join(" ").contains("Windows-1251"), "{mask} {check:?}");
                        assert!(doc
                            .write_with_map(format)
                            .is_err_and(|e| e.contains("Windows-1251")));
                    } else {
                        assert!(check.is_empty(), "{check:?}");
                        let saved = doc.write_with_map(format).unwrap();
                        let copy = cad::read_document(&saved.bytes, &limits).unwrap();
                        let meta = copy.metadata.unwrap();
                        assert!(meta
                            .record(meta.root.unwrap(), &[&n[1], &n[2], &n[3]])
                            .is_some());
                    }
                }
            }
        }
    }

    #[test]
    fn autocad_ac1015_literal_handles_then_pointer_and_text() {
        // Payload of the neutral XRECORD saved in AutoCAD 2021 as R2000.
        let raw=b"\x40\x01\x04\x00\x1dBEEF\x49\x01\x04\x00\x1dCAFE\x4a\x01\x01\x20\0\0\0\0\0\0\x01\x00\x04\x00\x1dBEEF";
        assert_eq!(
            tags(raw, false, Version::R2000, None).unwrap(),
            [
                Tag(320, Value::Handle(0xBEEF)),
                Tag(329, Value::Handle(0xCAFE)),
                Tag(330, Value::Ref(0x2001)),
                Tag(1, Value::Text("BEEF".into()))
            ]
        );
        let utf16 = b"\x40\x01\x04\x00B\0E\0E\0F\0";
        assert_eq!(
            tags(utf16, false, Version::R2018, None).unwrap(),
            [Tag(320, Value::Handle(0xBEEF))]
        );
    }
}
