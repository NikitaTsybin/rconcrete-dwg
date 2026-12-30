//! Native R2000 dimensions. The anonymous block is a display cache only.
use super::{ascii::Out, cp1251, Bits, Label, Result, Shape};
use crate::{
    dimensions::{Dimension, DimensionKind as Kind},
    styles::{Metadata, Value},
};
use std::f64::consts::{PI, TAU};
type Pt = [f64; 3];

/// Geometry in mm and angles in radians. A new measurement is computed from
/// the definition points. Source IDs, cached measurement and DIMLFAC are not copied.
#[derive(Clone, Debug)]
pub struct DimensionSpec {
    pub kind: Kind,
    pub definition: Pt,
    /// Optional position from group 11. Set moved for a manual placement.
    pub text_midpoint: Option<Pt>,
    pub moved: bool,
    pub user_text: String,
    /// Optional DIMPOST template such as "joint <>". Still updates on edits.
    pub post: String,
    pub text_rotation: f64,
    pub attachment: u16,
    pub spacing_style: u16,
    pub spacing_factor: f64,
    pub height: f64,
    pub gap: f64,
    pub precision: u16,
    pub rounding: f64,
}
impl DimensionSpec {
    pub fn new(kind: Kind, definition: Pt) -> Self {
        Self {
            kind,
            definition,
            text_midpoint: None,
            moved: false,
            user_text: String::new(),
            post: String::new(),
            text_rotation: 0.,
            attachment: 5,
            spacing_style: 1,
            spacing_factor: 1.,
            height: 2.5,
            gap: 0.625,
            precision: 2,
            rounding: 0.,
        }
    }
    pub fn linear(first: Pt, second: Pt, definition: Pt, rotation: f64) -> Self {
        Self::new(
            Kind::Linear {
                first,
                second,
                oblique: 0.,
                rotation,
            },
            definition,
        )
    }
    pub fn aligned(first: Pt, second: Pt, definition: Pt) -> Self {
        Self::new(
            Kind::Aligned {
                first,
                second,
                oblique: 0.,
            },
            definition,
        )
    }
    /// Import planar geometry, manual text and the basic numerical style.
    /// No external blocks or associations are carried into the new database.
    pub fn from_dimension(d: &Dimension, meta: &Metadata) -> Result<Self> {
        if !meta.styles.contains_key(&d.style_handle) || d.extension.acad(meta).is_none() {
            return Err("Missing dimension style or unresolved ACAD override".into());
        }
        let real = |code| match d.variable(meta, code) {
            Some(Value::Real(v)) => Some(*v),
            _ => None,
        };
        if d.extrusion != [0., 0., 1.]
            || d.block_scale != [1.; 3]
            || d.block_rotation != 0.
            || d.horizontal_direction != 0.
        {
            return Err("DIMENSION requires matching style and untransformed XY geometry".into());
        }
        let mut s = Self::new(d.kind.clone(), d.definition);
        codes(&s.kind)?;
        s.text_midpoint = Some(d.text_midpoint_ocs);
        s.moved = d.flags & 1 == 0;
        s.user_text = d.user_text.to_utf8().map_err(|e| e.to_string())?;
        s.text_rotation = d.text_rotation;
        s.attachment = d.attachment;
        s.spacing_style = d.spacing_style;
        s.spacing_factor = d.spacing_factor;
        if let Some(Value::Text(t)) = d.variable(meta, 3) {
            if t != "<>" && !(t == "R<>" && matches!(s.kind, Kind::Radius { .. })) {
                s.post = t.clone();
            }
        }
        let scale = real(40).unwrap_or(1.);
        if let Some(h) = real(140) {
            s.height = h * scale;
        }
        if let Some(g) = real(147) {
            s.gap = g.abs() * scale;
        }
        let angular = matches!(s.kind, Kind::Angular3 { .. });
        if let Some(Value::Short(n)) = d.variable(meta, if angular { 179 } else { 271 }) {
            if *n >= 0 {
                s.precision = *n as u16;
            }
        }
        if !angular {
            s.rounding = real(45).unwrap_or(0.);
        }
        Ok(s)
    }
}
fn codes(kind: &Kind) -> Result<(u16, u16)> {
    match kind {
        Kind::Linear { oblique: 0., .. } => Ok((21, 0)),
        Kind::Aligned { oblique: 0., .. } => Ok((22, 1)),
        Kind::Angular3 { .. } => Ok((23, 5)),
        Kind::Radius { .. } => Ok((25, 4)),
        Kind::ArcLength { .. } => {
            Err("ARC_DIMENSION requires a newer output format than AC1015".into())
        }
        _ => Err("Unsupported R2000 dimension geometry".into()),
    }
}
fn shift(mut p: Pt, a: f64, len: f64) -> Pt {
    p[0] += a.cos() * len;
    p[1] += a.sin() * len;
    p
}
fn angle(a: Pt, b: Pt) -> f64 {
    (b[1] - a[1]).atan2(b[0] - a[0])
}
fn dist(a: Pt, b: Pt) -> f64 {
    (a[1] - b[1]).hypot(a[0] - b[0])
}
fn middle(a: Pt, b: Pt) -> Pt {
    [a[0] * 0.5 + b[0] * 0.5, a[1] * 0.5 + b[1] * 0.5, a[2]]
}
fn upright(a: f64) -> f64 {
    let t = a.rem_euclid(PI);
    if t > PI * 0.5 + 1e-12 {
        t - PI
    } else {
        t
    }
}
fn text1251(v: &str) -> Result<String> {
    escaped(v, 255)
}
pub(super) fn escaped(v: &str, max: usize) -> Result<String> {
    // R2000 represents e.g. a left-to-right mark by a Unicode escape.
    let mut out = String::new();
    for c in v.chars() {
        if c.is_control() || c.len_utf16() > 1 {
            return Err("Invalid dimension text".into());
        }
        if cp1251(c.encode_utf8(&mut [0; 4])).is_ok() {
            out.push(c)
        } else {
            out.push_str(&format!("\\U+{:04X}", c as u32));
        }
    }
    if cp1251(&out)?.len() > max {
        return Err("Dimension override too long".into());
    }
    Ok(out)
}
pub(super) struct Prepared {
    pub binding: Option<Binding>,
    spec: DimensionSpec,
    pub name: String,
    pub picture: Vec<Shape>,
    pub ty: u16,
    dxf_type: u16,
    midpoint: Pt,
    measurement: f64,
}
fn line(pic: &mut Vec<Shape>, a: Pt, b: Pt) {
    if dist(a, b) > 1e-9 {
        pic.push(Shape::Line(a, b));
    }
}
fn tick(pic: &mut Vec<Shape>, p: Pt, a: f64, h: f64) {
    let t = a + PI / 4.;
    line(pic, shift(p, t, -h / 4.), shift(p, t, h / 4.));
}
// Render the registered block at the tip in local dimension coordinates.
// AutoCAD can subsequently regenerate this cache from DIMSTYLE and DSTYLE.
fn tip(pic: &mut Vec<Shape>, at: Pt, angle: f64, style: &Binding, index: usize) {
    let len = style.arrow;
    if style.tick_size > 0. {
        tick(pic, at, angle, 4. * style.tick_size);
    } else if style.oblique[index] {
        tick(pic, at, angle, 2. * std::f64::consts::SQRT_2 * len);
    } else {
        let back = shift(at, angle, -len);
        let half = if style.open30[index] {
            15f64.to_radians().tan()
        } else {
            1. / 6.
        };
        let ends = [-half, half].map(|dy| shift(back, angle + PI / 2., len * dy));
        for corner in ends {
            line(pic, at, corner);
        }
        if style.open30[index] {
            line(pic, at, back);
        } else {
            line(pic, ends[0], ends[1]);
        }
    }
}
fn number(mut n: f64, s: &DimensionSpec, style: Option<&Binding>) -> Result<String> {
    if s.rounding != 0. {
        n = (n / s.rounding).round() * s.rounding;
    }
    if !n.is_finite() {
        return Err("Dimension rounding overflow".into());
    }
    let mut out = format!("{:.*}", s.precision as usize, n);
    if out.contains('.') {
        if style.is_none_or(|b| b.trim) {
            out = out.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        out = out.replace('.', &style.map_or(',', |b| b.separator).to_string());
    }
    Ok(out)
}

impl Prepared {
    pub fn build(
        mut s: DimensionSpec,
        id: usize,
        mut binding: Option<Binding>,
    ) -> Result<(Self, [f64; 6])> {
        let (ty, dxf_type) = codes(&s.kind)?;
        if s.user_text.len() > 1020
            || s.post.len() > 1020
            || !s.height.is_finite()
            || s.height <= 0.
            || !s.gap.is_finite()
            || s.gap < 0.
            || s.precision > 8
            || !s.rounding.is_finite()
            || s.rounding < 0.
            || !s.text_rotation.to_degrees().is_finite()
            || !(1..=9).contains(&s.attachment)
            || !(1..=2).contains(&s.spacing_style)
            || !(0.25..=4.).contains(&s.spacing_factor)
            || s.moved && s.text_midpoint.is_none()
        {
            return Err("Invalid DIMENSION style or text placement".into());
        }
        s.user_text = text1251(&s.user_text)?;
        s.post = text1251(&s.post)?;
        if !s.post.is_empty() && s.post.matches("<>").count() != 1 {
            return Err("DIMPOST requires a single <>".into());
        }
        let d = s.definition;
        let z = d[2];
        let mut bounds = [d[0], d[1], z, d[0], d[1], z];
        let mut add = |p: Pt| -> Result<()> {
            if !p.iter().all(|v| v.is_finite()) || (p[2] - z).abs() > 1e-8 {
                return Err("Non-planar or non-finite DIMENSION".into());
            }
            for i in 0..2 {
                bounds[i] = bounds[i].min(p[i]);
                bounds[i + 3] = bounds[i + 3].max(p[i]);
            }
            Ok(())
        };
        add(d)?;
        let h = s.height;
        let (arrow, offset, extension, beyond) =
            binding.as_ref().map_or((h / 2., h / 4., h / 2., 0.), |b| {
                (b.arrow, b.offset, b.extension, b.beyond)
            });
        let mut pic = Vec::new();
        let (measurement, center, dir) = match s.kind {
            Kind::Linear { first, second, .. } | Kind::Aligned { first, second, .. } => {
                add(first)?;
                add(second)?;
                let a = match s.kind {
                    Kind::Linear { rotation, .. } => rotation,
                    _ => angle(first, second),
                };
                if !a.to_degrees().is_finite() {
                    return Err("Invalid dimension rotation".into());
                }
                let u = |p: Pt| (p[0] - d[0]) * a.cos() + (p[1] - d[1]) * a.sin();
                let p = shift(d, a, u(first));
                let q = shift(d, a, u(second));
                // AutoCAD stores the dimension-line point on the second extension.
                s.definition = q;
                let m = ((second[0] - first[0]) * a.cos() + (second[1] - first[1]) * a.sin()).abs();
                if m <= dist(first, second) * f64::EPSILON * 8. {
                    return Err("Zero projected length".into());
                }
                let axis = angle(p, q);
                for (i, (v, w)) in [(first, p), (second, q)].into_iter().enumerate() {
                    add(w)?;
                    let t = angle(v, w);
                    let len = dist(v, w);
                    if len > 1e-9 && !binding.as_ref().is_some_and(|b| b.suppress_ext[i]) {
                        line(
                            &mut pic,
                            shift(v, t, offset.min(len / 2.)),
                            shift(w, t, extension),
                        );
                    }
                    if let Some(b) = &binding {
                        tip(&mut pic, w, if i == 0 { axis + PI } else { axis }, b, i);
                    } else {
                        tick(&mut pic, w, a, 2. * arrow);
                    }
                }
                line(&mut pic, shift(p, axis, -beyond), shift(q, axis, beyond));
                (m, middle(p, q), upright(a))
            }
            Kind::Radius { chord, leader } => {
                add(chord)?;
                if !leader.is_finite() || leader < 0. {
                    return Err("Invalid radius leader".into());
                }
                line(&mut pic, d, chord);
                let a = angle(d, chord);
                if let Some(b) = &binding {
                    tip(&mut pic, chord, a, b, 1);
                } else {
                    for t in [-0.18, 0.18] {
                        line(&mut pic, chord, shift(chord, a + t, -h));
                    }
                }
                (dist(d, chord), middle(d, chord), upright(a))
            }
            Kind::Angular3 {
                first,
                second,
                center,
            } => {
                add(first)?;
                add(second)?;
                add(center)?;
                let r = dist(center, d);
                if r <= 0.
                    || !r.is_finite()
                    || dist(center, first) == 0.
                    || dist(center, second) == 0.
                    || s.rounding != 0.
                {
                    return Err("Invalid angular dimension".into());
                }
                let mut a = angle(center, first);
                let mut b = angle(center, second);
                if (angle(center, d) - a).rem_euclid(TAU) > (b - a).rem_euclid(TAU) {
                    std::mem::swap(&mut a, &mut b)
                }
                let sweep = (b - a).rem_euclid(TAU);
                let half = a + sweep / 2.;
                for (i, p) in [first, second].into_iter().enumerate() {
                    let t = angle(center, p);
                    let q = shift(center, t, r);
                    if let Some(style) = &binding {
                        if !style.suppress_ext[i] {
                            line(&mut pic, p, q);
                        }
                        tip(
                            &mut pic,
                            q,
                            if t == a { t - PI / 2. } else { t + PI / 2. },
                            style,
                            i,
                        );
                    } else {
                        line(&mut pic, p, q);
                        tick(&mut pic, q, t + PI / 2., 2. * arrow);
                    }
                }
                for t in [a, b, 0., PI / 2., PI, PI * 1.5] {
                    if (t - a).rem_euclid(TAU) <= sweep {
                        add(shift(center, t, r))?;
                    }
                }
                pic.push(Shape::Round {
                    center,
                    radius: r,
                    angles: Some([a.rem_euclid(TAU), b.rem_euclid(TAU)]),
                });
                (sweep, shift(center, half, r), upright(half + PI / 2.))
            }
            _ => return Err("Unsupported dimension".into()),
        };
        if !measurement.is_finite() || measurement <= 0. {
            return Err("Invalid DIMENSION measurement".into());
        }
        let midpoint = s
            .text_midpoint
            .unwrap_or_else(|| shift(center, dir + PI / 2., h / 2. + s.gap));
        add(midpoint)?;
        let measurement = measurement * binding.as_ref().map_or(1., |b| b.scale);
        if !measurement.is_finite() {
            return Err("DIMLFAC overflow".into());
        }
        let nominal = match s.kind {
            Kind::Angular3 { .. } => format!(
                "{}°",
                number(measurement.to_degrees(), &s, binding.as_ref())?
            ),
            Kind::Radius { .. } if s.post.is_empty() => {
                format!("R{}", number(measurement, &s, binding.as_ref())?)
            }
            _ => number(measurement, &s, binding.as_ref())?,
        };
        let nominal = if s.post.is_empty() {
            nominal
        } else {
            s.post.replace("<>", &nominal)
        };
        if let Some(original) = binding.as_mut().and_then(|b| b.cached.take()) {
            pic = original;
            for shape in &pic {
                match shape {
                    Shape::Label(l, _) => add(l.insertion)?,
                    Shape::Round { center, radius, .. } => {
                        for i in 0..4 {
                            add(shift(*center, i as f64 * PI / 2., *radius))?;
                        }
                    }
                    _ => (),
                }
            }
        } else if s.user_text != " " {
            let text = if s.user_text.is_empty() {
                nominal
            } else {
                s.user_text.replace("<>", &nominal)
            };
            if cp1251(&text)?.len() > 32766 {
                return Err("Dimension text too long".into());
            }
            let mut l = Label::new(midpoint, h, text);
            l.rotation = if s.text_rotation != 0. {
                s.text_rotation
            } else {
                dir
            };
            l.attachment = 5;
            l.exact_spacing = s.spacing_style == 2;
            l.line_spacing_factor = s.spacing_factor;
            pic.push(Shape::Label(
                l,
                binding.as_ref().map(|b| b.text.clone()).unwrap_or_default(),
            ));
        }
        for item in &pic {
            if let Shape::Line(a, b) = item {
                add(*a)?;
                add(*b)?;
            }
        }
        Ok((
            Self {
                spec: s,
                binding,
                name: format!("*D{id}"),
                picture: pic,
                ty,
                dxf_type,
                midpoint,
                measurement,
            },
            bounds,
        ))
    }
    fn reals(&self) -> [(u16, f64); 9] {
        let s = &self.spec;
        [
            (40, 1.),
            (41, s.height),
            (42, s.height / 4.),
            (44, s.height / 2.),
            (45, s.rounding),
            (140, s.height),
            (142, if self.ty == 25 { 0. } else { s.height / 4. }),
            (144, 1.),
            (147, s.gap),
        ]
    }
    fn shorts(&self) -> [(u16, u16); 10] {
        [
            (77, 1),
            (78, 8),
            (79, 2),
            (73, 0),
            (74, 0),
            (179, self.spec.precision),
            (271, self.spec.precision),
            (275, 0),
            (278, 44),
            (279, 2),
        ]
    }
    pub fn eed(&self, b: &mut Bits) -> Result<()> {
        if let Some(x) = &self.binding {
            return if x.overrides.is_empty() {
                Ok(())
            } else {
                eed(b, 42, &x.overrides)
            };
        }
        let mut data = vec![0, 6, 0, 29];
        data.extend(b"DSTYLE");
        data.extend([2, 0]);
        if !self.spec.post.is_empty() {
            let v = cp1251(&self.spec.post)?;
            data.extend([70, 3, 0, 0, v.len() as u8, 0, 29]);
            data.extend(v);
        }
        for (c, v) in self.reals() {
            data.push(70);
            data.extend(c.to_le_bytes());
            data.push(40);
            data.extend(v.to_le_bytes());
        }
        for (c, v) in self.shorts() {
            data.push(70);
            data.extend(c.to_le_bytes());
            data.push(70);
            data.extend(v.to_le_bytes());
        }
        data.extend([2, 1]);
        b.bs(data.len() as u16);
        b.handle(5, 42);
        b.raw(&data);
        Ok(())
    }
    pub fn dwg(&self, b: &mut Bits) -> Result<()> {
        let s = &self.spec;
        b.point([0., 0., 1.]);
        b.raw(&self.midpoint[0].to_le_bytes());
        b.raw(&self.midpoint[1].to_le_bytes());
        b.bd(self.midpoint[2]);
        b.byte(if s.moved { 2 } else { 3 });
        b.tv(&s.user_text)?;
        b.bd(s.text_rotation);
        b.bd(0.);
        b.point([1.; 3]);
        b.bd(0.);
        b.bs(s.attachment);
        b.bs(s.spacing_style);
        b.bd(s.spacing_factor);
        b.bd(self.measurement);
        b.raw(&[0; 16]);
        match s.kind {
            Kind::Linear { first, second, .. } | Kind::Aligned { first, second, .. } => {
                b.point(first);
                b.point(second);
                b.point(s.definition);
                b.bd(0.);
                if let Kind::Linear { rotation, .. } = s.kind {
                    b.bd(rotation);
                }
            }
            Kind::Radius { chord, leader } => {
                b.point(s.definition);
                b.point(chord);
                b.bd(leader);
            }
            Kind::Angular3 {
                first,
                second,
                center,
            } => {
                b.point(s.definition);
                b.point(first);
                b.point(second);
                b.point(center);
            }
            _ => return Err("Unsupported dimension".into()),
        }
        Ok(())
    }
    pub fn dxf(&self, d: &mut Out) -> Result<()> {
        let s = &self.spec;
        d.pair(100, "AcDbDimension");
        d.pair(2, &self.name);
        d.point(10, s.definition);
        d.point(11, self.midpoint);
        // AutoCAD rebuilds three-point angular blocks on DXF import. Keep
        // an explicitly supplied anchor instead of letting it recenter text.
        let fixed = s.moved || (self.dxf_type == 5 && s.text_midpoint.is_some());
        d.pair(70, 32 + self.dxf_type + 128 * u16::from(fixed));
        d.pair(71, s.attachment);
        d.pair(72, s.spacing_style);
        d.pair(41, s.spacing_factor);
        d.pair(42, self.measurement);
        d.string(1, &s.user_text)?;
        if s.text_rotation != 0. {
            d.pair(53, s.text_rotation.to_degrees());
        }
        d.point(210, [0., 0., 1.]);
        d.string(
            3,
            self.binding
                .as_ref()
                .map_or("Standard", |x| x.style.name.as_str()),
        )?;
        match s.kind {
            Kind::Linear { first, second, .. } | Kind::Aligned { first, second, .. } => {
                d.pair(100, "AcDbAlignedDimension");
                d.point(13, first);
                d.point(14, second);
                if let Kind::Linear { rotation, .. } = s.kind {
                    d.pair(50, rotation.to_degrees());
                    d.pair(100, "AcDbRotatedDimension");
                }
            }
            Kind::Radius { chord, leader } => {
                d.pair(100, "AcDbRadialDimension");
                d.point(15, chord);
                d.pair(40, leader);
            }
            Kind::Angular3 {
                first,
                second,
                center,
            } => {
                d.pair(100, "AcDb3PointAngularDimension");
                d.point(13, first);
                d.point(14, second);
                d.point(15, center);
                d.point(16, [0.; 3]);
            }
            _ => return Err("Unsupported dimension".into()),
        }
        if let Some(x) = &self.binding {
            // With group 70 bit 128 and DIMTMOVE=0 AutoCAD moves the arc
            // to the text on DXF load. Only decouple anchors we fixed above.
            if x.free_angular_text {
                let mut tags = x.overrides.clone();
                if tags.is_empty() {
                    tags.extend([Tag::Text("DSTYLE".into()), Tag::Brace(false)]);
                } else {
                    tags.pop(); // closing brace
                }
                tags.extend([Tag::Short(279), Tag::Short(2), Tag::Brace(true)]);
                return xdata(d, "ACAD", &tags);
            }
            return if x.overrides.is_empty() {
                Ok(())
            } else {
                xdata(d, "ACAD", &x.overrides)
            };
        }
        d.pair(1001, "ACAD");
        d.pair(1000, "DSTYLE");
        d.pair(1002, "{");
        if !s.post.is_empty() {
            d.pair(1070, 3);
            d.string(1000, &s.post)?;
        }
        for (c, v) in self.reals() {
            d.pair(1070, c);
            d.pair(1040, v);
        }
        for (c, v) in self.shorts() {
            d.pair(1070, c);
            d.pair(1070, v);
        }
        d.pair(1002, "}");
        Ok(())
    }
}

use super::catalog::{eed, xdata, Catalog, Reference, Tag};
use crate::{annotations::MText, overrides::Variables, sheets::Sheets};
pub(super) struct Binding {
    pub style: Reference,
    text: Reference,
    overrides: Vec<Tag>,
    scale: f64,
    arrow: f64,
    tick_size: f64,
    oblique: [bool; 2],
    open30: [bool; 2],
    suppress_ext: [bool; 2],
    extension: f64,
    offset: f64,
    beyond: f64,
    separator: char,
    trim: bool,
    free_angular_text: bool,
    cached: Option<Vec<Shape>>,
}

impl Binding {
    pub fn new(
        cat: &Catalog,
        s: &mut DimensionSpec,
        name: &str,
        mut overrides: Variables,
    ) -> Result<Self> {
        let style = cat
            .dims
            .get(&crate::metadata::name_key(name))
            .ok_or_else(|| format!("Unknown DIMSTYLE {name}"))?;
        let mut tags = vec![];
        if !overrides.is_empty() {
            tags.push(Tag::Text("DSTYLE".into()));
            tags.push(Tag::Brace(false));
            for (&c, v) in overrides.iter_mut() {
                tags.push(Tag::Short(c as i16));
                let base = style.variables.get(&c);
                tags.push(match v {
                    Value::Text(t) if matches!(c, 3 | 4) => {
                        *t = escaped(t, 255)?;
                        Tag::Text(t.clone())
                    }
                    Value::Short(x)
                        if matches!(base, Some(Value::Short(_))) && !matches!(c, 69 | 90) =>
                    {
                        Tag::Short(*x)
                    }
                    Value::Short(x)
                        if matches!(base, Some(Value::Flag(_))) && (0..=1).contains(&*x) =>
                    {
                        Tag::Short(*x)
                    }
                    Value::Flag(x) if matches!(base, Some(Value::Flag(_))) => Tag::Short(*x as i16),
                    Value::Real(x)
                        if x.is_finite()
                            && matches!(base, Some(Value::Real(_)))
                            && !matches!(c, 49 | 50) =>
                    {
                        Tag::Real(*x)
                    }
                    _ => return Err(format!("Unsupported DSTYLE override {c}")),
                });
            }
            tags.push(Tag::Brace(true));
        }
        let get = |c| overrides.get(&c).or_else(|| style.variables.get(&c));
        let real = |c| match get(c) {
            Some(Value::Real(v)) => *v,
            _ => 0.,
        };
        let short = |c| match get(c) {
            Some(Value::Short(v)) => *v,
            _ => 0,
        };
        let flag = |c| matches!(get(c), Some(Value::Flag(true) | Value::Short(1)));
        let arrow_is = |name: &str| {
            [343,344].map(|c| {
                let code=if flag(173){c}else{342};
                matches!((get(code),cat.arrows.get(name)),(Some(Value::Handle(h)),Some((id,_))) if *h==*id as u64)
            })
        };
        let text_id = match get(340) {
            Some(Value::Handle(id)) => *id,
            _ => return Err("Missing DIMTXSTY".into()),
        };
        let t = cat.texts.values().find(|t| t.handle == text_id);
        let text = cat.text_ref(t.map_or("Standard", |t| t.name.as_str()))?;
        let angular = matches!(s.kind, Kind::Angular3 { .. });
        let scale = if angular { 1. } else { real(144).abs() };
        let k = if real(40) == 0. { 1. } else { real(40) };
        if k <= 0.
            || scale <= 0.
            || real(140) <= 0.
            || real(45) < 0.
            || [41, 42, 44, 142].iter().any(|&c| real(c) < 0.)
            || !(0..=2).contains(&short(279))
            || !(0..=8).contains(&short(271))
            || !(-1..=8).contains(&short(179))
        {
            return Err("Invalid dimension scale, height or rounding".into());
        }
        s.height = t
            .filter(|t| t.fixed_height > 0.)
            .map_or(real(140) * k, |t| t.fixed_height);
        s.gap = real(147).abs() * k;
        s.rounding = if angular { 0. } else { real(45) };
        s.precision = if angular && short(179) >= 0 {
            short(179)
        } else {
            short(271)
        } as u16;
        s.post = match get(3) {
            Some(Value::Text(t)) if t != "<>" => t.clone(),
            _ => String::new(),
        };
        let separator = char::from_u32(short(278) as u32)
            .filter(|c| !c.is_control())
            .unwrap_or('.');
        let trim = if angular {
            short(79) & 2 != 0
        } else {
            short(78) & 8 != 0
        };
        Ok(Self {
            style: Reference {
                id: style.handle as u32,
                name: style.name.clone(),
            },
            text,
            overrides: tags,
            scale,
            arrow: real(41) * k,
            tick_size: real(142) * k,
            open30: arrow_is("_Open30"),
            oblique: arrow_is("_Oblique"),
            suppress_ext: [flag(75), flag(76)],
            extension: real(44) * k,
            offset: real(42) * k,
            beyond: real(46) * k,
            separator,
            trim,
            free_angular_text: angular
                && !s.moved
                && s.text_midpoint.is_some()
                && short(279) == 0
                && !overrides.contains_key(&279),
            cached: None,
        })
    }
}
impl Label {
    /// Copy an untransformed planar MTEXT, preserving the original OCS anchor,
    /// formatting runs, line spacing and attachment.
    pub fn from_mtext(m: &MText) -> Result<Self> {
        if m.extrusion != [0., 0., 1.]
            || m.x_axis[2] != 0.
            || m.x_axis[0].hypot(m.x_axis[1]) == 0.
            || !matches!(m.direction, 1 | 5)
            || !matches!(m.line_spacing_style, 1 | 2)
        {
            return Err("Expected horizontal planar MTEXT".into());
        }
        let mut l = Self::new(
            m.insertion,
            m.height,
            escaped(&m.text.to_utf8().map_err(|e| e.to_string())?, 32766)?,
        );
        l.width = m.rectangle_width;
        l.attachment = m.attachment;
        l.rotation = m.x_axis[1].atan2(m.x_axis[0]);
        l.line_spacing_factor = m.line_spacing_factor;
        l.exact_spacing = m.line_spacing_style == 2;
        l.validate()?;
        Ok(l)
    }
}
/// Index a source drawing once for transfers of unchanged dimensions.
/// The display cache may contain one MTEXT and planar LINE/ARC primitives.
/// Rebuilding from a DimensionSpec is preferable after a geometry edit.
pub struct DimensionPictures<'a> {
    source: &'a Sheets,
    by_owner: std::collections::BTreeMap<u64, Picture<'a>>,
}
#[derive(Default)]
struct Picture<'a> {
    lines: Vec<&'a crate::Line>,
    arcs: Vec<&'a crate::Arc>,
    labels: Vec<&'a MText>,
}
impl<'a> DimensionPictures<'a> {
    pub fn new(source: &'a Sheets) -> Self {
        use crate::EntitySpace::OwnedBy;
        let mut result = Self {
            source,
            by_owner: Default::default(),
        };
        let dr = &source.scene.drawing;
        for l in &dr.lines {
            if let OwnedBy(h) = l.space {
                result.by_owner.entry(h).or_default().lines.push(l);
            }
        }
        for a in &dr.arcs {
            if let OwnedBy(h) = a.circle.info.space {
                result.by_owner.entry(h).or_default().arcs.push(a);
            }
        }
        for l in &dr.mtexts {
            if let OwnedBy(h) = l.info.space {
                result.by_owner.entry(h).or_default().labels.push(l);
            }
        }
        result
    }
}
impl Picture<'_> {
    fn shapes(&self, label: Label, style: Reference) -> Result<Vec<Shape>> {
        let mut shapes = Vec::new();
        for l in &self.lines {
            if l.thickness != 0. {
                return Err("3D dimension line".into());
            }
            if !l.invisible && l.start != l.end {
                shapes.push(Shape::Line(l.start, l.end));
            }
        }
        for a in &self.arcs {
            let c = &a.circle;
            if c.extrusion != [0., 0., 1.]
                || c.thickness != 0.
                || !c.radius.is_finite()
                || c.radius <= 0.
                || !a.start_angle.to_degrees().is_finite()
                || !a.end_angle.to_degrees().is_finite()
            {
                return Err("Invalid or non-planar dimension arc".into());
            }
            if !c.info.invisible {
                shapes.push(Shape::Round {
                    center: c.center,
                    radius: c.radius,
                    angles: Some([a.start_angle, a.end_angle]),
                });
            }
        }
        shapes.push(Shape::Label(label, style));
        Ok(shapes)
    }
}
impl super::DwgWriter {
    /// Transfer an existing millimetre dimension. Only copy a display MTEXT
    /// belonging to this dimension's picture. Its STYLE can differ from DIMTXSTY.
    pub fn add_imported_dimension(
        &mut self,
        layer: &str,
        color: u8,
        d: &Dimension,
        pictures: &DimensionPictures<'_>,
    ) -> Result<()> {
        let source = pictures.source;
        let picture = pictures
            .by_owner
            .get(&d.block_handle)
            .ok_or("Missing dimension picture")?;
        let block = source
            .scene
            .drawing
            .blocks
            .get(&d.block_handle)
            .ok_or("Missing dimension block")?;
        if block.base != [0.; 3]
            || picture.labels.len() != 1
            || picture.labels[0].info.invisible
            || block
                .owned_entities
                .as_ref()
                .is_none_or(|v| v.len() != picture.lines.len() + picture.arcs.len() + 1)
        {
            return Err(
                "Unsupported dimension picture. Use add_styled_dimension to regenerate".into(),
            );
        }
        let m = picture.labels[0];
        let meta = &source.scene.metadata;
        let mut spec = DimensionSpec::from_dimension(d, meta)?;
        let name = &meta
            .styles
            .get(&d.style_handle)
            .ok_or("Missing source DIMSTYLE")?
            .name;
        let mut vars = d.extension.acad(meta).ok_or("Unresolved DSTYLE")?.clone();
        // DIMFXL does not affect the dimension when DIMFXLON is off.
        if !matches!(d.variable(meta, 290), Some(Value::Flag(true))) {
            vars.remove(&49);
        }
        if !matches!(spec.kind, Kind::Angular3 { .. }) && d.dimlfac(meta) != Some(1.) {
            vars.insert(144, Value::Real(1.));
        }
        {
            let raw = m.text.to_utf8().map_err(|e| e.to_string())?;
            if raw
                .as_bytes()
                .windows(3)
                .any(|p| p[0].is_ascii_digit() && p[1] == b',' && p[2].is_ascii_digit())
                && !matches!(d.variable(meta, 278), Some(Value::Short(44)))
            {
                vars.insert(278, Value::Short(44));
            }
        }
        let mut binding = Binding::new(&self.catalog, &mut spec, name, vars)?;
        {
            let style = source
                .records
                .text_styles
                .get(&m.style_handle)
                .ok_or("Unknown picture STYLE")?;
            binding.cached =
                Some(picture.shapes(Label::from_mtext(m)?, self.catalog.text_ref(&style.name)?)?);
        }
        self.dimension(layer, color, spec, Some(binding))
    }
}
