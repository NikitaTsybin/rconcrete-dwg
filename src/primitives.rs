//! Additional CAD primitives. Coordinates are in the owning block's frame.
use crate::{common::CommonEntity, EntityInfo, Result};

#[derive(Clone, Debug, PartialEq)]
pub struct Point {
    pub info: EntityInfo,
    pub position: [f64; 3],
    pub thickness: f64,
    pub extrusion: [f64; 3],
    pub angle: f64,
}
impl Point {
    pub(crate) fn decode(mut c: CommonEntity<'_>) -> Result<Self> {
        let r = &mut c.streams.data;
        let position = [r.bit_double()?, r.bit_double()?, r.bit_double()?];
        let thickness = r.thickness()?;
        let extrusion = r.extrusion()?;
        crate::geometry::Ocs::new(extrusion)?;
        let angle = r.bit_double()?;
        Ok(Self {
            position,
            thickness,
            extrusion,
            angle,
            info: c.finish()?,
        })
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Face3d {
    pub info: EntityInfo,
    pub vertices: [[f64; 3]; 4],
    pub invisible_edges: u16,
}
impl Face3d {
    pub fn corners(&self) -> &[[f64; 3]] {
        &self.vertices[..if self.vertices[2] == self.vertices[3] {
            3
        } else {
            4
        }]
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub info: EntityInfo,
    pub vertices_ocs: [[f64; 3]; 4],
    pub extrusion: [f64; 3],
    pub thickness: f64,
}
impl Solid {
    /// Boundary in the block frame. DXF stores the last two corners in reverse order.
    pub fn corners(&self) -> Result<Vec<[f64; 3]>> {
        let m = crate::geometry::Ocs::new(self.extrusion)?;
        let [a, b, c, d] = self.vertices_ocs;
        let mut out = vec![a, b, d];
        if c != d {
            out.push(c);
        }
        out.into_iter().map(|p| m.to_world(p)).collect()
    }
}
