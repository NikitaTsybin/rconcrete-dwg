use rconcrete_dwg::{
    cad::{self, DimStyle, DimensionSpec, Format, Label, TextStyle, TrueType, Writer},
    dimensions::DimensionKind,
    read_annotated,
    styles::Value,
    EntitySpace, Limits,
};
fn spec() -> DimensionSpec {
    DimensionSpec::linear([0.; 3], [12.25, 0., 0.], [0., 5., 0.], 0.)
}

#[test]
fn shared_style_ids_and_local_overrides_survive_both_formats() {
    let mut w = Writer::default();
    let mut text = TextStyle::new("ISO", "isocpeur.ttf");
    text.handle = 98765;
    text.width_factor = 0.85;
    text.oblique = 0.25;
    text.truetype = Some(TrueType {
        family: "ISOCPEUR".into(),
        flags: 52258,
        application: 123,
    });
    w.add_text_style(text).unwrap();
    let mut style = DimStyle::new("Metric");
    style.handle = 98765;
    style.variables.insert(144, Value::Real(2.));
    style.variables.insert(69, Value::Short(1));
    style.variables.insert(90, Value::Short(2));
    style.variables.insert(3, Value::Text("L=<>".into()));
    w.add_dim_style(
        style,
        "iso",
        [None, None, Some("_Oblique"), Some("_Open30")],
    )
    .unwrap();
    w.add_styled_mtext("Notes", 1, Label::new([2., 3., 0.], 2.5, "Текст"), "Iso")
        .unwrap();
    w.add_styled_dimension("D", 2, spec(), "metric", Default::default())
        .unwrap();
    w.add_styled_dimension(
        "D",
        2,
        spec(),
        "Metric",
        [(144, Value::Real(1.)), (278, Value::Short(46))].into(),
    )
    .unwrap();
    let bytes = w.write(Format::Dwg).unwrap();
    let doc = read_annotated(&bytes, &Limits::default()).unwrap();
    let m = &doc.metadata;
    let s = &m.styles[&doc.dimensions[0].style_handle];
    assert_eq!(s.name, "Metric");
    assert_eq!(s.dimlfac(), Some(2.));
    let Value::Handle(h) = s.variables[&340] else {
        panic!()
    };
    assert_ne!(h, 98765);
    assert_ne!(h, 41);
    assert_eq!(doc.drawing.mtexts.len(), 3);
    assert!(doc.drawing.mtexts.iter().all(|l| l.style_handle == h));
    for (n, label) in ["L=24,5", "L=12.25"].iter().enumerate() {
        let d = &doc.dimensions[n];
        assert_eq!(d.style_handle, s.handle);
        assert_eq!(d.dimlfac(m), Some(2. - n as f64));
        let pic = doc
            .drawing
            .mtexts
            .iter()
            .find(|q| q.info.space == EntitySpace::OwnedBy(d.block_handle))
            .unwrap();
        assert_eq!(pic.text.to_utf8().unwrap(), *label);
    }
    for (code, name) in [(343, "_Oblique"), (344, "_Open30")] {
        let Value::Handle(id) = s.variables[&code] else {
            panic!()
        };
        assert_eq!(doc.drawing.blocks[&id].name.to_utf8().unwrap(), name);
    }
    let bytes = w.write(Format::Dxf).unwrap();
    let drawing = cad::read(&bytes, &Limits::default()).unwrap();
    assert_eq!(drawing.mtexts.len(), 3);
    assert!(drawing.mtexts.iter().all(|l| l.style_handle == h));
    let dx = String::from_utf8_lossy(&bytes).replace("\r\n", "\n");
    assert_eq!(dx.matches("1000\nDSTYLE\n").count(), 1);
    assert!(dx.contains(&format!("340\n{h:X}\n")));
    assert_eq!(dx.matches("3\nMetric\n").count(), 2);
    assert!(dx.contains("1000\nISOCPEUR\n1071\n52258\n"));
    assert!(dx.contains("1001\nACAD_DSTYLE_DIMTEXT_FILL\n"));
    assert!(dx.contains("1001\nACAD_DSTYLE_DIMARC_LENGTH_SYMBOL\n"));
}
#[test]
fn invalid_or_unknown_styles_do_not_mutate_drawing() {
    let mut w = Writer::default();
    w.add_line("D", 2, [0.; 3], [1.; 3]).unwrap();
    let before = w.to_bytes().unwrap();
    let mut text = TextStyle::new("Шрифт", "arial.ttf");
    text.width_factor = f64::NAN;
    assert!(w.add_text_style(text).is_err());
    assert!(w.add_text_style(TextStyle::new("A/B", "txt")).is_err());
    assert!(w
        .add_dim_style(DimStyle::new("Bad"), "missing", [None; 4])
        .is_err());
    assert!(w
        .add_dim_style(
            DimStyle::new("Bad"),
            "Standard",
            [Some("_Oblique"), Some("other"), None, None]
        )
        .is_err());
    assert!(w
        .add_styled_dimension("D", 2, spec(), "none", Default::default())
        .is_err());
    assert!(w
        .add_styled_mtext("D", 2, Label::new([0.; 3], 2., "A"), "none")
        .is_err());
    assert_eq!(before, w.to_bytes().unwrap());
    w.add_text_style(TextStyle::new("Шрифт", "txt")).unwrap();
    assert!(w.add_text_style(TextStyle::new("шрифт", "txt")).is_err());
    let mut bad = DimStyle::new("Unexpected");
    bad.variables.insert(999, Value::Short(1));
    assert!(w.add_dim_style(bad, "Шрифт", [None; 4]).is_err());
    let mut bad = DimStyle::new("Bad");
    bad.variables.insert(41, Value::Real(f64::INFINITY));
    assert!(w.add_dim_style(bad, "Шрифт", [None; 4]).is_err());
}

#[test]
fn dxf_angular_anchor_decouples_text_from_radius_without_changing_shared_style() {
    let mut w = Writer::default();
    w.add_dim_style(DimStyle::new("Angular"), "Standard", [None; 4])
        .unwrap();
    let mut s = DimensionSpec::new(
        DimensionKind::Angular3 {
            first: [10., 0., 0.],
            second: [0., 10., 0.],
            center: [0.; 3],
        },
        [3., 4., 0.],
    );
    w.add_styled_dimension("D", 2, s.clone(), "Angular", Default::default())
        .unwrap();
    s.text_midpoint = Some([5., 5., 0.]);
    w.add_styled_dimension("D", 2, s, "Angular", Default::default())
        .unwrap();
    let dx = String::from_utf8_lossy(&w.write(Format::Dxf).unwrap()).replace("\r\n", "\n");
    assert_eq!(dx.matches("1070\n279\n1070\n2\n").count(), 1);
    let doc = read_annotated(&w.to_bytes().unwrap(), &Limits::default()).unwrap();
    for d in &doc.dimensions {
        assert_eq!(d.variable(&doc.metadata, 279), Some(&Value::Short(0)));
        assert_eq!(d.definition, [3., 4., 0.]);
    }
}
