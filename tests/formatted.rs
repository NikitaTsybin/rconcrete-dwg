mod support;
use rconcrete_dwg::{
    formatted::{anchor, parse, Color, RunMetrics},
    plain_text::TextLimits,
    sheets::read_sheets,
    text_style::TextStyle,
    Affine3, ErrorKind, Limits, PrimitiveRef,
};
fn style() -> TextStyle {
    TextStyle {
        handle: 1,
        name: "А".into(),
        font_file: "test.ttf".into(),
        big_font: String::new(),
        truetype: None,
        shape: false,
        vertical: false,
        fixed_height: 0.,
        width_factor: 0.85,
        oblique: 0.,
        generation: 0,
        last_height: 5.,
    }
}
#[test]
fn scoped_mtext_styles_preserve_utf8_and_restore_overrides() {
    let f = parse(
        r"Я{\fISOCPEUR|b1|i0|c204|p34|;\W.85;\H2x;\LА{\Q15;\T1.2;\H3;\c255;Б}\lВ}\P\U+0413",
        &style(),
        2.5,
        &Default::default(),
    )
    .unwrap();
    assert_eq!(f.plain.text, "ЯАБВ\nГ");
    assert_eq!(f.runs.len(), 5);
    let a = &f.runs[1].format;
    assert_eq!(a.width_factor, 0.85);
    assert_eq!(a.height, 5.);
    assert_eq!(&*a.family, "ISOCPEUR");
    assert!(a.bold && a.underline);
    let b = &f.runs[2];
    assert_eq!(&f.plain.text[b.bytes.clone()], "Б");
    support::close(b.format.oblique, 15f64.to_radians());
    assert_eq!(b.format.tracking, 1.2);
    assert_eq!(b.format.height, 3.);
    assert_eq!(b.format.color, Some(Color::Bgr(255)));
    assert!(!f.runs[3].format.underline);
    assert_eq!(f.runs[3].format.height, 5.);
    assert_eq!(f.runs[4].format, f.runs[0].format);
    let f = parse("%%uД%%uЕ", &style(), 1., &Default::default()).unwrap();
    assert!(f.runs[0].format.underline);
    assert!(!f.runs[1].format.underline);
}
#[test]
fn no_silent_overflow_or_unbalanced_runs() {
    let check = |s: &str, l: &TextLimits| parse(s, &style(), 2., l).unwrap_err().kind;
    assert_eq!(
        check(r"\H1e308x;X", &Default::default()),
        ErrorKind::InvalidEncoding
    );
    assert_eq!(
        check(r"{x", &Default::default()),
        ErrorKind::InvalidEncoding
    );
    assert_eq!(
        check(
            r"\Lx\l",
            &TextLimits {
                max_commands: 1,
                ..Default::default()
            }
        ),
        ErrorKind::LimitExceeded
    );
    assert_eq!(
        check(
            "ж",
            &TextLimits {
                max_output_bytes: 1,
                ..Default::default()
            }
        ),
        ErrorKind::LimitExceeded
    );
}
#[test]
fn all_attachment_offsets_and_bad_boxes() {
    let expected = [
        [0., 0.],
        [-5., 0.],
        [-10., 0.],
        [0., 2.],
        [-5., 2.],
        [-10., 2.],
        [0., 4.],
        [-5., 4.],
        [-10., 4.],
    ];
    for (i, p) in expected.into_iter().enumerate() {
        assert_eq!(anchor(i as u16 + 1, 10., 4.).unwrap(), p)
    }
    assert!(
        anchor(0, 0., 0.).is_err()
            && anchor(10, 1., 1.).is_err()
            && anchor(1, f64::NAN, 0.).is_err()
    );
}
#[test]
#[ignore = "requires public DWG/DXF pairs"]
fn style_tables_match_dxf() {
    let mut count = 0;
    for stem in ["example-2007", "example-2018", "Dynblocks-2018"] {
        let s = read_sheets(
            &std::fs::read(support::path(&format!("{stem}.dwg"))).unwrap(),
            &Default::default(),
        )
        .unwrap();
        let table = &s.records.text_styles;
        let mut styles = 0;
        for r in support::records_file(&format!("{stem}.dxf"))
            .iter()
            .filter(|r| r.kind == "STYLE")
        {
            let a = &table[&r.handle()];
            assert_eq!(a.name, r.text(2).unwrap());
            assert_eq!(a.font_file, r.text(3).unwrap());
            assert_eq!(a.big_font, r.text(4).unwrap_or(""));
            support::close(a.fixed_height, r.number(40, 0.));
            support::close(a.width_factor, r.number(41, 1.));
            support::close(a.oblique, r.number(50, 0.).to_radians());
            support::close(a.last_height, r.number(42, 0.));
            assert_eq!(a.generation, r.number(71, 0.) as u8);
            let flags = r.number(70, 0.) as u32;
            assert_eq!((a.shape, a.vertical), (flags & 1 != 0, flags & 4 != 0));
            if r.text(1071).is_some() {
                let f = a.truetype.as_ref().unwrap();
                assert_eq!(f.flags, r.number(1071, 0.) as u32);
                assert_eq!(f.family, "Arial");
            }
            styles += 1;
        }
        assert_eq!(styles, table.len());
        count += styles;
    }
    println!("Checked {count} STYLE entries");
    assert!(count >= 5);
}
#[test]
#[ignore = "requires KR2.2"]
fn all_kr22_text_styles_and_positions() {
    let l = Limits::default();
    let bytes = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let s = read_sheets(&bytes, &l).unwrap();
    let d = &s.scene.drawing;
    assert_eq!(s.records.text_styles.len(), 23);
    let mut counts = [0usize; 7];
    let mut styles = std::collections::BTreeSet::new();
    for p in s
        .scene
        .instances
        .iter()
        .chain(s.paper_instances(0x6f, &l).unwrap().iter())
    {
        if let PrimitiveRef::MText(i) = p.source {
            let a = &d.mtexts[i];
            styles.insert(a.style_handle);
            let f = s.format_mtext(a, &Default::default()).unwrap();
            let r = &f.runs[0];
            let extra = usize::from(f.plain.text.ends_with('\u{200e}'));
            assert_eq!(f.runs.len(), 1 + extra);
            assert_eq!(
                &f.plain.text[r.bytes.clone()],
                f.plain.text.trim_end_matches('\u{200e}')
            );
            let st = &s.records.text_styles[&a.style_handle];
            assert_eq!(r.format.width_factor, st.width_factor);
            assert_eq!(
                r.format.family.as_ref(),
                st.truetype.as_ref().unwrap().family
            );
            counts[match &*r.format.family {
                "ISOCPEUR" => 0,
                "GOST Common" => 1,
                "Segoe UI Symbol" => 2,
                _ => panic!(),
            }] += 1;
            counts[3] += usize::from(a.extents_width == 0.);
            counts[4] += usize::from(a.background.is_some());
            counts[5] += usize::from(r.format.underline);
            counts[6] += usize::from(a.text.to_utf8().unwrap().contains(r"\W"));
            assert_eq!(a.attachment, 1);
            let layout = f.layout(a, p.transform, |_, _| Ok(10.)).unwrap();
            let base = layout.labels[0].baseline;
            support::point(
                std::array::from_fn(|j| base[j] + layout.up[j] * a.height),
                p.transform.point(a.insertion).unwrap(),
            );
        }
    }
    println!("Counts {counts:?}");
    assert_eq!(styles.len(), 21);
    assert_eq!(counts, [1306, 127, 46, 584, 300, 19, 254]);
    let mut a = d.mtexts[0].clone();
    a.insertion = [3., 4., 0.];
    a.extrusion = [0., 0., 1.];
    a.x_axis = [0., 1., 0.];
    a.attachment = 5;
    a.height = 3.;
    a.line_spacing_factor = 1.;
    a.line_spacing_style = 2;
    let tf = Affine3 {
        rows: [[2., 0., 0., 5.], [0., -3., 0., 6.], [0., 0., 1., 0.]],
    };
    let f = parse(r"X\PУ", &style(), 3., &Default::default()).unwrap();
    let layout = f.layout(&a, tf, |_, _| Ok(4.)).unwrap();
    assert_eq!((layout.width, layout.height), (4., 8.));
    support::point(layout.labels[0].baseline, [9., 0., 0.]);
    support::point(layout.labels[1].baseline, [19., 0., 0.]);
    assert!(f.layout(&a, tf, |_, _| Ok(f64::INFINITY)).is_err());
}

#[test]
fn charset_override_is_local_and_controls_remain_in_source() {
    let f = parse(r"a{\fX|c177|;\U+200E}b", &style(), 1., &Default::default()).unwrap();
    assert_eq!(f.plain.text, "a\u{200e}b");
    assert_eq!(
        f.runs.iter().map(|r| r.format.charset).collect::<Vec<_>>(),
        [None, Some(177), None]
    );
}
#[test]
#[ignore = "requires KR2.2"]
fn independent_ink_and_glyph_bounds_match_kr22() {
    let l = Limits::default();
    let bytes = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let s = read_sheets(&bytes, &l).unwrap();
    let mut total = 0;
    let mut matched = 0;
    let mut flagged = Vec::new();
    for p in &s.scene.instances {
        let PrimitiveRef::MText(i) = p.source else {
            continue;
        };
        let e = &s.scene.drawing.mtexts[i];
        let f = s.format_mtext(e, &Default::default()).unwrap();
        if f.plain.text.trim_end_matches('\u{200e}') != "210" {
            continue;
        }
        total += 1;
        let with_mark = f.plain.text.ends_with('\u{200e}');
        // Independent installed font metrics in cap-height units. Neither
        // width of the reference rectangle nor stored width enters measurement.
        let calc = f
            .layout_with_metrics(e, p.transform, |text, fmt| {
                let k = fmt.height * fmt.width_factor;
                match text {
                    "210" => Ok(RunMetrics {
                        advance: 1.9 * k,
                        ink: Some([0.1 * k, 1.8 * k]),
                        extra: None,
                    }),
                    "\u{200e}" => {
                        assert_eq!(fmt.charset, Some(177));
                        let unit = k / 1466.;
                        Ok(RunMetrics {
                            advance: 0.,
                            ink: None,
                            extra: Some([-36. * unit, 430. * unit]),
                        })
                    }
                    _ => panic!("unexpected run {text:?}"),
                }
            })
            .unwrap();
        let k = e.height * f.runs[0].format.width_factor;
        assert_eq!(calc.layout.labels.len(), 1);
        support::close(calc.layout.width, 1.9 * k);
        let [a, b] = calc.ink_bounds.unwrap();
        support::close(b - a, 1.7 * k);
        let [a, c] = calc.metric_bounds.unwrap();
        if e.extents_width > 0. {
            assert!((c - a - e.extents_width).abs() / 50. < 1e-6);
            matched += 1;
        }
        if with_mark {
            flagged.push(e.info.handle);
            assert!(c > b)
        } else {
            assert_eq!(c, b)
        }
    }
    flagged.sort_unstable();
    assert_eq!(flagged, [0x4d68, 0x4fdd, 0x50b0]);
    assert_eq!((total, matched), (38, 37));

    // Different letters, position, size, direction, unrelated synthetic metrics.
    let mut entity = s.scene.drawing.mtexts[0].clone();
    entity.attachment = 5;
    let f = parse(r"A{\H9x;\U+200F}Z", &style(), 2., &Default::default()).unwrap();
    let result = f
        .layout_with_metrics(&entity, Affine3::IDENTITY, |part, _| {
            Ok(if part == "\u{200f}" {
                RunMetrics {
                    advance: 75.,
                    ink: None,
                    extra: Some([-4., 0.]),
                }
            } else {
                RunMetrics {
                    advance: 3.,
                    ink: Some([0.25, 2.]),
                    extra: None,
                }
            })
        })
        .unwrap();
    assert_eq!(result.layout.width, 6.);
    assert_eq!(result.layout.height, 2.);
    assert_eq!(result.ink_bounds, Some([0.25, 5.]));
    assert_eq!(result.metric_bounds, Some([-1., 5.]));
    assert_eq!(result.layout.labels[1].bytes, 4..5);
    let measure = |s: &str, _: &rconcrete_dwg::formatted::Format| {
        assert!(s == "A" || s == "Z");
        Ok(3.)
    };
    let normal = f.layout(&entity, Affine3::IDENTITY, measure).unwrap();
    let reference = parse("A{}Z", &style(), 2., &Default::default())
        .unwrap()
        .layout(&entity, Affine3::IDENTITY, measure)
        .unwrap();
    assert_eq!(normal.labels.len(), 2);
    for (a, b) in normal.labels.iter().zip(reference.labels) {
        support::point(a.baseline, b.baseline)
    }
    assert!(f
        .layout_with_metrics(&entity, Affine3::IDENTITY, |_, _| Ok(RunMetrics {
            extra: Some([1., 0.]),
            ..Default::default()
        }))
        .is_err());
}

#[test]
fn glyph_positions_are_scaled_from_cap_height_once() {
    use rconcrete_dwg::formatted::{GlyphMetrics, GlyphRun};
    let text = " АБ";
    let f = parse(text, &style(), 5., &Default::default()).unwrap();
    let font = |c| match c {
        ' ' => Some(GlyphMetrics {
            advance: 4.,
            ink: None,
        }),
        'А' => Some(GlyphMetrics {
            advance: 8.,
            ink: Some([1., 7.]),
        }),
        'Б' => Some(GlyphMetrics {
            advance: 6.,
            ink: Some([-1., 7.]),
        }),
        _ => None,
    };
    let fmt = &f.runs[0].format;
    let r = GlyphRun::simple(text, fmt, 10., font).unwrap();
    assert_eq!(r.scale, [0.425, 0.5]);
    assert_eq!(r.origins.len(), 3);
    for (x, expected) in r.origins.iter().zip([0., 1.7, 5.1]) {
        support::close(*x, expected);
    }
    support::close(r.metrics.advance, 7.65);
    let [l, rgt] = r.metrics.ink.unwrap();
    support::close(l, 2.125);
    support::close(rgt, 8.075);
    assert_eq!(r.metrics.extra, Some([0., 0.]));
    let blank = GlyphRun::simple("  ", fmt, 10., font).unwrap();
    assert!(blank.metrics.ink.is_none());
    assert_eq!(blank.metrics.extra, Some([0., 3.4]));
}

#[test]
fn incomplete_fonts_and_invalid_glyphs_are_explicit() {
    use rconcrete_dwg::formatted::{GlyphMetrics, GlyphRun};
    let mut fmt = parse("А", &style(), 2.5, &Default::default())
        .unwrap()
        .runs
        .remove(0)
        .format;
    let valid = GlyphMetrics {
        advance: 10.,
        ink: Some([0., 9.]),
    };
    assert_eq!(
        GlyphRun::simple("АБ", &fmt, 10., |c| (c == 'А').then_some(valid))
            .unwrap_err()
            .kind,
        ErrorKind::UnsupportedFeature
    );
    for cap in [f64::NAN, 0., f64::INFINITY, -1.] {
        assert!(GlyphRun::simple("А", &fmt, cap, |_| Some(valid)).is_err());
    }
    for bad in [
        GlyphMetrics {
            advance: -1.,
            ..valid
        },
        GlyphMetrics {
            advance: f64::MAX,
            ..valid
        },
        GlyphMetrics {
            ink: Some([9., 0.]),
            ..valid
        },
        GlyphMetrics {
            ink: Some([0., f64::NAN]),
            ..valid
        },
    ] {
        assert!(GlyphRun::simple("АБ", &fmt, 1., |_| Some(bad)).is_err());
    }
    for text in ["А\nБ", "А\u{200e}Б"] {
        assert!(GlyphRun::simple(text, &fmt, 10., |_| Some(valid)).is_err());
    }
    fmt.tracking = 1.2;
    assert!(GlyphRun::simple("А", &fmt, 10., |_| Some(valid)).is_err());
}

#[test]
#[ignore = "requires KR2.2"]
fn print_profile_is_local_to_selected_single_lines() {
    use rconcrete_dwg::formatted::PrintBaseline;
    let bytes = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let l = Limits::default();
    let s = read_sheets(&bytes, &l).unwrap();
    let tf = Affine3 {
        rows: [[-2., 0., 0., 3.], [0., 3., 0., 8.], [0., 0., 1., 1.]],
    };
    let profile = PrintBaseline::from_cell_metrics(
        "isocpeur",
        1.1351943045117567,
        2.5,
        100.,
        16.,
        3.77030447639288,
    )
    .unwrap();
    let mut matched = [0; 3];
    let mut count = 0;
    for p in s
        .scene
        .instances
        .iter()
        .chain(s.paper_instances(0x6f, &l).unwrap().iter())
    {
        let PrimitiveRef::MText(i) = p.source else {
            continue;
        };
        let e = &s.scene.drawing.mtexts[i];
        let f = s.format_mtext(e, &Default::default()).unwrap();
        let measure = |_: &str, _: &rconcrete_dwg::formatted::Format| {
            Ok(RunMetrics {
                advance: 1.,
                ink: Some([0., 1.]),
                extra: None,
            })
        };
        let printed = f.layout_for_print(e, tf, profile, measure).unwrap();
        let raw = f.layout_with_metrics(e, tf, measure).unwrap();
        assert_eq!(printed.ink_bounds, raw.ink_bounds);
        assert_eq!(printed.metric_bounds, raw.metric_bounds);
        assert_eq!(printed.layout.width, raw.layout.width);
        assert_eq!(printed.layout.height, raw.layout.height);
        let before = raw.layout.labels[0].baseline;
        let after = printed.layout.labels[0].baseline;
        let dim = p
            .insert_path
            .iter()
            .any(|k| s.scene.report.dimension_graphics.contains_key(k));
        let level = s.scene.drawing.layers[&p.layer_handle]
            .name
            .to_utf8()
            .unwrap()
            == "G-____-____-DIMS";
        if dim || level {
            matched[usize::from(!dim)] += 1;
            matched[2] += usize::from(f.plain.text.ends_with('\u{200e}'));
            let up = [-e.x_axis[1], e.x_axis[0], 0.];
            let dy = tf.vector(up).unwrap();
            support::point(
                after,
                std::array::from_fn(|j| before[j] + profile.rise_per_height * e.height * dy[j]),
            );
        } else {
            assert_eq!(after, before);
        }
        count += 1;
    }
    assert_eq!(count, 1479);
    assert_eq!(matched, [456, 117, 3]);
}

#[test]
fn print_rise_follows_the_local_axis_and_requires_a_matching_profile() {
    use rconcrete_dwg::{formatted::PrintBaseline, CadText, EntityInfo, EntitySpace, MText};
    let e = MText {
        info: EntityInfo {
            handle: 1,
            space: EntitySpace::Model,
            layer_handle: 0,
            color_index: 256,
            true_color: None,
            transparency: None,
            color_book_handle: None,
            shadow_flags: None,
            shadow_handle: None,
            invisible: false,
            linetype_scale: 1.,
            lineweight: 0,
            previous_entity: None,
            next_entity: None,
        },
        insertion: [10., 20., 0.],
        extrusion: [0., 0., 1.],
        x_axis: [0., 1., 0.],
        rectangle_width: 0.,
        rectangle_height: None,
        height: 2.,
        attachment: 1,
        direction: 1,
        extents_height: 0.,
        extents_width: 0.,
        text: CadText::from_unicode("A".into()),
        style_handle: 1,
        line_spacing_style: 2,
        line_spacing_factor: 1.15,
        unknown_bit: false,
        background_flags: None,
        background: None,
        r2018_layout: None,
    };
    let tf = Affine3 {
        rows: [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]],
    };
    let p = PrintBaseline {
        family: "test.ttf",
        line_spacing_factor: 1.15,
        rise_per_height: 0.1,
    };
    let measure = |_: &str, _: &rconcrete_dwg::formatted::Format| Ok(RunMetrics::default());
    let single = parse("A", &style(), 2., &Default::default()).unwrap();
    let raw = single
        .layout_with_metrics(&e, tf, measure)
        .unwrap()
        .layout
        .labels[0]
        .baseline;
    assert!(single
        .layout_for_print(
            &e,
            tf,
            PrintBaseline {
                rise_per_height: f64::NAN,
                ..p
            },
            measure
        )
        .is_err());
    let run = |e: &MText, p| {
        single
            .layout_for_print(e, tf, p, measure)
            .unwrap()
            .layout
            .labels[0]
            .baseline
    };
    support::point(raw, [12., 20., 0.]);
    support::point(run(&e, p), [11.8, 20., 0.]);
    assert_eq!(
        run(
            &e,
            PrintBaseline {
                family: "other",
                ..p
            }
        ),
        raw
    );
    assert_eq!(
        run(
            &e,
            PrintBaseline {
                line_spacing_factor: 1.,
                ..p
            }
        ),
        raw
    );
    assert_eq!(
        run(
            &MText {
                line_spacing_style: 1,
                ..e.clone()
            },
            p
        ),
        raw
    );
    for text in [r"A\PБ", r"A\P", r"{\H2x;A}", r"{\fTest.ttf|b1;A}"] {
        let f = parse(text, &style(), 2., &Default::default()).unwrap();
        let native = f.layout_with_metrics(&e, tf, measure).unwrap();
        let actual = f.layout_for_print(&e, tf, p, measure).unwrap();
        for (u, v) in native.layout.labels.iter().zip(actual.layout.labels.iter()) {
            assert_eq!(u.baseline, v.baseline);
        }
    }
}

#[test]
fn print_rise_is_a_difference_of_independent_offsets() {
    use rconcrete_dwg::formatted::PrintBaseline;
    // The cell pitch is 6. The DWG baseline is 1.2 above the nominal gap,
    // the printed baseline is 6 - 4.5 = 1.5 above it.
    let p = |height, desc, asc| PrintBaseline::from_cell_metrics("A", 1.2, height, 100., desc, asc);
    assert!((p(3., 20., 4.5).unwrap().rise_per_height - 0.1).abs() < 1e-14);
    assert!(p(3., 20., 4.8).unwrap().rise_per_height.abs() < 1e-14);
    assert!((p(6., 20., 9.).unwrap().rise_per_height - 0.1).abs() < 1e-14);
    assert!(p(3., 20., 5.).unwrap().rise_per_height < 0.);
    assert!(p(0., 20., 5.).is_err());
    assert!(p(3., 100., 5.).is_err());
    assert!(p(3., f64::NAN, 5.).is_err());
    assert!(p(3., 20., f64::INFINITY).is_err());
}
