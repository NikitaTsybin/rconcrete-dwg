//! DIMSTYLE & APPID. ODA 5.4.1 §§20.4.66, 20.4.68. Numeric keys follow DXF.
//! Codes in a style and codes in a DIMENSION are separate namespaces.
use crate::{
    bits::BitReader,
    common::{resolved, Streams},
    object_streams, ErrorKind, Limits, Result, Version,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq)]
pub struct Color {
    pub index: u16,
    pub packed: Option<u32>,
    pub name: Option<String>,
    pub book: Option<String>,
}
#[derive(Clone, Debug, PartialEq)]
pub enum Value {
    Flag(bool),
    Short(i16),
    Long(i32),
    Real(f64),
    Text(String),
    Handle(u64),
    Color(Color),
}
#[derive(Clone, Debug, PartialEq)]
pub struct DimStyle {
    pub handle: u64,
    pub name: String,
    pub variables: BTreeMap<u16, Value>,
    pub fixed_extension: Option<bool>,
    pub text_direction: Option<bool>,
    pub alternate_zero_factor: Option<f64>,
    pub alternate_zero_suffix: Option<String>,
    pub zero_factor: Option<f64>,
    pub zero_suffix: Option<String>,
}
impl DimStyle {
    pub fn real(&self, code: u16) -> Option<f64> {
        match self.variables.get(&code) {
            Some(Value::Real(x)) => Some(*x),
            _ => None,
        }
    }
    pub fn dimlfac(&self) -> Option<f64> {
        self.real(144)
    }
}
#[derive(Clone, Debug, Default)]
pub struct Metadata {
    /// DIMSTYLE handle to the application that marked it annotative.
    pub annotative_apps: BTreeMap<u64, u64>,
    pub classes: BTreeMap<u16, crate::classes::Class>,
    pub applications: BTreeMap<u64, String>,
    pub styles: BTreeMap<u64, DimStyle>,
    pub header_dimlfac: Option<f64>,
}

struct Table<'a, 'b> {
    streams: Streams<'a>,
    strings: Option<BitReader<'a>>,
    cp: u16,
    reactors: usize,
    xdic_missing: bool,
    used: &'b mut usize,
    limits: &'b Limits,
}
impl Table<'_, '_> {
    fn string(&mut self) -> Result<String> {
        let s = match self.strings.as_mut() {
            Some(r) => object_streams::unicode(r)?,
            None => crate::text::read(&mut self.streams.data, self.cp)?.to_utf8()?,
        };
        crate::charge_text(self.used, s.len(), self.limits, self.streams.data.offset())?;
        Ok(s)
    }
    fn color(&mut self) -> Result<Value> {
        let r = &mut self.streams.data;
        let index = r.bit_short()?;
        let (packed, flags) = if self.strings.is_some() {
            (Some(r.bit_long()?), r.byte()?)
        } else {
            (None, 0)
        };
        if flags & !3 != 0 {
            return Err(r.error(ErrorKind::InvalidEncoding, "DIMSTYLE color flags"));
        }
        let name = if flags & 1 != 0 {
            Some(self.string()?)
        } else {
            None
        };
        let book = if flags & 2 != 0 {
            Some(self.string()?)
        } else {
            None
        };
        Ok(Value::Color(Color {
            index,
            packed,
            name,
            book,
        }))
    }
    fn references(&mut self) -> Result<()> {
        self.streams.data_finished()?;
        crate::annotations::finish_strings(&self.strings)?;
        let h = self.streams.handle;
        let refs = &mut self.streams.handles;
        resolved(refs, h)?;
        for _ in 0..self.reactors {
            resolved(refs, h)?;
        }
        if !self.xdic_missing {
            resolved(refs, h)?;
        }
        resolved(refs, h)?; // xref
        Ok(())
    }
    fn style(mut self, name: String, v: Version) -> Result<DimStyle> {
        let mut vars = BTreeMap::new();
        let modern = v != Version::R2000;
        macro_rules! fields {
            ($codes:expr,$kind:ident,$method:ident) => {
                for code in $codes {
                    vars.insert(code, Value::$kind(self.streams.data.$method()? as _));
                }
            };
        }
        vars.insert(3, Value::Text(self.string()?));
        vars.insert(4, Value::Text(self.string()?));
        fields!(40..=48, Real, bit_double);
        if modern {
            fields!(49..=50, Real, bit_double);
            fields!([69], Short, bit_short);
            vars.insert(70, self.color()?);
        }
        fields!(71..=76, Flag, bit);
        fields!(77..=79, Short, bit_short);
        if modern {
            fields!([90], Short, bit_short);
        }
        fields!(140..=148, Real, bit_double);
        fields!([170], Flag, bit);
        fields!([171], Short, bit_short);
        fields!(172..=175, Flag, bit);
        for code in 176..=178 {
            vars.insert(code, self.color()?);
        }
        fields!([179], Short, bit_short);
        fields!(271..=280, Short, bit_short);
        fields!(281..=282, Flag, bit);
        fields!(283..=286, Short, bit_short);
        fields!([288], Flag, bit);
        fields!([289], Short, bit_short);
        if modern {
            fields!([290], Flag, bit);
        }
        let mut factors = (None, None, None, None);
        if matches!(v, Version::R2010 | Version::R2013 | Version::R2018) {
            fields!([295], Flag, bit);
            factors = (
                Some(self.streams.data.bit_double()?),
                Some(self.string()?),
                Some(self.streams.data.bit_double()?),
                Some(self.string()?),
            );
        }
        fields!(371..=372, Short, bit_short);
        self.streams.data.bit()?;
        self.references()?;
        let handle = self.streams.handle;
        for code in 340..=if modern { 347 } else { 344 } {
            vars.insert(
                code,
                Value::Handle(resolved(&mut self.streams.handles, handle)?),
            );
        }
        self.streams.handles_finished()?;
        let flag = |n| match vars.get(&n) {
            Some(Value::Flag(v)) => Some(*v),
            _ => None,
        };
        Ok(DimStyle {
            handle,
            name,
            fixed_extension: flag(290),
            text_direction: flag(295),
            variables: vars,
            alternate_zero_factor: factors.0,
            alternate_zero_suffix: factors.1,
            zero_factor: factors.2,
            zero_suffix: factors.3,
        })
    }
}
impl Metadata {
    pub fn category(&self, k: u16) -> crate::diagnostics::Category {
        use crate::diagnostics::*;
        match self.classes.get(&k) {
            Some(c) if c.is_entity => Category::ClassEntity,
            Some(_) => Category::ClassObject,
            None => category(k),
        }
    }
    pub fn type_name(&self, k: u16) -> &str {
        self.classes
            .get(&k)
            .map(|c| c.dxf_name.as_str())
            .unwrap_or_else(|| crate::diagnostics::type_name(k))
    }
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn table(
        &mut self,
        data: BitReader<'_>,
        end: Option<usize>,
        h: u64,
        kind: u16,
        v: Version,
        cp: u16,
        limits: &Limits,
        used: &mut usize,
    ) -> Result<()> {
        let (mut streams, strings) = if let Some(end) = end {
            let (stop, s) = object_streams::split(&data, end)?;
            (Streams::with_bounds(data, stop, end, h, limits)?, Some(s))
        } else {
            (Streams::begin(data, h, limits)?, None)
        };
        let r = &mut streams.data;
        let reactors = r.bit_long()? as usize;
        if reactors > limits.max_reactors {
            return Err(r.error(ErrorKind::LimitExceeded, "table reactors"));
        }
        let xdic_missing = end.is_some() && r.bit()?;
        if matches!(v, Version::R2013 | Version::R2018) && r.bit()? {
            return Err(r.error(ErrorKind::UnsupportedFeature, "table data store"));
        }
        if kind == 0x45 && end.is_some() {
            if let Some(app) = annotative_app(streams.eed.clone(), h)? {
                self.annotative_apps.insert(h, app);
            }
        }
        let mut t = Table {
            streams,
            strings,
            cp,
            reactors,
            xdic_missing,
            used,
            limits,
        };
        let name = t.string()?;
        let r = &mut t.streams.data;
        if v == Version::R2000 {
            r.bit()?;
            r.bit_short()?;
            r.bit()?;
        } else {
            r.bit_short()?;
        }
        if kind == 0x43 {
            r.byte()?;
            t.references()?;
            t.streams.handles_finished()?;
            self.applications.insert(h, name);
        } else {
            self.styles.insert(h, t.style(name, v)?);
        }
        Ok(())
    }
}

// Only accept a complete, enabled AnnotativeData payload. Resolve APPID after
// reading the rest of the table, since record order is arbitrary.
pub(crate) fn annotative_app(e: Option<BitReader<'_>>, h: u64) -> Result<Option<u64>> {
    if let Some(mut r) = e {
        loop {
            let n = r.bit_short()? as usize;
            if n == 0 {
                break;
            }
            let app = resolved(&mut r, h)?;
            let mut item = r.clone();
            r.skip_bytes(n)?;
            if n == 41
                && item.byte()? == 0
                && item.u16_le()? == 14
                && "AnnotativeData"
                    .encode_utf16()
                    .all(|u| item.u16_le() == Ok(u))
                && [2, 0, 70, 1, 0, 70, 1, 0, 2, 1]
                    .iter()
                    .all(|&b| item.byte() == Ok(b))
            {
                return Ok(Some(app));
            }
        }
    }
    Ok(None)
}
