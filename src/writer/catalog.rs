//! Named STYLE / DIMSTYLE tables shared by the R2000 encoders. All handles
//! assigned here belong to the destination database, never to the source file.
use super::{ascii::Out, control, cp1251, symbol, Bits, DwgWriter, Records, Result, Shape};
use crate::{
    sheets::Sheets,
    styles::{DimStyle, Value},
    text_style::TextStyle,
};
use std::collections::{BTreeMap, BTreeSet};

const ACAD: u32 = 42;
const ARC: u32 = 0xf01;
const FILL: u32 = 0xf02;
const ANNO: u32 = 0xf03;
const EXTENSIONS: [(u32, &str); 3] = [
    (ARC, "ACAD_DSTYLE_DIMARC_LENGTH_SYMBOL"),
    (FILL, "ACAD_DSTYLE_DIMTEXT_FILL"),
    (ANNO, "AcadAnnotative"),
];

#[derive(Default)]
pub(super) struct Catalog {
    pub texts: BTreeMap<String, TextStyle>,
    pub dims: BTreeMap<String, DimStyle>,
    pub arrows: BTreeMap<String, (u32, Vec<Shape>)>,
    annotated: BTreeSet<u32>,
    used: usize,
}
#[derive(Clone, Debug)]
pub(super) struct Reference {
    pub id: u32,
    pub name: String,
}
impl Default for Reference {
    fn default() -> Self {
        Self {
            id: 41,
            name: "Standard".to_owned(),
        }
    }
}

fn field(text: &str) -> Result<()> {
    if text.len() > 1020 || text.chars().any(|c| c.is_control()) || cp1251(text)?.len() > 255 {
        return Err("Invalid or oversized R2000 style string".into());
    }
    Ok(())
}
fn key(name: &str) -> Result<String> {
    field(name)?;
    if name.is_empty()
        || name.trim() != name
        || name.contains([
            '<', '>', '/', '\\', '"', ':', ';', '?', '*', '|', '=', ',', '\x60',
        ])
    {
        return Err(format!("Invalid style name {name:?}"));
    }
    Ok(crate::metadata::name_key(name))
}

impl TextStyle {
    /// Start a regular horizontal STYLE. Set truetype for family and font traits.
    pub fn new(name: impl Into<String>, file: impl Into<String>) -> Self {
        Self {
            handle: 0,
            name: name.into(),
            font_file: file.into(),
            big_font: String::new(),
            truetype: None,
            shape: false,
            vertical: false,
            fixed_height: 0.,
            width_factor: 1.,
            oblique: 0.,
            generation: 0,
            last_height: 2.5,
        }
    }
}
impl DimStyle {
    /// New metric style. Numeric keys in variables are DXF DIMSTYLE codes.
    pub fn new(name: impl Into<String>) -> Self {
        let mut variables = BTreeMap::new();
        for c in [3, 4] {
            variables.insert(c, Value::Text(String::new()));
        }
        for c in (40..=48).chain(140..=148) {
            variables.insert(
                c,
                Value::Real(match c {
                    40 | 144 | 146 => 1.,
                    41 | 140 | 141 => 2.5,
                    42 | 147 => 0.625,
                    43 => 3.75,
                    44 => 1.25,
                    143 => 25.4,
                    _ => 0.,
                }),
            );
        }
        for c in (71..=76).chain([170, 172, 173, 174, 175, 281, 282, 288]) {
            variables.insert(c, Value::Flag(matches!(c, 172)));
        }
        for c in (77..=79)
            .chain([171, 179])
            .chain(271..=280)
            .chain(283..=286)
            .chain([289, 371, 372])
        {
            variables.insert(
                c,
                Value::Short(match c {
                    77 => 1,
                    78 => 8,
                    79 | 171 | 289 => 3,
                    179 | 271 | 272 | 273 | 274 | 277 => 2,
                    278 => 44,
                    284 => 8,
                    371 | 372 => -2,
                    _ => 0,
                }),
            );
        }
        for c in 176..=178 {
            variables.insert(
                c,
                Value::Color(crate::styles::Color {
                    index: 0,
                    packed: None,
                    name: None,
                    book: None,
                }),
            );
        }
        Self {
            handle: 0,
            name: name.into(),
            variables,
            fixed_extension: None,
            text_direction: None,
            alternate_zero_factor: None,
            alternate_zero_suffix: None,
            zero_factor: None,
            zero_suffix: None,
        }
    }
}

impl DwgWriter {
    /// Register before writing labels. The handle in the input is ignored.
    pub fn add_text_style(&mut self, style: TextStyle) -> Result<()> {
        self.catalog.text(style, false)
    }
    /// Resolve DIMTXSTY and arrows by name. Arrow order is leader, common,
    /// first and second. None means the default closed filled arrow.
    pub fn add_dim_style(
        &mut self,
        style: DimStyle,
        text_style: &str,
        arrows: [Option<&str>; 4],
    ) -> Result<()> {
        self.catalog.dim(style, text_style, arrows, false)
    }
    /// Import an entire set atomically. Use on a new writer. The source must
    /// retain its named text styles and arrow blocks (read_sheets).
    pub fn import_styles(&mut self, source: &Sheets) -> Result<()> {
        if !self.items.is_empty() || !self.catalog.texts.is_empty() || !self.catalog.dims.is_empty()
        {
            return Err("Import styles before adding drawing content".into());
        }
        let mut cat = Catalog::default();
        let meta = &source.scene.metadata;
        let annotated = |h: &u64| {
            meta.annotative_apps
                .get(h)
                .and_then(|a| meta.applications.get(a))
                .is_some_and(|a| a.eq_ignore_ascii_case("AcadAnnotative"))
        };
        for (h, t) in &source.records.text_styles {
            cat.text(
                t.clone(),
                source
                    .records
                    .annotative_apps
                    .get(h)
                    .and_then(|a| meta.applications.get(a))
                    .is_some_and(|a| a.eq_ignore_ascii_case("AcadAnnotative")),
            )?;
        }
        for (h, d) in &meta.styles {
            let mut names: [Option<String>; 4] = Default::default();
            let Some(Value::Handle(id)) = d.variables.get(&340) else {
                return Err("Missing DIMTXSTY reference".into());
            };
            let text = source
                .records
                .text_styles
                .get(id)
                .ok_or("Unknown DIMTXSTY")?;
            for (i, dst) in names.iter_mut().enumerate() {
                if let Some(Value::Handle(h)) = d.variables.get(&(341 + i as u16)) {
                    if *h != 0 {
                        *dst = Some(
                            source
                                .scene
                                .drawing
                                .blocks
                                .get(h)
                                .ok_or("Missing arrow block")?
                                .name
                                .to_utf8()
                                .map_err(|e| e.to_string())?,
                        );
                    }
                }
            }
            cat.dim(
                d.clone(),
                &text.name,
                names.each_ref().map(|n| n.as_deref()),
                annotated(h),
            )?;
        }
        self.catalog = cat;
        Ok(())
    }
}
impl Catalog {
    pub fn first_layer(&self) -> usize {
        0x2000 + self.used
    }
    fn allocate(&mut self, n: usize) -> u32 {
        let id = self.first_layer();
        self.used += n;
        id as u32
    }
    pub fn text_ref(&self, name: &str) -> Result<Reference> {
        match self.texts.get(&crate::metadata::name_key(name)) {
            Some(t) => Ok(Reference {
                id: t.handle as u32,
                name: t.name.clone(),
            }),
            None if name.eq_ignore_ascii_case("Standard") => Ok(Reference::default()),
            _ => Err(format!("Unknown text style {name}")),
        }
    }
    fn text(&mut self, mut s: TextStyle, anno: bool) -> Result<()> {
        let k = key(&s.name)?;
        if self.texts.len() >= 32766 || self.texts.contains_key(&k) {
            return Err("Duplicate text style or table full".into());
        }
        field(&s.font_file)?;
        field(&s.big_font)?;
        if s.font_file.is_empty()
            || s.shape
            || s.generation & !6 != 0
            || ![s.width_factor, s.fixed_height, s.last_height, s.oblique]
                .into_iter()
                .all(f64::is_finite)
            || s.fixed_height < 0.
            || s.last_height < 0.
            || !(0.01..=100.).contains(&s.width_factor)
            || s.oblique.abs() > 85f64.to_radians()
        {
            return Err(format!("Invalid or unsupported text style {}", s.name));
        }
        if let Some(f) = &mut s.truetype {
            field(&f.family)?;
            if f.family.is_empty() {
                return Err("Empty font family".into());
            }
            f.application = ACAD as u64;
        }
        let id = if k == "standard" {
            41
        } else {
            self.allocate(1)
        };
        s.handle = id as u64;
        if anno {
            self.annotated.insert(id);
        }
        self.texts.insert(k, s);
        Ok(())
    }
    fn arrow(&mut self, name: &str) -> u32 {
        if let Some((id, _)) = self.arrows.get(name) {
            return *id;
        }
        let lines = if name == "_Oblique" {
            vec![Shape::Line([-0.5, -0.5, 0.], [0.5, 0.5, 0.])]
        } else {
            let y = 15f64.to_radians().tan();
            [y, -y, 0.]
                .into_iter()
                .map(|dy| Shape::Line([0.; 3], [-1., dy, 0.]))
                .collect()
        };
        let id = self.allocate(3 + lines.len());
        self.arrows.insert(name.to_string(), (id, lines));
        id
    }
    fn dim(
        &mut self,
        mut s: DimStyle,
        text: &str,
        arrows: [Option<&str>; 4],
        anno: bool,
    ) -> Result<()> {
        let k = key(&s.name)?;
        if self.dims.len() >= 32766 || self.dims.contains_key(&k) {
            return Err("Duplicate dimension style or table full".into());
        }
        let t = self.text_ref(text)?;
        let mut arrows = arrows;
        for value in arrows.iter_mut().flatten() {
            *value = ["_Oblique", "_Open30"]
                .into_iter()
                .find(|name| crate::metadata::same_name(value, name))
                .ok_or("Unsupported arrow block")?;
        }
        validate_dim(&s)?;
        s.variables.insert(340, Value::Handle(t.id.into()));
        for (i, name) in arrows.into_iter().enumerate() {
            let id = name.map_or(0, |n| self.arrow(n));
            s.variables.insert(341 + i as u16, Value::Handle(id.into()));
        }
        let id = if k == "standard" {
            43
        } else {
            self.allocate(1)
        };
        s.handle = id.into();
        if anno {
            self.annotated.insert(id);
        }
        self.dims.insert(k, s);
        Ok(())
    }
    pub fn arrow_shapes(&self) -> impl Iterator<Item = (usize, &str, &[Shape])> + Clone {
        self.arrows
            .iter()
            .map(|(n, (i, p))| (*i as usize, n.as_str(), p.as_slice()))
    }
}

fn aci(v: &crate::styles::Color) -> Result<u16> {
    let n = match v.packed {
        None => v.index,
        Some(p) => match p >> 24 {
            0xc0 => 256,
            0xc1 => 0,
            0xc3 => (p & 0xffff) as u16,
            _ => return Err("R2000 requires indexed dimension colors".into()),
        },
    };
    if n > 256 {
        return Err("Invalid ACI".into());
    }
    Ok(n)
}
fn short(s: &DimStyle, c: u16) -> i16 {
    match s.variables.get(&c) {
        Some(Value::Short(x)) => *x,
        _ => 0,
    }
}
fn validate_dim(s: &DimStyle) -> Result<()> {
    let base = DimStyle::new("");
    for (c, v) in &base.variables {
        let Some(a) = s.variables.get(c) else {
            return Err(format!("Missing DIMSTYLE field {c}"));
        };
        match (v, a) {
            (Value::Real(_), Value::Real(x)) if x.is_finite() => (),
            (Value::Short(_), Value::Short(_)) | (Value::Flag(_), Value::Flag(_)) => (),
            (Value::Text(_), Value::Text(t)) => field(t)?,
            (Value::Color(_), Value::Color(t)) => {
                aci(t)?;
            }
            _ => return Err(format!("Invalid DIMSTYLE field {c}")),
        }
    }
    for (&c, v) in &s.variables {
        if base.variables.contains_key(&c) {
            continue;
        }
        // Never silently ignore an unknown field. Non-R2000 values below are
        // either remapped handles, supported XDATA or inactive defaults.
        match (c, v) {
            (340..=344, Value::Handle(_))
            | (345..=347, Value::Handle(0))
            | (69, Value::Short(0..=1))
            | (90, Value::Short(0..=2))
            | (290 | 295, Value::Flag(false)) => (),
            (49, Value::Real(x)) if x.is_finite() => (),
            (50, Value::Real(x)) if (*x - std::f64::consts::FRAC_PI_4).abs() < 1e-12 => (),
            (70, Value::Color(x)) if aci(x)? == 0 => (),
            _ => return Err(format!("Unsupported DIMSTYLE field {c} in {}", s.name)),
        }
    }
    if s.real(140).unwrap() <= 0.
        || s.real(40).unwrap() < 0.
        || s.real(45).unwrap() < 0.
        || s.real(144) == Some(0.)
        || !(0..=8).contains(&short(s, 271))
        || !(-1..=8).contains(&short(s, 179))
        || !(0..=2).contains(&short(s, 279))
        || [41, 42, 44, 142]
            .iter()
            .any(|&c| s.real(c).is_some_and(|x| x < 0.))
        || s.fixed_extension == Some(true)
        || s.text_direction == Some(true)
        || s.zero_suffix.as_ref().is_some_and(|v| !v.is_empty())
        || s.alternate_zero_suffix
            .as_ref()
            .is_some_and(|v| !v.is_empty())
    {
        return Err(format!("Unsupported R2000 DIMSTYLE settings in {}", s.name));
    }
    Ok(())
}
// R2000 encodes the annotation flag, dimension text fill and arc symbol in
// separate registered application records. Keep one list of typed group tags.
#[derive(Clone)]
pub(super) enum Tag {
    Text(String),
    Short(i16),
    Long(u32),
    Real(f64),
    Brace(bool),
    Binary(Vec<u8>),
}
pub(super) fn eed(b: &mut Bits, app: u32, tags: &[Tag]) -> Result<()> {
    let mut bytes = Vec::new();
    for tag in tags {
        match tag {
            Tag::Text(s) => {
                field(s)?;
                let v = cp1251(s)?;
                bytes.extend([0, v.len() as u8, 0, 29]);
                bytes.extend(v);
            }
            Tag::Short(x) => {
                bytes.push(70);
                bytes.extend(x.to_le_bytes());
            }
            Tag::Real(x) => {
                bytes.push(40);
                bytes.extend(x.to_le_bytes());
            }
            Tag::Long(x) => {
                bytes.push(71);
                bytes.extend(x.to_le_bytes());
            }
            Tag::Brace(end) => bytes.extend([2, *end as u8]),
            Tag::Binary(v) => {
                bytes.extend([4, v.len() as u8]);
                bytes.extend(v);
            }
        }
    }
    if bytes.len() > 16384 {
        return Err("Style XDATA exceeds 16 KiB".into());
    }
    b.bs(bytes.len() as u16);
    b.handle(5, app);
    b.raw(&bytes);
    Ok(())
}
pub(super) fn xdata(d: &mut Out, app: &str, tags: &[Tag]) -> Result<()> {
    d.pair(1001, app);
    for tag in tags {
        match tag {
            Tag::Text(s) => d.string(1000, s)?,
            Tag::Short(n) => d.pair(1070, n),
            Tag::Long(n) => d.pair(1071, *n as i32),
            Tag::Brace(v) => d.pair(1002, if *v { "}" } else { "{" }),
            Tag::Real(n) => d.pair(1040, n),
            Tag::Binary(v) => d.pair(
                1004,
                v.iter().map(|b| format!("{b:02X}")).collect::<String>(),
            ),
        }
    }
    Ok(())
}
fn app_name(id: u32) -> &'static str {
    match id {
        ACAD => "ACAD",
        ARC => EXTENSIONS[0].1,
        FILL => EXTENSIONS[1].1,
        _ => EXTENSIONS[2].1,
    }
}
type Extras = Vec<(u32, Vec<Tag>)>;
impl Catalog {
    fn extras(&self, id: u32, t: Option<&TextStyle>, s: Option<&DimStyle>) -> Extras {
        use Tag::*;
        let mut out = vec![];
        if let Some(tt) = t.and_then(|t| t.truetype.as_ref()) {
            out.push((ACAD, vec![Text(tt.family.clone()), Long(tt.flags)]));
        }
        if self.annotated.contains(&id) {
            out.push((
                ANNO,
                vec![
                    Text("AnnotativeData".into()),
                    Brace(false),
                    Short(1),
                    Short(1),
                    Brace(true),
                ],
            ));
        }
        if let Some(s) = s {
            if short(s, 90) != 0 {
                out.push((ARC, vec![Short(379), Short(short(s, 90))]));
            }
            if short(s, 69) == 1 {
                // Version 1 AcCmColor record, ByBlock. DIMTFILL=1 uses drawing background.
                let mut color = vec![0; 24];
                color[0] = 24;
                color[4] = 1;
                color[11] = 0xc1;
                out.push((FILL, vec![Short(376), Short(1), Short(377), Binary(color)]));
            }
        }
        out
    }
    pub fn apps(&self) -> Vec<(u32, &'static str)> {
        EXTENSIONS
            .into_iter()
            .filter(|(id, _)| match *id {
                ANNO => !self.annotated.is_empty(),
                ARC => self.dims.values().any(|d| short(d, 90) != 0),
                _ => self.dims.values().any(|d| short(d, 69) == 1),
            })
            .collect()
    }
    pub fn binary(&self, out: &mut Records, extra: &[(u32, &str)]) -> Result<()> {
        let mut apps = vec![42, 102, 221, 222];
        for (h, n) in self.apps().into_iter().chain(extra.iter().copied()) {
            let mut b = symbol(67, h, n)?;
            b.byte(0);
            b.owner(3);
            b.handle(5, 0);
            out.insert(h, b.record()?);
            apps.push(h);
        }
        if apps.len() > 4 {
            out.insert(3, control(66, 3, &apps)?);
        }
        if !self.texts.is_empty() {
            let mut ids = vec![41];
            for t in self.texts.values() {
                let id = t.handle as u32;
                if id != 41 {
                    ids.push(id)
                }
                let mut b = start(53, id, &t.name, self.extras(id, Some(t), None))?;
                b.put(0, 1);
                b.put(t.vertical as u8, 1);
                b.bd(t.fixed_height);
                b.bd(t.width_factor);
                b.bd(t.oblique);
                b.byte(t.generation);
                b.bd(t.last_height);
                b.tv(&t.font_file)?;
                b.tv(&t.big_font)?;
                b.owner(5);
                b.handle(5, 0);
                out.insert(id, b.record()?);
            }
            out.insert(5, control(52, 5, &ids)?);
        }
        if !self.dims.is_empty() {
            let mut ids = vec![43];
            for s in self.dims.values() {
                let id = s.handle as u32;
                if id != 43 {
                    ids.push(id)
                }
                let mut b = start(69, id, &s.name, self.extras(id, None, Some(s)))?;
                for (c, v) in wire_fields(s) {
                    if (340..=344).contains(&c) {
                        continue;
                    }
                    match v {
                        Value::Text(t) => b.tv(t)?,
                        Value::Short(x) => b.bs(*x as u16),
                        Value::Real(x) => b.bd(*x),
                        Value::Flag(x) => b.put(*x as u8, 1),
                        Value::Color(x) => b.bs(aci(x)?),
                        _ => return Err(format!("Unexpected DIMSTYLE value {c}")),
                    }
                }
                b.put(0, 1);
                b.owner(4);
                b.handle(5, 0);
                for c in 340..=344 {
                    if let Value::Handle(h) = s.variables[&c] {
                        b.handle(5, h as u32);
                    }
                }
                out.insert(id, b.record()?);
            }
            let mut b = Bits::object(68, 4);
            b.bl(ids.len());
            b.byte(0);
            b.owner(0);
            for h in ids {
                b.handle(2, h);
            }
            out.insert(4, b.record()?);
        }
        Ok(())
    }
    pub fn text_table(&self, d: &mut Out) -> Result<()> {
        let count = self.texts.len() + usize::from(!self.texts.contains_key("standard"));
        d.table("STYLE", 2, count);
        let mut standard = TextStyle::new("Standard", "txt");
        standard.handle = 41;
        let fallback = (!self.texts.contains_key("standard")).then_some(&standard);
        for t in fallback.into_iter().chain(self.texts.values()) {
            d.symbol(
                "STYLE",
                t.handle as usize,
                2,
                "AcDbTextStyleTableRecord",
                &t.name,
            )?;
            d.pair(70, u8::from(t.vertical) * 4);
            d.pair(40, t.fixed_height);
            d.pair(41, t.width_factor);
            d.pair(50, t.oblique.to_degrees());
            d.pair(71, t.generation);
            d.pair(42, t.last_height);
            d.string(3, &t.font_file)?;
            d.string(4, &t.big_font)?;
            for (id, tags) in self.extras(t.handle as u32, Some(t), None) {
                xdata(d, app_name(id), &tags)?;
            }
        }
        d.pair(0, "ENDTAB");
        Ok(())
    }
    pub fn dim_table(&self, d: &mut Out, has_dimensions: bool) -> Result<()> {
        let mut standard = DimStyle::new("Standard");
        standard.handle = 43;
        standard.variables.insert(340, Value::Handle(41));
        let fallback = (!self.dims.contains_key("standard")
            && (has_dimensions || !self.dims.is_empty()))
        .then_some(&standard);
        let n = self.dims.len() + usize::from(fallback.is_some());
        d.table("DIMSTYLE", 4, n);
        d.pair(100, "AcDbDimStyleTable");
        d.pair(71, n);
        for s in fallback.into_iter().chain(self.dims.values()) {
            d.pair(0, "DIMSTYLE");
            d.pair(105, format_args!("{:X}", s.handle));
            d.pair(330, 4);
            d.pair(100, "AcDbSymbolTableRecord");
            d.pair(100, "AcDbDimStyleTableRecord");
            d.string(2, &s.name)?;
            d.pair(70, 0);
            for (code, v) in wire_fields(s) {
                match v {
                    Value::Text(t) => d.string(code, t)?,
                    Value::Short(x) => d.pair(code, x),
                    Value::Real(x) => d.pair(code, x),
                    Value::Flag(x) => d.pair(code, *x as u8),
                    Value::Color(x) => d.pair(code, aci(x)?),
                    Value::Handle(x) if *x != 0 => d.pair(code, format_args!("{x:X}")),
                    _ => (),
                }
            }
            for (id, tags) in self.extras(s.handle as u32, None, Some(s)) {
                xdata(d, app_name(id), &tags)?;
            }
        }
        d.pair(0, "ENDTAB");
        Ok(())
    }
}
fn start(kind: u16, id: u32, name: &str, extras: Extras) -> Result<Bits> {
    let mut b = Bits::begin(kind, id);
    for (app, tags) in extras {
        eed(&mut b, app, &tags)?;
    }
    b.bs(0);
    b.bl(0);
    b.tv(name)?;
    b.put(1, 1);
    b.bs(0);
    b.put(0, 1);
    Ok(b)
}
// The numeric order of the R2000 scalar codes is also their DWG wire order.
fn wire_fields(s: &DimStyle) -> impl Iterator<Item = (u16, &Value)> {
    s.variables.iter().filter_map(|(&c, v)| {
        matches!(c,3|4|40..=48|71..=79|140..=148|170..=179|271..=286|288|289|340..=344|371|372)
            .then_some((c, v))
    })
}
