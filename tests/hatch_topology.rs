use rconcrete_dwg::{
    hatch_topology::{classify, BoundaryLimits, TopologyLimits},
    hatches::{BoundaryGeometry, Edge, HatchVertex},
    Affine3, ErrorKind, Limits, PrimitiveRef,
};
fn box_ring(a: f64, b: f64) -> Vec<[f64; 2]> {
    vec![[a, a], [b, a], [b, b], [a, b]]
}
#[test]
fn nested_holes_islands_styles_and_reversal_are_explicit() {
    let rings = vec![
        box_ring(0., 10.),
        box_ring(1., 9.),
        box_ring(2., 8.),
        box_ring(3., 7.),
    ];
    let t = classify(&rings, 0, &Default::default()).unwrap();
    assert_eq!(t.parents, vec![None, Some(0), Some(1), Some(2)]);
    assert_eq!(t.depths, vec![0, 1, 2, 3]);
    assert_eq!(t.regions.len(), 2);
    assert_eq!(t.regions[0].holes, vec![1]);
    assert_eq!(t.regions[1].outer, 2);
    assert_eq!(t.regions[1].holes, vec![3]);
    let t = classify(&rings, 1, &Default::default()).unwrap();
    assert_eq!(t.regions.len(), 1);
    assert_eq!(t.regions[0].holes, vec![1]);
    let t = classify(&rings, 2, &Default::default()).unwrap();
    assert_eq!(t.regions.len(), 1);
    assert!(t.regions[0].holes.is_empty());
    let mut reverse = rings.clone();
    for r in &mut reverse {
        r.reverse();
    }
    assert_eq!(
        classify(&reverse, 0, &Default::default()).unwrap(),
        classify(&rings, 0, &Default::default()).unwrap()
    );
    let disjoint = vec![box_ring(0., 10.), box_ring(20., 30.)];
    assert_eq!(
        classify(&disjoint, 0, &Default::default())
            .unwrap()
            .regions
            .len(),
        2
    );
}
#[test]
fn ambiguous_rings_and_resource_caps_never_produce_false_fills() {
    let overlap = vec![box_ring(0., 10.), box_ring(5., 15.)];
    assert!(classify(&overlap, 0, &Default::default()).is_err());
    let touch = vec![
        box_ring(0., 10.),
        vec![[10., 2.], [12., 2.], [12., 4.], [10., 4.]],
    ];
    assert!(classify(&touch, 0, &Default::default()).is_err());
    let bowtie = vec![vec![[0., 0.], [10., 10.], [0., 10.], [10., 0.]]];
    assert!(classify(&bowtie, 0, &Default::default()).is_err());
    let bad = vec![vec![[0., 0.], [f64::NAN, 0.], [1., 1.]]];
    assert!(classify(&bad, 0, &Default::default()).is_err());
    let rings = vec![box_ring(0., 10.), box_ring(1., 9.)];
    assert_eq!(
        classify(
            &rings,
            0,
            &TopologyLimits {
                max_rings: 1,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ErrorKind::LimitExceeded
    );
    assert_eq!(
        classify(
            &rings,
            0,
            &TopologyLimits {
                max_depth: 0,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ErrorKind::LimitExceeded
    );
    assert_eq!(
        classify(
            &rings,
            0,
            &TopologyLimits {
                max_intersection_tests: 1,
                ..Default::default()
            }
        )
        .unwrap_err()
        .kind,
        ErrorKind::LimitExceeded
    );
}
#[test]
#[ignore = "requires pinned public DWG_READER_FIXTURES"]
fn real_hatch_rings_are_bounded_and_multi_loop_topology_does_not_fill_holes() {
    let root = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    for file in [
        "example_2000.dwg",
        "example-2007.dwg",
        "example-2018.dwg",
        "Dynblocks-2018.dwg",
    ] {
        let d = rconcrete_dwg::read_drawing(
            &std::fs::read(root.join(file)).unwrap(),
            &Limits::default(),
        )
        .unwrap();
        for h in &d.hatches {
            let rings = h
                .boundary_rings(Affine3::IDENTITY, 1., &BoundaryLimits::default())
                .unwrap();
            assert_eq!(rings.len(), h.paths.len());
            let t = classify(&rings, h.style, &TopologyLimits::default()).unwrap();
            assert!(!t.regions.is_empty());
            if rings.len() > 1 && h.style == 0 {
                assert!(t.regions.iter().any(|r| !r.holes.is_empty()));
            }
            let cap = BoundaryLimits {
                max_points: 1,
                ..Default::default()
            };
            assert!(h.boundary_rings(Affine3::IDENTITY, 1., &cap).is_err());
        }
        assert!(
            d.modelspace_instances(&Limits::default())
                .unwrap()
                .iter()
                .any(|p| matches!(p.source, PrimitiveRef::Hatch(_)))
                || d.layers.values().any(|l| !l.visible())
        );
    }
}
#[test]
#[ignore = "requires pinned public DWG_READER_FIXTURES"]
fn hatch_ocs_units_affine_and_bad_edges_are_explicit() {
    let root = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    let d = rconcrete_dwg::read_drawing(
        &std::fs::read(root.join("example_2000.dwg")).unwrap(),
        &Limits::default(),
    )
    .unwrap();
    let mut h = d.hatches[0].clone();
    h.elevation = 3.;
    h.extrusion = [0., 0., -1.];
    h.paths.truncate(1);
    h.paths[0].geometry = BoundaryGeometry::Polyline {
        closed: true,
        bulges_present: false,
        vertices: vec![
            HatchVertex {
                point: [1., 2.],
                bulge: 0.,
            },
            HatchVertex {
                point: [4., 2.],
                bulge: 0.,
            },
            HatchVertex {
                point: [4., 5.],
                bulge: 0.,
            },
            HatchVertex {
                point: [1., 5.],
                bulge: 0.,
            },
        ],
    };
    let transform = Affine3 {
        rows: [[-2., 1., 0., 10.], [0., 3., 0., 20.], [0., 0., 1., 7.]],
    };
    let rings = h
        .boundary_rings(transform, 10., &Default::default())
        .unwrap();
    assert_eq!(rings[0][0], [140., 260.]);
    classify(&rings, 0, &Default::default()).unwrap();
    h.paths[0].geometry = BoundaryGeometry::Edges(vec![
        Edge::Line {
            start: [0., 0.],
            end: [1., 0.],
        },
        Edge::Line {
            start: [10., 0.],
            end: [10., 1.],
        },
    ]);
    assert!(h
        .boundary_rings(Affine3::IDENTITY, 1., &Default::default())
        .is_err());
}

#[test]
#[ignore = "requires pinned KR2.2 DWG_BACKGROUND_FIXTURE"]
fn sheet_fills_close_in_ocs_and_in_their_insert_without_leaking_to_modelspace() {
    use rconcrete_dwg::{read_annotated, EntitySpace};
    let bytes = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let limits = Limits::default();
    let display = read_annotated(&bytes, &limits)
        .unwrap()
        .into_display(&limits)
        .unwrap();
    let drawing = &display.drawing;
    let block = 0x688A;
    let insert = drawing
        .inserts
        .iter()
        .find(|i| i.block_handle == block)
        .unwrap();
    assert_eq!(insert.info.space, EntitySpace::Paper);
    let transform = Affine3::from_insert(insert, drawing.blocks[&block].base, 0, 0).unwrap();
    let mut repaired = vec![];
    let mut cw = 0;
    let mut count = 0;
    assert_eq!(drawing.hatches.len(), 261);
    for h in &drawing.hatches {
        let ocs = h.boundary_rings_ocs(&BoundaryLimits::default()).unwrap();
        classify(&ocs, h.style, &TopologyLimits::default()).unwrap();
        if h.info.space != EntitySpace::OwnedBy(block) {
            continue;
        }
        count += 1;
        let mut clockwise = 0;
        for path in &h.paths {
            if let BoundaryGeometry::Edges(edges) = &path.geometry {
                clockwise += edges
                    .iter()
                    .filter(|e| matches!(e, Edge::Arc { ccw: false, .. }))
                    .count();
            }
        }
        if clockwise > 0 {
            repaired.push(h.info.handle);
            cw += clockwise;
        }
        for tolerance_mm in [0.25, 0.0001] {
            let lim = BoundaryLimits {
                tolerance_mm,
                ..Default::default()
            };
            let rings = h.boundary_rings(transform, 1., &lim).unwrap();
            let topology = classify(&rings, h.style, &TopologyLimits::default()).unwrap();
            assert_eq!(topology.regions.len(), 1);
            assert!(topology.regions[0].holes.is_empty());
        }
    }
    repaired.sort_unstable();
    assert_eq!(
        repaired,
        [0x68DF, 0x68EA, 0x6936, 0x693F, 0x6948, 0x6953, 0x6995]
    );
    assert_eq!((count, cw), (13, 8));

    let mut placed = 0;
    for p in &display.instances {
        if let PrimitiveRef::Hatch(i) = p.source {
            let h = &drawing.hatches[i];
            assert_ne!(h.info.space, EntitySpace::OwnedBy(block));
            let rings = h
                .boundary_rings(p.transform, 1., &BoundaryLimits::default())
                .unwrap();
            classify(&rings, h.style, &TopologyLimits::default()).unwrap();
            placed += 1;
        }
    }
    assert_eq!(placed, 450);
}

#[test]
fn pinched_polyline_preserves_source_and_both_lobes() {
    use rconcrete_dwg::{
        cad::Writer,
        hatch_topology::classify_with_contacts,
        hatches::{Boundary, Hatch},
    };
    let points = [
        [0., 0.],
        [2., 0.],
        [2., 2.],
        [0., 2.],
        [0., -0.],
        [-1., 0.],
        [-1., -1.],
        [0., -1.],
    ];
    let hatch = Hatch::solid(vec![Boundary {
        flags: 3,
        object_handles: vec![],
        geometry: BoundaryGeometry::Polyline {
            closed: true,
            bulges_present: false,
            vertices: points
                .into_iter()
                .map(|point| HatchVertex { point, bulge: 0. })
                .collect(),
        },
    }]);
    let raw = hatch.clone();
    let projected = hatch
        .boundary_rings_ocs_with_sources(&Default::default())
        .unwrap();
    assert_eq!(projected.source_paths, [0, 0]);
    assert_eq!(projected.rings[0], points[..4]);
    assert_eq!(projected.rings[1], points[4..]);
    let transformed = hatch
        .boundary_rings(Affine3::IDENTITY, 2., &Default::default())
        .unwrap();
    assert_eq!(transformed[0][2], [4., 4.]);
    let (top, contacts) = classify_with_contacts(&transformed, 0, &Default::default()).unwrap();
    assert_eq!(contacts.len(), 1);
    assert_eq!(contacts[0].point, [0., 0.]);
    assert_eq!(top.regions.len(), 2);
    assert_eq!(top.parents, [None, None]);
    assert_eq!(hatch, raw);
    assert!(Writer::default().add_hatch("0", 7, hatch).is_err());
}
#[test]
fn point_contact_does_not_fill_a_hole_or_depend_on_start_vertex() {
    use rconcrete_dwg::hatch_topology::classify_with_contacts;
    let outer = vec![[0., 0.], [10., 0.], [10., 10.], [0., 10.]];
    let hole = vec![[0., 0.], [4., 1.], [1., 4.]];
    for reverse in [false, true] {
        let mut inner = hole.clone();
        if reverse {
            inner.reverse();
        }
        for _ in 0..3 {
            let rings = [outer.clone(), inner.clone()];
            let (top, c) = classify_with_contacts(&rings, 0, &Default::default()).unwrap();
            assert_eq!(top.parents, [None, Some(0)]);
            assert_eq!(top.regions[0].holes, [1]);
            assert_eq!(c.len(), 1);
            assert_eq!(c[0].rings, [0, 1]);
            assert_eq!(c[0].point, [0., 0.]);
            assert!(classify(&rings, 2, &Default::default()).unwrap().regions[0]
                .holes
                .is_empty());
            inner.rotate_left(1);
        }
    }
    for bad in [
        vec![[0., 0.], [4., 0.], [2., 2.]],             // shared edge
        vec![[0., 0.], [3., 1.], [10., 10.], [1., 3.]], // two contacts
        vec![[0., 0.], [12., 1.], [1., 3.]],            // crossing elsewhere
        vec![[0., 5.], [2., 4.], [2., 6.]],             // T-junction
    ] {
        assert!(classify(&[outer.clone(), bad], 0, &Default::default()).is_err());
    }
}
