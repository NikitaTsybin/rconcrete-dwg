use rconcrete_dwg_ttf::{preview::prepare_json, Font};
use std::path::PathBuf;

#[test]
fn rejects_broken_files_containers_and_blank_headers() {
    for bytes in [&[][..], b"\0\x01\0\0", b"OTTO", b"ttcf", b"wOFF", &[0; 48]] {
        assert!(Font::parse(bytes).is_err());
    }
}

fn file(var: &str) -> Vec<u8> {
    std::fs::read(PathBuf::from(std::env::var_os(var).expect(var))).unwrap()
}

#[test]
#[ignore = "local TTF, no redistribution"]
fn family_style_and_missing_glyphs() {
    let b = file("DWG_ISO_TTF");
    let f = Font::parse(&b).unwrap();
    assert!(f.matches("isocpeur", false, false));
    assert!(!f.matches("GOST Common", false, false));
    assert!(!f.matches("ISOCPEUR", false, true));
    assert!(f.prepare("Д7.3".chars()).is_ok());
    assert!(f.prepare("Д7.3\u{10ffff}".chars()).is_err());
    assert!(Font::parse(&b[..b.len() / 10]).is_err());
    for req in [
        r#"[["ISOCPEUR",false,false,[["A","7",2.5,0.9],["A","3",2.5,0.9]]]]"#,
        r#"[["ISOCPEUR",false,false,[["A","7",2.5,0]]]]"#,
        r#"[["ISOCPEUR",false,true,[["A","7",2.5,0.9]]]]"#,
        r#"[["Unrelated",false,false,[["A","7",2.5,0.9]]]]"#,
    ] {
        assert!(prepare_json(&b, req).is_err());
    }
    let out = prepare_json(&b, r#"[["ISOCPEUR",false,false,[["A","3.7",3.5,0.9]]]]"#).unwrap();
    let values: serde_json::Value = serde_json::from_str(&out).unwrap();
    assert_eq!(values["paths"].as_object().unwrap().len(), 3);
    assert_eq!(values["entries"]["A"]["pos"].as_array().unwrap().len(), 3);
}

#[test]
#[ignore = "original private drawing and local TrueType files"]
fn sheet_import_with_original_fonts() {
    use rconcrete_dwg::{sheets::read_sheets, Limits, PrimitiveRef};
    let raw = file("DWG_BACKGROUND_FIXTURE");
    let limits = Limits::default();
    let sheets = read_sheets(&raw, &limits).unwrap();
    let mut rows = Vec::new();
    let mut chars = std::collections::BTreeMap::<String, String>::new();
    let paper = sheets.paper_instances(0x6f, &limits).unwrap();
    for p in sheets.scene.instances.iter().chain(&paper) {
        if let PrimitiveRef::MText(i) = p.source {
            let entity = &sheets.scene.drawing.mtexts[i];
            let formatted = sheets.format_mtext(entity, &Default::default()).unwrap();
            let family = formatted.runs[0].format.family.to_string();
            chars
                .entry(family)
                .or_default()
                .push_str(formatted.plain.text.trim_end_matches('\u{200e}'));
            rows.push((entity, formatted, p.transform));
        }
    }
    let mut sources = std::collections::BTreeMap::new();
    for (fam, var) in [
        ("ISOCPEUR", "DWG_ISO_TTF"),
        ("Segoe UI Symbol", "DWG_SYMBOL_TTF"),
        ("GOST Common", "DWG_GOST_TTF"),
    ] {
        if fam == "GOST Common" && std::env::var_os(var).is_none() {
            continue;
        }
        let b = file(var);
        let f = Font::parse(&b).unwrap();
        assert!(f.matches(fam, false, false));
        sources.insert(fam, f.prepare(chars[fam].chars()).unwrap());
    }
    // Only the diagnostic bounding box uses the mark outline from Arial.
    // Normalize to the actual capital H as in the earlier sheet check.
    let arial = file("DWG_ARIAL_TTF");
    let cap = f64::from(
        ttf_parser::Face::parse(&arial, 0)
            .unwrap()
            .glyph_bounding_box(
                ttf_parser::Face::parse(&arial, 0)
                    .unwrap()
                    .glyph_index('H')
                    .unwrap(),
            )
            .unwrap()
            .y_max,
    );
    let extra = Font::parse(&arial)
        .unwrap()
        .prepare(['\u{200e}'])
        .unwrap()
        .glyph('\u{200e}')
        .unwrap()
        .metrics
        .ink
        .unwrap();
    let mut counts = [0usize; 5];
    for (e, f, t) in rows {
        let family = f.runs[0].format.family.as_ref();
        let Some(prepared) = sources.get(family) else {
            continue;
        };
        let m = f
            .layout_with_metrics(e, t, |text, fmt| {
                if text == "\u{200e}" {
                    counts[4] += 1;
                    return Ok(rconcrete_dwg::formatted::RunMetrics {
                        extra: Some(extra.map(|v| v * fmt.width_factor * fmt.height / cap)),
                        ..Default::default()
                    });
                }
                Ok(prepared.measure(text, fmt).unwrap().metrics)
            })
            .unwrap();
        assert_eq!(m.layout.labels.len(), 1);
        if family == "Segoe UI Symbol" {
            counts[0] += 1;
            assert_eq!(f.plain.text, "\u{2800}");
            assert!(m.ink_bounds.is_none() && m.layout.width > 0.);
        } else if e.extents_width > 0. {
            let [l, r] = m.metric_bounds.unwrap();
            assert!(
                (r - l - e.extents_width).abs() / e.height < 1e-6,
                "handle {:X}",
                e.info.handle
            );
            counts[if family == "ISOCPEUR" { 1 } else { 2 }] += 1
        } else {
            counts[3] += 1
        }
    }
    assert_eq!(
        counts,
        [46, 722, if sources.len() == 3 { 127 } else { 0 }, 584, 3]
    );
}
