//! Optional, in-memory TrueType adapter. No font discovery, installation or disk IO.
#![forbid(unsafe_code)]
use rconcrete_dwg::formatted::{Format, GlyphMetrics, GlyphRun};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use ttf_parser::{name_id, Face, OutlineBuilder, Tag};

pub const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_CHARS: usize = 4096;
const MAX_PATH: usize = 256 * 1024;
const MAX_PATHS: usize = 8 * 1024 * 1024;

#[derive(Default)]
struct Path {
    d: String,
    too_large: bool,
}
impl Path {
    fn push(&mut self, cmd: char, args: &[f32]) {
        if self.too_large || self.d.len() >= MAX_PATH || args.iter().any(|a| !a.is_finite()) {
            self.too_large = true;
            return;
        }
        self.d.push(cmd);
        for n in args {
            let _ = write!(self.d, " {n}");
        }
    }
}
impl OutlineBuilder for Path {
    fn move_to(&mut self, x: f32, y: f32) {
        self.push('M', &[x, y])
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.push('L', &[x, y])
    }
    fn quad_to(&mut self, a: f32, b: f32, x: f32, y: f32) {
        self.push('Q', &[a, b, x, y])
    }
    fn curve_to(&mut self, a: f32, b: f32, c: f32, d: f32, x: f32, y: f32) {
        self.push('C', &[a, b, c, d, x, y])
    }
    fn close(&mut self) {
        self.push('Z', &[])
    }
}

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_'))
        .flat_map(char::to_lowercase)
        .collect()
}
pub struct Font<'a> {
    face: Face<'a>,
    family: String,
    aliases: BTreeSet<String>,
    cap: f64,
    bold: bool,
    italic: bool,
}
impl<'a> Font<'a> {
    pub fn parse(bytes: &'a [u8]) -> Result<Self, String> {
        if bytes.len() > MAX_BYTES {
            return Err("Размер TTF превышает 32 МиБ".into());
        }
        if !(bytes.starts_with(&[0, 1, 0, 0]) || bytes.starts_with(b"true")) {
            return Err("Требуется отдельный файл TrueType (.ttf)".into());
        }
        let face = Face::parse(bytes, 0).map_err(|_| "Не удалось прочитать таблицы TTF")?;
        if face.tables().glyf.is_none()
            || face.tables().cmap.is_none()
            || face.tables().hmtx.is_none()
            || face.raw_face().table(Tag::from_bytes(b"fvar")).is_some()
        {
            return Err("Нужен статический TTF с таблицами glyf, cmap и hmtx".into());
        }
        let mut aliases = BTreeSet::new();
        let mut best = None;
        for n in face.names() {
            if !matches!(n.name_id, name_id::FAMILY | name_id::TYPOGRAPHIC_FAMILY)
                || n.name.len() > 512
            {
                continue;
            }
            let Some(name) = n.to_string() else { continue };
            let name = name.trim();
            if name.is_empty() || name.chars().any(char::is_control) {
                continue;
            }
            let rank = (n.name_id == name_id::FAMILY, n.language_id == 0x409);
            if best.as_ref().is_none_or(|(r, _)| rank > *r) {
                best = Some((rank, name.to_string()));
            }
            aliases.insert(key(name));
        }
        let (_, family) = best.ok_or("В TTF нет имени гарнитуры Unicode")?;
        let cap = face
            .capital_height()
            .filter(|v| *v > 0)
            .or_else(|| {
                face.glyph_bounding_box(face.glyph_index('H')?)
                    .map(|b| b.y_max)
            })
            .filter(|v| *v > 0)
            .ok_or("В TTF не определена высота прописных")?;
        let bold = face.is_bold() || face.weight().to_number() >= 700;
        let italic = face.is_italic() || face.is_oblique();
        Ok(Self {
            face,
            family,
            aliases,
            cap: f64::from(cap),
            bold,
            italic,
        })
    }

    pub fn family(&self) -> &str {
        &self.family
    }
    pub fn matches(&self, family: &str, bold: bool, italic: bool) -> bool {
        self.bold == bold && self.italic == italic && self.aliases.contains(&key(family))
    }

    /// Validate every requested character before a caller replaces its active font.
    /// The table is reusable across sizes, width factors and drawing instances.
    pub fn prepare(&self, characters: impl IntoIterator<Item = char>) -> Result<Prepared, String> {
        let mut glyphs = BTreeMap::new();
        let mut bytes = 0;
        for c in characters {
            if glyphs.contains_key(&c) {
                continue;
            }
            if glyphs.len() >= MAX_CHARS {
                return Err("Слишком много разных символов".into());
            }
            let id = self
                .face
                .glyph_index(c)
                .filter(|id| id.0 != 0)
                .ok_or_else(|| format!("В {} отсутствует U+{:04X}", self.family, c as u32))?;
            let advance = f64::from(
                self.face
                    .glyph_hor_advance(id)
                    .ok_or("Отсутствует шаг символа")?,
            );
            let mut path = Path::default();
            let outline = self.face.outline_glyph(id, &mut path);
            if path.too_large || path.d.len() > MAX_PATH || bytes + path.d.len() > MAX_PATHS {
                return Err("Слишком сложные контуры TTF".into());
            }
            bytes += path.d.len();
            let ink = if outline.is_some() && !path.d.is_empty() {
                let bbox = self
                    .face
                    .tables()
                    .glyf
                    .and_then(|table| table.bbox(id))
                    .ok_or("Нет границ контура")?;
                if bbox.x_max < bbox.x_min || bbox.y_max < bbox.y_min {
                    return Err("Неверные границы TTF".into());
                }
                let left = self
                    .face
                    .glyph_hor_side_bearing(id)
                    .ok_or("Нет левого поля")?;
                let shift = f64::from(left) - f64::from(bbox.x_min);
                Some(([f64::from(left), f64::from(bbox.x_max) + shift], shift))
            } else if (c.is_whitespace() || c == '\u{2800}') && path.d.is_empty() {
                None
            } else {
                return Err(format!("Нет контура для U+{:04X}", c as u32));
            };
            glyphs.insert(
                c,
                Glyph {
                    metrics: GlyphMetrics {
                        advance,
                        ink: ink.map(|b| b.0),
                    },
                    path: path.d,
                    shift: ink.map_or(0., |b| b.1),
                },
            );
        }
        Ok(Prepared {
            cap: self.cap,
            aliases: self.aliases.clone(),
            bold: self.bold,
            italic: self.italic,
            glyphs,
        })
    }
}

pub struct Glyph {
    pub metrics: GlyphMetrics,
    /// SVG path in native font units with Y up.
    pub path: String,
    /// Add to the X coordinate before scaling the outline.
    pub shift: f64,
}
pub struct Prepared {
    cap: f64,
    aliases: BTreeSet<String>,
    bold: bool,
    italic: bool,
    glyphs: BTreeMap<char, Glyph>,
}
impl Prepared {
    pub fn glyph(&self, c: char) -> Option<&Glyph> {
        self.glyphs.get(&c)
    }
    pub fn measure(&self, s: &str, f: &Format) -> Result<GlyphRun, String> {
        if self.bold != f.bold || self.italic != f.italic || !self.aliases.contains(&key(&f.family))
        {
            return Err(format!(
                "Гарнитура или начертание не соответствует {}",
                f.family
            ));
        }
        GlyphRun::simple(s, f, self.cap, |c| self.glyph(c).map(|g| g.metrics))
            .map_err(|e| e.to_string())
    }
}
pub mod preview;
