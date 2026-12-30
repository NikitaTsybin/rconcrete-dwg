mod annotated;
mod entities;
mod polylines;
mod user;
mod writer;

use std::{fs::File, io::Read, path::PathBuf};

use pyo3::{
    create_exception,
    exceptions::PyValueError,
    prelude::*,
    types::{PyBytes, PyDict, PyList},
};
use rconcrete_dwg::{self as dwg, Drawing as RustDrawing, Limits, PrimitiveRef};

create_exception!(
    rconcretedwg,
    DwgError,
    PyValueError,
    "DWG parsing, encoding or geometry error."
);

fn dwg_error(error: dwg::Error) -> PyErr {
    DwgError::new_err(error.to_string())
}

macro_rules! copy_fields {
    ($dict:expr, $source:ident, $($field:ident),+ $(,)?) => {
        $($dict.set_item(stringify!($field), &$source.$field)?;)+
    };
}
use copy_fields;

type Dict<'py> = Bound<'py, PyDict>;

fn cad_text(out: &Dict<'_>, key: &str, text: &dwg::CadText) -> PyResult<()> {
    match text.to_utf8() {
        Ok(value) => out.set_item(key, value),
        Err(_) => {
            out.set_item(key, None::<String>)?;
            out.set_item(format!("{key}_bytes"), PyBytes::new(out.py(), &text.bytes))?;
            out.set_item(format!("{key}_code_page"), text.code_page)
        }
    }
}

#[pyclass(name = "Drawing", module = "rconcretedwg", frozen)]
struct Drawing(RustDrawing);

#[pymethods]
impl Drawing {
    #[getter]
    fn metadata<'py>(&self, py: Python<'py>) -> PyResult<Option<Bound<'py, PyDict>>> {
        self.0
            .metadata
            .as_ref()
            .map(|m| user::metadata(py, m))
            .transpose()
    }
    fn preflight(&self, py: Python<'_>, format: &str) -> PyResult<Vec<String>> {
        let f = user::format(format)?;
        Ok(py.detach(|| self.0.preflight(f)))
    }
    fn write_with_map<'py>(&self, py: Python<'py>, format: &str) -> PyResult<user::Output<'py>> {
        let f = user::format(format)?;
        user::result(py, py.detach(|| self.0.write_with_map(f)))
    }
    #[getter]
    fn version(&self) -> String {
        format!("{:?}", self.0.version)
    }

    #[getter]
    fn code_page(&self) -> u16 {
        self.0.code_page
    }

    #[getter]
    fn insunits(&self) -> u16 {
        self.0.header.units.insunits
    }

    #[getter]
    fn millimeters_per_unit(&self) -> Option<f64> {
        self.0.header.units.millimeters_per_unit()
    }

    #[getter]
    fn object_count(&self) -> usize {
        self.0.object_count
    }

    #[getter]
    fn skipped_object_types(&self) -> &std::collections::BTreeMap<u16, usize> {
        &self.0.skipped_object_types
    }

    #[getter]
    fn skipped_features(&self) -> &std::collections::BTreeMap<String, usize> {
        &self.0.skipped_features
    }

    #[getter]
    fn layers<'py>(&self, py: Python<'py>) -> PyResult<Dict<'py>> {
        let out = PyDict::new(py);
        for layer in self.0.layers.values() {
            let record = PyDict::new(py);
            copy_fields!(
                record,
                layer,
                handle,
                flags,
                color_index,
                true_color,
                linetype_handle
            );
            cad_text(&record, "name", &layer.name)?;
            record.set_item("visible", layer.visible())?;
            record.set_item("frozen", layer.frozen())?;
            record.set_item("off", layer.off())?;
            record.set_item("locked", layer.locked())?;
            out.set_item(layer.handle, record)?;
        }
        Ok(out)
    }

    #[getter]
    fn blocks<'py>(&self, py: Python<'py>) -> PyResult<Dict<'py>> {
        let out = PyDict::new(py);
        for block in self.0.blocks.values() {
            let record = PyDict::new(py);
            copy_fields!(
                record,
                block,
                handle,
                base,
                is_xref,
                overlaid,
                owned_entities,
                begin_entity,
                first_entity,
                last_entity,
                end_entity,
                insert_handles,
                layout_handle
            );
            cad_text(&record, "name", &block.name)?;
            cad_text(&record, "xref_path", &block.xref_path)?;
            out.set_item(block.handle, record)?;
        }
        Ok(out)
    }

    /// Parsed source entities, including entities owned by blocks and layouts.
    #[pyo3(signature = (kind=None))]
    fn entities<'py>(&self, py: Python<'py>, kind: Option<&str>) -> PyResult<Bound<'py, PyList>> {
        entities::list(py, &self.0, kind)
    }

    /// Visible polyline contours in world XYZ, with analytic line and arc segments.
    #[pyo3(signature = (layer=None, *, closed_only=false))]
    fn polyline_contours<'py>(
        &self,
        py: Python<'py>,
        layer: Option<&str>,
        closed_only: bool,
    ) -> PyResult<Bound<'py, PyList>> {
        polylines::contours(py, &self.0, layer, closed_only)
    }

    /// Visible model-space instances, with placement transforms and effective display properties.
    fn modelspace<'py>(&self, py: Python<'py>) -> PyResult<Bound<'py, PyList>> {
        let placements = py
            .detach(|| self.0.modelspace_instances(&Limits::default()))
            .map_err(dwg_error)?;
        let out = PyList::empty(py);
        for placed in &placements {
            let record = PyDict::new(py);
            record.set_item("kind", entities::kind(placed.source))?;
            copy_fields!(
                record,
                placed,
                source_handle,
                layer_handle,
                color_index,
                true_color,
                color_book_handle,
                transparency,
                insert_path,
                block_instance
            );
            record.set_item("transform", placed.transform.rows)?;
            if matches!(placed.source, PrimitiveRef::Line(_)) {
                let [start, end] = self.0.placed_line(placed).map_err(dwg_error)?;
                record.set_item("start", start)?;
                record.set_item("end", end)?;
            }
            out.append(record)?;
        }
        Ok(out)
    }
}

/// Read DWG or text DXF from a filesystem path. Accepts str and os.PathLike.
#[pyfunction(signature=(path,*,metadata=false))]
fn read(py: Python<'_>, path: PathBuf, metadata: bool) -> PyResult<Drawing> {
    py.detach(|| {
        let limits = Limits::default();
        let file = File::open(path)?;
        let limit = limits.max_file_bytes as u64;
        let mut data = Vec::new();
        if file.metadata()?.len() <= limit {
            file.take(limit + 1).read_to_end(&mut data)?;
        } else {
            return Err(DwgError::new_err(
                "Drawing exceeds the reader's file size limit",
            ));
        }
        if metadata {
            dwg::cad::read_document(&data, &limits)
        } else {
            dwg::cad::read(&data, &limits)
        }
        .map(Drawing)
        .map_err(dwg_error)
    })
}

/// Read DWG or text DXF from an immutable bytes object.
#[pyfunction(signature=(data,*,metadata=false))]
fn read_bytes(py: Python<'_>, data: &Bound<'_, PyBytes>, metadata: bool) -> PyResult<Drawing> {
    let input = data.as_bytes();
    py.detach(|| {
        if metadata {
            dwg::cad::read_document(input, &Limits::default())
        } else {
            dwg::cad::read(input, &Limits::default())
        }
    })
    .map(Drawing)
    .map_err(dwg_error)
}

#[pymodule]
fn rconcretedwg(m: &Bound<'_, PyModule>) -> PyResult<()> {
    m.add("__version__", env!("CARGO_PKG_VERSION"))?;
    m.add_class::<Drawing>()?;
    m.add_function(wrap_pyfunction!(annotated::inspect_annotations, m)?)?;
    m.add_class::<writer::Writer>()?;
    m.add("DwgError", m.py().get_type::<DwgError>())?;
    m.add_function(wrap_pyfunction!(read, m)?)?;
    m.add_function(wrap_pyfunction!(read_bytes, m)?)?;
    Ok(())
}
