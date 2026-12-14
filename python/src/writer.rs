use super::DwgError;
use pyo3::{prelude::*, types::PyBytes};
use rconcrete_dwg::{write_dwg_from_dxf, DwgWriter};
use std::{
    fs::{File, OpenOptions},
    io::{Read, Write},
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
impl Writer {
    #[new]
    fn new() -> Self {
        Self(DwgWriter::default())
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

    /// Return the DWG as immutable bytes.
    fn to_bytes<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyBytes>> {
        let data = py.detach(|| self.0.to_bytes()).map_err(DwgError::new_err)?;
        Ok(PyBytes::new(py, &data))
    }

    /// Write a new DWG file. Never overwrite an existing file.
    fn write(&self, py: Python<'_>, path: PathBuf) -> PyResult<()> {
        py.detach(|| save(&path, &self.0.to_bytes().map_err(DwgError::new_err)?))
    }
}

/// Encode a fresh UTF-8 DXF export from FEM, preserving its IDs and passport.
#[pyfunction]
pub fn dwg_from_dxf<'py>(
    py: Python<'py>,
    data: &Bound<'_, PyBytes>,
) -> PyResult<Bound<'py, PyBytes>> {
    let bytes = data.as_bytes();
    let out = py
        .detach(|| write_dwg_from_dxf(bytes))
        .map_err(DwgError::new_err)?;
    Ok(PyBytes::new(py, &out))
}

/// Convert a fresh FEM DXF export to a new R2000 DWG file.
#[pyfunction]
pub fn write_from_dxf(py: Python<'_>, source: PathBuf, destination: PathBuf) -> PyResult<()> {
    py.detach(|| {
        let mut data = Vec::new();
        File::open(source)?
            .take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut data)?;
        let out = write_dwg_from_dxf(&data).map_err(DwgError::new_err)?;
        save(&destination, &out)
    })
}
