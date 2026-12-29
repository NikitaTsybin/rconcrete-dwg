//! Text DXF group pairs, model and block geometry. See Autodesk DXF reference.
//! Unknown entities are counted by name, never guessed from similar fields.
use crate::*;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet};
fn bad(s: &'static str) -> Error {
    Error::new(ErrorKind::InvalidStructure, 0, s)
}
fn limit(s: &'static str) -> Error {
    Error::new(ErrorKind::LimitExceeded, 0, s)
}
fn decode(bytes: &[u8]) -> Result<(Cow<'_, str>, Version, u16)> {
    let b = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    if b.contains(&0) {
        return Err(bad("NUL in text DXF"));
    }
    let mut lines = b.split(|&c| c == b'\n');
    let mut version = Version::R2000;
    let mut page = 30;
    let mut key = &b""[..];
    let mut header = false;
    let mut section = false;
    while let (Some(k), Some(v)) = (lines.next(), lines.next()) {
        let v = v.trim_ascii();
        match k.trim_ascii() {
            b"0" if header => break,
            b"0" => section = v.eq_ignore_ascii_case(b"SECTION"),
            b"2" if section => {
                header = v.eq_ignore_ascii_case(b"HEADER");
                section = false;
            }
            b"9" if header => key = v,
            b"1" if key == b"$ACADVER" => version = crate::detect_version(v)?,
            b"3" if key == b"$DWGCODEPAGE" => {
                page = match v {
                    b"ANSI_1251" => 29,
                    b"ANSI_1252" => 30,
                    b"UTF-8" | b"UTF8" => 65001,
                    _ => 0,
                }
            }
            _ => {}
        }
    }
    if matches!(
        version,
        Version::R2007 | Version::R2010 | Version::R2013 | Version::R2018
    ) || b.len() != bytes.len()
    {
        page = 65001
    }
    let s = if page == 65001 || b.is_ascii() {
        Cow::Borrowed(
            std::str::from_utf8(b)
                .map_err(|_| Error::new(ErrorKind::InvalidEncoding, 0, "invalid UTF-8 DXF"))?,
        )
    } else {
        Cow::Owned(
            CadText {
                bytes: b.to_vec(),
                code_page: page,
            }
            .to_utf8()?,
        )
    };
    Ok((s, version, page))
}
fn number(s: &str) -> Result<f64> {
    s.trim()
        .parse::<f64>()
        .ok()
        .filter(|x| x.is_finite())
        .ok_or(bad("DXF number"))
}
fn integer<T: std::str::FromStr>(s: &str) -> Result<T> {
    s.trim().parse().map_err(|_| bad("DXF integer"))
}
fn handle(s: &str) -> Result<u64> {
    u64::from_str_radix(s.trim(), 16).map_err(|_| bad("DXF handle"))
}
struct Rec<'a> {
    kind: &'a str,
    tags: Vec<(u16, &'a str)>,
}
impl<'a> Rec<'a> {
    fn get(&self, c: u16) -> Option<&'a str> {
        self.tags.iter().find(|t| t.0 == c).map(|t| t.1)
    }
    fn req(&self, c: u16) -> Result<&'a str> {
        self.get(c).ok_or(bad("missing DXF field"))
    }
    fn num(&self, c: u16, d: f64) -> Result<f64> {
        self.get(c).map_or(Ok(d), number)
    }
    fn int<T: std::str::FromStr>(&self, c: u16, d: T) -> Result<T> {
        self.get(c).map_or(Ok(d), integer)
    }
    fn pt(&self, c: u16) -> Result<[f64; 3]> {
        Ok([
            number(self.req(c)?)?,
            number(self.req(c + 10)?)?,
            self.num(c + 20, 0.)?,
        ])
    }
    fn normal(&self) -> Result<[f64; 3]> {
        let n = [self.num(210, 0.)?, self.num(220, 0.)?, self.num(230, 1.)?];
        geometry::Ocs::new(n)?;
        Ok(n)
    }
}
const MODEL: &str = "*model_space";
const PAPER: &str = "*paper_space";
fn empty_block(handle: u64, name: &str) -> Block {
    Block {
        handle,
        name: CadText::from_unicode(name.into()),
        base: [0.; 3],
        is_xref: false,
        overlaid: false,
        xref_path: CadText::from_unicode(String::new()),
        description: CadText::from_unicode(String::new()),
        anonymous: false,
        has_attributes: false,
        begin_entity: 0,
        first_entity: None,
        last_entity: None,
        owned_entities: None,
        end_entity: 0,
        insert_handles: vec![],
        layout_handle: 0,
    }
}
struct Import<'a> {
    d: Drawing,
    limits: &'a Limits,
    next: u64,
    ids: BTreeSet<u64>,
    layers: BTreeMap<String, u64>,
    styles: BTreeMap<String, u64>,
    blocks: BTreeMap<String, u64>,
    current: Option<u64>,
    polyline: Option<LegacyPolyline>,
    vertices: usize,
    text: usize,
    seen_entities: bool,
    pending: Vec<(usize, String)>,
}
impl Import<'_> {
    fn id(&mut self, r: Option<&Rec>) -> Result<u64> {
        let h = if let Some(s) = r.and_then(|r| r.get(5)) {
            handle(s)?
        } else {
            self.next -= 1;
            self.next
        };
        if h == 0 || !self.ids.insert(h) {
            return Err(bad("duplicate or zero DXF handle"));
        }
        Ok(h)
    }
    fn layer(&mut self, name: &str, r: Option<&Rec>) -> Result<u64> {
        let key = name.to_lowercase();
        if let Some(&h) = self.layers.get(&key) {
            if r.is_some() {
                return Err(bad("duplicate DXF layer"));
            }
            return Ok(h);
        }
        let h = self.id(r)?;
        let mut flags = 0;
        let mut c = 7i16;
        let mut rgb = None;
        if let Some(r) = r {
            let f = r.int::<u16>(70, 0)?;
            flags = (f & 1) | ((f & 2) << 1) | ((f & 4) << 1);
            if r.int(290, 1u16)? != 0 {
                flags |= 16
            }
            c = r.int(62, 7)?;
            if !(1..=255).contains(&c.unsigned_abs()) {
                return Err(bad("DXF layer ACI"));
            }
            if c < 0 {
                flags |= 2;
            }
            rgb = r.get(420).map(integer).transpose()?;
        }
        self.layers.insert(key, h);
        self.d.layers.insert(
            h,
            Layer {
                handle: h,
                name: CadText::from_unicode(name.into()),
                flags,
                color_index: c,
                true_color: rgb,
                xref_index: None,
                xref_dependent: None,
                modern_xref_flags: None,
                linetype_handle: 0,
            },
        );
        Ok(h)
    }
    fn block(&mut self, name: &str, record: Option<&Rec>) -> Result<u64> {
        let key = name.to_lowercase();
        if let Some(&h) = self.blocks.get(&key) {
            if record.is_some() {
                return Err(bad("duplicate DXF block record"));
            }
            return Ok(h);
        }
        let h = self.id(record)?;
        self.blocks.insert(key, h);
        Ok(h)
    }
    fn header(&mut self, r: &Rec) -> Result<()> {
        let mut at = 0;
        while at < r.tags.len() {
            let (c, name) = r.tags[at];
            at += 1;
            if c != 9 {
                continue;
            }
            let start = at;
            while at < r.tags.len() && r.tags[at].0 != 9 {
                at += 1
            }
            let v = Rec {
                kind: "VAR",
                tags: r.tags[start..at].to_vec(),
            };
            let h = &mut self.d.header;
            match name.trim() {
                "$INSUNITS" => h.units.insunits = integer(v.req(70)?)?,
                "$LUNITS" => h.linear_format = integer(v.req(70)?)?,
                "$AUNITS" => h.angular_format = integer(v.req(70)?)?,
                "$INSBASE" => h.model_insbase = v.pt(10)?,
                "$EXTMIN" => h.model_extmin = v.pt(10)?,
                "$EXTMAX" => h.model_extmax = v.pt(10)?,
                _ => {}
            }
        }
        Ok(())
    }
    fn record(&mut self, section: &str, r: &Rec) -> Result<()> {
        match (section, r.kind) {
            ("TABLES", "LAYER") => {
                self.layer(r.req(2)?, Some(r))?;
            }
            ("TABLES", "STYLE") => {
                let h = self.id(Some(r))?;
                self.styles.insert(r.req(2)?.to_lowercase(), h);
            }
            ("TABLES", "BLOCK_RECORD") => {
                self.block(r.req(2)?, Some(r))?;
            }
            ("BLOCKS", "BLOCK") => {
                if self.current.is_some() {
                    return Err(bad("nested DXF block"));
                }
                let name = r.req(2)?;
                let h = self.block(name, None)?;
                let begin = self.id(Some(r))?;
                let flags = r.int(70, 0u16)?;
                if self.d.blocks.contains_key(&h) {
                    return Err(bad("duplicate DXF block"));
                }
                self.d.blocks.insert(
                    h,
                    Block {
                        base: r.pt(10)?,
                        is_xref: flags & 4 != 0,
                        overlaid: flags & 8 != 0,
                        xref_path: CadText::from_unicode(r.get(1).unwrap_or("").into()),
                        description: CadText::from_unicode(r.get(4).unwrap_or("").into()),
                        anonymous: flags & 1 != 0,
                        has_attributes: flags & 2 != 0,
                        begin_entity: begin,
                        ..empty_block(h, name)
                    },
                );
                self.current = Some(h);
            }
            ("BLOCKS", "ENDBLK") => {
                let h = self.current.take().ok_or(bad("unmatched DXF ENDBLK"))?;
                let id = self.id(Some(r))?;
                self.d
                    .blocks
                    .get_mut(&h)
                    .ok_or(bad("missing DXF block"))?
                    .end_entity = id;
            }
            ("BLOCKS" | "ENTITIES", _) => {
                let space = if section == "BLOCKS" {
                    EntitySpace::OwnedBy(self.current.ok_or(bad("geometry outside DXF block"))?)
                } else if r.int(67, 0u16)? == 1
                    || r.get(410).is_some_and(|s| !s.eq_ignore_ascii_case("Model"))
                {
                    EntitySpace::Paper
                } else {
                    EntitySpace::Model
                };
                self.entity(space, r)?;
            }
            _ => {}
        }
        Ok(())
    }
    fn entity(&mut self, space: EntitySpace, r: &Rec) -> Result<()> {
        let h = self.id(Some(r))?;
        let layer_handle = self.layer(r.get(8).unwrap_or("0"), None)?;
        let info = EntityInfo {
            handle: h,
            space,
            layer_handle,
            color_index: r.int(62, 256)?,
            true_color: r.get(420).map(integer).transpose()?,
            transparency: r.get(440).map(integer).transpose()?,
            color_book_handle: None,
            shadow_flags: None,
            shadow_handle: None,
            invisible: r.int(60, 0u16)? != 0,
            linetype_scale: r.num(48, 1.)?,
            lineweight: 29,
            previous_entity: None,
            next_entity: None,
        };
        if info.color_index > 256 {
            return Err(bad("DXF color"));
        }
        let thickness = r.num(39, 0.)?;
        let style_handle = self
            .styles
            .get(&r.get(7).unwrap_or("Standard").to_lowercase())
            .copied()
            .unwrap_or(0);
        match r.kind {
            "LINE" => self.d.lines.push(Line {
                handle: h,
                space,
                layer_handle,
                start: r.pt(10)?,
                end: r.pt(11)?,
                extrusion: r.normal()?,
                thickness,
                color_index: info.color_index,
                true_color: info.true_color,
                transparency: info.transparency,
                color_book_handle: None,
                shadow_flags: None,
                shadow_handle: None,
                invisible: info.invisible,
            }),
            "CIRCLE" | "ARC" => {
                let radius = number(r.req(40)?)?;
                if radius <= 0. {
                    return Err(bad("DXF radius"));
                }
                let c = Circle {
                    info,
                    center: r.pt(10)?,
                    radius,
                    thickness,
                    extrusion: r.normal()?,
                };
                if r.kind == "ARC" {
                    self.d.arcs.push(Arc {
                        circle: c,
                        start_angle: number(r.req(50)?)?.to_radians(),
                        end_angle: number(r.req(51)?)?.to_radians(),
                    })
                } else {
                    self.d.circles.push(c)
                }
            }
            "ELLIPSE" => {
                let e = Ellipse {
                    info,
                    center: r.pt(10)?,
                    major: r.pt(11)?,
                    extrusion: r.normal()?,
                    ratio: number(r.req(40)?)?,
                    start: r.num(41, 0.)?,
                    end: r.num(42, std::f64::consts::TAU)?,
                };
                if !(e.ratio > 0. && e.ratio <= 1.) {
                    return Err(bad("DXF ellipse ratio"));
                }
                e.minor()?;
                self.d.ellipses.push(e)
            }
            "POLYLINE" if r.int(70, 0u16)? & (16 | 64) == 0 => {
                let flags = r.int(70, 0u16)?;
                self.polyline = Some(LegacyPolyline {
                    info,
                    is_3d: flags & 8 != 0,
                    flags,
                    curve_type: r.int(75, 0)?,
                    start_width: r.num(40, 0.)?,
                    end_width: r.num(41, 0.)?,
                    thickness,
                    elevation: r.num(30, 0.)?,
                    extrusion: r.normal()?,
                    first_vertex: 0,
                    last_vertex: 0,
                    seqend_handle: 0,
                    vertex_handles: vec![],
                    counted_vertices: true,
                })
            }
            "VERTEX" if self.polyline.is_some() => {
                let p = self.polyline.as_mut().ok_or(bad("orphan DXF vertex"))?;
                if self.vertices >= self.limits.max_vertices {
                    return Err(limit("DXF vertices"));
                }
                self.vertices += 1;
                if p.vertex_handles.is_empty() {
                    p.first_vertex = h
                }
                p.last_vertex = h;
                let mut info = info;
                info.space = EntitySpace::OwnedBy(p.info.handle);
                info.previous_entity = p.vertex_handles.last().copied();
                if let Some(prev) = p
                    .vertex_handles
                    .last()
                    .and_then(|k| self.d.vertices.get_mut(k))
                {
                    prev.info.next_entity = Some(h)
                }
                p.vertex_handles.push(h);
                self.d.vertices.insert(
                    h,
                    LegacyVertex {
                        info,
                        is_3d: p.is_3d,
                        flags: r.int(70, 0)?,
                        point: r.pt(10)?,
                        start_width: r.num(40, 0.)?,
                        end_width: r.num(41, 0.)?,
                        bulge: r.num(42, 0.)?,
                        tangent: r.num(50, 0.)?.to_radians(),
                        vertex_id: r.get(91).map(integer).transpose()?,
                    },
                );
            }
            "SEQEND" if self.polyline.is_some() => {
                let mut p = self.polyline.take().ok_or(bad("orphan DXF SEQEND"))?;
                if p.vertex_handles.len() < 2 {
                    return Err(bad("short DXF POLYLINE"));
                }
                let mut info = info;
                info.space = EntitySpace::OwnedBy(p.info.handle);
                self.d.seqends.insert(h, info);
                p.seqend_handle = h;
                self.d.legacy_polylines.push(p);
            }
            "LWPOLYLINE" => {
                let count = r.int::<usize>(90, 0)?;
                if count < 2 {
                    return Err(bad("DXF vertices"));
                }
                if count > self.limits.max_vertices - self.vertices {
                    return Err(limit("DXF vertices"));
                }
                let mut vertices = Vec::<Vertex>::new();
                let mut y = false;
                for &(c, s) in &r.tags {
                    if c == 10 {
                        if y || vertices.len() >= count {
                            return Err(bad("DXF vertex order"));
                        }
                        y = true;
                        vertices.push(Vertex {
                            point: [number(s)?, 0.],
                            bulge: 0.,
                            start_width: 0.,
                            end_width: 0.,
                            vertex_id: None,
                        });
                    } else if matches!(c, 20 | 40 | 41 | 42 | 91) {
                        let v = vertices.last_mut().ok_or(bad("DXF vertex before X"))?;
                        match c {
                            20 if y => {
                                v.point[1] = number(s)?;
                                y = false
                            }
                            40 => v.start_width = number(s)?,
                            41 => v.end_width = number(s)?,
                            42 => v.bulge = number(s)?,
                            91 => v.vertex_id = Some(integer(s)?),
                            _ => return Err(bad("duplicate DXF vertex Y")),
                        }
                    }
                }
                if y || vertices.len() != count {
                    return Err(bad("DXF vertex count"));
                }
                self.vertices += count;
                let flags = r.int(70, 0u16)?;
                let flags = ((flags & 1) << 9) | ((flags & 128) << 1);
                self.d.polylines.push(LwPolyline {
                    info,
                    flags,
                    constant_width: r.num(43, 0.)?,
                    elevation: r.num(38, 0.)?,
                    thickness,
                    extrusion: r.normal()?,
                    vertices,
                });
            }
            "TEXT" | "MTEXT" => {
                let mut value = String::new();
                if r.kind == "MTEXT" {
                    for &(_, s) in r.tags.iter().filter(|t| t.0 == 3) {
                        value.push_str(s)
                    }
                }
                value.push_str(r.req(1)?);
                if value.len() > self.limits.max_text_bytes - self.text {
                    return Err(limit("DXF text"));
                }
                self.text += value.len();
                let text = CadText::from_unicode(value);
                let height = number(r.req(40)?)?;
                if height <= 0. {
                    return Err(bad("DXF text height"));
                }
                let insertion = r.pt(10)?;
                let extrusion = r.normal()?;
                if r.kind == "MTEXT" {
                    let attachment = r.int(71, 1u16)?;
                    let direction = r.int(72, 1u16)?;
                    let rectangle_width = r.num(41, 0.)?;
                    let line_spacing_factor = r.num(44, 1.)?;
                    let line_spacing_style = r.int(73, 1u16)?;
                    let last = r.tags.iter().rev().find(|t| t.0 == 11 || t.0 == 50);
                    let x_axis = match last {
                        Some((11, _)) => r.pt(11)?,
                        _ => {
                            let (sn, cs) = r.num(50, 0.)?.to_radians().sin_cos();
                            [cs, sn, 0.]
                        }
                    };
                    if !(1..=9).contains(&attachment)
                        || ![1, 3, 5].contains(&direction)
                        || rectangle_width < 0.
                        || x_axis == [0.; 3]
                        || line_spacing_factor <= 0.
                        || ![1, 2].contains(&line_spacing_style)
                    {
                        return Err(bad("DXF MTEXT geometry"));
                    }
                    let flags = r.get(90).map(integer).transpose()?;
                    if flags.unwrap_or(0) != 0 {
                        *self
                            .d
                            .skipped_features
                            .entry("DXF MTEXT background".into())
                            .or_default() += 1;
                    }
                    self.d.mtexts.push(MText {
                        info,
                        insertion,
                        extrusion,
                        x_axis,
                        rectangle_width,
                        rectangle_height: None,
                        height,
                        attachment,
                        direction,
                        extents_height: r.num(43, 0.)?,
                        extents_width: r.num(42, 0.)?,
                        text,
                        style_handle,
                        line_spacing_style,
                        line_spacing_factor,
                        unknown_bit: false,
                        background_flags: flags,
                        background: None,
                        r2018_layout: None,
                    });
                } else {
                    let [x, y, z] = insertion;
                    self.d.texts.push(Text {
                        info,
                        data_flags: 0,
                        elevation: z,
                        insertion: [x, y],
                        alignment: [r.num(11, x)?, r.num(21, y)?],
                        extrusion,
                        thickness,
                        oblique: r.num(51, 0.)?.to_radians(),
                        rotation: r.num(50, 0.)?.to_radians(),
                        height,
                        width_factor: r.num(41, 1.)?,
                        text,
                        generation: r.int(71, 0)?,
                        horizontal: r.int(72, 0)?,
                        vertical: r.int(73, 0)?,
                        style_handle,
                    });
                }
            }
            "INSERT" => {
                let rows = r.int(71, 1usize)?;
                let columns = r.int(70, 1usize)?;
                if rows == 0 || columns == 0 || rows > self.limits.max_instances / columns {
                    return Err(limit("DXF INSERT array"));
                }
                self.pending
                    .push((self.d.inserts.len(), r.req(2)?.to_lowercase()));
                self.d.inserts.push(Insert {
                    info,
                    block_handle: 0,
                    position: r.pt(10)?,
                    scale: [r.num(41, 1.)?, r.num(42, 1.)?, r.num(43, 1.)?],
                    rotation: r.num(50, 0.)?.to_radians(),
                    extrusion: r.normal()?,
                    attributes: None,
                    columns,
                    rows,
                    column_spacing: r.num(44, 0.)?,
                    row_spacing: r.num(45, 0.)?,
                });
            }
            _ => {
                *self
                    .d
                    .skipped_features
                    .entry(format!("DXF {}", r.kind))
                    .or_default() += 1;
            }
        }
        Ok(())
    }
}
pub(super) fn read(bytes: &[u8], limits: &Limits) -> Result<Drawing> {
    let (text, version, code_page) = decode(bytes)?;
    let d = Drawing {
        version,
        code_page,
        header: HeaderVariables {
            units: Units { insunits: 0 },
            linear_format: 2,
            angular_format: 0,
            modelspace_handle: 0,
            paperspace_handle: 0,
            model_insbase: [0.; 3],
            model_extmin: [0.; 3],
            model_extmax: [0.; 3],
            opaque_suffix_bits: 0,
        },
        layers: BTreeMap::new(),
        blocks: BTreeMap::new(),
        inserts: vec![],
        sections: vec![],
        object_count: 0,
        lines: vec![],
        texts: vec![],
        mtexts: vec![],
        ellipses: vec![],
        hatches: vec![],
        arcs: vec![],
        circles: vec![],
        polylines: vec![],
        legacy_polylines: vec![],
        vertices: BTreeMap::new(),
        seqends: BTreeMap::new(),
        skipped_object_types: BTreeMap::new(),
        skipped_features: BTreeMap::new(),
    };
    let mut p = Import {
        d,
        limits,
        next: u64::MAX,
        ids: BTreeSet::new(),
        layers: BTreeMap::new(),
        styles: BTreeMap::new(),
        blocks: BTreeMap::new(),
        current: None,
        polyline: None,
        vertices: 0,
        text: 0,
        seen_entities: false,
        pending: Vec::new(),
    };
    let mut lines = text.trim().lines();
    let mut section = String::new();
    let mut rec = Rec {
        kind: "",
        tags: vec![],
    };
    let mut size = 0usize;
    loop {
        let pair = match lines.next() {
            Some(code) => Some((
                integer::<u16>(code)?,
                lines.next().ok_or(bad("truncated DXF pair"))?,
            )),
            None => None,
        };
        if let Some((c, s)) = pair {
            if c == 999 {
                continue;
            }
            if c != 0 {
                if rec.kind.is_empty() {
                    return Err(bad("DXF tag before section"));
                }
                size = size.saturating_add(s.len() + std::mem::size_of::<(u16, &str)>());
                if size > limits.max_object_bytes {
                    return Err(limit("DXF record"));
                }
                rec.tags.push((c, s));
                continue;
            }
        }
        if p.polyline.is_some() && !matches!(rec.kind, "VERTEX" | "SEQEND") {
            return Err(bad("missing DXF POLYLINE terminator"));
        }
        match rec.kind {
            "" => {}
            "EOF" => {
                if pair.is_some() || !rec.tags.is_empty() || !section.is_empty() || !p.seen_entities
                {
                    return Err(bad("DXF terminator"));
                }
                break;
            }
            "SECTION" => {
                if !section.is_empty() {
                    return Err(bad("nested DXF section"));
                }
                section = rec.req(2)?.trim().to_ascii_uppercase();
                if section == "HEADER" {
                    p.header(&rec)?
                }
                if section == "ENTITIES" && std::mem::replace(&mut p.seen_entities, true) {
                    return Err(bad("duplicate ENTITIES"));
                }
            }
            "ENDSEC" => {
                if section.is_empty() || p.current.is_some() {
                    return Err(bad("DXF ENDSEC"));
                }
                section.clear();
            }
            _ => {
                if section.is_empty() {
                    return Err(bad("record outside DXF section"));
                }
                if p.d.object_count >= limits.max_objects {
                    return Err(limit("DXF objects"));
                }
                p.d.object_count += 1;
                p.record(&section, &rec)?;
            }
        }
        let kind = pair.ok_or(bad("missing DXF EOF"))?.1.trim();
        if kind.is_empty() || kind.len() > 255 {
            return Err(bad("DXF record name"));
        }
        rec.kind = kind;
        rec.tags.clear();
        size = 0;
    }
    p.d.header.modelspace_handle = p.block(MODEL, None)?;
    p.d.header.paperspace_handle = p.block(PAPER, None)?;
    // A minimal DXF may omit the BLOCKS section entirely. Model-space
    // entities still belong to an implicit root used by modelspace_instances.
    for (h, name) in [
        (p.d.header.modelspace_handle, "*Model_Space"),
        (p.d.header.paperspace_handle, "*Paper_Space"),
    ] {
        p.d.blocks.entry(h).or_insert_with(|| empty_block(h, name));
    }
    p.layer("0", None)?;
    for (i, key) in p.pending {
        let h = *p.blocks.get(&key).ok_or(bad("undefined DXF INSERT"))?;
        let ins = &mut p.d.inserts[i];
        ins.block_handle = h;
        let block = p.d.blocks.get_mut(&h).ok_or(bad("missing DXF block"))?;
        block.insert_handles.push(ins.info.handle);
    }
    Ok(p.d)
}
