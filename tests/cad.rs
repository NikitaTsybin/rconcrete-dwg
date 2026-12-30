use rconcrete_dwg::{
    cad::{self, Format, Label, Writer},
    EntitySpace, ErrorKind, Limits, Version,
};
use std::f64::consts::{FRAC_PI_2, PI};

fn near(x: f64, y: f64) {
    assert!((x - y).abs() < 1e-10, "{x} vs {y}");
}
#[test]
fn same_model_writes_both_formats() {
    let mut w = Writer::default();
    let text = format!("{}\\PРазрез 1", "Я".repeat(501));
    let mut t = Label::new([1., 2., 3.], 2.5, text.clone());
    t.exact_spacing = true;
    t.line_spacing_factor = 1.1351943045117567;
    t.rotation = PI / 6.;
    t.width = 700.;
    w.add_mtext("Текст", 7, t).unwrap();
    w.add_line("Контур", 5, [0., -50., 2.], [0., 200., 5.])
        .unwrap();
    w.add_arc("Контур", 5, [200., 50., 0.], 50., -FRAC_PI_2, FRAC_PI_2)
        .unwrap();
    w.add_circle("Отверстие", 3, [3., 50., 4.], 12.5).unwrap();
    w.add_polyline(
        "0",
        7,
        vec![
            [0., 0., 0.],
            [200., 0., 1.],
            [200., 100., 0.],
            [0., 100., 0.],
        ],
        true,
        0.,
    )
    .unwrap();
    let dwg = w.to_bytes().unwrap();
    assert_eq!(dwg, w.write(Format::Dwg).unwrap());
    let mut ids = Vec::new();
    for fmt in [Format::Dwg, Format::Dxf] {
        let b = w.write(fmt).unwrap();
        assert_eq!(cad::detect(&b).unwrap(), fmt);
        let d = cad::read(&b, &Limits::default()).unwrap();
        assert_eq!(d.version, Version::R2000);
        assert_eq!(d.header.units.insunits, 4);
        assert_eq!(d.header.model_extmin, [-9.5, -50., 0.]);
        assert_eq!(d.header.model_extmax, [250., 200., 5.]);
        let l = &d.lines[0];
        assert_eq!(l.start, [0., -50., 2.]);
        assert_eq!(l.end, [0., 200., 5.]);
        let layer = &d.layers[&l.layer_handle];
        assert_eq!(layer.name.to_utf8().unwrap(), "Контур");
        assert_eq!(layer.color_index, 5);
        near(d.arcs[0].sweep(), PI);
        near(d.circles[0].radius, 12.5);
        let t = &d.mtexts[0];
        assert_eq!(t.text.to_utf8().unwrap(), text);
        assert_eq!(t.insertion, [1., 2., 3.]);
        assert_eq!(t.style_handle, 41);
        near(t.x_axis[1], 0.5);
        near(t.line_spacing_factor, 1.1351943045117567);
        assert_eq!(t.line_spacing_style, 2);
        assert!(d.polylines[0].closed());
        assert_eq!(d.polylines[0].vertices[1].bulge, 1.);
        assert_eq!(d.modelspace_instances(&Limits::default()).unwrap().len(), 5);
        ids.push([
            l.handle,
            t.info.handle,
            d.arcs[0].circle.info.handle,
            d.circles[0].info.handle,
            d.polylines[0].info.handle,
        ]);
    }
    assert_eq!(ids[0], ids[1]);
}
#[test]
fn dxf_uses_block_placement_and_skips_unimplemented_entities_explicitly() {
    let s="0\nSECTION\n2\nHEADER\n9\n$ACADVER\n1\nAC1032\n9\n$INSUNITS\n70\n6\n0\nENDSEC\n0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nПлан\n10\n1\n20\n1\n0\nLINE\n5\nfe\n10\n1\n20\n1\n11\n3\n21\n1\n0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n0\nINSERT\n2\nплан\n10\n10\n20\n20\n50\n90\n0\nTEXT\n1\n надпись \n10\n0\n20\n1\n40\n2\n67\n1\n0\nSPLINE\n5\nff\n0\nENDSEC\n0\nEOF\n";
    let d = cad::read(s.as_bytes(), &Limits::default()).unwrap();
    assert_eq!(d.header.units.insunits, 6);
    assert_eq!(d.skipped_features["DXF SPLINE"], 1);
    assert_eq!(d.lines[0].handle, 254);
    assert_eq!(d.texts[0].text.to_utf8().unwrap(), " надпись ");
    assert_eq!(d.texts[0].info.space, EntitySpace::Paper);
    let placed = d.modelspace_instances(&Limits::default()).unwrap();
    assert_eq!(placed.len(), 1);
    let end = placed[0].transform.point(d.lines[0].end).unwrap();
    near(end[0], 10.);
    near(end[1], 22.);
}

fn sample(body: &str) -> Vec<u8> {
    format!("0\nSECTION\n2\nENTITIES\n{body}0\nENDSEC\n0\nEOF\n").into_bytes()
}
#[test]
fn reject_malformed_data_and_honour_limits() {
    let l = Limits::default();
    for body in ["0\nLINE\n10\n1\n", "0\nLWPOLYLINE\n90\n2\n10\n1\n20\n0\n","0\nCIRCLE\n10\n0\n20\n1\n40\nNaN\n",
 "0\nINSERT\n2\nmissing\n10\n0\n20\n0\n","0\nMTEXT\n10\n0\n20\n0\n1\nx\n40\n1\n44\n0\n",
 "0\nLINE\n5\nA\n10\n0\n20\n0\n11\n1\n21\n1\n0\nARC\n5\nA\n10\n1\n20\n1\n40\n1\n50\n10\n51\n30\n"]{
  assert!(cad::read(&sample(body),&l).is_err(),"{body}");
 }
    assert!(cad::read(b"0\nSECTION\n2\nENTITIES\n", &l).is_err());
    assert_eq!(
        cad::detect(b"AutoCAD Binary DXF\r\n").unwrap_err().kind,
        ErrorKind::UnsupportedFeature
    );
    let s = sample("0\nMTEXT\n1\nABC\n10\n0\n20\n0\n40\n2\n");
    for z in [
        Limits {
            max_text_bytes: 2,
            ..l.clone()
        },
        Limits {
            max_file_bytes: 2,
            ..l.clone()
        },
        Limits {
            max_object_bytes: 3,
            ..l.clone()
        },
        Limits {
            max_objects: 0,
            ..l.clone()
        },
    ] {
        assert_eq!(
            cad::read(&s, &z).unwrap_err().kind,
            ErrorKind::LimitExceeded
        );
    }
}
#[test]
fn invalid_objects_do_not_mutate_either_output() {
    let mut w = Writer::default();
    w.add_circle("0", 7, [1., 1., 0.], 2.).unwrap();
    let b = w.to_bytes().unwrap();
    let a = w.write(Format::Dxf).unwrap();
    assert!(w.add_arc("A", 3, [0.; 3], 2., 0., 2. * PI).is_err());
    assert!(w.add_line("B", 1, [f64::NAN; 3], [0.; 3]).is_err());
    assert!(w
        .add_mtext("C", 1, Label::new([0.; 3], 1., "a\n0\nEOF"))
        .is_err());
    assert!(w.add_mtext("C", 1, Label::new([0.; 3], 1., "中")).is_err());
    assert_eq!(b, w.to_bytes().unwrap());
    assert_eq!(a, w.write(Format::Dxf).unwrap());
}

#[test]
#[ignore = "requires external public fixture directory"]
fn paired_dxf_dwg_geometry() {
    let root = std::path::PathBuf::from(std::env::var_os("DWG_READER_FIXTURES").unwrap());
    let load = |name: &str| {
        cad::read(&std::fs::read(root.join(name)).unwrap(), &Limits::default()).unwrap()
    };
    for name in [
        "PolyLine2D",
        "PolyLine3D",
        "example_2000",
        "example-2007",
        "example-2018",
        "Arc-2018",
        "circle-2018",
        "Polygon-2018",
        "Polyline-2018",
    ] {
        let a = load(&format!("{name}.dwg"));
        let b = load(&format!("{name}.dxf"));
        assert_eq!(a.header.units, b.header.units);
        assert_eq!(a.lines.len(), b.lines.len(), "{name}");
        for l in &a.lines {
            let r = b.lines.iter().find(|r| r.handle == l.handle).unwrap();
            for j in 0..3 {
                near(l.start[j], r.start[j]);
                near(l.end[j], r.end[j])
            }
        }
        assert_eq!(a.arcs.len(), b.arcs.len());
        for t in &a.arcs {
            let r = b
                .arcs
                .iter()
                .find(|e| e.circle.info.handle == t.circle.info.handle)
                .unwrap();
            near(r.circle.radius, t.circle.radius);
            near(r.sweep(), t.sweep());
        }
        assert_eq!(a.circles.len(), b.circles.len());
        for t in &a.circles {
            let r = b
                .circles
                .iter()
                .find(|e| e.info.handle == t.info.handle)
                .unwrap();
            near(r.radius, t.radius)
        }
        assert_eq!(a.legacy_polylines.len(), b.legacy_polylines.len());
        for t in &a.legacy_polylines {
            let r = b
                .legacy_polylines
                .iter()
                .find(|e| e.info.handle == t.info.handle)
                .unwrap();
            assert_eq!(t.vertex_handles, r.vertex_handles);
            assert_eq!(t.closed(), r.closed());
            assert_eq!(t.is_3d, r.is_3d);
            for h in &t.vertex_handles {
                let u = &a.vertices[h];
                let v = &b.vertices[h];
                for j in 0..3 {
                    near(u.point[j], v.point[j])
                }
                near(u.bulge, v.bulge);
            }
        }
        assert_eq!(a.polylines.len(), b.polylines.len());
        for t in &a.polylines {
            let r = b
                .polylines
                .iter()
                .find(|e| e.info.handle == t.info.handle)
                .unwrap();
            assert_eq!(r.vertices.len(), t.vertices.len());
            assert_eq!(r.closed(), t.closed());
            for (x, y) in r.vertices.iter().zip(&t.vertices) {
                near(x.bulge, y.bulge);
                near(x.point[0], y.point[0]);
                near(x.point[1], y.point[1]);
            }
        }
    }
}

fn dxf_line(tags: &str) -> String {
    format!("0\nLINE\n{tags}10\n1\n20\n2\n11\n3\n21\n4\n")
}

#[test]
fn dxf_space_uses_explicit_flag_before_layout_name() {
    let limits = Limits::default();
    for (tags, expected) in [
        ("67\n0\n410\nSheet A\n", EntitySpace::Model),
        ("410\nModel\n67\n1\n", EntitySpace::Paper),
        ("67\n1\n", EntitySpace::Paper),
        ("67\n0\n", EntitySpace::Model),
        ("410\n  moDEL  \n", EntitySpace::Model),
        ("410\nМоДеЛь\n", EntitySpace::Model),
        ("410\n  \n", EntitySpace::Model),
        ("410\nSheet B\n", EntitySpace::Paper),
        ("410\nModel 1\n", EntitySpace::Paper),
        ("", EntitySpace::Model),
    ] {
        let mut bytes = vec![0xef, 0xbb, 0xbf];
        bytes.extend(sample(&dxf_line(tags)));
        let d = cad::read(&bytes, &limits).unwrap();
        assert_eq!(d.lines[0].space, expected, "{tags:?}");
        assert_eq!(
            d.modelspace_instances(&limits).unwrap().len(),
            usize::from(expected == EntitySpace::Model),
            "{tags:?}"
        );
    }
    for value in ["-1", "2", "abc"] {
        let line = dxf_line(&format!("67\n{value}\n410\nModel\n"));
        assert!(cad::read(&sample(&line), &limits).is_err());
    }
}

#[test]
fn dxf_negative_entity_aci_is_local_and_preserves_color() {
    let limits = Limits::default();
    let mut body = dxf_line("62\n-3\n420\n66051\n60\n0\n");
    body.push_str(&dxf_line("62\n7\n60\n1\n"));
    body.push_str(&dxf_line("62\n0\n"));
    body.push_str(&dxf_line(""));
    body.push_str("0\nCIRCLE\n10\n0\n20\n1\n40\n2\n62\n-255\n");
    let d = cad::read(&sample(&body), &limits).unwrap();
    assert!(d.lines[0].invisible && d.lines[1].invisible);
    assert_eq!(d.lines[0].color_index, 3);
    assert_eq!(d.lines[0].true_color, Some(66051));
    assert_eq!(d.lines[2].color_index, 0);
    assert_eq!(d.lines[3].color_index, 256);
    assert_eq!(d.circles[0].info.color_index, 255);
    assert!(d.circles[0].info.invisible);
    assert!(d.layers[&d.lines[0].layer_handle].visible());
    assert_eq!(d.modelspace_instances(&limits).unwrap().len(), 2);
    for value in ["-32768", "-257", "257", "65535", "1.5"] {
        let line = dxf_line(&format!("62\n{value}\n"));
        assert!(cad::read(&sample(&line), &limits).is_err(), "{value}");
    }
}

#[test]
fn dxf_layer_off_and_block_ownership_remain_independent() {
    let s = concat!(
        "0\nSECTION\n2\nTABLES\n0\nLAYER\n2\nOff\n62\n-4\n0\nENDSEC\n",
        "0\nSECTION\n2\nBLOCKS\n0\nBLOCK\n2\nPart\n10\n0\n20\n0\n",
        "0\nLINE\n67\n1\n410\nSheet\n10\n0\n20\n0\n11\n1\n21\n1\n",
        "0\nENDBLK\n0\nENDSEC\n0\nSECTION\n2\nENTITIES\n",
        "0\nINSERT\n2\nPart\n10\n0\n20\n0\n8\nOff\n",
        "0\nINSERT\n2\nPart\n10\n0\n20\n0\n62\n-1\n",
        "0\nINSERT\n2\nPart\n10\n0\n20\n0\n",
        "0\nENDSEC\n0\nEOF\n"
    );
    let limits = Limits::default();
    let d = cad::read(s.as_bytes(), &limits).unwrap();
    assert_eq!(
        d.lines[0].space,
        EntitySpace::OwnedBy(d.inserts[0].block_handle)
    );
    assert!(d.layers[&d.inserts[0].info.layer_handle].off());
    assert!(d.inserts[1].info.invisible);
    assert_eq!(d.modelspace_instances(&limits).unwrap().len(), 1);
}
