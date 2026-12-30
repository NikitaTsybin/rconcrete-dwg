use rconcrete_dwg::{
    cad::{self, Format, TextStyle, Writer},
    hatch_topology,
    metadata::{Tag, Value::*},
    Limits,
};
const FORMATS: [Format; 2] = [Format::Dwg, Format::Dxf];

fn app_tags(n: i16) -> Vec<Tag> {
    vec![
        Tag(1000, Text("Привет".into())),
        Tag(1002, Text("{".into())),
        Tag(1070, I16(n)),
        Tag(1002, Text("{".into())),
        Tag(1000, Text("B".into())),
        Tag(1004, Binary(vec![0, 255, 1])),
        Tag(1002, Text("}".into())),
        Tag(1002, Text("}".into())),
        Tag(1011, Point([2., -3., 5.])),
        Tag(1042, Real(2.5)),
        Tag(1071, I32(-100_000)),
    ]
}
#[test]
fn metadata_geometry_and_forward_references_in_all_four_routes() {
    let lim = Limits::default();
    let mut w = Writer::default();
    let block = w.begin_block("Метка", [2., 1., 0.]).unwrap();
    let p = w.add_point("0", 7, [3., 1., 0.]).unwrap();
    w.end_block().unwrap();
    let a = w
        .add_insert(
            "Вид",
            3,
            block,
            [4., 5., 6.],
            std::f64::consts::FRAC_PI_2,
            [2., 3., 1.],
        )
        .unwrap();
    let b = w
        .add_insert("Вид", 3, block, [10., 20., 30.], 0., [1.; 3])
        .unwrap();
    let app = w.register_app("LAB_A").unwrap();
    w.register_app("LAB_B").unwrap();
    for id in [block, p, a, b] {
        w.set_xdata(id, "LAB_A", app_tags(-1)).unwrap();
        w.set_xdata(id, "LAB_B", app_tags(2)).unwrap();
    }
    w.set_xdata(
        p,
        "LAB_A",
        vec![Tag(1005, Ref(b)), Tag(1003, Text("Вид".into()))],
    )
    .unwrap();
    w.set_xdata(a, "LAB_A", app_tags(4)).unwrap();
    let d = w.ensure_dictionary(None, &["NOTES", "REV"]).unwrap();
    let e = w.ensure_dictionary(Some(a), &["NOTES"]).unwrap();
    w.put_xrecord(
        d,
        "val",
        vec![
            Tag(1, Text("раз".into())),
            Tag(1, Text("два".into())),
            Tag(310, Binary(vec![0, 254])),
            Tag(10, Point([1., 2., 3.])),
            Tag(330, Ref(a)),
            Tag(340, Ref(b)),
        ],
    )
    .unwrap();
    w.put_xrecord(
        e,
        "val",
        vec![
            Tag(280, I16(1)),
            Tag(282, I16(255)),
            Tag(90, I32(i32::MIN)),
            Tag(40, Real(1.25)),
        ],
    )
    .unwrap();
    w.put_xrecord(e, "empty", vec![]).unwrap();
    let before = w.write_with_map(Format::Dwg).unwrap();
    w.add_text_style(TextStyle::new("Custom", "demo.ttf"))
        .unwrap();
    for source in FORMATS {
        let out = w.write_with_map(source).unwrap();
        assert_ne!(out.handles[&p], before.handles[&p]);
        assert_ne!(out.handles[&p] as u64, p);
        assert!(cad::read(&out.bytes, &lim).unwrap().metadata.is_none());
        let doc = cad::read_document(&out.bytes, &lim).unwrap();
        assert_eq!(
            doc.metadata.as_ref().unwrap().applications[&(out.handles[&app] as u64)],
            "LAB_A"
        );
        assert_eq!(doc.preflight(source), Vec::<String>::new());
        for target in FORMATS {
            let copy = doc.write_with_map(target).unwrap();
            let resolved = |id| copy.handles[&u64::from(out.handles[&id])] as u64;
            let x = cad::read_document(&copy.bytes, &lim).unwrap();
            let m = x.metadata.as_ref().unwrap();
            let [p, a, b] = [p, a, b].map(resolved);
            assert_eq!(m.xdata(resolved(block), "LAB_A").unwrap(), app_tags(-1));
            assert_eq!(x.points[0].info.handle, p);
            assert_eq!(x.inserts[0].block_handle, resolved(block));
            let visible = x.modelspace_instances(&lim).unwrap();
            assert_eq!(visible.len(), 2);
            let pos = visible[0].transform.point(x.points[0].position).unwrap();
            for (actual, expected) in pos.into_iter().zip([4., 7., 6.]) {
                assert!((actual - expected).abs() < 1e-10)
            }
            assert_eq!(
                m.xdata(p, "LAB_A").unwrap(),
                [Tag(1005, Ref(b)), Tag(1003, Text("Вид".into()))]
            );
            for id in [p, a, b] {
                assert_eq!(m.xdata(id, "LAB_B").unwrap(), app_tags(2))
            }
            assert_eq!(m.xdata(a, "LAB_A").unwrap(), app_tags(4));
            assert_eq!(m.xdata(b, "LAB_A").unwrap(), app_tags(-1));
            assert_eq!(
                m.record(m.root.unwrap(), &["NOTES", "REV", "val"])
                    .unwrap()
                    .tags,
                vec![
                    Tag(1, Text("раз".into())),
                    Tag(1, Text("два".into())),
                    Tag(310, Binary(vec![0, 254])),
                    Tag(10, Point([1., 2., 3.])),
                    Tag(330, Ref(a)),
                    Tag(340, Ref(b))
                ]
            );
            let e = m.extensions[&a];
            assert_eq!(
                m.record(e, &["NOTES", "val"]).unwrap().tags,
                vec![
                    Tag(280, I16(1)),
                    Tag(282, I16(255)),
                    Tag(90, I32(i32::MIN)),
                    Tag(40, Real(1.25))
                ]
            );
            assert!(m.record(e, &["NOTES", "empty"]).unwrap().tags.is_empty());
        }
    }
}
#[test]
fn plain_has_only_native_entries_and_no_user_protocol() {
    let mut w = Writer::default();
    w.add_point("0", 7, [1., 2., 3.]).unwrap();
    for f in FORMATS {
        let raw = w.write(f).unwrap();
        let x = cad::read_document(&raw, &Limits::default()).unwrap();
        let m = x.metadata.unwrap();
        assert!(m.diagnostics.is_empty(), "{:?}", m.diagnostics);
        assert!(m.applications.values().all(|s| s.starts_with("ACAD")));
        assert!(m.dictionaries[&m.root.unwrap()]
            .entries
            .iter()
            .all(|(s, _)| s.starts_with("ACAD_")
                || s.starts_with("ACDB_")
                || matches!(s.as_str(), "AcDbVariableDictionary" | "DWGPROPS")));
        assert!(!m.xdata.contains_key(&x.points[0].info.handle));
    }
}
#[test]
fn reject_invalid_payload_and_unknown_targets() {
    let mut w = Writer::default();
    let id = w.add_point("0", 7, [0.; 3]).unwrap();
    w.register_app("ONE").unwrap();
    for tags in [
        vec![Tag(1000, I16(2))],
        vec![Tag(1002, Text("{".into()))],
        vec![Tag(1004, Binary(vec![0; 128]))],
        vec![Tag(1040, Real(f64::NAN))],
        vec![Tag(1050, I32(5))],
    ] {
        assert!(w.set_xdata(id, "ONE", tags).is_err());
    }
    let d = w.ensure_dictionary(None, &["EX"]).unwrap();
    assert!(w
        .put_xrecord(d, "Invalid", vec![Tag(281, I16(256))])
        .is_err());
    w.put_xrecord(d, "Key", vec![]).unwrap();
    assert!(w.put_xrecord(d, "KEY", vec![]).is_err());
    for tags in [
        vec![Tag(1005, Ref(888888))],
        vec![Tag(1000, Text("🙂".into()))],
        vec![Tag(1000, Text("X".repeat(255))); 70],
    ] {
        w.set_xdata(id, "ONE", tags).unwrap();
        for f in FORMATS {
            assert!(w.preflight(f).is_err())
        }
    }
    let b = w.begin_block("Part", [0.; 3]).unwrap();
    assert!(w.add_insert("0", 7, b, [0.; 3], 0., [1.; 3]).is_err());
    assert!(w.to_bytes().is_err());
}
fn file(entities: &str, objects: &str) -> Vec<u8> {
    format!("0\nSECTION\n2\nHEADER\n9\n$INSUNITS\n70\n4\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n{entities}0\nENDSEC\n0\nSECTION\n2\nOBJECTS\n{objects}0\nENDSEC\n0\nEOF\n").into_bytes()
}
#[test]
fn face_solid_hatch_hole_and_diagnostics() {
    let geometry="0\n3DFACE\n10\n1\n20\n1\n11\n2\n21\n1\n12\n2\n22\n2\n32\n3\n70\n2\n0\nSOLID\n10\n0\n20\n0\n11\n2\n21\n0\n12\n0\n22\n2\n13\n2\n23\n2\n";
    let mut h = String::from("0\nHATCH\n10\n0\n20\n0\n30\n4\n2\nSOLID\n70\n1\n71\n0\n91\n2\n");
    for (flags, x, y) in [(3, 0, 10), (2, 2, 6)] {
        h.push_str(&format!("92\n{flags}\n72\n0\n73\n1\n93\n4\n10\n{x}\n20\n{x}\n10\n{y}\n20\n{x}\n10\n{y}\n20\n{y}\n10\n{x}\n20\n{y}\n97\n0\n"))
    }
    h.push_str("75\n0\n76\n1\n98\n0\n");
    let lim = Limits::default();
    let d = cad::read_document(&file(&format!("{geometry}{h}"), ""), &lim).unwrap();
    assert_eq!(d.faces[0].corners().len(), 3);
    assert_eq!(d.faces[0].vertices[2][2], 3.);
    assert_eq!(d.faces[0].invisible_edges, 2);
    assert_eq!(d.solids[0].corners().unwrap()[2], [2., 2., 0.]);
    assert_eq!(d.modelspace_instances(&lim).unwrap().len(), 3);
    assert_eq!(d.preflight(Format::Dwg).len(), 2);
    let doc = cad::read_document(&file(&h, ""), &lim).unwrap();
    for f in FORMATS {
        let out = doc.write_with_map(f).unwrap();
        let x = cad::read(&out.bytes, &lim).unwrap();
        let h = &x.hatches[0];
        assert_eq!(h.elevation, 4.);
        let rings = h.boundary_rings_ocs(&Default::default()).unwrap();
        let t = hatch_topology::classify(&rings, h.style, &Default::default()).unwrap();
        assert_eq!(t.regions.len(), 1);
        assert_eq!(t.regions[0].holes, vec![1]);
    }
    let gradient = cad::read(&file(&(h + "450\n1\n"), ""), &lim).unwrap();
    assert!(gradient.hatches.is_empty());
    assert!(!gradient.skipped_features.is_empty());
}
#[test]
fn reject_cycle_duplicate_keys_and_short_binary() {
    let limits = Limits::default();
    let obj="0\nDICTIONARY\n5\n10\n330\n11\n3\nA\n350\n11\n0\nDICTIONARY\n5\n11\n330\n10\n3\nB\n350\n10\n";
    assert!(cad::read_document(&file("", obj), &limits).is_err());
    let duplicate = "0\nDICTIONARY\n5\n10\n330\n0\n3\nA\n350\n11\n3\na\n350\n12\n";
    assert!(cad::read_document(&file("", duplicate), &limits).is_err());
    let x = cad::read_document(
        &file("0\nPOINT\n5\n11\n10\n0\n20\n0\n1001\nAPP\n1004\n0FF\n", ""),
        &limits,
    )
    .unwrap();
    assert!(!x.metadata.unwrap().diagnostics.is_empty());
}

fn audit_dxf(extra: &str, objects: &str) -> Vec<u8> {
    let source = String::from_utf8(file(
        &format!("0\nPOINT\n5\nBEEF\n10\n1\n20\n2\n{extra}"),
        objects,
    ))
    .unwrap();
    source
        .replace(
            "2\nENTITIES\n",
            "2\nTABLES\n0\nAPPID\n5\n20\n2\nLAB\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
        )
        .into_bytes()
}
const ROOT_DICT: &str = "0\nDICTIONARY\n5\n10\n330\n0\n";
const RECORD: &str = "0\nXRECORD\n5\n11\n330\n10\n100\nAcDbXrecord\n280\n1\n1\nBEEF\n";
#[test]
fn literal_handles_and_references_migrate_independently() {
    let lim = Limits::default();
    let mut objects = format!("{ROOT_DICT}3\ninfo\n350\n11\n{RECORD}");
    for c in 320..=329 {
        objects.push_str(&format!("{c}\nBEEF\n{c}\nCAFE\n"));
    }
    objects.push_str("320\nFFFFFFFFFFFFFFFF\n320\n0\n");
    let refs = || 330..=369;
    for c in refs() {
        objects.push_str(&format!("{c}\nBEEF\n"));
    }
    let raw = audit_dxf("1001\nLAB\n1005\nBEEF\n", &objects);
    let doc = cad::read_document(&raw, &lim).unwrap();
    let check = |doc: &rconcrete_dwg::Drawing, p: u64| {
        let m = doc.metadata.as_ref().unwrap();
        let tags = &m.record(m.root.unwrap(), &["info"]).unwrap().tags;
        let mut expected = vec![Tag(1, Text("BEEF".into()))];
        for c in 320..=329 {
            expected.extend([Tag(c, Handle(0xBEEF)), Tag(c, Handle(0xCAFE))]);
        }
        expected.extend([Tag(320, Handle(u64::MAX)), Tag(320, Handle(0))]);
        expected.extend(refs().map(|c| Tag(c, Ref(p))));
        assert_eq!(tags, &expected);
        assert_eq!(m.xdata(p, "lab").unwrap(), [Tag(1005, Ref(p))]);
    };
    check(&doc, 0xBEEF);
    for f in FORMATS {
        let out = doc.write_with_map(f).unwrap();
        let p = u64::from(out.handles[&0xBEEF]);
        assert_ne!(p, 0xBEEF);
        let x = cad::read_document(&out.bytes, &lim).unwrap();
        check(&x, p);
        for dst in FORMATS {
            let again = x.write_with_map(dst).unwrap();
            check(
                &cad::read_document(&again.bytes, &lim).unwrap(),
                again.handles[&p].into(),
            );
        }
    }
    let mut w = Writer::default();
    let d = w.ensure_dictionary(None, &[]).unwrap();
    assert!(w
        .put_xrecord(d, "Bad", vec![Tag(320, Ref(0xBEEF))])
        .is_err());
    assert!(w
        .put_xrecord(d, "Bad", vec![Tag(330, Handle(0xBEEF))])
        .is_err());
}
#[test]
fn unicode_symbols_keep_first_spelling_and_do_not_duplicate() {
    let mut w = Writer::default();
    let app = w.register_app("Лаб").unwrap();
    assert_eq!(app, w.register_app("ЛАБ").unwrap());
    let d = w.ensure_dictionary(None, &["Тест"]).unwrap();
    assert_eq!(d, w.ensure_dictionary(None, &["ТЕСТ"]).unwrap());
    w.put_xrecord(d, "Ключ", vec![Tag(1, Text("А".into()))])
        .unwrap();
    assert!(w.put_xrecord(d, "КЛЮЧ", vec![]).is_err());
    assert!(w.ensure_dictionary(None, &["тест", "ключ"]).is_err());
    let b = w.begin_block("Узел", [0.; 3]).unwrap();
    let p = w.add_point("Слой", 3, [1.; 3]).unwrap();
    w.end_block().unwrap();
    assert!(w.begin_block("УЗЕЛ", [0.; 3]).is_err());
    assert!(w.add_point("СЛОЙ", 4, [1.; 3]).is_err());
    w.set_layer_off("слой", true).unwrap();
    w.add_insert("0", 7, b, [0.; 3], 0., [1.; 3]).unwrap();
    w.set_xdata(p, "ЛАБ", vec![Tag(1070, I16(1))]).unwrap();
    w.set_xdata(
        p,
        "лаб",
        vec![Tag(1070, I16(2)), Tag(1003, Text("СЛОЙ".into()))],
    )
    .unwrap();
    w.add_text_style(TextStyle::new("Текст", "demo.ttf"))
        .unwrap();
    assert!(w
        .add_text_style(TextStyle::new("ТЕКСТ", "demo.ttf"))
        .is_err());
    w.add_dim_style(cad::DimStyle::new("Размер"), "ТЕКСТ", [None; 4])
        .unwrap();
    assert!(w
        .add_dim_style(cad::DimStyle::new("РАЗМЕР"), "Текст", [None; 4])
        .is_err());
    for f in FORMATS {
        w.preflight(f).unwrap();
        let out = w.write_with_map(f).unwrap();
        let doc = cad::read_document(&out.bytes, &Limits::default()).unwrap();
        let m = doc.metadata.as_ref().unwrap();
        assert_eq!(m.applications[&u64::from(out.handles[&app])], "Лаб");
        assert_eq!(
            m.record(m.root.unwrap(), &["ТЕСТ", "кЛЮЧ"]).unwrap().tags,
            [Tag(1, Text("А".into()))]
        );
        let id = doc.points[0].info.handle;
        assert_eq!(m.xdata[&id].len(), 1);
        assert_eq!(
            m.xdata(id, "ЛАБ").unwrap(),
            [Tag(1070, I16(2)), Tag(1003, Text("Слой".into()))]
        );
        assert!(doc.layers[&doc.points[0].info.layer_handle].off());
    }
}

#[test]
fn duplicate_table_names_are_detected_on_import() {
    for k in ["APPID", "BLOCK_RECORD", "LAYER", "STYLE", "DIMSTYLE"] {
        let code = if k == "DIMSTYLE" { 105 } else { 5 };
        let raw=format!("0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1021\n0\nENDSEC\n0\nSECTION\n2\nTABLES\n0\n{k}\n{code}\nA\n2\nИмя\n0\n{k}\n{code}\nB\n2\nИМЯ\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nENDSEC\n0\nEOF\n");
        assert!(
            cad::read_document(raw.as_bytes(), &Limits::default())
                .unwrap_err()
                .to_string()
                .contains("duplicate"),
            "{k}"
        );
    }
}
#[test]
fn unmapped_metadata_blocks_both_outputs() {
    let lim = Limits::default();
    let attached = format!("{ROOT_DICT}3\nInfo\n350\n11\n{RECORD}");
    for (objects,reason) in [
        (format!("{ROOT_DICT}{RECORD}"),"XRECORD"),
        (format!("{ROOT_DICT}0\nDICTIONARY\n5\n11\n330\n10\n"),"DICTIONARY"),
        ("0\nDICTIONARY\n5\n11\n330\nDEAD\n".into(),"extension owner"),
        (format!("{ROOT_DICT}3\nItem\n350\nFE\n"),"dictionary entry"),
        (format!("{attached}9999\nvalue\n"),"XRECORD"),
        (format!("{ROOT_DICT}0\nUNKNOWN_DATA\n5\n11\n330\n10\n"),"UNKNOWN_DATA"),
        (format!("{ROOT_DICT}3\nACAD_CUSTOM\n350\n11\n{RECORD}"),"reserved dictionary"),
        (format!("{ROOT_DICT}3\nSub\n350\n12\n0\nDICTIONARY\n5\n12\n330\n10\n3\nItem\n350\nFF\n"),"dictionary entry"),
        ("0\nDICTIONARY\n5\n12\n330\nBEEF\n0\nXRECORD\n5\n13\n330\n12\n100\nAcDbXrecord\n280\n1\n".into(),"XRECORD"),
    ] {
        let doc=cad::read_document(&audit_dxf("",&objects),&lim).unwrap();
        for f in FORMATS {
            let issues=doc.preflight(f);
            assert!(issues.iter().any(|e|e.contains(reason)), "{objects}: {issues:?}");
            assert!(doc.write_with_map(f).is_err());
        }
    }
}
#[test]
fn xdata_on_objects_is_read_separately_and_never_dropped() {
    let lim = Limits::default();
    let data = "1001\nLAB\n1000\nkept\n";
    for (owner, objects) in [
        (0x10, format!("{ROOT_DICT}{data}")),
        (0x11, format!("{ROOT_DICT}3\nInfo\n350\n11\n{RECORD}{data}")),
        (
            0x12,
            format!("{ROOT_DICT}3\nSub\n350\n12\n0\nDICTIONARY\n5\n12\n330\n10\n{data}"),
        ),
        (0x12, format!("0\nDICTIONARY\n5\n12\n330\nBEEF\n{data}")),
    ] {
        let doc = cad::read_document(&audit_dxf("", &objects), &lim).unwrap();
        let m = doc.metadata.as_ref().unwrap();
        assert_eq!(
            m.xdata(owner, "LAB").unwrap(),
            [Tag(1000, Text("kept".into()))]
        );
        if owner == 0x11 {
            assert_eq!(m.records[&owner].tags, [Tag(1, Text("BEEF".into()))]);
        }
        for f in FORMATS {
            assert!(doc.preflight(f).join(" ").contains("XDATA"));
            assert!(doc.write_with_map(f).is_err());
        }
    }
}
#[test]
fn entity_weights_and_linetype_scales_survive_conversion() {
    let lim = Limits::default();
    let doc=cad::read_document(&file("0\nLINE\n10\n0\n20\n0\n11\n3\n21\n4\n370\n50\n48\n2.5\n0\nPOINT\n10\n1\n20\n2\n370\n-2\n",""),&lim).unwrap();
    for f in FORMATS {
        let out = doc.write_with_map(f).unwrap();
        let d = cad::read_document(&out.bytes, &lim).unwrap();
        assert_eq!(d.lines[0].lineweight, 11);
        assert_eq!(d.lines[0].linetype_scale, 2.5);
        assert_eq!(d.points[0].info.lineweight, 30);
        let out = d.write_with_map(Format::Dxf).unwrap();
        let s = String::from_utf8_lossy(&out.bytes);
        assert!(s.contains("\r\n370\r\n50\r\n") && s.contains("\r\n370\r\n-2\r\n"));
    }
    for (prop, code) in [
        ("370\n333\n", "370"),
        ("6\nDASHED\n", "6"),
        ("390\n11\n", "390"),
        ("430\nPAINT\n", "430"),
    ] {
        let doc = cad::read_document(&audit_dxf(prop, ""), &lim).unwrap();
        assert!(doc.preflight(Format::Dwg).join(" ").contains(code));
        assert!(doc.write_with_map(Format::Dxf).is_err());
    }
}

#[test]
fn explicit_extension_link_must_resolve_to_the_correct_dictionary() {
    let link = "102\n{ACAD_XDICTIONARY\n360\nA3\n102\n}\n";
    for obj in ["", "0\nDICTIONARY\n5\nA3\n330\nFADE\n"] {
        let doc = cad::read_document(&audit_dxf(link, obj), &Limits::default()).unwrap();
        for f in FORMATS {
            assert!(doc.preflight(f).join(" ").contains("extension DICTIONARY"));
            assert!(doc.write_with_map(f).is_err());
        }
    }
}
#[test]
fn unsupported_layer_weight_is_reported() {
    let raw = String::from_utf8(audit_dxf("8\nA\n", ""))
        .unwrap()
        .replace("0\nAPPID\n", "0\nLAYER\n5\n88\n2\nA\n370\n35\n0\nAPPID\n");
    let d = cad::read_document(raw.as_bytes(), &Limits::default()).unwrap();
    for f in FORMATS {
        assert!(d.preflight(f).join(" ").contains("LAYER group 370"));
        assert!(d.write_with_map(f).is_err());
    }
}

#[test]
fn general_pointer_codes_outside_xrecord_range_are_not_exported() {
    use rconcrete_dwg::metadata::{kind, Kind};
    let mut w = Writer::default();
    let d = w.ensure_dictionary(None, &[]).unwrap();
    for c in (390..=399).chain(480..=481) {
        assert_eq!(kind(c, false).unwrap(), Kind::Ref);
        assert!(w.put_xrecord(d, "p", vec![Tag(c, Ref(0))]).is_err());
    }
    assert!(w
        .put_xrecord(d, "literal", vec![Tag(5, Text("FF".into()))])
        .is_err());
    let objects = format!("{ROOT_DICT}3\nInfo\n350\n11\n{RECORD}390\nBEEF\n");
    let doc = cad::read_document(&audit_dxf("", &objects), &Limits::default()).unwrap();
    for target in FORMATS {
        assert!(doc
            .preflight(target)
            .join(" ")
            .contains("XRECORD group 390"));
        assert!(doc.write_with_map(target).is_err());
    }
}
