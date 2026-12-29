//! Optional single-pass read with semantic annotations. Ordinary read_drawing is unchanged.
use crate::{
    attributes::{Attributes, Record},
    bits::BitReader,
    common::CommonEntity,
    dimensions::Dimension,
    Drawing, Limits, Result, Version,
};
#[derive(Clone, Debug)]
pub struct AnnotatedDrawing {
    pub drawing: Drawing,
    pub metadata: crate::styles::Metadata,
    pub dimensions: Vec<Dimension>,
    pub attributes: Attributes,
    pub skipped_records: Vec<crate::diagnostics::SkippedRecord>,
}
#[derive(Default)]
pub(crate) struct Extra {
    pub(crate) sheets: Option<crate::sheets::Records>,
    pub(crate) metadata: crate::styles::Metadata,
    dimensions: Vec<Dimension>,
    attributes: Attributes,
    skipped_records: Vec<crate::diagnostics::SkippedRecord>,
}
impl Extra {
    pub(crate) fn supports(&self, kind: u16) -> bool {
        matches!(kind, 2 | 3 | 0x14..=0x1a)
            || self.metadata.classes.get(&kind).is_some_and(|c| {
                c.is_entity && c.dxf_name == "ARC_DIMENSION" && c.cpp_name == "AcDbArcDimension"
            })
    }
    pub(crate) fn omit(&mut self, kind: u16, handle: u64, reason: Option<&'static str>) {
        self.skipped_records
            .push(crate::diagnostics::SkippedRecord {
                kind,
                handle,
                reason,
            });
    }
    pub(crate) fn observe(&mut self, r: Result<()>, kind: u16, handle: u64) -> Result<()> {
        if let Err(e) = &r {
            if e.kind == crate::ErrorKind::UnsupportedFeature {
                self.omit(kind, handle, Some(e.context))
            }
        }
        r
    }
    pub(crate) fn decode(
        &mut self,
        ty: u16,
        c: CommonEntity<'_>,
        strings: Option<BitReader<'_>>,
        version: Version,
        cp: u16,
        used: &mut usize,
        limits: &Limits,
    ) -> Result<()> {
        crate::strokes::capture(&c, Some(self))?;
        let at = c.streams.data.offset();
        if ty == 2 || ty == 3 {
            let h = c.streams.handle;
            let rec =
                crate::attributes::read(c, strings, cp, version, ty == 3).inspect_err(|e| {
                    if ty == 2 && e.kind == crate::ErrorKind::UnsupportedFeature {
                        self.attributes.unsupported.insert(h);
                    }
                })?;
            let a = match &rec {
                Record::Value(a) => a,
                Record::Definition(d) => &d.attribute,
            };
            crate::charge_text(used, a.text.text.bytes.len(), limits, at)?;
            crate::charge_text(used, a.tag.bytes.len(), limits, at)?;
            match rec {
                Record::Value(a) => self.attributes.values.push(a),
                Record::Definition(d) => {
                    crate::charge_text(used, d.prompt.bytes.len(), limits, at)?;
                    self.attributes.definitions.push(d)
                }
            }
        } else {
            let ext = crate::overrides::read(
                c.streams.eed.clone(),
                version,
                cp,
                c.streams.handle,
                used,
                limits,
            )?;
            let d = crate::dimensions::read(c, strings, cp, version, ty, ext)?;
            crate::charge_text(used, d.user_text.bytes.len(), limits, at)?;
            self.dimensions.push(d);
        }
        Ok(())
    }
}
pub fn read_annotated(bytes: &[u8], limits: &Limits) -> Result<AnnotatedDrawing> {
    Ok(read_with_sheets(bytes, limits, false)?.0)
}
pub(crate) fn read_with_sheets(
    bytes: &[u8],
    limits: &Limits,
    with_sheets: bool,
) -> Result<(AnnotatedDrawing, Option<crate::sheets::Records>)> {
    if bytes.len() > limits.max_file_bytes {
        return Err(crate::Error::new(
            crate::ErrorKind::LimitExceeded,
            0,
            "input file size",
        ));
    }
    let mut extra = Extra {
        sheets: with_sheets.then(crate::sheets::Records::default),
        ..Default::default()
    };
    if with_sheets && crate::detect_version(bytes)? == Version::R2000 {
        return Err(crate::Error::new(
            crate::ErrorKind::UnsupportedVersion,
            0,
            "sheet reader requires R2007+",
        ));
    }
    let drawing = match crate::detect_version(bytes)? {
        Version::R2000 => crate::read_classic(bytes, limits, None, Some(&mut extra))?,
        _ => crate::modern_objects::read_modern(bytes, limits, true, None, Some(&mut extra))?
            .into_drawing()?,
    };
    Ok((
        AnnotatedDrawing {
            drawing,
            metadata: extra.metadata,
            dimensions: extra.dimensions,
            attributes: extra.attributes,
            skipped_records: extra.skipped_records,
        },
        extra.sheets,
    ))
}

/// Display-only scene. Dimension graphics and attributes must not be used as structural contours.
#[derive(Debug)]
pub struct DisplayScene {
    pub drawing: Drawing,
    pub metadata: crate::styles::Metadata,
    pub instances: Vec<crate::PlacedPrimitive>,
    pub report: crate::diagnostics::Diagnostics,
}
impl AnnotatedDrawing {
    /// Expand only graphics actually stored in the DWG. No inferred text or fabricated dimension.
    /// Use the returned instances, not a second modelspace traversal of the display drawing.
    pub fn into_display(self, limits: &Limits) -> Result<DisplayScene> {
        Ok(self.display_with_links(limits)?.0)
    }
    pub(crate) fn display_with_links(
        self,
        limits: &Limits,
    ) -> Result<(DisplayScene, std::collections::BTreeMap<u64, Vec<usize>>)> {
        use crate::{attributes::associate, diagnostics::Diagnostics, EntitySpace, Insert};
        use std::collections::{BTreeMap, BTreeSet};
        let mut drawing = self.drawing;
        let mut report = Diagnostics::with_metadata(&drawing, &self.metadata);
        report.records = self.skipped_records;
        let links = associate(&drawing, &self.attributes, limits)?;
        report.unsupported_attributes = self.attributes.unsupported.clone();
        let mut attached = BTreeMap::<u64, Vec<usize>>::new();
        let mut attrs = BTreeSet::new();
        let mut dims = BTreeSet::new();
        let mut linked = BTreeSet::new();
        for (insert, ids) in links {
            for i in ids {
                let a = &self.attributes.values[i];
                let handle = a.text.info.handle;
                linked.insert(handle);
                if a.invisible() {
                    report.hidden_attributes.push(handle);
                    continue;
                }
                attrs.insert(handle);
                attached
                    .entry(insert)
                    .or_default()
                    .push(drawing.texts.len());
                drawing.texts.push(a.text.clone());
            }
        }
        for a in &self.attributes.values {
            if !linked.contains(&a.text.info.handle) {
                report.unlinked_attributes.push(a.text.info.handle)
            }
        }
        for d in self.attributes.definitions {
            let a = d.attribute;
            // A variable definition in a block supplies a template. Only its INSERT values are drawn.
            if !a.constant() && !matches!(a.text.info.space, EntitySpace::Model) {
                continue;
            }
            if a.invisible() {
                report.hidden_attributes.push(a.text.info.handle);
                continue;
            }
            attrs.insert(a.text.info.handle);
            drawing.texts.push(a.text);
        }
        for d in self.dimensions {
            let h = d.info.handle;
            if d.block_handle == 0 || !drawing.blocks.contains_key(&d.block_handle) {
                report.missing_blocks.push(h);
                continue;
            }
            dims.insert(h);
            drawing.inserts.push(Insert {
                info: d.info,
                block_handle: d.block_handle,
                position: d.block_position_ocs,
                scale: d.block_scale,
                rotation: d.block_rotation,
                extrusion: d.extrusion,
                attributes: None,
                columns: 1,
                rows: 1,
                column_spacing: 0.,
                row_spacing: 0.,
            });
        }
        let instances = drawing.place_with_attributes(limits, &attached)?;
        report.placements(&instances, &dims, &attrs);
        Ok((
            DisplayScene {
                drawing,
                metadata: self.metadata,
                instances,
                report,
            },
            attached,
        ))
    }
}
