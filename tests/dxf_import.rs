use rconcrete_dwg::{
    attributes,
    cad::{
        self, DiagnosticKind as Kind, DxfEncoding as Enc, EncodingSource as Source, ReadOptions,
        Severity,
    },
    EntitySpace, ErrorKind, Limits, PrimitiveRef,
};
const SAMPLE: &str = include_str!("data/insert.dxf");
fn file(body: &str) -> String {
    format!("0|SECTION|2|ENTITIES|{body}0|ENDSEC|0|EOF|").replace('|', "\n")
}
fn options() -> ReadOptions {
    ReadOptions {
        fallback_encoding: Enc::Windows1251,
        ..Default::default()
    }
}

#[test]
fn attributes_and_templates() {
    let l = Limits::default();
    let r = cad::read_document_with_options(SAMPLE.as_bytes(), &l, &options()).unwrap();
    let d = r.drawing;
    let dx = r.dxf.unwrap();
    let a = &dx.attributes;
    assert!(d.skipped_features.is_empty());
    assert_eq!(a.definitions.len(), 3);
    assert_eq!(a.definitions[0].prompt.to_utf8().unwrap(), "Номер");
    assert_eq!(attributes::associate(&d, a, &l).unwrap()[&0x20], [0, 1]);
    assert!(a.values[1].invisible());
    let v = &a.values[0];
    assert_eq!(v.tag.as_ascii(), Some("ID"));
    assert_eq!(v.text.text.to_utf8().unwrap(), "Шифр");
    assert_eq!(
        (v.field_length, v.text.vertical, v.text.horizontal),
        (19, 3, 1)
    );
    assert_eq!(v.text.alignment, [95., 204.]);
    assert_eq!(v.text.height, 2.5);
    assert_eq!(v.text.width_factor, 0.75);
    assert!((v.text.rotation - 30f64.to_radians()).abs() < 1e-12);
    assert!(!d.preflight(cad::Format::Dxf).is_empty());
    // The old entry point also places both visible texts.
    for drawing in [d, cad::read(SAMPLE.as_bytes(), &l).unwrap()] {
        let placed = drawing.modelspace_instances(&l).unwrap();
        let texts: Vec<_> = placed
            .iter()
            .filter(|p| matches!(p.source, PrimitiveRef::Text(_)))
            .collect();
        assert_eq!(texts.len(), 2);
        for p in &texts {
            assert_eq!(p.insert_path, [0x20]);
            let PrimitiveRef::Text(i) = p.source else {
                panic!()
            };
            let [x, y] = drawing.texts[i].insertion;
            assert_eq!(p.transform.point([x, y, 0.]).unwrap(), [94., 202., 0.]);
        }
        let value = texts.iter().find(|p| p.source_handle == 0x21).unwrap();
        assert_eq!(value.color_index, 4);
        assert_eq!(
            drawing.layers[&value.layer_handle].name.to_utf8().unwrap(),
            "Оси"
        );
        assert!(texts.iter().any(|p| p.source_handle == 0x12));
    }
}

#[test]
fn nested_insert_and_rotated_array() {
    let s = SAMPLE
        .replace("\r\n", "\n")
        .replace(
            "0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
            "0\nBLOCK\n2\nOuter\n10\n0\n20\n0\n",
        )
        .replace("66\n1\n", "70\n2\n44\n10\n")
        .split("0\nLWPOLYLINE")
        .next()
        .unwrap()
        .to_string()
        + &"0|ENDBLK|0|ENDSEC|".replace('|', "\n")
        + &file("0|INSERT|5|30|2|Outer|10|10|20|20|41|2|42|2|");
    let l = Limits::default();
    let d = cad::read(s.as_bytes(), &l).unwrap();
    let instances = d.modelspace_instances(&l).unwrap();
    let values: Vec<_> = instances
        .iter()
        .filter(|v| v.source_handle == 0x21)
        .collect();
    assert_eq!(values.len(), 2);
    for (p, y) in values.iter().zip([424., 444.]) {
        assert_eq!(p.insert_path, [0x30, 0x20]);
        assert_eq!(p.transform.point([94., 202., 0.]).unwrap(), [198., y, 0.]);
    }
    let hidden = s.replace("5\n30\n", "5\n30\n60\n1\n");
    assert!(cad::read(hidden.as_bytes(), &l)
        .unwrap()
        .modelspace_instances(&l)
        .unwrap()
        .is_empty());
}
#[test]
fn sequence_ownership_and_recovery() {
    let l = Limits::default();
    let s = SAMPLE
        .replace("\r\n", "\n")
        .replace("0\nSEQEND\n5\n23\n330\n20\n", "");
    let r = cad::read_with_options(s.as_bytes(), &l, &options()).unwrap();
    let report = r.dxf.unwrap();
    assert_eq!(report.diagnostics[0].kind, Kind::RecoveredSeqend);
    assert_eq!(
        attributes::associate(&r.drawing, &report.attributes, &l).unwrap()[&0x20],
        [0, 1]
    );
    let wrong = SAMPLE
        .replace("\r\n", "\n")
        .replace("330\n20\n", "330\n10\n");
    assert!(cad::read(wrong.as_bytes(), &l).is_err());
    let orphan = file("0|ATTRIB|5|40|2|T|1|dangling|10|0|20|0|40|2|");
    let r = cad::read_with_options(orphan.as_bytes(), &l, &options()).unwrap();
    assert_eq!(r.dxf.unwrap().diagnostics[0].kind, Kind::SkippedEntity);
    assert!(r.drawing.texts.is_empty());
}

#[test]
fn vertices_preserve_limits_order_and_explicit_count() {
    let l = Limits::default();
    let input = |count: &str, points: &str| file(&format!("0|LWPOLYLINE|8|Оси|{count}{points}"));
    let points = "10|1|20|2|42|0.2|10|3|20|4|";
    let s = input("", points);
    let r = cad::read_document_with_options(s.as_bytes(), &l, &options()).unwrap();
    let p = &r.drawing.polylines[0];
    assert_eq!(p.vertices[1].point, [3., 4.]);
    assert_eq!(p.vertices[0].bulge, 0.2);
    let warnings = r.dxf.unwrap().diagnostics;
    assert_eq!(warnings.len(), 1);
    assert_eq!(warnings[0].kind, Kind::RecoveredVertexCount);
    assert_eq!(warnings[0].severity, Severity::Warning);
    assert!(r.drawing.skipped_features.is_empty());
    let strict = ReadOptions {
        strict_vertex_count: true,
        ..options()
    };
    assert!(cad::read_with_options(s.as_bytes(), &l, &strict).is_err());
    let ok = input("90|2|", points);
    assert!(cad::read_with_options(ok.as_bytes(), &l, &strict)
        .unwrap()
        .dxf
        .unwrap()
        .diagnostics
        .is_empty());
    for c in ["90|0|", "90|1|", "90|3|", "90|-1|"] {
        assert!(cad::read(input(c, points).as_bytes(), &l).is_err());
    }
    for bad in [
        "10|1|20|2|10|3|",
        "20|0|10|1|10|2|20|3|",
        "10|NaN|20|1|10|2|20|3|",
        "10|1|20|2|20|3|10|4|20|5|",
    ] {
        assert!(cad::read(input("", bad).as_bytes(), &l).is_err());
    }
    let limited = Limits {
        max_vertices: 1,
        ..l
    };
    assert_eq!(
        cad::read(s.as_bytes(), &limited).unwrap_err().kind,
        ErrorKind::LimitExceeded
    );
}

#[test]
fn declared_forced_and_ambiguous_encodings() {
    let l = Limits::default();
    let text = |v: &str| file(&format!("0|TEXT|10|0|20|0|40|1|1|{v}|"));
    let check = |bytes: &[u8], o: ReadOptions, page, source, expected: &str| {
        let r = cad::read_with_options(bytes, &l, &o).unwrap();
        assert_eq!(r.drawing.code_page, page);
        assert_eq!(r.drawing.texts[0].text.to_utf8().unwrap(), expected);
        let dx = r.dxf.unwrap();
        assert_eq!(dx.encoding_source, source);
        assert_eq!(dx.used_fallback(), source == Source::Fallback);
    };
    check(
        text("Оси").as_bytes(),
        options(),
        65001,
        Source::ValidUtf8,
        "Оси",
    );
    let mut raw = text("ABC").into_bytes();
    let at = raw.windows(3).position(|v| v == b"ABC").unwrap();
    raw[at..at + 3].copy_from_slice(b"\xce\xf1\xe8");
    check(&raw, options(), 29, Source::Fallback, "Оси");
    check(&raw, ReadOptions::default(), 30, Source::Fallback, "Îñè");
    let header = |v: &str| format!("0|SECTION|2|HEADER|9|{v}|0|ENDSEC|").replace('|', "\n");
    let cp = header("$DWGCODEPAGE|3|ANSI_1252") + &text("é");
    check(cp.as_bytes(), options(), 30, Source::Header, "Ã©");
    check(
        cp.as_bytes(),
        ReadOptions {
            encoding: Some(Enc::Utf8),
            ..options()
        },
        65001,
        Source::Forced,
        "é",
    );
    check(
        ("\u{feff}".to_owned() + &cp).as_bytes(),
        options(),
        65001,
        Source::Bom,
        "é",
    );
    let modern = header("$ACADVER|1|AC1021|9|$DWGCODEPAGE|3|ANSI_1252") + &text("Оси");
    check(modern.as_bytes(), options(), 65001, Source::Version, "Оси");
    assert!(cad::read_with_options(
        &raw,
        &l,
        &ReadOptions {
            encoding: Some(Enc::Utf8),
            ..options()
        }
    )
    .is_err());
}
#[test]
fn diagnostics_localize_geometry_and_properties() {
    let s="0|SECTION|2|TABLES|0|BLOCK_RECORD|5|A|2|Good|0|BLOCK_RECORD|5|B|2|Bad|0|ENDSEC|0|SECTION|2|BLOCKS|0|BLOCK|2|Good|10|0|20|0|0|ENDBLK|0|BLOCK|2|Bad|10|0|20|0|0|SPLINE|5|D|102|{ACAD_REACTORS|330|EE|102|}|330|B|8|Оси|0|ENDBLK|0|ENDSEC|".replace('|',"\n")
        +&file("0|SPLINE|5|F|330|1F|0|LINE|5|10|6|Dash|10|0|20|0|11|1|21|1|0|SPLINE|410|Sheet 1|");
    let r = cad::read_with_options(s.as_bytes(), &Limits::default(), &options()).unwrap();
    assert_eq!(r.drawing.skipped_features["DXF SPLINE"], 3);
    assert_eq!(r.drawing.lines.len(), 1);
    let ds = r.dxf.unwrap().diagnostics;
    assert_eq!(ds.len(), 4);
    let d = &ds[0];
    assert_eq!(d.block_name.as_deref(), Some("Bad"));
    assert_eq!(d.layer.as_deref(), Some("Оси"));
    assert_eq!(d.space, Some(EntitySpace::OwnedBy(11)));
    assert_eq!((d.handle, d.owner_handle), (Some(13), Some(11)));
    assert_eq!(d.kind, Kind::SkippedEntity);
    assert_eq!(ds[1].space, Some(EntitySpace::Model));
    assert_eq!(ds[1].owner_handle, Some(0x1f));
    assert_eq!(ds[2].kind, Kind::SkippedProperty);
    assert_eq!(ds[3].space, Some(EntitySpace::Paper));
    assert_eq!(ds[3].handle, None);
    assert!(ds[1..].iter().all(|d| d.block_name.is_none()));
    assert!(ds.iter().all(|d| d.severity == Severity::DataLoss));
}

#[test]
fn r12_text_only_with_version_specific_errors() {
    use rconcrete_dwg::{detect_version, Version};
    let raw = "0|SECTION|2|HEADER|9|$ACADVER|1|AC1009|0|ENDSEC|".replace('|', "\n")
        + &file("0|LINE|10|0|20|0|11|1|21|1|");
    let lim = Limits::default();
    for read in [cad::read_with_options, cad::read_document_with_options] {
        let r = read(raw.as_bytes(), &lim, &options()).unwrap();
        assert_eq!(r.drawing.version, Version::R12);
        assert_eq!(r.drawing.code_page, 29);
        assert!(r.dxf.unwrap().used_fallback());
        assert_eq!(r.drawing.lines[0].end, [1., 1., 0.]);
        assert_eq!(r.drawing.modelspace_instances(&lim).unwrap().len(), 1);
    }
    assert!(detect_version(b"AC1009").is_err());
    for ver in ["AC9999", "AC1009bad", "??"] {
        let err = cad::read(raw.replace("AC1009", ver).as_bytes(), &lim).unwrap_err();
        assert_eq!(err.kind, ErrorKind::UnsupportedVersion);
        assert!(err.context.contains("DXF"));
    }
}
