mod support;
use rconcrete_dwg::{
    diagnostics::Category, dimensions::DimensionKind::*, read_annotated, read_drawing, EntitySpace,
    Limits, PrimitiveRef,
};
use support::{close, point};
#[test]
#[ignore = "DWG_READER_FIXTURES"]
fn dimension_fields_against_dxf() {
    for name in [
        "example_2000",
        "example-2007",
        "example-2010",
        "example-2013",
        "example-2018",
    ] {
        let bytes = std::fs::read(support::path(&format!("{name}.dwg"))).unwrap();
        let ann = read_annotated(&bytes, &Limits::default()).unwrap();
        let dxf = match name {
            "example_2000" => "example_2000.dxf",
            "example-2007" => "example-2007.dxf",
            _ => "example-2018.dxf",
        };
        let records = support::records_file(dxf);
        let dims = records
            .iter()
            .filter(|r| r.kind == "DIMENSION")
            .collect::<Vec<_>>();
        assert_eq!(dims.len(), 9);
        assert_eq!(ann.dimensions.len(), dims.len() + 1);
        let style = &ann.metadata.styles[&0x27];
        let reference = records
            .iter()
            .find(|r| r.kind == "DIMSTYLE" && r.text(105) == Some("27"))
            .unwrap();
        assert_eq!(style.name, reference.text(2).unwrap());
        for (code, default) in [
            (40, 1.),
            (41, 0.),
            (42, 0.),
            (43, 0.),
            (44, 0.),
            (45, 0.),
            (140, 0.),
            (141, 0.),
            (143, 0.),
            (144, 1.),
            (147, 0.),
        ] {
            close(
                style.real(code).unwrap(),
                reference.number(i32::from(code), default),
            );
        }
        let arc = ann
            .dimensions
            .iter()
            .find(|d| d.info.handle == 0x399)
            .unwrap();
        let class = &ann.metadata.classes[&arc.object_type];
        assert_eq!(class.dxf_name, "ARC_DIMENSION");
        assert!(class.is_entity);
        let class_dxf = records
            .iter()
            .find(|r| r.kind == "CLASS" && r.text(1) == Some("ARC_DIMENSION"))
            .unwrap();
        assert_eq!(class.cpp_name, class_dxf.text(2).unwrap());
        assert_eq!(class.application, class_dxf.text(3).unwrap());
        let oracle = records
            .iter()
            .find(|r| r.kind == "ARC_DIMENSION" && r.handle() == 0x399)
            .unwrap();
        close(arc.measurement, oracle.number(42, -1.));
        point(arc.definition, oracle.point(10, [0.; 3]));
        if let ArcLength {
            first,
            second,
            center,
            start,
            end,
            leader_first,
            leader_second,
            ..
        } = arc.kind
        {
            for (p, code) in [
                (first, 13),
                (second, 14),
                (center, 15),
                (leader_first, 16),
                (leader_second, 17),
            ] {
                point(p, oracle.point(code, [0.; 3]));
            }
            close(start, oracle.number(40, 0.));
            close(end, oracle.number(41, 0.));
        } else {
            panic!("missing arc length type");
        }
        for r in dims {
            let d = ann
                .dimensions
                .iter()
                .find(|d| d.info.handle == r.handle())
                .unwrap();
            assert_eq!(d.info.space, EntitySpace::Model);
            close(d.measurement, r.number(42, -1.));
            point(d.definition, r.point(10, [0.; 3]));
            point(d.text_midpoint_ocs, r.point(11, [0.; 3]));
            point(d.extrusion, r.point(210, [0., 0., 1.]));
            close(d.text_rotation, r.number(53, 0.).to_radians());
            assert_eq!(d.user_text.to_utf8().unwrap(), r.text(1).unwrap_or(""));
            let style = records
                .iter()
                .find(|a| a.kind == "DIMSTYLE" && a.text(2) == r.text(3))
                .unwrap();
            assert_eq!(
                d.style_handle,
                u64::from_str_radix(style.text(105).unwrap(), 16).unwrap()
            );
            let block = records
                .iter()
                .find(|a| a.kind == "BLOCK_RECORD" && a.text(2) == r.text(2))
                .unwrap();
            assert_eq!(d.block_handle, block.handle());
            let p = |k| r.point(k, [0.; 3]);
            let kind = r.number(70, 0.) as u16;
            match d.kind {
                Linear {
                    first,
                    second,
                    rotation,
                    ..
                } => {
                    assert_eq!(kind & 7, 0);
                    point(first, p(13));
                    point(second, p(14));
                    close(rotation, r.number(50, 0.).to_radians());
                }
                Aligned { first, second, .. } => {
                    assert_eq!(kind & 7, 1);
                    point(first, p(13));
                    point(second, p(14));
                }
                Ordinate {
                    feature,
                    leader,
                    flags,
                } => {
                    assert_eq!(kind & 7, 6);
                    point(feature, p(13));
                    point(leader, p(14));
                    assert_eq!(flags & 1, ((kind >> 6) & 1) as u8);
                }
                Angular2 {
                    first,
                    second,
                    third,
                    arc_point_ocs,
                } => {
                    assert_eq!(kind & 7, 2);
                    point(first, p(13));
                    point(second, p(14));
                    point(third, p(15));
                    point(arc_point_ocs, p(16));
                }
                _ => panic!("unexpected dimension"),
            }
        }
        let s = ann.into_display(&Limits::default()).unwrap();
        assert_eq!(s.report.dimension_graphics.len(), 10);
        assert_eq!(s.report.dimension_texts.len(), 10);
        let attr = s
            .instances
            .iter()
            .find(|p| p.source_handle == 0x192)
            .unwrap();
        assert_eq!(attr.insert_path.last(), Some(&0x190));
        let PrimitiveRef::Text(i) = attr.source else {
            panic!()
        };
        point(
            attr.transform
                .point(s.drawing.texts[i].world_insertion().unwrap())
                .unwrap(),
            [3352.919670555355, 5847.99500585132, 0.],
        );
    }
}
#[test]
#[ignore = "DWG_READER_FIXTURES"]
fn counters_and_legacy_view() {
    let buf = std::fs::read(support::path("example-2018.dwg")).unwrap();
    let old = read_drawing(&buf, &Limits::default()).unwrap();
    let a = read_annotated(&buf, &Limits::default()).unwrap();
    assert_eq!(
        old.skipped_object_types.values().sum::<usize>(),
        a.drawing.skipped_object_types.values().sum::<usize>()
            + 15
            + a.metadata.applications.len()
            + a.metadata.styles.len()
    );
    let base = old.modelspace_instances(&Limits::default()).unwrap();
    assert_eq!(
        base,
        a.drawing.modelspace_instances(&Limits::default()).unwrap()
    );
    let scene = a.into_display(&Limits::default()).unwrap();
    let r = scene.report;
    assert_eq!(r.records.len(), r.by_type.values().sum::<usize>());
    assert_eq!(
        r.skipped.values().sum::<usize>(),
        r.by_type.values().sum::<usize>()
    );
    assert!(r.skipped[&Category::Service] >= 32);
    assert!(!r.by_type.contains_key(&2));
    assert!(base.iter().all(|p| scene
        .instances
        .iter()
        .any(|q| q.source_handle == p.source_handle
            && q.transform == p.transform
            && q.insert_path == p.insert_path)));
}
#[test]
#[ignore = "DWG_READER_FIXTURES"]
fn missing_graphics_and_limits() {
    let bytes = std::fs::read(support::path("example-2018.dwg")).unwrap();
    let mut a = read_annotated(&bytes, &Limits::default()).unwrap();
    a.dimensions[0].block_handle = 0;
    let h = a.dimensions[0].info.handle;
    let l = Limits {
        max_instances: 1,
        ..Default::default()
    };
    assert_eq!(
        a.clone().into_display(&l).unwrap_err().kind,
        rconcrete_dwg::ErrorKind::LimitExceeded
    );
    let s = a.into_display(&Limits::default()).unwrap();
    assert_eq!(s.report.missing_blocks, vec![h]);
    assert_eq!(s.report.dimension_graphics.len(), 9);
}

#[test]
#[ignore = "DWG_BACKGROUND_FIXTURE (private KR2.2 only)"]
fn kr22_dimensions_and_old_geometry() {
    let buf = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let l = Limits::default();
    let old = read_drawing(&buf, &l)
        .unwrap()
        .modelspace_instances(&l)
        .unwrap();
    let a = read_annotated(&buf, &l).unwrap();
    assert_eq!(a.drawing.modelspace_instances(&l).unwrap(), old);
    assert_eq!(a.dimensions.len(), 456);
    assert_eq!(a.metadata.header_dimlfac, Some(1.));
    assert_eq!(a.metadata.classes.len(), 17);
    assert_eq!(a.metadata.applications.len(), 3);
    assert_eq!(a.metadata.styles.len(), 43);
    let used = a
        .dimensions
        .iter()
        .map(|d| d.style_handle)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(used.len(), 41);
    assert_eq!(a.metadata.classes[&514].dxf_name, "ARC_DIMENSION");
    assert_eq!(
        a.dimensions
            .iter()
            .filter(|d| matches!(d.kind, ArcLength { .. }))
            .count(),
        38
    );
    let mut lengths = 0;
    for d in &a.dimensions {
        assert_eq!(d.dimlfac(&a.metadata), Some(304.8));
        assert_eq!(a.metadata.styles[&d.style_handle].real(40), Some(304.8));
        assert!(d
            .extension
            .applications
            .iter()
            .any(|id| a.metadata.applications[id] == "REVIT"));
        assert!(!d.extension.acad(&a.metadata).unwrap().contains_key(&144));
        // Independent, planar, minor arcs only in this particular drawing.
        let len = match d.kind {
            Linear { .. } => d.projected_length().unwrap().unwrap(),
            Radius { chord, .. } => (chord[0] - d.definition[0]).hypot(chord[1] - d.definition[1]),
            ArcLength {
                first,
                second,
                center,
                partial: false,
                ..
            }
            | Angular3 {
                first,
                second,
                center,
            } => {
                let x = first[0] - center[0];
                let y = first[1] - center[1];
                let u = second[0] - center[0];
                let v = second[1] - center[1];
                let angle = (x * v - y * u).abs().atan2(x * u + y * v);
                if matches!(d.kind, Angular3 { .. }) {
                    assert!((d.measurement - angle).to_degrees().abs() < 0.0025);
                    continue;
                }
                close(x.hypot(y), u.hypot(v));
                angle * x.hypot(y)
            }
            _ => panic!("unexpected dimension"),
        };
        lengths += 1;
        close(d.measurement, len * d.dimlfac(&a.metadata).unwrap());
    }
    assert_eq!(lengths, 434);
    assert_eq!(a.attributes.values.len(), 0);
    assert_eq!(
        a.dimensions
            .iter()
            .filter(|d| matches!(d.kind, Linear { .. }))
            .count(),
        393
    );
    assert_eq!(
        a.dimensions
            .iter()
            .filter(|d| matches!(d.kind, Angular3 { .. }))
            .count(),
        22
    );
    assert_eq!(
        a.dimensions
            .iter()
            .filter(|d| matches!(d.kind, Radius { .. }))
            .count(),
        3
    );
    let first = a
        .dimensions
        .iter()
        .find(|d| d.info.handle == 11787)
        .unwrap();
    assert_eq!(first.user_text.to_utf8().unwrap(), "д.ш. 50");
    assert!(first.projected_length().unwrap().unwrap() < 55.);
    assert!(first.measurement > 16000.);
    let s = a.into_display(&l).unwrap();
    assert_eq!(s.report.records.len(), 2024);
    assert_eq!(s.report.skipped[&Category::ClassObject], 62);
    assert_eq!(s.report.skipped[&Category::Service], 1940);
    assert_eq!(s.report.skipped[&Category::View], 22);
    assert!(!s.report.skipped.contains_key(&Category::Unknown));
    assert!(!s.report.skipped.contains_key(&Category::ClassEntity));
    assert!(s.report.missing_blocks.is_empty());
    assert_eq!(s.report.dimension_graphics.len(), 456);
    assert_eq!(s.report.dimension_texts.len(), 456);
    assert!(s.report.dimension_texts.values().all(|&n| n == 1));
    assert_eq!(s.instances.len(), 16455);
    let placed: Vec<_> = s
        .instances
        .iter()
        .filter(|p| {
            !p.insert_path
                .iter()
                .any(|h| s.report.dimension_graphics.contains_key(h))
        })
        .collect();
    assert_eq!(placed.len(), old.len());
    for (p, q) in placed.into_iter().zip(old) {
        assert_eq!(
            (
                p.source_handle,
                p.transform,
                &p.insert_path,
                p.layer_handle,
                p.color_index
            ),
            (
                q.source_handle,
                q.transform,
                &q.insert_path,
                q.layer_handle,
                q.color_index
            )
        );
    }
    assert!(rconcrete_dwg::diagnostics::hatch_issues(&s.drawing, 1.)
        .unwrap()
        .is_empty());
}

#[test]
#[ignore = "DWG_READER_FIXTURES"]
fn dimensions_without_cached_graphics_remain_queryable() {
    let data = std::fs::read(support::path("Dynblocks-2018.dwg")).unwrap();
    let l = Limits::default();
    let a = read_annotated(&data, &l).unwrap();
    let ids = a
        .dimensions
        .iter()
        .map(|d| d.info.handle)
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), 30);
    let s = a.into_display(&l).unwrap();
    assert_eq!(s.report.missing_blocks.len(), 18);
    assert_eq!(s.report.dimension_graphics.len(), 12);
    for id in ids {
        assert_ne!(
            s.report.missing_blocks.contains(&id),
            s.report.dimension_graphics.contains_key(&id)
        );
    }
}
