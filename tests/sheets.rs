mod support;
use rconcrete_dwg::{sheets::read_sheets, ErrorKind, Limits, PrimitiveRef};

#[test]
#[ignore = "requires public DWG / ASCII DXF pairs"]
fn layouts_and_viewports_match_paired_dxf() {
    let l = Limits::default();
    for stem in ["example-2007", "example-2018", "Dynblocks-2018"] {
        let d = std::fs::read(support::path(&format!("{stem}.dwg"))).unwrap();
        let s = read_sheets(&d, &l).unwrap();
        let dxf = support::records_file(&format!("{stem}.dxf"));
        let mut n = 0;
        let mut m = 0;
        for r in &dxf {
            if r.kind == "LAYOUT" {
                n += 1;
                let layout = &s.records.layouts[&r.handle()];
                let last = |code| {
                    r.fields
                        .iter()
                        .rev()
                        .find(|f| f.0 == code)
                        .unwrap()
                        .1
                        .as_str()
                };
                assert_eq!(layout.block, u64::from_str_radix(last(330), 16).unwrap());
                assert_eq!(layout.name, last(1));
                assert_eq!(layout.order, r.number(71, 0.) as u32);
                assert_eq!(layout.rotation, r.number(73, 0.) as u16);
                for i in 0..2 {
                    support::close(layout.paper_mm[i], r.number(44 + i as i32, 0.));
                }
            }
            if r.kind == "VIEWPORT" {
                m += 1;
                let v = &s.records.viewports[&r.handle()];
                support::point(v.center, r.point(10, [0.; 3]));
                support::point(v.direction, r.point(16, [0.; 3]));
                support::point(v.target, r.point(17, [0.; 3]));
                support::close(v.view_center[0], r.number(12, 0.));
                support::close(v.view_center[1], r.number(22, 0.));
                support::close(v.width, r.number(40, 0.));
                support::close(v.height, r.number(41, 0.));
                support::close(v.view_height, r.number(45, 0.));
                support::close(v.twist, r.number(51, 0.).to_radians());
                assert_eq!(v.flags, r.number(90, 0.) as u32);
            }
        }
        assert_eq!((n, m), (s.records.layouts.len(), s.records.viewports.len()));
        let mut found = 0;
        for lay in s.layouts() {
            let vps = s.viewport_list(lay.handle).unwrap();
            found += vps.len();
            assert_eq!(
                s.model_views(lay.handle).unwrap().len(),
                usize::from(stem == "Dynblocks-2018")
            );
            if stem == "Dynblocks-2018" {
                assert!(matches!(vps[0].info.handle, 0xc6cd | 0xc6de));
                assert!(matches!(vps[1].info.handle, 0xc6d1 | 0xc6e2));
            }
        }
        assert_eq!(found, m);
    }
}
#[test]
#[ignore = "requires KR2.2 DWG_BACKGROUND_FIXTURE"]
fn sheet_kr22_preserves_paper_block_model_and_view_order() {
    let l = Limits::default();
    let data = std::fs::read(std::env::var_os("DWG_BACKGROUND_FIXTURE").unwrap()).unwrap();
    let mut s = read_sheets(&data, &l).unwrap();
    assert_eq!(
        s.layouts()
            .iter()
            .map(|x| x.name.as_str())
            .collect::<Vec<_>>(),
        ["Layout1", "Layout2"]
    );
    assert_eq!(s.scene.instances.len(), 16455);
    assert_eq!(s.records.viewports.len(), 22);
    let list = s.viewport_list(0x6f).unwrap();
    assert_eq!(list[0].info.handle, 0x684b);
    let views = s.model_views(0x6f).unwrap();
    assert_eq!(views.len(), 21);
    assert_eq!(views[0].info.handle, 0x6849);
    for v in &views {
        assert_eq!(v.frozen_layers.len(), 0);
        let a = v.model_to_paper().unwrap();
        support::point(
            a.point([v.view_center[0], v.view_center[1], 0.]).unwrap(),
            v.center,
        );
        support::close(
            a.rows[0][0],
            1. / match v.info.handle {
                0x6849 => 150.,
                0x6872 => 100.,
                _ => 50.,
            },
        );
    }
    let ps = s.paper_instances(0x6f, &l).unwrap();
    assert_eq!(ps.len(), 631);
    assert_eq!(
        ps.iter()
            .filter(|p| matches!(p.source, PrimitiveRef::Hatch(_)))
            .count(),
        13
    );
    assert!(s.paper_instances(0x77, &l).unwrap().is_empty());
    assert!(s.model_views(0x77).unwrap().is_empty());
    assert!(s.paper_instances(0x73, &l).is_err());
    let low = Limits {
        max_instances: 3,
        ..l
    };
    assert_eq!(
        s.paper_instances(0x6f, &low).unwrap_err().kind,
        ErrorKind::LimitExceeded
    );
    let vp = s.records.viewports.get_mut(&0x6849).unwrap();
    vp.clip_handle = 1;
    assert_eq!(
        vp.model_to_paper().unwrap_err().kind,
        ErrorKind::UnsupportedFeature
    );
    vp.clip_handle = 0;
    vp.flags |= 0x20000;
    assert_eq!(s.model_views(0x6f).unwrap().len(), 20);
    s.records.layouts.get_mut(&0x6f).unwrap().viewport_handles[1] = 0x684b;
    assert!(s.model_views(0x6f).is_err());
}
