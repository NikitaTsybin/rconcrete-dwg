use rconcrete_dwg::{read_annotated, EntitySpace, ErrorKind, Limits};
fn near(a: f64, b: f64) {
    assert!((a - b).abs() <= 1e-9 * b.abs().max(1.), "{a} != {b}");
}
fn hex(data: &[u8]) -> String {
    data.iter().map(|b| format!("{b:02x}")).collect()
}
#[test]
#[ignore = "requires pinned public DWG_READER_FIXTURES"]
fn single_line_attributes_and_definitions_match_25_independent_dxf_records() {
    let root = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    for (version, file) in [
        ("2000", "example_2000.dwg"),
        ("2007", "example-2007.dwg"),
        ("2010", "example-2010.dwg"),
        ("2013", "example-2013.dwg"),
        ("2018", "example-2018.dwg"),
    ] {
        let bytes = std::fs::read(root.join(file)).unwrap();
        let ann = read_annotated(&bytes, &Limits::default()).unwrap();
        let d = &ann.attributes;
        assert_eq!(d.values.len(), 2);
        assert_eq!(d.definitions.len(), 3);
        assert!(ann.drawing.skipped_features.is_empty());
        for row in include_str!("data/attribute_golden.tsv")
            .lines()
            .filter(|s| !s.starts_with('#'))
        {
            let f: Vec<_> = row.split('\t').collect();
            if f[0] != version {
                continue;
            }
            let handle = u64::from_str_radix(f[2], 16).unwrap();
            let a = if f[1] == "ATTRIB" {
                d.values
                    .iter()
                    .find(|a| a.text.info.handle == handle)
                    .unwrap()
            } else {
                let definition = d
                    .definitions
                    .iter()
                    .find(|a| a.attribute.text.info.handle == handle)
                    .unwrap();
                let prompt = hex(definition.prompt.to_utf8().unwrap().as_bytes());
                assert_eq!(if prompt.is_empty() { "-" } else { &prompt }, f[8]);
                &definition.attribute
            };
            let owner = u64::from_str_radix(f[3], 16).unwrap();
            let expected = if owner == 0x1f {
                EntitySpace::Model
            } else if owner == 0x55 {
                EntitySpace::Paper
            } else {
                EntitySpace::OwnedBy(owner)
            };
            assert_eq!(a.text.info.space, expected);
            assert_eq!(
                a.text.info.layer_handle,
                u64::from_str_radix(f[4], 16).unwrap()
            );
            assert_eq!(a.text.style_handle, u64::from_str_radix(f[5], 16).unwrap());
            assert_eq!(hex(a.text.text.to_utf8().unwrap().as_bytes()), f[6]);
            assert_eq!(hex(a.tag.to_utf8().unwrap().as_bytes()), f[7]);
            let n: Vec<f64> = f[9..].iter().map(|n| n.parse().unwrap()).collect();
            for (actual, expected) in a
                .text
                .insertion
                .into_iter()
                .chain([a.text.elevation])
                .chain(a.text.alignment)
                .chain([a.text.elevation])
                .chain(a.text.extrusion)
                .chain([
                    a.text.height,
                    a.text.width_factor,
                    a.text.rotation,
                    a.text.oblique,
                    f64::from(a.text.generation),
                    f64::from(a.text.horizontal),
                    f64::from(a.text.vertical),
                    f64::from(a.flags),
                    f64::from(a.field_length),
                ])
                .zip(&n[..18])
            {
                near(actual, *expected);
            }
            if let Some(locked) = a.lock_position {
                assert_eq!(locked, n[18] != 0.);
            }
        }
        assert!(read_annotated(&bytes[..bytes.len() / 2], &Limits::default()).is_err());
        let limits = Limits {
            max_text_bytes: 1,
            ..Limits::default()
        };
        assert_eq!(
            read_annotated(&bytes, &limits).unwrap_err().kind,
            ErrorKind::LimitExceeded
        );
    }
}

#[test]
#[ignore = "requires pinned public DWG_READER_FIXTURES"]
fn insert_association_is_bounded_and_does_not_double_transform_attribute_geometry() {
    use rconcrete_dwg::{read_drawing, Affine3, AttributeReferences};
    let root = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    for filename in ["example_2000.dwg", "example-2007.dwg", "example-2018.dwg"] {
        let bytes = std::fs::read(root.join(filename)).unwrap();
        let a = read_annotated(&bytes, &Default::default())
            .unwrap()
            .attributes;
        let d = read_drawing(&bytes, &Default::default()).unwrap();
        let links = rconcrete_dwg::attributes::associate(&d, &a, &Default::default()).unwrap();
        assert_eq!(links.values().map(Vec::len).sum::<usize>(), 2);
        let value = a
            .values
            .iter()
            .find(|a| a.text.info.handle == 0x192)
            .unwrap();
        let definition = a
            .definitions
            .iter()
            .find(|a| a.attribute.text.info.handle == 0x18f)
            .unwrap();
        let insert = d.inserts.iter().find(|i| i.info.handle == 0x190).unwrap();
        let transform =
            Affine3::from_insert(insert, d.blocks[&insert.block_handle].base, 0, 0).unwrap();
        let expected = transform
            .point(definition.attribute.text.world_insertion().unwrap())
            .unwrap();
        let actual = value.text.world_insertion().unwrap();
        for i in 0..3 {
            near(actual[i], expected[i]);
        }
        let doubled = transform.point(actual).unwrap();
        assert!((doubled[0] - actual[0]).hypot(doubled[1] - actual[1]) > 1.);
        let mut bad = a.clone();
        bad.values[0].text.info.space = EntitySpace::Model;
        assert!(rconcrete_dwg::attributes::associate(&d, &bad, &Default::default()).is_err());
        let mut bad = d.clone();
        let insert = bad
            .inserts
            .iter_mut()
            .find(|i| i.attributes.is_some())
            .unwrap();
        match insert.attributes.as_mut().unwrap() {
            AttributeReferences::Owned { handles, .. } => handles.push(handles[0]),
            AttributeReferences::Linked { last, .. } => *last = u64::MAX,
        }
        assert!(rconcrete_dwg::attributes::associate(&bad, &a, &Default::default()).is_err());
        assert_eq!(
            rconcrete_dwg::attributes::associate(
                &d,
                &a,
                &Limits {
                    max_objects: 0,
                    ..Default::default()
                }
            )
            .unwrap_err()
            .kind,
            ErrorKind::LimitExceeded
        );
    }
}

#[test]
#[ignore = "DWG_READER_FIXTURES"]
fn array_offsets_and_hidden_attributes() {
    let dir = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    let bytes = std::fs::read(dir.join("example-2018.dwg")).unwrap();
    let l = Limits::default();
    let mut a = read_annotated(&bytes, &l).unwrap();
    let i = a
        .drawing
        .inserts
        .iter_mut()
        .find(|i| i.info.handle == 0x190)
        .unwrap();
    i.columns = 2;
    i.column_spacing = 120.;
    i.rotation = std::f64::consts::FRAC_PI_2;
    i.scale = [3., 2., 1.];
    let s = a.clone().into_display(&l).unwrap();
    let pts = s
        .instances
        .iter()
        .filter(|p| p.source_handle == 0x192)
        .map(|p| {
            let rconcrete_dwg::PrimitiveRef::Text(i) = p.source else {
                panic!()
            };
            p.transform
                .point(s.drawing.texts[i].world_insertion().unwrap())
                .unwrap()
        })
        .collect::<Vec<_>>();
    assert_eq!(pts.len(), 2);
    near(pts[0][0], 3352.919670555355);
    near(pts[0][1], 5847.99500585132);
    near(pts[1][0], pts[0][0]);
    near(pts[1][1], pts[0][1] + 120.);
    a.attributes
        .values
        .iter_mut()
        .find(|v| v.text.info.handle == 0x192)
        .unwrap()
        .flags |= 1;
    let hidden = a.into_display(&l).unwrap();
    assert!(hidden.report.hidden_attributes.contains(&0x192));
    assert!(!hidden.report.attribute_texts.contains_key(&0x192));
    assert!(!hidden.instances.iter().any(|p| p.source_handle == 0x192));
}
