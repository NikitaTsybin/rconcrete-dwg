use super::{cad_text, copy_fields, dwg_error, entities};
use pyo3::{
    prelude::*,
    types::{PyBytes, PyDict, PyList},
};
use rconcrete_dwg::{
    diagnostics::hatch_issues, dimensions::DimensionKind::*, styles::Value, Limits, PrimitiveRef,
};
use std::collections::BTreeMap;

fn variables<'py>(py: Python<'py>, values: &BTreeMap<u16, Value>) -> PyResult<Bound<'py, PyDict>> {
    let result = PyDict::new(py);
    for (&k, v) in values {
        match v {
            Value::Flag(x) => result.set_item(k, x)?,
            Value::Real(x) => result.set_item(k, x)?,
            Value::Short(x) => result.set_item(k, x)?,
            Value::Long(x) => result.set_item(k, x)?,
            Value::Text(x) => result.set_item(k, x)?,
            Value::Handle(x) => result.set_item(k, x)?,
            Value::Color(c) => {
                let color = PyDict::new(py);
                copy_fields!(color, c, index, packed, name, book);
                result.set_item(k, color)?;
            }
        }
    }
    Ok(result)
}
/// Single-pass annotations and placement diagnostics from DWG bytes.
/// The stored measurement, user override, geometry and visible text are independent.
#[pyfunction]
#[pyo3(signature=(data, *, check_hatches=false))]
pub(super) fn inspect_annotations<'py>(
    py: Python<'py>,
    data: &Bound<'py, PyBytes>,
    check_hatches: bool,
) -> PyResult<Bound<'py, PyDict>> {
    let buf = data.as_bytes();
    let limits = Limits::default();
    let a = py
        .detach(|| rconcrete_dwg::read_annotated(buf, &limits))
        .map_err(dwg_error)?;
    let out = PyDict::new(py);
    let meta = &a.metadata;
    out.set_item("header_dimlfac", meta.header_dimlfac)?;
    out.set_item("applications", &meta.applications)?;
    let classes = PyDict::new(py);
    for c in meta.classes.values() {
        let row = PyDict::new(py);
        copy_fields!(
            row,
            c,
            number,
            dxf_name,
            cpp_name,
            application,
            proxy_flags,
            was_zombie,
            is_entity,
            declared_instances,
            file_version
        );
        classes.set_item(c.number, row)?;
    }
    out.set_item("classes", classes)?;
    let styles = PyDict::new(py);
    for s in meta.styles.values() {
        let row = PyDict::new(py);
        copy_fields!(
            row,
            s,
            handle,
            name,
            alternate_zero_factor,
            alternate_zero_suffix,
            zero_factor,
            zero_suffix
        );
        row.set_item("variables", variables(py, &s.variables)?)?;
        row.set_item("dimlfac", s.dimlfac())?;
        row.set_item("dimscale", s.real(40))?;
        row.set_item("dimrnd", s.real(45))?;
        styles.set_item(s.handle, row)?;
    }
    out.set_item("dimstyles", styles)?;
    let dimensions = PyDict::new(py);
    for d in &a.dimensions {
        let row = PyDict::new(py);
        entities::common(&row, &d.info)?;
        copy_fields!(
            row,
            d,
            definition,
            object_type,
            style_handle,
            block_handle,
            measurement,
            text_midpoint_ocs,
            extrusion,
            text_rotation,
            block_position_ocs,
            block_scale,
            block_rotation,
            flags,
            attachment,
            flip_arrows
        );
        cad_text(&row, "user_text", &d.user_text)?;
        row.set_item("projected_length", d.projected_length().map_err(dwg_error)?)?;
        macro_rules! fields {($kind:literal,$($v:ident),+) => {{row.set_item("kind",$kind)?;$(row.set_item(stringify!($v),$v)?;)+}}}
        row.set_item("application_handles", &d.extension.applications)?;
        row.set_item(
            "overrides",
            d.extension
                .acad(meta)
                .map(|vars| variables(py, vars))
                .transpose()?,
        )?;
        row.set_item("dimlfac", d.dimlfac(meta))?;
        match &d.kind {
            ArcLength {
                first,
                second,
                center,
                partial,
                start,
                end,
                has_leader,
                leader_first,
                leader_second,
            } => fields!(
                "arc_length",
                first,
                second,
                center,
                partial,
                start,
                end,
                has_leader,
                leader_first,
                leader_second
            ),
            Linear {
                first,
                second,
                rotation,
                oblique,
            } => fields!("linear", first, second, rotation, oblique),
            Aligned {
                first,
                second,
                oblique,
            } => fields!("aligned", first, second, oblique),
            Angular2 {
                first,
                second,
                third,
                arc_point_ocs,
            } => fields!("angular2", first, second, third, arc_point_ocs),
            Angular3 {
                first,
                second,
                center,
            } => fields!("angular3", first, second, center),
            Ordinate {
                feature,
                leader,
                flags: ordinate_flags,
            } => fields!("ordinate", feature, leader, ordinate_flags),
            Radius { chord, leader } => fields!("radius", chord, leader),
            Diameter { chord, leader } => fields!("diameter", chord, leader),
        }
        dimensions.set_item(d.info.handle, row)?;
    }
    out.set_item("dimensions", dimensions)?;
    let attributes = PyList::empty(py);
    for (v, def) in a.attributes.values.iter().map(|v| (v, None)).chain(
        a.attributes
            .definitions
            .iter()
            .map(|d| (&d.attribute, Some(d))),
    ) {
        let row = PyDict::new(py);
        entities::common(&row, &v.text.info)?;
        row.set_item("kind", if def.is_some() { "ATTDEF" } else { "ATTRIB" })?;
        cad_text(&row, "tag", &v.tag)?;
        cad_text(&row, "value", &v.text.text)?;
        if let Some(d) = def {
            cad_text(&row, "prompt", &d.prompt)?;
        }
        row.set_item("invisible", v.invisible())?;
        row.set_item("constant", v.constant())?;
        row.set_item("insertion", v.text.world_insertion().map_err(dwg_error)?)?;
        row.set_item("style_handle", v.text.style_handle)?;
        copy_fields!(row, v, flags, lock_position, field_length);
        attributes.append(row)?;
    }
    out.set_item("attributes", attributes)?;
    let issues = if check_hatches {
        a.drawing
            .header
            .units
            .millimeters_per_unit()
            .map(|unit| py.detach(|| hatch_issues(&a.drawing, unit)))
            .transpose()
            .map_err(dwg_error)?
            .map(|m| {
                m.into_iter()
                    .map(|(h, e)| (h, e.context))
                    .collect::<BTreeMap<_, _>>()
            })
    } else {
        None
    };
    let s = py.detach(|| a.into_display(&limits)).map_err(dwg_error)?;
    let r = &s.report;
    let diag = PyDict::new(py);
    diag.set_item("hatch_issues", issues)?;
    diag.set_item("placed_count", s.instances.len())?;
    // One description per type. Records keep the original handle and optional reason.
    let types = PyDict::new(py);
    for &k in r.by_type.keys() {
        types.set_item(
            k,
            (
                s.metadata.type_name(k),
                format!("{:?}", s.metadata.category(k)),
            ),
        )?;
    }
    diag.set_item("types", types)?;
    let records = PyList::empty(py);
    for record in &r.records {
        records.append((record.handle, record.kind, record.reason))?;
    }
    diag.set_item("records", records)?;
    diag.set_item(
        "skipped",
        r.skipped
            .iter()
            .map(|(k, n)| (format!("{k:?}"), *n))
            .collect::<BTreeMap<_, _>>(),
    )?;
    copy_fields!(
        diag,
        r,
        by_type,
        reasons,
        missing_blocks,
        unlinked_attributes,
        hidden_attributes,
        unsupported_attributes,
        dimension_graphics,
        dimension_texts,
        attribute_texts,
        dimensions_without_placement
    );
    out.set_item("diagnostics", diag)?;
    let labels = PyList::empty(py);
    for p in &s.instances {
        let h = p
            .insert_path
            .iter()
            .rev()
            .find(|h| r.dimension_graphics.contains_key(h));
        if h.is_none() && !r.attribute_texts.contains_key(&p.source_handle) {
            continue;
        }
        let (value, at) = match p.source {
            PrimitiveRef::Text(i) => {
                let t = &s.drawing.texts[i];
                (&t.text, t.world_insertion().map_err(dwg_error)?)
            }
            PrimitiveRef::MText(i) => {
                let t = &s.drawing.mtexts[i];
                (&t.text, t.insertion)
            }
            _ => continue,
        };
        let row = PyDict::new(py);
        row.set_item("dimension_handle", h)?;
        copy_fields!(
            row,
            p,
            source_handle,
            insert_path,
            layer_handle,
            block_instance
        );
        row.set_item("insertion", p.transform.point(at).map_err(dwg_error)?)?;
        cad_text(&row, "raw_text", value)?;
        labels.append(row)?;
    }
    out.set_item("labels", labels)?;
    Ok(out)
}
