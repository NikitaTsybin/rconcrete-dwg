use super::{cp1251, encode_plan, Plan, Record, Result, MODEL};
use crate::{geometry::bulge_arc, Limits};
use std::{
    collections::BTreeMap,
    f64::consts::{FRAC_PI_2, TAU},
};

pub(super) struct PathData {
    pub vertices: Vec<[f64; 3]>,
    pub closed: bool,
    pub z: f64,
    layer: String,
}

/// A new R2000 model-space drawing. All lengths are in millimetres.
/// This builder never fabricates an external-editor passport.
#[derive(Default)]
pub struct DwgWriter {
    paths: Vec<PathData>,
    layers: BTreeMap<String, (String, String)>,
    count: usize,
    bounds: Option<[f64; 6]>,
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
        if n < 2 || n > limits.max_vertices - self.count || self.paths.len() >= limits.max_instances
        {
            return Err("Invalid vertex count or drawing limit exceeded".into());
        }
        if !z.is_finite() || !vertices.iter().flatten().all(|v| v.is_finite()) {
            return Err("Expected finite coordinates and bulges".into());
        }
        if !closed && vertices[n - 1][2] != 0. {
            return Err("Last bulge on an open path must be zero".into());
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
        if !view(bounds).iter().all(|v| v.is_finite()) {
            return Err("Drawing extents overflow".into());
        }
        if layer != "0" {
            self.layers
                .entry(key)
                .or_insert_with(|| (layer.to_owned(), aci));
        }
        self.paths.push(PathData {
            vertices,
            closed,
            z,
            layer: layer.to_owned(),
        });
        self.bounds = Some(bounds);
        self.count += n;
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
                id: 0x1002 + i as u32,
                tags: vec![(2, name.as_str()), (62, color.as_str())],
                path: None,
            })
            .collect();
        let first = 0x1002 + layers.len() as u32;
        let items = self
            .paths
            .iter()
            .enumerate()
            .map(|(i, path)| Record {
                kind: "LWPOLYLINE",
                id: first + i as u32,
                tags: vec![(8, path.layer.as_str())],
                path: Some(path),
            })
            .collect();
        encode_plan(Plan {
            ext,
            view: view(ext),
            app: 0,
            manifest: None,
            layers,
            blocks: BTreeMap::new(),
            owned: BTreeMap::from([(MODEL, items)]),
        })
    }
}

fn view([x, y, _, u, v, _]: [f64; 6]) -> [f64; 4] {
    let h = (v - y).max((u - x) / 1.5).max(1.) * 1.1;
    [h, 1.5 * h, x * 0.5 + u * 0.5, y * 0.5 + v * 0.5]
}
