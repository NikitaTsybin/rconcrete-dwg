use rconcrete_dwg::{
    cad::{DimensionSpec, Format, Writer},
    dimensions::DimensionKind,
    hatches::{Boundary, BoundaryGeometry, Edge, Hatch, HatchVertex, Pattern, PatternLine},
    read_annotated, EntitySpace, Limits,
};
use std::f64::consts::{FRAC_PI_2, TAU};
fn square() -> Boundary {
    Boundary {
        flags: 3,
        object_handles: vec![],
        geometry: BoundaryGeometry::Polyline {
            closed: true,
            bulges_present: true,
            vertices: [[0., 0.], [100., 0.], [100., 100.], [0., 100.]]
                .into_iter()
                .enumerate()
                .map(|(i, point)| HatchVertex {
                    point,
                    bulge: if i == 1 { 1. } else { 0. },
                })
                .collect(),
        },
    }
}
fn hole() -> Boundary {
    Boundary {
        flags: 0,
        object_handles: vec![],
        geometry: BoundaryGeometry::Edges(vec![Edge::Arc {
            center: [40., 40.],
            radius: 10.,
            start: 0.,
            end: TAU,
            ccw: false,
        }]),
    }
}
fn write_both(w: &Writer) -> (rconcrete_dwg::detailed::AnnotatedDrawing, String) {
    let b = w.write(Format::Dwg).unwrap();
    let d = read_annotated(&b, &Limits::default()).unwrap();
    let dx = w.write(Format::Dxf).unwrap();
    (d, String::from_utf8_lossy(&dx).replace("\r\n", "\n"))
}
#[test]
fn dimensions_keep_editable_geometry_with_separate_pictures() {
    let mut w = Writer::default();
    let a = [0., 0., 0.];
    let b = [30., 40., 0.];
    let mut t = DimensionSpec::linear(a, b, [10., 50., 0.], 0.);
    t.user_text = "<>".into();
    t.post = "д.ш. <>".into();
    t.text_midpoint = Some([16., 60., 0.]);
    t.moved = true;
    t.spacing_style = 2;
    t.spacing_factor = 1.1351943045117567;
    w.add_dimension("Dim", 2, t).unwrap();
    w.add_dimension("Dim", 2, DimensionSpec::aligned(a, b, [15., 30., 0.]))
        .unwrap();
    w.add_dimension(
        "Dim",
        2,
        DimensionSpec::new(
            DimensionKind::Angular3 {
                first: [10., 0., 0.],
                second: [0., 20., 0.],
                center: a,
            },
            [10., 10., 0.],
        ),
    )
    .unwrap();
    w.add_dimension(
        "Dim",
        2,
        DimensionSpec::new(
            DimensionKind::Radius {
                chord: b,
                leader: 0.,
            },
            a,
        ),
    )
    .unwrap();
    let (d, dx) = write_both(&w);
    assert_eq!(d.dimensions.len(), 4);
    let mut seen = std::collections::BTreeSet::new();
    for (dim, (value, label)) in d.dimensions.iter().zip([
        (30., "д.ш. 30"),
        (50., "50"),
        (FRAC_PI_2, "90°"),
        (50., "R50"),
    ]) {
        assert_eq!(dim.style_handle, 43);
        assert!(seen.insert(dim.block_handle));
        assert!(d.drawing.blocks[&dim.block_handle].anonymous);
        assert!((dim.measurement - value).abs() < 1e-10);
        let m = d
            .drawing
            .mtexts
            .iter()
            .find(|t| t.info.space == EntitySpace::OwnedBy(dim.block_handle))
            .unwrap();
        assert_eq!(m.text.to_utf8().unwrap(), label);
        assert_eq!(m.insertion, dim.text_midpoint_ocs);
    }
    let t = &d.dimensions[0];
    assert_eq!(t.definition, [30., 50., 0.]);
    assert_eq!(t.text_midpoint_ocs, [16., 60., 0.]);
    assert_eq!(t.spacing_factor, 1.1351943045117567);
    assert_eq!(t.flags & 1, 0);
    assert_eq!(dx.matches("0\nDIMENSION\n").count(), 4);
    assert_eq!(dx.matches("1000\nDSTYLE\n").count(), 4);
    assert!(dx.contains("100\nAcDbAlignedDimension\n13\n0\n"));
    assert!(dx.contains("100\nAcDb3PointAngularDimension\n"));
    assert!(dx.contains("100\nAcDbRadialDimension\n"));
    for i in 1..=4 {
        assert_eq!(dx.matches(&format!("\n2\n*D{i}\n")).count(), 3);
    }
}
#[test]
fn fills_preserve_island_arc_bulges_and_dash_pattern() {
    let mut w = Writer::default();
    let mut h = Hatch::solid(vec![square(), hole()]);
    h.seeds.push([5., 5.]);
    w.add_hatch("F", 3, h.clone()).unwrap();
    let mut p = Hatch::patterned(
        vec![square()],
        "CUSTOM",
        Pattern {
            angle: FRAC_PI_2,
            scale: 2.,
            double_hatch: false,
            lines: vec![PatternLine {
                angle: FRAC_PI_2,
                origin: [1., 2.],
                offset: [-4., 0.],
                dashes: vec![3., -4.],
            }],
        },
    );
    p.paths[0].flags |= 4;
    p.pixel_size = Some(0.01);
    w.add_hatch("P", 5, p.clone()).unwrap();
    let (d, dx) = write_both(&w);
    assert_eq!(d.drawing.hatches.len(), 2);
    let a = &d.drawing.hatches[0];
    assert_eq!(a.paths, h.paths);
    assert_eq!(a.seeds, h.seeds);
    let b = &d.drawing.hatches[1];
    assert_eq!(b.paths, p.paths);
    assert_eq!(b.pixel_size, p.pixel_size);
    assert_eq!(b.pattern, p.pattern);
    assert_eq!(dx.matches("0\nHATCH\n").count(), 2);
    assert!(dx.contains("51\n360\n73\n0\n97\n0\n"));
    assert!(dx.contains("52\n90\n41\n2\n77\n0\n78\n1\n53\n90\n"));
    assert!(dx.contains("79\n2\n49\n3\n49\n-4\n47\n0.01\n98\n0\n"));
}
#[test]
fn invalid_geometry_rejected_before_mutating_writer() {
    let mut w = Writer::default();
    w.add_line("0", 7, [0.; 3], [1.; 3]).unwrap();
    let before = w.to_bytes().unwrap();
    let mut h = Hatch::solid(vec![square()]);
    h.associative = true;
    h.paths[0].object_handles.push(13);
    assert!(w.add_hatch("Bad", 2, h.clone()).is_err());
    let mut h = h.detached();
    if let BoundaryGeometry::Polyline { closed, .. } = &mut h.paths[0].geometry {
        *closed = false;
    }
    assert!(w.add_hatch("Bad", 2, h).is_err());
    assert!(w
        .add_hatch("Bad", 2, Hatch::solid(vec![square(), square()]))
        .is_err());
    assert!(w
        .add_dimension(
            "Bad",
            2,
            DimensionSpec::linear([0.; 3], [0., 10., 0.], [0.; 3], 0.)
        )
        .is_err());
    let mut s = DimensionSpec::aligned([0.; 3], [1., 0., 0.], [0., 1., 0.]);
    s.user_text = "a\n0\nEOF".into();
    assert!(w.add_dimension("Bad", 2, s).is_err());
    assert_eq!(w.to_bytes().unwrap(), before);
}
