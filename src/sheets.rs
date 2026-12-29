//! Optional layout reader, modern DWG. ODA 5.4.1 §§20.4.38, 20.4.84.
//! Model and paper primitives retain their own coordinate systems and handles.
use crate::{
    bits::BitReader,
    common::{resolved, CommonEntity, Streams},
    object_streams::{split, unicode},
    Affine3, EntityInfo, Error, ErrorKind, Limits, PlacedPrimitive, Result, Version,
};
use std::collections::BTreeMap;

#[derive(Debug)]
pub struct Layout {
    pub has_data_store: bool,
    pub handle: u64,
    pub name: String,
    pub order: u32,
    pub block: u64,
    pub last_active: u64,
    pub viewport_handles: Vec<u64>,
    pub paper_size: String,
    pub paper_mm: [f64; 2],
    pub margins_mm: [f64; 4],
    pub origin: [f64; 2],
    pub units: u16,
    pub rotation: u16,
    pub plot_type: u16,
    pub plot_flags: u16,
    pub scale: [f64; 2],
    pub standard_scale: f64,
    pub window: [[f64; 2]; 2],
    pub limits: [[f64; 2]; 2],
    pub extents: [[f64; 3]; 2],
}
#[derive(Debug)]
pub struct Viewport {
    pub info: EntityInfo,
    pub center: [f64; 3],
    pub width: f64,
    pub height: f64,
    pub target: [f64; 3],
    pub direction: [f64; 3],
    pub twist: f64,
    pub view_height: f64,
    pub view_center: [f64; 2],
    pub flags: u32,
    pub frozen_layers: Vec<u64>,
    pub clip_handle: u64,
}
#[derive(Default, Debug)]
pub struct Records {
    pub annotative_apps: BTreeMap<u64, u64>,
    pub text_styles: BTreeMap<u64, crate::text_style::TextStyle>,
    pub strokes: crate::strokes::Strokes,
    pub layouts: BTreeMap<u64, Layout>,
    pub viewports: BTreeMap<u64, Viewport>,
}
pub struct Sheets {
    pub scene: crate::detailed::DisplayScene,
    pub records: Records,
    attached: BTreeMap<u64, Vec<usize>>,
}
impl Sheets {
    pub fn layouts(&self) -> Vec<&Layout> {
        let d = &self.scene.drawing;
        let mut v = self
            .records
            .layouts
            .values()
            .filter(|l| l.block != d.header.modelspace_handle)
            .collect::<Vec<_>>();
        v.sort_by_key(|l| (l.order, l.handle));
        v
    }
    /// Expand only graphics owned by the paper block, in paper coordinates.
    pub fn paper_instances(&self, layout: u64, limits: &Limits) -> Result<Vec<PlacedPrimitive>> {
        let d = &self.scene.drawing;
        let l = self
            .records
            .layouts
            .get(&layout)
            .ok_or_else(|| err("missing LAYOUT"))?;
        if l.block == d.header.modelspace_handle
            || d.blocks.get(&l.block).map(|b| b.layout_handle) != Some(layout)
        {
            return Err(err("paper block / LAYOUT mismatch"));
        }
        d.place_root(limits, &self.attached, l.block)
    }
}
fn err(context: &'static str) -> Error {
    Error::new(ErrorKind::InvalidStructure, 0, context)
}
pub fn read_sheets(bytes: &[u8], limits: &Limits) -> Result<Sheets> {
    let (a, tables) = crate::detailed::read_with_sheets(bytes, limits, true)?;
    let (scene, attached) = a.display_with_links(limits)?;
    let mut records = tables.ok_or_else(|| err("missing sheet records"))?;
    for style in records.text_styles.values_mut() {
        style.truetype = style.truetype.take().filter(|f| {
            scene
                .metadata
                .applications
                .get(&f.application)
                .is_some_and(|s| s.eq_ignore_ascii_case("ACAD"))
        });
    }
    Ok(Sheets {
        scene,
        attached,
        records,
    })
}
fn bd2(r: &mut BitReader<'_>) -> Result<[f64; 2]> {
    Ok([r.bit_double()?, r.bit_double()?])
}
fn bd3(r: &mut BitReader<'_>) -> Result<[f64; 3]> {
    Ok([r.bit_double()?, r.bit_double()?, r.bit_double()?])
}
fn rd2(r: &mut BitReader<'_>) -> Result<[f64; 2]> {
    Ok([r.raw_double()?, r.raw_double()?])
}
fn text(r: &mut BitReader<'_>, used: &mut usize, l: &Limits) -> Result<String> {
    let v = unicode(r)?;
    crate::charge_text(used, v.len(), l, r.offset())?;
    Ok(v)
}
fn refs(r: &mut BitReader<'_>, base: u64, count: usize, l: &Limits) -> Result<Vec<u64>> {
    if count > l.max_objects || count > r.remaining() / 8 {
        return Err(r.error(ErrorKind::LimitExceeded, "sheet reference count"));
    }
    (0..count).map(|_| resolved(r, base)).collect()
}
pub(crate) fn layout(
    data: BitReader<'_>,
    end: usize,
    handle: u64,
    v: Version,
    l: &Limits,
    used: &mut usize,
) -> Result<Layout> {
    let (stop, mut strings) = split(&data, end)?;
    let mut streams = Streams::with_bounds(data, stop, end, handle, l)?;
    let r = &mut streams.data;
    let reactors = r.bit_long()? as usize;
    if reactors > l.max_reactors {
        return Err(r.error(ErrorKind::LimitExceeded, "layout reactors"));
    }
    let missing = r.bit()?;
    let has_data_store = matches!(v, Version::R2013 | Version::R2018) && r.bit()?;
    text(&mut strings, used, l)?;
    text(&mut strings, used, l)?;
    let plot_flags = r.bit_short()?;
    let margins_mm = [
        r.bit_double()?,
        r.bit_double()?,
        r.bit_double()?,
        r.bit_double()?,
    ];
    let paper_mm = bd2(r)?;
    let paper_size = text(&mut strings, used, l)?;
    let origin = bd2(r)?;
    let units = r.bit_short()?;
    let rotation = r.bit_short()?;
    let plot_type = r.bit_short()?;
    let window = [bd2(r)?, bd2(r)?];
    let scale = bd2(r)?;
    text(&mut strings, used, l)?;
    r.bit_short()?;
    let standard_scale = r.bit_double()?;
    bd2(r)?;
    for _ in 0..3 {
        r.bit_short()?;
    }
    let name = text(&mut strings, used, l)?;
    let order = r.bit_long()?;
    r.bit_short()?;
    bd3(r)?;
    let limits = [rd2(r)?, rd2(r)?];
    bd3(r)?;
    bd3(r)?;
    bd3(r)?;
    r.bit_double()?;
    r.bit_short()?;
    let extents = [bd3(r)?, bd3(r)?];
    // Stored BL (2 bits for zero, 10 for 22 in R2018), despite RL in the table.
    let count = r.bit_long()? as usize;
    if strings.remaining() != 0 {
        return Err(err("trailing LAYOUT strings"));
    }
    streams.data_finished()?;
    let h = &mut streams.handles;
    for _ in 0..(1 + reactors + usize::from(!missing) + 2) {
        resolved(h, handle)?;
    }
    let block = resolved(h, handle)?;
    let last_active = resolved(h, handle)?;
    resolved(h, handle)?;
    resolved(h, handle)?;
    let viewport_handles = refs(h, handle, count, l)?;
    streams.handles_finished()?;
    Ok(Layout {
        has_data_store,
        handle,
        name,
        order,
        block,
        last_active,
        viewport_handles,
        paper_size,
        paper_mm,
        margins_mm,
        origin,
        units,
        rotation,
        plot_type,
        plot_flags,
        scale,
        standard_scale,
        window,
        limits,
        extents,
    })
}
pub(crate) fn viewport(
    data: BitReader<'_>,
    end: usize,
    handle: u64,
    v: Version,
    l: &Limits,
    used: &mut usize,
) -> Result<Viewport> {
    let (mut c, mut strings) = CommonEntity::begin_annotated(data, end, handle, v, l)?;
    let r = &mut c.streams.data;
    let center = bd3(r)?;
    let width = r.bit_double()?;
    let height = r.bit_double()?;
    let target = bd3(r)?;
    let direction = bd3(r)?;
    let twist = r.bit_double()?;
    let view_height = r.bit_double()?;
    for _ in 0..4 {
        r.bit_double()?;
    }
    let view_center = rd2(r)?;
    for _ in 0..3 {
        rd2(r)?;
    }
    r.bit_short()?;
    r.bit_short()?;
    let count = r.bit_long()? as usize;
    let flags = r.bit_long()?;
    text(&mut strings, used, l)?;
    r.byte()?;
    r.bit()?;
    r.bit()?;
    bd3(r)?;
    bd3(r)?;
    bd3(r)?;
    r.bit_double()?;
    r.bit_short()?;
    r.bit_short()?;
    r.bit()?;
    r.byte()?;
    bd2(r)?;
    r.bit_short()?;
    r.bit_long()?;
    let cmc = r.byte()?;
    if cmc & !3 != 0 {
        return Err(err("viewport CMC flags"));
    }
    for bit in [1, 2] {
        if cmc & bit != 0 {
            text(&mut strings, used, l)?;
        }
    }
    if strings.remaining() != 0 {
        return Err(err("trailing VIEWPORT strings"));
    }
    c.streams.data_finished()?;
    let info = c.references()?;
    let h = &mut c.streams.handles;
    let frozen_layers = refs(h, handle, count, l)?;
    let clip_handle = resolved(h, handle)?;
    for _ in 0..6 {
        resolved(h, handle)?;
    }
    c.streams.handles_finished()?;
    Ok(Viewport {
        info,
        center,
        width,
        height,
        target,
        direction,
        twist,
        view_height,
        view_center,
        flags,
        frozen_layers,
        clip_handle,
    })
}

impl Sheets {
    /// Resolve in LAYOUT order. The first entry is the overall paper viewport.
    /// Empty layouts may have no viewport at all.
    pub fn viewport_list(&self, layout: u64) -> Result<Vec<&Viewport>> {
        let d = &self.scene.drawing;
        let l = self
            .records
            .layouts
            .get(&layout)
            .ok_or_else(|| err("missing LAYOUT"))?;
        if l.block == d.header.modelspace_handle
            || d.blocks.get(&l.block).map(|b| b.layout_handle) != Some(layout)
        {
            return Err(err("paper block / LAYOUT mismatch"));
        }
        // Some inactive layouts (e.g. Dynblocks-2018 Layout1) have no
        // saved list. Use the paper block's counted ownership in that case.
        // Never order by handle: the overall viewport need not be the oldest.
        let owned = d.blocks[&l.block]
            .owned_entities
            .as_deref()
            .ok_or_else(|| err("missing paper block membership"))?;
        let members: std::collections::BTreeSet<_> = owned
            .iter()
            .filter(|h| self.records.viewports.contains_key(h))
            .copied()
            .collect();
        let fallback;
        let handles = if l.viewport_handles.is_empty() {
            fallback = owned
                .iter()
                .filter(|h| members.contains(h))
                .copied()
                .collect::<Vec<_>>();
            &fallback
        } else {
            &l.viewport_handles
        };
        if members.len() != handles.len() {
            return Err(err("inconsistent LAYOUT viewport list"));
        }
        let mut visited = std::collections::BTreeSet::new();
        handles
            .iter()
            .map(|h| {
                let vp = self
                    .records
                    .viewports
                    .get(h)
                    .ok_or_else(|| err("missing VIEWPORT"))?;
                let parent = match vp.info.space {
                    crate::EntitySpace::Paper => d.header.paperspace_handle,
                    crate::EntitySpace::Model => d.header.modelspace_handle,
                    crate::EntitySpace::OwnedBy(id) => id,
                };
                if parent != l.block || !members.contains(h) || !visited.insert(h) {
                    return Err(err("VIEWPORT ownership"));
                }
                Ok(vp)
            })
            .collect()
    }
    /// Visible model windows. Frame plotting is independent of the view content.
    pub fn model_views(&self, layout: u64) -> Result<Vec<&Viewport>> {
        Ok(self
            .viewport_list(layout)?
            .into_iter()
            .skip(1)
            .filter(|v| v.flags & 0x20000 == 0 && !v.info.invisible)
            .collect())
    }
}
impl Viewport {
    /// Return the paper-space clipping rectangle (min, max).
    pub fn clip_rect(&self) -> Result<[[f64; 2]; 2]> {
        if self.flags & 0x10000 != 0 || self.clip_handle != 0 {
            return Err(Error::new(
                ErrorKind::UnsupportedFeature,
                0,
                "non-rectangular VIEWPORT",
            ));
        }
        if self.width <= 0. || self.height <= 0. {
            return Err(err("degenerate VIEWPORT"));
        }
        let corner = |s: f64| {
            crate::geometry::finite([
                self.center[0] + s * self.width,
                self.center[1] + s * self.height,
            ])
        };
        Ok([corner(-0.5)?, corner(0.5)?])
    }
    /// Orthographic XY views, projected along +Z. Apply the clip in paper coordinates
    /// after projection. DCS view_center is relative to target and already rotated.
    pub fn model_to_paper(&self) -> Result<Affine3> {
        self.clip_rect()?;
        if self.flags & 7 != 0
            || self.direction[2] <= 0.
            || self.direction[0] != 0.
            || self.direction[1] != 0.
        {
            return Err(Error::new(
                ErrorKind::UnsupportedFeature,
                0,
                "VIEWPORT requires unclipped XY plan view",
            ));
        }
        if self.view_height <= 0. {
            return Err(err("VIEWPORT view height"));
        }
        let scale = self.height / self.view_height;
        if !scale.is_finite() || scale <= 0. {
            return Err(err("VIEWPORT scale"));
        }
        let (s, c) = self.twist.sin_cos();
        let [x, y, _] = self.target;
        let [u, v] = self.view_center;
        let a = c * scale;
        let b = s * scale;
        Ok(Affine3 {
            rows: [
                crate::geometry::finite([a, -b, 0., self.center[0] - scale * u - a * x + b * y])?,
                crate::geometry::finite([b, a, 0., self.center[1] - scale * v - b * x - a * y])?,
                [0.; 4],
            ],
        })
    }
}
