use super::DwgError;
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict},
};
use rconcrete_dwg::DwgWriter;
use rconcrete_dwg::{
    cad::{DimStyle, DimensionSpec, Format, Label, TextStyle, TrueType},
    dimensions::DimensionKind,
    hatches::{Boundary, BoundaryGeometry, Hatch, HatchVertex, Pattern, PatternLine},
    styles::{Color, Value},
};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
};

fn save(path: &Path, data: &[u8]) -> PyResult<()> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(data)?;
    file.flush()?;
    Ok(())
}

/// Create an R2000 drawing in millimetres. Does not modify an existing Drawing.
#[pyclass(module = "rconcretedwg")]
pub struct Writer(DwgWriter);

#[pymethods]
#[allow(clippy::too_many_arguments)]
impl Writer {
    #[new]
    fn new() -> Self {
        Self(DwgWriter::default())
    }

    #[pyo3(signature=(position, *,layer="0",color=7))]
    fn add_point(&mut self, position: Vec<f64>, layer: &str, color: u8) -> PyResult<u64> {
        self.0
            .add_point(layer, color, point(&position)?)
            .map_err(DwgError::new_err)
    }
    #[getter]
    fn last_id(&self) -> Option<u64> {
        self.0.last_id()
    }
    #[pyo3(signature=(name,base=None))]
    fn begin_block(&mut self, name: &str, base: Option<Vec<f64>>) -> PyResult<u64> {
        self.0
            .begin_block(name, point(base.as_deref().unwrap_or(&[0., 0.]))?)
            .map_err(DwgError::new_err)
    }
    fn end_block(&mut self) -> PyResult<()> {
        self.0.end_block().map_err(DwgError::new_err)
    }
    #[pyo3(signature=(block,position,*,rotation=0.,scale=None,layer="0",color=7))]
    fn add_insert(
        &mut self,
        block: u64,
        position: Vec<f64>,
        rotation: f64,
        scale: Option<[f64; 3]>,
        layer: &str,
        color: u8,
    ) -> PyResult<u64> {
        self.0
            .add_insert(
                layer,
                color,
                block,
                point(&position)?,
                rotation,
                scale.unwrap_or([1.; 3]),
            )
            .map_err(DwgError::new_err)
    }
    fn register_app(&mut self, name: &str) -> PyResult<u64> {
        self.0.register_app(name).map_err(DwgError::new_err)
    }
    fn set_xdata(&mut self, id: u64, app: &str, tags: &Bound<'_, PyAny>) -> PyResult<()> {
        self.0
            .set_xdata(id, app, super::user::parse(tags, true)?)
            .map_err(DwgError::new_err)
    }
    #[pyo3(signature=(path,*,owner=None))]
    fn ensure_dictionary(&mut self, path: Vec<String>, owner: Option<u64>) -> PyResult<u64> {
        self.0
            .ensure_dictionary(owner, &path.iter().map(String::as_str).collect::<Vec<_>>())
            .map_err(DwgError::new_err)
    }
    fn put_xrecord(
        &mut self,
        dictionary: u64,
        key: &str,
        tags: &Bound<'_, PyAny>,
    ) -> PyResult<u64> {
        self.0
            .put_xrecord(dictionary, key, super::user::parse(tags, false)?)
            .map_err(DwgError::new_err)
    }
    fn preflight(&self, py: Python<'_>, format: &str) -> PyResult<()> {
        let f = super::user::format(format)?;
        py.detach(|| self.0.preflight(f)).map_err(DwgError::new_err)
    }
    fn write_with_map<'py>(
        &self,
        py: Python<'py>,
        format: &str,
    ) -> PyResult<super::user::Output<'py>> {
        let f = super::user::format(format)?;
        super::user::result(py, py.detach(|| self.0.write_with_map(f)))
    }
    /// Add an XY polyline. One signed bulge per segment, including the closing
    /// segment when closed. The ACI color belongs to the layer.
    #[pyo3(signature=(vertices, *, closed=false, layer="0", color=7, elevation=0.0, bulges=None))]
    fn add_polyline(
        &mut self,
        vertices: Vec<[f64; 2]>,
        closed: bool,
        layer: &str,
        color: u8,
        elevation: f64,
        bulges: Option<Vec<f64>>,
    ) -> PyResult<()> {
        let n = vertices.len();
        if bulges
            .as_ref()
            .is_some_and(|b| b.len() != if closed { n } else { n.saturating_sub(1) })
        {
            return Err(DwgError::new_err("Expected one bulge per segment"));
        }
        let mut bulges = bulges.unwrap_or_default().into_iter();
        let points = vertices
            .into_iter()
            .map(|[x, y]| [x, y, bulges.next().unwrap_or(0.)])
            .collect();
        self.0
            .add_polyline(layer, color, points, closed, elevation)
            .map_err(DwgError::new_err)
    }

    /// Add a straight segment. A missing Z coordinate defaults to zero.
    #[pyo3(signature=(start, end, *, layer="0", color=7))]
    fn add_line(&mut self, start: Vec<f64>, end: Vec<f64>, layer: &str, color: u8) -> PyResult<()> {
        self.0
            .add_line(layer, color, point(&start)?, point(&end)?)
            .map_err(DwgError::new_err)
    }

    #[pyo3(signature=(center, radius, *, layer="0", color=7))]
    fn add_circle(
        &mut self,
        center: Vec<f64>,
        radius: f64,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        self.0
            .add_circle(layer, color, point(&center)?, radius)
            .map_err(DwgError::new_err)
    }

    /// Angles are in radians, counterclockwise.
    #[pyo3(signature=(center, radius, start, end, *, layer="0", color=7))]
    fn add_arc(
        &mut self,
        center: Vec<f64>,
        radius: f64,
        start: f64,
        end: f64,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        self.0
            .add_arc(layer, color, point(&center)?, radius, start, end)
            .map_err(DwgError::new_err)
    }

    /// Register a named STYLE. A font file name is a reference, not embedded data.
    #[pyo3(signature=(name, font_file, *, family=None, flags=0, width_factor=1.0, fixed_height=0.0, oblique=0.0, big_font="", vertical=false))]
    fn add_text_style(
        &mut self,
        name: &str,
        font_file: &str,
        family: Option<String>,
        flags: u32,
        width_factor: f64,
        fixed_height: f64,
        oblique: f64,
        big_font: &str,
        vertical: bool,
    ) -> PyResult<()> {
        let mut t = TextStyle::new(name, font_file);
        if family.is_none() && flags != 0 {
            return Err(DwgError::new_err("Font flags require a family"));
        }
        t.truetype = family.map(|family| TrueType {
            family,
            flags,
            application: 0,
        });
        t.width_factor = width_factor;
        t.fixed_height = fixed_height;
        t.oblique = oblique;
        t.big_font = big_font.into();
        t.vertical = vertical;
        self.0.add_text_style(t).map_err(DwgError::new_err)
    }

    /// Register a DIMSTYLE using DXF property codes. Arrows are leader, common, first, second.
    #[pyo3(signature=(name, text_style="Standard", *, variables=None, arrows=None))]
    fn add_dim_style(
        &mut self,
        name: &str,
        text_style: &str,
        variables: Option<&Bound<'_, PyDict>>,
        arrows: Option<[Option<String>; 4]>,
    ) -> PyResult<()> {
        let mut style = DimStyle::new(name);
        if let Some(fields) = variables {
            for (key, value) in fields.iter() {
                let k = key.extract::<u16>()?;
                let v = match style.variables.get(&k) {
                    Some(Value::Real(_)) => Value::Real(value.extract()?),
                    Some(Value::Text(_)) => Value::Text(value.extract()?),
                    Some(Value::Flag(_)) => Value::Flag(value.extract()?),
                    Some(Value::Short(_)) => Value::Short(value.extract()?),
                    Some(Value::Color(_)) => Value::Color(Color {
                        index: value.extract()?,
                        packed: None,
                        name: None,
                        book: None,
                    }),
                    None if matches!(k, 69 | 90) => Value::Short(value.extract()?),
                    _ => return Err(DwgError::new_err(format!("Unsupported DIMSTYLE code {k}"))),
                };
                style.variables.insert(k, v);
            }
        }
        let arrows = arrows.unwrap_or_default();
        self.0
            .add_dim_style(style, text_style, arrows.each_ref().map(|s| s.as_deref()))
            .map_err(DwgError::new_err)
    }

    /// Place an MTEXT. Use CAD paragraph markers and a rotation in radians.
    #[pyo3(signature=(insertion, height, text, *, style="Standard", rotation=0.0, width=0.0, attachment=1, spacing=1.0, exact=false, layer="0", color=7))]
    fn add_mtext(
        &mut self,
        insertion: Vec<f64>,
        height: f64,
        text: &str,
        style: &str,
        rotation: f64,
        width: f64,
        attachment: u16,
        spacing: f64,
        exact: bool,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let mut label = Label::new(point(&insertion)?, height, text);
        label.rotation = rotation;
        label.width = width;
        label.attachment = attachment;
        label.line_spacing_factor = spacing;
        label.exact_spacing = exact;
        self.0
            .add_styled_mtext(layer, color, label, style)
            .map_err(DwgError::new_err)
    }

    /// Linear dimension projected on the axis at rotation, in radians.
    #[pyo3(signature=(first,second,definition, *, rotation=0.0,style=None,text="",text_position=None,layer="0",color=7))]
    fn add_linear_dimension(
        &mut self,
        first: Vec<f64>,
        second: Vec<f64>,
        definition: Vec<f64>,
        rotation: f64,
        style: Option<&str>,
        text: &str,
        text_position: Option<Vec<f64>>,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let d = DimensionSpec::linear(
            point(&first)?,
            point(&second)?,
            point(&definition)?,
            rotation,
        );
        self.dimension(d, style, text, text_position, layer, color)
    }

    #[pyo3(signature=(first,second,definition, *, style=None,text="",text_position=None,layer="0",color=7))]
    fn add_aligned_dimension(
        &mut self,
        first: Vec<f64>,
        second: Vec<f64>,
        definition: Vec<f64>,
        style: Option<&str>,
        text: &str,
        text_position: Option<Vec<f64>>,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let d = DimensionSpec::aligned(point(&first)?, point(&second)?, point(&definition)?);
        self.dimension(d, style, text, text_position, layer, color)
    }

    #[pyo3(signature=(center,chord, *, leader=0.0,style=None,text="",text_position=None,layer="0",color=7))]
    fn add_radius_dimension(
        &mut self,
        center: Vec<f64>,
        chord: Vec<f64>,
        leader: f64,
        style: Option<&str>,
        text: &str,
        text_position: Option<Vec<f64>>,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let d = DimensionSpec::new(
            DimensionKind::Radius {
                chord: point(&chord)?,
                leader,
            },
            point(&center)?,
        );
        self.dimension(d, style, text, text_position, layer, color)
    }

    #[pyo3(signature=(center,first,second,arc_point, *, style=None,text="",text_position=None,layer="0",color=7))]
    fn add_angular_dimension(
        &mut self,
        center: Vec<f64>,
        first: Vec<f64>,
        second: Vec<f64>,
        arc_point: Vec<f64>,
        style: Option<&str>,
        text: &str,
        text_position: Option<Vec<f64>>,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let d = DimensionSpec::new(
            DimensionKind::Angular3 {
                first: point(&first)?,
                second: point(&second)?,
                center: point(&center)?,
            },
            point(&arc_point)?,
        );
        self.dimension(d, style, text, text_position, layer, color)
    }

    /// Planar polygon with optional inner loops. Each pattern line is
    /// (angle_radians, origin_xy, offset_xy, dashes) in final drawing units.
    #[pyo3(signature=(outline, *, holes=None, pattern=None, lines=None, elevation=0.0,layer="0",color=7))]
    fn add_hatch(
        &mut self,
        outline: Vec<[f64; 2]>,
        holes: Option<Vec<Vec<[f64; 2]>>>,
        pattern: Option<&str>,
        lines: Option<Vec<PatternRow>>,
        elevation: f64,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        let paths = std::iter::once(outline)
            .chain(holes.unwrap_or_default())
            .enumerate()
            .map(|(i, mut points)| {
                if points.len() > 1 && points.first() == points.last() {
                    points.pop();
                }
                Boundary {
                    flags: if i == 0 { 3 } else { 2 },
                    object_handles: vec![],
                    geometry: BoundaryGeometry::Polyline {
                        closed: true,
                        bulges_present: false,
                        vertices: points
                            .into_iter()
                            .map(|point| HatchVertex { point, bulge: 0. })
                            .collect(),
                    },
                }
            })
            .collect();
        let mut h = match (pattern, lines) {
            (None, None) => Hatch::solid(paths),
            (Some(name), Some(items)) => Hatch::patterned(
                paths,
                name,
                Pattern {
                    angle: 0.,
                    scale: 1.,
                    double_hatch: false,
                    lines: items
                        .into_iter()
                        .map(|(angle, origin, offset, dashes)| PatternLine {
                            angle,
                            origin,
                            offset,
                            dashes,
                        })
                        .collect(),
                },
            ),
            _ => {
                return Err(DwgError::new_err(
                    "Specify both pattern and lines, or neither",
                ))
            }
        };
        h.elevation = elevation;
        self.0.add_hatch(layer, color, h).map_err(DwgError::new_err)
    }

    /// Serialize the current drawing as DWG (default) or text DXF.
    #[pyo3(signature=(*,format="dwg"))]
    fn to_bytes<'py>(&self, py: Python<'py>, format: &str) -> PyResult<Bound<'py, PyBytes>> {
        let format = match format.to_ascii_lowercase().as_str() {
            "dwg" => Format::Dwg,
            "dxf" => Format::Dxf,
            _ => return Err(DwgError::new_err("Expected 'dwg' or 'dxf'")),
        };
        let data = py
            .detach(|| self.0.write(format))
            .map_err(DwgError::new_err)?;
        Ok(PyBytes::new(py, &data))
    }

    /// Write text DXF for a .dxf path and DWG otherwise. Never overwrite an existing file.
    fn write(&self, py: Python<'_>, path: PathBuf) -> PyResult<()> {
        let format = if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dxf"))
        {
            Format::Dxf
        } else {
            Format::Dwg
        };
        py.detach(|| save(&path, &self.0.write(format).map_err(DwgError::new_err)?))
    }
}
type PatternRow = (f64, [f64; 2], [f64; 2], Vec<f64>);
fn point(v: &[f64]) -> PyResult<[f64; 3]> {
    match v {
        [x, y] => Ok([*x, *y, 0.]),
        [x, y, z] => Ok([*x, *y, *z]),
        _ => Err(DwgError::new_err("Expected a 2D or 3D point")),
    }
}
impl Writer {
    fn dimension(
        &mut self,
        mut d: DimensionSpec,
        style: Option<&str>,
        text: &str,
        position: Option<Vec<f64>>,
        layer: &str,
        color: u8,
    ) -> PyResult<()> {
        d.user_text = text.to_owned();
        if let Some(p) = position {
            d.text_midpoint = Some(point(&p)?);
            d.moved = true;
        }
        if let Some(name) = style {
            self.0
                .add_styled_dimension(layer, color, d, name, Default::default())
        } else {
            self.0.add_dimension(layer, color, d)
        }
        .map_err(DwgError::new_err)
    }
}
