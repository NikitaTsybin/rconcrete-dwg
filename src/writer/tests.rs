use crate::{read_drawing, Limits};
#[test]
fn standalone_polylines_include_arc_extrema() {
    let mut drawing = crate::DwgWriter::default();
    drawing
        .add_polyline("Дуги", 5, vec![[0., 0., 1.], [10., 0., 1.]], true, 40.)
        .unwrap();
    drawing
        .add_polyline("0", 7, vec![[0., 1., 0.], [1., 1., 0.]], false, -10.)
        .unwrap();
    let bytes = drawing.to_bytes().unwrap();
    let d = read_drawing(&bytes, &Limits::default()).unwrap();
    assert_eq!(d.header.model_extmin, [0., -5., -10.]);
    assert_eq!(d.header.model_extmax, [10., 5., 40.]);
    assert_eq!(d.polylines.len(), 2);
    assert_eq!(d.polylines[0].vertices[1].bulge, 1.);
}

#[test]
fn failed_insert_keeps_layers_and_geometry_unchanged() {
    let path = vec![[1., 2., 0.], [3., 4., 0.]];
    let mut drawing = crate::DwgWriter::default();
    drawing
        .add_polyline("Axes", 1, path.clone(), false, 0.)
        .unwrap();
    let before = drawing.to_bytes().unwrap();
    for (name, color) in [("Axes", 2), ("axes", 1), ("A/B", 1), ("📐", 1)] {
        assert!(drawing
            .add_polyline(name, color, path.clone(), false, 0.)
            .is_err());
    }
    assert_eq!(before, drawing.to_bytes().unwrap());
}
