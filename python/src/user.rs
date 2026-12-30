use super::DwgError;
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict, PyList},
};
use rconcrete_dwg::{
    cad::{Export, Format},
    metadata::{kind, Kind, Metadata, Tag, Value},
};
pub(super) type Output<'py> = (Bound<'py, PyBytes>, std::collections::BTreeMap<u64, u32>);
pub(super) fn format(s: &str) -> PyResult<Format> {
    match s.to_ascii_lowercase().as_str() {
        "dwg" => Ok(Format::Dwg),
        "dxf" => Ok(Format::Dxf),
        _ => Err(DwgError::new_err("Expected dwg or dxf")),
    }
}
pub(super) fn result(py: Python<'_>, r: Result<Export, String>) -> PyResult<Output<'_>> {
    let out = r.map_err(DwgError::new_err)?;
    Ok((PyBytes::new(py, &out.bytes), out.handles))
}
pub(super) fn parse(items: &Bound<'_, PyAny>, x: bool) -> PyResult<Vec<Tag>> {
    let mut tags = vec![];
    for pair in items.try_iter()? {
        let (c, v): (u16, Bound<'_, PyAny>) = pair?.extract()?;
        let value = match kind(c, x).map_err(super::dwg_error)? {
            Kind::Text => Value::Text(v.extract()?),
            Kind::I16 => Value::I16(v.extract()?),
            Kind::I32 => Value::I32(v.extract()?),
            Kind::I64 => Value::I64(v.extract()?),
            Kind::Real => Value::Real(v.extract()?),
            Kind::Binary => Value::Binary(v.extract()?),
            Kind::Point => Value::Point(v.extract()?),
            Kind::Handle => Value::Handle(v.extract()?),
            Kind::Ref => Value::Ref(v.extract()?),
            Kind::Bool => Value::Bool(v.extract()?),
        };
        tags.push(Tag(c, value))
    }
    Ok(tags)
}
fn tags<'py>(py: Python<'py>, tags: &[Tag]) -> PyResult<Bound<'py, PyList>> {
    let out = PyList::empty(py);
    for Tag(c, v) in tags {
        match v {
            Value::Text(t) => out.append((c, t))?,
            Value::Point(a) => out.append((c, a))?,
            Value::Binary(a) => out.append((c, PyBytes::new(py, a)))?,
            Value::I16(n) => out.append((c, n))?,
            Value::I32(n) => out.append((c, n))?,
            Value::I64(n) => out.append((c, n))?,
            Value::Real(n) => out.append((c, n))?,
            Value::Handle(n) | Value::Ref(n) => out.append((c, n))?,
            Value::Bool(n) => out.append((c, n))?,
        }
    }
    Ok(out)
}
pub(super) fn metadata<'py>(py: Python<'py>, m: &Metadata) -> PyResult<Bound<'py, PyDict>> {
    let out = PyDict::new(py);
    out.set_item("applications", &m.applications)?;
    out.set_item("root", m.root)?;
    out.set_item("extensions", &m.extensions)?;
    out.set_item("diagnostics", &m.diagnostics)?;
    let x = PyDict::new(py);
    for (&id, groups) in &m.xdata {
        let data = PyList::empty(py);
        for g in groups {
            data.append((&g.app, tags(py, &g.tags)?))?;
        }
        x.set_item(id, data)?;
    }
    out.set_item("xdata", x)?;
    let dirs = PyDict::new(py);
    for (&id, d) in &m.dictionaries {
        let a = PyDict::new(py);
        a.set_item("owner", d.owner)?;
        a.set_item("entries", &d.entries)?;
        a.set_item("hard", d.hard)?;
        a.set_item("cloning", d.cloning)?;
        dirs.set_item(id, a)?;
    }
    out.set_item("dictionaries", dirs)?;
    let records = PyDict::new(py);
    for (&id, r) in &m.records {
        let a = PyDict::new(py);
        a.set_item("owner", r.owner)?;
        a.set_item("cloning", r.cloning)?;
        a.set_item("tags", tags(py, &r.tags)?)?;
        records.set_item(id, a)?;
    }
    out.set_item("records", records)?;
    let opaque = PyList::empty(py);
    for (id, name, b) in &m.opaque {
        opaque.append((id, name, PyBytes::new(py, b)))?;
    }
    out.set_item("opaque", opaque)?;
    Ok(out)
}
