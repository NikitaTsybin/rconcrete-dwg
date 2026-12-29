//! Импорт. Счётчики записей файла, привязок и размещений считаются отдельно.
use crate::{Drawing, PlacedPrimitive, PrimitiveRef};
use std::collections::{BTreeMap, BTreeSet};
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Category {
    Geometry,
    Annotation,
    View,
    Service,
    ClassEntity,
    ClassObject,
    Unknown,
}
pub fn category(kind: u16) -> Category {
    match kind {
        0x01..=0x03 | 0x14..=0x1a | 0x2b..=0x2e | 0x4a => Category::Annotation,
        0x07..=0x08 | 0x0a..=0x13 | 0x1b..=0x21 | 0x23..=0x29 | 0x2f | 0x4d..=0x4e => {
            Category::Geometry
        }
        0x22 => Category::View,
        0x04..=0x06
        | 0x2a
        | 0x30..=0x35
        | 0x38..=0x39
        | 0x3c..=0x49
        | 0x4b..=0x4c
        | 0x4f..=0x52
        | 0x1f3 => Category::Service,
        _ => Category::Unknown,
    }
}
pub fn type_name(k: u16) -> &'static str {
    match k {
        1 => "TEXT",
        2 => "ATTRIB",
        3 => "ATTDEF",
        4 => "BLOCK",
        5 => "ENDBLK",
        6 => "SEQEND",
        7 => "INSERT",
        8 => "MINSERT",
        0xa..=0xe => "VERTEX",
        0xf | 0x10 | 0x1d | 0x1e => "POLYLINE",
        0x11 => "ARC",
        0x12 => "CIRCLE",
        0x13 => "LINE",
        0x14..=0x1a => "DIMENSION",
        0x1b => "POINT",
        0x1c => "3DFACE",
        0x1f => "SOLID",
        0x20 => "TRACE",
        0x21 => "SHAPE",
        0x22 => "VIEWPORT",
        0x23 => "ELLIPSE",
        0x24 => "SPLINE",
        0x25 => "REGION",
        0x26 => "3DSOLID",
        0x27 => "BODY",
        0x28 => "RAY",
        0x29 => "XLINE",
        0x2a => "DICTIONARY",
        0x2b => "OLEFRAME",
        0x2c => "MTEXT",
        0x2d => "LEADER",
        0x2e => "TOLERANCE",
        0x2f => "MLINE",
        0x30 => "BLOCK_CONTROL",
        0x31 => "BLOCK_HEADER",
        0x32 => "LAYER_CONTROL",
        0x33 => "LAYER",
        0x34 => "STYLE_CONTROL",
        0x35 => "STYLE",
        0x38 => "LTYPE_CONTROL",
        0x39 => "LTYPE",
        0x3c => "VIEW_CONTROL",
        0x3d => "VIEW",
        0x3e => "UCS_CONTROL",
        0x3f => "UCS",
        0x40 => "VPORT_CONTROL",
        0x41 => "VPORT",
        0x42 => "APPID_CONTROL",
        0x43 => "APPID",
        0x44 => "DIMSTYLE_CONTROL",
        0x45 => "DIMSTYLE",
        0x46 => "VP_ENT_HDR_CONTROL",
        0x47 => "VP_ENT_HDR",
        0x48 => "GROUP",
        0x49 => "MLINESTYLE",
        0x4a => "OLE2FRAME",
        0x4b => "DUMMY",
        0x4c => "LONG_TRANSACTION",
        0x50 => "ACDBPLACEHOLDER",
        0x51 => "VBA_PROJECT",
        0x52 => "LAYOUT",
        0x1f2 => "PROXY_ENTITY",
        0x1f3 => "PROXY_OBJECT",
        0x4d => "LWPOLYLINE",
        0x4e => "HATCH",
        0x4f => "XRECORD",
        0x1f4.. => "CUSTOM_CLASS",
        _ => "UNKNOWN",
    }
}
#[derive(Clone, Debug)]
pub struct SkippedRecord {
    pub kind: u16,
    pub handle: u64,
    pub reason: Option<&'static str>,
}
#[derive(Clone, Debug, Default)]
pub struct Diagnostics {
    /// Available when obtained via read_annotated + into_display.
    pub records: Vec<SkippedRecord>,
    /// Source records, including definitions outside model space. Reasons are not counted twice.
    pub skipped: BTreeMap<Category, usize>,
    pub by_type: BTreeMap<u16, usize>,
    pub reasons: BTreeMap<String, usize>,
    pub missing_blocks: Vec<u64>,
    pub unlinked_attributes: Vec<u64>,
    pub hidden_attributes: Vec<u64>,
    pub unsupported_attributes: BTreeSet<u64>,
    /// Dimension handle to number of supported primitives at visible placements.
    pub dimension_graphics: BTreeMap<u64, usize>,
    pub dimension_texts: BTreeMap<u64, usize>,
    pub attribute_texts: BTreeMap<u64, usize>,
    pub dimensions_without_placement: Vec<u64>,
}
impl Diagnostics {
    pub fn from_drawing(d: &Drawing) -> Self {
        Self::with_metadata(d, &Default::default())
    }
    pub fn with_metadata(d: &Drawing, meta: &crate::styles::Metadata) -> Self {
        let mut skipped = BTreeMap::new();
        for (&kind, &count) in &d.skipped_object_types {
            *skipped.entry(meta.category(kind)).or_default() += count;
        }
        Self {
            skipped,
            by_type: d.skipped_object_types.clone(),
            reasons: d.skipped_features.clone(),
            ..Self::default()
        }
    }
    pub(crate) fn placements(
        &mut self,
        placed: &[PlacedPrimitive],
        dims: &BTreeSet<u64>,
        attrs: &BTreeSet<u64>,
    ) {
        for p in placed {
            if attrs.contains(&p.source_handle) {
                *self.attribute_texts.entry(p.source_handle).or_default() += 1;
            }
            if let Some(&h) = p.insert_path.iter().rev().find(|h| dims.contains(h)) {
                *self.dimension_graphics.entry(h).or_default() += 1;
                if matches!(p.source, PrimitiveRef::Text(_) | PrimitiveRef::MText(_)) {
                    *self.dimension_texts.entry(h).or_default() += 1;
                }
            }
        }
        self.dimensions_without_placement = dims
            .iter()
            .filter(|h| !self.dimension_graphics.contains_key(h))
            .copied()
            .collect();
    }
}

/// Optional expensive audit of each HATCH definition in its own coordinates.
/// This is separate from skipping records and from validating transformed placements.
pub fn hatch_issues(d: &Drawing, unit_mm: f64) -> crate::Result<BTreeMap<u64, crate::Error>> {
    use crate::hatch_topology::{classify, BoundaryLimits, TopologyLimits};
    if !unit_mm.is_finite() || unit_mm <= 0. {
        return Err(crate::Error::new(
            crate::ErrorKind::InvalidStructure,
            0,
            "invalid hatch audit units",
        ));
    }
    let mut errors = BTreeMap::new();
    for h in &d.hatches {
        if let Err(e) = h
            .boundary_rings(
                crate::Affine3::IDENTITY,
                unit_mm,
                &BoundaryLimits::default(),
            )
            .and_then(|r| classify(&r, h.style, &TopologyLimits::default()))
        {
            errors.insert(h.info.handle, e);
        }
    }
    Ok(errors)
}
