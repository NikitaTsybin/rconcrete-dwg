//! Styled runs keep UTF-8 byte ranges in the normalized string. The plain
//! reader and the styled reader share one scanner and the same resource limits.
use crate::{
    plain_text::{self, PlainText, TextLimits},
    text_style::TextStyle,
    Error, ErrorKind, Result,
};
use std::{ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq)]
pub struct Format {
    pub family: Arc<str>,
    /// Windows font-selection hint from STYLE or an inline font override.
    /// The text itself has already been decoded as Unicode.
    pub charset: Option<u8>,
    pub bold: bool,
    pub italic: bool,
    pub height: f64,
    pub width_factor: f64,
    pub tracking: f64,
    pub oblique: f64,
    pub underline: bool,
    pub overline: bool,
    pub strike: bool,
    pub alignment: u8,
    pub color: Option<Color>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Color {
    Index(u16),
    Bgr(u32),
}
#[derive(Clone, Debug, PartialEq)]
pub struct Run {
    pub bytes: Range<usize>,
    pub format: Format,
}
#[derive(Clone, Debug)]
pub struct Formatted {
    /// Includes the normalization warnings of the plain representation.
    pub plain: PlainText,
    pub runs: Vec<Run>,
    pub height: f64,
}
fn bad(ctx: &'static str) -> Error {
    Error::new(ErrorKind::InvalidEncoding, 0, ctx)
}
impl Format {
    fn new(style: &TextStyle, height: f64) -> Result<Self> {
        if height <= 0.
            || !height.is_finite()
            || style.width_factor <= 0.
            || !style.width_factor.is_finite()
            || !style.oblique.is_finite()
        {
            return Err(bad("MTEXT style metrics"));
        }
        let f = style.truetype.as_ref();
        Ok(Self {
            family: Arc::from(f.map_or(style.font_file.as_str(), |v| v.family.as_str())),
            charset: f.map(|v| ((v.flags >> 8) & 0xff) as u8),
            bold: f.is_some_and(|v| v.bold()),
            italic: f.is_some_and(|v| v.italic()),
            height,
            width_factor: style.width_factor,
            tracking: 1.,
            oblique: style.oblique,
            underline: false,
            overline: false,
            strike: false,
            alignment: 0,
            color: None,
        })
    }
    fn apply(&mut self, c: char, arg: &str) -> Result<()> {
        let number = || {
            arg.trim_end_matches('x')
                .parse::<f64>()
                .map_err(|_| bad("MTEXT number"))
        };
        match c {
            'L' | 'l' => self.underline = c == 'L',
            'O' | 'o' => self.overline = c == 'O',
            'K' | 'k' => self.strike = c == 'K',
            'W' => self.width_factor = number()?,
            'H' => {
                let base = if arg.ends_with('x') { self.height } else { 1. };
                self.height = number()? * base;
                if !self.height.is_finite() || self.height <= 0. {
                    return Err(bad("MTEXT height overflow"));
                }
            }
            'T' => self.tracking = number()?,
            'Q' => self.oblique = number()?.to_radians(),
            'A' => self.alignment = number()? as u8,
            'C' => self.color = Some(Color::Index(number()? as u16)),
            'c' => self.color = Some(Color::Bgr(number()? as u32)),
            'f' | 'F' => {
                let mut args = arg.split('|');
                if let Some(face) = args.next().filter(|s| !s.is_empty()) {
                    self.family = Arc::from(face)
                }
                for flag in args {
                    match flag {
                        "b0" => self.bold = false,
                        "b1" => self.bold = true,
                        "i0" => self.italic = false,
                        "i1" => self.italic = true,
                        _ if flag.starts_with('c') => {
                            if let Ok(value) = flag[1..].parse() {
                                self.charset = Some(value);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}
/// Nominal height comes from the entity. Width overrides replace the style
/// factor. Relative heights use the current height, including nested groups.
pub fn parse(
    input: &str,
    style: &TextStyle,
    height: f64,
    limits: &TextLimits,
) -> Result<Formatted> {
    let mut format = Format::new(style, height)?;
    let mut stack = Vec::new();
    let mut runs = Vec::<Run>::new();
    let mut from = 0;
    let mut flush = |end: usize, fmt: &Format| {
        if end > from {
            runs.push(Run {
                bytes: from..end,
                format: fmt.clone(),
            });
            from = end;
        }
    };
    let plain = plain_text::scan(input, limits, |at, cmd, arg| {
        flush(at, &format);
        match cmd {
            '{' => stack.push(format.clone()),
            '}' => format = stack.pop().ok_or_else(|| bad("MTEXT scope"))?,
            '%' => {
                if arg.eq_ignore_ascii_case("u") {
                    format.underline = !format.underline
                } else {
                    format.overline = !format.overline
                }
            }
            _ => format.apply(cmd, arg)?,
        }
        Ok(())
    })?;
    flush(plain.text.len(), &format);
    Ok(Formatted {
        plain,
        runs,
        height,
    })
}
impl crate::sheets::Sheets {
    pub fn format_mtext(&self, entity: &crate::MText, limits: &TextLimits) -> Result<Formatted> {
        let s = self
            .records
            .text_styles
            .get(&entity.style_handle)
            .ok_or_else(|| Error::new(ErrorKind::InvalidStructure, 0, "unresolved MTEXT style"))?;
        if s.vertical
            || s.shape
            || s.generation & 6 != 0
            || !matches!(entity.direction, 1 | 5)
            || matches!(&entity.r2018_layout,Some(crate::annotations::R2018Layout::Plain(p)) if p.columns.as_ref().is_some_and(|c|c.kind!=0))
        {
            return Err(Error::new(
                ErrorKind::UnsupportedFeature,
                0,
                "vertical, mirrored, shape or column MTEXT",
            ));
        }
        parse(&entity.text.to_utf8()?, s, entity.height, limits)
    }
}

/// A run starts at its baseline in WCS. Axes include the complete INSERT
/// transform, so glyphs retain nonuniform scale, rotation and reflection.
#[derive(Clone, Debug)]
pub struct Label {
    pub run: usize,
    pub bytes: Range<usize>,
    pub baseline: [f64; 3],
    pub advance: f64,
}
#[derive(Clone, Debug)]
pub struct Layout {
    pub right: [f64; 3],
    pub up: [f64; 3],
    /// Size in local drawing units before INSERT transforms.
    pub width: f64,
    pub height: f64,
    pub labels: Vec<Label>,
}
/// Extents relative to the run's pen position, in drawing units. The optional
/// extra bounds describe nonprinting glyphs included by the CAD text engine.
/// Neither set of bounds participates in positioning.
#[derive(Clone, Copy, Debug, Default)]
pub struct RunMetrics {
    pub advance: f64,
    pub ink: Option<[f64; 2]>,
    pub extra: Option<[f64; 2]>,
}

/// Horizontal metrics of one glyph in unscaled font units. Bounds describe
/// its visible outline relative to the pen, including any negative bearing.
#[derive(Clone, Copy, Debug)]
pub struct GlyphMetrics {
    pub advance: f64,
    pub ink: Option<[f64; 2]>,
}

/// Placement of a simple left-to-right run. Resolve the font and check
/// character coverage outside the reader. Positions use local drawing units.
#[derive(Clone, Debug)]
pub struct GlyphRun {
    pub metrics: RunMetrics,
    /// Horizontal offset for each Unicode scalar, including spaces.
    pub origins: Vec<f64>,
    /// Scale of glyph outlines along the local right and up directions.
    pub scale: [f64; 2],
}

impl GlyphRun {
    /// One glyph per scalar, with no shaping or kerning. Use a shaping
    /// callback directly in layout_with_metrics for more complex runs.
    /// The caller supplies cap height and glyph metrics in the same units.
    pub fn simple(
        text: &str,
        format: &Format,
        cap_height: f64,
        mut lookup: impl FnMut(char) -> Option<GlyphMetrics>,
    ) -> Result<Self> {
        if format.tracking != 1. || format.oblique != 0. {
            return Err(Error::new(
                ErrorKind::UnsupportedFeature,
                0,
                "simple glyph tracking or slant",
            ));
        }
        let sy = format.height / cap_height;
        let sx = sy * format.width_factor;
        if [cap_height, sx, sy]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
        {
            return Err(bad("MTEXT glyph scale"));
        }
        let mut metrics = RunMetrics::default();
        let mut origins = Vec::new();
        let mut pen = 0.;
        for c in text.chars() {
            if c.is_control() || directional(c) {
                return Err(Error::new(
                    ErrorKind::UnsupportedFeature,
                    0,
                    "simple glyph control",
                ));
            }
            let g = lookup(c).ok_or_else(|| {
                Error::new(ErrorKind::UnsupportedFeature, 0, "missing font glyph")
            })?;
            if !g.advance.is_finite() || g.advance < 0. {
                return Err(bad("MTEXT glyph advance"));
            }
            origins.push(metrics.advance);
            include(
                &mut metrics.ink,
                metrics.advance,
                g.ink.map(|[l, r]| [l * sx, r * sx]),
            )?;
            pen += g.advance;
            metrics.advance = pen * sx;
            if !metrics.advance.is_finite() {
                return Err(bad("MTEXT glyph run overflow"));
            }
        }
        // A leading space counts from the pen, without adding visible ink.
        // A standalone run of spaces retains its full measured advance.
        if text.starts_with(' ') {
            metrics.extra = Some([
                0.,
                if text.trim_matches(' ').is_empty() {
                    metrics.advance
                } else {
                    0.
                },
            ]);
        }
        Ok(Self {
            metrics,
            origins,
            scale: [sx, sy],
        })
    }
}

/// Bounds are local X coordinates relative to the left edge of the layout.
/// Missing bounds mean no geometry was supplied for that category.
#[derive(Clone, Debug)]
pub struct MeasuredLayout {
    pub layout: Layout,
    pub ink_bounds: Option<[f64; 2]>,
    pub metric_bounds: Option<[f64; 2]>,
}

/// An optional first-line adjustment measured for a particular export.
/// Use only on the drawing / text class and nominal heights used for calibration.
/// The spacing factor identifies the export convention. It does not define a
/// baseline correction in DWG. No global or implicit profile is installed.
#[derive(Clone, Copy, Debug)]
pub struct PrintBaseline<'a> {
    pub family: &'a str,
    pub line_spacing_factor: f64,
    /// Positive along the local text up axis, in units of nominal cap height.
    pub rise_per_height: f64,
}

impl<'a> PrintBaseline<'a> {
    /// Export-specific, single-line geometry. The top of the printed cell is
    /// one MTEXT pitch above the nominal gap. Both lengths use paper units.
    /// Get printed_ascent from the output device (or its text cell), and the
    /// positive descender and cell height from the source font measurement.
    /// No PDF-DWG coordinate difference is an input. Do not infer this model
    /// from group 44 alone, or extrapolate to other output sizes.
    pub fn from_cell_metrics(
        family: &'a str,
        line_spacing_factor: f64,
        paper_height: f64,
        source_cell: f64,
        source_descender: f64,
        printed_ascent: f64,
    ) -> Result<Self> {
        if family.trim().is_empty()
            || [
                line_spacing_factor,
                paper_height,
                source_cell,
                printed_ascent,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.)
            || !(0.0..source_cell).contains(&source_descender)
        {
            return Err(bad("MTEXT export metrics"));
        }
        let pitch = (5. / 3.) * line_spacing_factor;
        let rise_per_height =
            pitch * (1. - source_descender / source_cell) - printed_ascent / paper_height;
        if !rise_per_height.is_finite() {
            return Err(bad("MTEXT export metrics overflow"));
        }
        Ok(Self {
            family,
            line_spacing_factor,
            rise_per_height,
        })
    }
}

impl Formatted {
    /// Like `layout_with_metrics`, with an explicit, export-specific profile for
    /// a single regular, top-left MTEXT label. Directional controls are allowed.
    /// The caller selects the relevant dimensions or elevation labels. Ordinary
    /// MTEXT, line spacing, drawing coordinates and dimension geometry stay intact.
    pub fn layout_for_print(
        &self,
        entity: &crate::MText,
        transform: crate::Affine3,
        profile: PrintBaseline<'_>,
        measure: impl FnMut(&str, &Format) -> Result<RunMetrics>,
    ) -> Result<MeasuredLayout> {
        if profile.family.trim().is_empty()
            || !profile.line_spacing_factor.is_finite()
            || profile.line_spacing_factor <= 0.
            || !profile.rise_per_height.is_finite()
        {
            return Err(bad("MTEXT print baseline"));
        }
        let mut result = self.layout_with_metrics(entity, transform, measure)?;
        if entity.attachment != 1
            || entity.direction != 1
            || entity.line_spacing_style != 2
            || (entity.line_spacing_factor - profile.line_spacing_factor).abs() > 1e-9
            || self.plain.text.contains('\n')
            || result.layout.labels.len() != 1
        {
            return Ok(result);
        }
        let label = &mut result.layout.labels[0];
        let f = &self.runs[label.run].format;
        if f.family.eq_ignore_ascii_case(profile.family)
            && !f.bold
            && !f.italic
            && f.height == self.height
        {
            // 'up' already includes the INSERT transform, including mirroring.
            // Move the baseline once. No scaling of glyphs or changes to advances.
            let rise = profile.rise_per_height * self.height;
            label.baseline = crate::geometry::finite(std::array::from_fn(|j| {
                label.baseline[j] + rise * result.layout.up[j]
            }))?;
        }
        Ok(result)
    }
}

fn include(target: &mut Option<[f64; 2]>, offset: f64, bounds: Option<[f64; 2]>) -> Result<()> {
    if let Some([l, r]) = bounds {
        let [a, b] = crate::geometry::finite([offset + l, offset + r])?;
        if l > r || !(b - a).is_finite() {
            return Err(bad("MTEXT glyph bounds"));
        }
        let [a, b] = target.map_or([a, b], |[x, y]| [a.min(x), b.max(y)]);
        if !(b - a).is_finite() {
            return Err(bad("MTEXT extent overflow"));
        }
        *target = Some([a, b]);
    }
    Ok(())
}

// Only a run made entirely of directional controls has no visible glyphs.
// Pass mixed text intact to the application's shaping engine (Unicode UAX #9).
fn direction_only(text: &str) -> bool {
    text.chars().all(directional)
}

fn directional(c: char) -> bool {
    matches!(c,'\u{061c}'|'\u{200e}'|'\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
}

/// Local offset of the upper left corner, positive Y up.
pub fn anchor(attachment: u16, width: f64, height: f64) -> Result<[f64; 2]> {
    if !(1..=9).contains(&attachment)
        || width < 0.
        || height < 0.
        || !width.is_finite()
        || !height.is_finite()
    {
        return Err(bad("MTEXT anchor"));
    }
    let i = attachment - 1;
    Ok([
        -width * (f64::from(i % 3) / 2.),
        height * (f64::from(i / 3) / 2.),
    ])
}
impl Formatted {
    /// Explicit lines only. The caller measures a run's advance in local drawing
    /// units, including its height, width and tracking. Never stretch to group 41.
    pub fn layout(
        &self,
        entity: &crate::MText,
        transform: crate::Affine3,
        mut measure: impl FnMut(&str, &Format) -> Result<f64>,
    ) -> Result<Layout> {
        self.layout_with_metrics(entity, transform, |s, f| {
            let advance = if direction_only(s) {
                0.
            } else {
                measure(s, f)?
            };
            Ok(RunMetrics {
                advance,
                ..Default::default()
            })
        })
        .map(|m| m.layout)
    }

    /// The callback may supply unshaped fallback glyph bounds separately
    /// from visible ink. No font or cached entity width is assumed here.
    pub fn layout_with_metrics(
        &self,
        entity: &crate::MText,
        transform: crate::Affine3,
        mut measure: impl FnMut(&str, &Format) -> Result<RunMetrics>,
    ) -> Result<MeasuredLayout> {
        use crate::geometry::{cross, finite, unit};
        let mut ink_bounds = None;
        let mut metric_bounds = None;
        let normal = unit(entity.extrusion)?;
        let v = unit(cross(normal, unit(entity.x_axis)?))?;
        let u = unit(cross(v, normal))?;
        let right = transform.vector(u)?;
        let up = transform.vector(v)?;
        let origin = transform.point(entity.insertion)?;
        let mut labels = Vec::new();
        let mut x = 0f64;
        let mut width = 0f64;
        let mut line = 0usize;
        let mut heights = vec![0f64];
        for (run, r) in self.runs.iter().enumerate() {
            let text = self
                .plain
                .text
                .get(r.bytes.clone())
                .ok_or_else(|| bad("MTEXT run boundary"))?;
            let mut i = r.bytes.start;
            for (index, s) in text.split('\n').enumerate() {
                if index > 0 {
                    line += 1;
                    heights.push(0.);
                    x = 0.;
                    i += 1;
                }
                if s.is_empty() {
                    continue;
                }
                let RunMetrics {
                    advance,
                    ink,
                    extra,
                } = measure(s, &r.format)?;
                if advance < 0. || !advance.is_finite() {
                    return Err(bad("MTEXT advance"));
                }
                include(&mut metric_bounds, x, ink)?;
                include(&mut metric_bounds, x, extra)?;
                if direction_only(s) {
                    // Preserve the character and formatting in the source, without
                    // producing a draw call, shifting the pen or raising the line.
                    i += s.len();
                    continue;
                }
                include(&mut ink_bounds, x, ink)?;
                heights[line] = heights[line].max(r.format.height);
                labels.push((
                    line,
                    x,
                    Label {
                        run,
                        bytes: i..i + s.len(),
                        advance,
                        baseline: [0.; 3],
                    },
                ));
                x += advance;
                i += s.len();
                width = width.max(x);
            }
        }
        for h in &mut heights {
            if *h == 0. {
                *h = self.height
            }
        }
        let mut positions = vec![heights[0]];
        let step = self.height * (5. / 3.) * entity.line_spacing_factor;
        if !matches!(entity.line_spacing_style, 1 | 2) || !step.is_finite() || step <= 0. {
            return Err(bad("MTEXT line spacing"));
        }
        for (i, pair) in heights.windows(2).enumerate() {
            let spacing = if entity.line_spacing_style == 2 {
                step
            } else {
                step.max(pair[0] / 3. + pair[1])
            };
            positions.push(positions[i] + spacing);
        }
        let height = positions[line];
        let [dx, dy] = anchor(entity.attachment, width, height)?;
        let labels = labels
            .into_iter()
            .map(|(line, x, mut label)| {
                let f = &self.runs[label.run].format;
                let y = dy - positions[line]
                    + (heights[line] - f.height) * (f64::from(f.alignment) / 2.);
                label.baseline = finite(std::array::from_fn(|j| {
                    origin[j] + (dx + x) * right[j] + y * up[j]
                }))?;
                Ok(label)
            })
            .collect::<Result<Vec<_>>>()?;
        Ok(MeasuredLayout {
            layout: Layout {
                right,
                up,
                width,
                height,
                labels,
            },
            ink_bounds,
            metric_bounds,
        })
    }
}
