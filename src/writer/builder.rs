use super::{cp1251, encode_plan, Plan, Record, Result, MODEL};
use crate::{geometry::bulge_arc, Limits};
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, TAU},
};

pub(super) enum Shape {
    Path {
        vertices: Vec<[f64; 3]>,
        closed: bool,
        z: f64,
    },
    Line([f64; 3], [f64; 3]),
    Round {
        center: [f64; 3],
        radius: f64,
        angles: Option<[f64; 2]>,
    },
    Label(Label, super::catalog::Reference),
    Hatch(Box<crate::Hatch>),
    Dim(Box<super::dimension::Prepared>),
}

impl Shape {
    pub fn kind(&self) -> &'static str {
        match self {
            Self::Path { .. } => "LWPOLYLINE",
            Self::Line(..) => "LINE",
            Self::Round { angles: None, .. } => "CIRCLE",
            Self::Round {
                angles: Some(_), ..
            } => "ARC",
            Self::Label(..) => "MTEXT",
            Self::Hatch(_) => "HATCH",
            Self::Dim(_) => "DIMENSION",
        }
    }
}

/// Model space MTEXT. Angles are in radians. Use DWG paragraph codes in text.
#[derive(Clone, Debug)]
pub struct Label {
    pub insertion: [f64; 3],
    pub height: f64,
    pub rotation: f64,
    pub width: f64,
    pub attachment: u16,
    pub exact_spacing: bool,
    pub line_spacing_factor: f64,
    pub text: String,
}

impl Label {
    pub fn new(insertion: [f64; 3], height: f64, text: impl Into<String>) -> Self {
        Self {
            insertion,
            height,
            text: text.into(),
            rotation: 0.,
            width: 0.,
            attachment: 1,
            exact_spacing: false,
            line_spacing_factor: 1.,
        }
    }
    pub(super) fn axis(&self) -> [f64; 3] {
        [self.rotation.cos(), self.rotation.sin(), 0.]
    }
}

/// A new R2000 model-space drawing. All lengths are in millimetres.
/// This builder never fabricates an external-editor passport.
#[derive(Default)]
pub struct DwgWriter {
    pub(super) catalog: super::catalog::Catalog,
    pub(super) items: Vec<(String, Shape)>,
    pub(super) layers: BTreeMap<String, (String, String)>,
    count: usize,
    hatch_count: usize,
    dimension_count: usize,
    pub(super) bounds: Option<[f64; 6]>,
}

fn extend(bounds: &mut [f64; 6], x: f64, y: f64, z: f64) {
    for (i, v) in [x, y, z].into_iter().enumerate() {
        bounds[i] = bounds[i].min(v);
        bounds[i + 3] = bounds[i + 3].max(v);
    }
}

impl DwgWriter {
    /// Each vertex is [x, y, bulge]. The bulge belongs to the outgoing
    /// segment. Use zero on the last vertex of an open path.
    pub fn add_polyline(
        &mut self,
        layer: &str,
        color: u8,
        vertices: Vec<[f64; 3]>,
        closed: bool,
        z: f64,
    ) -> Result<()> {
        let limits = Limits::default();
        let n = vertices.len();
        if n < 2 || n > limits.max_vertices - self.count || self.items.len() >= limits.max_instances
        {
            return Err("Invalid vertex count or drawing limit exceeded".into());
        }
        if !z.is_finite() || !vertices.iter().flatten().all(|v| v.is_finite()) {
            return Err("Expected finite coordinates and bulges".into());
        }
        if !closed && vertices[n - 1][2] != 0. {
            return Err("Last bulge on an open path must be zero".into());
        }
        let [x, y, _] = vertices[0];
        let mut bounds = self.bounds.unwrap_or([x, y, z, x, y, z]);
        for (i, &[x, y, b]) in vertices.iter().enumerate() {
            extend(&mut bounds, x, y, z);
            if !closed && i + 1 == n {
                break;
            }
            let [u, v, _] = vertices[(i + 1) % n];
            if x == u && y == v {
                return Err("Zero-length polyline segment".into());
            }
            if let Some(arc) = bulge_arc([x, y], [u, v], b).map_err(|e| e.to_string())? {
                // Include the extrema swept by the arc, including major arcs.
                for (k, (dx, dy)) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)]
                    .into_iter()
                    .enumerate()
                {
                    let delta = (k as f64 * FRAC_PI_2 - arc.start_angle) * arc.sweep.signum();
                    if delta.rem_euclid(TAU) <= arc.sweep.abs() {
                        extend(
                            &mut bounds,
                            arc.center[0] + dx * arc.radius,
                            arc.center[1] + dy * arc.radius,
                            z,
                        );
                    }
                }
            }
        }
        self.push(
            layer,
            color,
            bounds,
            Shape::Path {
                vertices,
                closed,
                z,
            },
        )?;
        self.count += n;
        Ok(())
    }

    /// Write independent contours in model space. Use Hatch::detached to
    /// explicitly discard associations when transferring from another drawing.
    pub fn add_hatch(&mut self, layer: &str, color: u8, h: crate::Hatch) -> Result<()> {
        let (mut bounds, n) =
            super::hatch::validate(&h, Limits::default().max_hatch_items - self.hatch_count)?;
        if let Some([x, y, z, u, v, w]) = self.bounds {
            extend(&mut bounds, x, y, z);
            extend(&mut bounds, u, v, w);
        }
        self.push(layer, color, bounds, Shape::Hatch(Box::new(h)))?;
        self.hatch_count += n;
        Ok(())
    }
    /// Add a native dimension with its own regenerable picture block.
    pub fn add_dimension(&mut self, layer: &str, color: u8, s: super::DimensionSpec) -> Result<()> {
        self.dimension(layer, color, s, None)
    }
    /// Use a named DIMSTYLE, retaining only actual per-entity overrides.
    pub fn add_styled_dimension(
        &mut self,
        layer: &str,
        color: u8,
        mut spec: super::DimensionSpec,
        name: &str,
        overrides: crate::overrides::Variables,
    ) -> Result<()> {
        let binding = super::dimension::Binding::new(&self.catalog, &mut spec, name, overrides)?;
        self.dimension(layer, color, spec, Some(binding))
    }
    pub(super) fn dimension(
        &mut self,
        layer: &str,
        color: u8,
        s: super::DimensionSpec,
        binding: Option<super::dimension::Binding>,
    ) -> Result<()> {
        if self.dimension_count + self.catalog.arrows.len() >= 32765 {
            return Err("R2000 block table limit".into());
        }
        let (dim, mut bounds) =
            super::dimension::Prepared::build(s, self.dimension_count + 1, binding)?;
        if let Some([x, y, z, u, v, w]) = self.bounds {
            extend(&mut bounds, x, y, z);
            extend(&mut bounds, u, v, w);
        }
        self.push(layer, color, bounds, Shape::Dim(Box::new(dim)))?;
        self.dimension_count += 1;
        Ok(())
    }
    pub(super) fn pictures(&self) -> (Vec<(usize, &super::dimension::Prepared)>, usize) {
        let mut next = self.catalog.first_layer() + self.layers.len() + self.items.len();
        let mut result = Vec::with_capacity(self.dimension_count);
        for (_, shape) in &self.items {
            if let Shape::Dim(d) = shape {
                result.push((next, d.as_ref()));
                next += 3 + d.picture.len();
            }
        }
        (result, next)
    }

    /// One validated drawing, two independent serializers.
    pub fn write(&self, format: crate::cad::Format) -> Result<Vec<u8>> {
        match format {
            crate::cad::Format::Dwg => self.to_bytes(),
            crate::cad::Format::Dxf => super::ascii::encode(self),
        }
    }

    pub fn add_line(
        &mut self,
        layer: &str,
        color: u8,
        start: [f64; 3],
        end: [f64; 3],
    ) -> Result<()> {
        if start == end || start.iter().chain(&end).any(|x| !x.is_finite()) {
            return Err("Invalid LINE endpoints".into());
        }
        let mut b = self
            .bounds
            .unwrap_or([start[0], start[1], start[2], start[0], start[1], start[2]]);
        for [x, y, z] in [start, end] {
            extend(&mut b, x, y, z)
        }
        self.push(layer, color, b, Shape::Line(start, end))
    }

    pub fn add_circle(
        &mut self,
        layer: &str,
        color: u8,
        center: [f64; 3],
        radius: f64,
    ) -> Result<()> {
        self.round(layer, color, center, radius, None)
    }

    /// Counterclockwise, radians, in a plane parallel to XY.
    pub fn add_arc(
        &mut self,
        layer: &str,
        color: u8,
        center: [f64; 3],
        radius: f64,
        start: f64,
        end: f64,
    ) -> Result<()> {
        self.round(
            layer,
            color,
            center,
            radius,
            Some([start.rem_euclid(TAU), end.rem_euclid(TAU)]),
        )
    }

    fn round(
        &mut self,
        layer: &str,
        color: u8,
        center: [f64; 3],
        radius: f64,
        angles: Option<[f64; 2]>,
    ) -> Result<()> {
        if center.iter().any(|x| !x.is_finite()) || !radius.is_finite() || radius <= 0. {
            return Err("Invalid center or radius".into());
        }
        let [x, y, z] = center;
        let mut b = self.bounds;
        let mut include = |dx: f64, dy: f64| {
            let (u, v) = (x + dx * radius, y + dy * radius);
            extend(b.get_or_insert([u, v, z, u, v, z]), u, v, z);
        };
        if let Some([a, e]) = angles {
            if !a.is_finite() || !e.is_finite() || a == e {
                return Err("Invalid ARC angles".into());
            }
            for t in [a, e] {
                include(t.cos(), t.sin())
            }
        }
        for (i, (dx, dy)) in [(1., 0.), (0., 1.), (-1., 0.), (0., -1.)]
            .into_iter()
            .enumerate()
        {
            if angles.is_none_or(|[a, e]| {
                (i as f64 * FRAC_PI_2 - a).rem_euclid(TAU) <= (e - a).rem_euclid(TAU)
            }) {
                include(dx, dy)
            }
        }
        self.push(
            layer,
            color,
            b.ok_or("Empty curve")?,
            Shape::Round {
                center,
                radius,
                angles,
            },
        )
    }

    /// No font is assumed for extents. Only the insertion point contributes.
    pub fn add_mtext(&mut self, layer: &str, color: u8, label: Label) -> Result<()> {
        self.add_styled_mtext(layer, color, label, "Standard")
    }
    pub fn add_styled_mtext(
        &mut self,
        layer: &str,
        color: u8,
        label: Label,
        name: &str,
    ) -> Result<()> {
        let style = self.catalog.text_ref(name)?;
        label.validate()?;
        let [x, y, z] = label.insertion;
        let mut b = self.bounds.unwrap_or([x, y, z, x, y, z]);
        extend(&mut b, x, y, z);
        self.push(layer, color, b, Shape::Label(label, style))
    }

    fn push(&mut self, layer: &str, color: u8, bounds: [f64; 6], shape: Shape) -> Result<()> {
        if self.items.len() >= Limits::default().max_instances
            || bounds.iter().any(|x| !x.is_finite())
        {
            return Err("Invalid extents or drawing limit".into());
        }
        if layer.trim() != layer
            || layer.is_empty()
            || layer.len() > 1020
            || layer
                .chars()
                .any(|c| c.is_control() || "<>/\\\":;?*|=,\u{60}".contains(c))
            || cp1251(layer)?.len() > 255
        {
            return Err("Invalid DWG layer name".into());
        }
        let key = layer.to_lowercase();
        if color == 0 || (layer == "0" && color != 7) {
            return Err("Expected ACI 1..255, layer 0 uses 7".into());
        }
        let aci = color.to_string();
        if let Some((name, existing)) = self.layers.get(&key) {
            if name != layer || existing != &aci {
                return Err("Conflicting layer name or color".into());
            }
        } else if self.layers.len() >= 32766 {
            return Err("Too many layers".into());
        }
        if !view(bounds).iter().all(|v| v.is_finite()) {
            return Err("Drawing extents overflow".into());
        }
        if layer != "0" {
            self.layers
                .entry(key)
                .or_insert_with(|| (layer.to_owned(), aci));
        }
        self.items.push((layer.to_owned(), shape));
        self.bounds = Some(bounds);
        Ok(())
    }

    /// Return binary AC1015 bytes, preserving the builder for further additions.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let ext = self.bounds.ok_or("Cannot write an empty drawing")?;
        let layers: Vec<_> = self
            .layers
            .values()
            .enumerate()
            .map(|(i, (name, color))| Record {
                kind: "LAYER",
                id: self.catalog.first_layer() as u32 + i as u32,
                tags: vec![(2, name.as_str()), (62, color.as_str())],
                shape: None,
            })
            .collect();
        let first = self.catalog.first_layer() as u32 + layers.len() as u32;
        let items = self
            .items
            .iter()
            .enumerate()
            .map(|(i, (layer, shape))| Record {
                kind: shape.kind(),
                id: first + i as u32,
                tags: vec![(8, layer.as_str())],
                shape: Some(shape),
            })
            .collect();
        let mut blocks = BTreeMap::new();
        let mut owned = BTreeMap::from([(MODEL, items)]);
        let (pictures, _) = self.pictures();
        for (id, name, picture) in pictures
            .iter()
            .map(|(i, d)| (*i, d.name.as_str(), d.picture.as_slice()))
            .chain(self.catalog.arrow_shapes())
        {
            let h = id as u32;
            blocks.insert(name, h);
            let mut list = vec![Record {
                kind: "BLOCK",
                id: h + 1,
                tags: vec![(2, name), (10, "0"), (20, "0")],
                shape: None,
            }];
            list.extend(picture.iter().enumerate().map(|(i, shape)| Record {
                kind: shape.kind(),
                id: h + 3 + i as u32,
                tags: vec![(8, "0")],
                shape: Some(shape),
            }));
            list.push(Record {
                kind: "ENDBLK",
                id: h + 2,
                tags: vec![],
                shape: None,
            });
            owned.insert(h, list);
        }
        encode_plan(
            Plan {
                ext,
                view: view(ext),
                app: 0,
                manifest: None,
                layers,
                blocks,
                owned,
            },
            Some(&self.catalog),
        )
    }
}

fn view([x, y, _, u, v, _]: [f64; 6]) -> [f64; 4] {
    let h = (v - y).max((u - x) / 1.5).max(1.) * 1.1;
    [h, 1.5 * h, x * 0.5 + u * 0.5, y * 0.5 + v * 0.5]
}

impl Label {
    pub(super) fn validate(&self) -> Result<()> {
        let [x, y, z] = self.insertion;
        if [x, y, z, self.height, self.rotation, self.width]
            .iter()
            .any(|v| !v.is_finite())
            || self.height <= 0.
            || self.width < 0.
            || !(1..=9).contains(&self.attachment)
            || !(0.25..=4.).contains(&self.line_spacing_factor)
            || self.text.is_empty()
            || self.text.chars().any(|c| c.is_control())
            || self.text.len() > 65532
            || cp1251(&self.text)?.len() > 32766
        {
            return Err("Invalid AC1015 MTEXT".into());
        }
        Ok(())
    }
}
