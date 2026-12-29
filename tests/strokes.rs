mod support;

use rconcrete_dwg::{
    sheets::read_sheets,
    strokes::{weight_mm, LineSource},
    Limits, PrimitiveRef,
};

#[test]
#[ignore = "requires public DWG / ASCII DXF pairs"]
fn line_properties_agree_with_dxf() {
    let mut tested = 0;
    let mut reserved = 0;
    for stem in ["example-2007", "example-2018", "Dynblocks-2018"] {
        let data = std::fs::read(support::path(&format!("{stem}.dwg"))).unwrap();
        let sheets = read_sheets(&data, &Limits::default()).unwrap();
        let table = &sheets.records.strokes;
        assert!(table.psltscale);
        support::close(table.ltscale, 1.);
        let mut types = 0;
        for r in support::records_file(&format!("{stem}.dxf")) {
            if r.kind == "LTYPE" {
                let t = &table.types[&r.handle()];
                assert_eq!(t.name, r.text(2).unwrap());
                support::close(t.length, r.number(40, 0.));
                let dashes: Vec<f64> = r
                    .fields
                    .iter()
                    .filter(|x| x.0 == 49)
                    .map(|x| x.1.parse().unwrap())
                    .collect();
                assert_eq!(t.dashes.len(), dashes.len());
                for (&x, y) in t.dashes.iter().zip(dashes) {
                    support::close(x, y);
                }
                types += 1;
            }
            if !matches!(
                r.kind.as_str(),
                "LINE"
                    | "LWPOLYLINE"
                    | "CIRCLE"
                    | "ARC"
                    | "INSERT"
                    | "MTEXT"
                    | "TEXT"
                    | "HATCH"
                    | "DIMENSION"
            ) {
                continue;
            }
            let Some(a) = table.entities.get(&r.handle()) else {
                continue;
            };
            support::close(a.scale, r.number(48, 1.));
            let code = match a.weight_code {
                28 => {
                    assert_eq!(stem, "Dynblocks-2018");
                    assert!(r.text(370).is_none());
                    reserved += 1;
                    -1
                }
                29 => -1,
                30 => -2,
                31 => -3,
                x => (weight_mm(x).unwrap() * 100.).round() as i32,
            };
            assert_eq!(code, r.number(370, -1.) as i32, "{stem} {:X}", r.handle());
            let name = match a.source {
                LineSource::Block => "ByBlock",
                LineSource::Layer => "ByLayer",
                LineSource::Continuous => "Continuous",
                LineSource::Explicit(h) => table.types[&h].name.as_str(),
            };
            assert!(
                name.eq_ignore_ascii_case(r.text(6).unwrap_or("ByLayer")),
                "{stem} {:X} {name} vs {:?}",
                r.handle(),
                r.text(6)
            );
            tested += 1;
        }
        assert_eq!(types, table.types.len());
    }
    println!("Compared {tested} entities, {reserved} with code 28");
    assert_eq!(tested, 47156);
    assert_eq!(reserved, 29);
}

#[test]
#[ignore = "requires KR2.2 DWG_BACKGROUND_FIXTURE"]
fn sheet_strokes_match_plan_axes_and_block_overrides() {
    let data = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let l = Limits::default();
    let mut s = read_sheets(&data, &l).unwrap();
    let table = &s.records.strokes;
    assert!(!table.psltscale);
    assert_eq!(table.ltscale, 1.);
    assert_eq!(table.types.len(), 15);
    let mut counts = [0usize; 3];
    let mut direct = 0;
    for p in &s.scene.instances {
        let a = s.stroke(p, 1. / 150.).unwrap();
        if let LineSource::Explicit(h) = table.entities[&p.source_handle].source {
            direct += 1;
            assert_eq!(a.linetype.unwrap().handle, h);
        }
        assert!(a.weight_mm.is_some());
        if !a.paper_pattern().unwrap().is_empty() {
            counts[0] += 1;
        }
        if let Some(t) = a.linetype {
            match t.handle {
                0x2d38 => {
                    assert_eq!(a.paper_pattern().unwrap(), [8., -2., 1., -2.]);
                    counts[1] += 1;
                }
                0x2d42 => {
                    for (x, y) in a.paper_pattern().unwrap().iter().zip([12., -3., 3., -3.]) {
                        support::close(*x, y);
                    }
                    counts[2] += 1;
                }
                _ => {}
            }
        }
    }
    assert_eq!(counts, [3406, 52, 75]);
    assert!(direct > 2000);
    let ps = s.paper_instances(0x6f, &l).unwrap();
    let mut dash = 0;
    for p in &ps {
        let a = s.stroke(p, 1.).unwrap();
        if !a.paper_pattern().unwrap().is_empty() {
            dash += 1;
            assert_eq!(a.paper_pattern().unwrap(), [1., -1.]);
        }
    }
    assert_eq!(dash, 33);
    let p = ps
        .iter()
        .find(|p| matches!(p.source, PrimitiveRef::Line(_)) && p.insert_path.len() == 1)
        .unwrap();
    let a = s
        .records
        .strokes
        .entities
        .get_mut(&p.source_handle)
        .unwrap();
    a.source = LineSource::Block;
    a.weight_code = 30;
    let parent = s
        .records
        .strokes
        .entities
        .get_mut(&p.insert_path[0])
        .unwrap();
    parent.source = LineSource::Explicit(0x69e5);
    parent.weight_code = 11;
    let a = s.stroke(p, 1.).unwrap();
    assert_eq!(a.weight_mm, Some(0.50));
    assert_eq!(a.paper_pattern().unwrap(), [1., -1.]);
}
