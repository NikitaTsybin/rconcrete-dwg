//! DIMENSION, ODA 5.4.1 §§20.4.22–29. Group numbers refer to DXF geometry.
//! Angles are radians. The stored measurement can be stale or unset.
use crate::{
    annotations::{finish_strings, read_string},
    bits::BitReader,
    common::{resolved, CommonEntity},
    CadText, EntityInfo, Result, Version,
};
type Point = [f64; 3];
#[derive(Clone, Debug, PartialEq)]
pub enum DimensionKind {
    ArcLength {
        first: Point,
        second: Point,
        center: Point,
        partial: bool,
        start: f64,
        end: f64,
        has_leader: bool,
        leader_first: Point,
        leader_second: Point,
    },
    Ordinate {
        feature: Point,
        leader: Point,
        flags: u8,
    },
    Linear {
        first: Point,
        second: Point,
        oblique: f64,
        rotation: f64,
    },
    Aligned {
        first: Point,
        second: Point,
        oblique: f64,
    },
    Angular3 {
        first: Point,
        second: Point,
        center: Point,
    },
    Angular2 {
        first: Point,
        second: Point,
        third: Point,
        arc_point_ocs: Point,
    },
    Radius {
        chord: Point,
        leader: f64,
    },
    Diameter {
        chord: Point,
        leader: f64,
    },
}
#[derive(Clone, Debug, PartialEq)]
pub struct Dimension {
    pub info: EntityInfo,
    pub kind: DimensionKind,
    pub object_type: u16,
    pub extension: crate::overrides::Extension,
    pub version: Option<u8>,
    pub style_handle: u64,
    pub block_handle: u64,
    /// Group 10 in the parent coordinate system.
    pub definition: Point,
    pub extrusion: Point,
    pub text_midpoint_ocs: Point,
    pub flags: u8,
    pub user_text: CadText,
    pub text_rotation: f64,
    pub horizontal_direction: f64,
    pub block_scale: Point,
    pub block_rotation: f64,
    pub block_position_ocs: Point,
    pub attachment: u16,
    pub spacing_style: u16,
    pub spacing_factor: f64,
    pub measurement: f64,
    pub unknown_bit: Option<bool>,
    pub flip_arrows: [bool; 2],
}
fn point(r: &mut BitReader<'_>) -> Result<Point> {
    Ok([r.bit_double()?, r.bit_double()?, r.bit_double()?])
}
pub(crate) fn read(
    mut c: CommonEntity<'_>,
    mut strings: Option<BitReader<'_>>,
    cp: u16,
    v: Version,
    ty: u16,
    extension: crate::overrides::Extension,
) -> Result<Dimension> {
    let r = &mut c.streams.data;
    let version = if matches!(v, Version::R2010 | Version::R2013 | Version::R2018) {
        Some(r.byte()?)
    } else {
        None
    };
    let extrusion = point(r)?;
    let text_midpoint_ocs = [r.raw_double()?, r.raw_double()?, r.bit_double()?];
    let flags = r.byte()?;
    let user_text = read_string(&mut c, &mut strings, cp)?;
    finish_strings(&strings)?;
    let r = &mut c.streams.data;
    let text_rotation = r.bit_double()?;
    let horizontal_direction = r.bit_double()?;
    let block_scale = point(r)?;
    let block_rotation = r.bit_double()?;
    let attachment = r.bit_short()?;
    let spacing_style = r.bit_short()?;
    let spacing_factor = r.bit_double()?;
    let measurement = r.bit_double()?;
    let (unknown_bit, flip_arrows) = if v == Version::R2000 {
        (None, [false; 2])
    } else {
        (Some(r.bit()?), [r.bit()?, r.bit()?])
    };
    let block_position_ocs = [r.raw_double()?, r.raw_double()?, text_midpoint_ocs[2]];
    use DimensionKind::*;
    let (definition, kind) = match ty {
        // Called for a dynamic class only after checking both class names and its entity flag.
        500.. => (
            point(r)?,
            ArcLength {
                first: point(r)?,
                second: point(r)?,
                center: point(r)?,
                partial: r.bit()?,
                start: r.bit_double()?,
                end: r.bit_double()?,
                has_leader: r.bit()?,
                leader_first: point(r)?,
                leader_second: point(r)?,
            },
        ),
        0x14 => (
            point(r)?,
            Ordinate {
                feature: point(r)?,
                leader: point(r)?,
                flags: r.byte()?,
            },
        ),
        0x15 | 0x16 => {
            let first = point(r)?;
            let second = point(r)?;
            let definition = point(r)?;
            let oblique = r.bit_double()?;
            (
                definition,
                if ty == 0x15 {
                    Linear {
                        first,
                        second,
                        oblique,
                        rotation: r.bit_double()?,
                    }
                } else {
                    Aligned {
                        first,
                        second,
                        oblique,
                    }
                },
            )
        }
        0x17 => (
            point(r)?,
            Angular3 {
                first: point(r)?,
                second: point(r)?,
                center: point(r)?,
            },
        ),
        0x18 => {
            let arc_point_ocs = [r.raw_double()?, r.raw_double()?, text_midpoint_ocs[2]];
            let kind = Angular2 {
                first: point(r)?,
                second: point(r)?,
                third: point(r)?,
                arc_point_ocs,
            };
            (point(r)?, kind)
        }
        0x19 => (
            point(r)?,
            Radius {
                chord: point(r)?,
                leader: r.bit_double()?,
            },
        ),
        0x1a => {
            let chord = point(r)?;
            (
                point(r)?,
                Diameter {
                    chord,
                    leader: r.bit_double()?,
                },
            )
        }
        _ => return Err(r.error(crate::ErrorKind::InvalidStructure, "not DIMENSION")),
    };
    let info = c.references()?;
    let style_handle = resolved(&mut c.streams.handles, info.handle)?;
    let block_handle = resolved(&mut c.streams.handles, info.handle)?;
    c.streams.handles_finished()?;
    Ok(Dimension {
        info,
        kind,
        object_type: ty,
        extension,
        version,
        style_handle,
        block_handle,
        definition,
        extrusion,
        text_midpoint_ocs,
        flags,
        user_text,
        text_rotation,
        horizontal_direction,
        block_scale,
        block_rotation,
        block_position_ocs,
        attachment,
        spacing_style,
        spacing_factor,
        measurement,
        unknown_bit,
        flip_arrows,
    })
}

impl Dimension {
    /// Independent projection in parent drawing units, without DIMLFAC or text override.
    /// Only for linear / aligned dimensions. Does not replace group 42.
    pub fn projected_length(&self) -> Result<Option<f64>> {
        use DimensionKind::*;
        let (a, b, rot) = match self.kind {
            Linear {
                first,
                second,
                rotation,
                ..
            } => (first, second, Some(rotation)),
            Aligned { first, second, .. } => (first, second, None),
            _ => return Ok(None),
        };
        let o = crate::geometry::Ocs::new(self.extrusion)?;
        let project = |axis: Point| (0..3).map(|i| (b[i] - a[i]) * axis[i]).sum::<f64>();
        let (x, y) = (project(o.x), project(o.y));
        let v = if let Some(theta) = rot {
            (x * theta.cos() + y * theta.sin()).abs()
        } else {
            x.hypot(y)
        };
        crate::geometry::finite([v])?;
        Ok(Some(v))
    }
}
